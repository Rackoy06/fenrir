//! Playback conversion: when a device cannot play a file as it is, it is served
//! as HLS. The picture is copied unchanged where the device can decode it, and
//! the sound converted to AAC.

use crate::encoder::Encoder;
use fenrir_domain::api::{Track, TrackName};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::process::{Child, Command};

/// Audio every supported browser decodes. Anything else is converted.
const PLAYABLE_AUDIO: &[&str] = &["aac", "mp3", "opus", "vorbis", "flac"];

/// A conversion nobody has asked about for this long is thrown away.
pub const IDLE: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Probe {
    pub duration_ms: i64,
    pub video: Option<String>,
    pub width: i64,
    pub height: i64,
    /// More than eight bits a colour, which many devices cannot decode.
    pub deep: bool,
    /// Brighter than an ordinary screen: HDR10 or HLG.
    pub hdr: bool,
    pub audio: Option<String>,
    pub channels: i64,
    /// Which of the audio tracks `audio` describes.
    pub audio_track: usize,
    pub audio_tracks: Vec<Track>,
    /// The codec and channel count of each of `audio_tracks`.
    audio_formats: Vec<(Option<String>, i64)>,
    /// Those made of text.
    pub subtitle_tracks: Vec<Track>,
    /// Which of the attached files are fonts.
    pub fonts: Vec<usize>,
    /// The named parts the file is divided into.
    pub chapters: Vec<Chapter>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Chapter {
    pub start_ms: i64,
    pub end_ms: i64,
    pub title: String,
}

/// More than any release carries; a limit on what one file can ask for.
const MAX_FONTS: usize = 60;

const TEXT_SUBTITLES: &[&str] = &["subrip", "ass", "ssa", "mov_text", "webvtt", "text"];

/// The track a viewer's earlier choice points to: the same language and name,
/// at the same place if several are alike, else the same language.
pub fn matching(tracks: &[Track], wanted: &TrackName) -> Option<usize> {
    let language = || tracks.iter().filter(|t| t.language == wanted.language);
    let named = || language().filter(|t| t.title == wanted.title);
    named()
        .find(|t| t.number == wanted.number)
        .or_else(|| named().next())
        .or_else(|| language().next())
        .map(|t| t.number)
}

impl Probe {
    /// Makes another audio track the one that is described and converted.
    pub fn use_audio(&mut self, track: usize) {
        if let Some((codec, channels)) = self.audio_formats.get(track) {
            self.audio = codec.clone();
            self.channels = *channels;
            self.audio_track = track;
        }
    }

    /// For the log: the kinds of picture and sound.
    pub fn summary(&self) -> String {
        format!(
            "video {}, audio {} with {} channels",
            self.video.as_deref().unwrap_or("none"),
            self.audio.as_deref().unwrap_or("none"),
            self.channels
        )
    }

    /// Whether a device that decodes `plays` cannot show this picture. One
    /// that does not say is trusted with what browsers usually manage.
    pub fn video_needs_converting(&self, plays: Option<&[String]>) -> bool {
        let Some(video) = self.video.as_deref() else {
            return false;
        };
        if !matches!(video, "h264" | "hevc" | "vp9" | "av1") {
            return true;
        }
        let wanted = match (video, self.deep) {
            ("h264", true) => "h264-10",
            ("hevc", true) => "hevc-10",
            (other, _) => other,
        };
        plays.is_some_and(|list| !list.iter().any(|p| p == wanted))
    }

    /// The picture in words, such as `1080p HEVC HDR`.
    pub fn picture(&self) -> String {
        let Some(codec) = self.video.as_deref() else {
            return String::new();
        };
        // By width too: a wide film is shorter than its class.
        let size = match (self.width, self.height) {
            (w, h) if w >= 3200 || h >= 1800 => "4K",
            (w, h) if w >= 1800 || h >= 1000 => "1080p",
            (w, h) if w >= 1200 || h >= 700 => "720p",
            _ => "SD",
        };
        let codec = match codec {
            "h264" => "H.264".to_owned(),
            "hevc" => "HEVC".to_owned(),
            "av1" => "AV1".to_owned(),
            "mpeg2video" => "MPEG-2".to_owned(),
            other => other.to_uppercase(),
        };
        let hdr = if self.hdr { " HDR" } else { "" };
        format!("{size} {codec}{hdr}")
    }

    pub fn audio_needs_converting(&self) -> bool {
        self.audio
            .as_deref()
            .is_some_and(|codec| !PLAYABLE_AUDIO.contains(&codec))
    }
}

pub(crate) fn program(variable: &str, fallback: &str) -> String {
    std::env::var(variable)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| fallback.into())
}

fn parse(json: &[u8]) -> Option<Probe> {
    let value: serde_json::Value = serde_json::from_slice(json).ok()?;
    let streams = value["streams"].as_array()?;
    let of = |kind: &'static str| streams.iter().filter(move |s| s["codec_type"] == kind);
    // Cover art counts as a video stream; skip it.
    let video = of("video").find(|s| s["disposition"]["attached_pic"] != 1);
    let audio_track = of("audio")
        .position(|s| s["disposition"]["default"] == 1)
        .unwrap_or(0);
    let audio = of("audio").nth(audio_track);
    let name = |s: &serde_json::Value| s["codec_name"].as_str().map(str::to_owned);
    let seconds: f64 = value["format"]["duration"]
        .as_str()
        .and_then(|d| d.parse().ok())
        .unwrap_or(0.0);
    let track = |number: usize, s: &serde_json::Value| Track {
        number,
        language: s["tags"]["language"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        title: s["tags"]["title"].as_str().unwrap_or_default().to_owned(),
        default: s["disposition"]["default"] == 1,
        forced: s["disposition"]["forced"] == 1,
        styled: matches!(name(s).as_deref(), Some("ass" | "ssa")),
    };
    let is_font = |s: &serde_json::Value| {
        let tag = |key: &str| s["tags"][key].as_str().unwrap_or_default().to_lowercase();
        let (kind, file) = (tag("mimetype"), tag("filename"));
        kind.contains("font")
            || kind.contains("opentype")
            || [".ttf", ".otf", ".ttc", ".woff", ".woff2"]
                .iter()
                .any(|end| file.ends_with(end))
    };
    Some(Probe {
        audio_tracks: of("audio").enumerate().map(|(n, s)| track(n, s)).collect(),
        audio_formats: of("audio")
            .map(|s| (name(s), s["channels"].as_i64().unwrap_or(0)))
            .collect(),
        subtitle_tracks: of("subtitle")
            .enumerate()
            .filter(|(_, s)| name(s).is_some_and(|c| TEXT_SUBTITLES.contains(&c.as_str())))
            .map(|(n, s)| track(n, s))
            .collect(),
        fonts: of("attachment")
            .enumerate()
            .filter(|(_, s)| is_font(s))
            .map(|(n, _)| n)
            .take(MAX_FONTS)
            .collect(),
        duration_ms: (seconds * 1000.0) as i64,
        chapters: value["chapters"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| {
                let at = |key: &str| {
                    let seconds = c[key].as_str()?.parse::<f64>().ok()?;
                    Some((seconds * 1000.0) as i64)
                };
                Some(Chapter {
                    start_ms: at("start_time")?,
                    end_ms: at("end_time")?,
                    title: c["tags"]["title"].as_str().unwrap_or_default().to_owned(),
                })
            })
            .collect(),
        video: video.and_then(name),
        width: video.and_then(|s| s["width"].as_i64()).unwrap_or(0),
        height: video.and_then(|s| s["height"].as_i64()).unwrap_or(0),
        deep: video
            .and_then(|s| s["pix_fmt"].as_str())
            .is_some_and(|f| f.contains("p10") || f.contains("p12")),
        hdr: video
            .and_then(|s| s["color_transfer"].as_str())
            .is_some_and(|t| matches!(t, "smpte2084" | "arib-std-b67")),
        audio: audio.and_then(name),
        channels: audio.and_then(|s| s["channels"].as_i64()).unwrap_or(0),
        audio_track,
    })
}

/// `None` when the file cannot be examined, for example without ffprobe.
pub async fn probe(path: &Path) -> Option<Probe> {
    let run = Command::new(program("FENRIR_FFPROBE", "ffprobe"))
        .args(["-v", "error", "-protocol_whitelist", "file"])
        .args([
            "-show_entries",
            "format=duration:stream=codec_type,codec_name,channels,pix_fmt,color_transfer,width,height:stream_tags=language,title,filename,mimetype:stream_disposition=default,forced,attached_pic:chapter=start_time,end_time:chapter_tags=title",
        ])
        .args(["-of", "json"])
        .arg(path)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(Duration::from_secs(60), run)
        .await
        .ok()?
        .ok()?;
    output.status.success().then(|| parse(&output.stdout))?
}

/// Takes a text subtitle track out twice in one read of the file: as ASS, which
/// keeps its styling, and as WebVTT, made from the original rather than from
/// the ASS.
pub async fn subtitles(path: &Path, number: usize, ass: &Path, vtt: &Path) -> bool {
    let track = format!("0:s:{number}");
    let run = Command::new(program("FENRIR_FFMPEG", "ffmpeg"))
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .args(["-protocol_whitelist", "file", "-i"])
        .arg(path)
        // Written out line by line, so the start can be used while the rest of
        // the file is still being read.
        .args(["-map", &track, "-flush_packets", "1", "-f", "ass"])
        .arg(ass)
        .args(["-map", &track, "-flush_packets", "1", "-f", "webvtt"])
        .arg(vtt)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output();
    tokio::time::timeout(Duration::from_secs(900), run)
        .await
        .is_ok_and(|r| r.is_ok_and(|o| o.status.success()))
}

/// Writes one attached file to `out`. The name inside the video is never used.
pub async fn attachment(path: &Path, number: usize, out: &Path) -> bool {
    let run = Command::new(program("FENRIR_FFMPEG", "ffmpeg"))
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .args(["-protocol_whitelist", "file"])
        .arg(format!("-dump_attachment:t:{number}"))
        .arg(out)
        .arg("-i")
        .arg(path)
        .args(["-t", "0", "-f", "null", "-"])
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output();
    // The exit code is not telling: what matters is whether the file appeared.
    let _ = tokio::time::timeout(Duration::from_secs(120), run).await;
    tokio::fs::metadata(out).await.is_ok_and(|m| m.len() > 0)
}

/// One running (or finished) conversion. Dropping it stops ffmpeg and removes
/// the converted files.
pub struct Conversion {
    pub user_id: i64,
    pub session: String,
    pub item_id: i64,
    pub dir: PathBuf,
    pub used: Instant,
    child: Option<Child>,
}

impl Drop for Conversion {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.start_kill();
            // Windows keeps files locked until the process has gone.
            let dir = std::mem::take(&mut self.dir);
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                runtime.spawn(async move {
                    let _ = child.wait().await;
                    let _ = tokio::fs::remove_dir_all(dir).await;
                });
                return;
            }
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Starts converting `input` from `start_ms` and waits for the first segment.
#[allow(clippy::too_many_arguments)]
pub async fn start(
    input: &Path,
    dir: PathBuf,
    probe: &Probe,
    start_ms: i64,
    user_id: i64,
    session: String,
    item_id: i64,
    picture: Option<(&Encoder, bool)>,
) -> Option<Conversion> {
    tokio::fs::create_dir_all(&dir).await.ok()?;
    let mut command = Command::new(program("FENRIR_FFMPEG", "ffmpeg"));
    command.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
    command.args(["-protocol_whitelist", "file"]);
    if let Some((encoder, _)) = picture {
        command.args(encoder.input_args());
    }
    command.args(["-ss", &format!("{:.3}", start_ms as f64 / 1000.0), "-i"]);
    command.arg(input);
    command.args(["-map", "0:V:0?", "-map"]);
    command.arg(format!("0:a:{}?", probe.audio_track));
    command.args(["-sn", "-dn"]);
    match picture {
        Some((encoder, tonemap)) => {
            command.args(encoder.output_args(tonemap));
        }
        None => {
            command.args(["-c:v", "copy"]);
            if probe.video.as_deref() == Some("hevc") {
                // The tag Apple devices require.
                command.args(["-tag:v", "hvc1"]);
            }
        }
    }
    command.args(["-c:a", "aac", "-b:a", "384k"]);
    if probe.channels > 6 {
        command.args(["-ac", "6"]);
    }
    command.args(["-f", "hls", "-hls_time", "2", "-hls_playlist_type", "event"]);
    command.args(["-hls_segment_type", "fmp4", "-hls_flags", "temp_file"]);
    command.args(["-hls_segment_filename", "seg%05d.m4s", "index.m3u8"]);
    let child = command
        .current_dir(&dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| eprintln!("cannot run ffmpeg: {e}"))
        .ok()?;
    let mut conversion = Conversion {
        user_id,
        session,
        item_id,
        dir,
        used: Instant::now(),
        child: Some(child),
    };
    let playlist = conversion.dir.join("index.m3u8");
    // A player given only the first piece runs straight into its end, so wait
    // for a cushion: repackaging makes one in a moment. A slow processor takes
    // what it takes over the first, and is then not held up much longer.
    let mut first = None;
    for _ in 0..1800 {
        let written = tokio::fs::read_to_string(&playlist)
            .await
            .unwrap_or_default();
        if written.contains(".m4s") {
            let since = *first.get_or_insert_with(Instant::now);
            if written.contains("#EXT-X-ENDLIST")
                || seconds(&written) >= CUSHION
                || since.elapsed() >= CUSHION_WAIT
            {
                return Some(conversion);
            }
        }
        if let Ok(Some(status)) = conversion.child.as_mut()?.try_wait()
            && !status.success()
        {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    None
}

/// Film ready before playback starts, and the longest waited for it.
const CUSHION: f64 = 30.0;
const CUSHION_WAIT: Duration = Duration::from_secs(5);

/// How much film a playlist holds.
fn seconds(playlist: &str) -> f64 {
    playlist
        .lines()
        .filter_map(|l| {
            l.strip_prefix("#EXTINF:")?
                .split(',')
                .next()?
                .parse::<f64>()
                .ok()
        })
        .sum()
}

/// Only the files a conversion produces may be requested.
pub fn content_type(file: &str) -> Option<&'static str> {
    match file {
        "index.m3u8" => Some("application/vnd.apple.mpegurl"),
        "init.mp4" => Some("video/mp4"),
        _ => file
            .strip_prefix("seg")
            .and_then(|f| f.strip_suffix(".m4s"))
            .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            .map(|_| "video/iso.segment"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_codecs_and_decides() {
        let probe = parse(
            br#"{"format":{"duration":"90.5"},"streams":[
                {"codec_type":"video","codec_name":"mjpeg","disposition":{"attached_pic":1}},
                {"codec_type":"video","codec_name":"h264"},
                {"codec_type":"audio","codec_name":"aac"},
                {"codec_type":"audio","codec_name":"dts","channels":8,"disposition":{"default":1}}]}"#,
        )
        .unwrap();
        assert_eq!(probe.duration_ms, 90_500);
        assert_eq!(probe.video.as_deref(), Some("h264"));
        assert_eq!(probe.audio.as_deref(), Some("dts"));
        assert_eq!(probe.audio_track, 1);
        let mut probe = probe;
        probe.use_audio(0);
        assert!(!probe.audio_needs_converting());
        // The picture is only converted for a device that cannot decode it.
        let plays = ["h264".to_string()];
        assert!(!probe.video_needs_converting(Some(&plays)));
        assert!(!probe.video_needs_converting(None));
        probe.deep = true;
        assert!(probe.video_needs_converting(Some(&plays)));
        probe.video = Some("mpeg2video".into());
        assert!(probe.video_needs_converting(None));
        assert!(!Probe::default().audio_needs_converting());
    }

    #[test]
    fn alike_tracks_are_told_apart() {
        let alike = |number| Track {
            number,
            ..Track::default()
        };
        let wanted = TrackName {
            number: 1,
            ..TrackName::default()
        };
        assert_eq!(matching(&[alike(0), alike(1)], &wanted), Some(1));
        // The next episode may have only one.
        assert_eq!(matching(&[alike(0)], &wanted), Some(0));
    }

    #[test]
    fn only_conversion_output_can_be_requested() {
        assert!(content_type("seg00001.m4s").is_some());
        for bad in ["../fenrir.db", "seg.m4s", "seg1.m4s/..", "index.m3u8.tmp"] {
            assert!(content_type(bad).is_none(), "{bad}");
        }
    }
}
