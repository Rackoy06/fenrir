//! What is shown about one film, show or episode, and the administrator's ways
//! of correcting it.

use crate::api::Api;
use crate::icons::{Icon, Svg};
use dioxus::prelude::*;
use fenrir_domain::api::*;

/// An episode's place, in words.
pub fn episode_label(season: i64, episode: i64) -> String {
    match season {
        0 => format!("Special {episode}"),
        _ => format!("Season {season}, Episode {episode}"),
    }
}

/// What can be picked from a "⋮" menu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    Watched,
    Unwatched,
    Edit,
    Poster,
    Refresh,
    Match,
    /// Set where the intro and credits are.
    Markers,
    /// Look for new files in a library.
    Scan,
}

/// A page a show was opened from, to go back to.
pub struct Place {
    person: Option<(Target, String)>,
    opened: Option<Item>,
    show: Option<(i64, String)>,
    season: Option<Option<i64>>,
    last_focus: usize,
}

/// Where the viewer is, shared by everything that can take them elsewhere.
#[derive(Clone, Copy, PartialEq)]
pub struct Nav {
    pub playing: Signal<Option<Item>>,
    /// Someone from a cast list, and the title they were picked in. Their page
    /// covers whatever is open beneath it.
    pub person: Signal<Option<(Target, String)>>,
    /// The film or episode whose page is open.
    pub opened: Signal<Option<Item>>,
    /// The show being browsed: its library and name.
    pub show: Signal<Option<(i64, String)>>,
    /// The season opened in a show's compact view.
    pub season: Signal<Option<Option<i64>>>,
    /// The tile to focus on returning to a grid.
    pub last_focus: Signal<usize>,
    /// The pages shows were opened from, the latest last.
    pub trail: Signal<Vec<Place>>,
    /// Chosen from a tile's menu, for the page to carry out.
    pub pending: Signal<Option<Action>>,
}

/// No tile: the page's Play button takes the focus instead.
pub const NO_TILE: usize = usize::MAX;
/// The first tile of the season the show is opened at.
pub const SEASON: usize = NO_TILE - 1;

impl Nav {
    /// Goes to the page of a film, episode or show.
    pub fn open(mut self, item: Item) {
        // Going on from a person, Back must return to them.
        if self.person.peek().is_some() {
            let from = self.here();
            self.trail.write().push(from);
            self.person.set(None);
            self.opened.set(None);
            self.show.set(None);
        }
        match item.series.clone() {
            Some(series) if item.episodes > 0 => self.open_show(item.library_id, series, None),
            _ => self.opened.set(Some(item)),
        }
    }

    /// Where the viewer is now.
    fn here(&self) -> Place {
        Place {
            person: self.person.peek().clone(),
            opened: self.opened.peek().clone(),
            show: self.show.peek().clone(),
            season: *self.season.peek(),
            last_focus: *self.last_focus.peek(),
        }
    }

    fn restore(mut self, from: Place) {
        self.last_focus.set(from.last_focus);
        self.season.set(from.season);
        self.show.set(from.show);
        self.opened.set(from.opened);
        self.person.set(from.person);
    }

    /// Leaves a film or episode: for the person it was reached from, or else
    /// for what is beneath it.
    pub fn leave_opened(mut self) {
        let from_person = self.trail.peek().last().is_some_and(|p| p.person.is_some());
        match from_person.then(|| self.trail.write().pop()).flatten() {
            Some(from) => self.restore(from),
            None => self.opened.set(None),
        }
    }

    /// Goes to a show's page, at one of its seasons if given.
    fn open_show(mut self, library: i64, series: String, season: Option<Option<i64>>) {
        let from = self.here();
        if from.opened.is_some() || from.show.is_some() {
            self.trail.write().push(from);
        }
        self.last_focus.set(match season {
            Some(_) => SEASON,
            None => NO_TILE,
        });
        self.opened.set(None);
        self.season.set(season);
        self.show.set(Some((library, series)));
    }

    /// Leaves a show for the page it was opened from, or else for the grid.
    pub fn leave_show(mut self) {
        let from = self.trail.write().pop().unwrap_or(Place {
            person: None,
            opened: None,
            show: None,
            season: None,
            last_focus: 0,
        });
        self.restore(from);
    }

    pub fn open_for(mut self, item: Item, action: Action) {
        self.pending.set(Some(action));
        self.open(item);
    }
}

/// Puts the open menu beside its button, above everything and on the screen.
/// Posters and strips would otherwise cut it off.
const PLACE_MENU: &str = r#"
const button = document.querySelector('.dots[aria-expanded="true"]');
const menu = document.querySelector('.entries');
if (button && menu) {
    document.querySelector('.backdrop')?.showPopover?.();
    menu.showPopover?.();
    const at = button.getBoundingClientRect(), gap = 8;
    const left = Math.min(at.right - menu.offsetWidth, innerWidth - menu.offsetWidth - gap);
    let top = at.bottom + 4;
    if (top + menu.offsetHeight > innerHeight - gap) top = at.top - menu.offsetHeight - 4;
    menu.style.left = `${Math.max(gap, left)}px`;
    menu.style.top = `${Math.max(gap, top)}px`;
}
"#;

/// A "⋮" button and what is under it.
#[component]
pub fn Menu(
    label: String,
    entries: Vec<(Action, &'static str)>,
    on_pick: EventHandler<Action>,
) -> Element {
    let mut open = use_signal(|| false);
    rsx! {
        div { class: "menu",
            // Keys used in the menu must not also move around the posters.
            onkeydown: move |e: KeyboardEvent| {
                e.stop_propagation();
                if e.key() == Key::Escape {
                    open.set(false);
                }
            },
            button {
                r#type: "button",
                class: "dots icon-only",
                "aria-label": "{label}",
                "aria-haspopup": "menu",
                "aria-expanded": "{open}",
                onclick: move |_| open.toggle(),
                Svg { icon: Icon::More }
            }
            if open() {
                div {
                    class: "backdrop",
                    "popover": "manual",
                    onclick: move |_| open.set(false),
                    onwheel: move |_| open.set(false),
                }
                div {
                    class: "entries",
                    role: "menu",
                    "popover": "manual",
                    onmounted: move |_| {
                        document::eval(PLACE_MENU);
                    },
                    for (action, text) in entries.clone() {
                        button {
                            key: "{text}",
                            r#type: "button",
                            role: "menuitem",
                            onclick: move |_| {
                                open.set(false);
                                on_pick.call(action);
                            },
                            "{text}"
                        }
                    }
                }
            }
        }
    }
}

/// `item` is the film or episode to play; a show has none, and plays whichever
/// episode comes next.
#[component]
pub fn Info(
    api: Api,
    target: Target,
    item: Option<Item>,
    is_admin: bool,
    nav: Nav,
    on_change: EventHandler<()>,
) -> Element {
    let api = use_signal(|| api);
    let target = use_signal(|| target);
    let item = use_signal(|| item);
    let mut playing = nav.playing;
    let mut pending = nav.pending;
    // Focus Play when arriving, but not when coming back to a show's episodes.
    let focus_play = use_hook(|| item.peek().is_some() || *nav.last_focus.peek() == NO_TILE);
    let mut panel = use_signal(|| None::<Action>);
    let mut notice = use_signal(String::new);
    let mut adding = use_signal(|| false);
    let mut details = use_resource(move || async move { api().details(&target()).await });
    let mut next = use_resource(move || async move {
        match target() {
            Target {
                library: Some(library),
                series: Some(series),
                ..
            } => api().next_episode(library, &series).await.ok().flatten(),
            _ => None,
        }
    });

    // Every action ends the same way: say how it went and show the result.
    let mut done = move |result: Result<(), String>| {
        match result {
            Ok(()) => {
                notice.set(String::new());
                panel.set(None);
            }
            Err(e) => notice.set(e),
        }
        details.restart();
        next.restart();
        on_change.call(());
    };
    let mut act = move |action: Action| {
        if action == Action::Refresh {
            notice.set("Refreshing…".into());
            spawn(async move { done(api().refresh_details(&target()).await) });
        } else {
            panel.set(Some(action));
        }
    };
    use_effect(move || {
        if let Some(action) = pending() {
            pending.set(None);
            act(action);
        }
    });

    let found = match &*details.read() {
        Some(Ok(found)) => found.clone(),
        Some(Err(e)) => return rsx! { p { class: "error", "{e}" } },
        None => return rsx! { p { "Loading…" } },
    };
    let numbers = item().map_or((None, None), |i| (i.season, i.episode));
    let heading = found.title.clone();
    // The season on its own, as it is a link, and then the rest.
    let place = match numbers {
        (Some(season), Some(episode)) => {
            let label = episode_label(season, episode);
            let end = label.find(',').unwrap_or(label.len());
            Some((label[..end].to_string(), label[end..].to_string()))
        }
        _ => None,
    };
    // The show by its own key: the name shown may be another.
    let to_show = move |season: Option<Option<i64>>| {
        if let Some(Item {
            library_id,
            series: Some(series),
            ..
        }) = item()
        {
            nav.open_show(library_id, series, season);
        }
    };
    let watched = found.watched;
    let position_ms = found.position_ms;
    let show_name = found.show.clone();
    let genres = found.genres.join(", ");
    let mut entries = vec![
        (Action::Edit, "Edit details"),
        (Action::Poster, "Change poster"),
    ];
    if found.kind != "other" {
        entries.push((Action::Refresh, "Update details"));
    }
    if item().is_some() {
        entries.push((Action::Markers, "Intro and credits"));
    }
    if !found.shoko && matches!(found.kind.as_str(), "movie" | "show") {
        entries.push((Action::Match, "Fix wrong match"));
    }
    // The film or episode itself, or the show's next one.
    let to_play = match item() {
        Some(item) => Some(Item {
            position_ms,
            watched,
            ..item
        }),
        None => next().flatten(),
    };
    let play_text = to_play.as_ref().map(|i| {
        let verb = if i.position_ms > 0 { "Resume" } else { "Play" };
        match (item(), i.season, i.episode) {
            (None, Some(season), Some(episode)) => {
                format!("{verb} S{season} E{episode}")
            }
            _ => verb.to_string(),
        }
    });

    rsx! {
        if let Some(poster) = &found.poster {
            div { class: "hero", "aria-hidden": "true", img { src: api().artwork(poster), alt: "" } }
        }
        article { class: "info",
            if let Some(poster) = &found.poster {
                img { class: if found.kind == "episode" { "art wide" } else { "art" }, src: api().artwork(poster), alt: "" }
            }
            div { class: "facts",
                h2 { "{heading}" }
                p { class: "meta",
                    if let Some(name) = show_name {
                        span { button { onclick: move |_| to_show(None), "{name}" } }
                    }
                    if let Some((season, rest)) = place {
                        span {
                            button { onclick: move |_| to_show(Some(numbers.0)), "{season}" }
                            "{rest}"
                        }
                    }
                    if let Some(year) = found.year { span { "{year}" } }
                    if let Some(imdb) = found.imdb {
                        span { class: "score", title: "IMDb",
                            crate::scores::Imdb {}
                            "{imdb:.1}"
                        }
                    }
                    if let Some(tomatoes) = found.tomatoes {
                        span { class: "score", title: "Rotten Tomatoes",
                            crate::scores::Tomato { score: tomatoes }
                            "{tomatoes}%"
                        }
                    }
                    // Only where neither of those is known.
                    if let (None, None, Some(rating)) = (found.imdb, found.tomatoes, found.rating) {
                        span { class: "score",
                            if found.rated_by == "TMDB" {
                                TmdbMark { api: api() }
                            } else {
                                b { "{found.rated_by}" }
                            }
                            "{rating:.1}"
                        }
                    }
                    if !genres.is_empty() { span { "{genres}" } }
                }
                div { class: "row",
                    if let Some(to_play) = to_play {
                        button {
                            class: "play",
                            onmounted: move |e| async move {
                                if focus_play {
                                    let _ = e.data().set_focus(true).await;
                                }
                            },
                            // On a show's page, down leads into the episodes.
                            onkeydown: move |e: KeyboardEvent| {
                                if e.key() == Key::ArrowDown {
                                    e.prevent_default();
                                    document::eval("document.querySelector('.tile')?.focus();");
                                }
                            },
                            onclick: move |_| playing.set(Some(to_play.clone())),
                            Svg { icon: Icon::Play }
                            {play_text.clone().unwrap_or_default()}
                        }
                    }
                    if item().is_some() {
                        button {
                            onclick: move |_| async move {
                                let Some(id) = target().item else { return };
                                let progress = Progress { position_ms: 0, watched: !watched, duration_ms: 0 };
                                done(api().save_progress(id, &progress).await);
                            },
                            Svg { icon: Icon::Check }
                            if watched { "Mark unwatched" } else { "Mark watched" }
                        }
                    }
                    // Started and given up on: this takes it off Continue watching.
                    if !watched && item().is_some_and(|i| i.position_ms > 0) {
                        button {
                            onclick: move |_| async move {
                                let Some(id) = target().item else { return };
                                let progress = Progress { position_ms: 0, watched: false, duration_ms: 0 };
                                done(api().save_progress(id, &progress).await);
                            },
                            "Mark unwatched"
                        }
                    }
                    if item().is_some() {
                        button { onclick: move |_| adding.toggle(), "Add to playlist" }
                    }
                    if is_admin {
                        Menu { label: "More options", entries, on_pick: act }
                    }
                }
                if !notice().is_empty() {
                    p { class: "notice", role: "status", "{notice}" }
                }
                if adding()
                    && let Some(id) = target().item
                {
                    crate::playlists::AddTo {
                        api: api(),
                        what: Marks { items: vec![id], ..Marks::default() },
                        on_done: move |added| {
                            adding.set(false);
                            if added {
                                notice.set("Added to the playlist.".into());
                                on_change.call(());
                            }
                        },
                    }
                }
                if panel() == Some(Action::Edit) {
                    EditForm {
                        details: found.clone(),
                        on_save: move |edit| async move {
                            done(api().edit_details(&target(), &edit).await);
                        },
                        on_cancel: move |_| panel.set(None),
                    }
                }
                if panel() == Some(Action::Poster) {
                    PosterPicker {
                        api: api(),
                        target: target(),
                        on_done: move |result: Result<(), String>| async move { done(result) },
                        on_cancel: move |_| panel.set(None),
                    }
                }
                if panel() == Some(Action::Markers)
                    && let Some(id) = target().item
                {
                    Markers {
                        api: api(),
                        item: id,
                        on_save: move |parts: Vec<Segment>| async move {
                            done(api().save_segments(id, &parts).await);
                        },
                        on_cancel: move |_| panel.set(None),
                    }
                }
                if panel() == Some(Action::Match) {
                    p { class: "hint", "Pick the right title below." }
                    Matcher {
                        api: api(),
                        target: target(),
                        start: found.query.clone(),
                        on_pick: move |id| async move {
                            notice.set("Updating…".into());
                            done(api().choose_match(&target(), id).await);
                        },
                        on_cancel: move |_| panel.set(None),
                    }
                }
                if !found.overview.is_empty() {
                    p { class: "overview", "{found.overview}" }
                    if found.tvdb {
                        crate::credit::Tvdb {}
                    }
                }
                if let Some(id) = target().item {
                    FileFacts { api: api(), item: id }
                }
            }
        }
        if let Some(item) = item().filter(|i| i.season.is_some()) {
            SameSeason { api: api(), item, nav }
        }
        if !found.cast.is_empty() {
            Row { id: "cast", title: "Cast",
                for person in found.cast.clone() {
                    button {
                        class: "person",
                        onclick: {
                            let name = person.name.clone();
                            let mut open = nav.person;
                            move |_| open.set(Some((target(), name.clone())))
                        },
                        if let Some(photo) = &person.photo {
                            img { src: api().artwork(photo), alt: "", loading: "lazy" }
                        } else {
                            span { class: "no-photo" }
                        }
                        strong { "{person.name}" }
                        small { "{person.role}" }
                    }
                }
            }
        }
    }
}

/// A titled row that scrolls sideways, with an arrow each way.
#[component]
pub fn Row(id: &'static str, title: String, children: Element) -> Element {
    let scroll = move |way: i8| {
        document::eval(&format!(
            "const s = document.getElementById('row-{id}');
             s.scrollBy({{ left: {way} * s.clientWidth * 0.8, behavior: 'smooth' }});"
        ));
    };
    rsx! {
        div { class: "shelf-head row-head",
            h3 { "{title}" }
            button { class: "quiet icon-only scroll", "aria-label": "Scroll {title} back", onclick: move |_| scroll(-1), Svg { icon: Icon::Left } }
            button { class: "quiet icon-only scroll", "aria-label": "Scroll {title} on", onclick: move |_| scroll(1), Svg { icon: Icon::Right } }
        }
        div { id: "row-{id}", class: "strip", {children} }
    }
}

/// The other episodes of the season an episode is in.
#[component]
fn SameSeason(api: Api, item: Item, nav: Nav) -> Element {
    let api = use_signal(|| api);
    let item = use_signal(|| item);
    let found = use_resource(move || async move {
        let item = item();
        let series = item.series.as_deref()?;
        let server = api();
        let all = server.items(Some(item.library_id), "title", false, Some(series));
        let mut all = all.await.ok()?.items;
        all.retain(|e| e.season == item.season && e.id != item.id);
        Some(all)
    });
    let list = found.read().clone().flatten().unwrap_or_default();
    if list.is_empty() {
        return rsx! {};
    }
    rsx! {
        Row { id: "season", title: "More from this season",
            for episode in list {
                div { key: "{episode.id}", class: "cell episode",
                    button {
                        class: "card",
                        onclick: {
                            let episode = episode.clone();
                            move |_| nav.open(episode.clone())
                        },
                        span { class: "poster",
                            if let Some(poster) = &episode.poster {
                                img { src: api().artwork(poster), alt: "", loading: "lazy" }
                            } else {
                                span { class: "stand-in", "{episode.title}" }
                            }
                            if episode.watched {
                                span { class: "badge tick", role: "img", "aria-label": "Watched", Svg { icon: Icon::Check } }
                            }
                        }
                        span { class: "caption",
                            strong { "{episode.title}" }
                            if let Some(number) = episode.episode { small { "Episode {number}" } }
                        }
                    }
                }
            }
        }
    }
}

/// Length, picture, sound and size, read from the file itself.
#[component]
fn FileFacts(api: Api, item: i64) -> Element {
    let api = use_signal(|| api);
    let found = use_resource(move || async move { api().file_info(item).await.ok() });
    let Some(Some(file)) = found.read().clone() else {
        return rsx! {};
    };
    let list = |tracks: &[Track]| {
        let mut names: Vec<String> = tracks.iter().map(crate::player::track_label).collect();
        names.dedup();
        names.join(", ")
    };
    let minutes = (file.duration_ms + 30_000) / 60_000;
    let length = match minutes / 60 {
        0 => format!("{minutes} min"),
        hours => format!("{hours} h {} min", minutes % 60),
    };
    let size = match file.size as f64 / 1e9 {
        big if big >= 1.0 => format!("{big:.1} GB"),
        _ => format!("{} MB", file.size / 1_000_000),
    };
    let rows = [
        (
            "Length",
            if file.duration_ms > 0 {
                length
            } else {
                String::new()
            },
        ),
        ("Video", file.video.clone()),
        ("Audio", list(&file.audio)),
        ("Subtitles", list(&file.subtitles)),
        ("Size", if file.size > 0 { size } else { String::new() }),
    ];
    rsx! {
        dl { class: "file-facts",
            for (name, value) in rows.into_iter().filter(|r| !r.1.is_empty()) {
                div { key: "{name}",
                    dt { "{name}" }
                    dd { "{value}" }
                }
            }
        }
    }
}

/// Other things in the library like this one.
#[component]
pub fn Similar(api: Api, target: Target, nav: Nav) -> Element {
    let api = use_signal(|| api);
    let target = use_signal(|| target);
    let found = use_resource(move || async move { api().similar(&target()).await });
    let list = match &*found.read() {
        Some(Ok(list)) => list.clone(),
        _ => Vec::new(),
    };
    if list.is_empty() {
        return rsx! {};
    }
    rsx! {
        Row { id: "recommended", title: "Recommended",
            for item in list {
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
}

#[component]
fn EditForm(
    details: Details,
    on_save: EventHandler<DetailsEdit>,
    on_cancel: EventHandler<()>,
) -> Element {
    let mut title = use_signal(|| details.title.clone());
    let mut year = use_signal(|| details.year.map_or(String::new(), |y| y.to_string()));
    let mut overview = use_signal(|| details.overview.clone());
    rsx! {
        form { class: "edit",
            onsubmit: move |e: FormEvent| {
                e.prevent_default();
                on_save.call(DetailsEdit {
                    title: title(),
                    year: year().trim().parse().ok(),
                    overview: overview(),
                });
            },
            label { "Title" input { value: "{title}", oninput: move |e| title.set(e.value()) } }
            label { "Year" input { value: "{year}", inputmode: "numeric", oninput: move |e| year.set(e.value()) } }
            label { "Description" textarea { rows: "5", value: "{overview}", oninput: move |e| overview.set(e.value()) } }
            div { class: "row",
                button { r#type: "submit", class: "primary", "Save" }
                button { r#type: "button", onclick: move |_| on_cancel.call(()), "Cancel" }
            }
        }
    }
}

/// A time as typed, such as `1:30` or `1:02:03`, in milliseconds.
fn time_ms(text: &str) -> Option<i64> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    parts
        .iter()
        .try_fold(0i64, |total, part| {
            let part: i64 = part.parse().ok().filter(|p| (0..100_000).contains(p))?;
            Some(total * 60 + part)
        })
        .map(|seconds| seconds * 1000)
}

fn time_text(ms: i64) -> String {
    let s = ms / 1000;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

/// Where the intro and credits are, for the administrator to correct.
#[component]
fn Markers(
    api: Api,
    item: i64,
    on_save: EventHandler<Vec<Segment>>,
    on_cancel: EventHandler<()>,
) -> Element {
    let api = use_signal(|| api);
    let found = use_resource(move || async move { api().segments(item).await });
    match &*found.read() {
        None => rsx! { p { "Loading…" } },
        Some(Err(e)) => rsx! { p { class: "error", "{e}" } },
        Some(Ok(parts)) => rsx! {
            MarkerForm { parts: parts.clone(), on_save, on_cancel }
        },
    }
}

#[component]
fn MarkerForm(
    parts: Vec<Segment>,
    on_save: EventHandler<Vec<Segment>>,
    on_cancel: EventHandler<()>,
) -> Element {
    let text = |kind: SegmentKind, end: bool| {
        parts
            .iter()
            .find(|p| p.kind == kind)
            .map_or_else(String::new, |p| {
                time_text(if end { p.end_ms } else { p.start_ms })
            })
    };
    let mut intro = use_signal(|| {
        (
            text(SegmentKind::Intro, false),
            text(SegmentKind::Intro, true),
        )
    });
    let mut credits = use_signal(|| {
        (
            text(SegmentKind::Credits, false),
            text(SegmentKind::Credits, true),
        )
    });
    let mut wrong = use_signal(|| false);
    // Both empty says there is none; anything else must be two times in order.
    let read = |kind: SegmentKind, (from, to): (String, String)| {
        let (start_ms, end_ms) = match (from.trim(), to.trim()) {
            ("", "") => (0, 0),
            (from, to) => (time_ms(from)?, time_ms(to)?),
        };
        let none = from.trim().is_empty() && to.trim().is_empty();
        (none || end_ms > start_ms).then_some(Segment {
            kind,
            start_ms,
            end_ms,
        })
    };
    rsx! {
        form { class: "edit",
            onsubmit: move |e: FormEvent| {
                e.prevent_default();
                match (read(SegmentKind::Intro, intro()), read(SegmentKind::Credits, credits())) {
                    (Some(a), Some(b)) => on_save.call(vec![a, b]),
                    _ => wrong.set(true),
                }
            },
            p { class: "hint", "Times such as 1:30. Leave both empty if there is none." }
            div { class: "row",
                label { "Intro starts" input { value: "{intro().0}", oninput: move |e| intro.write().0 = e.value() } }
                label { "Intro ends" input { value: "{intro().1}", oninput: move |e| intro.write().1 = e.value() } }
            }
            div { class: "row",
                label { "Credits start" input { value: "{credits().0}", oninput: move |e| credits.write().0 = e.value() } }
                label { "Credits end" input { value: "{credits().1}", oninput: move |e| credits.write().1 = e.value() } }
            }
            if wrong() {
                p { class: "error", role: "alert", "Each one needs a start and a later end." }
            }
            div { class: "row",
                button { r#type: "submit", class: "primary", "Save" }
                button { r#type: "button", onclick: move |_| on_save.call(Vec::new()), "Find automatically" }
                button { r#type: "button", onclick: move |_| on_cancel.call(()), "Cancel" }
            }
        }
    }
}

/// Searches TMDB, starting at once with the best guess.
#[component]
fn Matcher(
    api: Api,
    target: Target,
    start: String,
    on_pick: EventHandler<i64>,
    on_cancel: EventHandler<()>,
) -> Element {
    let api = use_signal(|| api);
    let target = use_signal(|| target);
    let mut typed = use_signal(|| start.clone());
    let mut query = use_signal(|| start.clone());
    let results = use_resource(move || async move { api().matches(&target(), &query()).await });

    rsx! {
        div { class: "picker",
            form { class: "row",
                onsubmit: move |e: FormEvent| {
                    e.prevent_default();
                    query.set(typed());
                },
                input { class: "grow", "aria-label": "Search for the title", value: "{typed}", oninput: move |e| typed.set(e.value()) }
                button { r#type: "submit", "Search" }
                button { r#type: "button", onclick: move |_| on_cancel.call(()), "Cancel" }
            }
            match &*results.read() {
                None => rsx! { p { "Searching…" } },
                Some(Err(e)) => rsx! { p { class: "error", "{e}" } },
                Some(Ok(list)) => rsx! {
                    ul {
                        if list.is_empty() { li { "Nothing found. Try other words." } }
                        for found in list.clone() {
                            li { key: "{found.id}",
                                button { r#type: "button", class: "match", onclick: move |_| on_pick.call(found.id),
                                    strong { "{found.title}" }
                                    if let Some(year) = found.year { " ({year})" }
                                    small { "{found.overview}" }
                                }
                            }
                        }
                    }
                },
            }
        }
    }
}

/// Another of TMDB's posters, or a picture of one's own.
#[component]
fn PosterPicker(
    api: Api,
    target: Target,
    on_done: EventHandler<Result<(), String>>,
    on_cancel: EventHandler<()>,
) -> Element {
    let api = use_signal(|| api);
    let target = use_signal(|| target);
    let choices = use_resource(move || async move { api().posters(&target()).await });
    let found = match &*choices.read() {
        Some(Ok(found)) => found.clone(),
        Some(Err(e)) => return rsx! { p { class: "error", "{e}" } },
        None => return rsx! { p { "Looking for posters…" } },
    };
    rsx! {
        div { class: "posters",
            div { class: "row",
                label { class: "upload",
                    "Upload your own (JPEG or PNG)"
                    input {
                        r#type: "file",
                        accept: "image/png,image/jpeg",
                        onchange: move |e| async move {
                            let Some(file) = e.files().into_iter().next() else { return };
                            let result = match file.read_bytes().await {
                                Ok(bytes) => api().upload_poster(&target(), bytes.to_vec()).await,
                                Err(_) => Err("that file could not be read".into()),
                            };
                            on_done.call(result);
                        },
                    }
                }
                // Pressed while Fenrir is choosing; pressing it hands the choice back.
                button {
                    "aria-pressed": "{!found.chosen}",
                    onclick: move |_| async move {
                        if !found.chosen {
                            return on_cancel.call(());
                        }
                        let mut result = api().automatic_poster(&target()).await;
                        if result.is_ok() {
                            result = api().refresh_details(&target()).await;
                        }
                        on_done.call(result);
                    },
                    "Automatic"
                }
                button { class: "quiet", onclick: move |_| on_cancel.call(()), "Cancel" }
            }
            div { class: "choices",
                for (number, name) in found.options.into_iter().enumerate() {
                    button {
                        key: "{name}",
                        "aria-label": "Use poster {number + 1}",
                        onclick: {
                            let name = name.clone();
                            move |_| {
                                let name = name.clone();
                                async move { on_done.call(api().pick_poster(&target(), name).await) }
                            }
                        },
                        img { src: api().artwork(&name), alt: "", loading: "lazy" }
                    }
                }
            }
        }
    }
}

/// TMDB's logo, which it gives for crediting it, as in Settings.
#[component]
fn TmdbMark(api: Api) -> Element {
    let server = api.server.trim_end_matches('/');
    rsx! {
        img { class: "mark-tmdb", src: "{server}/tmdb.svg", alt: "" }
        span { class: "unseen", "TMDB " }
    }
}
