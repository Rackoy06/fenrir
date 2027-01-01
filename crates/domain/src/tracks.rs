//! Audio and subtitle preference resolution (specification section 13).
//! Tracks are matched by what they are, never by their index.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    Full,
    SignsAndSongs,
    Forced,
    Commentary,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub index: u32,
    pub language: Option<String>,
    pub title: Option<String>,
    pub codec: String,
    pub channels: Option<u8>,
    pub default: bool,
    pub forced: bool,
    pub commentary: bool,
    pub hearing_impaired: bool,
}

impl Track {
    pub fn role(&self) -> Role {
        let title = self.title.as_deref().unwrap_or("").to_lowercase();
        if self.commentary || title.contains("commentary") {
            Role::Commentary
        } else if title.contains("sign") || title.contains("song") {
            Role::SignsAndSongs
        } else if self.forced {
            Role::Forced
        } else {
            Role::Full
        }
    }
}

/// A remembered choice, described by the track's properties.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Wanted {
    pub language: Option<String>,
    pub role: Role,
    pub title: Option<String>,
    pub hearing_impaired: bool,
    pub codec: String,
    pub channels: Option<u8>,
}

impl From<&Track> for Wanted {
    fn from(t: &Track) -> Self {
        Wanted {
            language: t.language.clone(),
            role: t.role(),
            title: t.title.clone(),
            hearing_impaired: t.hearing_impaired,
            codec: t.codec.clone(),
            channels: t.channels,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SubtitleChoice {
    Off,
    Track(Wanted),
}

/// What one scope (episode, season, series, group, library, user) remembers.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Preference {
    pub audio: Option<Wanted>,
    pub subtitle: Option<SubtitleChoice>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selection {
    /// Nothing remembered: the player applies the file's own default.
    Unset,
    Off,
    Track(u32),
    /// A preference exists but no equivalent track does. The client must say so.
    Unavailable,
}

/// `scopes` is ordered most specific first. Audio and subtitles resolve independently.
pub fn effective(scopes: &[Preference]) -> Preference {
    Preference {
        audio: scopes.iter().find_map(|p| p.audio.clone()),
        subtitle: scopes.iter().find_map(|p| p.subtitle.clone()),
    }
}

pub fn select_audio(wanted: Option<&Wanted>, tracks: &[Track]) -> Selection {
    match wanted {
        None => Selection::Unset,
        Some(w) => best(w, tracks),
    }
}

pub fn select_subtitle(choice: Option<&SubtitleChoice>, tracks: &[Track]) -> Selection {
    match choice {
        None => Selection::Unset,
        Some(SubtitleChoice::Off) => Selection::Off,
        Some(SubtitleChoice::Track(w)) => best(w, tracks),
    }
}

/// Language and role are hard requirements; everything else only ranks.
fn best(wanted: &Wanted, tracks: &[Track]) -> Selection {
    let score = |t: &Track| {
        let same_title = wanted.title.is_some() && t.title == wanted.title;
        (
            same_title,
            t.hearing_impaired == wanted.hearing_impaired,
            t.channels == wanted.channels,
            t.codec == wanted.codec,
            t.default,
            std::cmp::Reverse(t.index),
        )
    };
    tracks
        .iter()
        .filter(|t| same_language(&t.language, &wanted.language) && t.role() == wanted.role)
        .max_by_key(|t| score(t))
        .map_or(Selection::Unavailable, |t| Selection::Track(t.index))
}

fn same_language(a: &Option<String>, b: &Option<String>) -> bool {
    fn canonical(code: &str) -> String {
        match code.to_ascii_lowercase().as_str() {
            "en" | "eng" => "eng".into(),
            "ja" | "jpn" => "jpn".into(),
            other => other.into(),
        }
    }
    a.as_deref().map(canonical) == b.as_deref().map(canonical)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(index: u32, language: &str, title: &str) -> Track {
        Track {
            index,
            language: Some(language.into()),
            title: Some(title.into()),
            codec: "ass".into(),
            channels: None,
            default: false,
            forced: false,
            commentary: false,
            hearing_impaired: false,
        }
    }

    #[test]
    fn follows_the_track_when_order_changes() {
        let wanted = Wanted::from(&track(1, "eng", "Full Subtitles"));
        let next = [
            track(1, "eng", "Signs & Songs"),
            track(2, "en", "Full Subtitles"),
        ];
        assert_eq!(best(&wanted, &next), Selection::Track(2));
    }

    #[test]
    fn never_substitutes_signs_for_full_or_another_language() {
        let wanted = Wanted::from(&track(1, "eng", "Full"));
        let next = [track(1, "eng", "Signs and Songs"), track(2, "fre", "Full")];
        assert_eq!(best(&wanted, &next), Selection::Unavailable);
    }

    #[test]
    fn specific_scope_wins_per_field_and_off_is_remembered() {
        let series = Preference {
            audio: Some(Wanted::from(&track(1, "jpn", "Japanese"))),
            subtitle: Some(SubtitleChoice::Track(Wanted::from(&track(
                2, "eng", "Full",
            )))),
        };
        let episode = Preference {
            audio: None,
            subtitle: Some(SubtitleChoice::Off),
        };
        let merged = effective(&[episode, series]);
        assert_eq!(merged.subtitle, Some(SubtitleChoice::Off));
        assert_eq!(merged.audio.unwrap().language.as_deref(), Some("jpn"));
    }
}
