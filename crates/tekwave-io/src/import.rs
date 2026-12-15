//! Bringing audio into a project folder. Assets are immutable and named by content hash.
use std::fs;
use std::path::{Path, PathBuf};

use tekwave_core::audio::AudioBuffer;
use tekwave_core::project::{Asset, Origin};
use tekwave_core::store::{atomic_write, hash_file, AUDIO_DIR};

use crate::decode::{conform, decode_file};
use crate::export::wav_bytes;
use crate::ffmpeg::Ffmpeg;
use crate::Result;

pub struct Imported {
    pub asset: Asset,
    pub audio: AudioBuffer,
}

fn ext_of(p: &Path) -> String {
    p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

/// Decode with our own decoders; if that fails and FFmpeg is available, let FFmpeg convert it first.
pub fn decode_any(path: &Path, ff: Option<&Ffmpeg>) -> Result<AudioBuffer> {
    match decode_file(path) {
        Ok(a) => Ok(a),
        Err(e) => {
            let Some(ff) = ff else { return Err(e + " Installing FFmpeg lets TekWave open more formats.") };
            let tmp = std::env::temp_dir().join(format!("tekwave-import-{}-{}.wav", std::process::id(), unique()));
            let res = ff.decode_to_wav(path, &tmp).and_then(|_| decode_file(&tmp));
            let _ = fs::remove_file(&tmp);
            res
        }
    }
}

fn unique() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
}

/// Move or copy a finished file into audio/ under its hash. Returns (relative path, hash).
fn place_by_hash(project_dir: &Path, tmp: &Path, ext: &str) -> Result<(String, String)> {
    let hash = hash_file(tmp).map_err(|e| e.to_string())?;
    let rel = format!("{AUDIO_DIR}/{}.{ext}", &hash[..16]);
    let dest = project_dir.join(&rel);
    if dest.exists() {
        // Same bytes already in the project: reuse them.
        let _ = fs::remove_file(tmp);
    } else {
        fs::rename(tmp, &dest).map_err(|e| format!("Could not place audio in the project: {e}"))?;
    }
    Ok((rel, hash))
}

/// Import a file: WAV/FLAC already at the project rate are copied unchanged; anything else is
/// decoded (and resampled) into a 32-bit float WAV. The original file is never modified.
pub fn import_file(project_dir: &Path, src: &Path, project_rate: u32, ff: Option<&Ffmpeg>) -> Result<Imported> {
    let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "audio".into());
    let decoded = decode_any(src, ff)?;
    fs::create_dir_all(project_dir.join(AUDIO_DIR)).map_err(|e| e.to_string())?;
    let ext = ext_of(src);
    let lossless_copy = (ext == "wav" || ext == "wave" || ext == "flac") && decoded.rate == project_rate && decoded.channels <= 2;
    let tmp = project_dir.join(AUDIO_DIR).join(format!(".import-{}-{}.part", std::process::id(), unique()));
    let (audio, ext) = if lossless_copy {
        fs::copy(src, &tmp).map_err(|e| format!("Could not copy {name}: {e}"))?;
        (decoded, if ext == "flac" { "flac" } else { "wav" })
    } else {
        let a = conform(&decoded, project_rate)?;
        atomic_write(&tmp, &wav_bytes(&a, 32, true)?).map_err(|e| e.to_string())?;
        (a, "wav")
    };
    let (rel, hash) = place_by_hash(project_dir, &tmp, ext)?;
    let asset = Asset { file: rel, hash, rate: audio.rate, channels: audio.channels, frames: audio.frames() as u64, origin: Origin { kind: "import".into(), name }, unknown: Default::default() };
    Ok(Imported { asset, audio })
}

/// Save processed audio as a new asset (32-bit float WAV). The old asset stays untouched.
pub fn write_asset(project_dir: &Path, audio: &AudioBuffer, origin: Origin) -> Result<Asset> {
    fs::create_dir_all(project_dir.join(AUDIO_DIR)).map_err(|e| e.to_string())?;
    let tmp = project_dir.join(AUDIO_DIR).join(format!(".new-{}-{}.part", std::process::id(), unique()));
    atomic_write(&tmp, &wav_bytes(audio, 32, true)?).map_err(|e| e.to_string())?;
    let (rel, hash) = place_by_hash(project_dir, &tmp, "wav")?;
    Ok(Asset { file: rel, hash, rate: audio.rate, channels: audio.channels, frames: audio.frames() as u64, origin, unknown: Default::default() })
}

/// Move a finished recording from recordings/ into audio/ (a rename on the same disk, so it is
/// atomic). The header is repaired first in case the take was cut short by a crash.
pub fn commit_take(project_dir: &Path, take: &Path, name: &str) -> Result<Imported> {
    crate::wavfix::repair(take)?;
    let audio = decode_file(take)?;
    fs::create_dir_all(project_dir.join(AUDIO_DIR)).map_err(|e| e.to_string())?;
    let (rel, hash) = place_by_hash(project_dir, take, "wav")?;
    let asset = Asset { file: rel, hash, rate: audio.rate, channels: audio.channels, frames: audio.frames() as u64, origin: Origin { kind: "recording".into(), name: name.into() }, unknown: Default::default() };
    Ok(Imported { asset, audio })
}

/// Load an asset's audio for playback, conforming the rate if a hand-edited project disagrees.
pub fn load_asset(project_dir: &Path, asset: &Asset, project_rate: u32) -> Result<AudioBuffer> {
    let path: PathBuf = project_dir.join(&asset.file);
    let a = decode_file(&path)?;
    if a.rate != project_rate {
        return conform(&a, project_rate);
    }
    Ok(a)
}
