//! For the administrator: who is watching and how, what the server holds, and
//! copies of its database.

use crate::api::Api;
use crate::settings::Confirm;
use dioxus::prelude::*;
use fenrir_domain::api::*;

/// How long between looks while this page is open.
const WAIT: &str = "await new Promise((r) => setTimeout(r, 5000)); return 0;";

fn size(bytes: i64) -> String {
    match bytes as f64 {
        b if b >= 1e12 => format!("{:.1} TB", b / 1e12),
        b if b >= 1e9 => format!("{:.1} GB", b / 1e9),
        b if b >= 1e6 => format!("{:.1} MB", b / 1e6),
        b => format!("{:.0} KB", b / 1e3),
    }
}

fn length(seconds: i64) -> String {
    match seconds {
        s if s < 60 => "under a minute".into(),
        s if s < 3600 => format!("{} min", s / 60),
        s if s < 172_800 => format!("{} hours", s / 3600),
        s => format!("{} days", s / 86400),
    }
}

fn clock(ms: i64) -> String {
    let s = ms / 1000;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

#[component]
pub fn Dashboard(api: Api) -> Element {
    let api = use_signal(|| api);
    let mut found = use_resource(move || async move { api().dashboard().await });
    let mut notice = use_signal(String::new);
    use_future(move || async move {
        while document::eval(WAIT).join::<i64>().await.is_ok() {
            found.restart();
        }
    });
    // Says how an action went and shows the result.
    let mut done = move |result: Result<(), String>, good: &str| {
        notice.set(match result {
            Ok(()) => good.to_owned(),
            Err(e) => e,
        });
        found.restart();
    };

    let state = match &*found.read() {
        Some(Ok(state)) => state.clone(),
        Some(Err(e)) => return rsx! { p { class: "error", "{e}" } },
        None => return rsx! { p { "Loading…" } },
    };
    let up = length(state.uptime_seconds);

    rsx! {
        div { class: "settings dashboard",
            h2 { "Dashboard" }
            h3 { "Now playing" }
            div { class: "panel settings-list",
                if state.now_playing.is_empty() {
                    div { class: "setting", div { small { "Nobody is watching." } } }
                }
                for watching in state.now_playing.clone() {
                    div { class: "setting",
                        div {
                            span {
                                if let Some(show) = &watching.show { "{show}: " }
                                "{watching.title}"
                            }
                            small { "{watching.who} on {watching.device}" }
                            small { "{watching.how}" }
                        }
                        div { class: "where",
                            if watching.duration_ms > 0 {
                                progress { max: "{watching.duration_ms}", value: "{watching.position_ms}" }
                                small { "{clock(watching.position_ms)} of {clock(watching.duration_ms)}" }
                            }
                            if watching.idle_seconds > 40 {
                                small { "Paused or stopped {length(watching.idle_seconds)} ago" }
                            }
                        }
                    }
                }
            }
            h3 { "Server" }
            div { class: "panel settings-list",
                for library in state.libraries.clone() {
                    div { class: "setting",
                        div {
                            span { "{library.name}" }
                            if library.busy {
                                small { "Looking for files and details…" }
                            }
                        }
                        small { "{library.items} items, {size(library.bytes)}" }
                    }
                }
                if state.to_listen > 0 {
                    div { class: "setting",
                        div {
                            span { "Intros and credits" }
                            small { "Episodes listened to so far. It waits while anyone is watching." }
                        }
                        small { "{state.listened} of {state.to_listen}" }
                    }
                }
                if let Some(problem) = &state.problem {
                    div { class: "setting",
                        div { span { "Last problem with details" } small { class: "error", "{problem}" } }
                    }
                }
                div { class: "setting",
                    div { span { "Fenrir {state.version}" } }
                    small { "Running for {up}" }
                }
            }
            h3 { "Backups" }
            div { class: "panel settings-list",
                div { class: "setting",
                    div {
                        span { "Database" }
                        small { "Accounts, libraries, watch history and details. Not your media. A copy is made daily and the last seven are kept, and one before each update. Keep downloaded copies private." }
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| async move { done(api().back_up().await, "Backed up.") },
                        "Back up now"
                    }
                }
                if state.restore_waiting {
                    div { class: "setting",
                        div {
                            span { "Ready to restore" }
                            small { "Restart the Fenrir container to finish. Everyone signs in again; what is here now is backed up first." }
                        }
                        button {
                            r#type: "button",
                            onclick: move |_| async move { done(api().cancel_restore().await, "Cancelled.") },
                            "Cancel restore"
                        }
                    }
                }
                for backup in state.backups.clone() {
                    div { key: "{backup.name}", class: "setting",
                        div {
                            span { if backup.automatic { "Daily copy" } else { "Copy" } }
                            small { "Made {length(backup.age_seconds)} ago, {size(backup.bytes)}" }
                        }
                        div { class: "row",
                            if cfg!(target_arch = "wasm32") {
                                button {
                                    r#type: "button",
                                    onclick: {
                                        let name = backup.name.clone();
                                        move |_| {
                                            let name = name.clone();
                                            async move {
                                                match api().backup_address(&name).await {
                                                    Ok(url) => {
                                                        document::eval(&format!("window.location.href = {url:?};"));
                                                    }
                                                    Err(e) => notice.set(e),
                                                }
                                            }
                                        }
                                    },
                                    "Download"
                                }
                            }
                            Confirm {
                                label: "Restore",
                                on_confirm: {
                                    let name = backup.name.clone();
                                    move |_| {
                                        let name = name.clone();
                                        async move { done(api().restore(&name).await, "Restart the container to finish.") }
                                    }
                                },
                            }
                        }
                    }
                }
            }
            if !notice().is_empty() {
                p { class: "notice", role: "status", "{notice}" }
            }
            Import { api: api() }
        }
    }
}

/// Brings watch history over from another server: look first, then do it.
#[component]
fn Import(api: Api) -> Element {
    let api = use_signal(|| api);
    let people = use_resource(move || async move { api().people().await.unwrap_or_default() });
    let mut request = use_signal(ImportRequest::default);
    let mut report = use_signal(|| None::<ImportReport>);
    let mut problem = use_signal(String::new);
    let mut working = use_signal(|| false);
    let listed = people.read().clone().unwrap_or_default();
    let first = listed.first().map_or(0, |p| p.id);
    let plex = request.read().source == ImportSource::Plex;

    let run = move |apply: bool| async move {
        let mut wanted = request.peek().clone();
        wanted.apply = apply;
        if wanted.into == 0 {
            wanted.into = first;
        }
        working.set(true);
        problem.set(String::new());
        match api().import(&wanted).await {
            Ok(found) => report.set(Some(found)),
            Err(e) => {
                report.set(None);
                problem.set(e);
            }
        }
        working.set(false);
    };
    // A report is only good for what was asked; any change asks again.
    let mut change = move |edit: &dyn Fn(&mut ImportRequest)| {
        edit(&mut request.write());
        report.set(None);
    };

    rsx! {
        h3 { "Bring over watch history" }
        div { class: "panel settings-list",
            form { class: "edit import",
                onsubmit: move |e: FormEvent| async move {
                    e.prevent_default();
                    run(false).await;
                },
                p { class: "hint",
                    "Reads what was watched on Plex or Jellyfin and marks the same here. Nothing there changes, nothing here is unmarked, and the key is not kept."
                }
                label { "From"
                    select { "aria-label": "From",
                        onchange: move |e| change(&|r| r.source = if e.value() == "jellyfin" { ImportSource::Jellyfin } else { ImportSource::Plex }),
                        option { value: "plex", "Plex" }
                        option { value: "jellyfin", "Jellyfin" }
                    }
                }
                label { "Address"
                    input { placeholder: if plex { "http://192.168.1.10:32400" } else { "http://192.168.1.10:8096" }, value: "{request.read().url}", oninput: move |e| change(&|r| r.url = e.value()) }
                }
                label { if plex { "Plex token" } else { "Jellyfin API key" }
                    input { r#type: "password", autocomplete: "off", value: "{request.read().token}", oninput: move |e| change(&|r| r.token = e.value()) }
                }
                if !plex {
                    label { "Whose history on Jellyfin"
                        input { value: "{request.read().user}", oninput: move |e| change(&|r| r.user = e.value()) }
                    }
                }
                label { "Give it to"
                    select { "aria-label": "Give it to",
                        onchange: move |e| change(&|r| r.into = e.value().parse().unwrap_or(0)),
                        for person in listed.clone() {
                            option { value: "{person.id}", "{person.username}" }
                        }
                    }
                }
                div { class: "row",
                    button { r#type: "submit", disabled: working() || request.read().url.is_empty() || request.read().token.is_empty(),
                        if working() { "Reading…" } else { "See what would change" }
                    }
                }
                if !problem().is_empty() {
                    p { class: "error", role: "alert", "{problem}" }
                }
                if let Some(found) = report() {
                    div { class: "report", role: "status",
                        p {
                            if found.applied {
                                "Done: {found.watched} marked watched and {found.positions} places to resume from."
                            } else {
                                "{found.watched} to mark watched and {found.positions} places to resume from, out of {found.found} played titles."
                            }
                        }
                        small { "{found.unchanged} already up to date here; {found.unmatched} not found here." }
                        if !found.missing.is_empty() {
                            details {
                                summary { "Not found here" }
                                ul {
                                    for name in found.missing.clone() {
                                        li { "{name}" }
                                    }
                                }
                            }
                        }
                        if !found.applied && found.watched + found.positions > 0 {
                            button { r#type: "button", class: "primary", disabled: working(), onclick: move |_| run(true), "Bring them over" }
                        }
                    }
                }
            }
        }
    }
}
