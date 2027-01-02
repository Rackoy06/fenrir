//! The little of The Movie Database's API that Fenrir uses, and the guessing of
//! what a file is from its name.

use crate::tvdb;
use fenrir_domain::api::Person;
use serde_json::Value;
use std::time::Duration;

/// Built into published images. The owner's own key, if saved, replaces it.
const BUILT_IN_KEY: Option<&str> = option_env!("FENRIR_TMDB_KEY");

#[derive(Debug, Clone)]
pub struct Config {
    pub api: String,
    pub images: String,
    pub key: Option<String>,
    /// Where IMDb's rating files and OMDb are; empty for nowhere.
    pub imdb: String,
    pub omdb: String,
    /// For shows TMDB does not have.
    pub tvdb: tvdb::Config,
    /// Where filler lists are read from; empty for nowhere.
    pub filler: String,
}

impl Config {
    pub fn from_env() -> Config {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
        Config {
            api: var("FENRIR_TMDB_URL").unwrap_or_else(|| "https://api.themoviedb.org/3".into()),
            images: var("FENRIR_TMDB_IMAGES")
                .unwrap_or_else(|| "https://image.tmdb.org/t/p".into()),
            key: var("FENRIR_TMDB_KEY")
                .or_else(|| BUILT_IN_KEY.filter(|k| !k.is_empty()).map(str::to_owned)),
            imdb: var("FENRIR_IMDB_URL").unwrap_or_else(|| "https://datasets.imdbws.com".into()),
            omdb: var("FENRIR_OMDB_URL").unwrap_or_else(|| "https://www.omdbapi.com".into()),
            tvdb: tvdb::Config::from_env(),
            filler: var("FENRIR_FILLER_URL").unwrap_or_else(|| crate::filler::SITE.into()),
        }
    }
}

/// A film, show or episode as TMDB describes it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    pub id: i64,
    pub title: String,
    pub year: Option<i64>,
    pub overview: String,
    /// Image file name, without any path.
    pub poster: Option<String>,
    /// Out of ten; absent until somebody has voted.
    pub rating: Option<f64>,
    /// Filled only when asked for by id.
    pub cast: Vec<Person>,
    /// Also only by id: genres, and TMDB's ids of similar things.
    pub genres: Vec<String>,
    pub similar: Vec<i64>,
    /// A show's seasons that have posters.
    pub seasons: Vec<(i64, String)>,
    /// How many episodes each season has.
    pub season_sizes: Vec<(i64, i64)>,
    /// The film series it belongs to, and that series' poster.
    pub collection: Option<(String, Option<String>)>,
    /// IMDb's number for it, for its rating there.
    pub imdb: Option<String>,
}

/// A limit only against nonsense: the whole cast is kept.
const CAST: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Movie,
    Tv,
}

#[derive(Debug, PartialEq)]
pub enum Error {
    NoKey,
    BadKey,
    Unreachable,
    /// TheTVDB would not answer, or refused the key.
    Tvdb,
}

impl Error {
    pub fn message(&self) -> &'static str {
        match self {
            Error::NoKey => "no TMDB key is set",
            Error::BadKey => "TMDB refused the key",
            Error::Unreachable => "cannot reach TMDB",
            Error::Tvdb => "TheTVDB could not be reached or refused the key",
        }
    }
}

/// Image names are plain, so they are safe to use as file names.
pub fn image_name(path: &str) -> Option<String> {
    let name = path.strip_prefix('/').unwrap_or(path);
    let (stem, extension) = name.split_once('.')?;
    if stem.starts_with("tvdb") {
        return tvdb::image_path(name).map(|_| name.to_owned());
    }
    let plain = !stem.is_empty()
        && stem.len() <= 80
        && stem.bytes().all(|b| b.is_ascii_alphanumeric())
        && matches!(extension, "jpg" | "png");
    plain.then(|| name.to_owned())
}

fn cast(value: &Value) -> Vec<Person> {
    // Films list `credits`; shows `aggregate_credits`, across every season.
    let list = value["credits"]["cast"]
        .as_array()
        .or_else(|| value["aggregate_credits"]["cast"].as_array());
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    list.into_iter()
        .flatten()
        .take(CAST)
        .filter_map(|p| {
            Some(Person {
                name: p["name"].as_str()?.to_owned(),
                role: text(p.get("character").unwrap_or(&p["roles"][0]["character"])),
                photo: image_name(p["profile_path"].as_str().unwrap_or_default()),
                id: p["id"].as_i64(),
            })
        })
        .collect()
}

fn found(value: &Value) -> Option<Found> {
    let text = |key: &str| value.get(key).and_then(Value::as_str).unwrap_or_default();
    let title = [text("title"), text("name")]
        .into_iter()
        .find(|t| !t.is_empty())?;
    let date = [
        text("release_date"),
        text("first_air_date"),
        text("air_date"),
    ]
    .into_iter()
    .find(|d| !d.is_empty());
    Some(Found {
        id: value.get("id")?.as_i64()?,
        title: title.to_owned(),
        year: date.and_then(|d| d.get(..4)?.parse().ok()),
        overview: text("overview").to_owned(),
        poster: image_name(text("poster_path")).or_else(|| image_name(text("still_path"))),
        rating: value["vote_average"].as_f64().filter(|r| *r > 0.0),
        cast: cast(value),
        genres: value["genres"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|g| Some(g["name"].as_str()?.replace(',', " ")))
            .collect(),
        similar: value["recommendations"]["results"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r["id"].as_i64())
            .collect(),
        seasons: value["seasons"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| {
                let poster = image_name(s["poster_path"].as_str()?)?;
                Some((s["season_number"].as_i64()?, poster))
            })
            .collect(),
        season_sizes: value["seasons"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| Some((s["season_number"].as_i64()?, s["episode_count"].as_i64()?)))
            .collect(),
        // A film says it outright; a show among its other numbers.
        imdb: value["imdb_id"]
            .as_str()
            .or_else(|| value["external_ids"]["imdb_id"].as_str())
            .and_then(crate::ratings::imdb_id),
        collection: value["belongs_to_collection"]["name"].as_str().map(|name| {
            let poster = value["belongs_to_collection"]["poster_path"].as_str();
            (name.to_owned(), poster.and_then(image_name))
        }),
    })
}

/// Someone as TMDB describes them.
#[derive(Debug, Default)]
pub struct Biography {
    pub biography: String,
    pub born: Option<String>,
    pub died: Option<String>,
    pub birthplace: String,
    pub photo: Option<String>,
    /// What they have acted in, best known first.
    pub credits: Vec<Credit>,
}

#[derive(Debug)]
pub struct Credit {
    pub kind: Kind,
    pub id: i64,
    pub title: String,
    pub year: Option<i64>,
    pub role: String,
    pub poster: Option<String>,
    votes: i64,
}

/// Chat shows, news and reality television, where people appear as themselves.
const NOT_ACTING: [i64; 3] = [10767, 10763, 10764];

fn credit(value: &Value) -> Option<Credit> {
    let kind = match value["media_type"].as_str()? {
        "movie" => Kind::Movie,
        "tv" => Kind::Tv,
        _ => return None,
    };
    let role = value["character"].as_str().unwrap_or_default();
    let themselves = ["Self", "Himself", "Herself", "Themselves"]
        .iter()
        .any(|word| role.starts_with(word));
    let talk = value["genre_ids"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|g| g.as_i64().is_some_and(|g| NOT_ACTING.contains(&g)));
    if themselves || talk {
        return None;
    }
    let found = found(value)?;
    Some(Credit {
        kind,
        id: found.id,
        title: found.title,
        year: found.year,
        role: role.to_owned(),
        poster: found.poster,
        votes: value["vote_count"].as_i64().unwrap_or_default(),
    })
}

fn biography(value: &Value) -> Biography {
    let text = |key: &str| value[key].as_str().unwrap_or_default().to_owned();
    let date = |key: &str| Some(text(key)).filter(|d| !d.is_empty());
    let mut credits: Vec<Credit> = value["combined_credits"]["cast"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(credit)
        .collect();
    credits.sort_by_key(|c| -c.votes);
    // Two parts in one thing are listed once.
    let mut seen = std::collections::HashSet::new();
    credits.retain(|c| seen.insert((c.kind == Kind::Tv, c.id)));
    Biography {
        biography: text("biography"),
        born: date("birthday"),
        died: date("deathday"),
        birthplace: text("place_of_birth"),
        photo: image_name(value["profile_path"].as_str().unwrap_or_default()),
        credits,
    }
}

/// Whether two names are the same person's, in either order, as Japanese names
/// are written both ways.
pub fn same_name(a: &str, b: &str) -> bool {
    let words = |name: &str| {
        let mut words: Vec<String> = name.split_whitespace().map(str::to_lowercase).collect();
        words.sort();
        words
    };
    words(a) == words(b)
}

pub struct Client {
    config: Config,
    key: String,
    http: reqwest::Client,
}

impl Client {
    pub fn new(config: &Config, own_key: Option<String>) -> Result<Client, Error> {
        let key = own_key.or_else(|| config.key.clone()).ok_or(Error::NoKey)?;
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|_| Error::Unreachable)?;
        Ok(Client {
            config: config.clone(),
            key,
            http,
        })
    }

    /// `None` when TMDB has nothing at that address.
    async fn get(&self, path: &str, query: &[(&str, String)]) -> Result<Option<Value>, Error> {
        let mut request = self.http.get(format!("{}{path}", self.config.api));
        // The long "read access token" goes in a header; the short key in the query.
        request = if self.key.starts_with("eyJ") {
            request.bearer_auth(&self.key)
        } else {
            request.query(&[("api_key", &self.key)])
        };
        // Errors are reduced to a kind: their text would contain the key.
        let response = request
            .query(query)
            .send()
            .await
            .map_err(|_| Error::Unreachable)?;
        match response.status().as_u16() {
            200 => response
                .json()
                .await
                .map(Some)
                .map_err(|_| Error::Unreachable),
            401 => Err(Error::BadKey),
            404 => Ok(None),
            _ => Err(Error::Unreachable),
        }
    }

    pub async fn check(&self) -> Result<(), Error> {
        self.get("/configuration", &[]).await.map(drop)
    }

    fn tvdb(&self) -> Option<tvdb::Client> {
        tvdb::Client::new(&self.config.tvdb, self.http.clone())
    }

    /// TMDB's matches, or TheTVDB's for a show TMDB does not know.
    pub async fn search(
        &self,
        kind: Kind,
        query: &str,
        year: Option<i64>,
    ) -> Result<Vec<Found>, Error> {
        let found = self.search_tmdb(kind, query, year).await?;
        match self.tvdb() {
            Some(tvdb) if found.is_empty() && kind == Kind::Tv => tvdb.search(query, year).await,
            _ => Ok(found),
        }
    }

    async fn search_tmdb(
        &self,
        kind: Kind,
        query: &str,
        year: Option<i64>,
    ) -> Result<Vec<Found>, Error> {
        let (path, year_key) = match kind {
            Kind::Movie => ("/search/movie", "year"),
            Kind::Tv => ("/search/tv", "first_air_date_year"),
        };
        let mut params = vec![("query", query.to_owned())];
        if let Some(year) = year {
            params.push((year_key, year.to_string()));
        }
        let reply = self.get(path, &params).await?.unwrap_or_default();
        Ok(reply["results"]
            .as_array()
            .map(|list| list.iter().filter_map(found).collect())
            .unwrap_or_default())
    }

    /// The best match for a name, ignoring the year if it leads nowhere.
    pub async fn best(
        &self,
        kind: Kind,
        query: &str,
        year: Option<i64>,
    ) -> Result<Option<Found>, Error> {
        if query.is_empty() {
            return Ok(None);
        }
        // TMDB, with and without the year, before anywhere else is asked.
        let mut results = self.search_tmdb(kind, query, year).await?;
        if results.is_empty() && year.is_some() {
            results = self.search_tmdb(kind, query, None).await?;
        }
        if results.is_empty() {
            results = self.search(kind, query, None).await?;
        }
        let Some(first) = results.into_iter().next() else {
            return Ok(None);
        };
        // A search result has no cast, so ask for the whole entry.
        Ok(Some(self.by_id(kind, first.id).await?.unwrap_or(first)))
    }

    pub async fn by_id(&self, kind: Kind, id: i64) -> Result<Option<Found>, Error> {
        if id < 0 {
            return match self.tvdb() {
                Some(tvdb) if kind == Kind::Tv => tvdb.series(id).await,
                _ => Ok(None),
            };
        }
        let (path, credits) = match kind {
            Kind::Movie => (format!("/movie/{id}"), "credits,recommendations"),
            Kind::Tv => (
                format!("/tv/{id}"),
                "aggregate_credits,recommendations,external_ids",
            ),
        };
        let query = [("append_to_response", credits.to_owned())];
        Ok(self.get(&path, &query).await?.as_ref().and_then(found))
    }

    pub async fn person(&self, id: i64) -> Result<Option<Biography>, Error> {
        let query = [("append_to_response", "combined_credits".to_owned())];
        let reply = self.get(&format!("/person/{id}"), &query).await?;
        Ok(reply.as_ref().map(biography))
    }

    /// TMDB's number for someone known only by name.
    pub async fn find_person(&self, name: &str) -> Result<Option<i64>, Error> {
        let query = [("query", name.to_owned())];
        let reply = self
            .get("/search/person", &query)
            .await?
            .unwrap_or_default();
        Ok(reply["results"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|p| p["name"].as_str().is_some_and(|n| same_name(n, name)))
            .and_then(|p| p["id"].as_i64()))
    }

    /// The episodes of one season, each with its number.
    pub async fn season(&self, show: i64, season: i64) -> Result<Vec<(i64, Found)>, Error> {
        if show < 0 {
            return match self.tvdb() {
                Some(tvdb) => tvdb.season(show, season).await,
                None => Ok(Vec::new()),
            };
        }
        let path = format!("/tv/{show}/season/{season}");
        let reply = self.get(&path, &[]).await?.unwrap_or_default();
        Ok(reply["episodes"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|e| Some((e["episode_number"].as_i64()?, found(e)?)))
                    .collect()
            })
            .unwrap_or_default())
    }

    /// Every poster TMDB has for a film or show, in English or without words.
    pub async fn posters(&self, kind: Kind, id: i64) -> Result<Vec<String>, Error> {
        let path = match kind {
            Kind::Movie => format!("/movie/{id}/images"),
            Kind::Tv => format!("/tv/{id}/images"),
        };
        let query = [("include_image_language", "en,null".to_owned())];
        let reply = self.get(&path, &query).await?.unwrap_or_default();
        Ok(reply["posters"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| image_name(p["file_path"].as_str()?))
            .take(40)
            .collect())
    }

    pub async fn image(&self, name: &str) -> Result<Vec<u8>, Error> {
        let url = match tvdb::image_path(name) {
            Some(path) => format!("{}{path}", self.config.tvdb.images),
            None => format!("{}/w500/{name}", self.config.images),
        };
        let response = self
            .http
            .get(url)
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|_| Error::Unreachable)?;
        let bytes = response.bytes().await.map_err(|_| Error::Unreachable)?;
        Ok(bytes.to_vec())
    }
}

/// Words that mark the end of a title in a file name.
const TAGS: [&str; 16] = [
    "480p", "576p", "720p", "1080p", "2160p", "4k", "uhd", "bluray", "bdrip", "brrip", "webrip",
    "web-dl", "webdl", "hdtv", "dvdrip", "remux",
];

/// A title and year from a file or folder name such as
/// `The.Matrix.1999.1080p.BluRay` or `The Matrix (1999)`.
pub fn title_and_year(name: &str) -> (String, Option<i64>) {
    // Bracketed groups like [1080p] or {edition} are never part of a title.
    let mut plain = String::new();
    let mut depth = 0;
    for c in name.chars() {
        match c {
            '[' | '{' => depth += 1,
            ']' | '}' => depth = (depth - 1).max(0),
            _ if depth > 0 => {}
            '.' | '_' | '(' | ')' => plain.push(' '),
            _ => plain.push(c),
        }
    }
    let words: Vec<&str> = plain.split_whitespace().collect();
    let end = words
        .iter()
        .position(|w| TAGS.contains(&w.to_ascii_lowercase().as_str()))
        .unwrap_or(words.len());
    // The last year-like word, unless it is the whole title ("1917").
    let year = words[..end].iter().enumerate().rev().find_map(|(at, w)| {
        let number: i64 = (w.len() == 4).then(|| w.parse().ok()).flatten()?;
        (at > 0 && (1900..2100).contains(&number)).then_some((at, number))
    });
    let (end, year) = match year {
        Some((at, number)) => (at, Some(number)),
        None => (end, None),
    };
    let title = words[..end].join(" ");
    (title.trim_end_matches([' ', '-']).to_owned(), year)
}

/// Season and episode from names containing `S01E02` or `1x02`.
pub fn season_and_episode(name: &str) -> Option<(i64, i64)> {
    let lower = name.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let number = |from: usize| -> Option<(i64, usize)> {
        let length = bytes
            .get(from..)?
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        let value = (1..=4)
            .contains(&length)
            .then(|| lower[from..from + length].parse().ok())
            .flatten()?;
        Some((value, from + length))
    };
    for start in 0..bytes.len() {
        let after_word = start > 0 && bytes[start - 1].is_ascii_alphanumeric();
        if after_word {
            continue;
        }
        if bytes[start] == b's'
            && let Some((season, mut at)) = number(start + 1)
        {
            while matches!(bytes.get(at), Some(b' ' | b'.' | b'_' | b'-')) {
                at += 1;
            }
            if bytes.get(at) == Some(&b'e')
                && let Some((episode, _)) = number(at + 1)
            {
                return Some((season, episode));
            }
        }
        if let Some((season, at)) = number(start)
            && season < 100
            && bytes.get(at) == Some(&b'x')
            && let Some((episode, end)) = number(at + 1)
            && end - at > 2
            && episode < 200
        {
            return Some((season, episode));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_read_from_files() {
        let read = |name| {
            let (title, year) = title_and_year(name);
            (title, year.unwrap_or(0))
        };
        let film = |title: &str, year| (title.to_owned(), year);
        assert_eq!(
            read("The.Matrix.1999.1080p.BluRay.x264"),
            film("The Matrix", 1999)
        );
        assert_eq!(read("Heat (1995) [2160p]"), film("Heat", 1995));
        assert_eq!(read("1917 (2019)"), film("1917", 2019));
        assert_eq!(read("1917"), film("1917", 0));
        assert_eq!(
            read("Blade Runner 2049 (2017)"),
            film("Blade Runner 2049", 2017)
        );
        assert_eq!(read("Dune - 2021 - Remux"), film("Dune", 2021));

        assert_eq!(season_and_episode("Show S01E02 - Name"), Some((1, 2)));
        assert_eq!(season_and_episode("show.s2.e13.720p"), Some((2, 13)));
        assert_eq!(season_and_episode("Show 3x07"), Some((3, 7)));
        assert_eq!(season_and_episode("Film 1920x1080"), None);
        assert_eq!(season_and_episode("Movies2 e5"), None);
    }

    #[test]
    fn a_person_is_listed_by_what_they_acted_in() {
        let told = biography(&serde_json::json!({
            "name": "Ann Example",
            "birthday": "1980-05-01",
            "deathday": null,
            "combined_credits": { "cast": [
                { "media_type": "movie", "id": 1, "title": "Small", "character": "A", "vote_count": 2 },
                { "media_type": "tv", "id": 1, "name": "Big", "character": "B", "vote_count": 90 },
                { "media_type": "tv", "id": 1, "name": "Big", "character": "C", "vote_count": 90 },
                { "media_type": "tv", "id": 2, "name": "Chat", "genre_ids": [10767], "vote_count": 500 },
                { "media_type": "movie", "id": 3, "title": "Making of", "character": "Self", "vote_count": 5 }
            ] }
        }));
        let titles: Vec<&str> = told.credits.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["Big", "Small"]);
        assert_eq!(told.born.as_deref(), Some("1980-05-01"));
        assert_eq!(told.died, None);
        assert!(same_name("Hanazawa Kana", "kana hanazawa"));
        assert!(!same_name("Ann Example", "Ann Other"));
    }

    #[test]
    fn only_plain_image_names_are_accepted() {
        assert_eq!(image_name("/aB3.jpg").as_deref(), Some("aB3.jpg"));
        assert_eq!(image_name("/../a.jpg"), None);
        assert_eq!(image_name("/a/b.jpg"), None);
        assert_eq!(image_name("a.svg"), None);
    }
}
