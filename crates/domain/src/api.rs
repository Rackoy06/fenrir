//! Wire types for the HTTP API.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Status {
    pub needs_setup: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Credentials {
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub token: String,
    pub username: String,
    pub is_admin: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewLibrary {
    pub name: String,
    #[serde(default)]
    pub media: Option<String>,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Library {
    pub id: i64,
    pub name: String,
    /// `movies`, `tv`, `anime` (always present) or `custom`.
    pub kind: String,
    /// What it holds: `movies`, `tv`, `anime` or `other`. Decides its settings.
    pub media: String,
    /// Whether a folder has been chosen. Until then it is left out of the sidebar.
    pub ready: bool,
    /// A scan is queued or running.
    pub scanning: bool,
    /// Only sent to administrators. Empty until a folder is chosen.
    pub folders: Vec<LibraryFolder>,
    /// This user's choice to leave it out of the sidebar and Home.
    pub hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LibraryFolder {
    pub id: i64,
    pub path: String,
}

/// The folders inside one folder, as the server sees them.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Listing {
    pub path: String,
    pub parent: Option<String>,
    pub folders: Vec<LibraryFolderName>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LibraryFolderName {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Folder {
    pub path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ServerSettings {
    /// How often every library is scanned. 0 turns it off.
    pub scan_minutes: i64,
    /// Whether people's colours follow their account to other devices.
    #[serde(default = "yes")]
    pub sync_appearance: bool,
    /// Whether TV and anime are listened to for openings and endings.
    #[serde(default = "yes")]
    pub find_intros: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SegmentKind {
    Recap,
    Intro,
    Credits,
}

/// A part of a film or episode that a viewer may want to skip.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    pub kind: SegmentKind,
    pub start_ms: i64,
    pub end_ms: i64,
}

fn yes() -> bool {
    true
}

/// A viewer's colours. An absent one is Fenrir's own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Appearance {
    /// The format of a shared set of colours; there is one so far.
    #[serde(default = "first")]
    pub version: u32,
    #[serde(default)]
    pub background: Option<String>,
    #[serde(default)]
    pub accent: Option<String>,
    #[serde(default)]
    pub logo: Option<String>,
}

fn first() -> u32 {
    1
}

impl Default for Appearance {
    fn default() -> Self {
        Appearance {
            version: 1,
            background: None,
            accent: None,
            logo: None,
        }
    }
}

impl Appearance {
    /// Each colour is `#rrggbb`, so nothing else can reach a stylesheet.
    pub fn is_valid(&self) -> bool {
        let colours = [&self.background, &self.accent, &self.logo];
        self.version == 1
            && colours.into_iter().flatten().all(|c| {
                c.len() == 7
                    && c.starts_with('#')
                    && c.chars().skip(1).all(|d| d.is_ascii_hexdigit())
            })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncedAppearance {
    pub sync: bool,
    pub appearance: Option<Appearance>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryEdit {
    pub name: String,
    /// Left as it was when absent.
    #[serde(default)]
    pub media: Option<String>,
}

/// One entry of a user's sidebar, sent in display order.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayoutEntry {
    pub id: i64,
    pub hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: i64,
    pub library_id: i64,
    pub title: String,
    /// Top-level folder, used as the series name in TV and anime libraries.
    pub series: Option<String>,
    /// Above zero when this entry stands for a whole show.
    #[serde(default)]
    pub episodes: i64,
    /// Unwatched episodes of that show.
    #[serde(default)]
    pub unwatched: i64,
    pub position_ms: i64,
    pub watched: bool,
    /// Known once it has been played; with the position, how far in that is.
    #[serde(default)]
    pub duration_ms: i64,
    /// Artwork name, served from `/api/artwork/{name}`.
    #[serde(default)]
    pub poster: Option<String>,
    #[serde(default)]
    pub year: Option<i64>,
    #[serde(default)]
    pub season: Option<i64>,
    #[serde(default)]
    pub episode: Option<i64>,
    /// The name of its season, where Shoko gives one.
    #[serde(default)]
    pub season_title: Option<String>,
}

/// One film or episode (`item`), or a whole show (`library` and `series`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Target {
    pub item: Option<i64>,
    pub library: Option<i64>,
    pub series: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Details {
    /// `movie`, `show`, `episode` or `other`.
    pub kind: String,
    pub title: String,
    pub year: Option<i64>,
    pub overview: String,
    pub poster: Option<String>,
    /// File name without its extension; absent for a show.
    pub file: Option<String>,
    /// Whether it has been matched with TMDB.
    pub matched: bool,
    /// A sensible search for "Change match".
    pub query: String,
    /// Out of ten, from whoever `rated_by` names.
    pub rating: Option<f64>,
    #[serde(default)]
    pub rated_by: String,
    /// IMDb's, out of ten.
    #[serde(default)]
    pub imdb: Option<f64>,
    /// Rotten Tomatoes', out of a hundred.
    #[serde(default)]
    pub tomatoes: Option<i64>,
    /// An episode lists its show's cast.
    pub cast: Vec<Person>,
    /// This user's place in it; zero for a show.
    pub position_ms: i64,
    pub watched: bool,
    /// An episode's show, by name.
    pub show: Option<String>,
    /// Organised by Shoko, so there is no match to change here.
    pub shoko: bool,
    pub genres: Vec<String>,
    /// A show's seasons that have a poster of their own, by number.
    #[serde(default)]
    pub season_posters: Vec<(i64, String)>,
    /// Whether this came from TheTVDB, which asks to be credited beside it.
    #[serde(default)]
    pub tvdb: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Person {
    pub name: String,
    /// The character played.
    pub role: String,
    pub photo: Option<String>,
    /// TMDB's number for them, where the cast came from TMDB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
}

/// Someone in a cast, and what else they have been in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PersonPage {
    pub name: String,
    pub biography: String,
    /// Dates as `1979-03-14`.
    pub born: Option<String>,
    pub died: Option<String>,
    /// Now, or when they died.
    pub age: Option<i64>,
    pub birthplace: String,
    pub photo: Option<String>,
    /// Films and shows in this library that they are in.
    pub here: Vec<Item>,
    /// Their best known other work.
    pub elsewhere: Vec<Work>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Work {
    pub title: String,
    pub year: Option<i64>,
    pub role: String,
    pub poster: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetailsEdit {
    pub title: String,
    pub year: Option<i64>,
    pub overview: String,
}

/// Someone with an account, as the administrator sees them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Member {
    pub id: i64,
    pub username: String,
    pub is_admin: bool,
    /// The libraries they may see; the administrator sees all.
    pub library_ids: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewMember {
    pub username: String,
    pub password: String,
    pub library_ids: Vec<i64>,
}

/// What is not given stays as it was.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MemberEdit {
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub library_ids: Option<Vec<i64>>,
    /// One library to allow or take away, leaving the others alone.
    #[serde(default)]
    pub library: Option<(i64, bool)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PasswordChange {
    pub current: String,
    pub new: String,
}

/// A device someone is signed in on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// Seconds since 1970 when it was last used, or 0 where unknown.
    pub seen: i64,
    /// The one asking.
    pub current: bool,
}

/// Several things marked watched or unwatched together.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Marks {
    /// Films and episodes.
    pub items: Vec<i64>,
    /// Whole shows: every episode this viewer is shown.
    pub shows: Vec<ShowName>,
    pub watched: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ShowName {
    pub library: i64,
    pub series: String,
}

/// One viewer's own choices, kept by the server.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Preferences {
    /// Leave anime filler episodes out of what this viewer is shown.
    pub hide_filler: bool,
    /// What happens at an intro or recap.
    #[serde(default)]
    pub skip_intro: Skip,
    /// What happens at the credits.
    #[serde(default)]
    pub skip_credits: Skip,
    /// Ratings not to show: IMDb's, Rotten Tomatoes' and any other.
    #[serde(default)]
    pub hide_imdb: bool,
    #[serde(default)]
    pub hide_tomatoes: bool,
    #[serde(default)]
    pub hide_other_ratings: bool,
}

impl Segment {
    /// Whether nothing of substance follows it.
    pub fn runs_to_the_end(&self, duration_ms: i64) -> bool {
        duration_ms > 0 && self.end_ms >= duration_ms - 5_000
    }
}

impl Preferences {
    pub fn skips(&self, kind: SegmentKind) -> Skip {
        match kind {
            SegmentKind::Credits => self.skip_credits,
            SegmentKind::Intro | SegmentKind::Recap => self.skip_intro,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Skip {
    Never,
    /// A button to press.
    #[default]
    Ask,
    Automatic,
}

/// What is in a film or episode's file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FileInfo {
    pub duration_ms: i64,
    pub size: i64,
    /// Such as `1080p HEVC HDR`.
    pub video: String,
    pub audio: Vec<Track>,
    pub subtitles: Vec<Track>,
}

/// A search result offered as a match.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Match {
    pub id: i64,
    pub title: String,
    pub year: Option<i64>,
    pub overview: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchChoice {
    pub id: i64,
}

/// Which TMDB keys the server has. The keys themselves are never sent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyStatus {
    pub built_in: bool,
    pub own: bool,
    /// Whether there is an OMDb key, for Rotten Tomatoes.
    #[serde(default)]
    pub omdb: bool,
    /// Whether shows TMDB lacks can be looked for on TheTVDB, and with whose key.
    #[serde(default)]
    pub tvdb: bool,
    #[serde(default)]
    pub tvdb_own: bool,
    /// Why the last fetch stopped short.
    pub problem: Option<String>,
    /// Films and shows that have a poster, out of all that could.
    pub with_posters: i64,
    pub total: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OwnKey {
    /// Empty removes it.
    pub key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TvdbKey {
    /// Empty removes it.
    pub key: String,
    /// Only some keys need one.
    #[serde(default)]
    pub pin: String,
}

/// Signing in to a Shoko server. Only the key Shoko returns is kept.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShokoLink {
    pub url: String,
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShokoGroups {
    /// One show per Shoko group, rather than per series.
    pub groups: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShokoStatus {
    pub linked: bool,
    pub url: String,
    pub groups: bool,
    /// Why the last sync failed.
    pub error: Option<String>,
    /// Items Shoko recognised, out of all in the library.
    pub matched: i64,
    pub total: i64,
}

/// Films that belong together, such as one film series.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Collection {
    pub name: String,
    pub poster: Option<String>,
    pub films: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeriesCount {
    pub library_id: i64,
    pub series: String,
    pub total: i64,
    pub unwatched: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub total: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Progress {
    pub position_ms: i64,
    pub watched: bool,
    /// The length of the whole thing, where the player knows it.
    #[serde(default)]
    pub duration_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanReport {
    pub added: usize,
    pub moved: usize,
    pub replaced: usize,
    pub unchanged: usize,
    pub missing: usize,
    pub errors: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayRequest {
    /// Where the viewer will start, in milliseconds.
    pub start_ms: i64,
    /// Convert even if the sound would play: the file failed to open as it is.
    pub convert: bool,
    /// Convert the picture too: even the repackaged file would not play.
    #[serde(default)]
    pub transcode: bool,
    /// The picture formats this device decodes, such as `hevc-10`.
    #[serde(default)]
    pub plays: Option<Vec<String>>,
}

/// One audio or subtitle track of a file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Track {
    /// Its place among the tracks of its kind.
    pub number: usize,
    pub language: String,
    pub title: String,
    pub default: bool,
    /// Only signs and foreign speech.
    pub forced: bool,
    /// Subtitles with their own fonts and placing (ASS).
    #[serde(default)]
    pub styled: bool,
}

/// A track described in a way that carries from one episode to the next.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackName {
    /// `off` for no subtitles.
    pub language: String,
    pub title: String,
    /// Tells apart tracks that are otherwise alike.
    #[serde(default)]
    pub number: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackChoice {
    pub audio: Option<TrackName>,
    pub subtitle: Option<TrackName>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayInfo {
    /// In words, what the server is doing to the file, shown under the player.
    #[serde(default)]
    pub how: String,
    /// Path relative to the server root.
    pub url: String,
    /// An HLS playlist made for this viewer, to be closed afterwards.
    pub converted: Option<String>,
    /// Where the start of the stream sits within the film.
    pub offset_ms: i64,
    /// Length of the whole film; 0 if unknown.
    pub duration_ms: i64,
    /// Parts that may be skipped.
    #[serde(default)]
    pub segments: Vec<Segment>,
    pub audio: Vec<Track>,
    /// Text subtitles only; picture subtitles cannot be shown yet.
    pub subtitles: Vec<Track>,
    pub audio_track: usize,
    pub subtitle_track: Option<usize>,
    /// A subtitle track's number goes on the end.
    pub subtitle_url: String,
    /// Fonts inside the file, for styled subtitles: `subtitle_url/fonts/{n}`.
    #[serde(default)]
    pub fonts: Vec<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamTicket {
    /// Path relative to the server root.
    pub url: String,
}

/// Someone playing something now, or just before.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Watching {
    pub who: String,
    pub device: String,
    pub title: String,
    pub show: Option<String>,
    /// What the server is doing to the file, and why.
    pub how: String,
    pub position_ms: i64,
    pub duration_ms: i64,
    /// Since the device was last heard from.
    pub idle_seconds: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LibrarySize {
    pub name: String,
    pub items: i64,
    pub bytes: i64,
    /// Being scanned or having its details fetched.
    pub busy: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Backup {
    pub name: String,
    pub bytes: i64,
    pub age_seconds: i64,
    /// Made by the daily run.
    pub automatic: bool,
}

/// The server, for its administrator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dashboard {
    pub version: String,
    pub uptime_seconds: i64,
    pub now_playing: Vec<Watching>,
    pub libraries: Vec<LibrarySize>,
    /// Episodes listened to for intros, out of how many there are.
    pub listened: i64,
    pub to_listen: i64,
    /// Why the last metadata fetch stopped short.
    pub problem: Option<String>,
    pub backups: Vec<Backup>,
    /// A copy is waiting to be restored at the next start.
    pub restore_waiting: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImportSource {
    #[default]
    Plex,
    Jellyfin,
}

/// Where to read watch history from. The address and token are not kept.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImportRequest {
    pub source: ImportSource,
    pub url: String,
    /// A Plex token, or a Jellyfin API key.
    pub token: String,
    /// Jellyfin only: whose history.
    #[serde(default)]
    pub user: String,
    /// The Fenrir account that receives it.
    pub into: i64,
    /// Without this nothing changes; the report says what would.
    #[serde(default)]
    pub apply: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ImportReport {
    /// Titles the other server says were played.
    pub found: i64,
    /// To be, or now, marked watched.
    pub watched: i64,
    /// To be, or now, given a place to resume from.
    pub positions: i64,
    /// Already as new or newer here.
    pub unchanged: i64,
    pub unmatched: i64,
    /// Some of those without a match here.
    pub missing: Vec<String>,
    pub applied: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: i64,
    pub name: String,
    pub count: i64,
}

/// A new playlist, or a change to one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlaylistEdit {
    #[serde(default)]
    pub name: Option<String>,
    /// What a new one starts with.
    #[serde(default)]
    pub add: Option<Marks>,
    /// An item to take out.
    #[serde(default)]
    pub remove: Option<i64>,
    /// An item to move one place earlier.
    #[serde(default)]
    pub raise: Option<i64>,
}

/// The posters a film or show could have.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PosterChoices {
    pub options: Vec<String>,
    /// Whether one has been picked by hand.
    pub chosen: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PosterChoice {
    pub name: String,
}
