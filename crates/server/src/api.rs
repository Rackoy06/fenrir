//! HTTP routes. Every handler that exposes media checks the caller's library access.

use crate::encoder::Encoder;
use crate::{appearance, subtitles};
use crate::{auth, metadata, play, scan, shoko, tmdb};
use axum::extract::{DefaultBodyLimit, FromRequestParts, Path as UrlPath, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header, request::Parts};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use fenrir_domain::api::*;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tower::ServiceExt;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;

const TICKET_SECONDS: i64 = 12 * 3600;

struct Ticket {
    session: String,
    item_id: i64,
    expires_at: i64,
    fonts: Vec<usize>,
}

pub struct App {
    db: Mutex<Connection>,
    attempts: Mutex<auth::Attempts>,
    tickets: Mutex<HashMap<String, Ticket>>,
    scanning: tokio::sync::Mutex<()>,
    /// Libraries with a scan queued or running, so clients can say so.
    busy: Mutex<Vec<i64>>,
    /// Argon2 is deliberately expensive, so only a few may run at once.
    hashing: Arc<tokio::sync::Semaphore>,
    /// What each signed-in device is playing, by session.
    playing: Mutex<HashMap<String, crate::dashboard::Playing>>,
    /// Short-lived addresses for fetching a backup.
    pub(crate) downloads: Mutex<HashMap<String, (String, Instant, String)>>,
    pub(crate) started: Instant,
    /// Conversions in progress, by their unguessable id.
    conversions: Mutex<HashMap<String, play::Conversion>>,
    /// Viewers whose conversion is still starting; they count against the limit.
    starting: Mutex<Vec<i64>>,
    looking_ahead: tokio::sync::Semaphore,
    /// Where converted files are written.
    pub(crate) transcode_dir: PathBuf,
    /// Subtitle files being read, so each is read once however many ask.
    pub(crate) extracting: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Reading one goes through a whole film, so only a few run together.
    pub(crate) extractors: tokio::sync::Semaphore,
    /// Fonts are quick to take out, and must not queue behind subtitles.
    pub(crate) font_extractors: tokio::sync::Semaphore,
    probes: Mutex<HashMap<(PathBuf, u64, std::time::SystemTime), play::Probe>>,
    /// Posters offered to choose between, which may be shown before one is.
    offered: Mutex<std::collections::HashSet<String>>,
    /// Why the last metadata fetch stopped short, for Settings.
    pub(crate) problem: Mutex<Option<String>>,
    /// One fetch at a time per library; libraries do not wait for each other.
    pub(crate) fetching: Mutex<HashMap<i64, Arc<tokio::sync::Mutex<()>>>>,
    pub(crate) tmdb: tmdb::Config,
    /// Posters, once fetched.
    pub(crate) artwork_dir: PathBuf,
    /// Compared against when a username does not exist, to level response times.
    dummy_hash: String,
}

pub type Shared = Arc<App>;

impl App {
    pub fn new(
        db: Connection,
        transcode_dir: PathBuf,
        artwork_dir: PathBuf,
        tmdb: tmdb::Config,
    ) -> Shared {
        // Left over from a previous run.
        let _ = std::fs::remove_dir_all(&transcode_dir);
        Arc::new(App {
            db: Mutex::new(db),
            attempts: Default::default(),
            tickets: Default::default(),
            scanning: Default::default(),
            busy: Default::default(),
            playing: Default::default(),
            downloads: Default::default(),
            started: Instant::now(),
            conversions: Default::default(),
            starting: Default::default(),
            looking_ahead: tokio::sync::Semaphore::new(1),
            transcode_dir,
            extracting: Default::default(),
            extractors: tokio::sync::Semaphore::new(2),
            font_extractors: tokio::sync::Semaphore::new(2),
            probes: Default::default(),
            fetching: Default::default(),
            offered: Default::default(),
            problem: Default::default(),
            tmdb,
            artwork_dir,
            hashing: Arc::new(tokio::sync::Semaphore::new(2)),
            dummy_hash: auth::hash_password(&auth::random_hex::<16>()).expect("hashing works"),
        })
    }

    #[cfg(test)]
    pub async fn hold_scan_lock(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.scanning.lock().await
    }

    pub(crate) fn clear_attempts(&self, key: &str) {
        self.attempts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear(key);
    }

    pub fn needs_setup(&self) -> bool {
        self.db()
            .query_row("SELECT NOT EXISTS (SELECT 1 FROM users)", [], |r| r.get(0))
            .unwrap_or(false)
    }

    /// Whether anyone is watching just now, however the file reaches them.
    pub(crate) fn watching(&self) -> bool {
        let lately = Duration::from_secs(120);
        !self
            .starting
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
            || self.playing().values().any(|p| p.seen.elapsed() < lately)
            || self
                .conversions()
                .values()
                .any(|c| c.used.elapsed() < lately)
    }

    fn conversions(&self) -> MutexGuard<'_, HashMap<String, play::Conversion>> {
        self.conversions.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn busy(&self) -> MutexGuard<'_, Vec<i64>> {
        self.busy.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn allow_fonts(&self, url: &str, fonts: &[usize]) {
        let token = url.rsplit('/').next().unwrap_or_default();
        let mut tickets = self.tickets.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ticket) = tickets.get_mut(token) {
            ticket.fonts = fonts.to_vec();
        }
    }

    /// Whether this ticket's file was found to carry that font.
    pub(crate) fn has_font(&self, token: &str, number: usize) -> bool {
        self.tickets
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(token)
            .is_some_and(|t| t.fonts.contains(&number))
    }

    /// What is in a file, remembered until the file changes, so only the first
    /// look at it costs anything.
    pub(crate) async fn probe(&self, path: &std::path::Path) -> Option<play::Probe> {
        let meta = tokio::fs::metadata(path).await.ok()?;
        let key = (path.to_path_buf(), meta.len(), meta.modified().ok()?);
        let lock = || self.probes.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(found) = lock().get(&key) {
            return Some(found.clone());
        }
        // Opening a page and pressing Play at once must not examine it twice.
        let examining =
            self.one_at_a_time(std::path::Path::new(&format!("probe:{}", path.display())));
        let _examining = examining.lock().await;
        if let Some(found) = lock().get(&key) {
            return Some(found.clone());
        }
        let found = play::probe(path).await?;
        let mut probes = lock();
        if probes.len() >= 2000 {
            probes.clear();
        }
        probes.insert(key, found.clone());
        Some(found)
    }

    /// Looks at an item's file ahead of time, as its page is opened.
    pub(crate) fn look_ahead(self: &Arc<Self>, session: String, item: i64) {
        let app = self.clone();
        tokio::spawn(async move {
            // Only a head start: skipped while another is under way.
            let Ok(_turn) = app.looking_ahead.try_acquire() else {
                return;
            };
            if let Ok(path) = media_path(&app, &session, item).await {
                app.probe(&path).await;
            }
        });
    }

    /// A lock shared by everyone after the same extracted file.
    pub(crate) fn one_at_a_time(&self, file: &std::path::Path) -> Arc<tokio::sync::Mutex<()>> {
        self.extracting
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(file.to_string_lossy().into_owned())
            .or_default()
            .clone()
    }

    /// The file a stream ticket stands for, and its item.
    pub(crate) async fn ticketed(&self, token: &str) -> Reply<(PathBuf, i64)> {
        let (session, item_id) = self
            .tickets
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(token)
            .filter(|t| t.expires_at > now())
            .map(|t| (t.session.clone(), t.item_id))
            .ok_or(NOT_FOUND)?;
        Ok((media_path(self, &session, item_id).await?, item_id))
    }

    /// Takes one busy mark off a library.
    pub(crate) fn finished(&self, library: i64) {
        let mut busy = self.busy();
        if let Some(at) = busy.iter().position(|id| *id == library) {
            busy.swap_remove(at);
        }
    }

    pub(crate) fn offered(&self) -> MutexGuard<'_, std::collections::HashSet<String>> {
        self.offered.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn playing(&self) -> MutexGuard<'_, HashMap<String, crate::dashboard::Playing>> {
        self.playing.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Where the database and everything else of the server's is kept.
    pub(crate) fn data_dir(&self) -> PathBuf {
        self.artwork_dir
            .parent()
            .map_or_else(|| ".".into(), PathBuf::from)
    }

    pub(crate) fn db(&self) -> MutexGuard<'_, Connection> {
        // A panic mid-query leaves SQLite consistent (transactions roll back).
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub struct Failure(pub(crate) StatusCode, pub(crate) &'static str);

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        (self.0, self.1).into_response()
    }
}

impl From<rusqlite::Error> for Failure {
    fn from(error: rusqlite::Error) -> Self {
        eprintln!("database error: {error}");
        Failure(StatusCode::INTERNAL_SERVER_ERROR, "internal error")
    }
}

pub(crate) type Reply<T> = Result<T, Failure>;

pub(crate) const NOT_FOUND: Failure = Failure(StatusCode::NOT_FOUND, "not found");

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

#[derive(Clone)]
pub struct User {
    pub(crate) id: i64,
    is_admin: bool,
    pub(crate) session: String,
}

impl FromRequestParts<Shared> for User {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, app: &Shared) -> Reply<User> {
        let denied = Failure(StatusCode::UNAUTHORIZED, "sign in required");
        let Some(token) = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
        else {
            return Err(denied);
        };
        let session = auth::digest(token);
        let db = app.db();
        let user = user_for(&db, &session)?.ok_or(denied)?;
        // When each device was last used, to the hour.
        db.execute(
            "UPDATE sessions SET seen = ?2 WHERE token_hash = ?1 AND COALESCE(seen, 0) < ?2 - 3600",
            params![session, now()],
        )?;
        Ok(user)
    }
}

fn user_for(db: &Connection, session: &str) -> rusqlite::Result<Option<User>> {
    db.query_row(
        "SELECT u.id, u.is_admin FROM sessions s JOIN users u ON u.id = s.user_id
         WHERE s.token_hash = ?1 AND s.expires_at > ?2",
        params![session, now()],
        |r| {
            Ok(User {
                id: r.get(0)?,
                is_admin: r.get(1)?,
                session: session.to_string(),
            })
        },
    )
    .optional()
}

pub(crate) struct Admin;

impl FromRequestParts<Shared> for Admin {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, app: &Shared) -> Reply<Admin> {
        let user = User::from_request_parts(parts, app).await?;
        if user.is_admin {
            Ok(Admin)
        } else {
            Err(Failure(StatusCode::FORBIDDEN, "administrator only"))
        }
    }
}

/// SQL condition limiting rows to libraries the user (?1) may see.
const VISIBLE: &str = "(EXISTS (SELECT 1 FROM users WHERE id = ?1 AND is_admin)
    OR i.library_id IN (SELECT library_id FROM user_libraries WHERE user_id = ?1))";

pub(crate) fn require_item(db: &Connection, user: &User, item_id: i64) -> Reply<()> {
    let found: bool = db.query_row(
        &format!("SELECT EXISTS (SELECT 1 FROM items i WHERE i.id = ?2 AND {VISIBLE})"),
        params![user.id, item_id],
        |r| r.get(0),
    )?;
    if found { Ok(()) } else { Err(NOT_FOUND) }
}

pub fn router(app: Shared, web_dir: Option<PathBuf>) -> Router {
    let router = Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/api/status", get(status))
        .route("/api/setup", post(setup))
        .route("/api/login", post(login))
        .route("/api/logout", post(logout))
        .route("/api/libraries", get(libraries).post(add_library))
        .route("/api/browse", get(browse))
        .route("/api/settings", get(get_settings).put(put_settings))
        .route("/api/libraries/layout", put(set_layout))
        .route(
            "/api/libraries/{id}",
            put(edit_library).delete(remove_library),
        )
        .route("/api/libraries/{id}/folders", post(add_folder))
        .route(
            "/api/libraries/{id}/folders/{folder}",
            put(change_folder).delete(remove_folder),
        )
        .route("/api/libraries/{id}/scan", post(scan_library))
        .route("/api/items", get(items))
        .route("/api/continue", get(continue_watching))
        .route("/api/collections", get(collections))
        .route("/api/series", get(series))
        .route("/api/items/{id}/progress", put(set_progress))
        .route("/api/items/{id}/file", get(file_info))
        .route("/api/preferences", get(preferences).put(save_preferences))
        .route("/api/watched", post(mark))
        .route("/api/items/{id}/ticket", post(ticket))
        .route("/api/stream/{ticket}", get(stream))
        .route("/api/items/{id}/play", post(start_playing))
        .route("/api/play/{id}", axum::routing::delete(stop_playing))
        .route("/api/hls/{id}/{file}", get(hls))
        .merge(subtitles::routes())
        .merge(appearance::routes())
        .merge(metadata::routes())
        .merge(crate::ratings::routes())
        .merge(shoko::routes())
        .merge(crate::accounts::routes())
        .merge(crate::dashboard::routes())
        .merge(crate::import::routes())
        .merge(crate::playlists::routes())
        .merge(crate::segments::routes())
        .with_state(app);
    let router = match web_dir {
        Some(dir) => router.fallback_service(ServeDir::new(dir)),
        None => router,
    };
    router
        .layer(DefaultBodyLimit::max(64 * 1024))
        // Web files keep stable names, so browsers must revalidate after an update.
        .layer(SetResponseHeaderLayer::if_not_present(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-cache"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static("DENY"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            header::REFERRER_POLICY,
            HeaderValue::from_static("no-referrer"),
        ))
}

pub(crate) fn validate(username: &str, password: &str) -> Reply<()> {
    if username.trim().is_empty() || username.len() > 64 {
        return Err(Failure(
            StatusCode::BAD_REQUEST,
            "username must be 1 to 64 characters",
        ));
    }
    if !(10..=256).contains(&password.len()) {
        return Err(Failure(
            StatusCode::BAD_REQUEST,
            "password must be 10 to 256 characters",
        ));
    }
    Ok(())
}

/// Runs password work off the async threads, refusing when already saturated.
/// The permit moves into the closure, so dropped requests cannot free it early.
pub(crate) async fn password_work<T: Send + 'static>(
    app: &App,
    work: impl FnOnce() -> T + Send + 'static,
) -> Reply<T> {
    let permit = app
        .hashing
        .clone()
        .try_acquire_owned()
        .map_err(|_| Failure(StatusCode::TOO_MANY_REQUESTS, "server is busy, try again"))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        work()
    })
    .await
    .map_err(|_| Failure(StatusCode::INTERNAL_SERVER_ERROR, "internal error"))
}

pub(crate) async fn hash(app: &App, password: String) -> Reply<String> {
    password_work(app, move || auth::hash_password(&password))
        .await?
        .map_err(|_| Failure(StatusCode::INTERNAL_SERVER_ERROR, "internal error"))
}

fn start_session(
    db: &Connection,
    user_id: i64,
    username: String,
    is_admin: bool,
    headers: &HeaderMap,
) -> Reply<Json<Session>> {
    let token = auth::random_hex::<32>();
    db.execute("DELETE FROM sessions WHERE expires_at <= ?1", [now()])?;
    db.execute(
        "INSERT INTO sessions (token_hash, user_id, expires_at, device, seen, public_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            auth::digest(&token),
            user_id,
            now() + auth::SESSION_SECONDS,
            crate::accounts::device_name(
                headers
                    .get(header::USER_AGENT)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default()
            ),
            now(),
            // How the device is named when it is signed out from another.
            auth::random_hex::<8>()
        ],
    )?;
    Ok(Json(Session {
        token,
        username,
        is_admin,
    }))
}

pub(crate) fn throttle(app: &App, key: &str) -> Reply<()> {
    if app
        .attempts
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .allow(key)
    {
        Ok(())
    } else {
        Err(Failure(
            StatusCode::TOO_MANY_REQUESTS,
            "too many attempts, try again later",
        ))
    }
}

async fn status(State(app): State<Shared>) -> Json<Status> {
    Json(Status {
        needs_setup: app.needs_setup(),
    })
}

async fn setup(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<Credentials>,
) -> Reply<Json<Session>> {
    if !app.needs_setup() {
        return Err(Failure(StatusCode::CONFLICT, "setup is already complete"));
    }
    validate(&body.username, &body.password)?;
    let password_hash = hash(&app, body.password).await?;
    let db = app.db();
    // One statement, so two racing requests cannot both create an administrator.
    let created = db.execute(
        "INSERT INTO users (username, password_hash, is_admin)
         SELECT ?1, ?2, 1 WHERE NOT EXISTS (SELECT 1 FROM users)",
        params![body.username, password_hash],
    )?;
    if created == 0 {
        return Err(Failure(StatusCode::CONFLICT, "setup is already complete"));
    }
    start_session(&db, db.last_insert_rowid(), body.username, true, &headers)
}

async fn login(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<Credentials>,
) -> Reply<Json<Session>> {
    if body.username.len() > 64 || body.password.len() > 256 {
        return Err(Failure(
            StatusCode::UNAUTHORIZED,
            "wrong username or password",
        ));
    }
    let key = body.username.to_lowercase();
    throttle(&app, &key)?;
    let found: Option<(i64, String, String, bool)> = app
        .db()
        .query_row(
            "SELECT id, username, password_hash, is_admin FROM users WHERE username = ?1",
            [&body.username],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let stored = found
        .as_ref()
        .map_or_else(|| app.dummy_hash.clone(), |f| f.2.clone());
    let checked = stored.clone();
    let matches =
        password_work(&app, move || auth::verify_password(&body.password, &stored)).await?;
    match found {
        Some((id, username, _, is_admin)) if matches => {
            app.clear_attempts(&key);
            let db = app.db();
            // The password may have been changed while it was being checked.
            let still: bool = db.query_row(
                "SELECT EXISTS (SELECT 1 FROM users WHERE id = ?1 AND password_hash = ?2)",
                params![id, checked],
                |r| r.get(0),
            )?;
            if !still {
                return Err(Failure(
                    StatusCode::UNAUTHORIZED,
                    "wrong username or password",
                ));
            }
            start_session(&db, id, username, is_admin, &headers)
        }
        _ => Err(Failure(
            StatusCode::UNAUTHORIZED,
            "wrong username or password",
        )),
    }
}

async fn logout(State(app): State<Shared>, user: User) -> Reply<StatusCode> {
    app.db().execute(
        "DELETE FROM sessions WHERE token_hash = ?1",
        [&user.session],
    )?;
    Ok(StatusCode::NO_CONTENT)
}

async fn libraries(State(app): State<Shared>, user: User) -> Reply<Json<Vec<Library>>> {
    let db = app.db();
    let mut rows: Vec<Library> = db
        .prepare(
            "SELECT l.id, l.name, l.kind, COALESCE(p.hidden, 0), l.media,
                 EXISTS (SELECT 1 FROM folders WHERE library_id = l.id)
             FROM libraries l
             LEFT JOIN library_prefs p ON p.library_id = l.id AND p.user_id = ?1
             WHERE ?2 OR l.id IN (SELECT library_id FROM user_libraries WHERE user_id = ?1)
             ORDER BY p.position IS NULL, p.position,
                 CASE l.kind WHEN 'movies' THEN 0 WHEN 'tv' THEN 1 WHEN 'anime' THEN 2 ELSE 3 END,
                 l.name",
        )?
        .query_map(params![user.id, user.is_admin], |r| {
            Ok(Library {
                id: r.get(0)?,
                name: r.get(1)?,
                kind: r.get(2)?,
                folders: Vec::new(),
                hidden: r.get(3)?,
                media: r.get(4)?,
                ready: r.get(5)?,
                scanning: false,
            })
        })?
        .collect::<Result<_, _>>()?;
    let busy = app.busy().clone();
    for library in &mut rows {
        library.scanning = busy.contains(&library.id);
    }
    if user.is_admin {
        for library in &mut rows {
            library.folders = folders(&db, library.id)?;
        }
    }
    Ok(Json(rows))
}

fn folders(db: &Connection, library: i64) -> rusqlite::Result<Vec<LibraryFolder>> {
    db.prepare("SELECT id, path FROM folders WHERE library_id = ?1 ORDER BY id")?
        .query_map([library], |r| {
            Ok(LibraryFolder {
                id: r.get(0)?,
                path: r.get(1)?,
            })
        })?
        .collect()
}

fn directory(path: &str) -> Reply<String> {
    std::fs::canonicalize(path.trim())
        .ok()
        .filter(|p| p.is_dir())
        .and_then(|p| p.to_str().map(str::to_owned))
        .ok_or(Failure(StatusCode::BAD_REQUEST, "not a readable directory"))
}

#[derive(Deserialize)]
struct BrowseQuery {
    #[serde(default)]
    path: String,
}

/// Lists sub-folders so an administrator can pick one. Only names of folders
/// are returned, and only to someone who could add any path as a library anyway.
async fn browse(_: Admin, Query(query): Query<BrowseQuery>) -> Reply<Json<Listing>> {
    tokio::task::spawn_blocking(move || listing(query.path.trim()))
        .await
        .map_err(|_| Failure(StatusCode::INTERNAL_SERVER_ERROR, "internal error"))?
        .map(Json)
}

fn listing(wanted: &str) -> Reply<Listing> {
    // The container's media mount is the natural place to start.
    let start = match wanted {
        "" if std::path::Path::new("/media").is_dir() => "/media",
        "" => "/",
        path => path,
    };
    let path = PathBuf::from(directory(start)?);
    let entries = std::fs::read_dir(&path).map_err(|_| {
        Failure(
            StatusCode::BAD_REQUEST,
            "the server is not allowed to read that folder",
        )
    })?;
    let mut folders: Vec<LibraryFolderName> = entries
        .filter_map(Result::ok)
        .filter(|e| e.path().is_dir())
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let path = e.path().to_str()?.to_owned();
            (!name.starts_with('.')).then_some(LibraryFolderName { name, path })
        })
        .collect();
    folders.sort_by_key(|f| f.name.to_lowercase());
    Ok(Listing {
        parent: path.parent().and_then(|p| p.to_str()).map(str::to_owned),
        path: path.to_string_lossy().into_owned(),
        folders,
    })
}

const FOLDER_TAKEN: Failure = Failure(StatusCode::CONFLICT, "that directory is already in use");

/// A trimmed name that no other library has.
fn library_name(db: &Connection, name: &str, own: i64) -> Reply<String> {
    let name = name.trim().to_owned();
    if name.is_empty() || name.len() > 64 {
        return Err(Failure(
            StatusCode::BAD_REQUEST,
            "name must be 1 to 64 characters",
        ));
    }
    let used: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM libraries WHERE name = ?1 COLLATE NOCASE AND id != ?2)",
        params![name, own],
        |r| r.get(0),
    )?;
    if used {
        return Err(Failure(StatusCode::CONFLICT, "that name is already used"));
    }
    Ok(name)
}

fn require_library(db: &Connection, id: i64) -> Reply<String> {
    db.query_row("SELECT kind FROM libraries WHERE id = ?1", [id], |r| {
        r.get(0)
    })
    .optional()?
    .ok_or(NOT_FOUND)
}

const MEDIA_TYPES: [&str; 4] = ["movies", "tv", "anime", "other"];

fn media_type(media: &str) -> Reply<&str> {
    MEDIA_TYPES
        .into_iter()
        .find(|known| *known == media)
        .ok_or(Failure(StatusCode::BAD_REQUEST, "unknown library type"))
}

async fn add_library(
    State(app): State<Shared>,
    _: Admin,
    Json(body): Json<NewLibrary>,
) -> Reply<Json<Library>> {
    let path = directory(&body.path)?;
    let media = media_type(body.media.as_deref().unwrap_or("other"))?.to_owned();
    let mut db = app.db();
    let tx = db.transaction()?;
    let name = library_name(&tx, &body.name, 0)?;
    // The old path column must still hold something unique.
    tx.execute(
        "INSERT INTO libraries (name, path, media) VALUES (?1, ':' || hex(randomblob(16)), ?2)",
        [&name, &media],
    )?;
    let id = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO folders (library_id, path) VALUES (?1, ?2)",
        params![id, path],
    )
    .map_err(|_| FOLDER_TAKEN)?;
    let folders = folders(&tx, id)?;
    tx.commit()?;
    Ok(Json(Library {
        id,
        name,
        kind: "custom".into(),
        media,
        ready: true,
        scanning: false,
        folders,
        hidden: false,
    }))
}

async fn edit_library(
    State(app): State<Shared>,
    _: Admin,
    UrlPath(id): UrlPath<i64>,
    Json(body): Json<LibraryEdit>,
) -> Reply<StatusCode> {
    let db = app.db();
    let kind = require_library(&db, id)?;
    let before: String = db.query_row("SELECT media FROM libraries WHERE id = ?1", [id], |r| {
        r.get(0)
    })?;
    let name = library_name(&db, &body.name, id)?;
    let media = body.media.as_deref().map(media_type).transpose()?;
    if kind != "custom" && media.is_some_and(|m| m != kind) {
        return Err(Failure(
            StatusCode::BAD_REQUEST,
            "the type of this library is fixed",
        ));
    }
    db.execute(
        "UPDATE libraries SET name = ?2, media = COALESCE(?3, media) WHERE id = ?1",
        params![id, name, media],
    )?;
    if media.is_some_and(|m| m != before) {
        metadata::forget(&db, id)?;
        drop(db);
        metadata::fetch_in_background(&app, id);
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn add_folder(
    State(app): State<Shared>,
    _: Admin,
    UrlPath(id): UrlPath<i64>,
    Json(body): Json<Folder>,
) -> Reply<StatusCode> {
    let path = directory(&body.path)?;
    let db = app.db();
    require_library(&db, id)?;
    db.execute(
        "INSERT INTO folders (library_id, path) VALUES (?1, ?2)",
        params![id, path],
    )
    .map_err(|_| FOLDER_TAKEN)?;
    Ok(StatusCode::CREATED)
}

/// Points a folder somewhere else, keeping watch history for files found there.
async fn change_folder(
    State(app): State<Shared>,
    _: Admin,
    UrlPath((id, folder)): UrlPath<(i64, i64)>,
    Json(body): Json<Folder>,
) -> Reply<StatusCode> {
    let path = directory(&body.path)?;
    let changed = app
        .db()
        .execute(
            "UPDATE folders SET path = ?3 WHERE id = ?2 AND library_id = ?1",
            params![id, folder, path],
        )
        .map_err(|_| FOLDER_TAKEN)?;
    if changed == 0 {
        return Err(NOT_FOUND);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Drops items that no longer have any file, and editions nothing refers to.
fn forget_orphans(db: &Connection, library: i64) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM items WHERE library_id = ?1 AND NOT EXISTS
         (SELECT 1 FROM edition_items ei JOIN files f ON f.edition_id = ei.edition_id
          WHERE ei.item_id = items.id)",
        [library],
    )?;
    db.execute(
        "DELETE FROM editions WHERE id NOT IN (SELECT edition_id FROM files)
         AND id NOT IN (SELECT edition_id FROM edition_items)",
        [],
    )?;
    Ok(())
}

/// Forgets what a folder held. Nothing on disk is touched.
async fn remove_folder(
    State(app): State<Shared>,
    _: Admin,
    UrlPath((id, folder)): UrlPath<(i64, i64)>,
) -> Reply<StatusCode> {
    let mut db = app.db();
    let tx = db.transaction()?;
    let removed = tx.execute(
        "DELETE FROM folders WHERE id = ?2 AND library_id = ?1",
        params![id, folder],
    )?;
    if removed == 0 {
        return Err(NOT_FOUND);
    }
    forget_orphans(&tx, id)?;
    tx.commit()?;
    Ok(StatusCode::NO_CONTENT)
}

/// Movies, TV and Anime cannot be removed, only emptied of folders.
async fn remove_library(
    State(app): State<Shared>,
    _: Admin,
    UrlPath(id): UrlPath<i64>,
) -> Reply<StatusCode> {
    let mut db = app.db();
    let tx = db.transaction()?;
    if require_library(&tx, id)? != "custom" {
        return Err(Failure(
            StatusCode::BAD_REQUEST,
            "this library cannot be removed",
        ));
    }
    tx.execute("DELETE FROM libraries WHERE id = ?1", [id])?;
    forget_orphans(&tx, id)?;
    tx.commit()?;
    Ok(StatusCode::NO_CONTENT)
}

async fn set_layout(
    State(app): State<Shared>,
    user: User,
    Json(body): Json<Vec<LayoutEntry>>,
) -> Reply<StatusCode> {
    let mut db = app.db();
    let tx = db.transaction()?;
    tx.execute("DELETE FROM library_prefs WHERE user_id = ?1", [user.id])?;
    for (position, entry) in body.iter().enumerate() {
        let added = tx
            .execute(
                "INSERT INTO library_prefs (user_id, library_id, position, hidden)
                 SELECT ?1, id, ?3, ?4 FROM libraries WHERE id = ?2 AND (?5 OR id IN
                 (SELECT library_id FROM user_libraries WHERE user_id = ?1))",
                params![
                    user.id,
                    entry.id,
                    position as i64,
                    entry.hidden,
                    user.is_admin
                ],
            )
            .map_err(|_| Failure(StatusCode::BAD_REQUEST, "repeated library"))?;
        if added == 0 {
            return Err(NOT_FOUND);
        }
    }
    tx.commit()?;
    Ok(StatusCode::NO_CONTENT)
}

async fn scan_library(
    State(app): State<Shared>,
    _: Admin,
    UrlPath(id): UrlPath<i64>,
) -> Reply<Json<ScanReport>> {
    // A task of its own: closing the page must not throw the scan's work away.
    tokio::spawn(async move {
        let report = run_scan(&app, id).await?;
        metadata::fetch_in_background(&app, id);
        Ok(Json(report))
    })
    .await
    .map_err(|_| Failure(StatusCode::INTERNAL_SERVER_ERROR, "internal error"))?
}

/// Marks a library busy for as long as it lives.
struct Busy<'a>(&'a App, i64);

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.finished(self.1);
    }
}

pub(crate) async fn run_scan(app: &App, id: i64) -> Reply<ScanReport> {
    app.busy().push(id);
    let _busy = Busy(app, id);
    let _one_at_a_time = app.scanning.lock().await;
    let (folders, known) = {
        let db = app.db();
        require_library(&db, id)?;
        (folders(&db, id)?, scan::known(&db, id)?)
    };
    let scanned = folders.clone();
    if folders.is_empty() {
        return Err(Failure(StatusCode::BAD_REQUEST, "no folder chosen yet"));
    }
    let plan = tokio::task::spawn_blocking(move || {
        let roots: Vec<(i64, Option<PathBuf>)> = folders
            .into_iter()
            .map(|f| {
                let stored = PathBuf::from(f.path);
                // A folder that now resolves elsewhere is treated as unreadable.
                let same = std::fs::canonicalize(&stored).is_ok_and(|p| p == stored);
                (f.id, same.then_some(stored))
            })
            .collect();
        scan::plan(&roots, &known)
    })
    .await
    .ok()
    .and_then(Result::ok)
    .ok_or(Failure(
        StatusCode::SERVICE_UNAVAILABLE,
        "library directory is not readable; nothing changed",
    ))?;
    // Folders can be edited while a scan runs; its results may then be stale.
    let mut db = app.db();
    if self::folders(&db, id)? != scanned {
        return Err(Failure(
            StatusCode::CONFLICT,
            "folders changed during the scan; scan again",
        ));
    }
    Ok(scan::apply(&mut db, id, plan)?)
}

const DEFAULT_SCAN_MINUTES: i64 = 60;

pub(crate) fn settings(db: &Connection) -> rusqlite::Result<ServerSettings> {
    let stored = db
        .query_row(
            "SELECT value FROM settings WHERE key = 'scan_minutes'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(ServerSettings {
        scan_minutes: stored.unwrap_or(DEFAULT_SCAN_MINUTES),
        sync_appearance: appearance::synced(db)?,
        find_intros: crate::segments::wanted(db)?,
    })
}

async fn get_settings(State(app): State<Shared>, _: Admin) -> Reply<Json<ServerSettings>> {
    Ok(Json(settings(&app.db())?))
}

async fn put_settings(
    State(app): State<Shared>,
    _: Admin,
    Json(body): Json<ServerSettings>,
) -> Reply<StatusCode> {
    // A week at most; anything shorter than five minutes would never let disks rest.
    if body.scan_minutes != 0 && !(5..=10_080).contains(&body.scan_minutes) {
        return Err(Failure(
            StatusCode::BAD_REQUEST,
            "choose 0 (off) or 5 to 10080 minutes",
        ));
    }
    app.db().execute(
        "INSERT INTO settings (key, value) VALUES ('scan_minutes', ?1)
         ON CONFLICT DO UPDATE SET value = excluded.value",
        [body.scan_minutes],
    )?;
    app.db().execute(
        "INSERT INTO settings (key, value) VALUES ('sync_appearance', ?1)
         ON CONFLICT DO UPDATE SET value = excluded.value",
        [body.sync_appearance],
    )?;
    app.db().execute(
        "INSERT INTO settings (key, value) VALUES ('find_intros', ?1)
         ON CONFLICT DO UPDATE SET value = excluded.value",
        [body.find_intros],
    )?;
    Ok(StatusCode::NO_CONTENT)
}

/// Scans every library that has a folder. One failing does not stop the rest.
pub async fn scan_all(app: &Shared) {
    let ids: rusqlite::Result<Vec<i64>> = app
        .db()
        .prepare("SELECT DISTINCT library_id FROM folders ORDER BY library_id")
        .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect());
    for id in ids.unwrap_or_default() {
        if let Err(Failure(_, why)) = run_scan(app, id).await {
            eprintln!("automatic scan of library {id}: {why}");
        }
        metadata::fetch_library(app, id, false).await;
    }
}

/// Runs for the life of the server. The setting is re-read every minute, and
/// the first scan comes a minute after start.
pub async fn scan_on_schedule(app: Shared) {
    let mut last: Option<Instant> = None;
    loop {
        tokio::time::sleep(Duration::from_secs(60)).await;
        app.conversions()
            .retain(|_, c| c.used.elapsed() < play::IDLE);
        let minutes = settings(&app.db()).map_or(0, |s| s.scan_minutes);
        let due = last.is_none_or(|at| at.elapsed().as_secs() >= minutes as u64 * 60);
        if minutes > 0 && due {
            last = Some(Instant::now());
            scan_all(&app).await;
        }
    }
}

/// One row per item, preferring an edition whose file is present.
const ITEMS: &str = "FROM items i
    JOIN edition_items ei ON ei.item_id = i.id
    LEFT JOIN watched w ON w.item_id = i.id AND w.user_id = ?1
    LEFT JOIN resume r ON r.edition_id = ei.edition_id AND r.user_id = ?1
    LEFT JOIN item_meta m ON m.item_id = i.id
    LEFT JOIN show_meta s ON s.library_id = i.library_id AND s.series = COALESCE(m.show, i.series)
    WHERE EXISTS (SELECT 1 FROM files f WHERE f.edition_id = ei.edition_id AND f.present)
    AND NOT EXISTS (SELECT 1 FROM user_prefs p
        WHERE p.user_id = ?1 AND p.hide_filler AND m.filler)";

#[derive(Deserialize)]
struct ItemQuery {
    library_id: Option<i64>,
    #[serde(default)]
    offset: i64,
    limit: Option<i64>,
    /// `title` (default), `title_desc`, `added` or `added_desc`.
    #[serde(default)]
    sort: String,
    #[serde(default)]
    unwatched: bool,
    /// One entry per show in TV and anime libraries.
    #[serde(default)]
    group: bool,
    /// Only the episodes of this show.
    series: Option<String>,
    /// Only films and shows whose name contains this.
    search: Option<String>,
    /// Only the films of this collection, oldest first.
    collection: Option<String>,
    /// Only what is in this playlist of the viewer's own, in its order.
    playlist: Option<i64>,
}

async fn items(
    State(app): State<Shared>,
    user: User,
    Query(query): Query<ItemQuery>,
) -> Reply<Json<Page<Item>>> {
    let db = app.db();
    let unwatched = if query.unwatched {
        " AND COALESCE(w.watched, 0) = 0"
    } else {
        ""
    };
    // Only TV and anime folders are shows; a film's folder is just a folder.
    const SHOW: &str = "(CASE WHEN (SELECT media FROM libraries WHERE id = i.library_id)
        IN ('tv', 'anime') THEN COALESCE(m.show, i.series) END)";
    let grouped = query.group && query.series.is_none();
    let key = if grouped {
        format!("COALESCE(i.library_id || '/' || {SHOW}, i.id)")
    } else {
        "i.id".to_string()
    };
    // Fixed strings only: the request never reaches the SQL. Ids grow as files
    // are discovered, so they are the order items were added.
    const NAME: &str = "COALESCE(CASE WHEN {SHOW} IS NULL THEN m.title
        ELSE COALESCE(s.title, {SHOW}) END, i.title)";
    let named = NAME.replace("{SHOW}", SHOW);
    let name = format!("{named} COLLATE NOCASE");
    // A number, so safe to write into the statement.
    let listed = query.playlist.map_or_else(String::new, |id| {
        format!(
            " AND i.id IN (SELECT pi.item_id FROM playlist_items pi
             JOIN playlists p ON p.id = pi.playlist_id
             WHERE p.id = {id} AND p.user_id = ?1)"
        )
    });
    let from = format!(
        "{ITEMS} AND {VISIBLE} AND (?2 IS NULL OR i.library_id = ?2)
         AND (?3 IS NULL OR COALESCE(m.show, i.series) = ?3)
         AND (?4 IS NULL OR m.collection = ?4)
         AND (?5 IS NULL OR instr(lower({named}), lower(?5)) > 0){unwatched}{listed}"
    );
    // Episodes follow their numbers; any without one come last.
    const EPISODE: &str = "m.season IS NULL, m.season, m.episode, i.title COLLATE NOCASE, i.id";
    let order = match query.sort.as_str() {
        _ if query.playlist.is_some() => format!(
            "(SELECT position FROM playlist_items
             WHERE playlist_id = {} AND item_id = i.id)",
            query.playlist.unwrap_or_default()
        ),
        _ if query.collection.is_some() => "m.year, i.title COLLATE NOCASE, i.id".to_string(),
        "title_desc" => {
            format!("{name} DESC, m.season DESC, m.episode DESC, i.title COLLATE NOCASE DESC, i.id")
        }
        "added" => "MIN(i.id)".to_string(),
        "added_desc" => "MAX(i.id) DESC".to_string(),
        _ => format!("{name}, {EPISODE}"),
    };
    let total = db.query_row(
        &format!("SELECT COUNT(DISTINCT {key}) {from}"),
        params![
            user.id,
            query.library_id,
            query.series,
            query.collection,
            query.search
        ],
        |r| r.get(0),
    )?;
    let (title, episodes, unwatched_count, details) = if grouped {
        (
            format!(
                "CASE WHEN {SHOW} IS NULL THEN COALESCE(m.title, i.title)
                 ELSE COALESCE(s.title, {SHOW}) END"
            ),
            format!("CASE WHEN {SHOW} IS NULL THEN 0 ELSE COUNT(DISTINCT i.id) END"),
            "COUNT(DISTINCT CASE WHEN COALESCE(w.watched, 0) = 0 THEN i.id END)".to_string(),
            format!(
                "CASE WHEN {SHOW} IS NULL THEN m.poster ELSE s.poster END,
                 CASE WHEN {SHOW} IS NULL THEN m.year ELSE s.year END, NULL, NULL, NULL"
            ),
        )
    } else {
        (
            "COALESCE(m.title, i.title)".to_string(),
            "0".to_string(),
            "0".to_string(),
            "m.poster, m.year, m.season, m.episode, m.season_title".to_string(),
        )
    };
    let sql = format!(
        "SELECT i.id, i.library_id, {title}, {SHOW}, COALESCE(MAX(r.position_ms), 0), COALESCE(w.watched, 0), {episodes}, {unwatched_count}, {details}, COALESCE(MAX(r.duration_ms), 0)
         {from} GROUP BY {key} ORDER BY {order} LIMIT ?6 OFFSET ?7"
    );
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    let items = db
        .prepare(&sql)?
        .query_map(
            params![
                user.id,
                query.library_id,
                query.series,
                query.collection,
                query.search,
                limit,
                query.offset.max(0)
            ],
            |r| {
                Ok(Item {
                    id: r.get(0)?,
                    library_id: r.get(1)?,
                    title: r.get(2)?,
                    series: r.get(3)?,
                    position_ms: r.get(4)?,
                    watched: r.get(5)?,
                    episodes: r.get(6)?,
                    unwatched: r.get(7)?,
                    poster: r.get(8)?,
                    year: r.get(9)?,
                    season: r.get(10)?,
                    episode: r.get(11)?,
                    season_title: r.get(12)?,
                    duration_ms: r.get(13)?,
                })
            },
        )?
        .collect::<Result<_, _>>()?;
    Ok(Json(Page { items, total }))
}

const CONTINUE: usize = 20;

/// What was left part-way, and the next episode of shows being followed, most
/// recently watched first.
async fn continue_watching(State(app): State<Shared>, user: User) -> Reply<Json<Vec<Item>>> {
    const SHOW: &str = "(CASE WHEN (SELECT media FROM libraries WHERE id = i.library_id)
        IN ('tv', 'anime') THEN COALESCE(m.show, i.series) END)";
    // Only what this viewer has touched, and the rest of those shows, is read:
    // not the whole library. Shows' episodes come in order, so "the next one"
    // is simply what follows.
    let sql = format!(
        "WITH touched(id) AS (
             SELECT item_id FROM watched WHERE user_id = ?1
             UNION SELECT e.item_id FROM resume p
                 JOIN edition_items e ON e.edition_id = p.edition_id WHERE p.user_id = ?1),
         shows(library, name) AS (
             SELECT t.library_id, COALESCE(n.show, t.series) FROM touched
                 JOIN items t ON t.id = touched.id
                 LEFT JOIN item_meta n ON n.item_id = t.id),
         wanted(id) AS (
             SELECT id FROM touched
             UNION SELECT t.id FROM shows JOIN items t
                 ON t.library_id = shows.library AND t.series = shows.name
             UNION SELECT n.item_id FROM item_meta n
                 WHERE n.show IN (SELECT name FROM shows))
         SELECT i.id, i.library_id, COALESCE(s.title, m.title, i.title), {SHOW},
           COALESCE(s.poster, m.poster), COALESCE(s.year, m.year), m.season, m.episode,
           COALESCE(w.watched, 0), COALESCE(MAX(r.position_ms), 0),
           MAX(COALESCE(w.updated_at, 0), COALESCE(MAX(r.updated_at), 0)),
           COALESCE(MAX(r.duration_ms), 0)
         {ITEMS} AND {VISIBLE} AND i.id IN (SELECT id FROM wanted)
         GROUP BY i.id
         ORDER BY i.library_id, {SHOW}, m.season IS NULL, m.season, m.episode,
           i.title COLLATE NOCASE"
    );
    let rows: Vec<(Item, i64)> = app
        .db()
        .prepare(&sql)?
        .query_map([user.id], |r| {
            let watched: bool = r.get(8)?;
            let item = Item {
                id: r.get(0)?,
                library_id: r.get(1)?,
                title: r.get(2)?,
                series: r.get(3)?,
                poster: r.get(4)?,
                year: r.get(5)?,
                season: r.get(6)?,
                episode: r.get(7)?,
                watched,
                position_ms: if watched { 0 } else { r.get(9)? },
                episodes: 0,
                unwatched: 0,
                season_title: None,
                duration_ms: r.get(11)?,
            };
            Ok((item, r.get(10)?))
        })?
        .collect::<Result<_, _>>()?;

    let mut found: Vec<(i64, Item)> = Vec::new();
    for group in rows.chunk_by(|a, b| {
        a.0.series.is_some() && (a.0.library_id, &a.0.series) == (b.0.library_id, &b.0.series)
    }) {
        // The most recently touched episode says where the viewer is.
        let Some((last, (item, at))) = group
            .iter()
            .enumerate()
            // Progress saved before times were kept has none, and ranks last.
            .filter(|(_, (item, at))| *at > 0 || item.position_ms > 0)
            .max_by_key(|(_, (_, at))| *at)
        else {
            continue;
        };
        let next = if item.position_ms > 0 {
            Some(item)
        } else if item.watched {
            group[last + 1..].iter().map(|g| &g.0).find(|i| !i.watched)
        } else {
            None
        };
        if let Some(next) = next {
            found.push((*at, next.clone()));
        }
    }
    found.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    Ok(Json(
        found.into_iter().take(CONTINUE).map(|(_, i)| i).collect(),
    ))
}

#[derive(Deserialize)]
struct CollectionQuery {
    library_id: i64,
}

/// Collections with at least two films here: one film alone is not a set.
async fn collections(
    State(app): State<Shared>,
    user: User,
    Query(query): Query<CollectionQuery>,
) -> Reply<Json<Vec<Collection>>> {
    let db = app.db();
    let sql = format!(
        "SELECT m.collection, MAX(m.collection_poster), COUNT(DISTINCT COALESCE(m.tmdb_id, i.id))
         {ITEMS} AND {VISIBLE} AND i.library_id = ?2 AND m.collection != ''
         GROUP BY m.collection HAVING COUNT(DISTINCT COALESCE(m.tmdb_id, i.id)) > 1
         ORDER BY m.collection COLLATE NOCASE"
    );
    let rows = db
        .prepare(&sql)?
        .query_map(params![user.id, query.library_id], |r| {
            Ok(Collection {
                name: r.get(0)?,
                poster: r.get(1)?,
                films: r.get(2)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(Json(rows))
}

async fn series(State(app): State<Shared>, user: User) -> Reply<Json<Vec<SeriesCount>>> {
    let db = app.db();
    let sql = format!(
        "SELECT i.series, COUNT(DISTINCT i.id), COUNT(DISTINCT CASE WHEN COALESCE(w.watched, 0) = 0 THEN i.id END), i.library_id
         {ITEMS} AND {VISIBLE} AND i.series IS NOT NULL
         GROUP BY i.library_id, i.series ORDER BY i.series"
    );
    let rows = db
        .prepare(&sql)?
        .query_map([user.id], |r| {
            Ok(SeriesCount {
                series: r.get(0)?,
                total: r.get(1)?,
                unwatched: r.get(2)?,
                library_id: r.get(3)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(Json(rows))
}

/// The ratings this viewer has turned off: IMDb's, Rotten Tomatoes', others.
pub(crate) fn hidden_ratings(db: &Connection, user: i64) -> rusqlite::Result<(bool, bool, bool)> {
    let found = preferences_of(db, user, |_| Skip::Ask)?;
    Ok((
        found.hide_imdb,
        found.hide_tomatoes,
        found.hide_other_ratings,
    ))
}

async fn preferences(State(app): State<Shared>, user: User) -> Reply<Json<Preferences>> {
    let skip = |text: String| match text.as_str() {
        "never" => Skip::Never,
        "automatic" => Skip::Automatic,
        _ => Skip::Ask,
    };
    Ok(Json(preferences_of(&app.db(), user.id, skip)?))
}

fn preferences_of(
    db: &Connection,
    user: i64,
    skip: impl Fn(String) -> Skip,
) -> rusqlite::Result<Preferences> {
    let stored = db
        .query_row(
            "SELECT hide_filler, skip_intro, skip_credits, hide_imdb, hide_tomatoes,
               hide_other_ratings FROM user_prefs WHERE user_id = ?1",
            [user],
            |r| {
                Ok(Preferences {
                    hide_filler: r.get(0)?,
                    skip_intro: skip(r.get(1)?),
                    skip_credits: skip(r.get(2)?),
                    hide_imdb: r.get(3)?,
                    hide_tomatoes: r.get(4)?,
                    hide_other_ratings: r.get(5)?,
                })
            },
        )
        .optional()?;
    Ok(stored.unwrap_or_default())
}

async fn save_preferences(
    State(app): State<Shared>,
    user: User,
    Json(body): Json<Preferences>,
) -> Reply<StatusCode> {
    let skip = |choice| match choice {
        Skip::Never => "never",
        Skip::Ask => "ask",
        Skip::Automatic => "automatic",
    };
    app.db().execute(
        "INSERT INTO user_prefs (user_id, hide_filler, skip_intro, skip_credits, hide_imdb,
             hide_tomatoes, hide_other_ratings)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT DO UPDATE SET hide_filler = excluded.hide_filler,
             skip_intro = excluded.skip_intro, skip_credits = excluded.skip_credits,
             hide_imdb = excluded.hide_imdb, hide_tomatoes = excluded.hide_tomatoes,
             hide_other_ratings = excluded.hide_other_ratings",
        params![
            user.id,
            body.hide_filler,
            skip(body.skip_intro),
            skip(body.skip_credits),
            body.hide_imdb,
            body.hide_tomatoes,
            body.hide_other_ratings
        ],
    )?;
    if body.hide_filler {
        crate::filler::update_all(&app);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// What is in the file, for its page. Reading it also gets Play ready.
async fn file_info(
    State(app): State<Shared>,
    user: User,
    UrlPath(id): UrlPath<i64>,
) -> Reply<Json<FileInfo>> {
    let path = media_path(&app, &user.session, id).await?;
    let size = tokio::fs::metadata(&path)
        .await
        .map_or(0, |m| m.len() as i64);
    let probe = app.probe(&path).await.unwrap_or_default();
    Ok(Json(FileInfo {
        duration_ms: probe.duration_ms,
        size,
        video: probe.picture(),
        audio: probe.audio_tracks,
        subtitles: probe.subtitle_tracks,
    }))
}

async fn set_progress(
    State(app): State<Shared>,
    user: User,
    UrlPath(id): UrlPath<i64>,
    Json(body): Json<Progress>,
) -> Reply<StatusCode> {
    if body.position_ms < 0 {
        return Err(Failure(
            StatusCode::BAD_REQUEST,
            "position cannot be negative",
        ));
    }
    let mut db = app.db();
    require_item(&db, &user, id)?;
    let tx = db.transaction()?;
    tx.execute(
        "INSERT INTO watched (user_id, item_id, watched, updated_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT DO UPDATE SET watched = excluded.watched, updated_at = excluded.updated_at",
        params![user.id, id, body.watched, now_ms()],
    )?;
    tx.execute(
        "INSERT INTO resume (user_id, edition_id, position_ms, updated_at, duration_ms)
         SELECT ?1, edition_id, ?3, ?4, ?5 FROM edition_items WHERE item_id = ?2
         ON CONFLICT DO UPDATE SET position_ms = excluded.position_ms,
             duration_ms = CASE WHEN excluded.duration_ms > 0
                 THEN excluded.duration_ms ELSE duration_ms END,
             updated_at = excluded.updated_at",
        params![
            user.id,
            id,
            body.position_ms,
            now_ms(),
            body.duration_ms.max(0)
        ],
    )?;
    tx.commit()?;
    drop(db);
    if let Some(playing) = app.playing().get_mut(&user.session)
        && playing.item_id == id
    {
        playing.seen = Instant::now();
        // Finishing resets the saved place, not where the viewer is.
        if body.position_ms > 0 {
            playing.position_ms = body.position_ms;
        }
        if body.duration_ms > 0 {
            playing.duration_ms = body.duration_ms;
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Marks many at once, for someone moving over from another server. Only what
/// the viewer is shown is touched, so hidden filler stays as it was.
async fn mark(State(app): State<Shared>, user: User, Json(body): Json<Marks>) -> Reply<StatusCode> {
    const SHOW: &str = "COALESCE(m.show, i.series)";
    let mut db = app.db();
    let tx = db.transaction()?;
    let mut ids = std::collections::BTreeSet::new();
    {
        let mut one = tx.prepare(&format!("SELECT i.id {ITEMS} AND {VISIBLE} AND i.id = ?2"))?;
        for item in &body.items {
            for id in one.query_map(params![user.id, item], |r| r.get::<_, i64>(0))? {
                ids.insert(id?);
            }
        }
        let mut show = tx.prepare(&format!(
            "SELECT i.id {ITEMS} AND {VISIBLE} AND i.library_id = ?2 AND {SHOW} = ?3"
        ))?;
        for name in &body.shows {
            let found = params![user.id, name.library, name.series];
            for id in show.query_map(found, |r| r.get::<_, i64>(0))? {
                ids.insert(id?);
            }
        }
    }
    let now = now_ms();
    for id in ids {
        if body.watched {
            tx.execute(
                "INSERT INTO watched (user_id, item_id, watched, updated_at) VALUES (?1, ?2, 1, ?3)
                 ON CONFLICT DO UPDATE SET watched = 1, updated_at = excluded.updated_at",
                params![user.id, id, now],
            )?;
        } else {
            // As if never started.
            tx.execute(
                "DELETE FROM watched WHERE user_id = ?1 AND item_id = ?2",
                params![user.id, id],
            )?;
            tx.execute(
                "INSERT INTO unmarked (user_id, item_id, at) VALUES (?1, ?2, ?3)
                 ON CONFLICT DO UPDATE SET at = excluded.at",
                params![user.id, id, now],
            )?;
        }
        tx.execute(
            "DELETE FROM resume WHERE user_id = ?1 AND edition_id IN
                 (SELECT edition_id FROM edition_items WHERE item_id = ?2)",
            params![user.id, id],
        )?;
    }
    tx.commit()?;
    Ok(StatusCode::NO_CONTENT)
}

async fn ticket(
    State(app): State<Shared>,
    user: User,
    UrlPath(id): UrlPath<i64>,
) -> Reply<Json<StreamTicket>> {
    require_item(&app.db(), &user, id)?;
    let token = auth::random_hex::<32>();
    let mut tickets = app.tickets.lock().unwrap_or_else(|e| e.into_inner());
    tickets.retain(|_, t| t.expires_at > now());
    tickets.insert(
        token.clone(),
        Ticket {
            session: user.session,
            item_id: id,
            expires_at: now() + TICKET_SECONDS,
            fonts: Vec::new(),
        },
    );
    Ok(Json(StreamTicket {
        url: format!("/api/stream/{token}"),
    }))
}

/// The item's file, provided the session may still see it. Resolved and
/// checked to be inside its library folder.
pub(crate) async fn media_path(app: &App, session: &str, item_id: i64) -> Reply<PathBuf> {
    {
        let db = app.db();
        let user = user_for(&db, session)?.ok_or(NOT_FOUND)?;
        require_item(&db, &user, item_id)?;
    }
    file_of(app, item_id).await
}

/// Where an item's file is, for the server's own work: nobody's permission is
/// checked here.
pub(crate) async fn file_of(app: &App, item_id: i64) -> Reply<PathBuf> {
    let (root, relative) = {
        let db = app.db();
        db.query_row(
            "SELECT fo.path, f.rel_path FROM edition_items ei
             JOIN files f ON f.edition_id = ei.edition_id AND f.present
             JOIN folders fo ON fo.id = f.folder_id
             WHERE ei.item_id = ?1 ORDER BY f.id LIMIT 1",
            [item_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
        .ok_or(NOT_FOUND)?
    };
    // Re-check after resolving links: the tree may have changed since the scan.
    let stored = PathBuf::from(root);
    let root = tokio::fs::canonicalize(&stored)
        .await
        .map_err(|_| NOT_FOUND)?;
    if root != stored {
        return Err(NOT_FOUND);
    }
    let path = tokio::fs::canonicalize(root.join(relative))
        .await
        .map_err(|_| NOT_FOUND)?;
    if !path.starts_with(&root) {
        return Err(NOT_FOUND);
    }
    Ok(path)
}

/// How much is kept before the resume point, so it is possible to step back.
const REWIND_MS: i64 = 10_000;
const MAX_CONVERSIONS: usize = 3;

/// Read in large pieces: a disk or share is slow when asked a little at a time.
const CHUNK: usize = 1024 * 1024;

/// A place among the conversions, held until this one has started or failed.
struct Starting<'a> {
    app: &'a App,
    user: i64,
}

impl<'a> Starting<'a> {
    fn claim(app: &'a App, user: i64) -> Reply<Self> {
        let mut running = app.conversions();
        // One per viewer: starting another ends the last.
        running.retain(|_, c| c.user_id != user && c.used.elapsed() < play::IDLE);
        let mut starting = app.starting.lock().unwrap_or_else(|e| e.into_inner());
        if running.len() + starting.len() >= MAX_CONVERSIONS {
            return Err(Failure(
                StatusCode::TOO_MANY_REQUESTS,
                "the server is already converting for other viewers",
            ));
        }
        starting.push(user);
        Ok(Self { app, user })
    }
}

impl Drop for Starting<'_> {
    fn drop(&mut self) {
        let mut starting = self.app.starting.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(at) = starting.iter().position(|id| *id == self.user) {
            starting.swap_remove(at);
        }
    }
}

/// The ways to convert a picture, best first. HDR is brought down properly by
/// either before any way that leaves its colours wrong.
async fn conversions_of_the_picture(hdr: bool) -> Vec<Option<(Encoder, bool)>> {
    let best = crate::encoder::best().await;
    let mut ways = vec![best];
    if ways[0] != Encoder::Software {
        ways.push(Encoder::Software);
    }
    let tones: &[bool] = if hdr { &[true, false] } else { &[false] };
    tones
        .iter()
        .flat_map(|tone| ways.iter().map(move |way| Some((way.clone(), *tone))))
        .collect()
}

async fn start_playing(
    State(app): State<Shared>,
    user: User,
    UrlPath(id): UrlPath<i64>,
    Json(body): Json<PlayRequest>,
) -> Reply<Json<PlayInfo>> {
    let path = media_path(&app, &user.session, id).await?;
    let began = Instant::now();
    let mut probe = app.probe(&path).await;
    // The sound and subtitles this viewer picked before, if this file has them.
    let wanted = subtitles::chosen(&app.db(), user.id, id)?;
    let default_audio = probe.as_ref().map_or(0, |p| p.audio_track);
    if let Some(p) = probe.as_mut() {
        let video = path.clone();
        let found = tokio::task::spawn_blocking(move || subtitles::beside(&video))
            .await
            .unwrap_or_default();
        p.subtitle_tracks
            .extend(found.into_iter().map(|(_, track)| track));
    }
    let mut subtitle_track = None;
    if let Some(p) = probe.as_mut() {
        if let Some(track) = wanted
            .audio
            .as_ref()
            .and_then(|name| play::matching(&p.audio_tracks, name))
        {
            p.use_audio(track);
        }
        subtitle_track = match &wanted.subtitle {
            Some(name) => play::matching(&p.subtitle_tracks, name),
            None => p
                .subtitle_tracks
                .iter()
                .find(|t| t.default || t.forced)
                .map(|t| t.number),
        };
    }
    // One line per start, without the file's name, to show where time goes.
    let what = probe
        .as_ref()
        .map_or_else(|| "unreadable by ffprobe".to_string(), |p| p.summary());
    let examined = began.elapsed().as_secs_f32();
    let duration_ms = probe.as_ref().map_or(0, |p| p.duration_ms);
    let fonts = probe.as_ref().map_or_else(Vec::new, |p| p.fonts.clone());
    // A browser playing the file itself would use its default track.
    // Containers no browser opens are repackaged at once, without trying first.
    let foreign = path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        ["avi", "wmv", "flv", "mpg", "mpeg", "ts", "m2ts"]
            .iter()
            .any(|other| e.eq_ignore_ascii_case(other))
    });
    let picture = probe.as_ref().is_some_and(|p| {
        body.transcode && p.video.is_some() || p.video_needs_converting(body.plays.as_deref())
    });
    let converting = body.convert
        || picture
        || foreign && probe.is_some()
        || probe
            .as_ref()
            .is_some_and(|p| p.audio_needs_converting() || p.audio_track != default_audio);
    let ticket = {
        let Json(ticket) = ticket(State(app.clone()), user.clone(), UrlPath(id)).await?;
        ticket.url
    };
    app.allow_fonts(&ticket, &fonts);
    let chapters = probe.as_ref().map_or(&[][..], |p| &p.chapters[..]);
    let segments = crate::segments::combined(&app.db(), id, chapters)?;
    let listing = PlayInfo {
        segments,
        how: "Playing the file as it is.".into(),
        url: ticket.clone(),
        converted: None,
        offset_ms: 0,
        duration_ms,
        audio: probe
            .as_ref()
            .map_or_else(Vec::new, |p| p.audio_tracks.clone()),
        subtitles: probe
            .as_ref()
            .map_or_else(Vec::new, |p| p.subtitle_tracks.clone()),
        audio_track: probe.as_ref().map_or(0, |p| p.audio_track),
        subtitle_track,
        subtitle_url: ticket.replacen("/api/stream/", "/api/subtitles/", 1),
        fonts,
    };
    let began_watching = |how: &str| {
        app.playing().insert(
            user.session.clone(),
            crate::dashboard::Playing {
                user_id: user.id,
                item_id: id,
                how: how.into(),
                position_ms: body.start_ms.max(0),
                duration_ms,
                seen: Instant::now(),
            },
        );
    };
    if !converting {
        began_watching(&listing.how);
        eprintln!("play: {what}; sent as it is; examined in {examined:.1}s");
        return Ok(Json(listing));
    }
    let probe = probe.ok_or(Failure(
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
        "the server cannot convert this file",
    ))?;
    // One start at a time for each viewer, and a place held while it starts.
    let turn = app.one_at_a_time(std::path::Path::new(&format!("play:{}", user.id)));
    let _turn = turn.lock().await;
    let _place = Starting::claim(&app, user.id)?;
    let offset_ms = (body.start_ms - REWIND_MS).max(0);
    let mut attempts = match picture {
        true => conversions_of_the_picture(probe.hdr).await,
        false => vec![None],
    };
    // If repackaging fails, converting the picture may still work.
    let mut last_resort = !picture && probe.video.is_some();
    let converting_from = Instant::now();
    let mut started = None;
    let mut encoder = None;
    let mut token = String::new();
    while started.is_none() {
        if attempts.is_empty() {
            if !std::mem::take(&mut last_resort) {
                break;
            }
            attempts = conversions_of_the_picture(probe.hdr).await;
        }
        let attempt = attempts.remove(0);
        // A folder of its own, as a failed attempt is still being cleared away.
        token = auth::random_hex::<32>();
        started = play::start(
            &path,
            app.transcode_dir.join(&token),
            &probe,
            offset_ms,
            user.id,
            user.session.clone(),
            id,
            attempt
                .as_ref()
                .map(|(encoder, tonemap)| (encoder, *tonemap)),
        )
        .await;
        if started.is_some() && probe.hdr && attempt.as_ref().is_some_and(|(_, tone)| !tone) {
            eprintln!("play: HDR could not be tone-mapped; colours will look washed out");
        }
        encoder = attempt.map(|(encoder, _)| encoder);
    }
    eprintln!(
        "play: {what}; converted{}; examined in {examined:.1}s; first piece {} after {:.1}s",
        encoder.as_ref().map_or(String::new(), |e| format!(
            ", picture too, using {}",
            e.name()
        )),
        if started.is_some() { "ready" } else { "failed" },
        converting_from.elapsed().as_secs_f32()
    );
    let conversion = started.ok_or(Failure(
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
        "the server could not convert this file",
    ))?;
    app.conversions().insert(token.clone(), conversion);
    let how = match &encoder {
        Some(e) => format!("Converting the picture and sound using {}.", e.name()),
        None => "Converting the sound only; the picture is untouched.".into(),
    };
    began_watching(&how);
    Ok(Json(PlayInfo {
        how,
        url: format!("/api/hls/{token}/index.m3u8"),
        converted: Some(token),
        offset_ms,
        ..listing
    }))
}

async fn stop_playing(
    State(app): State<Shared>,
    user: User,
    UrlPath(id): UrlPath<String>,
) -> StatusCode {
    let mut running = app.conversions();
    if running.get(&id).is_some_and(|c| c.user_id == user.id) {
        running.remove(&id);
    }
    StatusCode::NO_CONTENT
}

/// Serves a conversion's files. The id is the credential, as for stream tickets.
async fn hls(
    State(app): State<Shared>,
    UrlPath((id, file)): UrlPath<(String, String)>,
    request: Request,
) -> Reply<Response> {
    let kind = play::content_type(&file).ok_or(NOT_FOUND)?;
    let (session, item_id, dir) = {
        let mut running = app.conversions();
        let conversion = running.get_mut(&id).ok_or(NOT_FOUND)?;
        conversion.used = Instant::now();
        (
            conversion.session.clone(),
            conversion.item_id,
            conversion.dir.clone(),
        )
    };
    {
        let db = app.db();
        let user = user_for(&db, &session)?.ok_or(NOT_FOUND)?;
        require_item(&db, &user, item_id)?;
    }
    let mut response = ServeFile::new(dir.join(file))
        .with_buf_chunk_size(CHUNK)
        .oneshot(request)
        .await
        .expect("infallible")
        .into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    // The desktop client's player loads these from another origin.
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    Ok(response)
}

/// A ticket works only while its session and library access are still valid.
async fn stream(
    State(app): State<Shared>,
    UrlPath(token): UrlPath<String>,
    request: Request,
) -> Reply<Response> {
    let (path, _) = app.ticketed(&token).await?;
    let mut response = ServeFile::new(path)
        .with_buf_chunk_size(CHUNK)
        .oneshot(request)
        .await
        .expect("infallible")
        .into_response();
    // The desktop client's player asks from another origin, for subtitles' sake.
    response.headers_mut().insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    Ok(response)
}
