//! Reads Shoko Server's organisation of an anime library: which series and
//! episode each file is, and how series are grouped. Nothing in Shoko is
//! changed; signing in creates the one API key used afterwards.
//!
//! Written against API v3 of Shoko 6, accepting Shoko 5's image addresses too.

use crate::api::{Admin, Failure, NOT_FOUND, Reply, Shared, User};
use crate::metadata;
use axum::extract::{Path as UrlPath, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Json, Router};
use fenrir_anime::{Episode, EpisodeKind, Group, Placement, Series};
use fenrir_domain::api::*;
use futures_util::stream::{self, StreamExt};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

pub fn routes() -> Router<Shared> {
    Router::new()
        .route(
            "/api/libraries/{id}/shoko",
            get(status).put(link).delete(unlink),
        )
        .route("/api/libraries/{id}/shoko/groups", put(set_groups))
}

#[derive(Debug, Clone)]
pub struct Link {
    pub url: String,
    key: String,
    pub groups: bool,
}

/// The link of a library, if it is still an anime library.
pub fn linked(db: &Connection, library: i64) -> rusqlite::Result<Option<Link>> {
    db.query_row(
        "SELECT s.url, s.api_key, s.use_groups FROM shoko_links s
         JOIN libraries l ON l.id = s.library_id WHERE s.library_id = ?1 AND l.media = 'anime'",
        [library],
        |r| {
            Ok(Link {
                url: r.get(0)?,
                key: r.get(1)?,
                groups: r.get(2)?,
            })
        },
    )
    .optional()
}

const UNREACHABLE: &str = "cannot reach Shoko at that address";
const REFUSED: &str = "Shoko refused the key; link it again";
const STRANGE: &str = "Shoko gave an unexpected answer";

fn http() -> Result<reqwest::Client, &'static str> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        // The key must not follow a redirect somewhere else.
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| UNREACHABLE)
}

struct Client {
    link: Link,
    http: reqwest::Client,
    /// The first request that failed, and how, to put in front of the owner.
    trouble: Mutex<Option<String>>,
}

impl Client {
    fn new(link: Link) -> Result<Client, &'static str> {
        Ok(Client {
            link,
            http: http()?,
            trouble: Mutex::new(None),
        })
    }

    fn note(&self, path: &str, what: &str) {
        let path = path.split('?').next().unwrap_or(path);
        let mut trouble = self.trouble.lock().unwrap_or_else(|e| e.into_inner());
        trouble.get_or_insert_with(|| format!("{path} {what}"));
    }

    fn trouble(&self) -> String {
        let trouble = self.trouble.lock().unwrap_or_else(|e| e.into_inner());
        trouble.clone().unwrap_or_default()
    }

    /// Tried a few times: a busy Shoko fails now and then, and a large library
    /// asks it thousands of things.
    async fn send(&self, path: &str) -> Result<reqwest::Response, &'static str> {
        self.ask(path, true).await
    }

    async fn ask(&self, path: &str, noted: bool) -> Result<reqwest::Response, &'static str> {
        let mut wait = Duration::from_millis(500);
        for attempt in 1.. {
            let sent = self
                .http
                .get(format!("{}{path}", self.link.url))
                .header("apikey", &self.link.key)
                .send()
                .await;
            let (why, what) = match sent.map(|r| (r.status().as_u16(), r)) {
                Ok((200, response)) => return Ok(response),
                Ok((401 | 403, _)) => return Err(REFUSED),
                Ok((status, _)) => (STRANGE, format!("answered {status}")),
                Err(_) => (UNREACHABLE, "did not answer".to_owned()),
            };
            // Asking again will not make a missing thing appear.
            if attempt == 3 || what.starts_with("answered 4") {
                if noted {
                    self.note(path, &what);
                }
                return Err(why);
            }
            tokio::time::sleep(wait).await;
            wait *= 3;
        }
        Err(UNREACHABLE)
    }

    async fn get(&self, path: &str) -> Result<Value, &'static str> {
        self.send(path).await?.json().await.map_err(|_| {
            self.note(path, "sent something unreadable");
            STRANGE
        })
    }

    /// Something a series is fine without, so its failing is not reported.
    async fn extra(&self, path: &str) -> Value {
        match self.ask(path, false).await {
            Ok(response) => response.json().await.unwrap_or_default(),
            Err(_) => Value::Null,
        }
    }
}

/// Signs in and returns the API key Shoko makes for Fenrir.
async fn sign_in(url: &str, username: &str, password: &str) -> Result<String, &'static str> {
    let response = http()?
        .post(format!("{url}/api/auth"))
        .json(&json!({"user": username, "pass": password, "device": "Fenrir"}))
        .send()
        .await
        .map_err(|_| UNREACHABLE)?;
    if response.status().as_u16() == 401 {
        return Err("Shoko refused that username or password");
    }
    let reply: Value = response.json().await.map_err(|_| UNREACHABLE)?;
    reply["apikey"]
        .as_str()
        .filter(|k| !k.is_empty())
        .map(str::to_owned)
        .ok_or("that address did not answer like Shoko")
}

fn int(value: &Value) -> i64 {
    value.as_i64().unwrap_or_default()
}

fn list(value: &Value) -> &[Value] {
    value
        .as_array()
        .or_else(|| value["List"].as_array())
        .map_or(&[], Vec::as_slice)
}

/// AniDB descriptions carry links, "http://anidb.net/ch1 [Name]"; keep the name.
fn clean(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("http") {
        let (before, link) = rest.split_at(at);
        out.push_str(before);
        let end = link.find(char::is_whitespace).unwrap_or(link.len());
        match link[end..]
            .strip_prefix(" [")
            .and_then(|s| s.split_once(']'))
        {
            Some((name, after)) => {
                out.push_str(name);
                rest = after;
            }
            None => {
                out.push_str(&link[..end]);
                rest = &link[end..];
            }
        }
    }
    out.push_str(rest);
    out.trim().to_owned()
}

/// A local name for a Shoko image, safe as a file name. It records where to
/// fetch it from: Shoko 6 has one id, Shoko 5 a source, type and number.
fn artwork_name(library: i64, image: &Value) -> Option<String> {
    let plain = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric());
    let uid = image["UID"].as_str().map(|u| u.replace('-', ""));
    let name = match uid {
        Some(uid) if uid.len() == 32 && plain(&uid) => format!("shoko{library}x{uid}.jpg"),
        _ => {
            let (source, kind) = (image["Source"].as_str()?, image["Type"].as_str()?);
            let id = image["ID"].as_i64()?;
            (plain(source) && plain(kind) && source.len() + kind.len() < 30)
                .then(|| format!("shoko{library}o{source}o{kind}o{id}.jpg"))?
        }
    };
    Some(name)
}

/// The preferred image of a list, else the first.
fn picture(library: i64, images: &Value) -> Option<String> {
    let all = list(images);
    all.iter()
        .find(|i| i["Preferred"] == true)
        .or_else(|| all.first())
        .and_then(|i| artwork_name(library, i))
}

/// Fetches an image named by `artwork_name`.
pub async fn image(app: &Shared, name: &str) -> Option<Vec<u8>> {
    let rest = name.strip_prefix("shoko")?.strip_suffix(".jpg")?;
    let digits = rest.find(|c: char| !c.is_ascii_digit())?;
    let library: i64 = rest[..digits].parse().ok()?;
    let path = match rest[digits..].split_at(1) {
        ("x", uid) if uid.len() == 32 => format!(
            "/api/v3/Image/{}-{}-{}-{}-{}",
            &uid[..8],
            &uid[8..12],
            &uid[12..16],
            &uid[16..20],
            &uid[20..]
        ),
        ("o", old) => {
            let mut parts = old.split('o').collect::<Vec<_>>();
            // Source and type may themselves contain an "o".
            let id = parts.pop()?;
            let joined = parts.join("o");
            let kind = [
                "Poster",
                "Backdrop",
                "Banner",
                "Thumbnail",
                "Character",
                "Staff",
            ]
            .into_iter()
            .find(|k| joined.ends_with(k))?;
            let source = joined.strip_suffix(kind)?.strip_suffix('o')?;
            format!("/api/v3/Image/{source}/{kind}/{id}")
        }
        _ => return None,
    };
    let link = linked(&app.db(), library).ok().flatten()?;
    let response = Client::new(link).ok()?.send(&path).await.ok()?;
    response.bytes().await.ok().map(|b| b.to_vec())
}

/// A file as Shoko knows it: where it is, and the episodes it holds.
struct Remote {
    path: String,
    /// (series, episode)
    episodes: Vec<(i64, i64)>,
}

/// Every recognised file, keyed by size and lower-case file name.
async fn files(client: &Client) -> Result<HashMap<(i64, String), Vec<Remote>>, &'static str> {
    let mut found: HashMap<(i64, String), Vec<Remote>> = HashMap::new();
    let mut seen = 0;
    for page in 1.. {
        let reply = client
            .get(&format!(
                "/api/v3/File?pageSize=1000&include=XRefs&page={page}"
            ))
            .await?;
        let files = list(&reply);
        seen += files.len() as i64;
        for file in files {
            let episodes: Vec<(i64, i64)> = list(&file["SeriesIDs"])
                .iter()
                .flat_map(|x| {
                    let series = int(&x["SeriesID"]["ID"]);
                    list(&x["EpisodeIDs"])
                        .iter()
                        .map(move |e| (series, int(&e["ID"])))
                })
                .filter(|(series, episode)| *series > 0 && *episode > 0)
                .collect();
            if episodes.is_empty() {
                continue;
            }
            for location in list(&file["Locations"]) {
                let path = location["RelativePath"]
                    .as_str()
                    .unwrap_or_default()
                    .replace('\\', "/")
                    .to_lowercase();
                let name = path.rsplit('/').next().unwrap_or_default().to_owned();
                found
                    .entry((int(&file["Size"]), name))
                    .or_default()
                    .push(Remote {
                        path,
                        episodes: episodes.clone(),
                    });
            }
        }
        if files.is_empty() || seen >= int(&reply["Total"]) {
            break;
        }
    }
    Ok(found)
}

/// How many trailing path parts two paths share.
fn shared_tail(a: &str, b: &str) -> usize {
    a.rsplit('/')
        .zip(b.rsplit('/'))
        .take_while(|(a, b)| a == b)
        .count()
}

/// Items of a library that Shoko recognises. Shoko and Fenrir may see the
/// media under different paths, so name and size decide, then the folders.
fn recognise(
    db: &Connection,
    library: i64,
    remote: &HashMap<(i64, String), Vec<Remote>>,
) -> rusqlite::Result<HashMap<i64, Vec<(i64, i64)>>> {
    let local: Vec<(i64, i64, String)> = db
        .prepare(
            "SELECT ei.item_id, f.size, fo.path || '/' || f.rel_path FROM files f
             JOIN folders fo ON fo.id = f.folder_id
             JOIN edition_items ei ON ei.edition_id = f.edition_id
             WHERE f.library_id = ?1 AND f.present",
        )?
        .query_map([library], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    Ok(local
        .into_iter()
        .filter_map(|(item, size, path)| {
            let path = path.replace('\\', "/").to_lowercase();
            let name = path.rsplit('/').next()?.to_owned();
            let best = remote
                .get(&(size, name))?
                .iter()
                .max_by_key(|r| shared_tail(&r.path, &path))?;
            Some((item, best.episodes.clone()))
        })
        .collect())
}

/// What Shoko says about one series.
#[derive(Default)]
struct SeriesInfo {
    title: String,
    overview: String,
    year: Option<i64>,
    rating: Option<f64>,
    poster: Option<String>,
    group: i64,
    air_date: Option<String>,
    cast: Vec<Person>,
    /// Shoko ids of series AniDB users call similar or related.
    similar: Vec<i64>,
    /// By Shoko episode id.
    episodes: HashMap<i64, EpisodeInfo>,
}

struct EpisodeInfo {
    title: String,
    overview: String,
    kind: EpisodeKind,
    number: u32,
    rating: Option<f64>,
    picture: Option<String>,
}

fn out_of_ten(rating: &Value) -> Option<f64> {
    let (value, max) = (rating["Value"].as_f64()?, rating["MaxValue"].as_f64()?);
    (value > 0.0 && max > 0.0).then(|| (value / max * 100.0).round() / 10.0)
}

fn summary(library: i64, value: &Value) -> SeriesInfo {
    let anidb = &value["AniDB"];
    let air_date = anidb["AirDate"].as_str().map(str::to_owned);
    SeriesInfo {
        title: value["Name"].as_str().unwrap_or_default().to_owned(),
        overview: clean(
            value["Description"]
                .as_str()
                .or_else(|| anidb["Description"].as_str())
                .unwrap_or_default(),
        ),
        year: air_date.as_deref().and_then(|d| d.get(..4)?.parse().ok()),
        rating: out_of_ten(&anidb["Rating"]),
        poster: picture(library, &value["Images"]["Posters"]),
        group: int(&value["IDs"]["TopLevelGroup"]),
        air_date,
        ..Default::default()
    }
}

async fn series_info(client: &Client, library: i64, id: i64) -> Result<SeriesInfo, &'static str> {
    let value = client
        .get(&format!("/api/v3/Series/{id}?includeDataFrom=AniDB"))
        .await?;
    let mut info = summary(library, &value);

    let episodes = client
        .get(&format!(
            "/api/v3/Series/{id}/Episode?pageSize=0&includeDataFrom=AniDB"
        ))
        .await?;
    for e in list(&episodes) {
        let anidb = &e["AniDB"];
        let kind = match anidb["Type"].as_str().unwrap_or_default() {
            "Episode" | "Normal" => EpisodeKind::Regular,
            "Special" => EpisodeKind::Special,
            "Credits" | "ThemeSong" => EpisodeKind::Credits,
            "Trailer" => EpisodeKind::Trailer,
            "Parody" => EpisodeKind::Parody,
            _ => EpisodeKind::Other,
        };
        info.episodes.insert(
            int(&e["IDs"]["ID"]),
            EpisodeInfo {
                title: e["Name"].as_str().unwrap_or_default().to_owned(),
                overview: clean(e["Description"].as_str().unwrap_or_default()),
                kind,
                number: int(&anidb["EpisodeNumber"]) as u32,
                rating: out_of_ten(&anidb["Rating"]),
                picture: picture(library, &e["Images"]["Backdrops"])
                    .or_else(|| picture(library, &e["Images"]["Thumbnails"])),
            },
        );
    }

    // Recommendations are not worth failing over either.
    for list_of in ["Similar", "Related"] {
        let found = client
            .extra(&format!("/api/v3/Series/{id}/AniDB/{list_of}"))
            .await;
        info.similar.extend(
            list(&found)
                .iter()
                .filter_map(|a| a["ShokoID"].as_i64().filter(|id| *id > 0)),
        );
    }

    // A series without a cast is not worth failing over.
    let cast = client.extra(&format!("/api/v3/Series/{id}/Cast")).await;
    info.cast = list(&cast)
        .iter()
        .filter_map(|role| {
            let character = role["Character"]["Name"].as_str()?;
            let staff = &role["Staff"];
            Some(Person {
                name: staff["Name"].as_str()?.to_owned(),
                role: character.to_owned(),
                photo: artwork_name(library, &staff["Image"]),
                id: None,
            })
        })
        .take(20)
        .collect();
    Ok(info)
}

/// One show as Fenrir will present it.
struct ShowEntry {
    key: String,
    title: String,
    overview: String,
    /// The series whose year, rating, poster and cast stand for the show.
    main: i64,
    poster: Option<String>,
}

/// Where one item goes.
struct Placed {
    item: i64,
    show: String,
    at: Placement,
}

struct Layout {
    shows: Vec<ShowEntry>,
    items: Vec<Placed>,
    series: HashMap<i64, SeriesInfo>,
    /// Series Shoko could not answer for this time.
    skipped: HashSet<i64>,
}

fn anime_series(id: i64, info: &SeriesInfo, files: &HashMap<i64, Vec<u32>>) -> Series {
    Series {
        id: id as u32,
        air_date: info.air_date.clone(),
        episodes: info
            .episodes
            .iter()
            .map(|(episode, e)| Episode {
                id: *episode as u32,
                kind: e.kind,
                season: None,
                number: e.number,
                hidden: false,
                files: files.get(episode).cloned().unwrap_or_default(),
            })
            .collect(),
    }
}

/// Reads everything about the recognised items and decides what shows they make.
async fn layout(
    client: &Client,
    library: i64,
    recognised: &HashMap<i64, Vec<(i64, i64)>>,
) -> Result<Layout, &'static str> {
    // By episode: the items that hold it. The grouping rules call these files.
    let mut held: HashMap<i64, Vec<u32>> = HashMap::new();
    let mut wanted = HashSet::new();
    for (item, episodes) in recognised {
        for (series, episode) in episodes {
            wanted.insert(*series);
            held.entry(*episode).or_default().push(*item as u32);
        }
    }
    // A few series at a time: one by one is slow for a large collection.
    let asked = wanted.len();
    let answers: Vec<(i64, Result<SeriesInfo, &str>)> = stream::iter(wanted)
        .map(|id| async move { (id, series_info(client, library, id).await) })
        .buffer_unordered(6)
        .collect()
        .await;
    // One series Shoko cannot answer for must not cost all the others.
    let mut series = HashMap::new();
    let mut skipped = HashSet::new();
    let mut why = STRANGE;
    for (id, answer) in answers {
        match answer {
            Ok(info) => {
                series.insert(id, info);
            }
            Err(REFUSED) => return Err(REFUSED),
            Err(e) => {
                why = e;
                skipped.insert(id);
            }
        }
    }
    if asked > 0 && series.is_empty() {
        return Err(why);
    }

    let mut shows = Vec::new();
    let mut items: HashMap<u32, Placed> = HashMap::new();
    let mut grouped = HashSet::new();
    if client.link.groups {
        let mut ids: Vec<i64> = series
            .values()
            .map(|s| s.group)
            .filter(|g| *g > 0)
            .collect();
        ids.sort_unstable();
        ids.dedup();
        for id in ids {
            let asked = async {
                let group = client.get(&format!("/api/v3/Group/{id}")).await?;
                let members = client
                    .get(&format!(
                        "/api/v3/Group/{id}/Series?recursive=true&includeDataFrom=AniDB"
                    ))
                    .await?;
                Ok::<_, &str>((group, members))
            };
            let (group, members) = match asked.await {
                Ok(found) => found,
                Err(REFUSED) => return Err(REFUSED),
                // Left where they were, rather than each made a show of its own.
                Err(_) => {
                    let theirs = series.iter().filter(|(_, s)| s.group == id);
                    let theirs: Vec<i64> = theirs.map(|(id, _)| *id).collect();
                    grouped.extend(theirs.iter().copied());
                    skipped.extend(theirs);
                    continue;
                }
            };
            // Members with nothing here still count, so season numbers are stable.
            let members: Vec<Series> = list(&members)
                .iter()
                .map(|value| {
                    let member = int(&value["IDs"]["ID"]);
                    match series.get(&member) {
                        Some(info) => anime_series(member, info, &held),
                        None => anime_series(member, &summary(library, value), &held),
                    }
                })
                .collect();
            let mapping = fenrir_anime::map_groups(&[Group {
                id: id as u32,
                top_level_id: id as u32,
                main_series_id: Some(int(&group["IDs"]["MainSeries"]) as u32),
                series: members,
            }]);
            // A group of one is presented as that series.
            let Some(show) = mapping.shows.into_iter().next() else {
                continue;
            };
            let key = format!("shoko:g{id}");
            grouped.extend(show.seasons.iter().map(|s| i64::from(s.series_id)));
            shows.push(ShowEntry {
                key: key.clone(),
                title: group["Name"].as_str().unwrap_or_default().to_owned(),
                overview: clean(group["Description"].as_str().unwrap_or_default()),
                main: i64::from(show.primary_series_id),
                poster: picture(library, &group["Images"]["Posters"]),
            });
            for (item, at) in show.files {
                items.entry(item).or_insert(Placed {
                    item: i64::from(item),
                    show: key.clone(),
                    at,
                });
            }
        }
    }
    let mut alone: Vec<i64> = series.keys().copied().collect();
    alone.retain(|id| !grouped.contains(id));
    alone.sort_unstable();
    for id in alone {
        let key = format!("shoko:s{id}");
        let info = &series[&id];
        let season = fenrir_anime::map_series(&anime_series(id, info, &held));
        for (item, at) in season {
            items.entry(item).or_insert(Placed {
                item: i64::from(item),
                show: key.clone(),
                at,
            });
        }
        shows.push(ShowEntry {
            key,
            title: info.title.clone(),
            overview: info.overview.clone(),
            main: id,
            poster: info.poster.clone(),
        });
    }
    Ok(Layout {
        shows,
        items: items.into_values().collect(),
        series,
        skipped,
    })
}

/// Replaces what Shoko said last time. Text edited here is left alone, and so
/// are the items in `unread`, which Shoko could not answer for this time.
fn store(
    db: &mut Connection,
    library: i64,
    layout: Layout,
    unread: &HashSet<i64>,
) -> rusqlite::Result<()> {
    let tx = db.transaction()?;
    // Unlinked while Shoko was being read: leave it unlinked.
    let linked: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM shoko_links WHERE library_id = ?1)",
        [library],
        |r| r.get(0),
    )?;
    if !linked {
        return Ok(());
    }
    let mut kept: HashSet<i64> = layout.items.iter().map(|p| p.item).collect();
    kept.extend(unread);
    let before: Vec<i64> = tx
        .prepare(
            "SELECT m.item_id FROM item_meta m JOIN items i ON i.id = m.item_id
             WHERE i.library_id = ?1 AND m.source = 'shoko'",
        )?
        .query_map([library], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    for item in before.into_iter().filter(|i| !kept.contains(i)) {
        tx.execute("DELETE FROM item_meta WHERE item_id = ?1", [item])?;
    }
    for placed in &layout.items {
        let info = layout.series.get(&i64::from(placed.at.series_id));
        let episode = info.and_then(|s| s.episodes.get(&i64::from(placed.at.episode_id)));
        tx.execute(
            "INSERT INTO item_meta (item_id, source, show, season_title, season, episode,
                 tmdb_id, title, year, overview, poster, rating)
             SELECT ?1, 'shoko', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11
             WHERE EXISTS (SELECT 1 FROM items WHERE id = ?1)
             ON CONFLICT (item_id) DO UPDATE SET source = 'shoko', show = excluded.show,
                 season_title = excluded.season_title, season = excluded.season,
                 episode = excluded.episode, tmdb_id = excluded.tmdb_id,
                 poster = CASE WHEN own_poster THEN poster ELSE excluded.poster END,
                 rating = excluded.rating, cast_json = NULL,
                 title = CASE WHEN edited THEN title ELSE excluded.title END,
                 year = CASE WHEN edited THEN year ELSE excluded.year END,
                 overview = CASE WHEN edited THEN overview ELSE excluded.overview END",
            params![
                placed.item,
                placed.show,
                info.map(|s| &s.title),
                placed.at.season,
                placed.at.episode,
                placed.at.episode_id,
                episode.map(|e| &e.title),
                info.and_then(|s| s.year),
                episode.map(|e| &e.overview),
                episode.and_then(|e| e.picture.as_ref()),
                episode.and_then(|e| e.rating),
            ],
        )?;
    }
    let keys: HashSet<&str> = layout.shows.iter().map(|s| s.key.as_str()).collect();
    let old: Vec<String> = tx
        .prepare("SELECT series FROM show_meta WHERE library_id = ?1 AND series LIKE 'shoko:%'")?
        .query_map([library], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    for key in old.into_iter().filter(|k| !keys.contains(k.as_str())) {
        // Unless something left unread still belongs to it.
        tx.execute(
            "DELETE FROM show_meta WHERE library_id = ?1 AND series = ?2 AND series NOT IN
                 (SELECT m.show FROM item_meta m JOIN items i ON i.id = m.item_id
                  WHERE i.library_id = ?1 AND m.show IS NOT NULL)",
            params![library, key],
        )?;
    }
    // Which show each series ended up in, to turn suggestions into shows.
    let home: HashMap<i64, &str> = layout
        .items
        .iter()
        .map(|p| (i64::from(p.at.series_id), p.show.as_str()))
        .collect();
    for show in &layout.shows {
        let mut similar: Vec<&str> = home
            .iter()
            .filter(|(_, key)| **key == show.key)
            .filter_map(|(series, _)| layout.series.get(series))
            .flat_map(|s| &s.similar)
            .filter_map(|other| home.get(other).copied())
            .filter(|key| *key != show.key)
            .collect();
        similar.sort_unstable();
        similar.dedup();
        let main = layout.series.get(&show.main);
        let poster = show
            .poster
            .as_ref()
            .or_else(|| main.and_then(|s| s.poster.as_ref()));
        let overview = Some(&show.overview)
            .filter(|o| !o.is_empty())
            .or_else(|| main.map(|s| &s.overview));
        tx.execute(
            "INSERT INTO show_meta (library_id, series, tmdb_id, title, year, overview, poster,
                 rating, cast_json, similar)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT (library_id, series) DO UPDATE SET tmdb_id = excluded.tmdb_id,
                 poster = CASE WHEN own_poster THEN poster ELSE excluded.poster END,
                 rating = excluded.rating, cast_json = excluded.cast_json,
                 similar = excluded.similar,
                 title = CASE WHEN edited THEN title ELSE excluded.title END,
                 year = CASE WHEN edited THEN year ELSE excluded.year END,
                 overview = CASE WHEN edited THEN overview ELSE excluded.overview END",
            params![
                library,
                show.key,
                show.main,
                show.title,
                main.and_then(|s| s.year),
                overview,
                poster,
                main.and_then(|s| s.rating),
                main.map(|s| serde_json::to_string(&s.cast).unwrap_or_default()),
                similar.join(","),
            ],
        )?;
        // Each season is a series of its own, with its own poster.
        tx.execute(
            "DELETE FROM season_meta WHERE library_id = ?1 AND series = ?2",
            params![library, show.key],
        )?;
        for placed in layout.items.iter().filter(|p| p.show == show.key) {
            let info = layout.series.get(&i64::from(placed.at.series_id));
            if let Some(poster) = info.and_then(|s| s.poster.as_ref()) {
                tx.execute(
                    "INSERT OR IGNORE INTO season_meta (library_id, series, season, poster)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![library, show.key, placed.at.season, poster],
                )?;
            }
        }
    }
    tx.commit()
}

/// Brings a linked library up to date. A failure leaves what was there.
pub async fn sync(app: &Shared, library: i64, link: Link) -> Result<(), &'static str> {
    let client = Client::new(link)?;
    let result = try_sync(app, library, &client).await;
    // What Settings says: why it stopped, or what it had to leave out.
    let trouble = client.trouble();
    let note = match &result {
        Ok(0) => None,
        Ok(left) => Some(format!(
            "{left} series could not be read and were left as they were ({trouble})"
        )),
        Err(why) if trouble.is_empty() => Some((*why).to_owned()),
        Err(why) => Some(format!("{why} ({trouble})")),
    };
    if let Some(note) = &note {
        eprintln!("Shoko for library {library}: {note}");
    }
    let _ = app.db().execute(
        "UPDATE shoko_links SET error = ?2 WHERE library_id = ?1",
        params![library, note],
    );
    result.map(drop)
}

/// How many series had to be left out.
async fn try_sync(app: &Shared, library: i64, client: &Client) -> Result<usize, &'static str> {
    const DATABASE: &str = "the database could not be written";
    let remote = files(client).await?;
    let recognised = recognise(&app.db(), library, &remote).map_err(|_| DATABASE)?;
    let layout = layout(client, library, &recognised).await?;
    let left = layout.skipped.len();
    let placed: HashSet<i64> = layout.items.iter().map(|p| p.item).collect();
    let unread: HashSet<i64> = recognised
        .iter()
        .filter(|(item, episodes)| {
            !placed.contains(item) && episodes.iter().any(|e| layout.skipped.contains(&e.0))
        })
        .map(|(item, _)| *item)
        .collect();
    store(&mut app.db(), library, layout, &unread).map_err(|_| DATABASE)?;
    Ok(left)
}

fn require_anime(db: &Connection, library: i64) -> Reply<()> {
    let media: Option<String> = db
        .query_row(
            "SELECT media FROM libraries WHERE id = ?1",
            [library],
            |r| r.get(0),
        )
        .optional()?;
    match media.as_deref() {
        Some("anime") => Ok(()),
        Some(_) => Err(Failure(
            StatusCode::CONFLICT,
            "only anime libraries link to Shoko",
        )),
        None => Err(NOT_FOUND),
    }
}

async fn status(
    State(app): State<Shared>,
    _: User,
    _: Admin,
    UrlPath(id): UrlPath<i64>,
) -> Reply<Json<ShokoStatus>> {
    let db = app.db();
    require_anime(&db, id)?;
    let stored: Option<(String, bool, Option<String>)> = db
        .query_row(
            "SELECT url, use_groups, error FROM shoko_links WHERE library_id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let (matched, total) = db.query_row(
        "SELECT COUNT(m.item_id), COUNT(*) FROM items i
         LEFT JOIN item_meta m ON m.item_id = i.id AND m.source = 'shoko'
         WHERE i.library_id = ?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let linked = stored.is_some();
    let (url, groups, error) = stored.unwrap_or((String::new(), true, None));
    Ok(Json(ShokoStatus {
        linked,
        url,
        groups,
        error,
        matched,
        total,
    }))
}

/// Accepts what people type: "192.168.1.5:8111" as much as a full address.
fn address(typed: &str) -> Reply<String> {
    let typed = typed.trim().trim_end_matches('/');
    let url = if typed.contains("://") {
        typed.to_owned()
    } else {
        format!("http://{typed}")
    };
    let web = url.starts_with("http://") || url.starts_with("https://");
    if typed.is_empty() || !web || url.len() > 300 {
        return Err(Failure(StatusCode::BAD_REQUEST, "enter Shoko's address"));
    }
    Ok(url)
}

async fn link(
    State(app): State<Shared>,
    _: Admin,
    UrlPath(id): UrlPath<i64>,
    Json(body): Json<ShokoLink>,
) -> Reply<StatusCode> {
    require_anime(&app.db(), id)?;
    let url = address(&body.url)?;
    let key = sign_in(&url, body.username.trim(), &body.password)
        .await
        .map_err(|why| Failure(StatusCode::BAD_GATEWAY, why))?;
    app.db().execute(
        "INSERT INTO shoko_links (library_id, url, api_key) VALUES (?1, ?2, ?3)
         ON CONFLICT (library_id) DO UPDATE SET url = excluded.url, api_key = excluded.api_key,
             error = NULL",
        params![id, url, key],
    )?;
    metadata::fetch_in_background(&app, id);
    Ok(StatusCode::NO_CONTENT)
}

async fn set_groups(
    State(app): State<Shared>,
    _: Admin,
    UrlPath(id): UrlPath<i64>,
    Json(body): Json<ShokoGroups>,
) -> Reply<StatusCode> {
    let changed = app.db().execute(
        "UPDATE shoko_links SET use_groups = ?2 WHERE library_id = ?1",
        params![id, body.groups],
    )?;
    if changed == 0 {
        return Err(NOT_FOUND);
    }
    metadata::fetch_in_background(&app, id);
    Ok(StatusCode::NO_CONTENT)
}

/// Goes back to folders and TMDB.
async fn unlink(
    State(app): State<Shared>,
    _: Admin,
    UrlPath(id): UrlPath<i64>,
) -> Reply<StatusCode> {
    {
        let db = app.db();
        db.execute("DELETE FROM shoko_links WHERE library_id = ?1", [id])?;
        db.execute(
            "DELETE FROM item_meta WHERE source = 'shoko'
             AND item_id IN (SELECT id FROM items WHERE library_id = ?1)",
            [id],
        )?;
        db.execute(
            "DELETE FROM show_meta WHERE library_id = ?1 AND series LIKE 'shoko:%'",
            [id],
        )?;
    }
    metadata::fetch_in_background(&app, id);
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_dropped_from_descriptions() {
        assert_eq!(
            clean("Meet http://anidb.net/ch12 [Ann Example], a hero. See http://x.test now"),
            "Meet Ann Example, a hero. See http://x.test now"
        );
    }

    #[test]
    fn paths_are_compared_from_the_end() {
        assert_eq!(
            shared_tail("anime/show/e1.mkv", "/media/anime/show/e1.mkv"),
            3
        );
        assert_eq!(shared_tail("other/e1.mkv", "/media/anime/show/e1.mkv"), 1);
    }
}
