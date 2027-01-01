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
    let mut media = use_signal(|| "movies".to_string());
    let mut browsing = use_signal(|| false);
    // Position of the library being dragged.
    let mut dragged = use_signal(|| None::<usize>);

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
            media: Some(media()),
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
        if is_admin {
            ScanSchedule { api: api(), notice }
        }
        h3 { "Libraries" }
        p { role: "status", "{notice}" }
        ul { class: "libraries",
            for (index, library) in libraries.into_iter().enumerate() {
                li {
                    key: "{library.id}",
                    class: if dragged() == Some(index) { "dragged" },
                    ondragover: move |e| {
                        if dragged().is_some() {
                            e.prevent_default();
                        }
                    },
                    ondrop: {
                        let layout = layout.clone();
                        move |e: DragEvent| {
                            e.prevent_default();
                            let mut next = layout.clone();
                            let from = dragged.take().filter(|from| *from != index && *from < next.len());
                            async move {
                                if let Some(from) = from {
                                    let moved = next.remove(from);
                                    next.insert(index, moved);
                                    save_layout(next).await;
                                }
                            }
                        }
                    },
                    div { class: "row",
                        span {
                            class: "handle",
                            draggable: "true",
                            title: "Drag to reorder, or focus and press the up and down keys",
                            role: "button",
                            tabindex: "0",
                            "aria-label": "Reorder {library.name}",
                            // Without a pointer, the arrow keys move the library.
                            onkeydown: {
                                let layout = layout.clone();
                                move |e: KeyboardEvent| {
                                    let to = match e.key() {
                                        Key::ArrowUp => index.checked_sub(1),
                                        Key::ArrowDown => (index < last).then_some(index + 1),
                                        _ => None,
                                    };
                                    if matches!(e.key(), Key::ArrowUp | Key::ArrowDown) {
                                        e.prevent_default();
                                    }
                                    let mut next = layout.clone();
                                    async move {
                                        if let Some(to) = to {
                                            next.swap(index, to);
                                            save_layout(next).await;
                                        }
                                    }
                                }
                            },
                            ondragstart: move |e| {
                                // Firefox only starts a drag that carries data.
                                let _ = e.data_transfer().set_data("text/plain", "library");
                                dragged.set(Some(index));
                            },
                            ondragend: move |_| dragged.set(None),
                            "⠿"
                        }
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
                    }
                    if is_admin {
                        Editor { api: api(), library: library.clone(), on_change }
                    }
                }
            }
        }
        if is_admin {
            h3 { "Add another library" }
            form { class: "row settings-form", onsubmit: add,
                input { placeholder: "Name", value: "{name}", oninput: move |e| name.set(e.value()) }
                MediaSelect { label: "Type of library", value: media(), on_pick: move |v| media.set(v) }
                input { class: "grow", placeholder: "Folder on the server, e.g. /media/anime", value: "{path}", oninput: move |e| path.set(e.value()) }
                button { r#type: "button", "aria-label": "Browse for the new library", onclick: move |_| browsing.toggle(), "Browse" }
                button { r#type: "submit", "Add library" }
            }
            if browsing() {
                Picker {
                    api: api(),
                    start: path(),
                    on_pick: move |picked| {
                        path.set(picked);
                        browsing.set(false);
                    },
                    on_close: move |_| browsing.set(false),
                }
            }
        }
    }
}

/// Scan button, and an Edit panel for the name and folders.
#[component]
fn Editor(api: Api, library: Library, on_change: EventHandler<()>) -> Element {
    let api = use_signal(|| api);
    // Messages appear beside the library they are about.
    let mut notice = use_signal(String::new);
    let mut browsing = use_signal(|| false);
    let id = library.id;
    let mut open = use_signal(|| false);
    let mut name = use_signal(|| library.name.clone());
    let mut media = use_signal(|| library.media.clone());
    let mut added = use_signal(String::new);

    // Every change to folders is followed by a scan, so it shows at once.
    let scan = move || async move {
        notice.set("Scanning…".into());
        match api().scan(id).await {
            Ok(r) if r.errors > 0 => notice.set(format!(
                "Added {} files; {} could not be read",
                r.added, r.errors
            )),
            Ok(r) => notice.set(format!("Added {} files", r.added)),
            Err(e) => notice.set(e),
        }
        on_change.call(());
    };
    let rename = move |event: FormEvent| async move {
        event.prevent_default();
        let edit = LibraryEdit {
            name: name(),
            media: Some(media()),
        };
        match api().edit_library(id, edit).await {
            Ok(()) => notice.set("Saved".into()),
            Err(e) => notice.set(e),
        }
        on_change.call(());
    };
    let add_path = move |folder: String| async move {
        match api().add_folder(id, folder).await {
            Ok(()) => {
                added.set(String::new());
                // Show the saved folder at once; the scan can take a long time.
                on_change.call(());
                scan().await;
            }
            Err(e) => notice.set(format!("Not saved: {e}")),
        }
    };
    let add = move |event: FormEvent| async move {
        event.prevent_default();
        add_path(added()).await;
    };

    rsx! {
        div { class: "row",
            small { class: "grow",
                if library.folders.is_empty() { "No folder yet" }
                for folder in &library.folders {
                    span { class: "path", "{folder.path}" }
                }
            }
            button { "aria-label": "Scan {library.name}", disabled: library.folders.is_empty(), onclick: move |_| scan(), "Scan" }
            button { "aria-label": "Edit {library.name}", "aria-expanded": "{open}", onclick: move |_| open.toggle(),
                if library.folders.is_empty() { "Add folder" } else { "Edit" }
            }
        }
        if library.scanning {
            p { class: "notice", "Scanning… new items appear when it finishes." }
        }
        if !notice().is_empty() {
            p { class: "notice", role: "status", "{notice}" }
        }
        if open() {
            div { class: "editor",
                form { class: "row", onsubmit: rename,
                    input { class: "grow", "aria-label": "{library.name} name", value: "{name}", oninput: move |e| name.set(e.value()) }
                    if library.kind == "custom" {
                        MediaSelect { label: "{library.name} type", value: media(), on_pick: move |v| media.set(v) }
                    }
                    button { r#type: "submit", "aria-label": "Save details of {library.name}", "Save name" }
                }
                for folder in library.folders.clone() {
                    FolderRow { key: "{folder.id}", api: api(), library: id, folder, notice, on_change }
                }
                form { class: "row", onsubmit: add,
                    input { class: "grow", "aria-label": "{library.name} folder", placeholder: "Folder on the server, e.g. /media/{library.media}", value: "{added}", oninput: move |e| added.set(e.value()) }
                    button { r#type: "button", "aria-label": "Browse for {library.name}", onclick: move |_| browsing.toggle(), "Browse" }
                    button { r#type: "submit", "aria-label": "Add folder to {library.name}", "Add folder" }
                }
                if browsing() {
                    Picker {
                        api: api(),
                        start: added(),
                        on_pick: move |picked| async move {
                            browsing.set(false);
                            add_path(picked).await;
                        },
                        on_close: move |_| browsing.set(false),
                    }
                }
                if library.media == "anime" {
                    p { strong { "Shoko" } ": linking for metadata and ordering is not built yet." }
                }
                if library.kind == "custom" {
                    Confirm {
                        label: "Remove library",
                        on_confirm: move |_| async move {
                            match api().remove_library(id).await {
                                Ok(()) => notice.set("Removed. Your files were not touched.".into()),
                                Err(e) => notice.set(e),
                            }
                            on_change.call(());
                        },
                    }
                }
            }
        }
    }
}

#[component]
fn FolderRow(
    api: Api,
    library: i64,
    folder: LibraryFolder,
    notice: Signal<String>,
    on_change: EventHandler<()>,
) -> Element {
    let api = use_signal(|| api);
    let id = folder.id;
    let mut path = use_signal(|| folder.path.clone());

    let save = move |event: FormEvent| async move {
        event.prevent_default();
        match api().change_folder(library, id, path()).await {
            Ok(()) => {
                notice.set("Scanning…".into());
                match api().scan(library).await {
                    Ok(r) => notice.set(format!("Added {} files", r.added)),
                    Err(e) => notice.set(e),
                }
            }
            Err(e) => notice.set(e),
        }
        on_change.call(());
    };

    rsx! {
        form { class: "row", onsubmit: save,
            input { class: "grow", "aria-label": "Folder {folder.path}", value: "{path}", oninput: move |e| path.set(e.value()) }
            button { r#type: "submit", "Save" }
            Confirm {
                label: "Remove folder",
                on_confirm: move |_| async move {
                    match api().remove_folder(library, id).await {
                        Ok(()) => notice.set("Removed. Your files were not touched.".into()),
                        Err(e) => notice.set(e),
                    }
                    on_change.call(());
                },
            }
        }
    }
}

/// Removing forgets watch history, so it takes a second press.
#[component]
fn Confirm(label: String, on_confirm: EventHandler<()>) -> Element {
    let mut armed = use_signal(|| false);
    rsx! {
        button {
            r#type: "button",
            onclick: move |_| {
                if armed() {
                    on_confirm.call(());
                }
                armed.toggle();
            },
            if armed() { "Press again to confirm" } else { "{label}" }
        }
    }
}

const SCHEDULES: [(i64, &str); 5] = [
    (0, "Off"),
    (15, "Every 15 minutes"),
    (60, "Every hour"),
    (360, "Every 6 hours"),
    (1440, "Once a day"),
];

#[component]
fn ScanSchedule(api: Api, notice: Signal<String>) -> Element {
    let api = use_signal(|| api);
    let current = use_resource(move || async move { api().settings().await });
    // Drawn only once the stored value is known, so it is never misreported.
    let Some(Ok(settings)) = current() else {
        return rsx! {};
    };
    rsx! {
        label { class: "row",
            "Scan for new files automatically"
            select {
                "aria-label": "Automatic scanning",
                onchange: move |e| async move {
                    let Ok(scan_minutes) = e.value().parse() else { return };
                    match api().save_settings(ServerSettings { scan_minutes }).await {
                        Ok(()) => notice.set("Saved".into()),
                        Err(e) => notice.set(e),
                    }
                },
                for (minutes, label) in SCHEDULES {
                    option { value: "{minutes}", selected: settings.scan_minutes == minutes, "{label}" }
                }
            }
        }
    }
}

const MEDIA_TYPES: [(&str, &str); 4] = [
    ("movies", "Movies"),
    ("tv", "TV"),
    ("anime", "Anime"),
    ("other", "Other"),
];

#[component]
fn MediaSelect(label: String, value: String, on_pick: EventHandler<String>) -> Element {
    rsx! {
        select { "aria-label": "{label}", onchange: move |e| on_pick.call(e.value()),
            for (id, text) in MEDIA_TYPES {
                option { value: id, selected: value == id, "{text}" }
            }
        }
    }
}

/// Walks the server's folders. Typing a path first starts there.
#[component]
fn Picker(
    api: Api,
    start: String,
    on_pick: EventHandler<String>,
    on_close: EventHandler<()>,
) -> Element {
    let api = use_signal(|| api);
    let mut path = use_signal(|| start.clone());
    let listing = use_resource(move || async move { api().browse(&path()).await });

    rsx! {
        div { class: "picker",
            match listing() {
                None => rsx! { p { "Loading…" } },
                Some(Err(e)) => rsx! {
                    p { class: "error", "{e}" }
                    button { r#type: "button", onclick: move |_| path.set(String::new()), "Start again" }
                },
                Some(Ok(found)) => rsx! {
                    div { class: "row",
                        span { class: "grow path", "{found.path}" }
                        if let Some(parent) = found.parent.clone() {
                            button { r#type: "button", onclick: move |_| path.set(parent.clone()), "Up" }
                        }
                        button { r#type: "button", class: "primary", onclick: move |_| on_pick.call(found.path.clone()), "Use this folder" }
                    }
                    ul {
                        if found.folders.is_empty() { li { "No folders inside this one." } }
                        for folder in found.folders.clone() {
                            li { key: "{folder.path}",
                                button { r#type: "button", onclick: move |_| path.set(folder.path.clone()), "{folder.name}" }
                            }
                        }
                    }
                },
            }
            button { r#type: "button", onclick: move |_| on_close.call(()), "Cancel" }
        }
    }
}
