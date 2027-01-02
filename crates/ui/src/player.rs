//! The video player: the picture fills the page and the controls, our own,
//! lie over it and fade while nothing is touched.

use crate::api::Api;
use crate::icons::{Icon, Svg};
use crate::page;
use dioxus::prelude::*;
use fenrir_domain::api::*;

const BACK: f64 = 10.0;
const FORWARD: f64 = 30.0;
/// Seconds before the next episode starts by itself.
const COUNTDOWN: u32 = 10;
const SPEEDS: [(usize, &str, f64); 5] = [
    (0, "0.75×", 0.75),
    (1, "Normal", 1.0),
    (2, "1.25×", 1.25),
    (3, "1.5×", 1.5),
    (4, "2×", 2.0),
];

/// Sends what the video is doing, until this player is gone.
const REPORT: &str = r#"
const mine = (window.fenrirPlayer = (window.fenrirPlayer || 0) + 1);
await new Promise((r) => setTimeout(r, 100));
while (mine === window.fenrirPlayer && document.querySelector('.player')) {
    const v = document.getElementById('player');
    if (v) {
        const end = (ranges) => ranges.length ? ranges.end(ranges.length - 1) : 0;
        // iPhone leaves the volume to its buttons.
        const probe = document.createElement('video');
        probe.volume = 0.5;
        dioxus.send([
            v.currentTime, end(v.buffered), end(v.seekable), Number.isFinite(v.duration) ? v.duration : 0,
            +v.paused, v.volume, +v.muted, +(v.seeking || (!v.paused && !v.ended && v.readyState < 3)),
            +v.ended, +!!document.fullscreenElement, v.playbackRate, +(probe.volume === 0.5),
        ]);
    }
    await new Promise((r) => setTimeout(r, 250));
}
"#;

/// What the video last said. Times are within the stream, in seconds.
#[derive(Clone, PartialEq, Default)]
struct Playback {
    at: f64,
    buffered: f64,
    /// How far can be skipped to without asking the server again.
    ready: f64,
    duration: f64,
    paused: bool,
    volume: f64,
    muted: bool,
    waiting: bool,
    ended: bool,
    fullscreen: bool,
    rate: f64,
    volume_adjustable: bool,
}

impl Playback {
    fn from(values: &[f64]) -> Playback {
        let get = |i: usize| values.get(i).copied().unwrap_or_default();
        Playback {
            at: get(0),
            buffered: get(1),
            ready: get(2),
            duration: get(3),
            paused: get(4) > 0.0,
            volume: get(5),
            muted: get(6) > 0.0,
            waiting: get(7) > 0.0,
            ended: get(8) > 0.0,
            fullscreen: get(9) > 0.0,
            rate: get(10),
            volume_adjustable: get(11) > 0.0,
        }
    }

    /// The length of the whole film, not only of what has been converted.
    fn total(&self, info: &PlayInfo) -> f64 {
        match info.duration_ms {
            0 => self.duration + info.offset_ms as f64 / 1000.0,
            known => known as f64 / 1000.0,
        }
    }
}

fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

/// The part being played `at` seconds into the stream, but not its last second,
/// where skipping would be no use.
fn part_at(info: &PlayInfo, at: f64) -> Option<Segment> {
    let ms = (at * 1000.0) as i64 + info.offset_ms;
    info.segments
        .iter()
        .find(|s| s.start_ms <= ms && ms < s.end_ms - 1000)
        .copied()
}

/// One list in the audio and subtitles panel.
#[component]
fn Choices(
    title: &'static str,
    options: Vec<(Option<usize>, String)>,
    chosen: Option<usize>,
    on_pick: EventHandler<Option<usize>>,
) -> Element {
    rsx! {
        div { class: "choices", role: "group", "aria-label": title,
            h3 { "{title}" }
            for (number, text) in options {
                button {
                    key: "{number:?}",
                    role: "menuitemradio",
                    "aria-checked": "{number == chosen}",
                    onclick: move |_| on_pick.call(number),
                    span { "{text}" }
                    if number == chosen {
                        Svg { icon: Icon::Check }
                    }
                }
            }
        }
    }
}

/// Points the video at a converted (HLS) stream, starting `at` seconds in.
fn attach(url: &str, at: f64) {
    // The desktop client has no page to load the library from.
    #[cfg(not(target_arch = "wasm32"))]
    document::eval(include_str!("../web/hls.light.min.js"));
    let script = format!(
        "const v = document.getElementById('player'), url = {url:?};
         window.hlsPlayer?.destroy();
         window.hlsPlayer = null;
         // Safari plays HLS itself; other engines need the library.
         if (!/Apple/.test(navigator.vendor) && window.Hls?.isSupported()) {{
             // Fetch as far ahead as the browser will hold, not half a minute.
             const hls = new Hls({{ startPosition: {at}, maxBufferLength: 600, maxMaxBufferLength: 1200, maxBufferSize: 300 * 1000 * 1000 }});
             hls.on(Hls.Events.ERROR, (_, e) => {{ if (e.fatal) v.dispatchEvent(new Event('error')); }});
             hls.loadSource(url);
             hls.attachMedia(v);
             window.hlsPlayer = hls;
             v.play().catch(() => {{}});
         }} else {{
             v.src = url;
         }}"
    );
    document::eval(&script);
}

/// Asks the device which picture formats it decodes.
const DECODES: &str = r#"
const player = document.createElement('video');
const plays = (codec) => {
    const type = `video/mp4; codecs="${codec}"`;
    return !!(window.MediaSource?.isTypeSupported(type) || player.canPlayType(type));
};
return Object.entries({
    'h264': 'avc1.640028', 'h264-10': 'avc1.6E0028',
    'hevc': 'hvc1.1.6.L120.90', 'hevc-10': 'hvc1.2.4.L120.90',
    'vp9': 'vp09.00.40.08', 'av1': 'av01.0.08M.08',
}).filter(([, codec]) => plays(codec)).map(([name]) => name);
"#;

/// A track in words: its language, and its name if it has one.
pub fn track_label(track: &Track) -> String {
    let language = match track.language.as_str() {
        "eng" | "en" => "English",
        "jpn" | "ja" => "Japanese",
        "spa" | "es" => "Spanish",
        "fre" | "fra" | "fr" => "French",
        "ger" | "deu" | "de" => "German",
        "ita" | "it" => "Italian",
        "por" | "pt" => "Portuguese",
        "kor" | "ko" => "Korean",
        "chi" | "zho" | "zh" => "Chinese",
        "rus" | "ru" => "Russian",
        "" | "und" => "",
        other => other,
    };
    let mut label = match (language, track.title.as_str()) {
        ("", "") => format!("Track {}", track.number + 1),
        ("", title) => title.to_string(),
        (language, "") => language.to_string(),
        (language, title) => format!("{language} - {title}"),
    };
    if track.forced {
        label.push_str(" (forced)");
    }
    label
}

#[component]
pub fn Player(
    api: Api,
    item: Item,
    on_back: EventHandler<()>,
    on_next: EventHandler<Item>,
) -> Element {
    let api = use_signal(|| api);
    let id = item.id;
    // Moves when the sound is changed part-way through.
    let mut start = use_signal(|| item.position_ms);
    let mut round = use_signal(|| 0u32);
    // Set when even the repackaged file would not play.
    let mut transcode = use_signal(|| false);
    // Subtitles picked since the player opened; `Some(None)` is "off".
    let mut picked = use_signal(|| None::<Option<usize>>);
    // Set when the file would not open as it is.
    let mut convert = use_signal(|| false);
    let source = use_resource(move || {
        // A new round asks again, with the sound just picked.
        let _ = round();
        let (start_ms, convert, transcode) = (start(), convert(), transcode());
        async move {
            let plays = document::eval(DECODES).join::<Vec<String>>().await.ok();
            let request = PlayRequest {
                start_ms,
                convert,
                transcode,
                plays,
            };
            api().play(id, &request).await
        }
    });
    // The stream that has begun to play. Subtitles are only asked for then: a
    // browser will not start a video while a track given with it is loading,
    // and reading one out of a file takes as long as the file is big.
    let mut rolling = use_signal(String::new);
    // The names from the metadata; the item's show is only its folder.
    let details = use_resource(move || async move {
        let target = Target {
            item: Some(id),
            library: None,
            series: None,
        };
        api().details(&target).await
    });
    let mut error = use_signal(String::new);
    let mut state = use_signal(Playback::default);
    // Ticks since the viewer last did anything; the controls then fade.
    let mut idle = use_signal(|| 0u32);
    let mut menu = use_signal(|| false);
    // Where the timeline is being dragged to, and where a new stream is headed.
    let mut dragged = use_signal(|| None::<f64>);
    let mut heading = use_signal(|| None::<f64>);
    // The episode after this one, and the count down to it.
    let mut dismissed = use_signal(|| false);
    let mut ended_ticks = use_signal(|| 0u32);
    let series = item.series.clone();
    let library = item.library_id;
    // The next in a playlist comes before the next in the show.
    let crate::playlists::Queue(queue) = use_context::<crate::playlists::Queue>();
    let following = use_resource(move || {
        let series = series.clone();
        async move {
            let queued = queue.peek().clone();
            if let Some(at) = queued.iter().position(|i| i.id == id) {
                return queued.get(at + 1).cloned();
            }
            let series = series?;
            api().following(library, &series, id).await.ok().flatten()
        }
    });
    let info = move || match &*source.peek() {
        Some(Ok(info)) => Some(info.clone()),
        _ => None,
    };
    // What this viewer wants done at intros and credits.
    let choices = use_resource(move || async move { api().preferences().await });
    // Parts already skipped by themselves, so going back to one stays there.
    let mut skipped = use_signal(Vec::<SegmentKind>::new);
    // Left from the credits, which counts as having watched it.
    let mut through = use_signal(|| false);

    let save = move || async move {
        let Some(info) = info() else { return };
        let script = "const v = document.getElementById('player'); return v ? [v.currentTime, v.duration || 0] : [0, 0];";
        let Ok([position, duration]) = document::eval(script).join::<[f64; 2]>().await else {
            return;
        };
        if position <= 0.0 {
            return;
        }
        // A converted stream starts part-way in and is still growing.
        let offset = info.offset_ms as f64 / 1000.0;
        let position = position + offset;
        let total = if info.duration_ms > 0 {
            info.duration_ms as f64 / 1000.0
        } else {
            duration + offset
        };
        let watched = through() || total > 0.0 && position / total >= 0.9;
        let position_ms = if watched {
            0
        } else {
            (position * 1000.0) as i64
        };
        let _ = api()
            .save_progress(
                id,
                &Progress {
                    position_ms,
                    watched,
                    duration_ms: (total * 1000.0) as i64,
                },
            )
            .await;
    };
    let shut = move || async move {
        save().await;
        let _ = api().stopped_watching().await;
        document::eval("window.fenrirStyled?.stop();");
        if let Some(conversion) = info().and_then(|i| i.converted) {
            document::eval(
                "window.fenrirStyled?.stop(); window.hlsPlayer?.destroy(); window.hlsPlayer = null;",
            );
            let _ = api().stop(&conversion).await;
        }
    };
    let leave = move || async move {
        shut().await;
        on_back.call(());
    };
    let advance = move || async move {
        let Some(Some(next)) = following.peek().clone() else {
            return;
        };
        shut().await;
        on_next.call(next);
    };
    // Anywhere in the film, whether or not it has been converted that far.
    let seek = move |to: f64| async move {
        let Some(found) = info() else { return };
        let now = state.peek().clone();
        let total = now.total(&found);
        let to = to.clamp(0.0, (total - 1.0).max(0.0));
        let local = to - found.offset_ms as f64 / 1000.0;
        if let Some(conversion) = found.converted
            && (local < 0.0 || local > now.ready - 1.0)
        {
            heading.set(Some(to));
            start.set((to * 1000.0) as i64);
            document::eval(
                "window.fenrirStyled?.stop(); window.hlsPlayer?.destroy(); window.hlsPlayer = null;",
            );
            let _ = api().stop(&conversion).await;
            *round.write() += 1;
        } else {
            state.write().at = local;
            document::eval(&format!(
                "document.getElementById('player').currentTime = {local};"
            ));
        }
    };
    let skip = move |by: f64| async move {
        let Some(found) = info() else { return };
        let from = heading().unwrap_or(state.peek().at + found.offset_ms as f64 / 1000.0);
        seek(from + by).await;
    };
    let toggle = move || {
        document::eval(
            "const v = document.getElementById('player'); if (v) { v.paused ? v.play() : v.pause(); }",
        );
    };
    // The whole page goes full screen, so the controls and drawn subtitles come
    // too. iPhone only offers the video.
    let fullscreen = move || {
        document::eval(
            "const page = document.querySelector('.player'), v = document.getElementById('player');
             if (document.fullscreenElement) document.exitFullscreen();
             else if (page?.requestFullscreen) page.requestFullscreen();
             else v?.webkitEnterFullscreen?.();",
        );
    };
    let past = move |part: Segment| async move {
        let Some(found) = info() else { return };
        let total = state.peek().total(&found);
        if part.runs_to_the_end((total * 1000.0) as i64) {
            if part.kind == SegmentKind::Credits && matches!(&*following.peek(), Some(Some(_))) {
                through.set(true);
                advance().await;
            }
        } else {
            seek(part.end_ms as f64 / 1000.0).await;
        }
    };
    // The video says what it is doing a few times a second.
    use_future(move || async move {
        let mut reports = document::eval(REPORT);
        let mut ticks = 0u32;
        while let Ok(values) = reports.recv::<Vec<f64>>().await {
            let now = Playback::from(&values);
            ticks += 1;
            if !now.paused && !menu() {
                idle.set((idle() + 1).min(100));
            }
            if now.ended && !dismissed() && matches!(&*following.peek(), Some(Some(_))) {
                ended_ticks += 1;
                if ended_ticks() >= COUNTDOWN * 4 {
                    advance().await;
                }
            } else if !now.ended {
                ended_ticks.set(0);
            }
            if *state.peek() != now {
                state.set(now.clone());
            }
            if !now.paused
                && !now.waiting
                && heading.peek().is_none()
                && let Some(found) = info()
                && let Some(Ok(wanted)) = &*choices.peek()
                && let Some(part) = part_at(&found, now.at)
                && wanted.skips(part.kind) == Skip::Automatic
                && !skipped.peek().contains(&part.kind)
                // Going on to the next episode waits until there is one to go to.
                && (following.peek().is_some()
                    || !part.runs_to_the_end((now.total(&found) * 1000.0) as i64))
            {
                skipped.write().push(part.kind);
                past(part).await;
            }
            // Progress is kept as it goes, not only on pausing.
            if ticks.is_multiple_of(60) && !state.peek().paused {
                save().await;
            }
        }
    });

    let change_audio = move |number: usize| async move {
        let Some(found) = info() else { return };
        let Some(track) = found.audio.iter().find(|t| t.number == number) else {
            return;
        };
        let choice = TrackChoice {
            audio: Some(TrackName {
                language: track.language.clone(),
                title: track.title.clone(),
                number: track.number,
            }),
            subtitle: None,
        };
        let script = "const v = document.getElementById('player'); return v ? v.currentTime : 0;";
        let at = document::eval(script).join::<f64>().await.unwrap_or(0.0);
        if api().choose_tracks(id, &choice).await.is_err() {
            error.set("The choice could not be saved.".into());
            return;
        }
        if at > 0.0 {
            start.set((at * 1000.0) as i64 + found.offset_ms);
        }
        if let Some(conversion) = found.converted {
            document::eval(
                "window.fenrirStyled?.stop(); window.hlsPlayer?.destroy(); window.hlsPlayer = null;",
            );
            let _ = api().stop(&conversion).await;
        }
        *round.write() += 1;
    };
    let change_subtitles = move |number: Option<usize>| async move {
        let Some(found) = info() else { return };
        document::eval("window.fenrirStyled?.stop();");
        picked.set(Some(number));
        let track = found.subtitles.iter().find(|t| Some(t.number) == number);
        let choice = TrackChoice {
            audio: None,
            subtitle: Some(track.map_or_else(
                || TrackName {
                    language: "off".into(),
                    ..TrackName::default()
                },
                |t| TrackName {
                    language: t.language.clone(),
                    title: t.title.clone(),
                    number: t.number,
                },
            )),
        };
        if api().choose_tracks(id, &choice).await.is_err() {
            error.set("The choice could not be saved.".into());
        }
    };
    let found = match &*source.read() {
        Some(Ok(info)) => Some(info.clone()),
        _ => None,
    };
    let subtitle = picked().unwrap_or_else(|| found.as_ref().and_then(|f| f.subtitle_track));
    // Styled subtitles are drawn over the video. The desktop client shows them
    // as plain text.
    let styled = cfg!(target_arch = "wasm32")
        && found.as_ref().is_some_and(|f| {
            f.subtitles
                .iter()
                .any(|t| t.styled && Some(t.number) == subtitle)
        });

    let now = state();
    let offset = found.as_ref().map_or(0.0, |f| f.offset_ms as f64 / 1000.0);
    let total = found.as_ref().map_or(0.0, |f| now.total(f));
    let shown = dragged().or(heading()).unwrap_or(now.at + offset);
    let percent = |s: f64| match total > 0.0 {
        true => (s / total * 100.0).clamp(0.0, 100.0),
        false => 0.0,
    };
    let (played, ready) = (percent(shown), percent(now.buffered + offset));
    let (volume, volume_percent) = match now.muted {
        true => (0.0, 0.0),
        false => (now.volume, now.volume * 100.0),
    };
    let awake = now.paused || menu() || idle() < 12;
    let next = following.read().clone().flatten();
    // The button for the intro or credits being played, if one is wanted.
    let part = found
        .as_ref()
        .filter(|_| !now.ended && !menu() && heading().is_none())
        .and_then(|f| {
            let part = part_at(f, now.at)?;
            let wanted = match &*choices.read() {
                Some(Ok(wanted)) => wanted.skips(part.kind),
                _ => Skip::Ask,
            };
            let to_end = part.runs_to_the_end((total * 1000.0) as i64);
            let label = match part.kind {
                SegmentKind::Intro => "Skip intro",
                SegmentKind::Recap => "Skip recap",
                SegmentKind::Credits if !to_end => "Skip credits",
                SegmentKind::Credits => "Next episode",
            };
            // At the very end there is only somewhere to go if more follows.
            let somewhere = !to_end || part.kind == SegmentKind::Credits && next.is_some();
            (wanted != Skip::Never && somewhere).then_some((part, label))
        });
    let number = match (item.season, item.episode) {
        (Some(season), Some(episode)) => Some(page::episode_label(season, episode)),
        _ => None,
    };
    // A show's name goes first, with the episode under it.
    let (heading_text, under_text) = match &*details.read() {
        Some(Ok(found)) => match (&found.show, number) {
            (Some(show), Some(number)) => {
                (show.clone(), Some(format!("{number} · {}", found.title)))
            }
            _ => (found.title.clone(), found.year.map(|y| y.to_string())),
        },
        // Nothing yet, rather than a folder's name that then changes.
        None => (String::new(), None),
        Some(Err(_)) => (item.title.clone(), number),
    };

    rsx! {
        main {
            class: if awake { "player awake" } else { "player" },
            tabindex: "0",
            onmounted: move |e| async move {
                let _ = e.data().set_focus(true).await;
            },
            onmousemove: move |_| {
                if idle() > 0 {
                    idle.set(0);
                }
            },
            ontouchstart: move |_| idle.set(0),
            onkeydown: move |e: KeyboardEvent| async move {
                idle.set(0);
                let key = e.key();
                let letter = match &key {
                    Key::Character(c) => c.to_lowercase(),
                    _ => String::new(),
                };
                if matches!(key, Key::Escape | Key::GoBack | Key::BrowserBack) {
                    e.prevent_default();
                    if menu() {
                        menu.set(false);
                        // The list held the focus, and is gone.
                        document::eval("document.querySelector('.player')?.focus();");
                    } else {
                        leave().await;
                    }
                } else if letter == " " || letter == "k" {
                    e.prevent_default();
                    toggle();
                } else if key == Key::ArrowLeft {
                    e.prevent_default();
                    skip(-BACK).await;
                } else if key == Key::ArrowRight {
                    e.prevent_default();
                    skip(FORWARD).await;
                } else if letter == "f" {
                    fullscreen();
                } else if letter == "m" {
                    document::eval("const v = document.getElementById('player'); if (v) v.muted = !v.muted;");
                }
            },
            match &*source.read() {
                None => rsx! {},
                Some(Err(e)) => rsx! { p { class: "error middle", role: "alert", "{e}" } },
                Some(Ok(found)) => {
                    let found = found.clone();
                    let converted = found.converted.is_some();
                    let offset_ms = found.offset_ms;
                    let at = (start() - found.offset_ms).max(0) as f64 / 1000.0;
                    // The page's own script can fetch the rest as it is read.
                    let partial = if cfg!(target_arch = "wasm32") { "&partial=1" } else { "" };
                    let captions = subtitle.map(|number| {
                        format!("{}/{number}?offset={}{partial}", found.subtitle_url, found.offset_ms)
                    });
                    let fonts: Vec<String> = found
                        .fonts
                        .iter()
                        .map(|n| format!("{}/fonts/{n}", found.subtitle_url))
                        .collect();
                    let show_captions = captions.as_ref().map(|url| {
                        let ass = format!("{url}&format=ass");
                        match styled {
                            true => format!(
                                "window.fenrirStyled?.start({ass:?}, {fonts:?}, {}); window.fenrirStyled?.follow({url:?}, {ass:?});",
                                found.offset_ms as f64 / 1000.0
                            ),
                            false => format!(
                                "window.fenrirStyled?.stop(); for (const t of document.getElementById('player').textTracks) t.mode = 'showing'; window.fenrirStyled?.follow({url:?}, null);"
                            ),
                        }
                    });
                    let started = rolling() == found.url;
                    let playing_url = found.url.clone();
                    let url = found.url.clone();
                    rsx! {
                        div { key: "{found.url}", class: "stage",
                            video {
                                key: "{found.url}",
                                id: "player",
                                src: if !converted { "{found.url}" },
                                controls: false,
                                autoplay: true,
                                // Subtitles come from the server, which the desktop client is not.
                                crossorigin: "anonymous",
                                // Keeps iPhone from forcing its own fullscreen player.
                                "playsinline": "true",
                                onmounted: move |_| {
                                    error.set(String::new());
                                    if converted {
                                        attach(&url, at);
                                    }
                                },
                                onclick: move |_| {
                                    if menu() {
                                        menu.set(false);
                                    } else {
                                        toggle();
                                    }
                                },
                                ondoubleclick: move |_| fullscreen(),
                                onloadedmetadata: move |_| {
                                    heading.set(None);
                                    if at > 0.0 {
                                        document::eval(&format!("document.getElementById('player').currentTime = {at};"));
                                    }
                                },
                                onplaying: move |_| {
                                    if *rolling.peek() != playing_url {
                                        rolling.set(playing_url.clone());
                                    }
                                },
                                onpause: move |_| save(),
                                onended: move |_| save(),
                                onerror: move |_| {
                                    if transcode() {
                                        error.set("This device cannot play this file yet.".into());
                                        return;
                                    }
                                    // Try again, each time changing more of the file.
                                    spawn(async move {
                                        let script = "const v = document.getElementById('player'); return v ? v.currentTime : 0;";
                                        let at = document::eval(script).join::<f64>().await.unwrap_or(0.0);
                                        if at > 0.0 {
                                            start.set((at * 1000.0) as i64 + offset_ms);
                                        }
                                        if converted {
                                            transcode.set(true);
                                        } else {
                                            convert.set(true);
                                        }
                                    });
                                },
                                if let Some(src) = captions.filter(|_| started) {
                                    track {
                                        key: "{src}",
                                        kind: "subtitles",
                                        label: "Subtitles",
                                        src: "{src}",
                                        default: true,
                                        onmounted: move |_| {
                                            if let Some(script) = &show_captions {
                                                document::eval(script);
                                            }
                                        },
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if source.read().is_none() || now.waiting || heading().is_some() {
                div { class: "spinner", role: "status", "aria-label": "Loading" }
            }
            p { class: "error middle", role: "alert", "{error}" }
            header { class: "bar top",
                button { class: "control", "aria-label": "Back", onclick: move |_| leave(), Svg { icon: Icon::Back } }
                div { class: "titles",
                    strong { "{heading_text}" }
                    if let Some(under) = under_text {
                        small { "{under}" }
                    }
                }
            }
            if let Some(found) = &found {
                div { class: "bar bottom",
                    div { class: "timeline",
                        span { class: "time", "{clock(shown)}" }
                        input {
                            r#type: "range",
                            "aria-label": "Position",
                            min: "0",
                            max: "{total:.0}",
                            step: "1",
                            value: "{shown:.0}",
                            style: "--played: {played:.2}%; --ready: {ready:.2}%",
                            oninput: move |e| {
                                idle.set(0);
                                dragged.set(e.value().parse().ok());
                            },
                            onchange: move |e| async move {
                                dragged.set(None);
                                if let Ok(to) = e.value().parse() {
                                    seek(to).await;
                                }
                            },
                        }
                        span { class: "time", "{clock(total)}" }
                    }
                    div { class: "controls",
                        div { class: "group",
                            if now.volume_adjustable {
                                button {
                                    class: "control",
                                    "aria-label": if now.muted { "Unmute" } else { "Mute" },
                                    onclick: move |_| {
                                        document::eval("const v = document.getElementById('player'); if (v) v.muted = !v.muted;");
                                    },
                                    Svg { icon: if now.muted || now.volume == 0.0 { Icon::Muted } else { Icon::Volume } }
                                }
                                input {
                                    class: "volume",
                                    r#type: "range",
                                    "aria-label": "Volume",
                                    min: "0",
                                    max: "1",
                                    step: "0.02",
                                    value: "{volume}",
                                    style: "--played: {volume_percent:.0}%",
                                    oninput: move |e| {
                                        if let Ok(level) = e.value().parse::<f64>() {
                                            document::eval(&format!(
                                                "const v = document.getElementById('player'); if (v) {{ v.volume = {level}; v.muted = false; }}"
                                            ));
                                        }
                                    },
                                }
                            }
                        }
                        div { class: "group middle-group",
                            button { class: "control", "aria-label": "Back 10 seconds", onclick: move |_| skip(-BACK), Svg { icon: Icon::Rewind } span { class: "step", "10" } }
                            button {
                                class: "control main",
                                "aria-label": if now.paused { "Play" } else { "Pause" },
                                onclick: move |_| toggle(),
                                Svg { icon: if now.paused { Icon::Play } else { Icon::Pause } }
                            }
                            button { class: "control", "aria-label": "Forward 30 seconds", onclick: move |_| skip(FORWARD), Svg { icon: Icon::Forward } span { class: "step", "30" } }
                            if next.is_some() {
                                button { class: "control", "aria-label": "Next episode", onclick: move |_| advance(), Svg { icon: Icon::Next } }
                            }
                        }
                        div { class: "group end",
                            button {
                                class: "control",
                                "aria-label": "Audio and subtitles",
                                "aria-expanded": "{menu}",
                                onclick: move |_| menu.toggle(),
                                Svg { icon: Icon::Captions }
                            }
                            button { class: "control", "aria-label": "Full screen", onclick: move |_| fullscreen(), Svg { icon: if now.fullscreen { Icon::Shrink } else { Icon::Expand } } }
                        }
                    }
                }
                if menu() {
                    // Keys pressed in here must not also move the film.
                    div { class: "sheet", onkeydown: move |e: KeyboardEvent| {
                            if !matches!(e.key(), Key::Escape | Key::GoBack | Key::BrowserBack) {
                                e.stop_propagation();
                            }
                        },
                        div { class: "lists",
                            if found.audio.len() > 1 {
                                Choices {
                                    title: "Audio",
                                    options: found.audio.iter().map(|t| (Some(t.number), track_label(t))).collect::<Vec<_>>(),
                                    chosen: Some(found.audio_track),
                                    on_pick: move |number: Option<usize>| async move {
                                        if let Some(number) = number {
                                            change_audio(number).await;
                                        }
                                    },
                                }
                            }
                            if !found.subtitles.is_empty() {
                                Choices {
                                    title: "Subtitles",
                                    options: std::iter::once((None, "Off".to_string()))
                                        .chain(found.subtitles.iter().map(|t| (Some(t.number), track_label(t))))
                                        .collect::<Vec<_>>(),
                                    chosen: subtitle,
                                    on_pick: move |number| change_subtitles(number),
                                }
                            }
                            Choices {
                                title: "Speed",
                                options: SPEEDS.iter().map(|(n, text, _)| (Some(*n), text.to_string())).collect::<Vec<_>>(),
                                chosen: SPEEDS.iter().find(|s| s.2 == now.rate).map(|s| s.0),
                                on_pick: move |number: Option<usize>| {
                                    if let Some((_, _, rate)) = SPEEDS.iter().find(|s| Some(s.0) == number) {
                                        document::eval(&format!(
                                            "const v = document.getElementById('player'); if (v) v.playbackRate = v.defaultPlaybackRate = {rate};"
                                        ));
                                    }
                                },
                            }
                        }
                        p { class: "how", "{found.how}" }
                    }
                }
            }
            if let Some((part, label)) = part {
                button {
                    class: "skip-part",
                    onclick: move |_| {
                        // The button goes away; the keys must still work.
                        document::eval("document.querySelector('.player')?.focus();");
                        past(part)
                    },
                    "{label}"
                }
            }
            if let Some(next) = next.as_ref().filter(|_| now.ended && !dismissed()) {
                div { class: "up-next", role: "dialog", "aria-label": "Up next",
                    small { "Up next in {COUNTDOWN.saturating_sub(ended_ticks() / 4)}" }
                    strong { "{next.title}" }
                    div { class: "row",
                        button { class: "primary", onclick: move |_| advance(), Svg { icon: Icon::Play } "Play now" }
                        button { onclick: move |_| dismissed.set(true), "Cancel" }
                    }
                }
            }
        }
    }
}
