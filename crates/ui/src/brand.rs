//! Temporary branding, kept in one place so it is easy to replace.

use dioxus::prelude::*;
use fenrir_domain::PRODUCT_NAME;

const LETTERS: &str = "M10 0L10 100M10 14L50 0M10 52L46 38M86 0L86 100M86 6L124 16M86 50L116 50M86 94L124 84M160 100L160 0L206 100L206 0M248 100L248 0L288 24L248 52L290 100M330 0L330 100M372 100L372 0L412 24L372 52L414 100";
const BAND: &str = "M-31.75 130l14-10 14 10-14 10zM-17.75 130l14-10 14 10-14 10zM-3.75 130l14-10 14 10-14 10zM10.25 130l14-10 14 10-14 10zM24.25 130l14-10 14 10-14 10zM38.25 130l14-10 14 10-14 10zM52.25 130l14-10 14 10-14 10zM66.25 130l14-10 14 10-14 10zM80.25 130l14-10 14 10-14 10zM94.25 130l14-10 14 10-14 10zM108.25 130l14-10 14 10-14 10zM122.25 130l14-10 14 10-14 10zM136.25 130l14-10 14 10-14 10zM150.25 130l14-10 14 10-14 10zM164.25 130l14-10 14 10-14 10zM178.25 130l14-10 14 10-14 10zM192.25 130l14-10 14 10-14 10zM206.25 130l14-10 14 10-14 10zM220.25 130l14-10 14 10-14 10zM234.25 130l14-10 14 10-14 10zM248.25 130l14-10 14 10-14 10zM262.25 130l14-10 14 10-14 10zM276.25 130l14-10 14 10-14 10zM290.25 130l14-10 14 10-14 10zM304.25 130l14-10 14 10-14 10zM318.25 130l14-10 14 10-14 10zM332.25 130l14-10 14 10-14 10zM346.25 130l14-10 14 10-14 10zM360.25 130l14-10 14 10-14 10zM374.25 130l14-10 14 10-14 10zM388.25 130l14-10 14 10-14 10zM402.25 130l14-10 14 10-14 10zM416.25 130l14-10 14 10-14 10zM430.25 130l14-10 14 10-14 10z";

/// The product name in angular lettering. The woven band is for large sizes only.
#[component]
pub fn Wordmark(#[props(default)] band: bool) -> Element {
    let view = if band {
        "-45.25 -12 517 164"
    } else {
        "-2 -12 431 124"
    };
    rsx! {
        svg {
            class: "wordmark",
            view_box: view,
            fill: "none",
            stroke: "currentColor",
            role: "img",
            "aria-label": "{PRODUCT_NAME}",
            path { d: LETTERS, stroke_width: "11", stroke_linecap: "square" }
            if band {
                path { d: BAND, stroke_width: "3" }
            }
        }
    }
}
