//! Where the intro, recap and credits of a film or episode are, so a viewer can
//! skip them.
//!
//! What the file's own chapters say is read as it plays. For TV and anime
//! without them, the sound of neighbouring episodes is compared in the
//! background and what they share is taken to be the opening or ending. Times
//! the administrator sets by hand win over both. Nothing is written to media.

use crate::api::{Admin, App, Failure, NOT_FOUND, Reply, Shared, User, file_of, media_path};
use crate::fingerprint::{self, Print};
use crate::play;
use axum::extract::{Path as UrlPath, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use fenrir_domain::api::{Segment, SegmentKind};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::process::Command;

/// The opening is looked for in the first part of an episode, no longer than this.
const OPENING_WITHIN: f64 = 600.0;
/// And the ending in the last part.
const ENDING_WITHIN: f64 = 300.0;
/// Shared sound shorter than this is a jingle, not something worth skipping.
const LEAST: f64 = 15.0;
/// Longer than these is more than an opening or ending: a repeated episode, say.
const LONGEST_INTRO: f64 = 180.0;
const LONGEST_CREDITS: f64 = 450.0;

/// Examining files reads a lot from disk, so one thing at a time.
static WORKING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// Files that could not be read, so they are not tried again every hour. A
/// restart tries once more, in case the trouble has passed.
static UNREADABLE: Mutex<Option<HashSet<Revision>>> = Mutex::new(None);

/// An item and the size and time of the file it was read from.
type Revision = (i64, i64, i64);

fn unreadable(revision: Revision, mark: bool) -> bool {
    let mut seen = UNREADABLE.lock().unwrap_or_else(|e| e.into_inner());
    let seen = seen.get_or_insert_default();
    match mark {
        true => !seen.insert(revision),
        false => seen.contains(&revision),
    }
}

const KINDS: [(SegmentKind, &str); 3] = [
    (SegmentKind::Recap, "recap"),
    (SegmentKind::Intro, "intro"),
    (SegmentKind::Credits, "credits"),
];

fn name(kind: SegmentKind) -> &'static str {
    KINDS.iter().find(|k| k.0 == kind).map_or("intro", |k| k.1)
}

/// What a chapter's title says it holds.
fn chapter_kind(title: &str) -> Option<(SegmentKind, bool)> {
    let title = title.trim().to_lowercase();
    // "OP 2" and "ED1" are the same things, numbered.
    let title = title
        .trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ' || c == '.')
        .trim_end_matches(" v");
    match title {
        "op" | "opening" | "opening theme" | "opening credits" | "opening titles"
        | "title sequence" | "main titles" | "ncop" => Some((SegmentKind::Intro, true)),
        // Some releases call the scene before the opening "Intro", so this only
        // counts when nothing is more plainly the opening.
        "intro" | "introduction" => Some((SegmentKind::Intro, false)),
        "ed" | "ending" | "ending theme" | "end credits" | "closing credits" | "credits"
        | "end titles" | "outro" | "nced" => Some((SegmentKind::Credits, true)),
        "recap" | "previously" | "previously on" => Some((SegmentKind::Recap, true)),
        _ => None,
    }
}

/// The segments a file's chapters name.
pub fn from_chapters(chapters: &[play::Chapter]) -> Vec<Segment> {
    let mut found: Vec<(Segment, bool)> = Vec::new();
    for chapter in chapters {
        let Some((kind, plain)) = chapter_kind(&chapter.title) else {
            continue;
        };
        let seconds = (chapter.end_ms - chapter.start_ms) as f64 / 1000.0;
        let longest = match kind {
            SegmentKind::Credits => 900.0,
            _ => LONGEST_INTRO,
        };
        if !(5.0..=longest).contains(&seconds) {
            continue;
        }
        let segment = Segment {
            kind,
            start_ms: chapter.start_ms,
            end_ms: chapter.end_ms,
        };
        match found.iter_mut().find(|f| f.0.kind == kind) {
            None => found.push((segment, plain)),
            Some(other) if plain && !other.1 => *other = (segment, plain),
            // Of several credits chapters, the last is the end of the film.
            Some(other) if kind == SegmentKind::Credits && plain == other.1 => {
                *other = (segment, plain)
            }
            Some(_) => {}
        }
    }
    found.into_iter().map(|f| f.0).collect()
}

/// Rows kept for an item: found by ear, or set by hand.
fn stored(db: &Connection, item: i64, source: &str) -> rusqlite::Result<Vec<Segment>> {
    db.prepare(
        "SELECT kind, start_ms, end_ms FROM segments
         WHERE item_id = ?1 AND source = ?2",
    )?
    .query_map(params![item, source], |r| {
        let kind: String = r.get(0)?;
        Ok(Segment {
            kind: KINDS
                .iter()
                .find(|k| k.1 == kind)
                .map_or(SegmentKind::Intro, |k| k.0),
            start_ms: r.get(1)?,
            end_ms: r.get(2)?,
        })
    })?
    .collect()
}

/// What to offer to skip: by hand, else the file's chapters, else by ear. A hand
/// marker that ends at 0 says there is nothing of that kind.
pub fn combined(
    db: &Connection,
    item: i64,
    chapters: &[play::Chapter],
) -> rusqlite::Result<Vec<Segment>> {
    let mut best: Vec<Segment> = Vec::new();
    for source in [
        stored(db, item, "manual")?,
        from_chapters(chapters),
        stored(db, item, "audio")?,
    ] {
        for segment in source {
            if !best.iter().any(|s| s.kind == segment.kind) {
                best.push(segment);
            }
        }
    }
    best.retain(|s| s.end_ms > s.start_ms);
    best.sort_by_key(|s| s.start_ms);
    Ok(best)
}

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/items/{id}/segments", get(read).put(write))
}

async fn read(
    State(app): State<Shared>,
    user: User,
    UrlPath(item): UrlPath<i64>,
) -> Reply<Json<Vec<Segment>>> {
    let path = media_path(&app, &user.session, item).await?;
    let probe = app.probe(&path).await.unwrap_or_default();
    Ok(Json(combined(&app.db(), item, &probe.chapters)?))
}

/// The administrator's own times. They replace what was set by hand before, and
/// an empty list goes back to what is found automatically.
async fn write(
    State(app): State<Shared>,
    _: Admin,
    UrlPath(item): UrlPath<i64>,
    Json(body): Json<Vec<Segment>>,
) -> Reply<StatusCode> {
    let mut db = app.db();
    let there: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM items WHERE id = ?1)",
        [item],
        |r| r.get(0),
    )?;
    if !there {
        return Err(NOT_FOUND);
    }
    let fine = |s: &Segment| s.start_ms >= 0 && (s.end_ms == 0 || s.end_ms > s.start_ms);
    let twice = |s: &Segment| body.iter().filter(|o| o.kind == s.kind).count() > 1;
    if !body.iter().all(fine) || body.iter().any(twice) {
        return Err(Failure(
            StatusCode::BAD_REQUEST,
            "each part needs to end after it starts",
        ));
    }
    let tx = db.transaction()?;
    tx.execute(
        "DELETE FROM segments WHERE item_id = ?1 AND source = 'manual'",
        [item],
    )?;
    for segment in &body {
        tx.execute(
            "INSERT INTO segments (item_id, source, kind, start_ms, end_ms)
             VALUES (?1, 'manual', ?2, ?3, ?4)",
            params![item, name(segment.kind), segment.start_ms, segment.end_ms],
        )?;
    }
    tx.commit()?;
    Ok(StatusCode::NO_CONTENT)
}

/// An episode, and what has already been done about it.
struct Episode {
    id: i64,
    season: (String, i64),
    size: i64,
    mtime: i64,
    /// The size, time and number of neighbours when it was last listened to.
    done: Option<(i64, i64, i64)>,
    missing: bool,
}

fn episodes(db: &Connection, library: i64) -> rusqlite::Result<Vec<Episode>> {
    db.prepare(
        "SELECT i.id, COALESCE(m.show, i.series), COALESCE(m.season, -1), f.size, d.size, d.peers,
             (SELECT COUNT(*) FROM segments s WHERE s.item_id = i.id AND s.source = 'audio'),
             f.mtime, d.mtime
         FROM items i
         JOIN edition_items ei ON ei.item_id = i.id
         JOIN files f ON f.id = (SELECT MIN(f2.id) FROM edition_items e2
             JOIN files f2 ON f2.edition_id = e2.edition_id AND f2.present
             WHERE e2.item_id = i.id) AND f.edition_id = ei.edition_id
         LEFT JOIN item_meta m ON m.item_id = i.id
         LEFT JOIN segment_done d ON d.item_id = i.id
         WHERE i.library_id = ?1 AND i.series IS NOT NULL
             -- One file holding several episodes has no one opening.
             AND (SELECT COUNT(*) FROM edition_items e3 WHERE e3.edition_id = ei.edition_id) = 1
         GROUP BY i.id
         ORDER BY 2, 3, m.episode, i.title COLLATE NOCASE, i.id",
    )?
    .query_map([library], |r| {
        let done: Option<i64> = r.get(4)?;
        let peers: Option<i64> = r.get(5)?;
        Ok(Episode {
            id: r.get(0)?,
            season: (r.get(1)?, r.get(2)?),
            size: r.get(3)?,
            mtime: r.get(7)?,
            done: match (done, peers, r.get::<_, Option<i64>>(8)?) {
                (Some(size), Some(peers), Some(mtime)) => Some((size, mtime, peers)),
                _ => None,
            },
            missing: r.get::<_, i64>(6)? < 2,
        })
    })?
    .collect()
}

/// Whether there is reason to listen: never done, the file has changed, or it
/// came up short when there were fewer episodes to compare with.
fn due(episode: &Episode, season: usize) -> bool {
    let others = season.saturating_sub(1).min(3) as i64;
    match episode.done {
        None => others > 0,
        Some((size, mtime, peers)) => {
            (size, mtime) != (episode.size, episode.mtime) || episode.missing && peers < others
        }
    }
}

/// Whether the server is set to listen for openings and endings.
pub fn wanted(db: &Connection) -> rusqlite::Result<bool> {
    Ok(db
        .query_row(
            "SELECT value FROM settings WHERE key = 'find_intros'",
            [],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(true))
}

/// The sound of part of a file, reduced to its fingerprint.
async fn listen(path: &Path, from: f64, seconds: f64) -> Option<Print> {
    let run = Command::new(play::program("FENRIR_FFMPEG", "ffmpeg"))
        .args(["-hide_banner", "-loglevel", "error", "-nostdin"])
        .args(["-protocol_whitelist", "file"])
        .args(["-ss", &format!("{from:.3}"), "-t", &format!("{seconds:.3}")])
        .arg("-i")
        .arg(path)
        .args(["-map", "0:a:0", "-vn", "-sn", "-dn", "-ac", "1"])
        .args(["-ar", &fingerprint::RATE.to_string()])
        .args(["-f", "s16le", "pipe:1"])
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(Duration::from_secs(600), run)
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    tokio::task::spawn_blocking(move || {
        let samples: Vec<i16> = output
            .stdout
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect();
        fingerprint::print(&samples)
    })
    .await
    .ok()
}

/// What the two share in their openings and in their endings. Comparing is
/// arithmetic enough to be kept off the threads that answer requests.
async fn compare(mine: Arc<Heard>, theirs: Arc<Heard>) -> [Option<fingerprint::Shared>; 2] {
    tokio::task::spawn_blocking(move || {
        [
            fingerprint::shared(&mine.opening, &theirs.opening, LEAST),
            fingerprint::shared(&mine.ending, &theirs.ending, LEAST),
        ]
    })
    .await
    .unwrap_or_default()
}

/// One episode's two ends, as heard.
struct Heard {
    opening: Print,
    ending: Print,
    /// Where `ending` starts within the episode.
    ending_from: f64,
}

async fn hear(path: &Path, length: f64) -> Option<Heard> {
    let opening = listen(path, 0.0, (length * 0.4).min(OPENING_WITHIN)).await?;
    let ending_from = (length - (length * 0.25).min(ENDING_WITHIN)).max(0.0);
    let ending = listen(path, ending_from, length - ending_from).await?;
    Some(Heard {
        opening,
        ending,
        ending_from,
    })
}

/// A file, ready to be listened to.
async fn open(app: &App, item: i64) -> Option<(PathBuf, play::Probe)> {
    let path = file_of(app, item).await.ok()?;
    let probe = app.probe(&path).await?;
    Some((path, probe))
}

fn longer(best: &mut Option<(f64, f64)>, from: f64, seconds: f64) {
    if best.is_none_or(|(_, length)| seconds > length) {
        *best = Some((from, seconds));
    }
}

/// Listens to whatever in one TV or anime library has not been listened to.
pub async fn update(app: &App, library: i64) {
    let _one = WORKING.lock().await;
    let is_shows = app
        .db()
        .query_row(
            "SELECT media IN ('tv', 'anime') FROM libraries WHERE id = ?1",
            [library],
            |r| r.get::<_, bool>(0),
        )
        .unwrap_or(false);
    if !is_shows || !wanted(&app.db()).unwrap_or(false) {
        return;
    }
    let Ok(all) = episodes(&app.db(), library) else {
        return;
    };
    for season in all.chunk_by(|a, b| a.season == b.season) {
        // Each episode is heard once, however many others it is compared with.
        let mut heard: HashMap<i64, Option<Arc<Heard>>> = HashMap::new();
        for (at, episode) in season.iter().enumerate() {
            if !due(episode, season.len()) {
                continue;
            }
            // Nearest first: neighbours most likely share a theme.
            let others: Vec<&Episode> = (1..season.len())
                .flat_map(|away| {
                    [
                        season.get(at + away),
                        at.checked_sub(away).and_then(|i| season.get(i)),
                    ]
                })
                .flatten()
                .take(3)
                .collect();
            // Someone watching comes first.
            while app.watching() && wanted(&app.db()).unwrap_or(false) {
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
            if !wanted(&app.db()).unwrap_or(false) {
                return;
            }
            let Some((path, probe)) = open(app, episode.id).await else {
                continue;
            };
            let length = probe.duration_ms as f64 / 1000.0;
            let chapters = from_chapters(&probe.chapters);
            let named = |kind| chapters.iter().any(|s| s.kind == kind);
            let settled = named(SegmentKind::Intro) && named(SegmentKind::Credits);
            let revision = (episode.id, episode.size, episode.mtime);
            if unreadable(revision, false) {
                continue;
            }
            let mut compared = 0;
            let mut intro: Option<(f64, f64)> = None;
            let mut credits: Option<(f64, f64)> = None;
            // Without sound there is nothing to compare.
            if !settled && length > 2.0 * LEAST && probe.audio.is_some() {
                if let std::collections::hash_map::Entry::Vacant(slot) = heard.entry(episode.id) {
                    slot.insert(hear(&path, length).await.map(Arc::new));
                }
                for other in &others {
                    if intro.is_some() && credits.is_some() {
                        break;
                    }
                    if let std::collections::hash_map::Entry::Vacant(slot) = heard.entry(other.id) {
                        let found = match open(app, other.id).await {
                            Some((path, probe)) => {
                                hear(&path, probe.duration_ms as f64 / 1000.0).await
                            }
                            None => None,
                        };
                        slot.insert(found.map(Arc::new));
                    }
                    let (Some(Some(mine)), Some(Some(theirs))) =
                        (heard.get(&episode.id), heard.get(&other.id))
                    else {
                        continue;
                    };
                    compared += 1;
                    let [opening, ending] = compare(mine.clone(), theirs.clone()).await;
                    if let Some(found) = opening.filter(|f| f.seconds <= LONGEST_INTRO) {
                        longer(&mut intro, found.first, found.seconds);
                    }
                    if let Some(found) = ending.filter(|f| f.seconds <= LONGEST_CREDITS) {
                        longer(&mut credits, mine.ending_from + found.first, found.seconds);
                    }
                }
                // Failing to read it at all is not an answer to remember.
                if matches!(heard.get(&episode.id), Some(None)) {
                    unreadable(revision, true);
                    continue;
                }
            }
            let found = [(SegmentKind::Intro, intro), (SegmentKind::Credits, credits)];
            // Only neighbours actually compared with count: one that could not
            // be read is tried again another time.
            let peers = if settled { others.len() } else { compared };
            if let Err(e) = keep(app, episode, peers, &found) {
                eprintln!("intros for library {library}: {e}");
                return;
            }
        }
    }
}

fn keep(
    app: &App,
    episode: &Episode,
    peers: usize,
    found: &[(SegmentKind, Option<(f64, f64)>)],
) -> rusqlite::Result<()> {
    let mut db = app.db();
    let tx = db.transaction()?;
    // The episode may have been removed or replaced while it was listened to.
    let here: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM edition_items ei
             JOIN files f ON f.edition_id = ei.edition_id AND f.present
             WHERE ei.item_id = ?1 AND f.size = ?2 AND f.mtime = ?3)",
        params![episode.id, episode.size, episode.mtime],
        |r| r.get(0),
    )?;
    if !here {
        return Ok(());
    }
    tx.execute(
        "DELETE FROM segments WHERE item_id = ?1 AND source = 'audio'",
        [episode.id],
    )?;
    for (kind, span) in found {
        if let Some((from, seconds)) = span {
            tx.execute(
                "INSERT INTO segments (item_id, source, kind, start_ms, end_ms)
                 VALUES (?1, 'audio', ?2, ?3, ?4)",
                params![
                    episode.id,
                    name(*kind),
                    (from * 1000.0) as i64,
                    ((from + seconds) * 1000.0) as i64
                ],
            )?;
        }
    }
    tx.execute(
        "INSERT INTO segment_done (item_id, size, peers, mtime) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT DO UPDATE SET size = excluded.size, peers = excluded.peers,
             mtime = excluded.mtime",
        params![episode.id, episode.size, peers as i64, episode.mtime],
    )?;
    tx.commit()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapter(title: &str, from: i64, to: i64) -> play::Chapter {
        play::Chapter {
            start_ms: from * 1000,
            end_ms: to * 1000,
            title: title.into(),
        }
    }

    #[test]
    fn chapters_are_read_by_their_names() {
        let found = from_chapters(&[
            chapter("Intro", 0, 60),
            chapter("OP 2", 60, 150),
            chapter("Part A", 150, 700),
            chapter("Credits", 700, 710),
            chapter("ED", 1200, 1290),
            chapter("Preview", 1290, 1320),
        ]);
        let spans: Vec<_> = found
            .iter()
            .map(|s| (s.kind, s.start_ms / 1000, s.end_ms / 1000))
            .collect();
        assert_eq!(
            spans,
            [
                (SegmentKind::Intro, 60, 150),
                (SegmentKind::Credits, 1200, 1290)
            ]
        );
        // A chapter that is half the film is not an intro, whatever it is called.
        assert!(from_chapters(&[chapter("Intro", 0, 1000)]).is_empty());
    }
}
