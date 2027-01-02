//! Posters: as a grid, or as one scrolling strip per section.

use crate::api::Api;
use crate::icons::{Icon, Svg};
use crate::page::{self, Action, Menu, Nav};
use crate::select::{self, Pick, Selection};
use dioxus::prelude::*;
use fenrir_client::focus::{self, Direction, Rect};
use fenrir_domain::api::*;
use std::collections::BTreeMap;
use std::rc::Rc;

/// Focusable tiles in display order, keyed by position.
type Tiles = Signal<BTreeMap<usize, Rc<MountedData>>>;

#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub title: Option<String>,
    /// Which season this is, on a show's page, and its poster.
    pub season: Option<i64>,
    pub art: Option<String>,
    pub items: Vec<Item>,
}

pub const CONTINUING: &str = "Continue watching";

#[component]
pub fn Shelves(
    api: Api,
    sections: Vec<Section>,
    /// One row per section, scrolled sideways.
    strips: bool,
    /// Wide tiles, for a show's episodes.
    wide: bool,
    is_admin: bool,
    nav: Nav,
    on_change: EventHandler<()>,
) -> Element {
    let tiles: Tiles = use_signal(BTreeMap::new);
    let mut last_focus = nav.last_focus;

    // Arrow keys behave like a television remote, across every section.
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
            last_focus.set(mounted[next].0);
            let _ = mounted[next].1.set_focus(true).await;
        }
    };

    // Positions run on from one section to the next.
    let mut before = 0;
    let numbered: Vec<(usize, Section)> = sections
        .into_iter()
        .map(|section| {
            let first = before;
            before += section.items.len();
            (first, section)
        })
        .collect();

    rsx! {
        div { class: if wide { "shelves wide" } else { "shelves" }, onkeydown,
            for (number, (first, section)) in numbered.into_iter().enumerate() {
                // A guess at how tall the season is until it is first drawn.
                {
                let tall = section.items.len().div_ceil(5) * 13 + 3;
                rsx! {
                div {
                    key: "{number}-{section.title:?}",
                    id: "season-{number}",
                    class: if section.art.is_some() { "shelf beside" } else { "shelf" },
                    style: if section.art.is_some() { "contain-intrinsic-size: auto {tall}rem" },
                    match section.art.as_deref() {
                        Some("") => rsx! { span { class: "season-art" } },
                        Some(art) => rsx! { img { class: "season-art", src: "{art}", alt: "", loading: "lazy" } },
                        None => rsx! {},
                    }
                    if let Some(title) = &section.title {
                        div { class: "shelf-head",
                            h3 { "{title}" }
                            // Only where there can be more than fits.
                            if strips && section.items.len() > 5 {
                                button { class: "quiet icon-only scroll", "aria-label": "Scroll {title} back", onclick: move |_| scroll(number, -1), Svg { icon: Icon::Left } }
                                button { class: "quiet icon-only scroll", "aria-label": "Scroll {title} on", onclick: move |_| scroll(number, 1), Svg { icon: Icon::Right } }
                            }
                        }
                    }
                    div { id: "shelf-{number}", class: if strips { "strip" } else { "grid" },
                        for (at, item) in section.items.into_iter().enumerate() {
                            Tile {
                                continuing: section.title.as_deref() == Some(CONTINUING),
                                key: "{item.library_id}-{item.id}",
                                api: api.clone(),
                                item,
                                index: first + at,
                                tiles,
                                is_admin,
                                nav,
                                on_change,
                            }
                        }
                    }
                }
                }
                }
            }
        }
    }
}

fn scroll(shelf: usize, way: i8) {
    document::eval(&format!(
        "const s = document.getElementById('shelf-{shelf}');
         s.scrollBy({{ left: {way} * s.clientWidth * 0.8, behavior: 'smooth' }});"
    ));
}

#[component]
fn Tile(
    api: Api,
    item: Item,
    index: usize,
    /// On the Continue watching strip, where it can be taken off.
    continuing: bool,
    tiles: Tiles,
    is_admin: bool,
    nav: Nav,
    on_change: EventHandler<()>,
) -> Element {
    let mut tiles = tiles;
    let mut last_focus = nav.last_focus;
    let mut playing = nav.playing;
    let api = use_signal(|| api);
    let item = use_memo(use_reactive!(|item| item));
    let shown = item();
    let is_show = shown.episodes > 0;
    let selection = use_context::<Selection>();
    select::use_shown(vec![Pick::of(&shown)]);
    let picking = (selection.on)();
    let picked = picking && selection.has(&[Pick::of(&shown)]);
    let title = shown.title.clone();
    let done = (shown.position_ms * 100 / shown.duration_ms.max(1)).clamp(2, 100);
    // Under the title: which episode, or the year.
    let detail = match (shown.season, shown.episode) {
        (Some(season), Some(episode)) => Some(page::episode_label(season, episode)),
        _ => shown.year.map(|y| y.to_string()),
    };

    // A show plays wherever the viewer has got to.
    let play = move |_| async move {
        let item = item();
        last_focus.set(index);
        if item.episodes == 0 {
            playing.set(Some(item));
        } else if let Some(series) = &item.series
            && let Ok(Some(next)) = api().next_episode(item.library_id, series).await
        {
            playing.set(Some(next));
        }
    };

    let mut entries = Vec::new();
    if continuing {
        entries.push((Action::Unwatched, "Remove from Continue watching"));
    } else if !is_show && !shown.watched && shown.position_ms > 0 {
        entries.push((Action::Unwatched, "Mark unwatched"));
    }
    if !is_show {
        entries.push(if shown.watched {
            (Action::Unwatched, "Mark unwatched")
        } else {
            (Action::Watched, "Mark watched")
        });
    }
    if is_admin {
        entries.push((Action::Edit, "Edit details"));
        entries.push((Action::Poster, "Change poster"));
        entries.push((Action::Refresh, "Update details"));
        // Shoko decides what its shows are; episodes follow their show.
        let shoko = shown
            .series
            .as_ref()
            .is_some_and(|s| s.starts_with("shoko:"));
        if !shoko && (is_show || shown.series.is_none()) {
            entries.push((Action::Match, "Fix wrong match"));
        }
    }
    let has_menu = !entries.is_empty();

    rsx! {
        div { class: if continuing { "cell continuing" } else { "cell" },
            button {
                class: if picked { "tile picked" } else { "tile" },
                "aria-pressed": if picking { "{picked}" },
                onmounted: move |event| async move {
                    tiles.write().insert(index, event.data());
                    // Returning to the grid restores the same tile.
                    let wanted = *last_focus.peek();
                    if index == wanted || (index == 0 && wanted == page::SEASON) {
                        let _ = event.data().set_focus(true).await;
                    }
                },
                onfocus: move |_| last_focus.set(index),
                onclick: move |_| {
                    last_focus.set(index);
                    if picking {
                        selection.toggle(&[Pick::of(&item())]);
                    } else {
                        nav.open(item());
                    }
                },
                span { class: "poster",
                    if let Some(poster) = &shown.poster {
                        img { src: api().artwork(poster), alt: "", loading: "lazy" }
                    } else {
                        span { class: "stand-in", "{title}" }
                    }
                    if picking {
                        span { class: "mark", Svg { icon: Icon::Check } }
                    }
                    // Top corner, as in Plex: episodes left to watch, or a tick.
                    if is_show && shown.unwatched > 0 {
                        span { class: "badge", title: "Episodes to watch", "{shown.unwatched}" }
                    } else if is_show || shown.watched {
                        span { class: "badge tick", role: "img", "aria-label": "Watched", Svg { icon: Icon::Check } }
                    }
                    // How far in, once the length is known.
                    if !is_show && !shown.watched && shown.position_ms > 0 {
                        if shown.duration_ms > 0 {
                            span { class: "started progress", role: "img", "aria-label": "{done}% watched",
                                span { style: "width: {done}%" }
                            }
                        } else {
                            span { class: "started", "Resume" }
                        }
                    }
                }
                span { class: "caption",
                    strong { title: "{title}", "{title}" }
                    if let Some(detail) = detail {
                        small { "{detail}" }
                    }
                }
            }
            if !picking {
            div { class: "over",
            button { class: "quick", "aria-label": "Play {shown.title}", onclick: play, Svg { icon: Icon::Play } }
            if has_menu {
                Menu {
                    label: "Options for {title}",
                    entries,
                    on_pick: move |action| async move {
                        let item = item();
                        match action {
                            Action::Watched | Action::Unwatched => {
                                let progress = Progress {
                                    position_ms: 0,
                                    watched: action == Action::Watched,
                                    duration_ms: 0,
                                };
                                let _ = api().save_progress(item.id, &progress).await;
                                on_change.call(());
                            }
                            // The page does the rest, where its result can be seen.
                            _ => {
                                last_focus.set(index);
                                nav.open_for(item, action);
                            }
                        }
                    },
                }
            }
            }
            }
        }
    }
}
