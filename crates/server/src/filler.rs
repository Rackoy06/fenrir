//! Which anime episodes are filler, from animefillerlist.com, for viewers who
//! want them hidden. Hiding touches nobody's watched marks: a hidden episode is
//! only left out of what that viewer is shown.
//!
//! The site is asked only while somebody has this on, and no faster than its
//! robots file asks. What it says is saved in the database and checked again
//! weekly; should the site fail or vanish, what was saved stays in use.

use crate::api::{App, Shared};
use crate::tmdb::Kind;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const SITE: &str = "https://www.animefillerlist.com";
const CRAWL_DELAY: Duration = Duration::from_secs(10);
const FRESH: i64 = 7 * 24 * 3600;
const DAY: Duration = Duration::from_secs(24 * 3600);

/// One request at a time, and when the last one went.
static LAST: tokio::sync::Mutex<Option<Instant>> = tokio::sync::Mutex::const_new(None);

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// A page's text, from the site.
async fn fetch(site: &str, path: &str) -> Option<String> {
    let mut last = LAST.lock().await;
    if site == SITE
        && let Some(at) = *last
    {
        tokio::time::sleep(CRAWL_DELAY.saturating_sub(at.elapsed())).await;
    }
    *last = Some(Instant::now());
    let response = reqwest::Client::builder()
        .user_agent("Fenrir media server")
        .timeout(Duration::from_secs(30))
        .build()
        .ok()?
        .get(format!("{site}{path}"))
        .send()
        .await
        .and_then(|r| r.error_for_status());
    match response {
        Ok(response) => response.text().await.ok(),
        Err(e) => {
            eprintln!("filler list: {e}");
            None
        }
    }
}

/// What a page says: as saved while that is recent, otherwise as the site now
/// has it. A page that cannot be fetched or made sense of (the site being down,
/// gone or someone else's by now) never replaces what was saved.
async fn findings<T: Serialize + DeserializeOwned>(
    app: &App,
    site: &str,
    path: &str,
    read: impl Fn(&str, Option<T>) -> Option<T>,
) -> Option<T> {
    let saved: Option<(String, i64)> = app
        .db()
        .query_row(
            "SELECT found, fetched_at FROM filler_lists WHERE path = ?1",
            [path],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .ok()
        .flatten();
    let old = || {
        let (found, _) = saved.as_ref()?;
        serde_json::from_str::<T>(found).ok()
    };
    if saved.as_ref().is_some_and(|(_, at)| *at > now() - FRESH) {
        return old();
    }
    let page = fetch(site, path).await;
    let Some(new) = page.and_then(|html| read(&html, old())) else {
        return old();
    };
    if let Ok(found) = serde_json::to_string(&new) {
        let _ = app.db().execute(
            "INSERT INTO filler_lists (path, found, fetched_at) VALUES (?1, ?2, ?3)
             ON CONFLICT DO UPDATE SET found = excluded.found, fetched_at = excluded.fetched_at",
            params![path, found, now()],
        );
    }
    Some(new)
}

/// The list of shows. One that drops off the site keeps its place here.
fn read_index(
    html: &str,
    saved: Option<HashMap<String, String>>,
) -> Option<HashMap<String, String>> {
    let new = index(html);
    if new.is_empty() {
        return None;
    }
    let mut all = saved.unwrap_or_default();
    all.extend(new);
    Some(all)
}

/// A show's filler, only from a page that does list its episodes.
fn read_show(html: &str, _: Option<HashSet<i64>>) -> Option<HashSet<i64>> {
    html.contains("id=\"eps-").then(|| filler_numbers(html))
}

/// Letters and digits only, so punctuation and case make no difference.
fn plain(title: &str) -> String {
    title
        .replace('&', "and")
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn without_brackets(title: &str) -> &str {
    title.split(" (").next().unwrap_or(title)
}

/// Every show listed, under its name and the other name given in brackets.
fn index(html: &str) -> HashMap<String, String> {
    let mut found = HashMap::new();
    let mut others = Vec::new();
    for link in html.split("<a href=\"/shows/").skip(1) {
        let Some((slug, rest)) = link.split_once('"') else {
            continue;
        };
        let Some(title) = rest.split_once('>').and_then(|(_, t)| t.split_once("</a>")) else {
            continue;
        };
        if slug.is_empty() || slug.contains(['/', '?', '#']) || slug.contains("..") {
            continue;
        }
        let title = title
            .0
            .replace("&#039;", "'")
            .replace("&quot;", "\"")
            .replace("&amp;", "&");
        if let Some((_, other)) = title.split_once(" (") {
            others.push((plain(other.trim_end_matches(')')), slug.to_owned()));
        }
        let key = plain(without_brackets(&title));
        if !key.is_empty() {
            found.entry(key).or_insert_with(|| slug.to_owned());
        }
    }
    // Only afterwards, so a bracketed name never takes a show's own: the fan
    // edit "One Pace (One Piece)" is not One Piece.
    for (key, slug) in others {
        if !key.is_empty() {
            found.entry(key).or_insert(slug);
        }
    }
    found
}

/// The numbers of the episodes marked as filler. Those mixing filler with the
/// story are not among them.
fn filler_numbers(html: &str) -> HashSet<i64> {
    html.split("<tr class=\"")
        .skip(1)
        .filter(|row| row.starts_with("filler "))
        .filter_map(|row| {
            row.split_once("id=\"eps-")?
                .1
                .split_once('"')?
                .0
                .parse()
                .ok()
        })
        .collect()
}

struct Episode {
    item: i64,
    season: i64,
    episode: i64,
}

#[derive(Default)]
struct Show {
    names: Vec<String>,
    tmdb_id: Option<i64>,
    episodes: Vec<Episode>,
}

/// The episode's place counting from the show's first, which is how the lists
/// number them. `None` where that cannot be told.
fn absolute(season: i64, episode: i64, sizes: &[(i64, i64)]) -> Option<i64> {
    if season == 1 {
        return Some(episode);
    }
    let size = |n: i64| sizes.iter().find(|s| s.0 == n).map(|s| s.1);
    // Some long shows already number straight through their seasons.
    if episode > size(season)? {
        return Some(episode);
    }
    let before: Option<i64> = (1..season).map(size).sum();
    Some(before? + episode)
}

fn wanted(app: &App) -> bool {
    app.db()
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM user_prefs WHERE hide_filler)",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false)
}

/// The library's shows, by what is asked of the lists. Shoko keeps each series
/// of a show apart and numbered from one, which is how the lists are too.
fn shows(app: &App, library: i64) -> rusqlite::Result<Vec<Show>> {
    let db = app.db();
    let mut query = db.prepare(
        "SELECT i.id, COALESCE(m.show, i.series), i.series, m.season, m.episode,
                m.source, m.season_title, s.title, s.tmdb_id
         FROM items i
         JOIN libraries l ON l.id = i.library_id AND l.media = 'anime'
         JOIN item_meta m ON m.item_id = i.id
         LEFT JOIN show_meta s ON s.library_id = i.library_id
             AND s.series = COALESCE(m.show, i.series)
         WHERE i.library_id = ?1 AND m.season > 0 AND m.episode IS NOT NULL",
    )?;
    let mut found: HashMap<(String, i64), Show> = HashMap::new();
    let mut rows = query.query([library])?;
    while let Some(r) = rows.next()? {
        let Some(key) = r.get::<_, Option<String>>(1)? else {
            continue;
        };
        let folder: Option<String> = r.get(2)?;
        let season: i64 = r.get(3)?;
        let shoko = r.get::<_, Option<String>>(5)?.as_deref() == Some("shoko");
        let show = found
            .entry((key, if shoko { season } else { 0 }))
            .or_default();
        if show.names.is_empty() {
            let names: [Option<String>; 2] = if shoko {
                [r.get(6)?, None]
            } else {
                [r.get(7)?, folder]
            };
            show.names = names.into_iter().flatten().collect();
            show.tmdb_id = r.get::<_, Option<i64>>(8)?.filter(|_| !shoko);
        }
        show.episodes.push(Episode {
            item: r.get(0)?,
            // Each Shoko series stands alone.
            season: if shoko { 1 } else { season },
            episode: r.get(4)?,
        });
    }
    Ok(found.into_values().collect())
}

/// Marks a library's filler, if anyone wants it hidden.
pub async fn update(app: &App, library: i64) {
    update_from(app, &app.tmdb.filler, library).await;
}

pub(crate) async fn update_from(app: &App, site: &str, library: i64) {
    if site.is_empty() || !wanted(app) {
        return;
    }
    let Ok(shows) = shows(app, library) else {
        return;
    };
    if shows.is_empty() {
        return;
    }
    let Some(listed) = findings(app, site, "/shows", read_index).await else {
        return;
    };
    for show in shows {
        let slug = show
            .names
            .iter()
            .find_map(|n| listed.get(&plain(without_brackets(n))));
        // A show that is not listed has no filler that anyone knows of.
        let filler = match slug {
            Some(slug) => match findings(app, site, &format!("/shows/{slug}"), read_show).await {
                Some(filler) => filler,
                // Left as it was until the site answers.
                None => continue,
            },
            None => HashSet::new(),
        };
        let mut sizes = Vec::new();
        if !filler.is_empty()
            && show.episodes.iter().any(|e| e.season > 1)
            && let Some(id) = show.tmdb_id.filter(|id| *id > 0)
            && let Ok(client) = crate::metadata::client(app)
            && let Ok(Some(found)) = client.by_id(Kind::Tv, id).await
        {
            sizes = found.season_sizes;
        }
        let db = app.db();
        for e in &show.episodes {
            let is = absolute(e.season, e.episode, &sizes).is_some_and(|n| filler.contains(&n));
            let _ = db.execute(
                "UPDATE item_meta SET filler = ?2 WHERE item_id = ?1",
                params![e.item, is],
            );
        }
    }
}

/// Saves the list of every show on the site, so that one added later has its
/// list already, whether or not the site is still there by then.
async fn copy_all(app: &App, site: &str) {
    // One copy at a time; the site is slow to ask.
    static COPYING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    if site.is_empty() || !wanted(app) {
        return;
    }
    let Ok(_one) = COPYING.try_lock() else {
        return;
    };
    let Some(listed) = findings(app, site, "/shows", read_index).await else {
        return;
    };
    let mut failed = 0;
    for slug in listed.into_values().collect::<BTreeSet<_>>() {
        // A site that has stopped answering is left until tomorrow.
        if failed == 20 || !wanted(app) {
            break;
        }
        match findings(app, site, &format!("/shows/{slug}"), read_show).await {
            Some(_) => failed = 0,
            None => failed += 1,
        }
    }
}

/// Every anime library, then the rest of the site, away from whoever asked.
pub fn update_all(app: &Shared) {
    let app = app.clone();
    tokio::spawn(async move {
        let libraries: Vec<i64> = {
            let db = app.db();
            db.prepare("SELECT id FROM libraries WHERE media = 'anime'")
                .and_then(|mut q| q.query_map([], |r| r.get(0))?.collect())
                .unwrap_or_default()
        };
        for library in libraries {
            update(&app, library).await;
        }
        copy_all(&app, &app.tmdb.filler).await;
    });
}

/// Checks the saved lists against the site as they age, and marks episodes
/// added since.
pub fn keep_current(app: &Shared) {
    let app = app.clone();
    tokio::spawn(async move {
        loop {
            update_all(&app);
            tokio::time::sleep(DAY).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_site_is_read_as_it_is_laid_out() {
        let listed = index(
            r#"<li><a href="/shows/attack-titan">Attack on Titan (Shingeki no Kyojin)</a></li>
               <li><a href="/shows/one-pace">One Pace (One Piece)</a></li>
               <li><a href="/shows/one-piece">One Piece</a></li>"#,
        );
        assert_eq!(listed["attackontitan"], "attack-titan");
        assert_eq!(listed["shingekinokyojin"], "attack-titan");
        assert_eq!(listed["onepiece"], "one-piece");

        let rows = r#"<tr class="manga_canon odd" id="eps-1"><td></td></tr>
            <tr class="filler even" id="eps-2"><td></td></tr>
            <tr class="mixed_canon/filler odd" id="eps-3"><td></td></tr>"#;
        assert_eq!(filler_numbers(rows), HashSet::from([2]));
    }

    #[test]
    fn episodes_are_counted_from_the_first() {
        let sizes = [(1, 25), (2, 25)];
        assert_eq!(absolute(1, 7, &[]), Some(7));
        assert_eq!(absolute(2, 3, &sizes), Some(28));
        // Numbered straight through already.
        assert_eq!(absolute(2, 27, &sizes), Some(27));
        assert_eq!(absolute(3, 1, &sizes), None);
    }
}
