//! Browsing UI shared by the web and desktop builds. Playback here uses the
//! WebView's `<video>`; native engines are not implemented yet (ADR 0001).

mod api;
mod brand;
mod page;
mod session;
mod settings;

use api::Api;
use dioxus::prelude::*;
use fenrir_client::focus::{self, Direction, Rect};
use fenrir_domain::api::*;
use std::collections::BTreeMap;
use std::rc::Rc;

/// Focusable tiles in display order, keyed by position.
type Tiles = Signal<BTreeMap<usize, Rc<MountedData>>>;

/// The show being browsed: its library and name.
type Show = Option<(i64, String)>;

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

fn main() {
    dioxus::launch(app);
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
    let last_focus = use_signal(|| 0usize);
    let view = use_signal(|| View::All);
    let show = use_signal(|| None::<(i64, String)>);
    // The film or episode whose page is open.
    let opened = use_signal(|| None::<Item>);

    rsx! {
        style { {include_str!("../assets/app.css")} }
        match (session(), playing()) {
            (None, _) => rsx! { SignIn { session } },
            (Some((api, _)), Some(item)) => rsx! { Player { api, item, on_back: move |_| playing.set(None) } },
            (Some((api, who)), None) => rsx! { Home { api, is_admin: who.is_admin, session, playing, last_focus, view, show, opened } },
        }
    }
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
            p { if needs_setup { "Create the administrator account." } else { "Sign in to your server." } }
            form { onsubmit: submit,
                if cfg!(not(target_arch = "wasm32")) {
                    label { "Server" input { value: "{server}", onchange: move |e| server.set(e.value()) } }
                }
                label { "Username" input { value: "{username}", autocomplete: "username", oninput: move |e| username.set(e.value()) } }
                label { "Password" input { r#type: "password", value: "{password}", oninput: move |e| password.set(e.value()) } }
                button { r#type: "submit", if needs_setup { "Create account" } else { "Sign in" } }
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
    playing: Signal<Option<Item>>,
    last_focus: Signal<usize>,
    view: Signal<View>,
    show: Signal<Show>,
    opened: Signal<Option<Item>>,
) -> Element {
    let api_signal = use_signal(|| api);
    let mut sort = use_signal(|| session::load_choice("sort").unwrap_or_else(|| "title".into()));
    let mut unwatched = use_signal(|| session::load_choice("unwatched").as_deref() == Some("true"));
    let mut libraries = use_resource(move || async move { api_signal().libraries().await });
    // The view travels with its items, so one library's are never shown as another's.
    let mut items = use_resource(move || {
        let shown = (view(), sort(), unwatched(), show());
        async move {
            let library = match (&shown.3, shown.0) {
                (Some((id, _)), _) => Some(*id),
                (None, View::Library(id)) => Some(id),
                _ => None,
            };
            let name = shown.3.as_ref().map(|(_, name)| name.as_str());
            let found = api_signal().items(library, &shown.1, shown.2, name).await;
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
            if scanning {
                libraries.restart();
            }
            // Posters appear as they arrive, not only once everything is done.
            if scanning || was_scanning {
                items.restart();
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
    let hidden: Vec<i64> = all.iter().filter(|l| l.hidden).map(|l| l.id).collect();
    let current = view();
    let chosen = match current {
        View::Library(id) => all.iter().find(|l| l.id == id).cloned(),
        _ => None,
    };
    let in_view = move |library: i64| match current {
        View::Library(id) => id == library,
        _ => !hidden.contains(&library),
    };
    let mut open = move |next: View| {
        show.set(None);
        opened.set(None);
        last_focus.set(0);
        view.set(next);
    };
    let page_of = |v: View| if current == v { "page" } else { "false" };

    rsx! {
        main { class: "home",
            aside { class: "sidebar",
                h1 { brand::Wordmark {} }
                nav { "aria-label": "Libraries",
                    button { "aria-current": page_of(View::All), onclick: move |_| open(View::All), "Home" }
                    for library in all.iter().filter(|l| l.ready && !l.hidden).cloned() {
                        button {
                            key: "{library.id}",
                            "aria-current": page_of(View::Library(library.id)),
                            onclick: move |_| open(View::Library(library.id)),
                            "{library.name}"
                        }
                    }
                    button { class: "settings-link", "aria-current": page_of(View::Settings), onclick: move |_| open(View::Settings), "Settings" }
                }
                button {
                    class: "sign-out",
                    onclick: move |_| async move {
                        // Signing out locally must work even if the server is unreachable.
                        let _ = api_signal().logout().await;
                        sign_out();
                    },
                    "Sign out"
                }
            }
                section {
                    if current == View::Settings {
                        settings::Settings {
                            api: api_signal(),
                            is_admin,
                            libraries: all.clone(),
                            on_change: move |_| {
                                libraries.restart();
                                items.restart();
                                            },
                        }
                    } else if let Some(item) = opened() {
                        div {
                            onkeydown: move |e: KeyboardEvent| {
                                if matches!(e.key(), Key::Escape | Key::GoBack | Key::BrowserBack) {
                                    e.prevent_default();
                                    opened.set(None);
                                }
                            },
                            button { onclick: move |_| opened.set(None), "Back" }
                            {rsx! { page::Info {
                                key: "{item.id}",
                                api: api_signal(),
                                target: Target { item: Some(item.id), library: None, series: None },
                                item: Some(item.clone()),
                                is_admin,
                                playing,
                                on_change: move |_| items.restart(),
                            } }}
                        }
                    } else {
                        if let Some((library, name)) = show() {
                            button {
                                onclick: move |_| {
                                    last_focus.set(0);
                                    show.set(None);
                                },
                                "Back"
                            }
                            {rsx! { page::Info {
                                key: "{library}/{name}",
                                api: api_signal(),
                                target: Target { item: None, library: Some(library), series: Some(name) },
                                item: None,
                                is_admin,
                                playing,
                                on_change: move |_| items.restart(),
                            } }}
                        }
                        div { class: "row toolbar",
                            h2 {
                                match (show(), &chosen) {
                                    (Some(_), _) => "Episodes".to_string(),
                                    (None, Some(library)) => library.name.clone(),
                                    (None, None) => "Home".to_string(),
                                }
                            }
                            select {
                                "aria-label": "Sort by",
                                onchange: move |e| {
                                    session::save_choice("sort", &e.value());
                                    // No tile takes focus away from this control.
                                    last_focus.set(usize::MAX);
                                    sort.set(e.value());
                                },
                                for (value, label) in SORTS {
                                    option { value, selected: sort() == value, "{label}" }
                                }
                            }
                            label {
                                input {
                                    r#type: "checkbox",
                                    checked: unwatched(),
                                    onchange: move |e| {
                                        session::save_choice("unwatched", &e.checked().to_string());
                                        last_focus.set(usize::MAX);
                                        unwatched.set(e.checked());
                                    },
                                }
                                " Unwatched only"
                            }
                        }
                        match &*items.read() {
                            Some((shown, Ok(page))) if *shown == (current, sort(), unwatched(), show()) => {
                                let list: Vec<Item> = page.items.iter().filter(|i| in_view(i.library_id)).cloned().collect();
                                let no_folder = is_admin && !all.is_empty() && !all.iter().any(|l| l.ready);
                                rsx! {
                                    if no_folder {
                                        p { "Choose a folder for a library to get started." }
                                        button { onclick: move |_| open(View::Settings), "Open Settings" }
                                    } else if list.is_empty() && unwatched() {
                                        p { "Nothing unwatched here." }
                                    } else if list.is_empty() {
                                        p { "No media yet." }
                                    } else {
                                        Grid { api: api_signal(), items: list, playing, last_focus, show, opened }
                                    }
                                }
                            }
                            Some((shown, Err(e))) if shown.0 == current => rsx! { p { class: "error", "{e}" } },
                            _ => rsx! { p { "Loading…" } },
                        }
                    }
                }
        }
    }
}

#[component]
fn Grid(
    api: Api,
    items: Vec<Item>,
    playing: Signal<Option<Item>>,
    last_focus: Signal<usize>,
    show: Signal<Show>,
    opened: Signal<Option<Item>>,
) -> Element {
    let mut tiles: Tiles = use_signal(BTreeMap::new);

    // Arrow keys behave like a television remote.
    let onkeydown = move |event: KeyboardEvent| async move {
        let direction = match event.key() {
            Key::ArrowUp => Direction::Up,
            Key::ArrowDown => Direction::Down,
            Key::ArrowLeft => Direction::Left,
            Key::ArrowRight => Direction::Right,
            _ => return,
        };
        event.prevent_default();
        let mounted: Vec<(usize, Rc<MountedData>)> =
            tiles.peek().iter().map(|(k, v)| (*k, v.clone())).collect();
        let mut rects = Vec::new();
        for (_, tile) in &mounted {
            let Ok(r) = tile.get_client_rect().await else {
                return;
            };
            rects.push(Rect {
                x: r.origin.x,
                y: r.origin.y,
                width: r.size.width,
                height: r.size.height,
            });
        }
        let current = mounted
            .iter()
            .position(|(k, _)| k == &*last_focus.peek())
            .unwrap_or(0);
        if let Some(next) = focus::next(&rects, current, direction) {
            let _ = mounted[next].1.set_focus(true).await;
        }
    };

    // A show with several seasons has a heading before each.
    let seasons = show().is_some() && items.iter().any(|i| i.season != items[0].season);
    let headings: Vec<Option<String>> = items
        .iter()
        .enumerate()
        .map(|(at, item)| {
            let first = at == 0 || items[at - 1].season != item.season;
            (seasons && first).then(|| match (&item.season_title, item.season) {
                (Some(title), _) => title.clone(),
                (None, Some(0)) => "Specials".to_string(),
                (None, Some(number)) => format!("Season {number}"),
                (None, None) => "Other".to_string(),
            })
        })
        .collect();

    rsx! {
        div { class: if show().is_some() { "grid wide" } else { "grid" }, onkeydown,
            for (index, (item, heading)) in items.into_iter().zip(headings).enumerate() {
                // One keyed wrapper, which takes no part in the layout.
                div { key: "{item.id}", class: "contents",
                    if let Some(heading) = heading {
                        h3 { class: "season", "{heading}" }
                    }
                    div { class: "cell",
                        button {
                            class: "tile",
                            onmounted: move |event| async move {
                                tiles.write().insert(index, event.data());
                                // Returning to the grid restores the same tile.
                                if index == *last_focus.peek() {
                                    let _ = event.data().set_focus(true).await;
                                }
                            },
                            onfocus: move |_| last_focus.set(index),
                            onclick: {
                                let item = item.clone();
                                move |_| {
                                    last_focus.set(index);
                                    match item.series.clone() {
                                        Some(series) if item.episodes > 0 => {
                                            last_focus.set(0);
                                            show.set(Some((item.library_id, series)));
                                        }
                                        _ => opened.set(Some(item.clone())),
                                    }
                                }
                            },
                            if let Some(poster) = &item.poster {
                                img { src: api.artwork(poster), alt: "", loading: "lazy" }
                            }
                            span { class: "caption",
                                strong { {page::label(&item.title, item.season, item.episode)} }
                                if item.episodes > 0 {
                                    small { if item.episodes == 1 { "1 episode" } else { "{item.episodes} episodes" } }
                                } else if let Some(year) = item.year {
                                    small { "{year}" }
                                }
                                if item.episodes == 0 && !item.watched && item.position_ms > 0 {
                                    em { "In progress" }
                                }
                            }
                            // Top corner, as in Plex: episodes left to watch, or a tick.
                            if item.episodes > 0 && item.unwatched > 0 {
                                span { class: "badge", title: "Unwatched episodes", "{item.unwatched}" }
                            } else if item.episodes > 0 || item.watched {
                                span { class: "badge tick", role: "img", "aria-label": "Watched", "✓" }
                            }
                        }
                        if item.episodes == 0 {
                            button {
                                class: "quick",
                                "aria-label": "Play {item.title}",
                                onclick: {
                                    let item = item.clone();
                                    move |_| {
                                        last_focus.set(index);
                                        playing.set(Some(item.clone()));
                                    }
                                },
                                "▶"
                            }
                        }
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

#[component]
fn Player(api: Api, item: Item, on_back: EventHandler<()>) -> Element {
    let api = use_signal(|| api);
    let id = item.id;
    let start = item.position_ms;
    // Set when the file would not open as it is.
    let mut convert = use_signal(|| false);
    let source = use_resource(move || {
        let request = PlayRequest {
            start_ms: start,
            convert: convert(),
        };
        async move { api().play(id, &request).await }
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
        if let Some(conversion) = info().and_then(|i| i.converted) {
            document::eval("window.hlsPlayer?.destroy(); window.hlsPlayer = null;");
            let _ = api().stop(&conversion).await;
        }
        on_back.call(());
    };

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
            button { onclick: move |_| leave(), "Back" }
            span { "{item.title}" }
            match &*source.read() {
                None => rsx! { p { "Opening…" } },
                Some(Err(e)) => rsx! { p { class: "error", "{e}" } },
                Some(Ok(found)) => {
                    let found = found.clone();
                    let converted = found.converted.is_some();
                    let at = (start - found.offset_ms).max(0) as f64 / 1000.0;
                    let url = found.url.clone();
                    rsx! {
                        video {
                            key: "{found.url}",
                            id: "player",
                            src: if !converted { "{found.url}" },
                            controls: true,
                            autoplay: true,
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
                                if !converted && !convert() {
                                    convert.set(true);
                                } else {
                                    error.set("This device cannot play this file yet.".into());
                                }
                            },
                        }
                        if converted {
                            p { "Converting the sound as you watch; the timeline grows as it goes." }
                        }
                        p { class: "error", role: "alert", "{error}" }
                    }
                }
            }
        }
    }
}
