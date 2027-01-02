//! TheTVDB, asked about a show only when TMDB knows nothing of it. Its ids are
//! given out negated, which is how the rest of Fenrir tells the two apart.

use crate::tmdb::{Error, Found};
use fenrir_domain::api::Person;
use serde_json::{Value, json};
use std::sync::Mutex;
use std::time::Duration;

/// Built into published images if the project has one.
const BUILT_IN_KEY: Option<&str> = option_env!("FENRIR_TVDB_KEY");
const API: &str = "https://api4.thetvdb.com/v4";
const IMAGES: &str = "https://artworks.thetvdb.com/";
const CAST: usize = 200;
/// Far more pages of episodes than any series has.
const PAGES: u32 = 10;

#[derive(Debug, Clone, Default)]
pub struct Config {
    pub api: String,
    pub images: String,
    pub key: Option<String>,
    /// Only for the kind of key that each user subscribes for.
    pub pin: Option<String>,
}

impl Config {
    pub fn from_env() -> Config {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
        Config {
            api: var("FENRIR_TVDB_URL").unwrap_or_else(|| API.into()),
            images: var("FENRIR_TVDB_IMAGES").unwrap_or_else(|| IMAGES.into()),
            key: var("FENRIR_TVDB_KEY")
                .or_else(|| BUILT_IN_KEY.filter(|k| !k.is_empty()).map(str::to_owned)),
            pin: var("FENRIR_TVDB_PIN"),
        }
    }
}

/// A sign-in lasts a month; whose it is, and the token.
static TOKEN: Mutex<Option<(String, String)>> = Mutex::new(None);

fn remembered() -> std::sync::MutexGuard<'static, Option<(String, String)>> {
    TOKEN.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Client {
    config: Config,
    key: String,
    http: reqwest::Client,
}

impl Client {
    /// `None` when there is no key to use.
    pub fn new(config: &Config, http: reqwest::Client) -> Option<Client> {
        Some(Client {
            key: config.key.clone()?,
            config: config.clone(),
            http,
        })
    }

    fn who(&self) -> String {
        let pin = self.config.pin.as_deref().unwrap_or_default();
        format!("{} {} {pin}", self.config.api, self.key)
    }

    pub async fn sign_in(&self) -> Result<String, Error> {
        let mut body = json!({ "apikey": self.key });
        if let Some(pin) = &self.config.pin {
            body["pin"] = json!(pin);
        }
        // Errors are reduced to a kind: their text could contain the key.
        let response = self
            .http
            .post(format!("{}/login", self.config.api))
            .json(&body)
            .send()
            .await
            .map_err(|_| Error::Tvdb)?;
        let reply: Value = response
            .error_for_status()
            .map_err(|_| Error::Tvdb)?
            .json()
            .await
            .map_err(|_| Error::Tvdb)?;
        let token = reply["data"]["token"].as_str().ok_or(Error::Tvdb)?;
        *remembered() = Some((self.who(), token.to_owned()));
        Ok(token.to_owned())
    }

    /// `None` when there is nothing at that address.
    async fn get(&self, path: &str, query: &[(&str, String)]) -> Result<Option<Value>, Error> {
        let kept = remembered()
            .clone()
            .filter(|(who, _)| *who == self.who())
            .map(|(_, token)| token);
        let mut token = match kept {
            Some(token) => token,
            None => self.sign_in().await?,
        };
        for again in [true, false] {
            let response = self
                .http
                .get(format!("{}{path}", self.config.api))
                .bearer_auth(&token)
                .query(query)
                .timeout(Duration::from_secs(20))
                .send()
                .await
                .map_err(|_| Error::Tvdb)?;
            match response.status().as_u16() {
                200 => return response.json().await.map(Some).map_err(|_| Error::Tvdb),
                404 => return Ok(None),
                // The sign-in ran out.
                401 if again => token = self.sign_in().await?,
                _ => break,
            }
        }
        Err(Error::Tvdb)
    }

    pub async fn search(&self, query: &str, year: Option<i64>) -> Result<Vec<Found>, Error> {
        let mut params = vec![("query", query.to_owned()), ("type", "series".into())];
        if let Some(year) = year {
            params.push(("year", year.to_string()));
        }
        let reply = self.get("/search", &params).await?.unwrap_or_default();
        Ok(reply["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| {
                let id: i64 = r["tvdb_id"].as_str()?.parse().ok()?;
                let english = |many: &str, one: &str| {
                    r[many]["eng"]
                        .as_str()
                        .or_else(|| r[one].as_str())
                        .unwrap_or_default()
                        .to_owned()
                };
                Some(Found {
                    id: -id,
                    title: english("translations", "name"),
                    year: r["year"].as_str().and_then(|y| y.parse().ok()),
                    overview: english("overviews", "overview"),
                    poster: r["image_url"].as_str().and_then(image_name),
                    ..Found::default()
                })
            })
            .collect())
    }

    pub async fn series(&self, id: i64) -> Result<Option<Found>, Error> {
        let path = format!("/series/{}/extended", -id);
        let query = [("meta", "translations".to_owned())];
        let Some(reply) = self.get(&path, &query).await? else {
            return Ok(None);
        };
        let data = &reply["data"];
        let english = |list: &str, field: &str| {
            data["translations"][list]
                .as_array()
                .into_iter()
                .flatten()
                .find(|t| t["language"] == "eng")
                .and_then(|t| t[field].as_str())
                .or_else(|| data[field].as_str())
                .unwrap_or_default()
                .to_owned()
        };
        let mut people: Vec<&Value> = data["characters"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| c["peopleType"] == "Actor" || c["peopleType"] == "Host")
            .collect();
        people.sort_by_key(|c| c["sort"].as_i64().unwrap_or(i64::MAX));
        Ok(Some(Found {
            id,
            title: english("nameTranslations", "name"),
            year: data["firstAired"]
                .as_str()
                .and_then(|d| d.get(..4)?.parse().ok()),
            overview: english("overviewTranslations", "overview"),
            poster: data["image"].as_str().and_then(image_name),
            cast: people
                .into_iter()
                .take(CAST)
                .filter_map(|c| {
                    Some(Person {
                        name: c["personName"].as_str()?.to_owned(),
                        role: c["name"].as_str().unwrap_or_default().to_owned(),
                        photo: c["personImgURL"].as_str().and_then(image_name),
                        id: None,
                    })
                })
                .collect(),
            seasons: data["seasons"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|s| s["type"]["type"] == "official")
                .filter_map(|s| Some((s["number"].as_i64()?, image_name(s["image"].as_str()?)?)))
                .collect(),
            genres: data["genres"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|g| Some(g["name"].as_str()?.replace(',', " ")))
                .collect(),
            ..Found::default()
        }))
    }

    /// One season's episodes, in English where TheTVDB has it.
    pub async fn season(&self, id: i64, season: i64) -> Result<Vec<(i64, Found)>, Error> {
        let mut found: Vec<(i64, Found)> = Vec::new();
        // The original language first, then English over the top of it.
        for language in ["", "/eng"] {
            let path = format!("/series/{}/episodes/default{language}", -id);
            let mut seen = Vec::new();
            for page in 0..PAGES {
                let query = [("page", page.to_string()), ("season", season.to_string())];
                let reply = self.get(&path, &query).await?.unwrap_or_default();
                let data = &reply["data"];
                let list = data["episodes"]
                    .as_array()
                    .or_else(|| data["series"]["episodes"].as_array());
                let mut new = false;
                for e in list.into_iter().flatten() {
                    let (Some(episode), Some(number)) = (e["id"].as_i64(), e["number"].as_i64())
                    else {
                        continue;
                    };
                    if seen.contains(&episode) || e["seasonNumber"].as_i64() != Some(season) {
                        continue;
                    }
                    seen.push(episode);
                    new = true;
                    let text = |key: &str| e[key].as_str().unwrap_or_default().to_owned();
                    match found.iter_mut().find(|(n, _)| *n == number) {
                        Some((_, had)) => {
                            for (to, from) in [
                                (&mut had.title, text("name")),
                                (&mut had.overview, text("overview")),
                            ] {
                                if !from.is_empty() {
                                    *to = from;
                                }
                            }
                        }
                        None => found.push((
                            number,
                            Found {
                                id: -episode,
                                title: match text("name") {
                                    name if name.is_empty() => format!("Episode {number}"),
                                    name => name,
                                },
                                overview: text("overview"),
                                poster: e["image"].as_str().and_then(image_name),
                                ..Found::default()
                            },
                        )),
                    }
                }
                // Past the last page there is nothing new.
                if !new {
                    break;
                }
            }
        }
        Ok(found)
    }
}

/// An image's address on TheTVDB as a plain file name, which is how artwork is
/// kept and asked for.
pub fn image_name(url: &str) -> Option<String> {
    let path = url
        .strip_prefix(IMAGES)
        .unwrap_or(url)
        .trim_start_matches('/');
    let extension = if path.ends_with(".png") { "png" } else { "jpg" };
    let name = format!("tvdb{}.{extension}", hex::encode(path));
    image_path(&name).map(|_| name)
}

/// The address behind such a name, if it is an image of TheTVDB's and no other.
pub fn image_path(name: &str) -> Option<String> {
    let (stem, _) = name.strip_prefix("tvdb")?.split_once('.')?;
    let path = String::from_utf8(hex::decode(stem).ok()?).ok()?;
    let plain = path.len() <= 110
        && path.starts_with("banners/")
        && !path.contains("..")
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b));
    plain.then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_their_images_are_named() {
        let url = "https://artworks.thetvdb.com/banners/v4/series/1/posters/a.jpg";
        let name = image_name(url).unwrap();
        assert_eq!(
            image_path(&name).as_deref(),
            Some("banners/v4/series/1/posters/a.jpg")
        );
        assert_eq!(image_name("https://example.com/banners/a.jpg"), None);
        assert_eq!(image_name("banners/../secret.jpg"), None);
    }
}
