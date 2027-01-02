//! Settings for the people on a server, and for one's own account.

use crate::api::Api;
use crate::settings::Confirm;
use dioxus::prelude::*;
use fenrir_domain::api::*;

/// For the administrator: who may sign in, and what each may see.
#[component]
pub fn People(api: Api, libraries: Vec<Library>) -> Element {
    let api = use_signal(|| api);
    let mut people = use_resource(move || async move { api().people().await });
    let mut notice = use_signal(String::new);
    let mut name = use_signal(String::new);
    let mut password = use_signal(String::new);
    let libraries: Vec<(i64, String)> = libraries
        .into_iter()
        .filter(|l| l.ready)
        .map(|l| (l.id, l.name))
        .collect();
    let every: Vec<i64> = libraries.iter().map(|l| l.0).collect();
    let mut said = move |done: Result<(), String>, good: &str| {
        notice.set(match done {
            Ok(()) => good.to_owned(),
            Err(e) => e,
        });
        people.restart();
    };
    let others: Vec<Member> = match &*people.read() {
        Some(Ok(list)) => list.iter().filter(|p| !p.is_admin).cloned().collect(),
        _ => Vec::new(),
    };

    rsx! {
        h3 { "People" }
        div { class: "panel settings-list",
            for person in others {
                MemberRow { key: "{person.id}", api: api(), person, libraries: libraries.clone(), on_done: move |(done, good): (Result<(), String>, String)| said(done, &good) }
            }
            form { class: "setting",
                onsubmit: move |e: FormEvent| {
                    e.prevent_default();
                    let person = NewMember {
                        username: name().trim().to_owned(),
                        password: password(),
                        library_ids: every.clone(),
                    };
                    async move {
                        let done = api().add_person(&person).await;
                        if done.is_ok() {
                            name.set(String::new());
                            password.set(String::new());
                        }
                        said(done, "Added. They can see every library; untick any they should not.");
                    }
                },
                div {
                    span { "Add someone" }
                    small { "A name and a password of at least eight characters." }
                }
                div { class: "row",
                    input { "aria-label": "Their name", placeholder: "Name", autocomplete: "off", value: "{name}", oninput: move |e| name.set(e.value()) }
                    input { "aria-label": "Their password", r#type: "password", placeholder: "Password", autocomplete: "new-password", value: "{password}", oninput: move |e| password.set(e.value()) }
                    button { r#type: "submit", disabled: name().trim().is_empty() || password().is_empty(), "Add" }
                }
            }
            if !notice().is_empty() {
                p { class: "notice", role: "status", "{notice}" }
            }
        }
    }
}

#[component]
fn MemberRow(
    api: Api,
    person: Member,
    libraries: Vec<(i64, String)>,
    on_done: EventHandler<(Result<(), String>, String)>,
) -> Element {
    let api = use_signal(|| api);
    let id = person.id;
    let mut password = use_signal(String::new);
    rsx! {
        div { class: "setting", role: "group", "aria-label": "{person.username}",
            div {
                span { "{person.username}" }
                div { class: "row checks",
                    for (library, title) in libraries {
                        label { key: "{library}", class: "switch",
                            input {
                                r#type: "checkbox",
                                checked: person.library_ids.contains(&library),
                                onchange: {
                                    let mut allowed = person.library_ids.clone();
                                    move |e: FormEvent| {
                                        allowed.retain(|l| *l != library);
                                        if e.checked() {
                                            allowed.push(library);
                                        }
                                        let edit = MemberEdit { library_ids: Some(allowed.clone()), password: None };
                                        async move { on_done.call((api().edit_person(id, &edit).await, "Saved".into())) }
                                    }
                                },
                            }
                            "{title}"
                        }
                    }
                }
            }
            div { class: "row",
                input {
                    "aria-label": "New password for {person.username}",
                    r#type: "password",
                    placeholder: "New password",
                    autocomplete: "new-password",
                    value: "{password}",
                    oninput: move |e| password.set(e.value()),
                    // Saves on Enter or on leaving the field.
                    onchange: move |_| async move {
                        if password().is_empty() {
                            return;
                        }
                        let edit = MemberEdit { password: Some(password()), library_ids: None };
                        let done = api().edit_person(id, &edit).await;
                        if done.is_ok() {
                            password.set(String::new());
                        }
                        on_done.call((done, "Password changed, and their devices signed out.".into()));
                    },
                }
                Confirm {
                    label: "Remove",
                    on_confirm: move |_| async move {
                        on_done.call((api().remove_person(id).await, "Removed, with their watch history.".into()));
                    },
                }
            }
        }
    }
}

/// How long ago, roughly.
async fn ago(seen: i64) -> String {
    let script = "return Math.floor(Date.now() / 1000);";
    let Ok(now) = document::eval(script).join::<i64>().await else {
        return String::new();
    };
    match (now - seen) / 3600 {
        _ if seen == 0 => String::new(),
        0 | 1 => "Used just now".to_owned(),
        hours @ 2..24 => format!("Used {hours} hours ago"),
        hours if hours < 48 => "Used yesterday".to_owned(),
        hours => format!("Used {} days ago", hours / 24),
    }
}

/// For everyone: their own password, and where they are signed in.
#[component]
pub fn Account(api: Api) -> Element {
    let api = use_signal(|| api);
    let mut current = use_signal(String::new);
    let mut new = use_signal(String::new);
    let mut notice = use_signal(String::new);
    let mut devices = use_resource(move || async move {
        let found = api().devices().await.unwrap_or_default();
        let mut listed = Vec::new();
        for device in found {
            let when = ago(device.seen).await;
            listed.push((device, when));
        }
        listed
    });
    let listed = devices.read().clone().unwrap_or_default();
    let others = listed.iter().any(|(d, _)| !d.current);

    rsx! {
        h3 { "Your account" }
        div { class: "panel settings-list",
            form { class: "setting",
                onsubmit: move |e: FormEvent| {
                    e.prevent_default();
                    let change = PasswordChange { current: current(), new: new() };
                    async move {
                        match api().change_password(&change).await {
                            Ok(()) => {
                                current.set(String::new());
                                new.set(String::new());
                                notice.set("Password changed. Your other devices are signed out.".into());
                            }
                            Err(e) => notice.set(e),
                        }
                        devices.restart();
                    }
                },
                div {
                    span { "Password" }
                    small { "At least eight characters." }
                }
                div { class: "row",
                    input { "aria-label": "Current password", r#type: "password", placeholder: "Current", autocomplete: "current-password", value: "{current}", oninput: move |e| current.set(e.value()) }
                    input { "aria-label": "New password", r#type: "password", placeholder: "New", autocomplete: "new-password", value: "{new}", oninput: move |e| new.set(e.value()) }
                    button { r#type: "submit", disabled: current().is_empty() || new().is_empty(), "Change" }
                }
            }
            for (device, when) in listed {
                div { key: "{device.id}", class: "setting",
                    div {
                        span { "{device.name}" }
                        small { if device.current { "This device" } else { "{when}" } }
                    }
                    if !device.current {
                        button {
                            "aria-label": "Sign out {device.name}",
                            onclick: move |_| async move {
                                let _ = api().sign_out_device(Some(device.id)).await;
                                devices.restart();
                            },
                            "Sign out"
                        }
                    }
                }
            }
            if others {
                div { class: "setting",
                    div { span { "Everywhere else" } }
                    Confirm {
                        label: "Sign out all other devices",
                        on_confirm: move |_| async move {
                            let _ = api().sign_out_device(None).await;
                            devices.restart();
                        },
                    }
                }
            }
            if !notice().is_empty() {
                p { class: "notice", role: "status", "{notice}" }
            }
        }
    }
}
