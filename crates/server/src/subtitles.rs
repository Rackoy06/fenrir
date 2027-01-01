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
use std::path::{Path, PathBuf};

/// Numbers from here on are files beside the video, not tracks inside it.
const BESIDE: usize = 1000;

/// Large enough for a full Japanese or Chinese font.
const LARGEST_FONT: u64 = 30 * 1024 * 1024;

/// Subtitle files next to a video and named after it, such as
/// `Film.en.forced.srt` beside `Film.mkv`.
pub fn beside(video: &Path) -> Vec<(PathBuf, Track)> {
    let (Some(folder), Some(stem)) = (video.parent(), video.file_stem()) else {
        return Vec::new();
    };
    let prefix = format!("{}.", stem.to_string_lossy());
    let mut found: Vec<(PathBuf, String)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let rest = path
                .file_name()?
                .to_str()?
                .strip_prefix(&prefix)?
                .to_owned();
            let kind = path.extension()?.to_str()?.to_ascii_lowercase();
            // A link must not lead anywhere else on the server.
            let here = std::fs::canonicalize(&path).is_ok_and(|p| p.parent() == Some(folder));
            (here && matches!(kind.as_str(), "srt" | "ass" | "ssa" | "vtt")).then_some((path, rest))
        })
        .collect();
    found.sort();
    found
        .into_iter()
        .enumerate()
        .map(|(index, (path, rest))| {
            let mut words: Vec<&str> = rest.split('.').collect();
            words.pop();
            let language = match words.first() {
                Some(code) if matches!(code.len(), 2 | 3) && *code != "sdh" => {
                    words.remove(0).to_ascii_lowercase()
                }
                _ => String::new(),
            };
            let track = Track {
                number: BESIDE + index,
                language,
                title: words
                    .iter()
                    .filter(|w| !w.eq_ignore_ascii_case("forced"))
                    .copied()
                    .collect::<Vec<_>>()
                    .join(" "),
                default: false,
                forced: words.iter().any(|w| w.eq_ignore_ascii_case("forced")),
                styled: path.extension().is_some_and(|e| {
                    e.eq_ignore_ascii_case("ass") || e.eq_ignore_ascii_case("ssa")
                }),
            };
            (path, track)
        })
        .collect()
}

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/items/{id}/choice", put(choose))
        .route("/api/subtitles/{ticket}/{number}", get(subtitles))
        .route("/api/subtitles/{ticket}/fonts/{number}", get(font))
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
struct Wanted {
    /// Where the stream being watched begins within the film.
    #[serde(default)]
    offset: i64,
    /// `ass` for the original styling, timed to the film; otherwise WebVTT,
    /// timed to the stream.
    format: Option<String>,
}

/// The ticket is the credential, as for the video itself.
async fn subtitles(
    State(app): State<Shared>,
    UrlPath((ticket, number)): UrlPath<(String, usize)>,
    Query(wanted): Query<Wanted>,
) -> Reply<Response> {
    let (path, item) = app.ticketed(&ticket).await?;
    let (source, track) = match number.checked_sub(BESIDE) {
        Some(index) => (beside(&path).into_iter().nth(index).ok_or(NOT_FOUND)?.0, 0),
        None => (path, number),
    };
    let (ass, vtt) = extract(&app, &source, item, number, track).await?;
    let read =
        |file: PathBuf| async move { tokio::fs::read_to_string(file).await.map_err(|_| FAILED) };
    let (kind, text) = if wanted.format.as_deref() == Some("ass") {
        ("text/x-ssa; charset=utf-8", read(ass).await?)
    } else {
        let text = shifted(&read(vtt).await?, wanted.offset.max(0));
        ("text/vtt; charset=utf-8", text)
    };
    Ok(served(kind, text.into_bytes()))
}

/// A font the file carries for its subtitles.
async fn font(
    State(app): State<Shared>,
    UrlPath((ticket, number)): UrlPath<(String, usize)>,
) -> Reply<Response> {
    let (path, item) = app.ticketed(&ticket).await?;
    if !app.has_font(&ticket, number) {
        return Err(NOT_FOUND);
    }
    let kept = kept(&app, &path, item, &format!("font{number}")).await?;
    let lock = app.one_at_a_time(&kept);
    let _one_reader = lock.lock().await;
    if tokio::fs::metadata(&kept).await.is_err() {
        let _turn = app.font_extractors.acquire().await.map_err(|_| FAILED)?;
        let part = partial(&kept).await;
        let small = play::attachment(&path, number, &part).await
            && tokio::fs::metadata(&part)
                .await
                .is_ok_and(|m| m.len() <= LARGEST_FONT);
        if !small || tokio::fs::rename(&part, &kept).await.is_err() {
            let _ = tokio::fs::remove_file(&part).await;
            return Err(NOT_FOUND);
        }
    }
    let bytes = tokio::fs::read(&kept).await.map_err(|_| NOT_FOUND)?;
    Ok(served("application/octet-stream", bytes))
}

fn served(kind: &'static str, bytes: Vec<u8>) -> Response {
    (
        [
            (header::CONTENT_TYPE, kind),
            (header::CACHE_CONTROL, "private, no-store"),
            // The desktop client's player loads these from another origin.
            (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
        ],
        bytes,
    )
        .into_response()
}

const FAILED: Failure = Failure(
    StatusCode::UNSUPPORTED_MEDIA_TYPE,
    "the subtitles could not be read",
);

/// Where something read out of a file is kept. A replaced file has another size
/// or time, and so another name here.
async fn kept(app: &App, path: &Path, item: i64, what: &str) -> Reply<PathBuf> {
    let meta = tokio::fs::metadata(path).await.map_err(|_| NOT_FOUND)?;
    let changed = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let name = format!("{item}-{what}-{}-{changed}", meta.len());
    Ok(app.transcode_dir.join("subtitles").join(name))
}

/// A name to write under first, so a half-written file is never used.
async fn partial(kept: &Path) -> PathBuf {
    if let Some(dir) = kept.parent()
        && let Err(e) = tokio::fs::create_dir_all(dir).await
    {
        eprintln!("cannot keep subtitles: {e}");
    }
    let mut name = kept.as_os_str().to_owned();
    name.push(format!(".{}", crate::auth::random_hex::<8>()));
    PathBuf::from(name)
}

/// Reading a track means reading the whole file, so both forms are kept.
async fn extract(
    app: &App,
    path: &Path,
    item: i64,
    number: usize,
    track: usize,
) -> Reply<(PathBuf, PathBuf)> {
    let base = kept(app, path, item, &format!("track{number}")).await?;
    let named = |end: &str| {
        let mut name = base.clone().into_os_string();
        name.push(end);
        PathBuf::from(name)
    };
    let (ass, vtt) = (named(".ass"), named(".vtt"));
    let lock = app.one_at_a_time(&base);
    let _one_reader = lock.lock().await;
    if tokio::fs::metadata(&vtt).await.is_ok() {
        return Ok((ass, vtt));
    }
    let _turn = app.extractors.acquire().await.map_err(|_| FAILED)?;
    let (new_ass, new_vtt) = (partial(&ass).await, partial(&vtt).await);
    // The WebVTT file goes in last: its presence says both are whole.
    let done = play::subtitles(path, track, &new_ass, &new_vtt).await
        && tokio::fs::rename(&new_ass, &ass).await.is_ok()
        && tokio::fs::rename(&new_vtt, &vtt).await.is_ok();
    if done {
        return Ok((ass, vtt));
    }
    let _ = tokio::fs::remove_file(&new_ass).await;
    let _ = tokio::fs::remove_file(&new_vtt).await;
    Err(FAILED)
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
    fn files_beside_the_video_are_offered() {
        let dir = std::env::temp_dir().join(format!("fenrir-subs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = std::fs::canonicalize(dir).unwrap();
        for name in [
            "Film.mkv",
            "Film.en.forced.srt",
            "Film.srt",
            "Film 2.srt",
            "Film.en.nfo",
        ] {
            std::fs::write(dir.join(name), "x").unwrap();
        }
        let found: Vec<Track> = beside(&dir.join("Film.mkv"))
            .into_iter()
            .map(|(_, t)| t)
            .collect();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].language.as_str(), found[0].forced), ("en", true));
        assert_eq!(
            (found[1].number, found[1].language.as_str()),
            (BESIDE + 1, "")
        );
    }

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
