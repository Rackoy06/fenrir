//! The credits the sources ask for, in their words and with their links.

use dioxus::prelude::*;

#[component]
pub fn Tvdb() -> Element {
    rsx! {
        p { class: "credit",
            "Metadata provided by "
            a { href: "https://thetvdb.com", target: "_blank", rel: "noreferrer", "TheTVDB" }
            ". Please consider adding missing information or "
            a { href: "https://thetvdb.com/subscribe", target: "_blank", rel: "noreferrer", "subscribing" }
            "."
        }
    }
}

/// The credit IMDb asks for, in its words.
#[component]
pub fn Imdb() -> Element {
    rsx! {
        p { class: "credit",
            "Information courtesy of IMDb ("
            a { href: "https://www.imdb.com", target: "_blank", rel: "noreferrer", "https://www.imdb.com" }
            "). Used with permission."
        }
    }
}
