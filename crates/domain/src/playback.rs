//! Direct Play / remux / transcode decision (specification section 15).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Media {
    pub container: String,
    pub video_codec: String,
    pub video_bit_depth: u8,
    pub audio_codec: String,
    /// Format of the selected subtitle track, if any.
    pub subtitle_format: Option<String>,
    pub bitrate_kbps: u32,
}

/// What one client device reports it can play.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Capabilities {
    pub containers: Vec<String>,
    /// Codec name and the highest bit depth decodable.
    pub video: Vec<(String, u8)>,
    pub audio: Vec<String>,
    pub subtitles: Vec<String>,
    pub max_bitrate_kbps: Option<u32>,
}

/// Ordered from cheapest to most expensive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Method {
    DirectPlay,
    Remux,
    TranscodeAudio,
    TranscodeVideo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reason {
    Container,
    AudioCodec,
    VideoCodec,
    VideoBitDepth,
    SubtitleBurnIn,
    Bitrate,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Decision {
    pub method: Method,
    pub reasons: Vec<Reason>,
}

pub fn decide(media: &Media, client: &Capabilities) -> Decision {
    let has = |list: &[String], value: &str| list.iter().any(|v| v.eq_ignore_ascii_case(value));
    let mut reasons = Vec::new();

    if !has(&client.containers, &media.container) {
        reasons.push(Reason::Container);
    }
    if !has(&client.audio, &media.audio_codec) {
        reasons.push(Reason::AudioCodec);
    }
    match client
        .video
        .iter()
        .find(|(c, _)| c.eq_ignore_ascii_case(&media.video_codec))
    {
        None => reasons.push(Reason::VideoCodec),
        Some((_, depth)) if *depth < media.video_bit_depth => reasons.push(Reason::VideoBitDepth),
        Some(_) => {}
    }
    if media
        .subtitle_format
        .as_deref()
        .is_some_and(|s| !has(&client.subtitles, s))
    {
        // Text formats can be converted alongside the stream; others must be drawn into it.
        let convertible = matches!(media.subtitle_format.as_deref(), Some("srt" | "webvtt"))
            && has(&client.subtitles, "webvtt");
        if !convertible {
            reasons.push(Reason::SubtitleBurnIn);
        }
    }
    if client
        .max_bitrate_kbps
        .is_some_and(|max| media.bitrate_kbps > max)
    {
        reasons.push(Reason::Bitrate);
    }

    let method = reasons
        .iter()
        .map(|r| match r {
            Reason::Container => Method::Remux,
            Reason::AudioCodec => Method::TranscodeAudio,
            _ => Method::TranscodeVideo,
        })
        .max_by_key(|m| *m as u8)
        .unwrap_or(Method::DirectPlay);
    Decision { method, reasons }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn media() -> Media {
        Media {
            container: "mkv".into(),
            video_codec: "hevc".into(),
            video_bit_depth: 10,
            audio_codec: "flac".into(),
            subtitle_format: Some("ass".into()),
            bitrate_kbps: 8_000,
        }
    }

    fn client() -> Capabilities {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect();
        Capabilities {
            containers: s(&["mkv", "mp4"]),
            video: vec![("hevc".into(), 10)],
            audio: s(&["flac", "aac"]),
            subtitles: s(&["ass"]),
            max_bitrate_kbps: None,
        }
    }

    #[test]
    fn capable_client_direct_plays() {
        assert_eq!(decide(&media(), &client()).method, Method::DirectPlay);
    }

    #[test]
    fn audio_only_problem_does_not_transcode_video() {
        let mut c = client();
        c.audio = vec!["aac".into()];
        c.containers = vec!["mp4".into()];
        assert_eq!(decide(&media(), &c).method, Method::TranscodeAudio);
    }

    #[test]
    fn unsupported_ass_forces_burn_in() {
        let mut c = client();
        c.subtitles = vec!["webvtt".into()];
        let d = decide(&media(), &c);
        assert_eq!(d.method, Method::TranscodeVideo);
        assert_eq!(d.reasons, [Reason::SubtitleBurnIn]);
    }
}
