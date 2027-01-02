//! What is shown about one film, show or episode, and the administrator's ways
//! of correcting it.

use crate::api::Api;
use crate::icons::{Icon, Svg};
use dioxus::prelude::*;
use fenrir_domain::api::*;

/// An episode's place, in words.
pub fn episode_label(season: i64, episode: i64) -> String {
    match season {
        0 => format!("Special {episode}"),
        _ => format!("Season {season}, Episode {episode}"),
    }
}

/// What can be picked from a "⋮" menu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    Watched,
    Unwatched,
    Edit,
    Refresh,
    Match,
    /// Look for new files in a library.
    Scan,
}

/// Where the viewer is, shared by everything that can take them elsewhere.
#[derive(Clone, Copy, PartialEq)]
pub struct Nav {
    pub playing: Signal<Option<Item>>,
    /// The film or episode whose page is open.
    pub opened: Signal<Option<Item>>,
    /// The show being browsed: its library and name.
    pub show: Signal<Option<(i64, String)>>,
    /// The season opened in a show's compact view.
    pub season: Signal<Option<Option<i64>>>,
    /// The tile to focus on returning to a grid.
    pub last_focus: Signal<usize>,
    /// Chosen from a tile's menu, for the page to carry out.
    pub pending: Signal<Option<Action>>,
}

/// No tile: the page's Play button takes the focus instead.
pub const NO_TILE: usize = usize::MAX;

impl Nav {
    /// Goes to the page of a film, episode or show.
    pub fn open(mut self, item: Item) {
        match item.series.clone() {
            Some(series) if item.episodes > 0 => {
                self.last_focus.set(NO_TILE);
                self.opened.set(None);
                self.season.set(None);
                self.show.set(Some((item.library_id, series)));
            }
            _ => self.opened.set(Some(item)),
        }
    }

    pub fn open_for(mut self, item: Item, action: Action) {
        self.pending.set(Some(action));
        self.open(item);
    }
}

/// Puts the open menu beside its button, above everything and on the screen.
/// Posters and strips would otherwise cut it off.
const PLACE_MENU: &str = r#"
const button = document.querySelector('.dots[aria-expanded="true"]');
const menu = document.querySelector('.entries');
if (button && menu) {
    document.querySelector('.backdrop')?.showPopover?.();
    menu.showPopover?.();
    const at = button.getBoundingClientRect(), gap = 8;
    const left = Math.min(at.right - menu.offsetWidth, innerWidth - menu.offsetWidth - gap);
    let top = at.bottom + 4;
    if (top + menu.offsetHeight > innerHeight - gap) top = at.top - menu.offsetHeight - 4;
    menu.style.left = `${Math.max(gap, left)}px`;
    menu.style.top = `${Math.max(gap, top)}px`;
}
"#;

/// A "⋮" button and what is under it.
#[component]
pub fn Menu(
    label: String,
    entries: Vec<(Action, &'static str)>,
    on_pick: EventHandler<Action>,
) -> Element {
    let mut open = use_signal(|| false);
    rsx! {
        div { class: "menu",
            // Keys used in the menu must not also move around the posters.
            onkeydown: move |e: KeyboardEvent| {
                e.stop_propagation();
                if e.key() == Key::Escape {
                    open.set(false);
                }
            },
            button {
                r#type: "button",
                class: "dots icon-only",
                "aria-label": "{label}",
                "aria-haspopup": "menu",
                "aria-expanded": "{open}",
                onclick: move |_| open.toggle(),
                Svg { icon: Icon::More }
            }
            if open() {
                div {
                    class: "backdrop",
                    "popover": "manual",
                    onclick: move |_| open.set(false),
                    onwheel: move |_| open.set(false),
                }
                div {
                    class: "entries",
                    role: "menu",
                    "popover": "manual",
                    onmounted: move |_| {
                        document::eval(PLACE_MENU);
                    },
                    for (action, text) in entries.clone() {
                        button {
                            key: "{text}",
                            r#type: "button",
                            role: "menuitem",
                            onclick: move |_| {
                                open.set(false);
                                on_pick.call(action);
                            },
                            "{text}"
                        }
                    }
                }
            }
        }
    }
}

/// `item` is the film or episode to play; a show has none, and plays whichever
/// episode comes next.
#[component]
pub fn Info(
    api: Api,
    target: Target,
    item: Option<Item>,
    is_admin: bool,
    nav: Nav,
    on_change: EventHandler<()>,
) -> Element {
    let api = use_signal(|| api);
    let target = use_signal(|| target);
    let item = use_signal(|| item);
    let mut playing = nav.playing;
    let mut pending = nav.pending;
    // Focus Play when arriving, but not when coming back to a show's episodes.
    let focus_play = use_hook(|| item.peek().is_some() || *nav.last_focus.peek() == NO_TILE);
    let mut panel = use_signal(|| None::<Action>);
    let mut notice = use_signal(String::new);
    let mut details = use_resource(move || async move { api().details(&target()).await });
    let mut next = use_resource(move || async move {
        match target() {
            Target {
                library: Some(library),
                series: Some(series),
                ..
            } => api().next_episode(library, &series).await.ok().flatten(),
            _ => None,
        }
    });

    // Every action ends the same way: say how it went and show the result.
    let mut done = move |result: Result<(), String>| {
        match result {
            Ok(()) => {
                notice.set(String::new());
                panel.set(None);
            }
            Err(e) => notice.set(e),
        }
        details.restart();
        next.restart();
        on_change.call(());
    };
    let mut act = move |action: Action| {
        if action == Action::Refresh {
            notice.set("Refreshing…".into());
            spawn(async move { done(api().refresh_details(&target()).await) });
        } else {
            panel.set(Some(action));
        }
    };
    use_effect(move || {
        if let Some(action) = pending() {
            pending.set(None);
            act(action);
        }
    });

    let found = match &*details.read() {
        Some(Ok(found)) => found.clone(),
        Some(Err(e)) => return rsx! { p { class: "error", "{e}" } },
        None => return rsx! { p { "Loading…" } },
    };
    let numbers = item().map_or((None, None), |i| (i.season, i.episode));
    let heading = found.title.clone();
    let place = match numbers {
        (Some(season), Some(episode)) => Some(episode_label(season, episode)),
        _ => None,
    };
    let watched = found.watched;
    let position_ms = found.position_ms;
    let show_name = found.show.clone();
    let genres = found.genres.join(", ");
    let mut entries = vec![(Action::Edit, "Edit details")];
    if found.kind != "other" {
        entries.push((Action::Refresh, "Update details"));
    }
    if !found.shoko && matches!(found.kind.as_str(), "movie" | "show") {
        entries.push((Action::Match, "Fix wrong match"));
    }
    // The film or episode itself, or the show's next one.
    let to_play = match item() {
        Some(item) => Some(Item {
            position_ms,
            watched,
            ..item
        }),
        None => next().flatten(),
    };
    let play_text = to_play.as_ref().map(|i| {
        let verb = if i.position_ms > 0 { "Resume" } else { "Play" };
        match (item(), i.season, i.episode) {
            (None, Some(season), Some(episode)) => {
                format!("{verb} S{season} E{episode}")
            }
            _ => verb.to_string(),
        }
    });

    rsx! {
        if let Some(poster) = &found.poster {
            div { class: "hero", "aria-hidden": "true", img { src: api().artwork(poster), alt: "" } }
        }
        article { class: "info",
            if let Some(poster) = &found.poster {
                img { class: if found.kind == "episode" { "art wide" } else { "art" }, src: api().artwork(poster), alt: "" }
            }
            div { class: "facts",
                h2 { "{heading}" }
                p { class: "meta",
                    if let Some(name) = show_name { span { "{name}" } }
                    if let Some(place) = place { span { "{place}" } }
                    if let Some(year) = found.year { span { "{year}" } }
                    if let Some(rating) = found.rating {
                        span { "aria-label": "Rating", "★ {rating:.1}" }
                    }
                    if !genres.is_empty() { span { "{genres}" } }
                }
                div { class: "row",
                    if let Some(to_play) = to_play {
                        button {
                            class: "play",
                            onmounted: move |e| async move {
                                if focus_play {
                                    let _ = e.data().set_focus(true).await;
                                }
                            },
                            // On a show's page, down leads into the episodes.
                            onkeydown: move |e: KeyboardEvent| {
                                if e.key() == Key::ArrowDown {
                                    e.prevent_default();
                                    document::eval("document.querySelector('.tile')?.focus();");
                                }
                            },
                            onclick: move |_| playing.set(Some(to_play.clone())),
                            Svg { icon: Icon::Play }
                            {play_text.clone().unwrap_or_default()}
                        }
                    }
                    if item().is_some() {
                        button {
                            onclick: move |_| async move {
                                let Some(id) = target().item else { return };
                                let progress = Progress { position_ms: 0, watched: !watched, duration_ms: 0 };
                                done(api().save_progress(id, &progress).await);
                            },
                            Svg { icon: Icon::Check }
                            if watched { "Mark unwatched" } else { "Mark watched" }
                        }
                    }
                    // Started and given up on: this takes it off Continue watching.
                    if !watched && item().is_some_and(|i| i.position_ms > 0) {
                        button {
                            onclick: move |_| async move {
                                let Some(id) = target().item else { return };
                                let progress = Progress { position_ms: 0, watched: false, duration_ms: 0 };
                                done(api().save_progress(id, &progress).await);
                            },
                            "Mark unwatched"
                        }
                    }
                    if is_admin {
                        Menu { label: "More options", entries, on_pick: act }
                    }
                }
                if !notice().is_empty() {
                    p { class: "notice", role: "status", "{notice}" }
                }
                if panel() == Some(Action::Edit) {
                    EditForm {
                        details: found.clone(),
                        on_save: move |edit| async move {
                            done(api().edit_details(&target(), &edit).await);
                        },
                        on_cancel: move |_| panel.set(None),
                    }
                }
                if panel() == Some(Action::Match) {
                    p { class: "hint", "Pick the right title below." }
                    Matcher {
                        api: api(),
                        target: target(),
                        start: found.query.clone(),
                        on_pick: move |id| async move {
                            notice.set("Updating…".into());
                            done(api().choose_match(&target(), id).await);
                        },
                        on_cancel: move |_| panel.set(None),
                    }
                }
                if !found.overview.is_empty() {
                    p { class: "overview", "{found.overview}" }
                }
            }
        }
        if !found.cast.is_empty() {
            h3 { "Cast" }
            ul { class: "cast",
                for person in found.cast.clone() {
                    li {
                        if let Some(photo) = &person.photo {
                            img { src: api().artwork(photo), alt: "", loading: "lazy" }
                        } else {
                            span { class: "no-photo" }
                        }
                        strong { "{person.name}" }
                        small { "{person.role}" }
                    }
                }
            }
        }
    }
}

/// Other things in the library like this one.
#[component]
pub fn Similar(api: Api, target: Target, nav: Nav) -> Element {
    let api = use_signal(|| api);
    let target = use_signal(|| target);
    let found = use_resource(move || async move { api().similar(&target()).await });
    let list = match &*found.read() {
        Some(Ok(list)) => list.clone(),
        _ => Vec::new(),
    };
    if list.is_empty() {
        return rsx! {};
    }
    rsx! {
        h3 { "Recommended" }
        div { class: "strip",
            for item in list {
                div { key: "{item.library_id}-{item.id}", class: "cell",
                    button {
                        class: "card",
                        onclick: {
                            let item = item.clone();
                            move |_| nav.open(item.clone())
                        },
                        span { class: "poster",
                            if let Some(poster) = &item.poster {
                                img { src: api().artwork(poster), alt: "", loading: "lazy" }
                            } else {
                                span { class: "stand-in", "{item.title}" }
                            }
                        }
                        span { class: "caption",
                            strong { "{item.title}" }
                            if let Some(year) = item.year { small { "{year}" } }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn EditForm(
    details: Details,
    on_save: EventHandler<DetailsEdit>,
    on_cancel: EventHandler<()>,
) -> Element {
    let mut title = use_signal(|| details.title.clone());
    let mut year = use_signal(|| details.year.map_or(String::new(), |y| y.to_string()));
    let mut overview = use_signal(|| details.overview.clone());
    rsx! {
        form { class: "edit",
            onsubmit: move |e: FormEvent| {
                e.prevent_default();
                on_save.call(DetailsEdit {
                    title: title(),
                    year: year().trim().parse().ok(),
                    overview: overview(),
                });
            },
            label { "Title" input { value: "{title}", oninput: move |e| title.set(e.value()) } }
            label { "Year" input { value: "{year}", inputmode: "numeric", oninput: move |e| year.set(e.value()) } }
            label { "Description" textarea { rows: "5", value: "{overview}", oninput: move |e| overview.set(e.value()) } }
            div { class: "row",
                button { r#type: "submit", class: "primary", "Save" }
                button { r#type: "button", onclick: move |_| on_cancel.call(()), "Cancel" }
            }
        }
    }
}

/// Searches TMDB, starting at once with the best guess.
#[component]
fn Matcher(
    api: Api,
    target: Target,
    start: String,
    on_pick: EventHandler<i64>,
    on_cancel: EventHandler<()>,
) -> Element {
    let api = use_signal(|| api);
    let target = use_signal(|| target);
    let mut typed = use_signal(|| start.clone());
    let mut query = use_signal(|| start.clone());
    let results = use_resource(move || async move { api().matches(&target(), &query()).await });

    rsx! {
        div { class: "picker",
            form { class: "row",
                onsubmit: move |e: FormEvent| {
                    e.prevent_default();
                    query.set(typed());
                },
                input { class: "grow", "aria-label": "Search for the title", value: "{typed}", oninput: move |e| typed.set(e.value()) }
                button { r#type: "submit", "Search" }
                button { r#type: "button", onclick: move |_| on_cancel.call(()), "Cancel" }
            }
            match &*results.read() {
                None => rsx! { p { "Searching…" } },
                Some(Err(e)) => rsx! { p { class: "error", "{e}" } },
                Some(Ok(list)) => rsx! {
                    ul {
                        if list.is_empty() { li { "Nothing found. Try other words." } }
                        for found in list.clone() {
                            li { key: "{found.id}",
                                button { r#type: "button", class: "match", onclick: move |_| on_pick.call(found.id),
                                    strong { "{found.title}" }
                                    if let Some(year) = found.year { " ({year})" }
                                    small { "{found.overview}" }
                                }
                            }
                        }
                    }
                },
            }
        }
    }
}
