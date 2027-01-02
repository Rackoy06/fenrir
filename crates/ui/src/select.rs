//! Picking several films, shows, seasons or episodes, to mark them together.

use crate::api::Api;
use dioxus::prelude::*;
use fenrir_domain::api::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pick {
    Item(i64),
    Show(ShowName),
}

impl Pick {
    /// What a poster stands for.
    pub fn of(item: &Item) -> Pick {
        match &item.series {
            Some(series) if item.episodes > 0 => Pick::Show(ShowName {
                library: item.library_id,
                series: series.clone(),
            }),
            _ => Pick::Item(item.id),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Selection {
    pub on: Signal<bool>,
    picked: Signal<BTreeSet<Pick>>,
    /// What each poster on the screen stands for, for "Select all".
    shown: Signal<BTreeMap<u64, Vec<Pick>>>,
}

impl Selection {
    pub fn provide() -> Selection {
        let on = use_signal(|| false);
        let picked = use_signal(BTreeSet::new);
        let shown = use_signal(BTreeMap::new);
        use_context_provider(|| Selection { on, picked, shown })
    }

    /// Whether all of these are picked.
    pub fn has(&self, picks: &[Pick]) -> bool {
        let picked = self.picked.read();
        !picks.is_empty() && picks.iter().all(|p| picked.contains(p))
    }

    pub fn toggle(mut self, picks: &[Pick]) {
        let remove = self.has(picks);
        let mut picked = self.picked.write();
        for pick in picks {
            if remove {
                picked.remove(pick);
            } else {
                picked.insert(pick.clone());
            }
        }
    }

    pub fn end(mut self) {
        if *self.on.peek() {
            self.on.set(false);
        }
        if !self.picked.peek().is_empty() {
            self.picked.write().clear();
        }
    }

    fn all(mut self) {
        let every: Vec<Pick> = self.shown.peek().values().flatten().cloned().collect();
        self.picked.write().extend(every);
    }
}

/// Tells "Select all" what this poster stands for, while it is on the screen.
pub fn use_shown(picks: Vec<Pick>) {
    let mut selection = use_context::<Selection>();
    let key = use_hook(|| {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    });
    use_effect(use_reactive!(|picks| {
        selection.shown.write().insert(key, picks);
    }));
    use_drop(move || {
        selection.shown.write().remove(&key);
    });
}

/// Lies along the foot of the screen while picking.
#[component]
pub fn Bar(api: Api, on_change: EventHandler<()>) -> Element {
    let selection = use_context::<Selection>();
    let api = use_signal(|| api);
    let mut failed = use_signal(|| false);
    let count = selection.picked.read().len();
    let mut adding = use_signal(|| false);
    let picked = move |watched: bool| {
        let mut marks = Marks {
            watched,
            ..Marks::default()
        };
        for pick in selection.picked.peek().iter() {
            match pick {
                Pick::Item(id) => marks.items.push(*id),
                Pick::Show(name) => marks.shows.push(name.clone()),
            }
        }
        marks
    };
    let mark = move |watched: bool| async move {
        let marks = picked(watched);
        let done = api().mark(&marks).await;
        failed.set(done.is_err());
        if done.is_ok() {
            selection.end();
            on_change.call(());
        }
    };
    rsx! {
        div { class: "selection", role: "toolbar", "aria-label": "Selected",
            strong { role: "status", if failed() { "That did not save" } else { "{count} selected" } }
            button { onclick: move |_| selection.all(), "Select all" }
            button { class: "primary", disabled: count == 0, onclick: move |_| mark(true), "Mark watched" }
            button { disabled: count == 0, onclick: move |_| mark(false), "Mark unwatched" }
            button { disabled: count == 0, onclick: move |_| adding.toggle(), "Add to playlist" }
            button { class: "quiet", onclick: move |_| selection.end(), "Done" }
            if adding() && count > 0 {
                crate::playlists::AddTo {
                    api: api(),
                    what: picked(false),
                    on_done: move |added| {
                        adding.set(false);
                        if added {
                            selection.end();
                            on_change.call(());
                        }
                    },
                }
            }
        }
    }
}
