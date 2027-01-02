//! Marks for ratings, so each is known at a glance. They are Fenrir's own
//! drawings: IMDb's and Rotten Tomatoes' logos may only be used with their
//! permission.

use dioxus::prelude::*;

/// A gold star beside IMDb's name.
#[component]
pub fn Imdb() -> Element {
    rsx! {
        svg { class: "score-icon", view_box: "0 0 24 24", "aria-hidden": "true",
            path { fill: "#f2c14e", d: "M12 2.2l2.9 6.3 6.9.8-5.100 4.700 1.400 6.800L12 17.300l-6.100 3.500 1.400-6.800L2.200 9.300l6.900-.8z" }
        }
        b { class: "source", "IMDb " }
    }
}

/// A tomato: red for a score of 60 or more, still green for less.
#[component]
pub fn Tomato(score: i64) -> Element {
    let skin = if score >= 60 { "#d9483b" } else { "#8a9a4b" };
    rsx! {
        svg { class: "score-icon", view_box: "0 0 24 24", "aria-hidden": "true",
            circle { cx: "12", cy: "13.500", r: "9", fill: "{skin}" }
            ellipse { cx: "8.600", cy: "11", rx: "2.600", ry: "1.600", fill: "#fff", opacity: ".3", transform: "rotate(-35 8.600 11)" }
            path { fill: "#4c8f45", d: "M12 6.800L8.200 8.500l.9-3L6.500 3.800l3.800.2L12 1.500 13.700 4l3.800-.2-2.600 1.700.9 3z" }
        }
        span { class: "unseen", "Rotten Tomatoes " }
    }
}
