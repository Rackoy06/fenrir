//! The viewer's colours: applied over the stylesheet, remembered here and, when
//! the server allows, on their account. The logo can be recoloured, not
//! removed or replaced.

use crate::api::Api;
use crate::session;
use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use fenrir_domain::api::Appearance;

/// Looks that need one press.
const PRESETS: [(&str, &str, &str, &str); 5] = [
    ("Silver", "", "", ""),
    ("Midnight", "#0f1524", "#8fb4ff", "#cfe0ff"),
    ("Forest", "#101a15", "#7fd1a0", "#c9efd8"),
    ("Ember", "#1c1412", "#ff9d6b", "#ffd2bd"),
    ("Black", "#000000", "#e4e4e7", "#ffffff"),
];

/// The colours in use, and a change still on its way to the account.
#[derive(Clone, Copy)]
pub struct Theme {
    pub current: Signal<Appearance>,
    waiting: Signal<Option<(Api, Appearance)>>,
    sending: Signal<bool>,
    problem: Signal<Option<String>>,
}

pub fn use_theme() -> Theme {
    use_context_provider(|| Theme {
        current: Signal::new(read("appearance")),
        waiting: Signal::new(None),
        sending: Signal::new(false),
        problem: Signal::new(None),
    })
}

fn read(name: &str) -> Appearance {
    session::load_choice(name)
        .and_then(|json| serde_json::from_str::<Appearance>(&json).ok())
        .filter(Appearance::is_valid)
        .unwrap_or_default()
}

/// Each person on each server has their own, so a shared browser does not hand
/// one person's colours to the next.
fn account(api: &Api) -> String {
    let who = session::load().map(|s| s.username).unwrap_or_default();
    format!("appearance.{}|{who}", api.server)
}

fn keep(api: &Api, appearance: &Appearance) {
    if let Ok(json) = serde_json::to_string(appearance) {
        session::save_choice(&account(api), &json);
        // And for the sign-in page, before anyone is known.
        session::save_choice("appearance", &json);
    }
}

/// Applies a change at once and sends it on. Only one is ever on its way, and
/// the newest wins, so an older one cannot arrive last.
fn set(api: Api, mut theme: Theme, next: Appearance) {
    keep(&api, &next);
    theme.current.set(next.clone());
    theme.waiting.set(Some((api, next)));
    if (theme.sending)() {
        return;
    }
    theme.sending.set(true);
    spawn_forever(async move {
        loop {
            let next = theme.waiting.write().take();
            let Some((api, appearance)) = next else { break };
            let failed = api.save_appearance(&appearance).await.err();
            theme.problem.set(failed);
        }
        theme.sending.set(false);
    });
}

/// This account's colours: those remembered here, then the server's if it keeps
/// them.
pub async fn fetch(api: Api, mut theme: Theme) {
    let name = account(&api);
    theme.current.set(read(&name));
    if let Ok(found) = api.appearance().await
        && found.sync
        && let Some(appearance) = found.appearance.filter(Appearance::is_valid)
        // Not if someone else has signed in, or it was changed, meanwhile.
        && account(&api) == name
        && !(theme.sending)()
    {
        keep(&api, &appearance);
        theme.current.set(appearance);
    }
}

/// How light a `#rrggbb` colour looks, from 0 to 255.
fn lightness(hex: &str) -> u32 {
    let part = |at: usize| {
        hex.get(at..at + 2)
            .and_then(|p| u32::from_str_radix(p, 16).ok())
            .unwrap_or(0)
    };
    (part(1) * 299 + part(3) * 587 + part(5) * 114) / 1000
}

/// Dark text on a light colour, light text on a dark one.
fn readable_on(hex: &str) -> &'static str {
    if lightness(hex) > 140 {
        "#111114"
    } else {
        "#ffffff"
    }
}

/// Overrides for the stylesheet. Only checked hex colours ever reach it.
pub fn css(appearance: &Appearance) -> String {
    let mut css = String::new();
    if !appearance.is_valid() {
        return css;
    }
    if let Some(bg) = &appearance.background {
        css += &format!(
            ":root {{ --bg: {bg}; --side: color-mix(in srgb, {bg} 72%, #000); \
             --surface: color-mix(in srgb, {bg} 93%, #fff); \
             --raised: color-mix(in srgb, {bg} 87%, #fff); }}"
        );
    }
    if let Some(accent) = &appearance.accent {
        let on = readable_on(accent);
        css +=
            &format!(":root {{ --accent: {accent}; --on-accent: {on}; accent-color: {accent}; }}");
    }
    // The logo is never hidden: a colour too close to the background, or text
    // on a light background, falls back to one that shows.
    let behind = appearance.background.as_deref().unwrap_or("#17171a");
    let level = lightness(behind);
    if level > 115 {
        css += ":root { --fg: #0b0b0d; --dim: #2c2c33; color-scheme: light; }";
    } else if level > 60 {
        css += ":root { --fg: #ffffff; --dim: #e4e4e7; }";
    }
    let accent = appearance.accent.as_deref().unwrap_or("#d4d4d8");
    if lightness(accent).abs_diff(level) < 60 {
        css += ":root { --focus: var(--fg); }";
    }
    if let Some(logo) = appearance
        .logo
        .as_deref()
        .filter(|l| lightness(l).abs_diff(lightness(behind)) > 60)
    {
        css += &format!(".wordmark {{ color: {logo}; }}");
    }
    css
}

#[component]
pub fn Picker(api: Api) -> Element {
    let api = use_signal(|| api);
    let theme = use_context::<Theme>();
    let current = theme.current;
    let mut pasted = use_signal(String::new);
    let mut notice = use_signal(String::new);
    let some = |hex: &str| (!hex.is_empty()).then(|| hex.to_owned());
    let chosen = current();
    let shared = serde_json::to_string(&chosen).unwrap_or_default();

    rsx! {
        h3 { "Colours" }
        if let Some(problem) = (theme.problem)() {
            p { class: "error", role: "alert", "Not saved to your account: {problem}" }
        }
        div { class: "panel",
            div { class: "row",
                for (name, background, accent, logo) in PRESETS {
                    button {
                        key: "{name}",
                        "aria-pressed": "{chosen.background == some(background) && chosen.accent == some(accent)}",
                        onclick: move |_| set(api(), theme, Appearance {
                            version: 1,
                            background: some(background),
                            accent: some(accent),
                            logo: some(logo),
                        }),
                        span { class: "swatch", style: if !accent.is_empty() { "background:{accent}" } }
                        "{name}"
                    }
                }
            }
            div { class: "row colours",
                label {
                    input {
                        r#type: "color",
                        value: chosen.background.clone().unwrap_or("#17171a".into()),
                        onchange: move |e| set(api(), theme, Appearance { background: Some(e.value()), ..current() }),
                    }
                    "Background"
                }
                label {
                    input {
                        r#type: "color",
                        value: chosen.accent.clone().unwrap_or("#d4d4d8".into()),
                        onchange: move |e| set(api(), theme, Appearance { accent: Some(e.value()), ..current() }),
                    }
                    "Buttons"
                }
                label {
                    input {
                        r#type: "color",
                        value: chosen.logo.clone().unwrap_or("#ededf0".into()),
                        onchange: move |e| set(api(), theme, Appearance { logo: Some(e.value()), ..current() }),
                    }
                    "Logo"
                }
            }
            details {
                summary { "Share these colours" }
                p { class: "hint", "Copy this to give your colours to someone, or paste theirs below." }
                input { class: "share", "aria-label": "Your colours", readonly: true, value: "{shared}" }
                form { class: "row",
                    onsubmit: move |e: FormEvent| {
                        e.prevent_default();
                        match serde_json::from_str::<Appearance>(pasted().trim()) {
                            Ok(next) if next.is_valid() => {
                                set(api(), theme, next);
                                pasted.set(String::new());
                                notice.set("Colours applied.".into());
                            }
                            _ => notice.set("That does not look like Fenrir colours.".into()),
                        }
                    },
                    input { class: "grow", "aria-label": "Paste colours", placeholder: "Paste colours here", value: "{pasted}", oninput: move |e| pasted.set(e.value()) }
                    button { r#type: "submit", "Use" }
                }
                if !notice().is_empty() {
                    p { class: "notice", role: "status", "{notice}" }
                }
            }
        }
    }
}
