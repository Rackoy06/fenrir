//! Someone from a cast list: who they are and what they are in.

use crate::api::Api;
use crate::page::{Nav, Row};
use dioxus::prelude::*;
use fenrir_domain::api::*;

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// `1979-03-14` as `14 March 1979`.
fn in_words(date: &str) -> String {
    let mut parts = date.split('-').map(|p| p.parse::<usize>().unwrap_or(0));
    match (parts.next(), parts.next(), parts.next()) {
        (Some(year), Some(month @ 1..=12), Some(day)) => {
            format!("{day} {} {year}", MONTHS[month - 1])
        }
        _ => date.to_owned(),
    }
}

#[component]
pub fn Person(api: Api, target: Target, name: String, nav: Nav) -> Element {
    let api = use_signal(|| api);
    let target = use_signal(|| target);
    let asked = use_signal(|| name.clone());
    let found = use_resource(move || async move { api().person(&target(), &asked()).await });
    let person = match &*found.read() {
        Some(Ok(person)) => person.clone(),
        Some(Err(e)) => return rsx! { p { class: "error", "{e}" } },
        None => return rsx! { h2 { "{name}" } p { "Loading…" } },
    };
    rsx! {
        article { class: "info",
            if let Some(photo) = &person.photo {
                img { class: "art", src: api().artwork(photo), alt: "" }
            }
            div { class: "facts",
                h2 { "{person.name}" }
                p { class: "meta",
                    match (&person.born, &person.died) {
                        (Some(born), Some(died)) => rsx! {
                            span { "{in_words(born)} to {in_words(died)}" }
                            if let Some(age) = person.age { span { "Aged {age}" } }
                        },
                        (Some(born), None) => rsx! {
                            span { "Born {in_words(born)}" }
                            if let Some(age) = person.age { span { "Age {age}" } }
                        },
                        _ => rsx! {},
                    }
                    if !person.birthplace.is_empty() { span { "{person.birthplace}" } }
                }
                if !person.biography.is_empty() {
                    p { class: "overview", "{person.biography}" }
                }
            }
        }
        if !person.here.is_empty() {
            Row { id: "here", title: "In your library",
                for item in person.here.clone() {
                    div { key: "{item.library_id}-{item.id}", class: "cell",
                        button {
                            class: "card",
                            onclick: {
                                let item = item.clone();
                                move |_| nav.open(item.clone())
                            },
                            span { class: "poster",
                                if let Some(poster) = &item.poster {
                                    img { src: api().artwork(poster), alt: "", loading: "lazy" }
                                } else {
                                    span { class: "stand-in", "{item.title}" }
                                }
                            }
                            span { class: "caption",
                                strong { "{item.title}" }
                                if let Some(year) = item.year { small { "{year}" } }
                            }
                        }
                    }
                }
            }
        }
        if !person.elsewhere.is_empty() {
            Row { id: "elsewhere", title: "Other films and shows",
                for (number, work) in person.elsewhere.clone().into_iter().enumerate() {
                    // Not in the library, so there is nowhere to go.
                    div { key: "{number}", class: "cell",
                        span { class: "poster",
                            if let Some(poster) = &work.poster {
                                img { src: api().artwork(poster), alt: "", loading: "lazy" }
                            } else {
                                span { class: "stand-in", "{work.title}" }
                            }
                        }
                        span { class: "caption",
                            strong { title: "{work.title}", "{work.title}" }
                            if let Some(year) = work.year { small { "{year}" } }
                            if !work.role.is_empty() { small { "as {work.role}" } }
                        }
                    }
                }
            }
        }
    }
}
