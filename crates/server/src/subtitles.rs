//! Text subtitles taken out of a file when asked for, as WebVTT, and which
//! tracks each viewer prefers.

use crate::api::{App, Failure, NOT_FOUND, Reply, Shared, User, require_item};
use crate::play;
use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use axum::{Json, Router};
use fenrir_domain::api::*;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/items/{id}/choice", put(choose))
        .route("/api/subtitles/{ticket}/{number}", get(subtitles))
}

/// What a choice applies to: a whole show, or a single film.
fn scope(db: &Connection, item: i64) -> rusqlite::Result<String> {
    db.query_row(
        "SELECT CASE WHEN l.media IN ('tv', 'anime') AND COALESCE(m.show, i.series) IS NOT NULL
           THEN i.library_id || '/' || COALESCE(m.show, i.series) ELSE 'item:' || i.id END
         FROM items i JOIN libraries l ON l.id = i.library_id
         LEFT JOIN item_meta m ON m.item_id = i.id WHERE i.id = ?1",
        [item],
        |r| r.get(0),
    )
}

pub fn chosen(db: &Connection, user: i64, item: i64) -> rusqlite::Result<TrackChoice> {
    let scope = scope(db, item)?;
    let stored: Option<(Option<String>, Option<String>)> = db
        .query_row(
            "SELECT audio, subtitle FROM track_choice WHERE user_id = ?1 AND scope = ?2",
            params![user, scope],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let read = |text: Option<String>| text.and_then(|t| serde_json::from_str(&t).ok());
    let (audio, subtitle) = stored.unwrap_or_default();
    Ok(TrackChoice {
        audio: read(audio),
        subtitle: read(subtitle),
    })
}

/// Remembers what was picked; whatever is not mentioned stays as it was.
async fn choose(
    State(app): State<Shared>,
    user: User,
    UrlPath(id): UrlPath<i64>,
    Json(choice): Json<TrackChoice>,
) -> Reply<StatusCode> {
    let db = app.db();
    require_item(&db, &user, id)?;
    let write = |name: &Option<TrackName>| {
        name.as_ref()
            .filter(|n| n.language.len() <= 40 && n.title.len() <= 200)
            .and_then(|n| serde_json::to_string(n).ok())
    };
    db.execute(
        "INSERT INTO track_choice (user_id, scope, audio, subtitle) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (user_id, scope) DO UPDATE SET audio = COALESCE(excluded.audio, audio),
             subtitle = COALESCE(excluded.subtitle, subtitle)",
        params![
            user.id,
            scope(&db, id)?,
            write(&choice.audio),
            write(&choice.subtitle)
        ],
    )?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Shift {
    /// Where the stream being watched begins within the film.
    #[serde(default)]
    offset: i64,
}

/// The ticket is the credential, as for the video itself.
async fn subtitles(
    State(app): State<Shared>,
    UrlPath((ticket, number)): UrlPath<(String, usize)>,
    Query(shift): Query<Shift>,
) -> Reply<Response> {
    let (path, item) = app.ticketed(&ticket).await?;
    let text = extract(&app, &path, item, number).await?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/vtt; charset=utf-8"),
            (header::CACHE_CONTROL, "private, no-store"),
            // The desktop client's player loads these from another origin.
            (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
        ],
        shifted(&text, shift.offset.max(0)),
    )
        .into_response())
}

const FAILED: Failure = Failure(
    StatusCode::UNSUPPORTED_MEDIA_TYPE,
    "the subtitles could not be read",
);

/// Reading them means reading the whole file, so the result is kept.
async fn extract(app: &App, path: &std::path::Path, item: i64, number: usize) -> Reply<String> {
    // A replaced file has another size or time, and so another name here.
    let meta = tokio::fs::metadata(path).await.map_err(|_| NOT_FOUND)?;
    let changed = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let dir = app.transcode_dir.join("subtitles");
    let name = format!("{item}-{number}-{}-{changed}.vtt", meta.len());
    let kept = dir.join(&name);
    if let Ok(text) = tokio::fs::read_to_string(&kept).await {
        return Ok(text);
    }
    let lock = app
        .extracting
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(name)
        .or_default()
        .clone();
    let _one_reader = lock.lock().await;
    let _turn = app.extractors.acquire().await.map_err(|_| FAILED)?;
    // Someone else may have read it while this waited.
    if let Ok(text) = tokio::fs::read_to_string(&kept).await {
        return Ok(text);
    }
    let text = play::subtitles(path, number).await.ok_or(FAILED)?;
    let part = kept.with_extension(crate::auth::random_hex::<8>());
    let saved = async {
        tokio::fs::create_dir_all(&dir).await?;
        tokio::fs::write(&part, &text).await?;
        tokio::fs::rename(&part, &kept).await
    };
    if let Err(e) = saved.await {
        eprintln!("cannot keep subtitles: {e}");
    }
    Ok(text)
}

/// `hh:mm:ss.mmm` or `mm:ss.mmm`, in milliseconds.
fn millis(stamp: &str) -> Option<i64> {
    let (clock, fraction) = stamp.split_once('.')?;
    let mut seconds = 0;
    for part in clock.split(':') {
        seconds = seconds * 60 + part.parse::<i64>().ok()?;
    }
    Some(seconds * 1000 + fraction.parse::<i64>().ok()?)
}

fn stamp(ms: i64) -> String {
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

/// Moves every cue earlier by `offset`, dropping those already over.
fn shifted(vtt: &str, offset: i64) -> String {
    if offset == 0 {
        return vtt.to_owned();
    }
    let vtt = vtt.replace("\r\n", "\n");
    let blocks = vtt.split("\n\n").filter_map(|block| {
        let mut over = false;
        let lines: Vec<String> = block
            .lines()
            .map(|line| {
                let Some((from, rest)) = line.split_once(" --> ") else {
                    return line.to_owned();
                };
                let (to, settings) = rest.split_once(' ').unwrap_or((rest, ""));
                let (Some(from), Some(to)) = (millis(from), millis(to)) else {
                    return line.to_owned();
                };
                over = to <= offset;
                let times = format!(
                    "{} --> {}",
                    stamp((from - offset).max(0)),
                    stamp((to - offset).max(0))
                );
                format!("{times} {settings}").trim_end().to_owned()
            })
            .collect();
        (!over).then(|| lines.join("\n"))
    });
    blocks.collect::<Vec<_>>().join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cues_move_with_the_start_of_the_stream() {
        let vtt =
            "WEBVTT\n\n00:05.000 --> 00:06.000\nGone\n\n00:01:10.500 --> 00:01:12.000 line:0\nKept";
        assert_eq!(
            shifted(vtt, 60_000),
            "WEBVTT\n\n00:00:10.500 --> 00:00:12.000 line:0\nKept"
        );
        assert_eq!(shifted(vtt, 0), vtt);
    }
}
