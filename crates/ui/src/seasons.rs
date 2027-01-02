//! A show with several seasons, laid out one of two ways: compact, a poster per
//! season which opens to its episodes; or expanded, every season down the page
//! with its poster beside it.

use crate::api::Api;
use crate::grid::{Section, Shelves};
use crate::icons::{Icon, Svg};
use crate::page::{self, Nav};
use crate::select::{self, Pick, Selection};
use dioxus::prelude::*;
use fenrir_domain::api::*;

/// Whether shows open compact; kept on this device.
#[derive(Clone, Copy)]
pub struct Compact(pub Signal<bool>);

/// Where the viewer has got to, if they have started: the season with something
/// part-way, or else the first with anything left to watch.
fn current(sections: &[Section]) -> Option<usize> {
    let started = sections
        .iter()
        .flat_map(|s| &s.items)
        .any(|i| i.watched || i.position_ms > 0);
    if !started {
        return None;
    }
    let any = |wanted: fn(&Item) -> bool| sections.iter().position(|s| s.items.iter().any(wanted));
    any(|i| !i.watched && i.position_ms > 0).or_else(|| any(|i| !i.watched))
}

/// Brings a season into view, unless the viewer moves first. Scrolling by hand
/// while it glides also stops it.
fn glide(to: &str) {
    document::eval(&format!(
        "let moved = false;
         for (const e of ['wheel', 'touchstart', 'pointerdown', 'keydown'])
             addEventListener(e, () => moved = true, {{ once: true, passive: true }});
         setTimeout(async () => {{
             // Seasons take their true height as they come into view, which
             // moves the one being headed for, so aim again until it is there.
             for (let tries = 0; tries < 4 && !moved; tries++) {{
                 const to = document.querySelector('{to}');
                 const gap = to && parseFloat(getComputedStyle(to).scrollMarginTop);
                 if (!to || (tries && Math.abs(to.getBoundingClientRect().top - gap) < 24)) return;
                 to.scrollIntoView({{ behavior: 'smooth' }});
                 await new Promise((r) => setTimeout(r, 700));
             }}
         }}, 450);"
    ));
}

#[component]
pub fn Seasons(
    api: Api,
    library: i64,
    series: String,
    mut sections: Vec<Section>,
    is_admin: bool,
    nav: Nav,
    on_change: EventHandler<()>,
) -> Element {
    let Compact(compact) = use_context::<Compact>();
    let api = use_signal(|| api);
    let mut chosen = nav.season;
    // Only on arriving, not when coming back from an episode.
    use_hook(|| {
        let mut last_focus = nav.last_focus;
        let asked = *last_focus.peek() == page::SEASON;
        if compact() {
            if asked {
                glide(".season-head");
            }
            return;
        }
        let at = if asked {
            let at = sections
                .iter()
                .position(|s| *chosen.peek() == Some(s.season));
            let before = &sections[..at.unwrap_or(0)];
            last_focus.set(before.iter().map(|s| s.items.len()).sum());
            at
        } else if *last_focus.peek() == page::NO_TILE {
            current(&sections).filter(|at| *at > 0)
        } else {
            None
        };
        if let Some(at) = at {
            glide(&format!("#season-{at}"));
        }
    });
    let target = use_signal(|| Target {
        item: None,
        library: Some(library),
        series: Some(series),
    });
    let details = use_resource(move || async move { api().details(&target()).await });
    let (posters, poster) = match &*details.read() {
        Some(Ok(found)) => (found.season_posters.clone(), found.poster.clone()),
        _ => Default::default(),
    };
    for section in &mut sections {
        let own = posters.iter().find(|p| Some(p.0) == section.season);
        // Empty where there is no picture at all: its place is still kept.
        section.art = Some(
            own.map(|p| &p.1)
                .or(poster.as_ref())
                .map_or_else(String::new, |name| api().artwork(name)),
        );
    }

    if !compact() {
        let titles: Vec<String> = sections.iter().filter_map(|s| s.title.clone()).collect();
        return rsx! {
            div {
                onmounted: move |_| {
                    document::eval(include_str!("ahead.js"));
                },
                // Stays at the top, so any season is one press away.
                div { class: "jump", role: "group", "aria-label": "Jump to season",
                    for (at, title) in titles.into_iter().enumerate() {
                        button {
                            key: "{at}",
                            onclick: move |_| {
                                glide(&format!("#season-{at}"));
                                // A remote or keyboard carries on from there.
                                document::eval(&format!(
                                    "document.querySelector('#season-{at} .tile')?.focus({{ preventScroll: true }});"
                                ));
                            },
                            "{title}"
                        }
                    }
                }
                Shelves { api: api(), sections, strips: false, wide: true, is_admin, nav, on_change }
            }
        };
    }

    if let Some(section) = sections
        .iter()
        .find(|s| chosen() == Some(s.season))
        .cloned()
    {
        let title = section.title.clone().unwrap_or_default();
        return rsx! {
            div {
                onkeydown: move |e: KeyboardEvent| {
                    if matches!(e.key(), Key::Escape | Key::GoBack | Key::BrowserBack) {
                        e.prevent_default();
                        e.stop_propagation();
                        chosen.set(None);
                    }
                },
                div { class: "season-head",
                    button { class: "quiet icon-only", "aria-label": "All seasons", title: "All seasons", onclick: move |_| chosen.set(None), Svg { icon: Icon::Back } }
                    h3 { "{title}" }
                }
                Shelves {
                    api: api(),
                    sections: vec![Section { title: None, art: None, ..section }],
                    strips: false,
                    wide: true,
                    is_admin,
                    nav,
                    on_change,
                }
            }
        };
    }

    rsx! {
        div { class: "grid seasons",
            for section in sections {
                Card { key: "{section.season:?}", section, chosen }
            }
        }
    }
}

/// A season's poster in the compact view.
#[component]
fn Card(section: Section, mut chosen: Signal<Option<Option<i64>>>) -> Element {
    let number = section.season;
    let title = section.title.clone().unwrap_or_default();
    let count = section.items.len();
    let left = section.items.iter().filter(|i| !i.watched).count();
    let picks: Vec<Pick> = section.items.iter().map(|i| Pick::Item(i.id)).collect();
    let selection = use_context::<Selection>();
    select::use_shown(picks.clone());
    let picking = (selection.on)();
    let picked = picking && selection.has(&picks);
    rsx! {
        div { class: "cell",
            button {
                class: if picked { "card picked" } else { "card" },
                "aria-pressed": if picking { "{picked}" },
                onclick: move |_| {
                    if picking {
                        selection.toggle(&picks);
                    } else {
                        chosen.set(Some(number));
                    }
                },
                span { class: "poster",
                    if let Some(art) = section.art.as_ref().filter(|a| !a.is_empty()) {
                        img { src: "{art}", alt: "", loading: "lazy" }
                    } else {
                        span { class: "stand-in", "{title}" }
                    }
                    if picking {
                        span { class: "mark", Svg { icon: Icon::Check } }
                    }
                    if left > 0 {
                        span { class: "badge", title: "Episodes to watch", "{left}" }
                    } else {
                        span { class: "badge tick", role: "img", "aria-label": "Watched", Svg { icon: Icon::Check } }
                    }
                }
                span { class: "caption",
                    strong { "{title}" }
                    small { if count == 1 { "1 episode" } else { "{count} episodes" } }
                }
            }
        }
    }
}
