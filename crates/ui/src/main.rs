//! Browsing UI shared by the web and desktop builds. Playback here uses the
//! WebView's `<video>`; native engines are not implemented yet (ADR 0001).

mod accounts;
mod api;
mod brand;
mod credit;
mod dashboard;
mod grid;
mod icons;
mod page;
mod person;
mod player;
mod playlists;
mod scores;
mod seasons;
mod select;
mod session;
mod settings;
mod theme;

use api::Api;
use dioxus::prelude::*;
use fenrir_domain::api::*;
use grid::{Section, Shelves};
use icons::{Icon, Svg};
use page::{Action, Menu, Nav};
use player::Player;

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
    Dashboard,
    Playlists,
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
        person: use_signal(|| None),
        opened: use_signal(|| None::<Item>),
        show: use_signal(|| None::<(i64, String)>),
        season: use_signal(|| None),
        last_focus: use_signal(|| 0usize),
        trail: use_signal(Vec::new),
        pending: use_signal(|| None),
    };

    // What is being played through, when it is a playlist.
    let mut queue = use_signal(Vec::<Item>::new);
    use_context_provider(|| playlists::Queue(queue));
    let colours = theme::use_theme();
    use_context_provider(|| {
        seasons::Compact(Signal::new(
            session::load_choice("compact").as_deref() == Some("true"),
        ))
    });
    // Whether screens ease in or simply appear; kept on this device.
    let smooth = use_context_provider(|| {
        settings::Smooth(Signal::new(
            session::load_choice("smooth").as_deref() == Some("true"),
        ))
    });
    // Signing in brings the account's colours.
    use_effect(move || {
        if let Some((api, _)) = session() {
            spawn(theme::fetch(api, colours));
        }
    });

    rsx! {
        style { {include_str!("../assets/app.css")} }
        style { {theme::css(&(colours.current)())} }
        if (smooth.0)() {
            style { {include_str!("../assets/smooth.css")} }
        }
        match (session(), playing()) {
            (None, _) => rsx! { SignIn { session } },
            (Some((api, _)), Some(item)) => rsx! {
                // A player of its own for each thing played.
                for item in [item] {
                    Player {
                        key: "{item.id}",
                        api: api.clone(),
                        item,
                        on_back: move |_| {
                            queue.set(Vec::new());
                            playing.set(None);
                        },
                        on_next: move |next| playing.set(Some(next)),
                    }
                }
            },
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
    let one = |items| {
        vec![Section {
            title: None,
            season: None,
            art: None,
            items,
        }]
    };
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
                season: None,
                art: None,
                items: api.continue_watching().await?,
            }];
            for library in libraries.into_iter().filter(|l| l.ready && !l.hidden) {
                sections.push(Section {
                    items: api.newest(library.id, STRIP).await?,
                    title: Some(format!("Recently added in {}", library.name)),
                    season: None,
                    art: None,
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
                    season: item.season,
                    art: None,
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
    let mut person = nav.person;
    let mut last_focus = nav.last_focus;
    let mut trail = nav.trail;
    let mut sort = use_signal(|| session::load_choice("sort").unwrap_or_else(|| "title".into()));
    let mut unwatched = use_signal(|| session::load_choice("unwatched").as_deref() == Some("true"));
    let mut libraries = use_resource(move || async move { api_signal().libraries().await });
    let mut lists = use_resource(move || async move { api_signal().playlists().await });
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
        person.set(None);
        trail.write().clear();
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
        lists.restart();
    };
    let selection = select::Selection::provide();
    // Going somewhere else gives up what was picked.
    use_effect(move || {
        let _ = (view(), tab(), search(), nav.show.read(), nav.opened.read());
        let _ = nav.person.read();
        selection.end();
    });

    rsx! {
        main { class: "home",
            onkeydown: move |e: KeyboardEvent| {
                if e.key() == Key::Escape && *selection.on.peek() {
                    selection.end();
                }
            },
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
                        person.set(None);
                        show.set(None);
                        trail.write().clear();
                        // Results must not take the cursor out of the box.
                        last_focus.set(page::NO_TILE);
                        tab.set(Tab::All);
                        if matches!(view(), View::Settings | View::Dashboard | View::Playlists) {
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
                    // Only once there is one.
                    if matches!(&*lists.read(), Some(Ok(l)) if !l.is_empty()) {
                        button { "aria-current": page_of(View::Playlists), onclick: move |_| open(View::Playlists), Svg { icon: Icon::Folder } "Playlists" }
                    }
                    button { class: "settings-link", "aria-current": page_of(View::Settings), onclick: move |_| open(View::Settings), Svg { icon: Icon::Settings } "Settings" }
                }
                if is_admin {
                    button { class: "sign-out dashboard-link", "aria-current": page_of(View::Dashboard), onclick: move |_| open(View::Dashboard), Svg { icon: Icon::Gauge } "Dashboard" }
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
                if current == View::Playlists {
                    playlists::Playlists { api: api_signal(), playing: nav.playing, on_change: changed }
                } else if current == View::Dashboard {
                    dashboard::Dashboard { api: api_signal() }
                } else if current == View::Settings {
                    settings::Settings {
                        api: api_signal(),
                        is_admin,
                        libraries: all.clone(),
                        on_change: changed,
                    }
                } else if let Some((target, name)) = person() {
                    div {
                        onkeydown: move |e: KeyboardEvent| {
                            if matches!(e.key(), Key::Escape | Key::GoBack | Key::BrowserBack) {
                                e.prevent_default();
                                person.set(None);
                            }
                        },
                        button { class: "quiet back", onclick: move |_| person.set(None), Svg { icon: Icon::Back } "Back" }
                        {rsx! { div { key: "{name}",
                            person::Person { api: api_signal(), target, name: name.clone(), nav }
                        } }}
                    }
                } else if let Some(item) = opened() {
                    div {
                        onkeydown: move |e: KeyboardEvent| {
                            if matches!(e.key(), Key::Escape | Key::GoBack | Key::BrowserBack) {
                                e.prevent_default();
                                nav.leave_opened();
                            }
                        },
                        button { class: "quiet back", onclick: move |_| nav.leave_opened(), Svg { icon: Icon::Back } "Back" }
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
                            onclick: move |_| nav.leave_show(),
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
                            if tab() != Tab::Collections {
                                button {
                                    class: "quiet",
                                    "aria-pressed": "{selection.on}",
                                    onclick: move |_| {
                                        if *selection.on.peek() {
                                            selection.end();
                                        } else {
                                            let mut on = selection.on;
                                            on.set(true);
                                        }
                                    },
                                    "Select"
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
                                Listing::Posters(sections) if show().is_some() && sections.len() > 1 => rsx! {
                                    for (library, series) in show() {
                                        seasons::Seasons {
                                            key: "{library}/{series}",
                                            api: api_signal(),
                                            library,
                                            series,
                                            sections: sections.clone(),
                                            is_admin,
                                            nav,
                                            on_change: changed,
                                        }
                                    }
                                },
                                Listing::Posters(sections) => rsx! {
                                    Shelves { api: api_signal(), sections, strips: false, wide: show().is_some(), is_admin, nav, on_change: changed }
                                },
                            }
                        }
                        Some((shown, Err(e))) if shown.0 == current => rsx! { p { class: "error", "{e}" } },
                        _ => rsx! { p { "Loading…" } },
                    }
                    if (selection.on)() {
                        select::Bar { api: api_signal(), on_change: changed }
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
