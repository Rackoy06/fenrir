//! What is shown about one film, show or episode, and the administrator's ways
//! of correcting it.

use crate::api::Api;
use dioxus::prelude::*;
use fenrir_domain::api::*;

/// An episode's number goes in front of its name.
pub fn label(title: &str, season: Option<i64>, episode: Option<i64>) -> String {
    match (season, episode) {
        (Some(season), Some(episode)) => format!("S{season:02}E{episode:02} · {title}"),
        _ => title.to_owned(),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Panel {
    Closed,
    Edit,
    Match,
}

/// `item` is the film or episode to play; a show has none.
#[component]
pub fn Info(
    api: Api,
    target: Target,
    item: Option<Item>,
    is_admin: bool,
    playing: Signal<Option<Item>>,
    on_change: EventHandler<()>,
) -> Element {
    let api = use_signal(|| api);
    let target = use_signal(|| target);
    let item = use_signal(|| item);
    let mut panel = use_signal(|| Panel::Closed);
    let mut notice = use_signal(String::new);
    let mut details = use_resource(move || async move { api().details(&target()).await });

    // Every action ends the same way: say how it went and show the result.
    let mut done = move |result: Result<(), String>| {
        match result {
            Ok(()) => {
                notice.set(String::new());
                panel.set(Panel::Closed);
            }
            Err(e) => notice.set(e),
        }
        details.restart();
        on_change.call(());
    };

    let found = match &*details.read() {
        Some(Ok(found)) => found.clone(),
        Some(Err(e)) => return rsx! { p { class: "error", "{e}" } },
        None => return rsx! { p { "Loading…" } },
    };
    let season_episode = item().map_or((None, None), |i| (i.season, i.episode));
    let heading = label(&found.title, season_episode.0, season_episode.1);
    let watched = found.watched;
    let position_ms = found.position_ms;
    let matchable = matches!(found.kind.as_str(), "movie" | "show");
    let show_name = item()
        .filter(|_| found.kind == "episode")
        .and_then(|i| i.series);

    rsx! {
        article { class: "info",
            if let Some(poster) = &found.poster {
                img { class: if found.kind == "episode" { "art wide" } else { "art" }, src: api().artwork(poster), alt: "" }
            }
            div { class: "facts",
                h2 { "{heading}" }
                p { class: "meta",
                    if let Some(name) = show_name { span { "{name}" } }
                    if let Some(year) = found.year { span { "{year}" } }
                    if let Some(rating) = found.rating {
                        span { "aria-label": "Rating", "★ {rating:.1}" }
                    }
                }
                div { class: "row",
                    if let Some(item) = item() {
                        button {
                            class: "play",
                            onmounted: move |e| async move { let _ = e.data().set_focus(true).await; },
                            onclick: move |_| {
                                playing.set(Some(Item { position_ms, watched, ..item.clone() }));
                            },
                            if position_ms > 0 { "▶ Resume" } else { "▶ Play" }
                        }
                        button {
                            onclick: move |_| async move {
                                let Some(id) = target().item else { return };
                                let progress = Progress { position_ms: 0, watched: !watched };
                                done(api().save_progress(id, &progress).await);
                            },
                            if watched { "Mark unwatched" } else { "✓ Mark watched" }
                        }
                    }
                    if is_admin {
                        button { onclick: move |_| panel.set(if panel() == Panel::Edit { Panel::Closed } else { Panel::Edit }), "Edit" }
                        if found.kind != "other" {
                            button {
                                title: "Fetch this again from TMDB, replacing any edits",
                                onclick: move |_| async move {
                                    notice.set("Refreshing…".into());
                                    done(api().refresh_details(&target()).await);
                                },
                                "Refresh"
                            }
                        }
                        if matchable {
                            button { onclick: move |_| panel.set(if panel() == Panel::Match { Panel::Closed } else { Panel::Match }), "Change match" }
                        }
                    }
                }
                if !notice().is_empty() {
                    p { class: "notice", role: "status", "{notice}" }
                }
                if panel() == Panel::Edit {
                    EditForm {
                        details: found.clone(),
                        on_save: move |edit| async move {
                            done(api().edit_details(&target(), &edit).await);
                        },
                    }
                }
                if panel() == Panel::Match {
                    Matcher {
                        api: api(),
                        target: target(),
                        start: found.query.clone(),
                        on_pick: move |id| async move {
                            notice.set("Updating…".into());
                            done(api().choose_match(&target(), id).await);
                        },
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

#[component]
fn EditForm(details: Details, on_save: EventHandler<DetailsEdit>) -> Element {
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
            button { r#type: "submit", class: "primary", "Save" }
        }
    }
}

/// Searches TMDB, starting at once with the best guess.
#[component]
fn Matcher(api: Api, target: Target, start: String, on_pick: EventHandler<i64>) -> Element {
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
                input { class: "grow", "aria-label": "Search TMDB", value: "{typed}", oninput: move |e| typed.set(e.value()) }
                button { r#type: "submit", "Search" }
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
