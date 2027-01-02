//! Thin HTTP client over the shared wire types.

use fenrir_domain::api::*;
use reqwest::{Client, Method, Response};
use serde::{Serialize, de::DeserializeOwned};

#[derive(Clone, PartialEq)]
pub struct Api {
    pub server: String,
    pub token: String,
}

impl Api {
    async fn send<B: Serialize>(
        &self,
        method: Method,
        path: &str,
        body: Option<&B>,
    ) -> Result<Response, String> {
        let url = format!("{}{path}", self.server.trim_end_matches('/'));
        let mut request = Client::new().request(method, url);
        if !self.token.is_empty() {
            request = request.bearer_auth(&self.token);
        }
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request
            .send()
            .await
            .map_err(|_| "cannot reach the server".to_string())?;
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status();
        Err(response
            .text()
            .await
            .ok()
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| status.to_string()))
    }

    async fn json<T: DeserializeOwned, B: Serialize>(
        &self,
        method: Method,
        path: &str,
        body: Option<&B>,
    ) -> Result<T, String> {
        self.send(method, path, body)
            .await?
            .json()
            .await
            .map_err(|_| "unexpected reply".into())
    }

    pub async fn logout(&self) -> Result<(), String> {
        self.send(Method::POST, "/api/logout", None::<&()>)
            .await
            .map(drop)
    }

    pub async fn status(&self) -> Result<Status, String> {
        self.json(Method::GET, "/api/status", None::<&()>).await
    }

    pub async fn setup(&self, body: &Credentials) -> Result<Session, String> {
        self.json(Method::POST, "/api/setup", Some(body)).await
    }

    pub async fn login(&self, body: &Credentials) -> Result<Session, String> {
        self.json(Method::POST, "/api/login", Some(body)).await
    }

    /// Everything a list holds, however many requests that takes.
    async fn every_item(&self, query: String) -> Result<Page<Item>, String> {
        let mut all = Page {
            items: Vec::new(),
            total: 0,
        };
        loop {
            let path = format!("/api/items?limit=500&offset={}&{query}", all.items.len());
            let page: Page<Item> = self.json(Method::GET, &path, None::<&()>).await?;
            let last = page.items.is_empty();
            all.total = page.total;
            all.items.extend(page.items);
            if last || all.items.len() as i64 >= all.total {
                return Ok(all);
            }
        }
    }

    pub async fn items(
        &self,
        library: Option<i64>,
        sort: &str,
        unwatched: bool,
        show: Option<&str>,
    ) -> Result<Page<Item>, String> {
        let filter = library.map_or(String::new(), |id| format!("&library_id={id}"));
        let within = match show {
            Some(show) => format!("&series={}", encode(show)),
            None => "&group=true".into(),
        };
        self.every_item(format!("sort={sort}&unwatched={unwatched}{filter}{within}"))
            .await
    }

    /// The newest in a library, as many as a strip shows.
    pub async fn newest(&self, library: i64, count: usize) -> Result<Vec<Item>, String> {
        let path =
            format!("/api/items?limit={count}&sort=added_desc&group=true&library_id={library}");
        let page: Page<Item> = self.json(Method::GET, &path, None::<&()>).await?;
        Ok(page.items)
    }

    /// Films and shows in any library whose name contains `text`.
    pub async fn search(&self, text: &str) -> Result<Vec<Item>, String> {
        let query = format!("group=true&search={}", encode(text));
        Ok(self.every_item(query).await?.items)
    }

    /// The episode to play next in a show: one left part-way, else the first
    /// unwatched, else the first.
    pub async fn next_episode(&self, library: i64, show: &str) -> Result<Option<Item>, String> {
        let episodes = self
            .items(Some(library), "title", false, Some(show))
            .await?
            .items;
        let next = episodes
            .iter()
            .position(|e| !e.watched && e.position_ms > 0)
            .or_else(|| episodes.iter().position(|e| !e.watched))
            .unwrap_or(0);
        Ok(episodes.into_iter().nth(next))
    }

    /// The episode that follows this one.
    pub async fn following(
        &self,
        library: i64,
        show: &str,
        item: i64,
    ) -> Result<Option<Item>, String> {
        let episodes = self
            .items(Some(library), "title", false, Some(show))
            .await?
            .items;
        let at = episodes.iter().position(|e| e.id == item);
        Ok(at.and_then(|at| episodes.into_iter().nth(at + 1)))
    }

    pub async fn people(&self) -> Result<Vec<Member>, String> {
        self.json(Method::GET, "/api/users", None::<&()>).await
    }

    pub async fn add_person(&self, person: &NewMember) -> Result<(), String> {
        let path = "/api/users".into();
        self.change(Method::POST, path, Some(person)).await
    }

    pub async fn edit_person(&self, id: i64, edit: &MemberEdit) -> Result<(), String> {
        let path = format!("/api/users/{id}");
        self.change(Method::PUT, path, Some(edit)).await
    }

    pub async fn remove_person(&self, id: i64) -> Result<(), String> {
        let path = format!("/api/users/{id}");
        self.change(Method::DELETE, path, None::<&()>).await
    }

    pub async fn change_password(&self, change: &PasswordChange) -> Result<(), String> {
        let path = "/api/password".into();
        self.change(Method::PUT, path, Some(change)).await
    }

    pub async fn devices(&self) -> Result<Vec<Device>, String> {
        self.json(Method::GET, "/api/devices", None::<&()>).await
    }

    /// One device, or with none given every device but this one.
    pub async fn sign_out_device(&self, id: Option<String>) -> Result<(), String> {
        let path = match id {
            Some(id) => format!("/api/devices/{id}"),
            None => "/api/devices".into(),
        };
        self.change(Method::DELETE, path, None::<&()>).await
    }

    pub async fn mark(&self, marks: &Marks) -> Result<(), String> {
        let path = "/api/watched".into();
        self.change(Method::POST, path, Some(marks)).await
    }

    pub async fn preferences(&self) -> Result<Preferences, String> {
        self.json(Method::GET, "/api/preferences", None::<&()>)
            .await
    }

    pub async fn save_preferences(&self, choices: &Preferences) -> Result<(), String> {
        let path = "/api/preferences".into();
        self.change(Method::PUT, path, Some(choices)).await
    }

    pub async fn dashboard(&self) -> Result<Dashboard, String> {
        self.json(Method::GET, "/api/dashboard", None::<&()>).await
    }

    /// Says the player has been closed.
    pub async fn stopped_watching(&self) -> Result<(), String> {
        let path = "/api/watching".into();
        self.change(Method::DELETE, path, None::<&()>).await
    }

    pub async fn back_up(&self) -> Result<(), String> {
        let path = "/api/backups".into();
        self.change(Method::POST, path, None::<&()>).await
    }

    /// A short-lived address the browser can fetch a backup from.
    pub async fn backup_address(&self, name: &str) -> Result<String, String> {
        let path = format!("/api/backups/{name}/download");
        let found: StreamTicket = self.json(Method::POST, &path, None::<&()>).await?;
        Ok(format!(
            "{}{}",
            self.server.trim_end_matches('/'),
            found.url
        ))
    }

    pub async fn restore(&self, name: &str) -> Result<(), String> {
        let path = format!("/api/backups/{name}/restore");
        self.change(Method::POST, path, None::<&()>).await
    }

    pub async fn cancel_restore(&self) -> Result<(), String> {
        let path = "/api/restore".into();
        self.change(Method::DELETE, path, None::<&()>).await
    }

    pub async fn import(&self, request: &ImportRequest) -> Result<ImportReport, String> {
        let path = "/api/import";
        self.json(Method::POST, path, Some(request)).await
    }

    pub async fn playlists(&self) -> Result<Vec<Playlist>, String> {
        self.json(Method::GET, "/api/playlists", None::<&()>).await
    }

    pub async fn playlist(&self, id: i64) -> Result<Page<Item>, String> {
        let path = format!("/api/items?limit=500&playlist={id}");
        self.json(Method::GET, &path, None::<&()>).await
    }

    pub async fn new_playlist(&self, edit: &PlaylistEdit) -> Result<(), String> {
        let path = "/api/playlists".into();
        self.change(Method::POST, path, Some(edit)).await
    }

    pub async fn add_to_playlist(&self, id: i64, what: &Marks) -> Result<(), String> {
        let path = format!("/api/playlists/{id}/items");
        self.change(Method::POST, path, Some(what)).await
    }

    pub async fn edit_playlist(&self, id: i64, edit: &PlaylistEdit) -> Result<(), String> {
        let path = format!("/api/playlists/{id}");
        self.change(Method::PUT, path, Some(edit)).await
    }

    pub async fn delete_playlist(&self, id: i64) -> Result<(), String> {
        let path = format!("/api/playlists/{id}");
        self.change(Method::DELETE, path, None::<&()>).await
    }

    pub async fn segments(&self, item: i64) -> Result<Vec<Segment>, String> {
        let path = format!("/api/items/{item}/segments");
        self.json(Method::GET, &path, None::<&()>).await
    }

    /// An empty list goes back to what the server finds by itself.
    pub async fn save_segments(&self, item: i64, segments: &[Segment]) -> Result<(), String> {
        let path = format!("/api/items/{item}/segments");
        self.change(Method::PUT, path, Some(&segments)).await
    }

    pub async fn file_info(&self, item: i64) -> Result<FileInfo, String> {
        let path = format!("/api/items/{item}/file");
        self.json(Method::GET, &path, None::<&()>).await
    }

    pub async fn continue_watching(&self) -> Result<Vec<Item>, String> {
        self.json(Method::GET, "/api/continue", None::<&()>).await
    }

    pub async fn collections(&self, library: i64) -> Result<Vec<Collection>, String> {
        let path = format!("/api/collections?library_id={library}");
        self.json(Method::GET, &path, None::<&()>).await
    }

    pub async fn collection(&self, library: i64, name: &str) -> Result<Page<Item>, String> {
        self.every_item(format!("library_id={library}&collection={}", encode(name)))
            .await
    }

    pub async fn similar(&self, target: &Target) -> Result<Vec<Item>, String> {
        let path = format!("/api/details/similar?{}", query(target));
        self.json(Method::GET, &path, None::<&()>).await
    }

    pub async fn person(&self, target: &Target, name: &str) -> Result<PersonPage, String> {
        let path = format!("/api/person?{}&name={}", query(target), encode(name));
        self.json(Method::GET, &path, None::<&()>).await
    }

    pub async fn libraries(&self) -> Result<Vec<Library>, String> {
        self.json(Method::GET, "/api/libraries", None::<&()>).await
    }

    pub async fn set_layout(&self, layout: &Vec<LayoutEntry>) -> Result<(), String> {
        self.send(Method::PUT, "/api/libraries/layout", Some(layout))
            .await
            .map(drop)
    }

    pub async fn remove_library(&self, id: i64) -> Result<(), String> {
        self.send(Method::DELETE, &format!("/api/libraries/{id}"), None::<&()>)
            .await
            .map(drop)
    }

    async fn change(
        &self,
        method: Method,
        path: String,
        body: Option<&impl Serialize>,
    ) -> Result<(), String> {
        self.send(method, &path, body).await.map(drop)
    }

    pub async fn browse(&self, path: &str) -> Result<Listing, String> {
        let url = format!("/api/browse?path={}", encode(path));
        self.json(Method::GET, &url, None::<&()>).await
    }

    pub async fn settings(&self) -> Result<ServerSettings, String> {
        self.json(Method::GET, "/api/settings", None::<&()>).await
    }

    pub async fn save_settings(&self, settings: ServerSettings) -> Result<(), String> {
        let path = "/api/settings".into();
        self.change(Method::PUT, path, Some(&settings)).await
    }

    pub async fn edit_library(&self, id: i64, edit: LibraryEdit) -> Result<(), String> {
        let path = format!("/api/libraries/{id}");
        self.change(Method::PUT, path, Some(&edit)).await
    }

    pub async fn add_folder(&self, id: i64, path: String) -> Result<(), String> {
        let url = format!("/api/libraries/{id}/folders");
        self.change(Method::POST, url, Some(&Folder { path })).await
    }

    pub async fn change_folder(&self, id: i64, folder: i64, path: String) -> Result<(), String> {
        let url = format!("/api/libraries/{id}/folders/{folder}");
        self.change(Method::PUT, url, Some(&Folder { path })).await
    }

    pub async fn remove_folder(&self, id: i64, folder: i64) -> Result<(), String> {
        let url = format!("/api/libraries/{id}/folders/{folder}");
        self.change(Method::DELETE, url, None::<&()>).await
    }

    pub async fn scan(&self, id: i64) -> Result<ScanReport, String> {
        let path = format!("/api/libraries/{id}/scan");
        self.json(Method::POST, &path, None::<&()>).await
    }

    /// Asks for a library's posters and descriptions afresh.
    pub async fn refresh_library(&self, id: i64) -> Result<(), String> {
        let path = format!("/api/libraries/{id}/refresh");
        self.change(Method::POST, path, None::<&()>).await
    }

    pub async fn add_and_scan(&self, library: &NewLibrary) -> Result<ScanReport, String> {
        let added: Library = self
            .json(Method::POST, "/api/libraries", Some(library))
            .await?;
        self.scan(added.id).await
    }

    /// How to play an item; the returned address is made absolute.
    pub async fn play(&self, item: i64, request: &PlayRequest) -> Result<PlayInfo, String> {
        let path = format!("/api/items/{item}/play");
        let mut info: PlayInfo = self.json(Method::POST, &path, Some(request)).await?;
        let server = self.server.trim_end_matches('/');
        info.url = format!("{server}{}", info.url);
        info.subtitle_url = format!("{server}{}", info.subtitle_url);
        Ok(info)
    }

    pub async fn appearance(&self) -> Result<SyncedAppearance, String> {
        self.json(Method::GET, "/api/appearance", None::<&()>).await
    }

    pub async fn save_appearance(&self, appearance: &Appearance) -> Result<(), String> {
        let path = "/api/appearance".to_string();
        self.change(Method::PUT, path, Some(appearance)).await
    }

    pub async fn choose_tracks(&self, item: i64, choice: &TrackChoice) -> Result<(), String> {
        let path = format!("/api/items/{item}/choice");
        self.change(Method::PUT, path, Some(choice)).await
    }

    pub async fn stop(&self, conversion: &str) -> Result<(), String> {
        let path = format!("/api/play/{conversion}");
        self.change(Method::DELETE, path, None::<&()>).await
    }

    pub fn artwork(&self, name: &str) -> String {
        format!("{}/api/artwork/{name}", self.server.trim_end_matches('/'))
    }

    pub async fn details(&self, target: &Target) -> Result<Details, String> {
        let path = format!("/api/details?{}", query(target));
        self.json(Method::GET, &path, None::<&()>).await
    }

    pub async fn edit_details(&self, target: &Target, edit: &DetailsEdit) -> Result<(), String> {
        let path = format!("/api/details?{}", query(target));
        self.change(Method::PUT, path, Some(edit)).await
    }

    pub async fn refresh_details(&self, target: &Target) -> Result<(), String> {
        let path = format!("/api/details/refresh?{}", query(target));
        self.change(Method::POST, path, None::<&()>).await
    }

    pub async fn matches(&self, target: &Target, search: &str) -> Result<Vec<Match>, String> {
        let path = format!(
            "/api/details/matches?{}&query={}",
            query(target),
            encode(search)
        );
        self.json(Method::GET, &path, None::<&()>).await
    }

    pub async fn choose_match(&self, target: &Target, id: i64) -> Result<(), String> {
        let path = format!("/api/details/match?{}", query(target));
        self.change(Method::POST, path, Some(&MatchChoice { id }))
            .await
    }

    pub async fn key_status(&self) -> Result<KeyStatus, String> {
        self.json(Method::GET, "/api/metadata/key", None::<&()>)
            .await
    }

    pub async fn save_key(&self, key: String) -> Result<(), String> {
        let path = "/api/metadata/key".into();
        self.change(Method::PUT, path, Some(&OwnKey { key })).await
    }

    pub async fn save_omdb_key(&self, key: String) -> Result<(), String> {
        let path = "/api/metadata/omdb".into();
        self.change(Method::PUT, path, Some(&OwnKey { key })).await
    }

    pub async fn posters(&self, target: &Target) -> Result<PosterChoices, String> {
        let path = format!("/api/posters?{}", query(target));
        self.json(Method::GET, &path, None::<&()>).await
    }

    pub async fn pick_poster(&self, target: &Target, name: String) -> Result<(), String> {
        let path = format!("/api/posters?{}", query(target));
        self.change(Method::PUT, path, Some(&PosterChoice { name }))
            .await
    }

    pub async fn automatic_poster(&self, target: &Target) -> Result<(), String> {
        let path = format!("/api/posters?{}", query(target));
        self.change(Method::DELETE, path, None::<&()>).await
    }

    pub async fn upload_poster(&self, target: &Target, picture: Vec<u8>) -> Result<(), String> {
        let url = format!(
            "{}/api/posters?{}",
            self.server.trim_end_matches('/'),
            query(target)
        );
        let response = Client::new()
            .post(url)
            .bearer_auth(&self.token)
            .body(picture)
            .send()
            .await
            .map_err(|_| "cannot reach the server".to_string())?;
        if response.status().is_success() {
            return Ok(());
        }
        Err(response
            .text()
            .await
            .ok()
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "the picture was too large or refused".into()))
    }

    pub async fn save_tvdb_key(&self, key: String, pin: String) -> Result<(), String> {
        let path = "/api/metadata/tvdb".into();
        self.change(Method::PUT, path, Some(&TvdbKey { key, pin }))
            .await
    }

    pub async fn shoko(&self, library: i64) -> Result<ShokoStatus, String> {
        let path = format!("/api/libraries/{library}/shoko");
        self.json(Method::GET, &path, None::<&()>).await
    }

    pub async fn link_shoko(&self, library: i64, link: &ShokoLink) -> Result<(), String> {
        let path = format!("/api/libraries/{library}/shoko");
        self.change(Method::PUT, path, Some(link)).await
    }

    pub async fn shoko_groups(&self, library: i64, groups: bool) -> Result<(), String> {
        let path = format!("/api/libraries/{library}/shoko/groups");
        self.change(Method::PUT, path, Some(&ShokoGroups { groups }))
            .await
    }

    pub async fn unlink_shoko(&self, library: i64) -> Result<(), String> {
        let path = format!("/api/libraries/{library}/shoko");
        self.change(Method::DELETE, path, None::<&()>).await
    }

    pub async fn save_progress(&self, item: i64, progress: &Progress) -> Result<(), String> {
        self.send(
            Method::PUT,
            &format!("/api/items/{item}/progress"),
            Some(progress),
        )
        .await
        .map(drop)
    }
}

fn query(target: &Target) -> String {
    match (target.item, target.library, &target.series) {
        (Some(item), _, _) => format!("item={item}"),
        (None, library, series) => format!(
            "library={}&series={}",
            library.unwrap_or_default(),
            encode(series.as_deref().unwrap_or_default())
        ),
    }
}

/// Percent-encodes everything that is not plainly safe in a query.
fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_./".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}
