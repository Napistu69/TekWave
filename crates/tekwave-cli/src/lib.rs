//! tekwave-cli: the pieces shared by the "tekwave" command and the app.
//!
//! * session: open a project (folder or zip) and decode its audio.
//! * render: mix down, with optional loudness or peak normalisation, and export.
//! * demo: build a small synthetic multitrack project (for tests and for trying TekWave out).
//! * diagnose: the offline self-check behind "tekwave diagnose" and "TekWave --diagnose".
//! * cli: argument handling for the command.
pub mod cli;
pub mod demo;
pub mod diagnose;
pub mod render;
pub mod session;

pub const LINKED_CRATES: &str = include_str!(concat!(env!("OUT_DIR"), "/linked-crates.txt"));

/// "MM:SS.mmm" (hours are folded into minutes) for a sample position.
pub fn timecode(frames: u64, rate: u32) -> String {
    let ms = frames * 1000 / rate.max(1) as u64;
    format!("{:02}:{:02}.{:03}", ms / 60000, (ms / 1000) % 60, ms % 1000)
}
