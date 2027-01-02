//! Brings watch history over from Plex or Jellyfin.
//!
//! The other server is only read. Its address and token are used for the one
//! request and not kept. Nothing here is ever unmarked, and anything changed in
//! Fenrir since it was played elsewhere is left as it is.

use crate::api::{Admin, Failure, NOT_FOUND, Reply, Shared};
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use fenrir_domain::api::{ImportReport, ImportRequest, ImportSource};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;

/// How many titles are asked for at a time.
const PAGE: usize = 500;
/// More than any home library; stops a server that never ends its list.
const MOST: usize = 200_000;
/// How many titles without a match are named in the report.
const NAMED: usize = 50;

/// Something the other server says was played.
#[derive(Debug, Default, PartialEq)]
struct Played {
    title: String,
    show: Option<String>,
    season: Option<i64>,
    episode: Option<i64>,
    year: Option<i64>,
    /// The file's own name, without folders, which differ between containers.
    file: String,
    size: i64,
    watched: bool,
    position_ms: i64,
    /// How long the other server says it is; 0 if not said.
    duration_ms: i64,
    /// When it was last played; 0 if not said.
    at_ms: i64,
}

impl Played {
    fn worth_bringing(&self) -> bool {
        self.watched || self.position_ms > 0
    }

    fn described(&self) -> String {
        match (&self.show, self.season, self.episode) {
            (Some(show), Some(season), Some(episode)) => {
                format!("{show} S{season} E{episode}")
            }
            _ => match self.year {
                Some(year) => format!("{} ({year})", self.title),
                None => self.title.clone(),
            },
        }
    }
}

/// A resume place without a length can only say "Resume". Places brought over
/// have none, so each file is read for it and the bar can show straight away.
pub async fn fill_lengths(app: &Shared) {
    let wanted: Vec<(i64, i64)> = {
        let db = app.db();
        db.prepare(
            "SELECT r.edition_id, MIN(e.item_id) FROM resume r
             JOIN edition_items e ON e.edition_id = r.edition_id
             WHERE r.duration_ms = 0 AND r.position_ms > 0 GROUP BY r.edition_id",
        )
        .and_then(|mut q| q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())
        .unwrap_or_default()
    };
    for (edition, item) in wanted {
        let Ok(path) = crate::api::file_of(app, item).await else {
            continue;
        };
        let Some(probe) = app.probe(&path).await else {
            continue;
        };
        let _ = app.db().execute(
            "UPDATE resume SET duration_ms = ?2 WHERE edition_id = ?1 AND duration_ms = 0",
            params![edition, probe.duration_ms],
        );
    }
}

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/import", post(import))
}

const UNREACHABLE: Failure = Failure(
    StatusCode::BAD_GATEWAY,
    "that server did not answer; check the address from where Fenrir runs",
);
const REFUSED: Failure = Failure(
    StatusCode::BAD_REQUEST,
    "that server refused the token or key",
);
const STRANGE: Failure = Failure(
    StatusCode::BAD_GATEWAY,
    "that address did not answer as Plex or Jellyfin would",
);

struct Other {
    client: reqwest::Client,
    base: String,
    header: (&'static str, String),
}

impl Other {
    fn new(request: &ImportRequest) -> Reply<Other> {
        let base = request.url.trim().trim_end_matches('/').to_owned();
        let plain = reqwest::Url::parse(&base).is_ok_and(|url| {
            matches!(url.scheme(), "http" | "https")
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
        });
        if !plain {
            return Err(Failure(
                StatusCode::BAD_REQUEST,
                "give an address such as http://192.168.1.10:32400",
            ));
        }
        let token = request.token.trim().to_owned();
        let header = match request.source {
            ImportSource::Plex => ("X-Plex-Token", token),
            ImportSource::Jellyfin => ("Authorization", format!("MediaBrowser Token=\"{token}\"")),
        };
        // The token goes where it was sent and nowhere a reply points to.
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .timeout(Duration::from_secs(120))
            .build()
            .map_err(|_| UNREACHABLE)?;
        Ok(Other {
            client,
            base,
            header,
        })
    }

    async fn get(&self, path: &str, query: &[(&str, String)]) -> Reply<Value> {
        let response = self
            .client
            .get(format!("{}{path}", self.base))
            .header(self.header.0, &self.header.1)
            .header("Accept", "application/json")
            .query(query)
            .send()
            .await
            .map_err(|_| UNREACHABLE)?;
        match response.status().as_u16() {
            200 => response.json().await.map_err(|_| STRANGE),
            401 | 403 => Err(REFUSED),
            _ => Err(STRANGE),
        }
    }
}

fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or("").to_lowercase()
}

fn text(value: &Value) -> Option<String> {
    value.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}

async fn from_plex(other: &Other) -> Reply<Vec<Played>> {
    let sections = other.get("/library/sections", &[]).await?;
    let sections = sections["MediaContainer"]["Directory"]
        .as_array()
        .ok_or(STRANGE)?;
    let mut found = Vec::new();
    for section in sections {
        // 1 is a film and 4 an episode.
        let kind = match section["type"].as_str() {
            Some("movie") => "1",
            Some("show") => "4",
            _ => continue,
        };
        let Some(key) = section["key"]
            .as_str()
            .filter(|k| k.chars().all(|c| c.is_ascii_digit()))
        else {
            continue;
        };
        for start in (0..MOST.saturating_sub(found.len())).step_by(PAGE) {
            let page = other
                .get(
                    &format!("/library/sections/{key}/all"),
                    &[
                        ("type", kind.to_owned()),
                        ("X-Plex-Container-Start", start.to_string()),
                        ("X-Plex-Container-Size", PAGE.to_string()),
                    ],
                )
                .await?;
            let list = page["MediaContainer"]["Metadata"].as_array();
            let list = list.map_or(&[][..], Vec::as_slice);
            found.extend(list.iter().map(plex_item).filter(Played::worth_bringing));
            if list.len() < PAGE {
                break;
            }
        }
    }
    Ok(found)
}

fn plex_item(item: &Value) -> Played {
    let part = &item["Media"][0]["Part"][0];
    let position_ms = item["viewOffset"].as_i64().unwrap_or(0).max(0);
    Played {
        title: text(&item["title"]).unwrap_or_default(),
        show: text(&item["grandparentTitle"]),
        season: item["parentIndex"].as_i64(),
        episode: item["index"].as_i64(),
        year: item["year"].as_i64(),
        file: file_name(part["file"].as_str().unwrap_or_default()),
        size: part["size"].as_i64().unwrap_or(0),
        // Part-way through again means it is being watched, not that it is done.
        watched: item["viewCount"].as_i64().unwrap_or(0) > 0 && position_ms == 0,
        position_ms,
        duration_ms: item["duration"].as_i64().unwrap_or(0).max(0),
        at_ms: item["lastViewedAt"].as_i64().unwrap_or(0) * 1000,
    }
}

async fn from_jellyfin(other: &Other, who: &str) -> Reply<Vec<Played>> {
    let users = other.get("/Users", &[]).await?;
    let users = users.as_array().ok_or(STRANGE)?;
    let wanted = who.trim().to_lowercase();
    let user = users
        .iter()
        .find(|u| {
            u["Name"]
                .as_str()
                .is_some_and(|n| n.to_lowercase() == wanted)
        })
        .and_then(|u| u["Id"].as_str())
        .ok_or(Failure(
            StatusCode::BAD_REQUEST,
            "Jellyfin has nobody by that name",
        ))?;
    let mut found = Vec::new();
    for start in (0..MOST).step_by(PAGE) {
        let page = other
            .get(
                "/Items",
                &[
                    ("userId", user.to_owned()),
                    ("recursive", "true".into()),
                    ("includeItemTypes", "Movie,Episode".into()),
                    ("fields", "Path,MediaSources".into()),
                    ("enableUserData", "true".into()),
                    ("startIndex", start.to_string()),
                    ("limit", PAGE.to_string()),
                ],
            )
            .await?;
        let list = page["Items"].as_array().ok_or(STRANGE)?;
        found.extend(
            list.iter()
                .map(jellyfin_item)
                .filter(Played::worth_bringing),
        );
        if list.len() < PAGE {
            break;
        }
    }
    Ok(found)
}

fn jellyfin_item(item: &Value) -> Played {
    let data = &item["UserData"];
    let source = &item["MediaSources"][0];
    let path = item["Path"].as_str().or(source["Path"].as_str());
    // Ticks of a ten-millionth of a second.
    let position_ms = data["PlaybackPositionTicks"].as_i64().unwrap_or(0).max(0) / 10_000;
    Played {
        title: text(&item["Name"]).unwrap_or_default(),
        show: text(&item["SeriesName"]),
        season: item["ParentIndexNumber"].as_i64(),
        episode: item["IndexNumber"].as_i64(),
        year: item["ProductionYear"].as_i64(),
        file: file_name(path.unwrap_or_default()),
        size: source["Size"].as_i64().unwrap_or(0),
        watched: data["Played"].as_bool().unwrap_or(false) && position_ms == 0,
        position_ms,
        duration_ms: item["RunTimeTicks"].as_i64().unwrap_or(0).max(0) / 10_000,
        at_ms: data["LastPlayedDate"].as_str().map_or(0, date_ms),
    }
}

/// A date such as `2026-03-04T20:15:00.000Z`, in milliseconds since 1970.
fn date_ms(text: &str) -> i64 {
    let mut parts = text
        .split(['-', 'T', ':', '.', 'Z', '+'])
        .map(|p| p.parse::<i64>().unwrap_or(0));
    let [year, month, day, hour, minute, second] =
        std::array::from_fn(|_| parts.next().unwrap_or(0));
    if !(1970..3000).contains(&year) || !(1..=12).contains(&month) {
        return 0;
    }
    // Days since 1970 (Howard Hinnant's civil calendar arithmetic).
    let year = if month <= 2 { year - 1 } else { year };
    let (era, in_era) = (year / 400, year % 400);
    let in_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + in_era * 365 + in_era / 4 - in_era / 100 + in_year - 719_468;
    (days * 86_400 + hour * 3600 + minute * 60 + second) * 1000
}

/// A title reduced to what two servers are likely to agree on.
fn plain(title: &str) -> String {
    title
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// An item here, as far as matching needs.
struct Here {
    item: i64,
    size: i64,
    place: Option<(i64, i64)>,
    /// The show it belongs to, reduced for comparing.
    show: Option<String>,
}

#[derive(Default)]
struct Index {
    files: HashMap<String, Vec<Here>>,
    episodes: HashMap<(String, i64, i64), Vec<i64>>,
    films: HashMap<(String, i64), Vec<i64>>,
}

fn index(db: &Connection, user: i64) -> rusqlite::Result<Index> {
    let mut index = Index::default();
    // Only what the person receiving it is allowed to see.
    let mut query = db.prepare(
        "SELECT i.id, f.rel_path, f.size, m.season, m.episode,
             COALESCE(s.title, m.show, i.series), COALESCE(m.title, i.title), m.year, i.title
         FROM items i
         JOIN edition_items ei ON ei.item_id = i.id
         JOIN files f ON f.edition_id = ei.edition_id AND f.present
         LEFT JOIN item_meta m ON m.item_id = i.id
         LEFT JOIN show_meta s ON s.library_id = i.library_id
             AND s.series = COALESCE(m.show, i.series)
         JOIN users u ON u.id = ?1
         WHERE u.is_admin OR i.library_id IN
             (SELECT library_id FROM user_libraries WHERE user_id = ?1)",
    )?;
    let mut rows = query.query([user])?;
    while let Some(row) = rows.next()? {
        let item: i64 = row.get(0)?;
        let path: String = row.get(1)?;
        let (season, episode): (Option<i64>, Option<i64>) = (row.get(3)?, row.get(4)?);
        let show: Option<String> = row.get(5)?;
        let place = season.zip(episode);
        index.files.entry(file_name(&path)).or_default().push(Here {
            item,
            size: row.get(2)?,
            place,
            show: show.as_deref().map(plain),
        });
        match (show, place) {
            (Some(show), Some((season, episode))) => {
                let key = (plain(&show), season, episode);
                index.episodes.entry(key).or_default().push(item);
            }
            (None, _) => {
                let year: Option<i64> = row.get(7)?;
                if let Some(year) = year {
                    let named: String = row.get(6)?;
                    index
                        .films
                        .entry((plain(&named), year))
                        .or_default()
                        .push(item);
                }
            }
            _ => {}
        }
    }
    Ok(index)
}

/// The one item in a list, if they are all the same one.
fn only(items: impl IntoIterator<Item = i64>) -> Option<i64> {
    let mut items = items.into_iter();
    let first = items.next()?;
    items.all(|i| i == first).then_some(first)
}

impl Index {
    fn find(&self, played: &Played) -> Option<i64> {
        if let Some(named) = self.files.get(&played.file) {
            // One file may hold several episodes, told apart by their numbers.
            let place = played.season.zip(played.episode);
            // A file of the same name numbered otherwise is something else, unless
            // its size is the same too: then it is one file holding several
            // episodes, which is listed here once, under the first.
            let here: Vec<&Here> = named
                .iter()
                .filter(|h| {
                    let same = played.size > 0 && h.size == played.size;
                    same || h.place.is_none() || place.is_none() || h.place == place
                })
                // Nor, unless the sizes agree, is one from another show.
                .filter(|h| {
                    let show = played.show.as_deref().map(plain);
                    h.size == played.size || h.show.is_none() || show.is_none() || h.show == show
                })
                .collect();
            let numbered = || {
                here.iter()
                    .filter(|h| h.place.is_some() && h.place == place)
            };
            let sized = || here.iter().filter(|h| h.size == played.size);
            let found = only(sized().map(|h| h.item))
                .or_else(|| only(numbered().map(|h| h.item)))
                .or_else(|| only(here.iter().map(|h| h.item)));
            // A common name such as "01.mkv" proves nothing by itself.
            let telling = only(sized().map(|h| h.item)).is_some()
                || played.file.len() > 12
                || numbered().next().is_some();
            if let Some(found) = found.filter(|_| telling) {
                return Some(found);
            }
        }
        let list = match (&played.show, played.season, played.episode, played.year) {
            (Some(show), Some(season), Some(episode), _) => {
                self.episodes.get(&(plain(show), season, episode))
            }
            (None, _, _, Some(year)) => self.films.get(&(plain(&played.title), year)),
            _ => None,
        }?;
        only(list.iter().copied())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Change {
    Watched,
    Position,
    Nothing,
}

/// What bringing this over would change for the person.
fn change(db: &Connection, user: i64, item: i64, played: &Played) -> rusqlite::Result<Change> {
    let marked: Option<(bool, i64)> = db
        .query_row(
            "SELECT watched, COALESCE(updated_at, 0) FROM watched
             WHERE user_id = ?1 AND item_id = ?2",
            [user, item],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let place: Option<(i64, i64)> = db
        .query_row(
            "SELECT r.position_ms, COALESCE(r.updated_at, 0) FROM resume r
             JOIN edition_items ei ON ei.edition_id = r.edition_id
             WHERE r.user_id = ?1 AND ei.item_id = ?2",
            [user, item],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let unmarked: Option<i64> = db
        .query_row(
            "SELECT at FROM unmarked WHERE user_id = ?1 AND item_id = ?2",
            [user, item],
            |r| r.get(0),
        )
        .optional()?;
    // Watched here already, or changed here since.
    if marked.is_some_and(|(watched, at)| watched || at > played.at_ms)
        || unmarked.is_some_and(|at| at > played.at_ms)
    {
        return Ok(Change::Nothing);
    }
    // Started again here since it was finished there.
    if place.is_some_and(|(at_ms, when)| at_ms > 0 && when > played.at_ms) {
        return Ok(Change::Nothing);
    }
    if played.watched {
        return Ok(Change::Watched);
    }
    // A file holding several episodes has one place for all of them, which
    // another server's place in one of them says nothing about.
    let shared: bool = db.query_row(
        "SELECT COUNT(*) > 1 FROM edition_items WHERE edition_id IN
             (SELECT edition_id FROM edition_items WHERE item_id = ?1)",
        [item],
        |r| r.get(0),
    )?;
    let free = place.is_none_or(|(at_ms, when)| at_ms == 0 && when <= played.at_ms);
    Ok(match free && !shared {
        true => Change::Position,
        false => Change::Nothing,
    })
}

fn bring(
    db: &Connection,
    user: i64,
    item: i64,
    played: &Played,
    what: Change,
) -> rusqlite::Result<()> {
    if what == Change::Watched {
        db.execute(
            "INSERT INTO watched (user_id, item_id, watched, updated_at) VALUES (?1, ?2, 1, ?3)
             ON CONFLICT DO UPDATE SET watched = 1, updated_at = excluded.updated_at",
            params![user, item, played.at_ms],
        )?;
    }
    if what != Change::Nothing {
        let position = if what == Change::Position {
            played.position_ms
        } else {
            0
        };
        db.execute(
            "INSERT INTO resume (user_id, edition_id, position_ms, updated_at, duration_ms)
             SELECT ?1, edition_id, ?3, ?4, ?5 FROM edition_items e WHERE item_id = ?2
                 AND (SELECT COUNT(*) FROM edition_items o
                      WHERE o.edition_id = e.edition_id) = 1
             ON CONFLICT DO UPDATE SET position_ms = excluded.position_ms,
                 updated_at = excluded.updated_at,
                 duration_ms = CASE WHEN excluded.duration_ms > 0
                     THEN excluded.duration_ms ELSE duration_ms END",
            params![user, item, position, played.at_ms, played.duration_ms],
        )?;
    }
    Ok(())
}

async fn import(
    State(app): State<Shared>,
    _: Admin,
    Json(request): Json<ImportRequest>,
) -> Reply<Json<ImportReport>> {
    let user = request.into;
    let name = |db: &Connection| -> rusqlite::Result<Option<String>> {
        db.query_row("SELECT username FROM users WHERE id = ?1", [user], |r| {
            r.get(0)
        })
        .optional()
    };
    let receiving = name(&app.db())?.ok_or(NOT_FOUND)?;
    let other = Other::new(&request)?;
    let played = match request.source {
        ImportSource::Plex => from_plex(&other).await?,
        ImportSource::Jellyfin => from_jellyfin(&other, &request.user).await?,
    };
    // The database is let go of before the files are read.
    let report = {
        let mut db = app.db();
        let tx = db.transaction()?;
        // Reading takes a while, and an account's number can pass to another.
        if name(&tx)?.as_deref() != Some(receiving.as_str()) {
            return Err(NOT_FOUND);
        }
        let index = index(&tx, user)?;
        let mut report = ImportReport {
            found: played.len() as i64,
            applied: request.apply,
            ..ImportReport::default()
        };
        // The same item can be listed twice; the latest word on it counts.
        let mut matched: HashMap<i64, &Played> = HashMap::new();
        for one in &played {
            let Some(item) = index.find(one) else {
                report.unmatched += 1;
                if report.missing.len() < NAMED {
                    report.missing.push(one.described());
                }
                continue;
            };
            let kept = matched.entry(item).or_insert(one);
            if one.at_ms > kept.at_ms {
                *kept = one;
            }
        }
        for (item, one) in matched {
            let what = change(&tx, user, item, one)?;
            match what {
                Change::Watched => report.watched += 1,
                Change::Position => report.positions += 1,
                Change::Nothing => report.unchanged += 1,
            }
            if request.apply {
                bring(&tx, user, item, one, what)?;
            }
        }
        tx.commit()?;
        report
    };
    // Before answering, so the bars are there when the posters are next seen.
    if request.apply {
        fill_lengths(&app).await;
    }
    Ok(Json(report))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_episode_of_a_shared_file_finds_it() {
        let mut index = Index::default();
        index.files.insert(
            "friends - s09e23-e24.mkv".into(),
            vec![Here {
                item: 7,
                size: 4000,
                place: Some((9, 23)),
                show: Some("friends".into()),
            }],
        );
        let second = |size| Played {
            show: Some("Friends".into()),
            season: Some(9),
            episode: Some(24),
            file: "friends - s09e23-e24.mkv".into(),
            size,
            ..Played::default()
        };
        assert_eq!(index.find(&second(4000)), Some(7));
        // A file of another size is not the same one.
        assert_eq!(index.find(&second(5000)), None);
    }

    #[test]
    fn dates_are_read_and_names_compared_loosely() {
        assert_eq!(date_ms("1970-01-01T00:00:00Z"), 0);
        assert_eq!(date_ms("2000-03-01T12:00:00.5000000Z"), 951_912_000_000);
        assert_eq!(date_ms("2027-01-02T00:00:00Z"), 1_798_848_000_000);
        assert_eq!(date_ms("never"), 0);
        assert_eq!(
            plain("Marvel's Agents of S.H.I.E.L.D."),
            "marvelsagentsofshield"
        );
        assert_eq!(file_name(r"D:\TV\Show\Show S01E01.mkv"), "show s01e01.mkv");
    }
}
