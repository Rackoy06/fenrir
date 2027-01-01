//! Settings page. For now it manages libraries.

use crate::api::Api;
use dioxus::prelude::*;
use fenrir_domain::api::*;

#[component]
pub fn Settings(
    api: Api,
    is_admin: bool,
    libraries: Vec<Library>,
    on_change: EventHandler<()>,
) -> Element {
    let api = use_signal(|| api);
    let mut notice = use_signal(String::new);
    let mut name = use_signal(String::new);
    let mut path = use_signal(String::new);

    let layout: Vec<LayoutEntry> = libraries
        .iter()
        .map(|l| LayoutEntry {
            id: l.id,
            hidden: l.hidden,
        })
        .collect();
    let save_layout = move |next: Vec<LayoutEntry>| async move {
        if let Err(e) = api().set_layout(&next).await {
            notice.set(e);
        }
        on_change.call(());
    };
    let add = move |event: FormEvent| async move {
        event.prevent_default();
        let library = NewLibrary {
            name: name(),
            path: path(),
        };
        notice.set("Scanning…".into());
        match api().add_and_scan(&library).await {
            Ok(r) => {
                name.set(String::new());
                path.set(String::new());
                notice.set(format!("Added {} files", r.added));
            }
            Err(e) => notice.set(e),
        }
        on_change.call(());
    };
    let last = libraries.len().saturating_sub(1);

    rsx! {
        h2 { "Settings" }
        h3 { "Libraries" }
        p { role: "status", "{notice}" }
        ul { class: "libraries",
            for (index, library) in libraries.into_iter().enumerate() {
                li { key: "{library.id}",
                    div { class: "row",
                        strong { "{library.name}" }
                        label {
                            input {
                                r#type: "checkbox",
                                checked: !library.hidden,
                                onchange: {
                                    let mut next = layout.clone();
                                    next[index].hidden = !next[index].hidden;
                                    move |_| save_layout(next.clone())
                                },
                            }
                            "Show"
                        }
                        button {
                            "aria-label": "Move {library.name} up",
                            disabled: index == 0,
                            onclick: {
                                let mut next = layout.clone();
                                next.swap(index, index.saturating_sub(1));
                                move |_| save_layout(next.clone())
                            },
                            "↑"
                        }
                        button {
                            "aria-label": "Move {library.name} down",
                            disabled: index == last,
                            onclick: {
                                let mut next = layout.clone();
                                next.swap(index, (index + 1).min(last));
                                move |_| save_layout(next.clone())
                            },
                            "↓"
                        }
                    }
                    if is_admin {
                        FolderForm { api: api(), library: library.clone(), notice, on_change }
                    }
                }
            }
        }
        if is_admin {
            h3 { "Add another library" }
            form { class: "row", onsubmit: add,
                input { placeholder: "Name", value: "{name}", oninput: move |e| name.set(e.value()) }
                input { class: "grow", placeholder: "Folder on the server, e.g. /media/anime", value: "{path}", oninput: move |e| path.set(e.value()) }
                button { r#type: "submit", "Add library" }
            }
        }
    }
}

#[component]
fn FolderForm(
    api: Api,
    library: Library,
    notice: Signal<String>,
    on_change: EventHandler<()>,
) -> Element {
    let api = use_signal(|| api);
    let id = library.id;
    let mut path = use_signal(|| library.folder.clone().unwrap_or_default());
    // Removing forgets watch history, so it takes a second press.
    let mut confirming = use_signal(|| false);
    let custom = library.kind == "custom";
    let has_folder = library.folder.is_some();

    let save = move |event: FormEvent| async move {
        event.prevent_default();
        notice.set("Scanning…".into());
        match api().set_folder(id, path()).await {
            Ok(r) => notice.set(format!("Added {} files", r.added)),
            Err(e) => notice.set(e),
        }
        on_change.call(());
    };
    let remove = move |_| async move {
        if !confirming() {
            confirming.set(true);
            return;
        }
        match api().remove_library(id).await {
            Ok(()) => {
                path.set(String::new());
                notice.set("Removed. Your files were not touched.".into());
            }
            Err(e) => notice.set(e),
        }
        confirming.set(false);
        on_change.call(());
    };

    rsx! {
        form { class: "row", onsubmit: save,
            input { class: "grow", "aria-label": "{library.name} folder", placeholder: "Folder on the server, e.g. /media/{library.kind}", value: "{path}", oninput: move |e| path.set(e.value()) }
            button { r#type: "submit", "aria-label": "Save {library.name}", "Save and scan" }
            if custom || has_folder {
                button { r#type: "button", onclick: remove,
                    if confirming() { "Press again to confirm" } else if custom { "Remove" } else { "Clear folder" }
                }
            }
        }
    }
}
