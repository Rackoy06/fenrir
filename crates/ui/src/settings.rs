//! Settings page. For now it manages libraries.

use crate::api::Api;
use crate::icons::{Icon, Svg};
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
    let add = move |path: String| async move {
        // Without a name, the folder's own name will do.
        let typed = name().trim().to_owned();
        let folder_name = path.rsplit(['/', '\\']).find(|part| !part.is_empty());
        let library = NewLibrary {
            name: if typed.is_empty() {
                folder_name.unwrap_or("Library").to_owned()
            } else {
                typed
            },
            media: Some(media()),
            path,
        };
        notice.set("Scanning…".into());
        match api().add_and_scan(&library).await {
            Ok(r) => {
                name.set(String::new());
                notice.set(format!("Added {} files", r.added));
            }
            Err(e) => notice.set(format!("Not added: {e}")),
        }
        on_change.call(());
    };
    let last = libraries.len().saturating_sub(1);

    rsx! {
        div { class: "settings",
        h2 { "Settings" }
        if is_admin {
            ScanSchedule { api: api(), notice }
        }
        h3 { "Libraries" }
        if !notice().is_empty() {
            p { class: "notice", role: "status", "{notice}" }
        }
        ul { class: "libraries",
            for (index, library) in libraries.clone().into_iter().enumerate() {
                li {
                    key: "{library.id}",
                    class: if dragged() == Some(index) { "panel dragged" } else { "panel" },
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
                    div { class: "library-head",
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
                            Svg { icon: Icon::Drag }
                        }
                        strong { "{library.name}" }
                        label { class: "switch",
                            input {
                                r#type: "checkbox",
                                checked: !library.hidden,
                                onchange: {
                                    let mut next = layout.clone();
                                    next[index].hidden = !next[index].hidden;
                                    move |_| save_layout(next.clone())
                                },
                            }
                            "In sidebar"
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
            div { class: "panel row",
                input { placeholder: "Name (optional)", value: "{name}", oninput: move |e| name.set(e.value()) }
                MediaSelect { label: "Type of library", value: media(), on_pick: move |v| media.set(v) }
                button { r#type: "button", "aria-label": "Choose a folder for the new library", onclick: move |_| browsing.toggle(), "Choose folder" }
            }
            if browsing() {
                Picker {
                    api: api(),
                    start: "",
                    on_pick: move |picked| async move {
                        browsing.set(false);
                        add(picked).await;
                    },
                    on_close: move |_| browsing.set(false),
                }
            }
            Metadata { api: api(), on_change }
            crate::accounts::People { api: api(), libraries: libraries.clone() }
        }
        crate::theme::Picker { api: api() }
        Motion { api: api(), on_change }
        crate::accounts::Account { api: api() }
        }
    }
}

/// Whether screens ease in when moving between them.
#[derive(Clone, Copy)]
pub struct Smooth(pub Signal<bool>);

#[component]
fn Motion(api: Api, on_change: EventHandler<()>) -> Element {
    let api = use_signal(|| api);
    let mut choices = use_resource(move || async move { api().preferences().await });
    let saved = match &*choices.read() {
        Some(Ok(saved)) => saved.clone(),
        _ => Preferences::default(),
    };
    let hide = saved.hide_filler;
    let (intro, credits) = (saved.skip_intro, saved.skip_credits);
    let keep = move |wanted: Preferences| async move {
        let _ = api().save_preferences(&wanted).await;
        choices.restart();
    };
    let Smooth(mut smooth) = use_context::<Smooth>();
    let crate::seasons::Compact(mut compact) = use_context::<crate::seasons::Compact>();
    let mut layout = move |narrow: bool| {
        crate::session::save_choice("compact", &narrow.to_string());
        compact.set(narrow);
    };
    rsx! {
        h3 { "Browsing" }
        div { class: "panel settings-list",
            div { class: "setting",
                div {
                    span { "Series view" }
                    small {
                        if compact() { "A poster for each season, opening to its episodes." } else { "Every season down the page, opening at the one you are on." }
                    }
                }
                div { class: "tabs", role: "group", "aria-label": "Series view",
                    button { r#type: "button", "aria-pressed": "{!compact()}", onclick: move |_| layout(false), "Expanded" }
                    button { r#type: "button", "aria-pressed": "{compact()}", onclick: move |_| layout(true), "Compact" }
                }
            }
            label { class: "setting",
                div {
                    span { "Smooth switching" }
                    small { "Screens ease in rather than simply appearing." }
                }
                input {
                    r#type: "checkbox",
                    checked: smooth(),
                    onchange: move |e| {
                        crate::session::save_choice("smooth", &e.checked().to_string());
                        smooth.set(e.checked());
                    },
                }
            }
            label { class: "setting",
                div {
                    span { "Hide anime filler" }
                    small { "Only for you; episodes that mix filler with the story stay. Filler lists from animefillerlist.com." }
                }
                input {
                    r#type: "checkbox",
                    checked: hide,
                    onchange: move |e| async move {
                        let wanted = Preferences { hide_filler: e.checked(), ..saved };
                        keep(wanted).await;
                        on_change.call(());
                    },
                }
            }
            label { class: "setting",
                div {
                    span { "Intros and recaps" }
                    small { "Only for you." }
                }
                SkipSelect {
                    label: "Intros and recaps",
                    value: intro,
                    on_pick: move |skip_intro| async move {
                        keep(Preferences { skip_intro, ..saved }).await;
                    },
                }
            }
            label { class: "setting",
                div {
                    span { "Credits" }
                    small { "At the end of an episode, skipping goes on to the next one." }
                }
                SkipSelect {
                    label: "Credits",
                    value: credits,
                    on_pick: move |skip_credits| async move {
                        keep(Preferences { skip_credits, ..saved }).await;
                    },
                }
            }
            div { class: "setting",
                div {
                    span { "Ratings shown" }
                    small { "Only for you. Press one to hide or show it." }
                }
                div { class: "tabs", role: "group", "aria-label": "Ratings shown",
                    button { r#type: "button", "aria-pressed": "{!saved.hide_imdb}", onclick: move |_| keep(Preferences { hide_imdb: !saved.hide_imdb, ..saved }), "IMDb" }
                    button { r#type: "button", "aria-pressed": "{!saved.hide_tomatoes}", onclick: move |_| keep(Preferences { hide_tomatoes: !saved.hide_tomatoes, ..saved }), "Rotten Tomatoes" }
                    button { r#type: "button", "aria-pressed": "{!saved.hide_other_ratings}", onclick: move |_| keep(Preferences { hide_other_ratings: !saved.hide_other_ratings, ..saved }), "Others" }
                }
            }
        }
    }
}

#[component]
fn SkipSelect(label: &'static str, value: Skip, on_pick: EventHandler<Skip>) -> Element {
    const CHOICES: [(Skip, &str, &str); 3] = [
        (Skip::Ask, "ask", "Show a skip button"),
        (Skip::Automatic, "automatic", "Skip by itself"),
        (Skip::Never, "never", "Play them"),
    ];
    rsx! {
        select {
            "aria-label": label,
            onchange: move |e| {
                if let Some(found) = CHOICES.iter().find(|c| c.1 == e.value()) {
                    on_pick.call(found.0);
                }
            },
            for (choice, name, text) in CHOICES {
                option { value: name, selected: choice == value, "{text}" }
            }
        }
    }
}

/// Where posters and descriptions come from, and the optional key of one's own.
#[component]
fn Metadata(api: Api, on_change: EventHandler<()>) -> Element {
    let api = use_signal(|| api);
    let mut status = use_resource(move || async move { api().key_status().await });
    let mut typed = use_signal(String::new);
    let mut notice = use_signal(String::new);
    let save = move |key: String| async move {
        match api().save_key(key).await {
            Ok(()) => {
                typed.set(String::new());
                notice.set("Saved".into());
            }
            Err(e) => notice.set(format!("Not saved: {e}")),
        }
        status.restart();
        on_change.call(());
    };
    let mut omdb = use_signal(String::new);
    let save_omdb = move |key: String| async move {
        match api().save_omdb_key(key).await {
            Ok(()) => {
                omdb.set(String::new());
                notice.set("Saved".into());
            }
            Err(e) => notice.set(format!("Not saved: {e}")),
        }
        status.restart();
    };
    let mut tvdb = use_signal(String::new);
    let mut pin = use_signal(String::new);
    let save_tvdb = move |key: String, pin_given: String| async move {
        match api().save_tvdb_key(key, pin_given).await {
            Ok(()) => {
                tvdb.set(String::new());
                pin.set(String::new());
                notice.set("Saved".into());
            }
            Err(e) => notice.set(format!("Not saved: {e}")),
        }
        status.restart();
        on_change.call(());
    };
    // The logo is served with the web files.
    let logo = format!("{}/tmdb.svg", api().server.trim_end_matches('/'));

    rsx! {
        h3 { "Posters and descriptions" }
        div { class: "panel",
            if let Some(Ok(status)) = status() {
                p {
                    if status.own {
                        "Using your own TMDB key."
                    } else if status.built_in {
                        "Fetched automatically. Nothing to set up."
                    } else {
                        "Add a free key from The Movie Database to get posters."
                    }
                }
                details { open: !status.own && !status.built_in,
                summary { "Use your own key" }
                div { class: "row",
                    input {
                        class: "grow",
                        r#type: "password",
                        autocomplete: "off",
                        "aria-label": "Your own TMDB key",
                        placeholder: "Your own TMDB key (optional)",
                        value: "{typed}",
                        oninput: move |e| typed.set(e.value()),
                        // Saves on Enter or on leaving the field.
                        onchange: move |_| async move {
                            if !typed().trim().is_empty() {
                                save(typed()).await;
                            }
                        },
                    }
                    if status.own {
                        button { onclick: move |_| save(String::new()), "Remove my key" }
                    }
                }
                }
            }
            if let Some(Ok(status)) = status() {
                details {
                    summary {
                        if status.omdb {
                            "Rotten Tomatoes scores come from OMDb"
                        } else {
                            "Add Rotten Tomatoes scores"
                        }
                    }
                    p { class: "hint",
                        "IMDb ratings need nothing. For Rotten Tomatoes, get a free key at "
                        a { href: "https://www.omdbapi.com/apikey.aspx", target: "_blank", rel: "noreferrer", "omdbapi.com" }
                        ", click the link they email you, and paste the key here."
                    }
                    div { class: "row",
                        input {
                            class: "grow",
                            r#type: "password",
                            autocomplete: "off",
                            "aria-label": "OMDb key",
                            placeholder: "OMDb API key",
                            value: "{omdb}",
                            oninput: move |e| omdb.set(e.value()),
                        }
                        button {
                            disabled: omdb().trim().is_empty(),
                            onclick: move |_| save_omdb(omdb()),
                            "Save"
                        }
                        if status.omdb {
                            button { onclick: move |_| save_omdb(String::new()), "Remove my key" }
                        }
                    }
                }
                details {
                    summary {
                        if status.tvdb {
                            "Shows TMDB does not have come from TheTVDB"
                        } else {
                            "Add TheTVDB for shows TMDB does not have"
                        }
                    }
                    div { class: "row",
                        input {
                            class: "grow",
                            r#type: "password",
                            autocomplete: "off",
                            "aria-label": "TheTVDB key",
                            placeholder: "TheTVDB API key",
                            value: "{tvdb}",
                            oninput: move |e| tvdb.set(e.value()),
                        }
                        input {
                            r#type: "password",
                            autocomplete: "off",
                            "aria-label": "TheTVDB PIN",
                            placeholder: "PIN, if your key has one",
                            value: "{pin}",
                            oninput: move |e| pin.set(e.value()),
                        }
                        button {
                            disabled: tvdb().trim().is_empty(),
                            onclick: move |_| save_tvdb(tvdb(), pin()),
                            "Save"
                        }
                        if status.tvdb_own {
                            button { onclick: move |_| save_tvdb(String::new(), String::new()), "Remove my key" }
                        }
                    }
                }
            }
            if let Some(Ok(status)) = status() {
                if status.total > 0 {
                    p { "{status.with_posters} of {status.total} films and shows have posters." }
                }
                if let Some(why) = status.problem {
                    p { class: "error", "Something went wrong: {why}. Check for new files to try again." }
                }
            }
            p { class: "notice", role: "status", "{notice}" }
            p { class: "attribution",
                img { src: "{logo}", alt: "The Movie Database (TMDB)" }
                small { "This product uses the TMDB API but is not endorsed or certified by TMDB." }
            }
            if status().is_some_and(|s| s.is_ok_and(|s| s.tvdb)) {
                crate::credit::Tvdb {}
            }
            crate::credit::Imdb {}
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
    let refresh = move || async move {
        match api().refresh_library(id).await {
            Ok(()) => notice.set(String::new()),
            Err(e) => notice.set(e),
        }
        on_change.call(());
    };
    let save_details = move || async move {
        let edit = LibraryEdit {
            name: name(),
            media: Some(media()),
        };
        match api().edit_library(id, edit).await {
            Ok(()) => notice.set("Saved".into()),
            Err(e) => notice.set(format!("Not saved: {e}")),
        }
        on_change.call(());
    };
    let add_path = move |folder: String| async move {
        match api().add_folder(id, folder).await {
            Ok(()) => {
                // Show the saved folder at once; the scan can take a long time.
                on_change.call(());
                scan().await;
            }
            Err(e) => notice.set(format!("Not saved: {e}")),
        }
    };

    rsx! {
        div { class: "row",
            small { class: "grow",
                if library.folders.is_empty() { "Add the folder where these are kept." }
                for folder in &library.folders {
                    span { class: "path", "{plain_path(&folder.path)}" }
                }
            }
            // Nothing to check until there is a folder.
            if !library.folders.is_empty() {
                button { class: "quiet", "aria-label": "Check {library.name} for new files", onclick: move |_| scan(), "Check for new files" }
                if library.media != "other" {
                    button { class: "quiet", "aria-label": "Update details for {library.name}", disabled: library.scanning, onclick: move |_| refresh(), "Update details" }
                }
            }
            button { "aria-label": "Add folder to {library.name}", "aria-expanded": "{browsing}", onclick: move |_| browsing.toggle(), "Add folder" }
            button { "aria-label": "Edit {library.name}", "aria-expanded": "{open}", onclick: move |_| open.toggle(), "Edit" }
        }
        if library.scanning {
            p { class: "notice", "Working… posters appear as they arrive." }
        }
        if library.media == "other" && !library.folders.is_empty() {
            p { class: "notice", "To get posters, press Edit and say whether these are films, TV or anime." }
        }
        if !notice().is_empty() {
            p { class: "notice", role: "status", "{notice}" }
        }
        if browsing() {
            Picker {
                api: api(),
                start: "",
                on_pick: move |picked| async move {
                    browsing.set(false);
                    add_path(picked).await;
                },
                on_close: move |_| browsing.set(false),
            }
        }
        if open() {
            div { class: "editor",
                div { class: "row",
                    input {
                        class: "grow",
                        "aria-label": "{library.name} name",
                        value: "{name}",
                        oninput: move |e| name.set(e.value()),
                        // Saves on Enter or on leaving the field.
                        onchange: move |_| save_details(),
                    }
                    if library.kind == "custom" {
                        MediaSelect {
                            label: "{library.name} type",
                            value: media(),
                            on_pick: move |v| async move {
                                media.set(v);
                                save_details().await;
                            },
                        }
                    }
                }
                for folder in library.folders.clone() {
                    FolderRow { key: "{folder.id}", api: api(), library: id, folder, notice, on_change }
                }
                if library.media == "anime" {
                    Shoko { api: api(), library: id, scanning: library.scanning, on_change }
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

/// Optional: take an anime library's organisation from Shoko instead of TMDB.
#[component]
fn Shoko(api: Api, library: i64, scanning: bool, on_change: EventHandler<()>) -> Element {
    let api = use_signal(|| api);
    let mut status = use_resource(move || async move { api().shoko(library).await });
    // A sync has finished, or started, since this was last read.
    let mut was_scanning = use_signal(|| scanning);
    if was_scanning() != scanning {
        was_scanning.set(scanning);
        status.restart();
    }
    let mut url = use_signal(String::new);
    // The account a new Shoko server comes with.
    let mut username = use_signal(|| "Default".to_string());
    let mut password = use_signal(String::new);
    let mut notice = use_signal(String::new);
    let mut done = move |result: Result<(), String>| {
        match result {
            Ok(()) => {
                password.set(String::new());
                notice.set(String::new());
            }
            Err(e) => notice.set(e),
        }
        status.restart();
        on_change.call(());
    };
    let Some(Ok(state)) = status() else {
        return rsx! {};
    };

    rsx! {
        details { class: "shoko", open: state.linked,
            summary { "Shoko (optional, for anime)" }
            if state.linked {
                p {
                    "Linked to {state.url}. "
                    if scanning {
                        "Reading from Shoko…"
                    } else {
                        "{state.matched} of {state.total} files recognised."
                    }
                }
                if let Some(why) = &state.error {
                    p { class: "error", "Last sync had a problem: {why}" }
                }
                div { class: "row",
                    label { class: "switch",
                        input {
                            r#type: "checkbox",
                            checked: state.groups,
                            onchange: move |e| async move {
                                done(api().shoko_groups(library, e.checked()).await);
                            },
                        }
                        "One show per Shoko group"
                    }
                    Confirm {
                        label: "Unlink",
                        on_confirm: move |_| async move {
                            done(api().unlink_shoko(library).await);
                        },
                    }
                }
            } else {
                p { "Link Shoko to use its groups, titles and artwork. Without it, TMDB is used." }
                form { class: "row",
                    onsubmit: move |e: FormEvent| {
                        e.prevent_default();
                        notice.set("Linking…".into());
                        let link = ShokoLink { url: url(), username: username(), password: password() };
                        async move { done(api().link_shoko(library, &link).await) }
                    },
                    input { class: "grow", "aria-label": "Shoko address", placeholder: "Address, e.g. 192.168.1.10:8111", value: "{url}", oninput: move |e| url.set(e.value()) }
                    input { "aria-label": "Shoko username", value: "{username}", autocomplete: "off", oninput: move |e| username.set(e.value()) }
                    input { "aria-label": "Shoko password", r#type: "password", placeholder: "Password", value: "{password}", autocomplete: "off", oninput: move |e| password.set(e.value()) }
                    button { r#type: "submit", class: "primary", "Link" }
                }
            }
            if !notice().is_empty() {
                p { class: "notice", role: "status", "{notice}" }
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
    let mut path = use_signal(|| plain_path(&folder.path));

    let save = move || async move {
        match api().change_folder(library, id, path()).await {
            Ok(()) => {
                notice.set("Scanning…".into());
                match api().scan(library).await {
                    Ok(r) => notice.set(format!("Added {} files", r.added)),
                    Err(e) => notice.set(e),
                }
            }
            Err(e) => notice.set(format!("Not saved: {e}")),
        }
        on_change.call(());
    };

    rsx! {
        div { class: "row",
            input { class: "grow", "aria-label": "Folder {plain_path(&folder.path)}", value: "{path}", oninput: move |e| path.set(e.value()), onchange: move |_| save() }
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
pub fn Confirm(label: String, on_confirm: EventHandler<()>) -> Element {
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

/// Windows' long form of a path means nothing to a reader.
fn plain_path(path: &str) -> String {
    path.strip_prefix(r"\\?\").unwrap_or(path).to_string()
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
    let mut current = use_resource(move || async move { api().settings().await });
    // Drawn only once the stored value is known, so it is never misreported.
    let Some(Ok(settings)) = current() else {
        return rsx! {};
    };
    let ServerSettings {
        scan_minutes,
        sync_appearance,
        find_intros,
    } = settings;
    rsx! {
        div { class: "panel settings-list",
        label { class: "setting",
            "Check for new files automatically"
            select {
                "aria-label": "Automatic scanning",
                onchange: move |e| async move {
                    let Ok(scan_minutes) = e.value().parse() else { return };
                    match api().save_settings(ServerSettings { scan_minutes, sync_appearance, find_intros }).await {
                        Ok(()) => notice.set("Saved".into()),
                        Err(e) => notice.set(e),
                    }
                    current.restart();
                },
                for (minutes, label) in SCHEDULES {
                    option { value: "{minutes}", selected: scan_minutes == minutes, "{label}" }
                }
            }
        }
        label { class: "setting",
            "Colours follow each person to their other devices"
            input {
                r#type: "checkbox",
                checked: sync_appearance,
                onchange: move |e| async move {
                    let sync_appearance = e.checked();
                    match api().save_settings(ServerSettings { scan_minutes, sync_appearance, find_intros }).await {
                        Ok(()) => notice.set("Saved".into()),
                        Err(e) => notice.set(e),
                    }
                    current.restart();
                },
            }
        }
        label { class: "setting",
            "Find intros and credits in TV and anime"
            input {
                r#type: "checkbox",
                checked: find_intros,
                onchange: move |e| async move {
                    let find_intros = e.checked();
                    match api().save_settings(ServerSettings { scan_minutes, sync_appearance, find_intros }).await {
                        Ok(()) => notice.set("Saved".into()),
                        Err(e) => notice.set(e),
                    }
                    current.restart();
                },
            }
        }
        }
    }
}

const MEDIA_TYPES: [(&str, &str); 4] = [
    ("movies", "Movies"),
    ("tv", "TV"),
    ("anime", "Anime"),
    ("other", "Other (no posters)"),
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

/// Walks the server's folders, or takes a pasted path.
#[component]
fn Picker(
    api: Api,
    start: String,
    on_pick: EventHandler<String>,
    on_close: EventHandler<()>,
) -> Element {
    let api = use_signal(|| api);
    let mut path = use_signal(|| start.clone());
    let mut typed = use_signal(|| start.clone());
    // What the user typed must not be overwritten by a listing arriving late.
    let mut edited = use_signal(|| false);
    let mut go = move |next: String| {
        edited.set(false);
        path.set(next);
    };
    let listing = use_resource(move || async move {
        let found = api().browse(&path()).await;
        if let Ok(found) = &found
            && !*edited.peek()
        {
            typed.set(found.path.clone());
        }
        found
    });

    rsx! {
        div { class: "picker",
            form { class: "row",
                onsubmit: move |e: FormEvent| {
                    e.prevent_default();
                    go(typed());
                },
                input { class: "grow", "aria-label": "Folder path", placeholder: "Paste a path, or pick below", value: "{typed}", oninput: move |e| {
                    edited.set(true);
                    typed.set(e.value());
                } }
                button { r#type: "button", class: "primary", onclick: move |_| on_pick.call(typed()), "Use this folder" }
                button { r#type: "button", onclick: move |_| on_close.call(()), "Cancel" }
            }
            match listing() {
                None => rsx! { p { "Loading…" } },
                Some(Err(e)) => rsx! {
                    p { class: "error", "{e}" }
                    button { r#type: "button", onclick: move |_| go(String::new()), "Start again" }
                },
                Some(Ok(found)) => rsx! {
                    ul {
                        if let Some(parent) = found.parent.clone() {
                            li { button { r#type: "button", onclick: move |_| go(parent.clone()), "⬑ Up" } }
                        }
                        if found.folders.is_empty() { li { "No folders inside this one." } }
                        for folder in found.folders.clone() {
                            li { key: "{folder.path}",
                                button { r#type: "button", onclick: move |_| go(folder.path.clone()), "{folder.name}" }
                            }
                        }
                    }
                },
            }
        }
    }
}
