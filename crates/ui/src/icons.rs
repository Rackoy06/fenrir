//! One set of line icons, so every button is drawn the same way.

use dioxus::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Icon {
    Play,
    Check,
    More,
    Back,
    Left,
    Right,
    Films,
    Tv,
    Sparkle,
    Folder,
    Settings,
    Gauge,
    SignOut,
    Drag,
    Pause,
    Rewind,
    Forward,
    Next,
    Volume,
    Muted,
    Captions,
    Expand,
    Shrink,
}

#[component]
pub fn Svg(icon: Icon) -> Element {
    let path = match icon {
        Icon::Play => "M8 5.5v13l11-6.5z",
        Icon::Check => "M5 12.5l4.5 4.5L19 7.5",
        Icon::More => "M12 5.5v.01M12 12v.01M12 18.5v.01",
        Icon::Back | Icon::Left => "M14.5 5.5L8 12l6.5 6.5",
        Icon::Right => "M9.5 5.5L16 12l-6.5 6.5",
        Icon::Films => "M4 5h16v14H4zM8 5v14M16 5v14M4 9.5h4M4 14.5h4M16 9.5h4M16 14.5h4",
        Icon::Tv => "M3.5 7.5h17v12h-17zM8 3.5l4 4 4-4",
        Icon::Sparkle => "M12 3.5l2.3 6.2 6.2 2.3-6.2 2.3L12 20.5l-2.3-6.2L3.5 12l6.2-2.3z",
        Icon::Folder => "M3.5 6.5h6l2 2h9v10h-17z",
        Icon::Gauge => "M4 18a9 9 0 1 1 16 0M12 14l4-5",
        Icon::Settings => "M4 7h10M18 7h2M4 17h4M12 17h8M16 4.5v5M10 14.5v5",
        Icon::SignOut => "M13 4.5H5v15h8M10 12h10M16.5 8.5L20 12l-3.5 3.5",
        Icon::Drag => "M9 6v.01M15 6v.01M9 12v.01M15 12v.01M9 18v.01M15 18v.01",
        Icon::Pause => "M7 5.5h3.5v13H7zM13.5 5.5H17v13h-3.5z",
        Icon::Rewind => "M4.5 12a7.5 7.5 0 1 0 2.4-5.5M6.5 2.5v4.3h4.3",
        Icon::Forward => "M19.5 12a7.5 7.5 0 1 1-2.4-5.5M17.5 2.5v4.3h-4.3",
        Icon::Next => "M6 5.5v13l9-6.5zM16.5 5.5h2v13h-2z",
        Icon::Volume => {
            "M4 9.5v5h3.5l4.5 4v-13l-4.5 4zM15.5 9a4 4 0 0 1 0 6M18 6.5a7.5 7.5 0 0 1 0 11"
        }
        Icon::Muted => "M4 9.5v5h3.5l4.5 4v-13l-4.5 4zM15.5 9.5l5 5M20.5 9.5l-5 5",
        Icon::Captions => {
            "M3.5 5.5h17v13h-17zM10.5 10.2c-2.8-1.4-3.8 3.6 0 3.6M17 10.2c-2.8-1.4-3.8 3.6 0 3.6"
        }
        Icon::Expand => "M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5",
        Icon::Shrink => "M9 4v5H4M20 9h-5V4M15 20v-5h5M4 15h5v5",
    };
    let filled = matches!(icon, Icon::Play | Icon::Pause | Icon::Next);
    // The dotted icons are drawn with round caps on zero-length strokes.
    let width = if matches!(icon, Icon::More | Icon::Drag) {
        "3"
    } else {
        "1.8"
    };
    rsx! {
        svg {
            class: "icon",
            view_box: "0 0 24 24",
            fill: if filled { "currentColor" } else { "none" },
            stroke: if filled { "none" } else { "currentColor" },
            stroke_width: width,
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            path { d: path }
        }
    }
}
