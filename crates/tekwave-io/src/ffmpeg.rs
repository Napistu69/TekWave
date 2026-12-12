//! The optional FFmpeg helper (a separate ffmpeg program, LGPL builds only; never linked).
//!
//! Every call: an absolute program path, arguments passed as a list (no shell, so nothing in a
//! file name can be run as a command), -y -nostdin, and -protocol_whitelist file,pipe so FFmpeg
//! can only touch local files. Anything that looks like a URL is refused before FFmpeg starts.
//! On Windows it runs without flashing a console window.
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::export::{temp_beside, ExportFormat};
use crate::Result;

#[derive(Clone, Debug, PartialEq)]
pub struct Ffmpeg {
    pub path: PathBuf,
    pub version: String,
}

/// The safety switches that start every FFmpeg command line.
pub const SAFE_ARGS: [&str; 6] = ["-hide_banner", "-y", "-nostdin", "-protocol_whitelist", "file,pipe", "-loglevel"];

/// True for anything FFmpeg would treat as a network address or special protocol
/// ("http://...", "rtmp:", "tcp:", "concat:", ...). A Windows drive letter ("C:\") is fine.
pub fn looks_like_url(s: &str) -> bool {
    if s.contains("://") {
        return true;
    }
    match s.find(':') {
        Some(i) if i >= 2 => s[..i].chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.'),
        _ => false,
    }
}

fn check_local(p: &Path) -> Result<()> {
    let s = p.to_string_lossy();
    if looks_like_url(&s) {
        return Err(format!("Refused: \"{s}\" looks like a web address. TekWave only works with files on this computer."));
    }
    Ok(())
}

/// Codec settings per export format.
pub fn codec_args(format: ExportFormat) -> Result<Vec<&'static str>> {
    Ok(match format {
        ExportFormat::Mp3 => vec!["-c:a", "libmp3lame", "-b:a", "192k", "-f", "mp3"],
        ExportFormat::Opus => vec!["-c:a", "libopus", "-b:a", "128k", "-f", "opus"],
        ExportFormat::Ogg => vec!["-c:a", "libvorbis", "-q:a", "6", "-f", "ogg"],
        ExportFormat::M4a => vec!["-c:a", "aac", "-b:a", "192k", "-f", "mp4"],
        _ => return Err("TekWave writes WAV and FLAC itself; FFmpeg is not needed.".into()),
    })
}

/// The full argument list for encoding a local WAV to a local file. Pure, so it is tested.
pub fn encode_args(input: &Path, output: &Path, format: ExportFormat) -> Result<Vec<OsString>> {
    check_local(input)?;
    check_local(output)?;
    let mut a: Vec<OsString> = SAFE_ARGS.iter().map(OsString::from).collect();
    a.push("error".into());
    a.push("-i".into());
    a.push(input.as_os_str().to_owned());
    a.push("-map_metadata".into());
    a.push("-1".into());
    for x in codec_args(format)? {
        a.push(x.into());
    }
    a.push(output.as_os_str().to_owned());
    Ok(a)
}

/// Arguments for turning any local audio file FFmpeg can read into a 32-bit float WAV.
pub fn decode_args(input: &Path, output_wav: &Path) -> Result<Vec<OsString>> {
    check_local(input)?;
    check_local(output_wav)?;
    let mut a: Vec<OsString> = SAFE_ARGS.iter().map(OsString::from).collect();
    a.push("error".into());
    a.push("-i".into());
    a.push(input.as_os_str().to_owned());
    for x in ["-vn", "-map_metadata", "-1", "-c:a", "pcm_f32le", "-f", "wav"] {
        a.push(x.into());
    }
    a.push(output_wav.as_os_str().to_owned());
    Ok(a)
}

fn command(program: &Path) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c.stdin(std::process::Stdio::null());
    c
}

fn exe_name() -> &'static str {
    if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" }
}

/// Places to look, in order: the Settings path, next to TekWave, then each folder on PATH.
pub fn candidates(custom: Option<&str>) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(c) = custom.map(str::trim).filter(|c| !c.is_empty()) {
        let p = PathBuf::from(c);
        v.push(if p.is_dir() { p.join(exe_name()) } else { p });
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            v.push(d.join(exe_name()));
            v.push(d.join("ffmpeg").join(exe_name()));
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&path) {
            v.push(d.join(exe_name()));
        }
    }
    v
}

/// Find a working ffmpeg. Runs "ffmpeg -version" locally to confirm; nothing touches the network.
pub fn find(custom: Option<&str>) -> Option<Ffmpeg> {
    for p in candidates(custom) {
        if !p.is_file() || !p.is_absolute() {
            continue;
        }
        if let Ok(o) = command(&p).args(["-hide_banner", "-version"]).output() {
            if o.status.success() {
                let text = String::from_utf8_lossy(&o.stdout);
                let version = text.lines().next().unwrap_or("ffmpeg").trim().to_string();
                return Some(Ffmpeg { path: p, version });
            }
        }
    }
    None
}

impl Ffmpeg {
    fn run(&self, args: Vec<OsString>) -> Result<()> {
        let o = command(&self.path).args(&args).output().map_err(|e| format!("Could not start FFmpeg: {e}"))?;
        if o.status.success() {
            Ok(())
        } else {
            let err = String::from_utf8_lossy(&o.stderr);
            Err(format!("FFmpeg could not finish: {}", err.lines().last().unwrap_or("unknown error").trim()))
        }
    }

    /// Encode a local WAV to the chosen format, writing to a temporary file first.
    pub fn encode(&self, wav: &Path, out: &Path, format: ExportFormat) -> Result<()> {
        let tmp = temp_beside(out, format.extension());
        let res = self.run(encode_args(wav, &tmp, format)?).and_then(|_| std::fs::rename(&tmp, out).map_err(|e| format!("Could not save {}: {e}", out.display())));
        if res.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        res
    }

    /// Decode any local file FFmpeg can read into a float WAV (import fallback).
    pub fn decode_to_wav(&self, input: &Path, wav: &Path) -> Result<()> {
        self.run(decode_args(input, wav)?)
    }

    /// Which of TekWave's FFmpeg export formats this build can write (checks its encoder list).
    pub fn export_formats(&self) -> Vec<ExportFormat> {
        let Ok(o) = command(&self.path).args(["-hide_banner", "-encoders"]).output() else { return Vec::new() };
        let list = String::from_utf8_lossy(&o.stdout);
        let has = |name: &str| list.lines().any(|l| l.split_whitespace().nth(1) == Some(name));
        let mut v = Vec::new();
        if has("libmp3lame") {
            v.push(ExportFormat::Mp3);
        }
        if has("libopus") {
            v.push(ExportFormat::Opus);
        }
        if has("libvorbis") {
            v.push(ExportFormat::Ogg);
        }
        if has("aac") {
            v.push(ExportFormat::M4a);
        }
        v
    }
}
