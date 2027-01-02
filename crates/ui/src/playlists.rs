//! A person's own playlists: putting things in them, and playing through them.

use crate::api::Api;
use crate::icons::{Icon, Svg};
use crate::page;
use crate::settings::Confirm;
use dioxus::prelude::*;
use fenrir_domain::api::*;
use std::rc::Rc;

/// What is being played through, when it is a playlist.
#[derive(Clone, Copy)]
pub struct Queue(pub Signal<Vec<Item>>);

/// Chooses which playlist to put something in, or names a new one.
#[component]
pub fn AddTo(api: Api, what: Marks, on_done: EventHandler<bool>) -> Element {
    let api = use_signal(|| api);
    let what = use_signal(|| what);
    let lists = use_resource(move || async move { api().playlists().await.unwrap_or_default() });
    let mut name = use_signal(String::new);
    let mut problem = use_signal(String::new);
    let mut finish = move |result: Result<(), String>| match result {
        Ok(()) => on_done.call(true),
        Err(e) => problem.set(e),
    };
    rsx! {
        div { class: "picker add-to", role: "group", "aria-label": "Add to playlist",
            for list in lists.read().clone().unwrap_or_default() {
                button {
                    key: "{list.id}",
                    r#type: "button",
                    onclick: move |_| async move {
                        finish(api().add_to_playlist(list.id, &what()).await);
                    },
                    "{list.name}"
                }
            }
            form { class: "row",
                onsubmit: move |e: FormEvent| async move {
                    e.prevent_default();
                    let edit = PlaylistEdit { name: Some(name()), add: Some(what()), ..PlaylistEdit::default() };
                    finish(api().new_playlist(&edit).await);
                },
                input { class: "grow", "aria-label": "New playlist", placeholder: "New playlist", value: "{name}", oninput: move |e| name.set(e.value()) }
                button { r#type: "submit", disabled: name().trim().is_empty(), "Create" }
                button { r#type: "button", class: "quiet", onclick: move |_| on_done.call(false), "Cancel" }
            }
            if !problem().is_empty() {
                p { class: "error", role: "alert", "{problem}" }
            }
        }
    }
}

#[component]
pub fn Playlists(api: Api, playing: Signal<Option<Item>>, on_change: EventHandler<()>) -> Element {
    let api = use_signal(|| api);
    let mut lists = use_resource(move || async move {
        let api = api();
        let mut found = Vec::new();
        for list in api.playlists().await? {
            let items = api.playlist(list.id).await?.items;
            found.push((list, items));
        }
        Ok::<_, String>(found)
    });
    let mut problem = use_signal(String::new);
    let mut done = move |result: Result<(), String>| {
        problem.set(result.err().unwrap_or_default());
        lists.restart();
        on_change.call(());
    };
    let Queue(mut queue) = use_context::<Queue>();
    let mut play = move |items: Rc<Vec<Item>>, from: Item| {
        queue.set(items.to_vec());
        playing.set(Some(from));
    };

    let found = match &*lists.read() {
        Some(Ok(found)) => found.clone(),
        Some(Err(e)) => return rsx! { p { class: "error", "{e}" } },
        None => return rsx! { p { "Loading…" } },
    };
    rsx! {
        div { class: "settings playlists",
            h2 { "Playlists" }
            if found.is_empty() {
                p { class: "hint", "Add a film or episode to a playlist from its page." }
            }
            if !problem().is_empty() {
                p { class: "error", role: "alert", "{problem}" }
            }
            for (list, items) in found.into_iter().map(|(list, items)| (list, Rc::new(items))) {
                div { key: "{list.id}", class: "playlist",
                    h3 { "{list.name}" }
                    div { class: "panel settings-list",
                        div { class: "setting",
                            div { small { "{items.len()} to play" } }
                            div { class: "row",
                                button {
                                    r#type: "button",
                                    class: "primary",
                                    "aria-label": "Play {list.name}",
                                    disabled: items.is_empty(),
                                    onclick: {
                                        let items = items.clone();
                                        move |_| {
                                            // From the first not yet seen.
                                            let from = items.iter().find(|i| !i.watched).or(items.first()).cloned();
                                            if let Some(from) = from {
                                                play(items.clone(), from);
                                            }
                                        }
                                    },
                                    Svg { icon: Icon::Play }
                                    "Play"
                                }
                                Confirm {
                                    label: "Delete playlist",
                                    on_confirm: move |_| async move { done(api().delete_playlist(list.id).await) },
                                }
                            }
                        }
                        for (at, item) in items.iter().cloned().enumerate() {
                            div { key: "{item.id}", class: "setting",
                                div {
                                    span {
                                        if let Some(series) = &item.series { "{series}: " }
                                        "{item.title}"
                                    }
                                    if let (Some(season), Some(episode)) = (item.season, item.episode) {
                                        small { "{page::episode_label(season, episode)}" }
                                    }
                                }
                                div { class: "row",
                                    button {
                                        r#type: "button",
                                        class: "quiet icon-only",
                                        "aria-label": "Play from {item.title}",
                                        onclick: {
                                            let (items, item) = (items.clone(), item.clone());
                                            move |_| play(items.clone(), item.clone())
                                        },
                                        Svg { icon: Icon::Play }
                                    }
                                    if at > 0 {
                                        button {
                                            r#type: "button",
                                            class: "quiet",
                                            "aria-label": "Move {item.title} up",
                                            onclick: move |_| async move {
                                                let edit = PlaylistEdit { raise: Some(item.id), ..PlaylistEdit::default() };
                                                done(api().edit_playlist(list.id, &edit).await);
                                            },
                                            "Up"
                                        }
                                    }
                                    button {
                                        r#type: "button",
                                        class: "quiet",
                                        "aria-label": "Remove {item.title}",
                                        onclick: move |_| async move {
                                            let edit = PlaylistEdit { remove: Some(item.id), ..PlaylistEdit::default() };
                                            done(api().edit_playlist(list.id, &edit).await);
                                        },
                                        "Remove"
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
