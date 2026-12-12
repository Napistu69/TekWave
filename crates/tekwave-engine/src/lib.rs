//! tekwave-engine: the real-time side.
//!
//! * shared: lock-free transport state and meters (atomics) read by the window.
//! * playback: the output callback's core. It swaps in new mix graphs through an rtrb queue,
//!   hands old ones back to be freed elsewhere, and never allocates, locks or does I/O.
//! * record: the input callback's core (into an rtrb ring) and the disk writer thread that
//!   streams takes to recordings/ with the WAV header updated every second (crash-safe).
//! * device: cpal devices and streams (WASAPI shared mode on Windows; the ASIO feature is off).
//!
//! The playback and record cores are plain structs, so they are tested without a sound card.
pub mod device;
pub mod playback;
pub mod record;
pub mod shared;

pub use device::{list_devices, DeviceInfo, DeviceList, Engine, OutputInfo};
pub use shared::{Meters, Shared};
