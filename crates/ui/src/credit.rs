//! The credit TheTVDB asks for, in its words and with its links.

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
