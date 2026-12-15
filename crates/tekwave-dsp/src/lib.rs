//! tekwave-dsp: clean-room DSP from textbook and standards sources.
//!
//! * fade: linear and equal-power fade curves.
//! * eq: RBJ "Audio EQ Cookbook" biquads (low shelf, peaking, high shelf) as a 3-band EQ.
//! * filters: EQ sections (RBJ, Butterworth, time-constant curves); chain: the insert chain
//!   (parametric EQ, graphic EQ, limiter); limiter: the true-peak brickwall limiter.
//! * loudness: EBU R128 / ITU-R BS.1770 measurement (ebur128 crate) and normalisation presets.
//! * duck: auto duck (lower music under a voice).
//! * stretch: tempo and pitch change (Signalsmith Stretch).
//! * live_loudness: momentary and short-term LUFS for the meter (no heap memory).
//! * ops: gain, reverse, silence, peak normalise on whole buffers.
//! * mixer: the one render function used for both live playback and export, so they match.
//! * resample: a tiny streaming linear resampler for sound cards that run at another rate.
pub mod chain;
pub mod denoise;
pub mod duck;
pub mod dynamics;
pub mod eq;
pub mod filters;
pub mod limiter;
pub mod live_loudness;
pub mod fade;
pub mod loudness;
pub mod mixer;
pub mod ops;
pub mod presets;
pub mod resample;
pub mod stretch;

pub use mixer::{render_range, MixGraph};
