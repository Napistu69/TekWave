//! tekwave-core: everything about a TekWave project that does not need a sound card.
//!
//! * project: the plain-JSON project.json v2 model (v1 files are upgraded on load)
//! * fx: the insert chain and the built-in processors' settings (all times are whole samples).
//! * edit + history: non-destructive edits with a full undo/redo stack.
//! * store: .tekwave folders and .tekwave.zip files, always written atomically.
//! * peaks + spectrogram: waveform pyramids and spectrogram tiles for the timeline.
//! * settings: the app's saved preferences.
pub mod audio;
pub mod edit;
pub mod error;
pub mod fx;
pub mod history;
pub mod peaks;
pub mod project;
pub mod settings;
pub mod spectrogram;
pub mod store;

pub use audio::AudioBuffer;
pub use error::{Error, Result};
pub use project::Project;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const APP_NAME: &str = "TekWave";
