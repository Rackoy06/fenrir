//! Posters, titles and descriptions. Automatic fetching only fills gaps, so a
//! match or text chosen by the administrator survives every later scan.

use crate::api::{Admin, Failure, NOT_FOUND, Reply, Shared, User, require_item};
use crate::shoko;
use crate::tmdb::{self, Client, Error, Found, Kind};
use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use fenrir_domain::api::*;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use std::collections::HashMap;

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/details", get(details).put(edit))
        .route("/api/details/refresh", post(refresh))
        .route("/api/details/matches", get(matches))
        .route("/api/details/match", post(choose))
        .route("/api/artwork/{name}", get(artwork))
        .route("/api/metadata/key", get(key_status).put(save_key))
}

fn client(app: &Shared) -> Result<Client, Error> {
    let own = own_key(&app.db()).unwrap_or_default();
    Client::new(&app.tmdb, own)
}

fn own_key(db: &Connection) -> rusqlite::Result<Option<String>> {
    db.query_row("SELECT value FROM secrets WHERE key = 'tmdb'", [], |r| {
        r.get(0)
    })
    .optional()
}

fn library_media(db: &Connection, library: i64) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT media FROM libraries WHERE id = ?1",
        [library],
        |r| r.get(0),
    )
    .optional()
}

fn is_shows(media: &str) -> bool {
    matches!(media, "tv" | "anime")
}

/// Forgets everything fetched for a library, as when its type changes.
pub fn forget(db: &Connection, library: i64) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM item_meta WHERE item_id IN (SELECT id FROM items WHERE library_id = ?1)",
        [library],
    )?;
    db.execute("DELETE FROM show_meta WHERE library_id = ?1", [library])?;
    Ok(())
}

/// Starts fetching for a library without making anyone wait. The library counts
/// as busy until it is done, so clients keep looking for results.
pub fn fetch_in_background(app: &Shared, library: i64) {
    app.busy().push(library);
    let app = app.clone();
    tokio::spawn(async move {
        fetch_library(&app, library).await;
        app.finished(library);
    });
}

/// Fills whatever is missing in one library. A library linked to Shoko is
/// brought up to date from it first; TMDB covers what Shoko does not know.
pub async fn fetch_library(app: &Shared, library: i64) {
    let _one_at_a_time = app.fetching.lock().await;
    let media = library_media(&app.db(), library).unwrap_or_default();
    let link = shoko::linked(&app.db(), library).unwrap_or_default();
    if let Some(link) = link
        && let Err(why) = shoko::sync(app, library, link).await
    {
        eprintln!("Shoko for library {library}: {why}");
        return;
    }
    let Ok(client) = client(app) else { return };
    let result = match media.as_deref() {
        Some("movies") => fetch_films(app, &client, library).await,
        Some(media) if is_shows(media) => fetch_shows(app, &client, library).await,
        _ => Ok(()),
    };
    if let Err(e) = result {
        eprintln!("metadata for library {library}: {}", e.message());
    }
}

/// Items with no metadata yet: id, file name without extension, top folder.
fn unknown_films(
    db: &Connection,
    library: i64,
) -> rusqlite::Result<Vec<(i64, String, Option<String>)>> {
    db.prepare(
        "SELECT i.id, i.title, i.series FROM items i
         WHERE i.library_id = ?1 AND NOT EXISTS (SELECT 1 FROM item_meta WHERE item_id = i.id)",
    )?
    .query_map([library], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
    .collect()
}

async fn find_film(
    client: &Client,
    file: &str,
    folder: Option<&str>,
) -> Result<Option<Found>, Error> {
    // The file's name first; then its folder's, for files like "movie.mkv".
    for name in [Some(file), folder].into_iter().flatten() {
        let (title, year) = tmdb::title_and_year(name);
        if let Some(found) = client.best(Kind::Movie, &title, year).await? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

async fn fetch_films(app: &Shared, client: &Client, library: i64) -> Result<(), Error> {
    let items = unknown_films(&app.db(), library).unwrap_or_default();
    for (id, file, folder) in items {
        let found = find_film(client, &file, folder.as_deref()).await?;
        // "Nothing found" is recorded too, so it is not asked again every scan.
        let _ = store_item(&app.db(), id, found.as_ref(), None, false);
    }
    Ok(())
}

async fn fetch_shows(app: &Shared, client: &Client, library: i64) -> Result<(), Error> {
    let new: Vec<String> = app
        .db()
        .prepare(
            "SELECT DISTINCT series FROM items WHERE library_id = ?1 AND series IS NOT NULL
             AND id NOT IN (SELECT item_id FROM item_meta WHERE source = 'shoko')
             AND series NOT IN (SELECT series FROM show_meta WHERE library_id = ?1)",
        )
        .and_then(|mut s| s.query_map([library], |r| r.get(0))?.collect())
        .unwrap_or_default();
    for series in new {
        let (title, year) = tmdb::title_and_year(&series);
        let found = client.best(Kind::Tv, &title, year).await?;
        let _ = store_show(&app.db(), library, &series, found.as_ref(), false);
    }
    fetch_episodes(app, client, library, None).await
}

/// Episodes of matched shows that have no name yet.
async fn fetch_episodes(
    app: &Shared,
    client: &Client,
    library: i64,
    only: Option<&str>,
) -> Result<(), Error> {
    let wanted: Vec<(i64, String, i64)> = app
        .db()
        .prepare(
            "SELECT i.id, i.title, s.tmdb_id FROM items i
             JOIN show_meta s ON s.library_id = i.library_id AND s.series = i.series
             LEFT JOIN item_meta m ON m.item_id = i.id
             WHERE i.library_id = ?1 AND s.tmdb_id IS NOT NULL AND (?2 IS NULL OR i.series = ?2)
               AND m.source IS NULL
               AND (m.item_id IS NULL OR (m.tmdb_id IS NULL AND m.title IS NULL))
             ORDER BY s.tmdb_id",
        )
        .and_then(|mut s| {
            s.query_map(params![library, only], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?
            .collect()
        })
        .unwrap_or_default();
    let mut seasons: HashMap<(i64, i64), Vec<(i64, Found)>> = HashMap::new();
    for (id, file, show) in wanted {
        let Some((season, episode)) = tmdb::season_and_episode(&file) else {
            continue;
        };
        if let std::collections::hash_map::Entry::Vacant(slot) = seasons.entry((show, season)) {
            slot.insert(client.season(show, season).await?);
        }
        let found = seasons[&(show, season)]
            .iter()
            .find(|(number, _)| *number == episode)
            .map(|(_, found)| found);
        // The numbers are kept even without a name, for ordering.
        let _ = store_item(&app.db(), id, found, Some((season, episode)), false);
    }
    Ok(())
}

/// Saves an item's metadata. Without `replace`, only an empty entry is written.
fn store_item(
    db: &Connection,
    item: i64,
    found: Option<&Found>,
    number: Option<(i64, i64)>,
    replace: bool,
) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO item_meta (item_id, tmdb_id, title, year, overview, poster, season, episode,
             rating, cast_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?10, ?11)
         ON CONFLICT (item_id) DO UPDATE SET tmdb_id = excluded.tmdb_id, title = excluded.title,
             year = excluded.year, overview = excluded.overview, poster = excluded.poster,
             season = excluded.season, episode = excluded.episode, rating = excluded.rating,
             cast_json = excluded.cast_json, edited = 0
         WHERE ?9 OR (item_meta.tmdb_id IS NULL AND item_meta.title IS NULL)",
        params![
            item,
            found.map(|f| f.id),
            found.map(|f| &f.title),
            found.and_then(|f| f.year),
            found.map(|f| &f.overview),
            found.and_then(|f| f.poster.as_ref()),
            number.map(|n| n.0),
            number.map(|n| n.1),
            replace,
            found.and_then(|f| f.rating),
            found.map(cast_json),
        ],
    )?;
    Ok(())
}

fn cast_json(found: &Found) -> String {
    serde_json::to_string(&found.cast).unwrap_or_default()
}

fn store_show(
    db: &Connection,
    library: i64,
    series: &str,
    found: Option<&Found>,
    replace: bool,
) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO show_meta (library_id, series, tmdb_id, title, year, overview, poster,
             rating, cast_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?9, ?10)
         ON CONFLICT (library_id, series) DO UPDATE SET tmdb_id = excluded.tmdb_id,
             title = excluded.title, year = excluded.year, overview = excluded.overview,
             poster = excluded.poster, rating = excluded.rating, cast_json = excluded.cast_json, edited = 0
         WHERE ?8",
        params![
            library,
            series,
            found.map(|f| f.id),
            found.map(|f| &f.title),
            found.and_then(|f| f.year),
            found.map(|f| &f.overview),
            found.and_then(|f| f.poster.as_ref()),
            replace,
            found.and_then(|f| f.rating),
            found.map(cast_json),
        ],
    )?;
    Ok(())
}

/// What a `Target` turned out to be.
enum Subject {
    Film {
        item: i64,
        file: String,
        folder: Option<String>,
    },
    Episode {
        item: i64,
        file: String,
        library: i64,
        series: String,
    },
    Show {
        library: i64,
        series: String,
    },
    Other {
        item: i64,
        file: String,
    },
}

impl Subject {
    fn kind(&self) -> &'static str {
        match self {
            Subject::Film { .. } => "movie",
            Subject::Episode { .. } => "episode",
            Subject::Show { .. } => "show",
            Subject::Other { .. } => "other",
        }
    }
}

/// Finds what is meant, provided the user may see it.
fn subject(db: &Connection, user: &User, target: &Target) -> Reply<Subject> {
    if let Some(item) = target.item {
        require_item(db, user, item)?;
        let (library, file, series, media): (i64, String, Option<String>, String) = db.query_row(
            "SELECT i.library_id, i.title, COALESCE(m.show, i.series), l.media FROM items i
             JOIN libraries l ON l.id = i.library_id
             LEFT JOIN item_meta m ON m.item_id = i.id WHERE i.id = ?1",
            [item],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        return Ok(match series {
            Some(series) if is_shows(&media) => Subject::Episode {
                item,
                file,
                library,
                series,
            },
            folder if media == "movies" => Subject::Film { item, file, folder },
            _ => Subject::Other { item, file },
        });
    }
    let (Some(library), Some(series)) = (target.library, target.series.clone()) else {
        return Err(NOT_FOUND);
    };
    let visible: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM items i LEFT JOIN item_meta m ON m.item_id = i.id
           WHERE i.library_id = ?2 AND COALESCE(m.show, i.series) = ?3 AND
           (EXISTS (SELECT 1 FROM users WHERE id = ?1 AND is_admin)
            OR i.library_id IN (SELECT library_id FROM user_libraries WHERE user_id = ?1)))",
        params![user.id, library, series],
        |r| r.get(0),
    )?;
    if visible && library_media(db, library)?.is_some_and(|m| is_shows(&m)) {
        Ok(Subject::Show { library, series })
    } else {
        Err(NOT_FOUND)
    }
}

/// The stored entry for a subject.
#[derive(Default)]
struct Stored {
    tmdb_id: Option<i64>,
    title: Option<String>,
    year: Option<i64>,
    overview: Option<String>,
    poster: Option<String>,
    rating: Option<f64>,
    cast: Vec<Person>,
}

fn stored(db: &Connection, subject: &Subject) -> rusqlite::Result<Stored> {
    let read = |r: &rusqlite::Row| {
        Ok(Stored {
            tmdb_id: r.get(0)?,
            title: r.get(1)?,
            year: r.get(2)?,
            overview: r.get(3)?,
            poster: r.get(4)?,
            rating: r.get(5)?,
            cast: r
                .get::<_, Option<String>>(6)?
                .and_then(|json| serde_json::from_str(&json).ok())
                .unwrap_or_default(),
        })
    };
    const COLUMNS: &str = "SELECT tmdb_id, title, year, overview, poster, rating, cast_json";
    let row = match subject {
        Subject::Show { library, series } => db
            .query_row(
                &format!("{COLUMNS} FROM show_meta WHERE library_id = ?1 AND series = ?2"),
                params![library, series],
                read,
            )
            .optional()?,
        Subject::Film { item, .. }
        | Subject::Episode { item, .. }
        | Subject::Other { item, .. } => db
            .query_row(
                &format!("{COLUMNS} FROM item_meta WHERE item_id = ?1"),
                [item],
                read,
            )
            .optional()?,
    };
    Ok(row.unwrap_or_default())
}

async fn details(
    State(app): State<Shared>,
    user: User,
    Query(target): Query<Target>,
) -> Reply<Json<Details>> {
    let db = app.db();
    let subject = subject(&db, &user, &target)?;
    let mut stored = stored(&db, &subject)?;
    let mut show = None;
    if let Subject::Episode {
        library, series, ..
    } = &subject
    {
        let (library, series) = (*library, series.clone());
        let name = series.clone();
        let of_show = self::stored(&db, &Subject::Show { library, series })?;
        stored.cast = of_show.cast;
        show = Some(of_show.title.unwrap_or(name));
    }
    let shoko = match &subject {
        Subject::Show { series, .. } => series.starts_with("shoko:"),
        Subject::Episode { item, .. } => from_shoko(&db, *item)?,
        _ => false,
    };
    let (position_ms, watched) = match target.item {
        Some(item) => db.query_row(
            "SELECT
               COALESCE((SELECT MAX(r.position_ms) FROM resume r JOIN edition_items ei
                 ON ei.edition_id = r.edition_id WHERE ei.item_id = ?2 AND r.user_id = ?1), 0),
               COALESCE((SELECT watched FROM watched WHERE user_id = ?1 AND item_id = ?2), 0)",
            params![user.id, item],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?,
        None => (0, false),
    };
    let (name, file) = match &subject {
        Subject::Show { series, .. } => (series.clone(), None),
        Subject::Film { file, .. }
        | Subject::Episode { file, .. }
        | Subject::Other { file, .. } => (file.clone(), Some(file.clone())),
    };
    Ok(Json(Details {
        kind: subject.kind().into(),
        matched: stored.tmdb_id.is_some(),
        title: stored.title.unwrap_or_else(|| name.clone()),
        year: stored.year,
        overview: stored.overview.unwrap_or_default(),
        poster: stored.poster,
        query: tmdb::title_and_year(&name).0,
        file,
        rating: stored.rating,
        cast: stored.cast,
        position_ms,
        watched,
        show,
        shoko,
    }))
}

fn from_shoko(db: &Connection, item: i64) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM item_meta WHERE item_id = ?1 AND source = 'shoko')",
        [item],
        |r| r.get(0),
    )
}

/// The administrator's own wording.
async fn edit(
    State(app): State<Shared>,
    user: User,
    _: Admin,
    Query(target): Query<Target>,
    Json(body): Json<DetailsEdit>,
) -> Reply<StatusCode> {
    let title = body.title.trim();
    if title.len() > 300 || body.overview.len() > 5000 {
        return Err(Failure(StatusCode::BAD_REQUEST, "that text is too long"));
    }
    let title = (!title.is_empty()).then_some(title);
    let db = app.db();
    match subject(&db, &user, &target)? {
        Subject::Show { library, series } => db.execute(
            "INSERT INTO show_meta (library_id, series, title, year, overview, edited)
             VALUES (?1, ?2, ?3, ?4, ?5, 1)
             ON CONFLICT (library_id, series) DO UPDATE SET title = excluded.title,
                 year = excluded.year, overview = excluded.overview, edited = 1",
            params![library, series, title, body.year, body.overview],
        )?,
        Subject::Film { item, .. }
        | Subject::Episode { item, .. }
        | Subject::Other { item, .. } => db.execute(
            "INSERT INTO item_meta (item_id, title, year, overview, edited)
             VALUES (?1, ?2, ?3, ?4, 1)
             ON CONFLICT (item_id) DO UPDATE SET title = excluded.title, year = excluded.year,
                 overview = excluded.overview, edited = 1",
            params![item, title, body.year, body.overview],
        )?,
    };
    Ok(StatusCode::NO_CONTENT)
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Failure(StatusCode::BAD_GATEWAY, error.message())
    }
}

const NOTHING: Failure = Failure(
    StatusCode::NOT_FOUND,
    "TMDB has nothing by that name; use Change match",
);

/// Replaces a show's entry, then its episodes'.
async fn apply_show(
    app: &Shared,
    client: &Client,
    library: i64,
    series: &str,
    found: &Found,
) -> Reply<()> {
    {
        let db = app.db();
        store_show(&db, library, series, Some(found), true)?;
        db.execute(
            "DELETE FROM item_meta WHERE item_id IN
             (SELECT id FROM items WHERE library_id = ?1 AND series = ?2)",
            params![library, series],
        )?;
    }
    fetch_episodes(app, client, library, Some(series)).await?;
    Ok(())
}

/// Fetches again from TMDB, replacing what is there.
async fn refresh(
    State(app): State<Shared>,
    user: User,
    _: Admin,
    Query(target): Query<Target>,
) -> Reply<StatusCode> {
    let library = {
        let db = app.db();
        match subject(&db, &user, &target)? {
            Subject::Show { library, series } if series.starts_with("shoko:") => {
                Some((library, None))
            }
            Subject::Episode { item, library, .. } if from_shoko(&db, item)? => {
                Some((library, Some(item)))
            }
            _ => None,
        }
    };
    if let Some((library, item)) = library {
        // Asking for a refresh gives up the edits made here.
        app.db()
            .execute("UPDATE item_meta SET edited = 0 WHERE item_id = ?1", [item])?;
        if item.is_none() {
            app.db().execute(
                "UPDATE show_meta SET edited = 0 WHERE library_id = ?1 AND series = ?2",
                params![library, target.series],
            )?;
        }
        let link = shoko::linked(&app.db(), library)?.ok_or(NOT_FOUND)?;
        shoko::sync(&app, library, link)
            .await
            .map_err(|why| Failure(StatusCode::BAD_GATEWAY, why))?;
        return Ok(StatusCode::NO_CONTENT);
    }
    let (subject, current) = {
        let db = app.db();
        let subject = subject(&db, &user, &target)?;
        let current = stored(&db, &subject)?.tmdb_id;
        (subject, current)
    };
    let client = client(&app)?;
    match subject {
        Subject::Film { item, file, folder } => {
            let found = match current {
                Some(id) => client.by_id(Kind::Movie, id).await?,
                None => find_film(&client, &file, folder.as_deref()).await?,
            }
            .ok_or(NOTHING)?;
            store_item(&app.db(), item, Some(&found), None, true)?;
        }
        Subject::Show { library, series } => {
            let found = match current {
                Some(id) => client.by_id(Kind::Tv, id).await?,
                None => {
                    let (title, year) = tmdb::title_and_year(&series);
                    client.best(Kind::Tv, &title, year).await?
                }
            }
            .ok_or(NOTHING)?;
            apply_show(&app, &client, library, &series, &found).await?;
        }
        Subject::Episode {
            item,
            file,
            library,
            series,
        } => {
            let show = stored(&app.db(), &Subject::Show { library, series })?
                .tmdb_id
                .ok_or(Failure(StatusCode::CONFLICT, "match the show first"))?;
            let (season, episode) = tmdb::season_and_episode(&file).ok_or(Failure(
                StatusCode::CONFLICT,
                "the file name has no S01E01 style number",
            ))?;
            let found = client
                .season(show, season)
                .await?
                .into_iter()
                .find(|(number, _)| *number == episode)
                .ok_or(Failure(
                    StatusCode::NOT_FOUND,
                    "TMDB does not list that episode",
                ))?
                .1;
            store_item(&app.db(), item, Some(&found), Some((season, episode)), true)?;
        }
        Subject::Other { .. } => {
            return Err(Failure(
                StatusCode::CONFLICT,
                "set the library's type to Movies, TV or Anime first",
            ));
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct MatchQuery {
    item: Option<i64>,
    library: Option<i64>,
    series: Option<String>,
    query: String,
}

/// Which kind of search suits a subject; episodes follow their show.
fn search_kind(subject: &Subject) -> Reply<Kind> {
    match subject {
        Subject::Film { .. } => Ok(Kind::Movie),
        Subject::Show { .. } => Ok(Kind::Tv),
        _ => Err(Failure(
            StatusCode::CONFLICT,
            "only films and shows are matched",
        )),
    }
}

async fn matches(
    State(app): State<Shared>,
    user: User,
    _: Admin,
    Query(query): Query<MatchQuery>,
) -> Reply<Json<Vec<Match>>> {
    let target = Target {
        item: query.item,
        library: query.library,
        series: query.series,
    };
    let kind = search_kind(&subject(&app.db(), &user, &target)?)?;
    let (title, year) = tmdb::title_and_year(&query.query);
    let client = client(&app)?;
    let mut results = client.search(kind, &title, year).await?;
    if results.is_empty() && year.is_some() {
        results = client.search(kind, &title, None).await?;
    }
    Ok(Json(
        results
            .into_iter()
            .take(10)
            .map(|f| Match {
                id: f.id,
                title: f.title,
                year: f.year,
                overview: f.overview,
            })
            .collect(),
    ))
}

async fn choose(
    State(app): State<Shared>,
    user: User,
    _: Admin,
    Query(target): Query<Target>,
    Json(body): Json<MatchChoice>,
) -> Reply<StatusCode> {
    let subject = subject(&app.db(), &user, &target)?;
    let kind = search_kind(&subject)?;
    let client = client(&app)?;
    let found = client.by_id(kind, body.id).await?.ok_or(NOT_FOUND)?;
    match subject {
        Subject::Show { library, series } => {
            apply_show(&app, &client, library, &series, &found).await?
        }
        Subject::Film { item, .. } => store_item(&app.db(), item, Some(&found), None, true)?,
        _ => {}
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Posters, fetched once and then served from disk. Only images already named
/// by the library are fetched. No sign-in: an image element cannot send one,
/// and the names are TMDB's public ones.
async fn artwork(State(app): State<Shared>, UrlPath(name): UrlPath<String>) -> Reply<Response> {
    if tmdb::image_name(&name).as_deref() != Some(name.as_str()) {
        return Err(NOT_FOUND);
    }
    let known: bool = app.db().query_row(
        // Cast photos are named inside the stored list.
        "SELECT EXISTS (SELECT 1 FROM item_meta WHERE poster = ?1
                 OR instr(cast_json, '\"' || ?1 || '\"') > 0)
             OR EXISTS (SELECT 1 FROM show_meta WHERE poster = ?1
                 OR instr(cast_json, '\"' || ?1 || '\"') > 0)",
        [&name],
        |r| r.get(0),
    )?;
    if !known {
        return Err(NOT_FOUND);
    }
    let path = app.artwork_dir.join(&name);
    let bytes = match tokio::fs::read(&path).await {
        Ok(bytes) => bytes,
        Err(_) => {
            let bytes = if name.starts_with("shoko") {
                shoko::image(&app, &name).await.ok_or(NOT_FOUND)?
            } else {
                client(&app)?.image(&name).await?
            };
            // Written aside first, so a half-written file is never served.
            let part = app
                .artwork_dir
                .join(format!("{name}.{}", crate::auth::random_hex::<8>()));
            let saved = async {
                tokio::fs::create_dir_all(&app.artwork_dir).await?;
                tokio::fs::write(&part, &bytes).await?;
                tokio::fs::rename(&part, &path).await
            };
            if let Err(e) = saved.await {
                eprintln!("cannot keep artwork: {e}");
            }
            bytes
        }
    };
    // Shoko's images are named .jpg whatever they are.
    let kind = if bytes.starts_with(b"\x89PNG") {
        "image/png"
    } else {
        "image/jpeg"
    };
    Ok((
        [
            (header::CONTENT_TYPE, kind),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        ],
        bytes,
    )
        .into_response())
}

async fn key_status(State(app): State<Shared>, _: Admin) -> Reply<Json<KeyStatus>> {
    Ok(Json(KeyStatus {
        built_in: app.tmdb.key.is_some(),
        own: own_key(&app.db())?.is_some(),
    }))
}

/// Saves the owner's own key after trying it, or removes it when empty.
async fn save_key(
    State(app): State<Shared>,
    _: Admin,
    Json(body): Json<OwnKey>,
) -> Reply<StatusCode> {
    let key = body.key.trim().to_owned();
    if key.is_empty() {
        app.db()
            .execute("DELETE FROM secrets WHERE key = 'tmdb'", [])?;
        return Ok(StatusCode::NO_CONTENT);
    }
    if key.len() > 1000 || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(Failure(StatusCode::BAD_REQUEST, "that is not a TMDB key"));
    }
    Client::new(&app.tmdb, Some(key.clone()))?.check().await?;
    let libraries: Vec<i64> = {
        let db = app.db();
        db.execute(
            "INSERT INTO secrets (key, value) VALUES ('tmdb', ?1)
             ON CONFLICT DO UPDATE SET value = excluded.value",
            [&key],
        )?;
        db.prepare("SELECT DISTINCT library_id FROM folders")?
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?
    };
    // Posters appear without anything else to press.
    for library in libraries {
        fetch_in_background(&app, library);
    }
    Ok(StatusCode::NO_CONTENT)
}
