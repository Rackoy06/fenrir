//! Posters, titles and descriptions. Automatic fetching only fills gaps, so a
//! match or text chosen by the administrator survives every later scan.

use crate::api::{Admin, Failure, NOT_FOUND, Reply, Shared, User, require_item};
use crate::shoko;
use crate::tmdb::{self, Client, Error, Found, Kind};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path as UrlPath, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use fenrir_domain::api::*;
use futures_util::stream::{self, StreamExt};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use std::collections::HashMap;

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/details", get(details).put(edit))
        .route("/api/details/refresh", post(refresh))
        .route("/api/details/matches", get(matches))
        .route("/api/details/match", post(choose))
        .route("/api/details/similar", get(similar))
        .route("/api/person", get(crate::people::person))
        .route(
            "/api/posters",
            get(posters)
                .put(pick_poster)
                .post(upload_poster)
                .delete(automatic_poster)
                .layer(DefaultBodyLimit::max(LARGEST_POSTER)),
        )
        .route("/api/libraries/{id}/refresh", post(refresh_library))
        .route("/api/artwork/{name}", get(artwork))
        .route("/api/metadata/key", get(key_status).put(save_key))
        .route("/api/metadata/tvdb", axum::routing::put(save_tvdb_key))
}

/// Lookups in flight together, well within what TMDB allows.
const AT_ONCE: usize = 6;

fn report(app: &Shared, problem: Option<String>) {
    *app.problem.lock().unwrap_or_else(|e| e.into_inner()) = problem;
}

/// One failed request must not stop a whole library, but a server that is not
/// answering should not be asked a thousand times.
#[derive(Default)]
struct Failures(u32);

impl Failures {
    fn check<T>(&mut self, result: Result<T, Error>) -> Result<Option<T>, Error> {
        match result {
            Ok(value) => {
                self.0 = 0;
                Ok(Some(value))
            }
            Err(Error::Unreachable) if self.0 < 4 => {
                self.0 += 1;
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }
}

pub(crate) fn client(app: &crate::api::App) -> Result<Client, Error> {
    let (own, tvdb, pin) = {
        let db = app.db();
        let saved = |name| secret(&db, name).unwrap_or_default();
        (saved("tmdb"), saved("tvdb"), saved("tvdb_pin"))
    };
    let mut config = app.tmdb.clone();
    // A key of the owner's own brings its own PIN, or none.
    if tvdb.is_some() {
        config.tvdb.key = tvdb;
        config.tvdb.pin = pin;
    }
    Client::new(&config, own)
}

fn own_key(db: &Connection) -> rusqlite::Result<Option<String>> {
    secret(db, "tmdb")
}

fn secret(db: &Connection, name: &str) -> rusqlite::Result<Option<String>> {
    db.query_row("SELECT value FROM secrets WHERE key = ?1", [name], |r| {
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
    start(app, library, false);
}

fn start(app: &Shared, library: i64, again: bool) {
    app.busy().push(library);
    let app = app.clone();
    tokio::spawn(async move {
        fetch_library(&app, library, again).await;
        app.finished(library);
    });
}

/// Asks for everything in a library afresh. Chosen matches and text edited
/// here are kept; anything unmatched is searched for again.
async fn refresh_library(
    State(app): State<Shared>,
    _: Admin,
    UrlPath(library): UrlPath<i64>,
) -> Reply<StatusCode> {
    let media = library_media(&app.db(), library)?.ok_or(NOT_FOUND)?;
    if media != "movies" && !is_shows(&media) {
        return Err(Failure(
            StatusCode::BAD_REQUEST,
            "say whether these are films, TV or anime first",
        ));
    }
    start(&app, library, true);
    Ok(StatusCode::NO_CONTENT)
}

/// Fills whatever is missing in one library. A library linked to Shoko is
/// brought up to date from it first; TMDB covers what Shoko does not know.
pub async fn fetch_library(app: &Shared, library: i64, again: bool) {
    fill_library(app, library, again).await;
    // Apart, as the filler lists are read slowly.
    let app = app.clone();
    let rated = app.clone();
    tokio::spawn(async move { crate::ratings::update(&rated).await });
    tokio::spawn(async move {
        crate::filler::update(&app, library).await;
        crate::segments::update(&app, library).await;
    });
}

async fn fill_library(app: &Shared, library: i64, again: bool) {
    let lock = app
        .fetching
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(library)
        .or_default()
        .clone();
    let _one_at_a_time = lock.lock().await;
    let media = library_media(&app.db(), library).unwrap_or_default();
    if again {
        forget_unmatched(app, library, media.as_deref() == Some("movies"));
    }
    let link = shoko::linked(&app.db(), library).unwrap_or_default();
    if let Some(link) = link
        && shoko::sync(app, library, link).await.is_err()
    {
        return;
    }
    let Ok(client) = client(app) else { return };
    let result = match media.as_deref() {
        Some("movies") => fetch_films(app, &client, library, again).await,
        Some(media) if is_shows(media) => fetch_shows(app, &client, library, again).await,
        _ => Ok(()),
    };
    let problem = result.err().map(|e| e.message().to_owned());
    if let Some(problem) = &problem {
        eprintln!("metadata for library {library}: {problem}");
    }
    report(app, problem);
}

/// Clears the "nothing found" notes and Shoko's cached images, so both are
/// asked for again. Episodes keep their numbers.
fn forget_unmatched(app: &Shared, library: i64, films: bool) {
    let db = app.db();
    if films {
        let _ = db.execute(
            "DELETE FROM item_meta WHERE tmdb_id IS NULL AND title IS NULL AND source IS NULL
             AND edited = 0 AND own_poster = 0 AND item_id IN (SELECT id FROM items WHERE library_id = ?1)",
            [library],
        );
    }
    let _ = db.execute(
        "DELETE FROM show_meta WHERE library_id = ?1 AND tmdb_id IS NULL AND title IS NULL
         AND edited = 0 AND own_poster = 0 AND series NOT LIKE 'shoko:%'",
        [library],
    );
    let cached = format!("shoko{library}x");
    for entry in std::fs::read_dir(&app.artwork_dir).into_iter().flatten() {
        let Ok(entry) = entry else { continue };
        if entry.file_name().to_string_lossy().starts_with(&cached) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Brings a matched item up to date. Text edited here is left alone.
fn update_item(db: &Connection, item: i64, found: &Found) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE item_meta SET tmdb_id = ?2,
             title = CASE WHEN edited THEN title ELSE ?3 END,
             year = CASE WHEN edited THEN year ELSE ?4 END,
             overview = CASE WHEN edited THEN overview ELSE ?5 END,
             poster = CASE WHEN own_poster THEN poster ELSE ?6 END,
             rating = ?7, cast_json = ?8, genres = ?9, similar = ?10,
             collection = ?11, collection_poster = ?12,
             -- An episode's number is found from its show's, later.
             imdb_id = CASE WHEN season IS NULL THEN ?13 END
         WHERE item_id = ?1",
        params![
            item,
            found.id,
            found.title,
            found.year,
            found.overview,
            found.poster,
            found.rating,
            cast_json(found),
            genres(Some(found)),
            similar_ids(Some(found)),
            collection(Some(found)),
            found.collection.as_ref().and_then(|c| c.1.as_ref()),
            found.imdb.as_deref().unwrap_or_default(),
        ],
    )?;
    Ok(())
}

/// The same for a show.
fn update_show(db: &Connection, library: i64, series: &str, found: &Found) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE show_meta SET
             title = CASE WHEN edited THEN title ELSE ?3 END,
             year = CASE WHEN edited THEN year ELSE ?4 END,
             overview = CASE WHEN edited THEN overview ELSE ?5 END,
             poster = CASE WHEN own_poster THEN poster ELSE ?6 END,
             rating = ?7, cast_json = ?8, genres = ?9, similar = ?10, imdb_id = ?11
         WHERE library_id = ?1 AND series = ?2",
        params![
            library,
            series,
            found.title,
            found.year,
            found.overview,
            found.poster,
            found.rating,
            cast_json(found),
            genres(Some(found)),
            similar_ids(Some(found)),
            found.imdb.as_deref().unwrap_or_default(),
        ],
    )?;
    store_seasons(db, library, series, found)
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

async fn fetch_films(
    app: &Shared,
    client: &Client,
    library: i64,
    again: bool,
) -> Result<(), Error> {
    let mut failures = Failures::default();
    // Those already matched: all of them when asked, otherwise only matches made
    // before genres were kept.
    let old: Vec<(i64, i64)> = app
        .db()
        .prepare(
            "SELECT i.id, m.tmdb_id FROM items i JOIN item_meta m ON m.item_id = i.id
             WHERE i.library_id = ?1 AND m.source IS NULL AND m.tmdb_id IS NOT NULL
               AND (?2 OR m.genres IS NULL OR m.collection IS NULL OR m.imdb_id IS NULL)",
        )
        .and_then(|mut s| {
            s.query_map(params![library, again], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect()
        })
        .unwrap_or_default();
    for (item, id) in old {
        let result = client.by_id(Kind::Movie, id).await;
        if let Some(Some(found)) = failures.check(result)? {
            let _ = update_item(&app.db(), item, &found);
        }
    }
    let items = unknown_films(&app.db(), library).unwrap_or_default();
    // Several at once, each saved as it arrives so posters appear steadily.
    let mut results =
        stream::iter(items)
            .map(|(id, file, folder)| async move {
                (id, find_film(client, &file, folder.as_deref()).await)
            })
            .buffer_unordered(AT_ONCE);
    while let Some((id, result)) = results.next().await {
        let Some(found) = failures.check(result)? else {
            continue;
        };
        // "Nothing found" is recorded too, so it is not asked again every scan.
        let _ = store_item(&app.db(), id, found.as_ref(), None, false);
    }
    Ok(())
}

async fn fetch_shows(
    app: &Shared,
    client: &Client,
    library: i64,
    again: bool,
) -> Result<(), Error> {
    let mut failures = Failures::default();
    let old: Vec<(String, i64)> = app
        .db()
        .prepare(
            "SELECT series, tmdb_id FROM show_meta WHERE library_id = ?1 AND tmdb_id IS NOT NULL
             AND (?2 OR genres IS NULL OR imdb_id IS NULL OR series NOT IN
                 (SELECT series FROM season_meta WHERE library_id = ?1))
             AND series NOT LIKE 'shoko:%'",
        )
        .and_then(|mut s| {
            s.query_map(params![library, again], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect()
        })
        .unwrap_or_default();
    for (series, id) in old {
        let result = client.by_id(Kind::Tv, id).await;
        if let Some(Some(found)) = failures.check(result)? {
            let _ = update_show(&app.db(), library, &series, &found);
        }
    }
    let new: Vec<String> = app
        .db()
        .prepare(
            "SELECT DISTINCT series FROM items WHERE library_id = ?1 AND series IS NOT NULL
             AND id NOT IN (SELECT item_id FROM item_meta WHERE source = 'shoko')
             AND series NOT IN (SELECT series FROM show_meta WHERE library_id = ?1)",
        )
        .and_then(|mut s| s.query_map([library], |r| r.get(0))?.collect())
        .unwrap_or_default();
    let mut results = stream::iter(new)
        .map(|series| async move {
            let (title, year) = tmdb::title_and_year(&series);
            let result = client.best(Kind::Tv, &title, year).await;
            (series, result)
        })
        .buffer_unordered(AT_ONCE);
    while let Some((series, result)) = results.next().await {
        let Some(found) = failures.check(result)? else {
            continue;
        };
        let _ = store_show(&app.db(), library, &series, found.as_ref(), false);
    }
    fetch_episodes(app, client, library, None, again).await
}

/// Episodes of matched shows that have no name yet.
async fn fetch_episodes(
    app: &Shared,
    client: &Client,
    library: i64,
    only: Option<&str>,
    again: bool,
) -> Result<(), Error> {
    let wanted: Vec<(i64, String, i64)> = app
        .db()
        .prepare(
            "SELECT i.id, i.title, s.tmdb_id FROM items i
             JOIN show_meta s ON s.library_id = i.library_id AND s.series = i.series
             LEFT JOIN item_meta m ON m.item_id = i.id
             WHERE i.library_id = ?1 AND s.tmdb_id IS NOT NULL AND (?2 IS NULL OR i.series = ?2)
               AND m.source IS NULL
               AND (?3 OR m.item_id IS NULL OR (m.tmdb_id IS NULL AND m.title IS NULL))
             ORDER BY s.tmdb_id",
        )
        .and_then(|mut s| {
            s.query_map(params![library, only, again], |r| {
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
        if let (true, Some(found)) = (again, found) {
            let _ = update_item(&app.db(), id, found);
        }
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
             rating, cast_json, genres, similar, collection, collection_poster, imdb_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
         ON CONFLICT (item_id) DO UPDATE SET tmdb_id = excluded.tmdb_id, title = excluded.title,
             year = excluded.year, overview = excluded.overview,
             poster = CASE WHEN own_poster THEN poster ELSE excluded.poster END,
             season = excluded.season, episode = excluded.episode, rating = excluded.rating,
             cast_json = excluded.cast_json, genres = excluded.genres, similar = excluded.similar,
             collection = excluded.collection, collection_poster = excluded.collection_poster,
             edited = 0, imdb_id = excluded.imdb_id
         WHERE ?9 OR (item_meta.tmdb_id IS NULL AND item_meta.title IS NULL
             AND item_meta.edited = 0)",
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
            genres(found),
            similar_ids(found),
            collection(found),
            found.and_then(|f| f.collection.as_ref()?.1.as_ref()),
            number
                .is_none()
                .then(|| found.and_then(|f| f.imdb.as_deref()).unwrap_or_default()),
        ],
    )?;
    Ok(())
}

/// Empty, not NULL, when there are none, so it is not asked again.
fn genres(found: Option<&Found>) -> Option<String> {
    found.map(|f| f.genres.join(","))
}

fn similar_ids(found: Option<&Found>) -> Option<String> {
    found.map(|f| {
        let ids: Vec<String> = f.similar.iter().map(i64::to_string).collect();
        ids.join(",")
    })
}

/// Empty when it belongs to none, so it is not asked again.
fn collection(found: Option<&Found>) -> Option<&str> {
    found.map(|f| f.collection.as_ref().map_or("", |c| c.0.as_str()))
}

fn split(list: Option<String>) -> Vec<String> {
    let list = list.unwrap_or_default();
    list.split(',')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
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
             rating, cast_json, genres, similar, imdb_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT (library_id, series) DO UPDATE SET tmdb_id = excluded.tmdb_id,
             title = excluded.title, year = excluded.year, overview = excluded.overview,
             poster = CASE WHEN own_poster THEN poster ELSE excluded.poster END,
             rating = excluded.rating, cast_json = excluded.cast_json, genres = excluded.genres, similar = excluded.similar,
             edited = 0, imdb_id = excluded.imdb_id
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
            genres(found),
            similar_ids(found),
            found.and_then(|f| f.imdb.as_deref()).unwrap_or_default(),
        ],
    )?;
    if let Some(found) = found {
        store_seasons(db, library, series, found)?;
    }
    Ok(())
}

/// Each season's poster. A show with none is noted, so it is not asked again.
fn store_seasons(
    db: &Connection,
    library: i64,
    series: &str,
    found: &Found,
) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM season_meta WHERE library_id = ?1 AND series = ?2",
        params![library, series],
    )?;
    let none = [(-1, String::new())];
    let seasons = match found.seasons.is_empty() {
        true => &none[..],
        false => &found.seasons,
    };
    for (season, poster) in seasons {
        db.execute(
            "INSERT OR IGNORE INTO season_meta (library_id, series, season, poster)
             VALUES (?1, ?2, ?3, ?4)",
            params![library, series, season, poster],
        )?;
    }
    Ok(())
}

/// What a `Target` turned out to be.
pub(crate) enum Subject {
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
pub(crate) fn subject(db: &Connection, user: &User, target: &Target) -> Reply<Subject> {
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
pub(crate) struct Stored {
    pub(crate) tmdb_id: Option<i64>,
    title: Option<String>,
    year: Option<i64>,
    overview: Option<String>,
    poster: Option<String>,
    rating: Option<f64>,
    pub(crate) cast: Vec<Person>,
    genres: Vec<String>,
    similar: Vec<String>,
    imdb: String,
}

pub(crate) fn stored(db: &Connection, subject: &Subject) -> rusqlite::Result<Stored> {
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
            genres: split(r.get(7)?),
            similar: split(r.get(8)?),
            imdb: r.get::<_, Option<String>>(9)?.unwrap_or_default(),
        })
    };
    const COLUMNS: &str =
        "SELECT tmdb_id, title, year, overview, poster, rating, cast_json, genres, similar,
             imdb_id";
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
    if let Some(item) = target.item {
        app.look_ahead(user.session.clone(), item);
    }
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
        stored.genres = of_show.genres;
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
    let season_posters = match &subject {
        Subject::Show { library, series } => db
            .prepare(
                "SELECT season, poster FROM season_meta WHERE library_id = ?1 AND series = ?2",
            )?
            .query_map(params![library, series], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?,
        _ => Vec::new(),
    };
    let (mut imdb, mut tomatoes) = crate::ratings::of(&db, &stored.imdb)?;
    // What this viewer has turned off. Hiding a named rating must not bring
    // the stand-in rating out in its place.
    let (no_imdb, no_tomatoes, no_other) = crate::api::hidden_ratings(&db, user.id)?;
    let named = imdb.is_some() || tomatoes.is_some();
    imdb = imdb.filter(|_| !no_imdb);
    tomatoes = tomatoes.filter(|_| !no_tomatoes);
    if no_other || (named && imdb.is_none() && tomatoes.is_none()) {
        stored.rating = None;
    }
    // Whose the other rating is.
    let anidb = shoko
        || match target.item {
            Some(item) => from_shoko(&db, item)?,
            None => false,
        };
    let rated_by = match stored.tmdb_id {
        _ if anidb => "AniDB",
        Some(id) if id < 0 => "TheTVDB",
        _ => "TMDB",
    };
    Ok(Json(Details {
        imdb,
        tomatoes,
        rated_by: rated_by.into(),
        season_posters,
        // TheTVDB's entries are kept under negative numbers.
        tvdb: stored.tmdb_id.is_some_and(|id| id < 0),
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
        genres: stored.genres,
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

/// Matches a show to something else: its entry, then its episodes'.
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
    fetch_episodes(app, client, library, Some(series), false).await?;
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
            store_show(&app.db(), library, &series, Some(&found), true)?;
            fetch_episodes(&app, &client, library, Some(&series), true).await?;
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
    unpin(&app.db(), &subject)?;
    match subject {
        Subject::Show { library, series } => {
            apply_show(&app, &client, library, &series, &found).await?
        }
        Subject::Film { item, .. } => store_item(&app.db(), item, Some(&found), None, true)?,
        _ => {}
    }
    Ok(StatusCode::NO_CONTENT)
}

/// How many recommendations are shown.
const SIMILAR: usize = 24;

/// Something in the library that might be recommended, or that someone is in.
pub(crate) struct Candidate {
    pub(crate) item: Item,
    pub(crate) id: Option<i64>,
    genres: Vec<String>,
    /// The stored list, read only when a person is looked for.
    pub(crate) cast: String,
}

/// The films, or the shows, that this user can see.
pub(crate) fn candidates(
    db: &Connection,
    user: i64,
    films: bool,
) -> rusqlite::Result<Vec<Candidate>> {
    const VISIBLE: &str = "(EXISTS (SELECT 1 FROM users WHERE id = ?1 AND is_admin)
        OR i.library_id IN (SELECT library_id FROM user_libraries WHERE user_id = ?1))";
    const PRESENT: &str = "EXISTS (SELECT 1 FROM edition_items ei JOIN files f
        ON f.edition_id = ei.edition_id WHERE ei.item_id = i.id AND f.present)";
    let sql = if films {
        format!(
            "SELECT i.id, i.library_id, COALESCE(m.title, i.title), NULL, m.poster, m.year,
               COALESCE((SELECT watched FROM watched WHERE user_id = ?1 AND item_id = i.id), 0),
               0, 0, m.tmdb_id, m.genres, m.cast_json
             FROM items i JOIN libraries l ON l.id = i.library_id AND l.media = 'movies'
             JOIN item_meta m ON m.item_id = i.id
             WHERE {VISIBLE} AND {PRESENT}"
        )
    } else {
        format!(
            "SELECT MIN(i.id), i.library_id, COALESCE(s.title, s.series), s.series, s.poster,
               s.year, 0, COUNT(*),
               SUM(NOT COALESCE((SELECT watched FROM watched
                   WHERE user_id = ?1 AND item_id = i.id), 0)),
               s.tmdb_id, s.genres, s.cast_json
             FROM items i JOIN libraries l ON l.id = i.library_id AND l.media IN ('tv', 'anime')
             LEFT JOIN item_meta m ON m.item_id = i.id
             JOIN show_meta s ON s.library_id = i.library_id
               AND s.series = COALESCE(m.show, i.series)
             WHERE {VISIBLE} AND {PRESENT}
               AND NOT EXISTS (SELECT 1 FROM user_prefs p
                   WHERE p.user_id = ?1 AND p.hide_filler AND m.filler)
             GROUP BY s.library_id, s.series"
        )
    };
    db.prepare(&sql)?
        .query_map([user], |r| {
            let watched: bool = r.get(6)?;
            let episodes: i64 = r.get(7)?;
            let unwatched: i64 = r.get(8)?;
            Ok(Candidate {
                item: Item {
                    id: r.get(0)?,
                    library_id: r.get(1)?,
                    title: r.get(2)?,
                    series: r.get(3)?,
                    poster: r.get(4)?,
                    year: r.get(5)?,
                    watched,
                    episodes,
                    unwatched,
                    position_ms: 0,
                    season: None,
                    episode: None,
                    season_title: None,
                    duration_ms: 0,
                },
                id: r.get(9)?,
                genres: split(r.get(10)?),
                cast: r.get::<_, Option<String>>(11)?.unwrap_or_default(),
            })
        })?
        .collect()
}

/// What else in the library is like this: what TMDB or Shoko suggests first,
/// then whatever shares the most genres.
async fn similar(
    State(app): State<Shared>,
    user: User,
    Query(target): Query<Target>,
) -> Reply<Json<Vec<Item>>> {
    let db = app.db();
    let subject = subject(&db, &user, &target)?;
    let source = stored(&db, &subject)?;
    let films = matches!(subject, Subject::Film { .. });
    if !films && !matches!(subject, Subject::Show { .. }) {
        return Ok(Json(Vec::new()));
    }
    let candidates = candidates(&db, user.id, films)?;

    // Never itself, and not the same film twice.
    let own = |c: &Candidate| match &subject {
        Subject::Show { library, series } => {
            c.item.library_id == *library && c.item.series.as_ref() == Some(series)
        }
        Subject::Film { item, .. } => {
            c.item.id == *item || (source.tmdb_id.is_some() && c.id == source.tmdb_id)
        }
        _ => false,
    };
    let suggested = |c: &Candidate| match &c.item.series {
        // Shoko's suggestions are show keys; TMDB's are its own ids.
        Some(key) if key.starts_with("shoko:") => source.similar.contains(key),
        _ => {
            c.id.is_some_and(|id| source.similar.contains(&id.to_string()))
        }
    };
    let mut scored: Vec<(usize, Item)> = candidates
        .into_iter()
        .filter(|c| !own(c))
        .filter_map(|c| {
            let shared = c
                .genres
                .iter()
                .filter(|g| source.genres.contains(g))
                .count();
            let enough = shared >= source.genres.len().clamp(1, 2);
            let score = if suggested(&c) {
                100 + shared
            } else if enough {
                shared
            } else {
                return None;
            };
            Some((score, c.item))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
    Ok(Json(
        scored.into_iter().take(SIMILAR).map(|(_, i)| i).collect(),
    ))
}

/// Posters, fetched once and then served from disk. Only images already named
/// by the library are fetched. No sign-in: an image element cannot send one,
/// and the names are TMDB's public ones.
async fn artwork(State(app): State<Shared>, UrlPath(name): UrlPath<String>) -> Reply<Response> {
    if tmdb::image_name(&name).as_deref() != Some(name.as_str()) {
        return Err(NOT_FOUND);
    }
    let path = app.artwork_dir.join(&name);
    // A kept TMDB image was checked when it was fetched, and asking again means
    // searching every cast list in the library, for every poster on the screen.
    let kept = match name.starts_with("shoko") {
        true => None,
        false => tokio::fs::read(&path).await.ok(),
    };
    let bytes = match kept {
        Some(bytes) => bytes,
        None => fetched(&app, &name, &path).await?,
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
            // Shoko's images come from the owner's own server.
            (
                header::CACHE_CONTROL,
                if name.starts_with("shoko") {
                    "private, max-age=31536000, immutable"
                } else {
                    "public, max-age=31536000, immutable"
                },
            ),
        ],
        bytes,
    )
        .into_response())
}

/// An image the library refers to, from the copy here or from its source.
async fn fetched(app: &Shared, name: &str, path: &std::path::Path) -> Reply<Vec<u8>> {
    let known: bool = app.db().query_row(
        // Cast photos are named inside the stored list.
        "SELECT EXISTS (SELECT 1 FROM item_meta WHERE poster = ?1 OR collection_poster = ?1
                 OR instr(cast_json, '\"' || ?1 || '\"') > 0)
             OR EXISTS (SELECT 1 FROM season_meta WHERE poster = ?1)
             OR EXISTS (SELECT 1 FROM show_meta WHERE poster = ?1
                 OR instr(cast_json, '\"' || ?1 || '\"') > 0)",
        [name],
        |r| r.get(0),
    )?;
    if !known && !app.offered().contains(name) {
        return Err(NOT_FOUND);
    }
    match tokio::fs::read(path).await {
        Ok(bytes) => Ok(bytes),
        // An uploaded picture has nowhere else to come from.
        Err(_) if name.starts_with("own") => Err(NOT_FOUND),
        Err(_) => {
            let bytes = if name.starts_with("shoko") {
                shoko::image(app, name).await.ok_or(NOT_FOUND)?
            } else {
                client(app)?.image(name).await?
            };
            // Written aside first, so a half-written file is never served.
            let part = app
                .artwork_dir
                .join(format!("{name}.{}", crate::auth::random_hex::<8>()));
            let saved = async {
                tokio::fs::create_dir_all(&app.artwork_dir).await?;
                tokio::fs::write(&part, &bytes).await?;
                tokio::fs::rename(&part, path).await
            };
            if let Err(e) = saved.await {
                eprintln!("cannot keep artwork: {e}");
            }
            Ok(bytes)
        }
    }
}

async fn key_status(State(app): State<Shared>, _: Admin) -> Reply<Json<KeyStatus>> {
    let db = app.db();
    // Films by item, shows once each; "other" libraries never get posters.
    let (with_posters, total) = db.query_row(
        "WITH titles AS (
           SELECT m.poster FROM items i JOIN libraries l ON l.id = i.library_id
             LEFT JOIN item_meta m ON m.item_id = i.id WHERE l.media = 'movies'
           UNION ALL
           SELECT s.poster FROM (
             SELECT DISTINCT i.library_id AS library, COALESCE(m.show, i.series) AS series
             FROM items i JOIN libraries l ON l.id = i.library_id
             LEFT JOIN item_meta m ON m.item_id = i.id
             WHERE l.media IN ('tv', 'anime') AND COALESCE(m.show, i.series) IS NOT NULL) t
           LEFT JOIN show_meta s ON s.library_id = t.library AND s.series = t.series
         ) SELECT COUNT(poster), COUNT(*) FROM titles",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(Json(KeyStatus {
        built_in: app.tmdb.key.is_some(),
        omdb: secret(&db, "omdb")?.is_some(),
        own: own_key(&db)?.is_some(),
        tvdb: app.tmdb.tvdb.key.is_some() || secret(&db, "tvdb")?.is_some(),
        tvdb_own: secret(&db, "tvdb")?.is_some(),
        problem: app
            .problem
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone(),
        with_posters,
        total,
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

/// Saves the owner's TheTVDB key after signing in with it, or removes it.
async fn save_tvdb_key(
    State(app): State<Shared>,
    _: Admin,
    Json(body): Json<TvdbKey>,
) -> Reply<StatusCode> {
    let (key, pin) = (body.key.trim().to_owned(), body.pin.trim().to_owned());
    let bad = |text: &String| text.len() > 200 || !text.bytes().all(|b| b.is_ascii_graphic());
    if bad(&key) || bad(&pin) {
        return Err(Failure(
            StatusCode::BAD_REQUEST,
            "that is not a TheTVDB key",
        ));
    }
    if !key.is_empty() {
        let mut config = app.tmdb.tvdb.clone();
        config.key = Some(key.clone());
        config.pin = Some(pin.clone()).filter(|p| !p.is_empty());
        let client = crate::tvdb::Client::new(&config, reqwest::Client::new());
        client.ok_or(Error::Tvdb)?.sign_in().await?;
    }
    let libraries: Vec<i64> = {
        let db = app.db();
        for (name, value) in [("tvdb", &key), ("tvdb_pin", &pin)] {
            if value.is_empty() {
                db.execute("DELETE FROM secrets WHERE key = ?1", [name])?;
            } else {
                db.execute(
                    "INSERT INTO secrets (key, value) VALUES (?1, ?2)
                     ON CONFLICT DO UPDATE SET value = excluded.value",
                    [name, value],
                )?;
            }
        }
        db.prepare(
            "SELECT DISTINCT f.library_id FROM folders f JOIN libraries l ON l.id = f.library_id
             WHERE l.media IN ('tv', 'anime')",
        )?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?
    };
    // Shows that were not found are looked for again.
    if !key.is_empty() {
        for library in libraries {
            let app = app.clone();
            tokio::spawn(async move { fetch_library(&app, library, true).await });
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Enough for any poster, and no more.
const LARGEST_POSTER: usize = 8 * 1024 * 1024;

/// Lets fetching choose the poster again. An uploaded one is let go of at once.
fn unpin(db: &Connection, subject: &Subject) -> rusqlite::Result<()> {
    const SET: &str = "SET own_poster = 0,
        poster = CASE WHEN poster LIKE 'own%' THEN NULL ELSE poster END";
    match subject {
        Subject::Show { library, series } => db.execute(
            &format!("UPDATE show_meta {SET} WHERE library_id = ?1 AND series = ?2"),
            params![library, series],
        )?,
        Subject::Film { item, .. }
        | Subject::Episode { item, .. }
        | Subject::Other { item, .. } => db.execute(
            &format!("UPDATE item_meta {SET} WHERE item_id = ?1"),
            [item],
        )?,
    };
    Ok(())
}

fn pin(db: &Connection, subject: &Subject, poster: &str) -> rusqlite::Result<()> {
    match subject {
        Subject::Show { library, series } => db.execute(
            "INSERT INTO show_meta (library_id, series, poster, own_poster) VALUES (?1, ?2, ?3, 1)
             ON CONFLICT (library_id, series) DO UPDATE SET poster = excluded.poster,
                 own_poster = 1",
            params![library, series, poster],
        )?,
        Subject::Film { item, .. }
        | Subject::Episode { item, .. }
        | Subject::Other { item, .. } => db.execute(
            "INSERT INTO item_meta (item_id, poster, own_poster) VALUES (?1, ?2, 1)
             ON CONFLICT (item_id) DO UPDATE SET poster = excluded.poster, own_poster = 1",
            params![item, poster],
        )?,
    };
    Ok(())
}

/// The posters to choose between: TMDB's, for what it knows.
async fn posters(
    State(app): State<Shared>,
    user: User,
    _: Admin,
    Query(target): Query<Target>,
) -> Reply<Json<PosterChoices>> {
    let (kind, id, chosen) = {
        let db = app.db();
        let subject = subject(&db, &user, &target)?;
        let chosen: bool = match &subject {
            Subject::Show { library, series } => db.query_row(
                "SELECT own_poster FROM show_meta WHERE library_id = ?1 AND series = ?2",
                params![library, series],
                |r| r.get(0),
            ),
            Subject::Film { item, .. }
            | Subject::Episode { item, .. }
            | Subject::Other { item, .. } => db.query_row(
                "SELECT own_poster FROM item_meta WHERE item_id = ?1",
                [item],
                |r| r.get(0),
            ),
        }
        .optional()?
        .unwrap_or_default();
        let kind = match &subject {
            Subject::Film { .. } => Some(Kind::Movie),
            Subject::Show { series, .. } if !series.starts_with("shoko:") => Some(Kind::Tv),
            _ => None,
        };
        // Shoko's and TheTVDB's numbers mean nothing to TMDB.
        let shoko = match target.item {
            Some(item) => from_shoko(&db, item)?,
            None => false,
        };
        let id = stored(&db, &subject)?
            .tmdb_id
            .filter(|id| *id > 0 && !shoko);
        (kind, id, chosen)
    };
    let mut options = Vec::new();
    if let (Some(kind), Some(id)) = (kind, id) {
        options = client(&app)?.posters(kind, id).await?;
        let mut offered = app.offered();
        if offered.len() > 5000 {
            offered.clear();
        }
        offered.extend(options.iter().cloned());
    }
    Ok(Json(PosterChoices { options, chosen }))
}

async fn pick_poster(
    State(app): State<Shared>,
    user: User,
    _: Admin,
    Query(target): Query<Target>,
    Json(body): Json<PosterChoice>,
) -> Reply<StatusCode> {
    // Only one that was just offered.
    if !app.offered().contains(&body.name) {
        return Err(NOT_FOUND);
    }
    let db = app.db();
    let subject = subject(&db, &user, &target)?;
    pin(&db, &subject, &body.name)?;
    Ok(StatusCode::NO_CONTENT)
}

/// A picture of the administrator's own.
async fn upload_poster(
    State(app): State<Shared>,
    user: User,
    _: Admin,
    Query(target): Query<Target>,
    bytes: Bytes,
) -> Reply<StatusCode> {
    let extension = if bytes.starts_with(b"\x89PNG") {
        "png"
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        "jpg"
    } else {
        return Err(Failure(
            StatusCode::BAD_REQUEST,
            "choose a JPEG or PNG picture",
        ));
    };
    let subject = subject(&app.db(), &user, &target)?;
    let name = format!("own{}.{extension}", crate::auth::random_hex::<16>());
    let saved = async {
        tokio::fs::create_dir_all(&app.artwork_dir).await?;
        tokio::fs::write(app.artwork_dir.join(&name), &bytes).await
    };
    saved.await.map_err(|e| {
        eprintln!("cannot keep a poster: {e}");
        Failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "the picture could not be saved",
        )
    })?;
    pin(&app.db(), &subject, &name)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Gives the choice back; updating the details then fetches the usual one.
async fn automatic_poster(
    State(app): State<Shared>,
    user: User,
    _: Admin,
    Query(target): Query<Target>,
) -> Reply<StatusCode> {
    let db = app.db();
    let subject = subject(&db, &user, &target)?;
    unpin(&db, &subject)?;
    Ok(StatusCode::NO_CONTENT)
}
