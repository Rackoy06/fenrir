//! Converting the picture, for devices that cannot decode what is in the file.
//! Whatever the server has is used, found by trying it: no setting to get wrong.

use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;
use tokio::sync::OnceCell;

#[derive(Debug, Clone, PartialEq)]
pub enum Encoder {
    Nvidia,
    /// Intel and AMD, through the device of this name.
    Vaapi(String),
    Software,
}

/// Smaller than the film if need be, never larger.
const SIZE: &str = "scale=-2:'min(1080,ih)'";

/// Brings an HDR picture down to what an ordinary screen shows, so it does not
/// look washed out.
const TONEMAP: &str = "zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,\
                       tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv,";

impl Encoder {
    pub fn name(&self) -> &'static str {
        match self {
            Encoder::Nvidia => "the Nvidia card",
            Encoder::Vaapi(_) => "the graphics processor",
            Encoder::Software => "the processor",
        }
    }

    /// What goes before the input: decoding help where there is a card.
    pub fn input_args(&self) -> Vec<String> {
        match self {
            Encoder::Nvidia => strings(&["-hwaccel", "auto"]),
            Encoder::Vaapi(device) => strings(&["-vaapi_device", device, "-hwaccel", "auto"]),
            Encoder::Software => Vec::new(),
        }
    }

    /// H.264 that every device decodes.
    pub fn output_args(&self, tonemap: bool) -> Vec<String> {
        let tone = if tonemap { TONEMAP } else { "" };
        let (filter, codec): (String, &[&str]) = match self {
            Encoder::Nvidia => (
                format!("{SIZE},{tone}format=yuv420p"),
                &["h264_nvenc", "-preset", "p4", "-b:v", "8M"],
            ),
            Encoder::Vaapi(_) => (
                format!("{SIZE},{tone}format=nv12,hwupload"),
                &["h264_vaapi", "-b:v", "8M"],
            ),
            // The fastest setting that still looks reasonable.
            Encoder::Software => (
                format!("{SIZE},{tone}format=yuv420p"),
                &["libx264", "-preset", "superfast", "-crf", "22"],
            ),
        };
        let mut args = strings(&["-vf", &filter, "-c:v"]);
        args.extend(strings(codec));
        args.extend(strings(&["-maxrate", "12M", "-bufsize", "24M"]));
        // Even pieces, so playback can start after the first.
        args.extend(strings(&["-force_key_frames", "expr:gte(t,n_forced*2)"]));
        args
    }
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

/// Whether a moment of test picture gets through.
async fn works(encoder: &Encoder) -> bool {
    let run = Command::new(crate::play::program("FENRIR_FFMPEG", "ffmpeg"))
        .args(["-hide_banner", "-loglevel", "error", "-nostdin"])
        .args(encoder.input_args())
        .args(["-f", "lavfi", "-i", "color=size=640x360:duration=0.2"])
        .args(encoder.output_args(false))
        .args(["-f", "null", "-"])
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output();
    tokio::time::timeout(Duration::from_secs(20), run)
        .await
        .is_ok_and(|r| r.is_ok_and(|o| o.status.success()))
}

async fn find() -> Encoder {
    let mut candidates = vec![Encoder::Nvidia];
    let mut devices: Vec<String> = std::fs::read_dir("/dev/dri")
        .into_iter()
        .flatten()
        .filter_map(|e| Some(e.ok()?.path().to_str()?.to_owned()))
        .filter(|p| p.contains("renderD"))
        .collect();
    devices.sort();
    candidates.extend(devices.into_iter().map(Encoder::Vaapi));
    for encoder in candidates {
        if works(&encoder).await {
            return encoder;
        }
    }
    Encoder::Software
}

/// Looked for once, the first time it is needed.
pub async fn best() -> Encoder {
    static FOUND: OnceCell<Encoder> = OnceCell::const_new();
    FOUND.get_or_init(find).await.clone()
}
