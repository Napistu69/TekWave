//! tekwave-io: getting audio into and out of TekWave.
//!
//! * decode: WAV, FLAC, MP3, Ogg Vorbis, AAC (M4A/MP4/ADTS), ALAC, AIFF in pure Rust, permissive
//!   licences only (own WAV/AIFF/MP4 readers, claxon, nanomp3, lewton, aac-decoder, alac).
//! * conform: offline resampling to the project rate (rubato, FFT-based, high quality).
//! * import: copies audio into the project's audio/ folder, named by its content hash.
//! * export: WAV 16/24-bit (TPDF dither) and 32-bit float (hound), FLAC 16/24-bit (flacenc).
//! * ffmpeg: optional separate ffmpeg program for MP3, Opus, Ogg and M4A export (never linked).
pub mod decode;
pub mod export;
pub mod ffmpeg;
pub mod import;
pub mod mp4;
pub mod pcm;
pub mod wavfix;

pub use decode::{conform, decode_file};
pub use export::{export, export_with, Dither, ExportFormat};

/// Plain-words error for anything audio-file related.
pub type Result<T> = std::result::Result<T, String>;

/// Extensions TekWave can open without FFmpeg.
pub const DECODE_EXTENSIONS: [&str; 11] = ["wav", "wave", "flac", "mp3", "ogg", "oga", "m4a", "mp4", "aac", "aif", "aiff"];
/// Extensions TekWave can open when FFmpeg is available.
pub const FFMPEG_EXTENSIONS: [&str; 6] = ["opus", "wma", "ac3", "amr", "mka", "webm"];
