//! What the server is doing, for its administrator: who is watching and how,
//! what is in the libraries, and copies of the database.
//!
//! A copy holds everything the server knows, including password hashes and any
//! Shoko key, so only the administrator may make or fetch one.

use crate::api::{Admin, App, Failure, NOT_FOUND, Reply, Shared, User};
use crate::db;
use axum::extract::{Path as UrlPath, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use fenrir_domain::api::{Backup, Dashboard, LibrarySize, StreamTicket, Watching};
use rusqlite::{Connection, OpenFlags, params};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tower::ServiceExt;
use tower_http::services::ServeFile;

/// A viewer not heard from for this long has stopped, or left it paused.
const GONE: Duration = Duration::from_secs(300);
/// How many of the automatic daily copies are kept.
const KEPT: usize = 7;
const DAY: i64 = 24 * 3600;
const RESTORE: &str = "restore.db";

/// What one signed-in device is playing.
pub struct Playing {
    pub user_id: i64,
    pub item_id: i64,
    pub how: String,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub seen: Instant,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/dashboard", get(dashboard))
        .route("/api/watching", delete(left))
        .route("/api/backups", post(make))
        .route("/api/backups/{name}/download", post(allow_download))
        .route("/api/backups/{name}/restore", post(restore))
        .route("/api/restore", delete(keep_current))
        .route("/api/download/{token}", get(download))
}

/// The player has been closed.
async fn left(State(app): State<Shared>, user: User) -> StatusCode {
    app.playing().remove(&user.session);
    StatusCode::NO_CONTENT
}

fn who_is_watching(app: &App) -> rusqlite::Result<Vec<Watching>> {
    let playing: Vec<(String, i64, i64, String, i64, i64, u64)> = {
        let mut playing = app.playing();
        playing.retain(|_, p| p.seen.elapsed() < GONE);
        playing
            .iter()
            .map(|(session, p)| {
                let idle = p.seen.elapsed().as_secs();
                let how = p.how.clone();
                let at = (p.position_ms, p.duration_ms);
                (session.clone(), p.user_id, p.item_id, how, at.0, at.1, idle)
            })
            .collect()
    };
    let db = app.db();
    let mut found = Vec::new();
    for (session, user, item, how, position_ms, duration_ms, idle) in playing {
        // Someone signed out meanwhile is no longer watching.
        let Ok((who, device)) = db.query_row(
            "SELECT u.username, COALESCE(s.device, '') FROM sessions s
             JOIN users u ON u.id = s.user_id WHERE s.token_hash = ?1 AND u.id = ?2",
            params![session, user],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ) else {
            continue;
        };
        let Ok((title, show)) = db.query_row(
            "SELECT COALESCE(m.title, i.title), COALESCE(s.title, m.show, i.series)
             FROM items i
             LEFT JOIN item_meta m ON m.item_id = i.id
             LEFT JOIN show_meta s ON s.library_id = i.library_id
                 AND s.series = COALESCE(m.show, i.series)
             WHERE i.id = ?1",
            [item],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ) else {
            continue;
        };
        found.push(Watching {
            who,
            device,
            title,
            show,
            how,
            position_ms,
            duration_ms,
            idle_seconds: idle as i64,
        });
    }
    found.sort_by(|a, b| a.idle_seconds.cmp(&b.idle_seconds).then(a.who.cmp(&b.who)));
    Ok(found)
}

async fn dashboard(State(app): State<Shared>, _: Admin) -> Reply<Json<Dashboard>> {
    let now_playing = who_is_watching(&app)?;
    let busy = app.busy().clone();
    let problem = app
        .problem
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let (libraries, listened, to_listen) = {
        let db = app.db();
        let libraries = db
            .prepare(
                "SELECT l.id, l.name,
                     (SELECT COUNT(*) FROM items i WHERE i.library_id = l.id),
                     (SELECT COALESCE(SUM(f.size), 0) FROM files f
                      WHERE f.library_id = l.id AND f.present)
                 FROM libraries l WHERE l.id IN (SELECT library_id FROM folders)
                 ORDER BY l.name COLLATE NOCASE",
            )?
            .query_map([], |r| {
                Ok(LibrarySize {
                    name: r.get(1)?,
                    items: r.get(2)?,
                    bytes: r.get(3)?,
                    busy: busy.contains(&r.get(0)?),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let episodes = "FROM items i JOIN libraries l ON l.id = i.library_id
             WHERE l.media IN ('tv', 'anime') AND i.series IS NOT NULL";
        let (listened, to_listen) = match crate::segments::wanted(&db)? {
            false => (0, 0),
            true => db.query_row(
                &format!(
                    "SELECT COUNT(d.item_id), COUNT(*) FROM (SELECT i.id {episodes}) e
                     LEFT JOIN segment_done d ON d.item_id = e.id"
                ),
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?,
        };
        (libraries, listened, to_listen)
    };
    let folder = backup_folder(&app);
    let waiting = app.data_dir().join(RESTORE).exists();
    let backups = tokio::task::spawn_blocking(move || list(&folder))
        .await
        .unwrap_or_default();
    Ok(Json(Dashboard {
        version: env!("CARGO_PKG_VERSION").into(),
        uptime_seconds: app.started.elapsed().as_secs() as i64,
        now_playing,
        libraries,
        listened,
        to_listen,
        problem,
        backups,
        restore_waiting: waiting,
    }))
}

fn backup_folder(app: &App) -> PathBuf {
    app.data_dir().join("backups")
}

/// The name says when and why it was made, and is all that is trusted of it.
fn made_at(name: &str) -> Option<i64> {
    let middle = name.strip_prefix("fenrir-")?.strip_suffix(".db")?;
    let (kind, time) = middle.split_once('-')?;
    matches!(kind, "auto" | "manual" | "before_restore" | "before_update")
        .then(|| time.parse().ok())?
}

/// Newest first.
fn list(folder: &Path) -> Vec<Backup> {
    let mut found: Vec<Backup> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let made = made_at(&name)?;
            let bytes = entry.metadata().ok().filter(|m| m.is_file())?.len() as i64;
            Some(Backup {
                age_seconds: (now() - made).max(0),
                automatic: name.starts_with("fenrir-auto-"),
                name,
                bytes,
            })
        })
        .collect();
    found.sort_by_key(|b| (b.age_seconds, b.name.clone()));
    found
}

/// For the server's own user only. Best done, not relied on: some shares keep
/// permissions of their own.
fn private(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
}

/// A complete copy of the database as it stands, safe to take while in use.
fn copy(db: &Connection, folder: &Path, kind: &str) -> Result<String, String> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    private(folder, 0o700);
    let name = format!("fenrir-{kind}-{}.db", now());
    let to = folder.join(&name);
    // Written aside first, so a copy cut short is never taken for a whole one.
    let part = folder.join(format!("{name}.part"));
    let _ = std::fs::remove_file(&part);
    let path = part.to_str().ok_or("the data folder's name is not text")?;
    db.execute("VACUUM INTO ?1", [path])
        .map_err(|e| e.to_string())?;
    private(&part, 0o600);
    std::fs::rename(&part, &to).map_err(|e| e.to_string())?;
    Ok(name)
}

async fn make(State(app): State<Shared>, _: Admin) -> Reply<StatusCode> {
    let folder = backup_folder(&app);
    copy(&app.db(), &folder, "manual").map_err(|e| {
        eprintln!("backup: {e}");
        Failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "the copy could not be written; is there room in the data folder?",
        )
    })?;
    Ok(StatusCode::CREATED)
}

/// Makes today's copy if there is none, and lets the oldest go.
pub fn daily(app: &App) {
    let folder = backup_folder(app);
    let automatic: Vec<Backup> = list(&folder).into_iter().filter(|b| b.automatic).collect();
    if app.needs_setup() || automatic.first().is_some_and(|b| b.age_seconds < DAY) {
        return;
    }
    if let Err(e) = copy(&app.db(), &folder, "auto") {
        eprintln!("daily backup: {e}");
        return;
    }
    // Only ever copies this made itself.
    for old in automatic.iter().skip(KEPT - 1) {
        let _ = std::fs::remove_file(folder.join(&old.name));
    }
}

fn existing(app: &App, name: &str) -> Reply<PathBuf> {
    // A name that parses holds no separators to climb out with.
    made_at(name).ok_or(NOT_FOUND)?;
    let path = backup_folder(app).join(name);
    // A link placed there is not followed.
    match path.symlink_metadata().is_ok_and(|m| m.is_file()) {
        true => Ok(path),
        false => Err(NOT_FOUND),
    }
}

/// A download is a link the browser follows, which carries no sign-in, so it
/// gets a short-lived address of its own.
async fn allow_download(
    State(app): State<Shared>,
    _: Admin,
    user: User,
    UrlPath(name): UrlPath<String>,
) -> Reply<Json<StreamTicket>> {
    existing(&app, &name)?;
    let token = crate::auth::random_hex::<32>();
    let mut downloads = app.downloads.lock().unwrap_or_else(|e| e.into_inner());
    downloads.retain(|_, d| d.1.elapsed() < Duration::from_secs(60));
    downloads.insert(token.clone(), (name, Instant::now(), user.session));
    Ok(Json(StreamTicket {
        url: format!("/api/download/{token}"),
    }))
}

async fn download(
    State(app): State<Shared>,
    UrlPath(token): UrlPath<String>,
    request: Request,
) -> Reply<Response> {
    let (name, _, session) = app
        .downloads
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&token)
        .filter(|d| d.1.elapsed() < Duration::from_secs(60))
        .ok_or(NOT_FOUND)?;
    // Signing out, or losing the account, takes the address with it.
    let still: bool = app.db().query_row(
        "SELECT EXISTS (SELECT 1 FROM sessions s JOIN users u ON u.id = s.user_id
             WHERE s.token_hash = ?1 AND u.is_admin AND s.expires_at > unixepoch())",
        [session],
        |r| r.get(0),
    )?;
    if !still {
        return Err(NOT_FOUND);
    }
    let mut response = ServeFile::new(existing(&app, &name)?)
        .oneshot(request)
        .await
        .expect("infallible")
        .into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Ok(value) = HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")) {
        response
            .headers_mut()
            .insert(header::CONTENT_DISPOSITION, value);
    }
    Ok(response)
}

/// Chooses a copy to go back to. It is swapped in when the server next starts,
/// when nothing is using the database.
async fn restore(
    State(app): State<Shared>,
    _: Admin,
    UrlPath(name): UrlPath<String>,
) -> Reply<StatusCode> {
    let from = existing(&app, &name)?;
    let to = app.data_dir().join(RESTORE);
    // Copied aside and then renamed, so a half-written file is never waiting.
    let aside = format!("{RESTORE}.{}", crate::auth::random_hex::<8>());
    let part = app.data_dir().join(aside);
    let staged = async {
        tokio::fs::copy(from, &part).await?;
        tokio::fs::rename(&part, to).await
    };
    if staged.await.is_err() {
        let _ = tokio::fs::remove_file(&part).await;
        return Err(Failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "the copy could not be put in place",
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn keep_current(State(app): State<Shared>, _: Admin) -> Reply<StatusCode> {
    match tokio::fs::remove_file(app.data_dir().join(RESTORE)).await {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(Failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "the waiting copy could not be removed",
        )),
        _ => Ok(StatusCode::NO_CONTENT),
    }
}

/// Whether a file is a Fenrir database this version can use. Tried on a copy,
/// brought up to date and read as starting the server would.
fn usable(path: &Path) -> Result<(), String> {
    let clear = || {
        for ending in ["check", "check-wal", "check-shm"] {
            let _ = std::fs::remove_file(path.with_extension(ending));
        }
    };
    clear();
    let result = try_out(path, &path.with_extension("check"));
    clear();
    result
}

fn try_out(path: &Path, trial: &Path) -> Result<(), String> {
    let text = |e: rusqlite::Error| e.to_string();
    std::fs::copy(path, trial).map_err(|e| e.to_string())?;
    {
        let db =
            Connection::open_with_flags(trial, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(text)?;
        let sound: String = db
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .map_err(text)?;
        if sound != "ok" {
            return Err("it is damaged".into());
        }
        let version: i64 = db
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(text)?;
        if version == 0 || version > db::versions() as i64 {
            return Err("it is from a newer Fenrir, or is not Fenrir's".into());
        }
    }
    let db = db::open(trial).map_err(text)?;
    let admin: bool = db
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM users WHERE is_admin),
                 (SELECT COUNT(*) FROM sessions) + (SELECT COUNT(*) FROM libraries)
                 + (SELECT COUNT(*) FROM folders) + (SELECT COUNT(*) FROM items)
                 + (SELECT COUNT(*) FROM files)",
            [],
            |r| r.get(0),
        )
        .map_err(text)?;
    match admin {
        true => Ok(()),
        false => Err("it has no administrator".into()),
    }
}

/// Before an upgrade changes the database's layout, keeps a copy of it as it
/// was, so the older version can be gone back to.
pub fn before_update(data: &Path) {
    let current = data.join("fenrir.db");
    let Ok(db) = Connection::open(&current) else {
        return;
    };
    let version: i64 = db
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap_or(0);
    if version > 0
        && version < db::versions() as i64
        && let Err(e) = copy(&db, &data.join("backups"), "before_update")
    {
        eprintln!("backup before updating: {e}");
    }
}

/// Before the database is opened: swaps in a copy waiting to be restored. The
/// one in use is itself copied first, and nothing is lost if anything fails.
pub fn apply_restore(data: &Path) {
    let waiting = data.join(RESTORE);
    if !waiting.is_file() {
        return;
    }
    let refuse = |why: String| {
        eprintln!("restore: not used, because {why}");
        let _ = std::fs::rename(&waiting, data.join("restore.rejected.db"));
    };
    if let Err(why) = usable(&waiting) {
        return refuse(why);
    }
    let current = data.join("fenrir.db");
    if current.is_file() {
        let saved = Connection::open(&current)
            .map_err(|e| e.to_string())
            .and_then(|db| copy(&db, &data.join("backups"), "before_restore"));
        if let Err(why) = saved {
            return refuse(format!("the database in use could not be copied: {why}"));
        }
    }
    // Sign-ins are not restored: devices signed out since would return.
    let cleared = Connection::open(&waiting).and_then(|db| db.execute("DELETE FROM sessions", []));
    if let Err(e) = cleared {
        return refuse(e.to_string());
    }
    // The old database's log is folded into it and cleared away: a log left
    // beside the new one must never be replayed onto it.
    if current.is_file() {
        let folded = Connection::open(&current).and_then(|db| {
            // The first column says whether something else kept it from finishing.
            db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
                r.get::<_, i64>(0)
            })
        });
        match folded {
            Ok(0) => {}
            Ok(_) => return refuse("the database is in use; stop other copies of Fenrir".into()),
            Err(e) => return refuse(e.to_string()),
        }
    }
    for ending in ["fenrir.db-wal", "fenrir.db-shm"] {
        match std::fs::remove_file(data.join(ending)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return refuse(e.to_string()),
            _ => {}
        }
    }
    match std::fs::rename(&waiting, &current) {
        Ok(()) => eprintln!("restore: done; everyone signs in again"),
        Err(e) => eprintln!("restore: could not put the copy in place: {e}"),
    }
}
