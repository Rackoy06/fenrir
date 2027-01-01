//! Browsing UI shared by the web and desktop builds. Playback here uses the
//! WebView's `<video>`; native engines are not implemented yet (ADR 0001).

mod api;
mod brand;
mod grid;
mod icons;
mod page;
mod session;
mod settings;
mod theme;

use api::Api;
use dioxus::prelude::*;
use fenrir_domain::api::*;
use grid::{Section, Shelves};
use icons::{Icon, Svg};
use page::{Action, Menu, Nav};

/// The show being browsed: its library and name.
type Show = Option<(i64, String)>;

/// A movie library shows all its films, its collections, or one collection.
#[derive(Clone, PartialEq)]
enum Tab {
    All,
    Collections,
    Collection(String),
}

/// What the main area lists.
#[derive(Clone, PartialEq)]
enum Listing {
    /// A strip per library, after what is being watched.
    Home(Vec<Section>),
    Posters(Vec<Section>),
    Collections(Vec<Collection>),
}

/// How many of each library Home shows.
const STRIP: usize = 30;

const SORTS: [(&str, &str); 4] = [
    ("title", "Title A to Z"),
    ("title_desc", "Title Z to A"),
    ("added_desc", "Newest added"),
    ("added", "Oldest added"),
];

/// What the main area shows. Kept above the player so that Back returns here.
#[derive(Clone, Copy, PartialEq)]
enum View {
    All,
    Library(i64),
    Settings,
}

#[cfg(not(feature = "desktop"))]
fn main() {
    dioxus::launch(app);
}

#[cfg(feature = "desktop")]
fn main() {
    use dioxus::desktop::tao::window::Icon;
    use dioxus::desktop::{Config, WindowBuilder};
    // The single F: the whole name does not fit an icon.
    let icon = Icon::from_rgba(
        include_bytes!("../assets/window-icon.rgba").to_vec(),
        64,
        64,
    )
    .ok();
    let window = WindowBuilder::new()
        .with_title(fenrir_domain::PRODUCT_NAME)
        .with_window_icon(icon);
    dioxus::LaunchBuilder::desktop()
        .with_cfg(Config::new().with_window(window))
        .launch(app);
}

fn default_server() -> String {
    #[cfg(target_arch = "wasm32")]
    if let Some(origin) = web_sys::window().and_then(|w| w.location().origin().ok()) {
        return origin;
    }
    "http://127.0.0.1:8940".into()
}

fn app() -> Element {
    let session = use_signal(|| {
        session::load().map(|s| {
            let api = Api {
                server: default_server(),
                token: s.token.clone(),
            };
            (api, s)
        })
    });
    let mut playing = use_signal(|| None::<Item>);
    let view = use_signal(|| View::All);
    let tab = use_signal(|| Tab::All);
    let nav = Nav {
        playing,
        opened: use_signal(|| None::<Item>),
        show: use_signal(|| None::<(i64, String)>),
        last_focus: use_signal(|| 0usize),
        pending: use_signal(|| None),
    };

    let colours = theme::use_theme();
    // Signing in brings the account's colours.
    use_effect(move || {
        if let Some((api, _)) = session() {
            spawn(theme::fetch(api, colours));
        }
    });

    rsx! {
        style { {include_str!("../assets/app.css")} }
        style { {theme::css(&(colours.current)())} }
        match (session(), playing()) {
            (None, _) => rsx! { SignIn { session } },
            (Some((api, _)), Some(item)) => rsx! { Player { api, item, on_back: move |_| playing.set(None) } },
            (Some((api, who)), None) => rsx! { Home { api, is_admin: who.is_admin, session, view, tab, nav } },
        }
    }
}

/// What can be done to a whole library.
fn library_entries(library: &Library) -> Vec<(Action, &'static str)> {
    let mut entries = vec![(Action::Scan, "Check for new files")];
    if library.media != "other" {
        entries.push((Action::Refresh, "Update all details"));
    }
    entries
}

/// Everything the main area needs for the current view.
async fn listing(
    api: Api,
    view: View,
    tab: Tab,
    sort: String,
    unwatched: bool,
    show: Show,
    libraries: Vec<Library>,
    search: String,
) -> Result<Listing, String> {
    let one = |items| vec![Section { title: None, items }];
    if let Some((library, name)) = show {
        let found = api
            .items(Some(library), &sort, unwatched, Some(&name))
            .await?;
        return Ok(Listing::Posters(by_season(found.items)));
    }
    if !search.is_empty() {
        return Ok(Listing::Posters(one(api.search(&search).await?)));
    }
    match view {
        View::Library(library) => Ok(match tab {
            Tab::Collections => Listing::Collections(api.collections(library).await?),
            Tab::Collection(name) => {
                Listing::Posters(one(api.collection(library, &name).await?.items))
            }
            Tab::All => Listing::Posters(one(api
                .items(Some(library), &sort, unwatched, None)
                .await?
                .items)),
        }),
        _ => {
            let mut sections = vec![Section {
                title: Some(grid::CONTINUING.into()),
                items: api.continue_watching().await?,
            }];
            for library in libraries.into_iter().filter(|l| l.ready && !l.hidden) {
                sections.push(Section {
                    items: api.newest(library.id, STRIP).await?,
                    title: Some(library.name),
                });
            }
            sections.retain(|s| !s.items.is_empty());
            Ok(Listing::Home(sections))
        }
    }
}

/// A show with several seasons has a heading before each.
fn by_season(items: Vec<Item>) -> Vec<Section> {
    let several = items.iter().any(|i| i.season != items[0].season);
    let mut sections: Vec<(Option<i64>, Section)> = Vec::new();
    for item in items {
        if several
            && sections
                .last()
                .is_none_or(|(season, _)| *season != item.season)
            || sections.is_empty()
        {
            let title = several.then(|| match (&item.season_title, item.season) {
                (Some(title), _) => title.clone(),
                (None, Some(0)) => "Specials".to_string(),
                (None, Some(number)) => format!("Season {number}"),
                (None, None) => "Other".to_string(),
            });
            sections.push((
                item.season,
                Section {
                    title,
                    items: Vec::new(),
                },
            ));
        }
        if let Some((_, section)) = sections.last_mut() {
            section.items.push(item);
        }
    }
    sections.into_iter().map(|(_, section)| section).collect()
}

#[component]
fn SignIn(session: Signal<Option<(Api, Session)>>) -> Element {
    let mut server = use_signal(default_server);
    let mut username = use_signal(String::new);
    let mut password = use_signal(String::new);
    let mut error = use_signal(String::new);
    let status = use_resource(move || async move {
        Api {
            server: server(),
            token: String::new(),
        }
        .status()
        .await
    });
    let needs_setup = matches!(&*status.read(), Some(Ok(s)) if s.needs_setup);

    let submit = move |event: FormEvent| async move {
        event.prevent_default();
        let mut api = Api {
            server: server(),
            token: String::new(),
        };
        let result = if needs_setup {
            api.setup(&Credentials {
                username: username(),
                password: password(),
            })
            .await
        } else {
            api.login(&Credentials {
                username: username(),
                password: password(),
            })
            .await
        };
        match result {
            Ok(s) => {
                api.token = s.token.clone();
                session::save(Some(&s));
                session.set(Some((api, s)));
            }
            Err(message) => error.set(message),
        }
    };

    rsx! {
        main { class: "signin",
            h1 { brand::Wordmark { band: true } }
            p { if needs_setup { "Welcome. Create your account to get started." } else { "Sign in to continue." } }
            form { onsubmit: submit,
                if cfg!(not(target_arch = "wasm32")) {
                    label { "Server" input { value: "{server}", onchange: move |e| server.set(e.value()) } }
                }
                label { "Username" input { value: "{username}", autocomplete: "username", oninput: move |e| username.set(e.value()) } }
                label {
                    "Password"
                    input { r#type: "password", value: "{password}", autocomplete: if needs_setup { "new-password" } else { "current-password" }, oninput: move |e| password.set(e.value()) }
                    if needs_setup { small { "At least 10 characters." } }
                }
                button { r#type: "submit", class: "primary", if needs_setup { "Create account" } else { "Sign in" } }
            }
            p { class: "error", role: "alert", "{error}" }
        }
    }
}

#[component]
fn Home(
    api: Api,
    is_admin: bool,
    session: Signal<Option<(Api, Session)>>,
    view: Signal<View>,
    tab: Signal<Tab>,
    nav: Nav,
) -> Element {
    let api_signal = use_signal(|| api);
    let mut search = use_signal(String::new);
    let mut show = nav.show;
    let mut opened = nav.opened;
    let mut last_focus = nav.last_focus;
    let mut sort = use_signal(|| session::load_choice("sort").unwrap_or_else(|| "title".into()));
    let mut unwatched = use_signal(|| session::load_choice("unwatched").as_deref() == Some("true"));
    let mut libraries = use_resource(move || async move { api_signal().libraries().await });
    // The view travels with its items, so one library's are never shown as another's.
    let mut items = use_resource(move || {
        let shown = (view(), tab(), sort(), unwatched(), show(), search());
        let known = match &*libraries.read() {
            Some(Ok(list)) => Some(list.clone()),
            _ => None,
        };
        async move {
            // Home is built from the libraries, so it waits for them.
            let found = match known {
                Some(list) => {
                    let (view, tab, sort, unwatched, show, search) = shown.clone();
                    listing(api_signal(), view, tab, sort, unwatched, show, list, search)
                        .await
                        .map(Some)
                }
                None => Ok(None),
            };
            (shown, found)
        }
    });

    // While the server is scanning, look again every few seconds.
    use_future(move || async move {
        let mut was_scanning = false;
        loop {
            let wait = "await new Promise(r => setTimeout(r, 4000)); return true;";
            if document::eval(wait).await.is_err() {
                return;
            }
            let scanning =
                matches!(&*libraries.peek(), Some(Ok(l)) if l.iter().any(|l| l.scanning));
            // Each new list of libraries refreshes the posters too, so they
            // appear as they arrive; one more look once it is over.
            if scanning || was_scanning {
                libraries.restart();
            }
            was_scanning = scanning;
        }
    });

    let mut sign_out = move || {
        session::save(None);
        session.set(None);
    };
    // A remembered session may have expired or been revoked.
    use_effect(move || {
        if matches!(&*libraries.read(), Some(Err(e)) if e == "sign in required") {
            sign_out();
        }
    });

    let all: Vec<Library> = match &*libraries.read() {
        Some(Ok(list)) => list.clone(),
        _ => Vec::new(),
    };
    let current = view();
    let chosen = match current {
        View::Library(id) => all.iter().find(|l| l.id == id).cloned(),
        _ => None,
    };
    let films = chosen.as_ref().is_some_and(|l| l.media == "movies");
    let mut open = move |next: View| {
        search.set(String::new());
        show.set(None);
        opened.set(None);
        tab.set(Tab::All);
        last_focus.set(0);
        view.set(next);
    };
    let page_of = |v: View| if current == v { "page" } else { "false" };
    let mut problem = use_signal(|| None::<String>);
    let searching = !search().is_empty() && show().is_none();
    let changed = move |_| {
        libraries.restart();
        items.restart();
    };

    rsx! {
        main { class: "home",
            aside { class: "sidebar",
                // The name is the way home.
                h1 {
                    button { class: "logo", "aria-label": "Home", "aria-current": page_of(View::All), onclick: move |_| open(View::All), brand::Wordmark {} }
                }
                // Every library at once, from anywhere.
                input {
                    class: "search",
                    r#type: "search",
                    "aria-label": "Search",
                    placeholder: "Search",
                    value: "{search}",
                    oninput: move |e| {
                        opened.set(None);
                        show.set(None);
                        // Results must not take the cursor out of the box.
                        last_focus.set(page::NO_TILE);
                        tab.set(Tab::All);
                        if view() == View::Settings {
                            open(View::All);
                        }
                        search.set(e.value());
                    },
                }
                nav { "aria-label": "Libraries",
                    for library in all.iter().filter(|l| l.ready && !l.hidden).cloned() {
                        button {
                            key: "{library.id}",
                            "aria-current": page_of(View::Library(library.id)),
                            onclick: move |_| open(View::Library(library.id)),
                            Svg { icon: match library.media.as_str() {
                                "movies" => Icon::Films,
                                "tv" => Icon::Tv,
                                "anime" => Icon::Sparkle,
                                _ => Icon::Folder,
                            } }
                            "{library.name}"
                        }
                    }
                    button { class: "settings-link", "aria-current": page_of(View::Settings), onclick: move |_| open(View::Settings), Svg { icon: Icon::Settings } "Settings" }
                }
                button {
                    class: "sign-out",
                    onclick: move |_| async move {
                        // Signing out locally must work even if the server is unreachable.
                        let _ = api_signal().logout().await;
                        sign_out();
                    },
                    Svg { icon: Icon::SignOut }
                    "Sign out"
                }
            }
            section {
                if current == View::Settings {
                    settings::Settings {
                        api: api_signal(),
                        is_admin,
                        libraries: all.clone(),
                        on_change: changed,
                    }
                } else if let Some(item) = opened() {
                    div {
                        onkeydown: move |e: KeyboardEvent| {
                            if matches!(e.key(), Key::Escape | Key::GoBack | Key::BrowserBack) {
                                e.prevent_default();
                                opened.set(None);
                            }
                        },
                        button { class: "quiet back", onclick: move |_| opened.set(None), Svg { icon: Icon::Back } "Back" }
                        {rsx! { div { key: "{item.id}",
                            page::Info {
                                api: api_signal(),
                                target: Target { item: Some(item.id), library: None, series: None },
                                item: Some(item.clone()),
                                is_admin,
                                nav,
                                on_change: changed,
                            }
                            page::Similar {
                                api: api_signal(),
                                target: Target { item: Some(item.id), library: None, series: None },
                                nav,
                            }
                        } }}
                    }
                } else {
                    if let Some((library, name)) = show() {
                        button {
                            class: "quiet back",
                            onclick: move |_| {
                                last_focus.set(0);
                                show.set(None);
                            },
                            Svg { icon: Icon::Back }
                            "Back"
                        }
                        {rsx! { div { key: "{library}/{name}",
                            page::Info {
                                api: api_signal(),
                                target: Target { item: None, library: Some(library), series: Some(name.clone()) },
                                item: None,
                                is_admin,
                                nav,
                                on_change: changed,
                            }
                        } }}
                    }
                    if show().is_some() || current != View::All || searching {
                        div { class: "row toolbar",
                            h2 {
                                match (show(), &chosen) {
                                    _ if searching => "Search results".to_string(),
                                    (Some(_), _) => "Episodes".to_string(),
                                    (None, Some(library)) => library.name.clone(),
                                    (None, None) => String::new(),
                                }
                            }
                            if films && show().is_none() && !searching {
                                div { class: "tabs", role: "group", "aria-label": "Show",
                                    button {
                                        "aria-pressed": "{tab() == Tab::All}",
                                        onclick: move |_| {
                                            last_focus.set(page::NO_TILE);
                                            tab.set(Tab::All);
                                        },
                                        "All films"
                                    }
                                    button {
                                        "aria-pressed": "{tab() != Tab::All}",
                                        onclick: move |_| {
                                            last_focus.set(page::NO_TILE);
                                            tab.set(Tab::Collections);
                                        },
                                        "Collections"
                                    }
                                }
                            }
                            if tab() == Tab::All && !searching {
                                select {
                                    "aria-label": "Sort by",
                                    onchange: move |e| {
                                        session::save_choice("sort", &e.value());
                                        // No tile takes focus away from this control.
                                        last_focus.set(page::NO_TILE);
                                        sort.set(e.value());
                                    },
                                    for (value, label) in SORTS {
                                        option { value, selected: sort() == value, "{label}" }
                                    }
                                }
                                label { class: "switch",
                                    input {
                                        r#type: "checkbox",
                                        checked: unwatched(),
                                        onchange: move |e| {
                                            session::save_choice("unwatched", &e.checked().to_string());
                                            last_focus.set(page::NO_TILE);
                                            unwatched.set(e.checked());
                                        },
                                    }
                                    "Unwatched only"
                                }
                            }
                            // Everything in this library at once.
                            if let (true, None, Some(library)) = (is_admin && !searching, show(), &chosen) {
                                Menu {
                                    key: "{library.id}",
                                    label: "Library options",
                                    entries: library_entries(library),
                                    on_pick: {
                                        let id = library.id;
                                        move |action| {
                                            let api = api_signal();
                                            spawn(async move {
                                                let done = match action {
                                                    Action::Scan => api.scan(id).await.map(|_| ()),
                                                    _ => api.refresh_library(id).await,
                                                };
                                                problem.set(done.err());
                                                libraries.restart();
                                                items.restart();
                                            });
                                        }
                                    },
                                }
                            }
                        }
                        if chosen.as_ref().is_some_and(|l| l.scanning) {
                            p { class: "hint", role: "status", "Working… posters appear as they arrive." }
                        }
                        if let Some(problem) = problem() {
                            p { class: "error", role: "alert", "{problem}" }
                        }
                    }
                    if let Tab::Collection(name) = tab() {
                        h3 { "{name}" }
                    }
                    match &*items.read() {
                        Some((shown, Ok(Some(found)))) if *shown == (current, tab(), sort(), unwatched(), show(), search()) => {
                            let no_folder = is_admin && !all.is_empty() && !all.iter().any(|l| l.ready);
                            match found.clone() {
                                _ if no_folder => rsx! {
                                    p { class: "hint", "Tell Fenrir where your films and shows are to get started." }
                                    button { class: "primary", onclick: move |_| open(View::Settings), "Choose your folders" }
                                },
                                Listing::Collections(list) if list.is_empty() => rsx! {
                                    p { class: "hint", "No collections yet. One appears when you have two films from the same series." }
                                },
                                Listing::Collections(list) => rsx! {
                                    div { class: "grid",
                                        for collection in list {
                                            div { key: "{collection.name}", class: "cell",
                                                button {
                                                    class: "card",
                                                    onclick: {
                                                        let name = collection.name.clone();
                                                        move |_| {
                                                            last_focus.set(0);
                                                            tab.set(Tab::Collection(name.clone()));
                                                        }
                                                    },
                                                    span { class: "poster",
                                                        if let Some(poster) = &collection.poster {
                                                            img { src: api_signal().artwork(poster), alt: "", loading: "lazy" }
                                                        } else {
                                                            span { class: "stand-in", "{collection.name}" }
                                                        }
                                                    }
                                                    span { class: "caption",
                                                        strong { "{collection.name}" }
                                                        small { "{collection.films} films" }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                },
                                Listing::Posters(sections) if sections.iter().all(|s| s.items.is_empty()) => rsx! {
                                    p { class: "hint", if searching { "Nothing by that name." } else if unwatched() { "You have watched everything here." } else { "Nothing here yet." } }
                                },
                                Listing::Home(sections) if sections.is_empty() => rsx! { p { class: "hint", "Nothing here yet." } },
                                Listing::Home(sections) => rsx! {
                                    Shelves { api: api_signal(), sections, strips: true, wide: false, is_admin, nav, on_change: changed }
                                },
                                Listing::Posters(sections) => rsx! {
                                    Shelves { api: api_signal(), sections, strips: false, wide: show().is_some(), is_admin, nav, on_change: changed }
                                },
                            }
                        }
                        Some((shown, Err(e))) if shown.0 == current => rsx! { p { class: "error", "{e}" } },
                        _ => rsx! { p { "Loading…" } },
                    }
                    if let Some((library, name)) = show() {
                        {rsx! { div { key: "{library}/{name}",
                            page::Similar {
                                api: api_signal(),
                                target: Target { item: None, library: Some(library), series: Some(name) },
                                nav,
                            }
                        } }}
                    }
                }
            }
        }
    }
}

/// Points the video at a converted (HLS) stream, starting `at` seconds in.
fn attach(url: &str, at: f64) {
    // The desktop client has no page to load the library from.
    #[cfg(not(target_arch = "wasm32"))]
    document::eval(include_str!("../web/hls.light.min.js"));
    let script = format!(
        "const v = document.getElementById('player'), url = {url:?};
         window.hlsPlayer?.destroy();
         window.hlsPlayer = null;
         // Safari plays HLS itself; other engines need the library.
         if (!/Apple/.test(navigator.vendor) && window.Hls?.isSupported()) {{
             const hls = new Hls({{ startPosition: {at} }});
             hls.on(Hls.Events.ERROR, (_, e) => {{ if (e.fatal) v.dispatchEvent(new Event('error')); }});
             hls.loadSource(url);
             hls.attachMedia(v);
             window.hlsPlayer = hls;
             v.play().catch(() => {{}});
         }} else {{
             v.src = url;
         }}"
    );
    document::eval(&script);
}

/// Asks the device which picture formats it decodes.
const DECODES: &str = r#"
const player = document.createElement('video');
const plays = (codec) => {
    const type = `video/mp4; codecs="${codec}"`;
    return !!(window.MediaSource?.isTypeSupported(type) || player.canPlayType(type));
};
return Object.entries({
    'h264': 'avc1.640028', 'h264-10': 'avc1.6E0028',
    'hevc': 'hvc1.1.6.L120.90', 'hevc-10': 'hvc1.2.4.L120.90',
    'vp9': 'vp09.00.40.08', 'av1': 'av01.0.08M.08',
}).filter(([, codec]) => plays(codec)).map(([name]) => name);
"#;

/// A track in words: its language, and its name if it has one.
fn track_label(track: &Track) -> String {
    let language = match track.language.as_str() {
        "eng" | "en" => "English",
        "jpn" | "ja" => "Japanese",
        "spa" | "es" => "Spanish",
        "fre" | "fra" | "fr" => "French",
        "ger" | "deu" | "de" => "German",
        "ita" | "it" => "Italian",
        "por" | "pt" => "Portuguese",
        "kor" | "ko" => "Korean",
        "chi" | "zho" | "zh" => "Chinese",
        "rus" | "ru" => "Russian",
        "" | "und" => "",
        other => other,
    };
    let mut label = match (language, track.title.as_str()) {
        ("", "") => format!("Track {}", track.number + 1),
        ("", title) => title.to_string(),
        (language, "") => language.to_string(),
        (language, title) => format!("{language} - {title}"),
    };
    if track.forced {
        label.push_str(" (forced)");
    }
    label
}

#[component]
fn Player(api: Api, item: Item, on_back: EventHandler<()>) -> Element {
    let api = use_signal(|| api);
    let id = item.id;
    // Moves when the sound is changed part-way through.
    let mut start = use_signal(|| item.position_ms);
    let mut round = use_signal(|| 0u32);
    // Set when even the repackaged file would not play.
    let mut transcode = use_signal(|| false);
    // Subtitles picked since the player opened; `Some(None)` is "off".
    let mut picked = use_signal(|| None::<Option<usize>>);
    // Set when the file would not open as it is.
    let mut convert = use_signal(|| false);
    let source = use_resource(move || {
        // A new round asks again, with the sound just picked.
        let _ = round();
        let (start_ms, convert, transcode) = (start(), convert(), transcode());
        async move {
            let plays = document::eval(DECODES).join::<Vec<String>>().await.ok();
            let request = PlayRequest {
                start_ms,
                convert,
                transcode,
                plays,
            };
            api().play(id, &request).await
        }
    });
    let mut error = use_signal(String::new);
    let info = move || match &*source.peek() {
        Some(Ok(info)) => Some(info.clone()),
        _ => None,
    };

    let save = move || async move {
        let Some(info) = info() else { return };
        let script = "const v = document.getElementById('player'); return v ? [v.currentTime, v.duration || 0] : [0, 0];";
        let Ok([position, duration]) = document::eval(script).join::<[f64; 2]>().await else {
            return;
        };
        if position <= 0.0 {
            return;
        }
        // A converted stream starts part-way in and is still growing.
        let offset = info.offset_ms as f64 / 1000.0;
        let position = position + offset;
        let total = if info.duration_ms > 0 {
            info.duration_ms as f64 / 1000.0
        } else {
            duration + offset
        };
        let watched = total > 0.0 && position / total >= 0.9;
        let position_ms = if watched {
            0
        } else {
            (position * 1000.0) as i64
        };
        let _ = api()
            .save_progress(
                id,
                &Progress {
                    position_ms,
                    watched,
                },
            )
            .await;
    };
    let leave = move || async move {
        save().await;
        document::eval("window.fenrirStyled?.stop();");
        if let Some(conversion) = info().and_then(|i| i.converted) {
            document::eval(
                "window.fenrirStyled?.stop(); window.hlsPlayer?.destroy(); window.hlsPlayer = null;",
            );
            let _ = api().stop(&conversion).await;
        }
        on_back.call(());
    };

    let change_audio = move |number: usize| async move {
        let Some(found) = info() else { return };
        let Some(track) = found.audio.iter().find(|t| t.number == number) else {
            return;
        };
        let choice = TrackChoice {
            audio: Some(TrackName {
                language: track.language.clone(),
                title: track.title.clone(),
                number: track.number,
            }),
            subtitle: None,
        };
        let script = "const v = document.getElementById('player'); return v ? v.currentTime : 0;";
        let at = document::eval(script).join::<f64>().await.unwrap_or(0.0);
        if api().choose_tracks(id, &choice).await.is_err() {
            error.set("The choice could not be saved.".into());
            return;
        }
        if at > 0.0 {
            start.set((at * 1000.0) as i64 + found.offset_ms);
        }
        if let Some(conversion) = found.converted {
            document::eval(
                "window.fenrirStyled?.stop(); window.hlsPlayer?.destroy(); window.hlsPlayer = null;",
            );
            let _ = api().stop(&conversion).await;
        }
        *round.write() += 1;
    };
    let change_subtitles = move |number: Option<usize>| async move {
        let Some(found) = info() else { return };
        document::eval("window.fenrirStyled?.stop();");
        picked.set(Some(number));
        let track = found.subtitles.iter().find(|t| Some(t.number) == number);
        let choice = TrackChoice {
            audio: None,
            subtitle: Some(track.map_or_else(
                || TrackName {
                    language: "off".into(),
                    ..TrackName::default()
                },
                |t| TrackName {
                    language: t.language.clone(),
                    title: t.title.clone(),
                    number: t.number,
                },
            )),
        };
        if api().choose_tracks(id, &choice).await.is_err() {
            error.set("The choice could not be saved.".into());
        }
    };
    let found = match &*source.read() {
        Some(Ok(info)) => Some(info.clone()),
        _ => None,
    };
    let subtitle = picked().unwrap_or_else(|| found.as_ref().and_then(|f| f.subtitle_track));
    // Styled subtitles are drawn over the video, so the page, not the video, has
    // to be what goes full screen. The desktop client shows them as plain text.
    let styled = cfg!(target_arch = "wasm32")
        && found.as_ref().is_some_and(|f| {
            f.subtitles
                .iter()
                .any(|t| t.styled && Some(t.number) == subtitle)
        });

    rsx! {
        main {
            class: "player",
            tabindex: "0",
            onkeydown: move |e: KeyboardEvent| async move {
                if matches!(e.key(), Key::Escape | Key::GoBack | Key::BrowserBack) {
                    e.prevent_default();
                    leave().await;
                }
            },
            header {
                button { class: "quiet", onclick: move |_| leave(), Svg { icon: Icon::Back } "Back" }
                strong { "{item.title}" }
                if styled {
                    button {
                        class: "quiet",
                        onclick: move |_| { document::eval("document.querySelector('.stage')?.requestFullscreen?.();"); },
                        "Full screen"
                    }
                }
                if let Some(found) = &found {
                    // Keys pressed in a list must not also leave the player.
                    div { class: "tracks", onkeydown: move |e: KeyboardEvent| e.stop_propagation(),
                        if found.audio.len() > 1 {
                            label {
                                "Audio"
                                select {
                                    onchange: move |e| async move {
                                        if let Ok(number) = e.value().parse() {
                                            change_audio(number).await;
                                        }
                                    },
                                    for track in found.audio.clone() {
                                        option { value: "{track.number}", selected: track.number == found.audio_track, {track_label(&track)} }
                                    }
                                }
                            }
                        }
                        if !found.subtitles.is_empty() {
                            label {
                                "Subtitles"
                                select {
                                    onchange: move |e| async move {
                                        change_subtitles(e.value().parse().ok()).await;
                                    },
                                    option { value: "off", selected: subtitle.is_none(), "Off" }
                                    for track in found.subtitles.clone() {
                                        option { value: "{track.number}", selected: Some(track.number) == subtitle, {track_label(&track)} }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            match &*source.read() {
                None => rsx! { p { "Opening…" } },
                Some(Err(e)) => rsx! { p { class: "error", "{e}" } },
                Some(Ok(found)) => {
                    let found = found.clone();
                    let converted = found.converted.is_some();
                    let offset_ms = found.offset_ms;
                    let at = (start() - found.offset_ms).max(0) as f64 / 1000.0;
                    let captions = subtitle.map(|number| {
                        format!("{}/{number}?offset={}", found.subtitle_url, found.offset_ms)
                    });
                    let fonts: Vec<String> = found
                        .fonts
                        .iter()
                        .map(|n| format!("{}/fonts/{n}", found.subtitle_url))
                        .collect();
                    let draw = captions.as_ref().filter(|_| styled).map(|url| {
                        format!(
                            "window.fenrirStyled?.start({:?}, {fonts:?}, {});",
                            format!("{url}&format=ass"),
                            found.offset_ms as f64 / 1000.0
                        )
                    });
                    let url = found.url.clone();
                    rsx! {
                        // Made afresh with each stream: the subtitle canvas is added
                        // inside it from outside Dioxus.
                        div { key: "{found.url}", class: "stage",
                            video {
                                key: "{found.url}",
                                id: "player",
                                src: if !converted { "{found.url}" },
                                controls: true,
                                autoplay: true,
                                // Subtitles come from the server, which the desktop client is not.
                                crossorigin: "anonymous",
                                "controlslist": if styled { "nofullscreen" },
                                // Keeps iPhone from forcing its own fullscreen player.
                                "playsinline": "true",
                                onmounted: move |e| {
                                    error.set(String::new());
                                    if converted {
                                        attach(&url, at);
                                    }
                                    async move { let _ = e.data().set_focus(true).await; }
                                },
                                onloadedmetadata: move |_| {
                                    if at > 0.0 {
                                        document::eval(&format!("document.getElementById('player').currentTime = {at};"));
                                    }
                                },
                                onpause: move |_| save(),
                                onended: move |_| save(),
                                onerror: move |_| {
                                    if transcode() {
                                        error.set("This device cannot play this file yet.".into());
                                        return;
                                    }
                                    // Try again, each time changing more of the file.
                                    spawn(async move {
                                        let script = "const v = document.getElementById('player'); return v ? v.currentTime : 0;";
                                        let at = document::eval(script).join::<f64>().await.unwrap_or(0.0);
                                        if at > 0.0 {
                                            start.set((at * 1000.0) as i64 + offset_ms);
                                        }
                                        if converted {
                                            transcode.set(true);
                                        } else {
                                            convert.set(true);
                                        }
                                    });
                                },
                                if let Some(src) = captions {
                                    track {
                                        key: "{src}",
                                        kind: "subtitles",
                                        label: "Subtitles",
                                        src: "{src}",
                                        default: true,
                                        onmounted: move |_| {
                                            document::eval(draw.as_deref().unwrap_or(
                                                "window.fenrirStyled?.stop(); for (const t of document.getElementById('player').textTracks) t.mode = 'showing';",
                                            ));
                                        },
                                    }
                                }
                            }
                        }
                        p { class: "hint",
                            "{found.how}"
                            if converted { " The time bar grows as you go." }
                        }
                        p { class: "error", role: "alert", "{error}" }
                    }
                }
            }
        }
    }
}
