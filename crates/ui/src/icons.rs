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
    SignOut,
    Drag,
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
        Icon::Settings => "M4 7h10M18 7h2M4 17h4M12 17h8M16 4.5v5M10 14.5v5",
        Icon::SignOut => "M13 4.5H5v15h8M10 12h10M16.5 8.5L20 12l-3.5 3.5",
        Icon::Drag => "M9 6v.01M15 6v.01M9 12v.01M15 12v.01M9 18v.01M15 18v.01",
    };
    let filled = icon == Icon::Play;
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
