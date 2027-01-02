//! Ratings that say whose they are: IMDb's, from the files it publishes for
//! personal use, and Rotten Tomatoes', by way of OMDb and the owner's free key.

use crate::api::{Admin, Failure, Reply, Shared};
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::put;
use axum::{Json, Router};
use fenrir_domain::api::OwnKey;
use flate2::read::GzDecoder;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;

const HOUR: i64 = 3600;
/// IMDb's figures move slowly.
const WEEK: i64 = 7 * 24 * HOUR;
/// And Rotten Tomatoes' are asked for one at a time, from a daily allowance.
const MONTH: i64 = 30 * 24 * HOUR;
/// A free OMDb key allows a thousand a day.
const ASKS: usize = 900;
/// Far more than IMDb's files; stops a server that never finishes.
const LARGEST: u64 = 1 << 30;

/// One at a time: the files are large.
static BUSY: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/metadata/omdb", put(save_key))
}

/// An IMDb number such as `tt0133093`.
pub fn imdb_id(text: &str) -> Option<String> {
    let number = text.strip_prefix("tt")?;
    let plain = (5..=12).contains(&number.len()) && number.bytes().all(|b| b.is_ascii_digit());
    plain.then(|| text.to_owned())
}

/// What is known about one title: IMDb out of ten, Rotten Tomatoes out of 100.
pub fn of(db: &Connection, id: &str) -> rusqlite::Result<(Option<f64>, Option<i64>)> {
    let found = db
        .query_row(
            "SELECT imdb, tomatoes FROM scores WHERE imdb_id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(found.unwrap_or_default())
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn key(db: &Connection) -> rusqlite::Result<Option<String>> {
    db.query_row("SELECT value FROM secrets WHERE key = 'omdb'", [], |r| {
        r.get(0)
    })
    .optional()
}

/// Brings ratings up to date, fetching only when something needs it.
pub async fn update(app: &Shared) {
    let _one = BUSY.lock().await;
    if let Err(why) = episodes(app).await {
        eprintln!("IMDb's episode list: {why}");
    }
    if let Err(why) = imdb(app).await {
        eprintln!("IMDb's ratings: {why}");
    }
    if let Err(why) = tomatoes(app).await {
        eprintln!("OMDb: {why}");
    }
}

/// Keeps them current for the life of the server.
pub fn keep_current(app: &Shared) {
    let app = app.clone();
    tokio::spawn(async move {
        // Libraries matched before IMDb numbers were kept are asked about once.
        let old: Vec<i64> = {
            let db = app.db();
            db.prepare(
                "SELECT i.library_id FROM items i JOIN item_meta m ON m.item_id = i.id
                   JOIN libraries l ON l.id = i.library_id AND l.media = 'movies'
                   WHERE m.imdb_id IS NULL AND m.tmdb_id IS NOT NULL
                 UNION SELECT library_id FROM show_meta
                   WHERE imdb_id IS NULL AND tmdb_id IS NOT NULL",
            )
            .and_then(|mut q| q.query_map([], |r| r.get(0))?.collect())
            .unwrap_or_default()
        };
        for library in old {
            crate::metadata::fetch_in_background(&app, library);
        }
        loop {
            update(&app).await;
            tokio::time::sleep(Duration::from_secs(6 * HOUR as u64)).await;
        }
    });
}

/// A file of IMDb's, kept only as long as it takes to read.
async fn download(app: &Shared, name: &str) -> Result<PathBuf, String> {
    let url = format!("{}/{name}", app.tmdb.imdb);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15 * 60))
        .build()
        .map_err(|e| e.to_string())?;
    let mut reply = client
        .get(url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())?;
    // Beside the artwork, not in /tmp, which is small memory in a container.
    tokio::fs::create_dir_all(&app.artwork_dir)
        .await
        .map_err(|e| e.to_string())?;
    let path = app
        .artwork_dir
        .join(format!("{name}.{}", crate::auth::random_hex::<8>()));
    let written = async {
        let mut file = tokio::fs::File::create(&path).await?;
        let mut size = 0;
        while let Some(chunk) = reply.chunk().await.map_err(std::io::Error::other)? {
            size += chunk.len() as u64;
            if size > LARGEST {
                return Err(std::io::Error::other("the file is too large"));
            }
            file.write_all(&chunk).await?;
        }
        file.flush().await
    };
    if let Err(e) = written.await {
        let _ = tokio::fs::remove_file(&path).await;
        return Err(e.to_string());
    }
    Ok(path)
}

/// Reads a downloaded file's rows, off the threads that serve people.
async fn read<T: Send + 'static>(
    path: PathBuf,
    mut row: impl FnMut(&[&str]) -> Option<T> + Send + 'static,
) -> Result<Vec<T>, String> {
    tokio::task::spawn_blocking(move || {
        let found = (|| {
            let file = std::fs::File::open(&path)?;
            let mut found = Vec::new();
            for line in BufReader::new(GzDecoder::new(file)).lines() {
                let line = line?;
                let mut fields = [""; 4];
                for (field, text) in fields.iter_mut().zip(line.split('\t')) {
                    *field = text;
                }
                found.extend(row(&fields));
            }
            Ok::<_, std::io::Error>(found)
        })();
        let _ = std::fs::remove_file(&path);
        found.map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Finds each episode's own number from its show's, season and episode.
async fn episodes(app: &Shared) -> Result<(), String> {
    if app.tmdb.imdb.is_empty() {
        return Ok(());
    }
    // New ones at most daily; ones IMDb did not list yet, weekly.
    let (wanted, last) = {
        let db = app.db();
        let last: i64 = db
            .query_row(
                "SELECT value FROM settings WHERE key = 'imdb_episodes_at'",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map_err(|e| e.to_string())?
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let again = now() - last >= WEEK;
        let wanted: Vec<(i64, String, i64, i64, bool)> = db
            .prepare(
                "SELECT i.id, s.imdb_id, m.season, m.episode, m.imdb_id IS NULL
                 FROM items i JOIN item_meta m ON m.item_id = i.id
                 JOIN show_meta s ON s.library_id = i.library_id AND s.series = i.series
                 WHERE s.imdb_id != '' AND m.source IS NULL AND m.season IS NOT NULL
                   AND m.episode IS NOT NULL AND (m.imdb_id IS NULL OR (?1 AND m.imdb_id = ''))",
            )
            .and_then(|mut q| {
                q.query_map([again], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                })?
                .collect()
            })
            .map_err(|e| e.to_string())?;
        (wanted, last)
    };
    let new = wanted.iter().any(|w| w.4);
    if wanted.is_empty() || (new && last != 0 && now() - last < 24 * HOUR) {
        return Ok(());
    }
    let shows: HashSet<String> = wanted.iter().map(|w| w.1.clone()).collect();
    let file = download(app, "title.episode.tsv.gz").await?;
    let listed = read(file, move |f| {
        shows.contains(f[1]).then_some(())?;
        let place = (f[1].to_owned(), f[2].parse().ok()?, f[3].parse().ok()?);
        Some((place, imdb_id(f[0])?))
    })
    .await?;
    let listed: HashMap<(String, i64, i64), String> = listed.into_iter().collect();
    let mut db = app.db();
    let tx = db.transaction().map_err(|e| e.to_string())?;
    for (item, show, season, episode, _) in wanted {
        let id = listed.get(&(show, season, episode));
        tx.execute(
            "UPDATE item_meta SET imdb_id = ?2 WHERE item_id = ?1",
            params![item, id.map_or("", String::as_str)],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.execute(
        "INSERT INTO settings (key, value) VALUES ('imdb_episodes_at', ?1)
         ON CONFLICT DO UPDATE SET value = excluded.value",
        [now().to_string()],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

/// Every number in the library, with when each source was last asked.
const OURS: &str = "SELECT ids.imdb_id FROM
    (SELECT imdb_id FROM item_meta WHERE imdb_id != ''
     UNION SELECT imdb_id FROM show_meta WHERE imdb_id != '') ids
    LEFT JOIN scores s ON s.imdb_id = ids.imdb_id";

fn due(db: &Connection, column: &str, age: i64) -> rusqlite::Result<Vec<String>> {
    db.prepare(&format!("{OURS} WHERE COALESCE(s.{column}, 0) <= ?1"))?
        .query_map([now() - age], |r| r.get(0))?
        .collect()
}

async fn imdb(app: &Shared) -> Result<(), String> {
    if app.tmdb.imdb.is_empty() {
        return Ok(());
    }
    let wanted = due(&app.db(), "imdb_at", WEEK).map_err(|e| e.to_string())?;
    if wanted.is_empty() {
        return Ok(());
    }
    // One file covers everything, so all of the library is refreshed at once.
    let all = due(&app.db(), "imdb_at", -HOUR).map_err(|e| e.to_string())?;
    let ids: HashSet<String> = all.iter().cloned().collect();
    let file = download(app, "title.ratings.tsv.gz").await?;
    let listed = read(file, move |f| {
        ids.contains(f[0]).then_some(())?;
        Some((f[0].to_owned(), f[1].parse::<f64>().ok()?))
    })
    .await?;
    let listed: HashMap<String, f64> = listed.into_iter().collect();
    let mut db = app.db();
    let tx = db.transaction().map_err(|e| e.to_string())?;
    for id in all {
        tx.execute(
            "INSERT INTO scores (imdb_id, imdb, imdb_at) VALUES (?1, ?2, ?3)
             ON CONFLICT DO UPDATE SET imdb = excluded.imdb, imdb_at = excluded.imdb_at",
            params![id, listed.get(&id), now()],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())
}

/// OMDb's answer for one title.
async fn ask(app: &Shared, key: &str, id: &str) -> Result<Option<i64>, &'static str> {
    const AWAY: &str = "OMDb did not answer";
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|_| AWAY)?;
    // Errors are reduced to words: their text would contain the key.
    let reply = client
        .get(&app.tmdb.omdb)
        .query(&[("apikey", key), ("i", id)])
        .send()
        .await
        .map_err(|_| AWAY)?;
    match reply.status().as_u16() {
        200 => {}
        401 => return Err("OMDb refused the key, or its daily allowance is used up"),
        _ => return Err(AWAY),
    }
    let found: Value = reply.json().await.map_err(|_| AWAY)?;
    Ok(found["Ratings"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|r| r["Source"] == "Rotten Tomatoes")
        .and_then(|r| r["Value"].as_str()?.strip_suffix('%')?.parse().ok())
        .filter(|score| (0..=100).contains(score)))
}

async fn tomatoes(app: &Shared) -> Result<(), String> {
    if app.tmdb.omdb.is_empty() {
        return Ok(());
    }
    let (key, wanted) = {
        let db = app.db();
        let Some(key) = key(&db).map_err(|e| e.to_string())? else {
            return Ok(());
        };
        // Films and shows; OMDb has nothing of this kind for episodes.
        let wanted: Vec<String> = db
            .prepare(
                "SELECT ids.imdb_id FROM
                   (SELECT imdb_id FROM item_meta WHERE imdb_id != '' AND season IS NULL
                    UNION SELECT imdb_id FROM show_meta WHERE imdb_id != '') ids
                 LEFT JOIN scores s ON s.imdb_id = ids.imdb_id
                 WHERE COALESCE(s.omdb_at, 0) <= ?1 LIMIT ?2",
            )
            .and_then(|mut q| {
                q.query_map(params![now() - MONTH, ASKS as i64], |r| r.get(0))?
                    .collect()
            })
            .map_err(|e| e.to_string())?;
        (key, wanted)
    };
    for id in wanted {
        let score = ask(app, &key, &id).await?;
        app.db()
            .execute(
                "INSERT INTO scores (imdb_id, tomatoes, omdb_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT DO UPDATE SET tomatoes = excluded.tomatoes,
                     omdb_at = excluded.omdb_at",
                params![id, score, now()],
            )
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Saves the owner's OMDb key after trying it, or removes it when empty.
async fn save_key(
    State(app): State<Shared>,
    _: Admin,
    Json(body): Json<OwnKey>,
) -> Reply<StatusCode> {
    let key = body.key.trim().to_owned();
    if key.is_empty() {
        let db = app.db();
        db.execute("DELETE FROM secrets WHERE key = 'omdb'", [])?;
        db.execute("UPDATE scores SET tomatoes = NULL, omdb_at = 0", [])?;
        return Ok(StatusCode::NO_CONTENT);
    }
    if key.len() > 100 || !key.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(Failure(StatusCode::BAD_REQUEST, "that is not an OMDb key"));
    }
    ask(&app, &key, "tt0133093")
        .await
        .map_err(|why| Failure(StatusCode::BAD_GATEWAY, why))?;
    {
        let db = app.db();
        db.execute(
            "INSERT INTO secrets (key, value) VALUES ('omdb', ?1)
             ON CONFLICT DO UPDATE SET value = excluded.value",
            [&key],
        )?;
        db.execute("UPDATE scores SET omdb_at = 0", [])?;
    }
    let app = app.clone();
    tokio::spawn(async move { update(&app).await });
    Ok(StatusCode::NO_CONTENT)
}
