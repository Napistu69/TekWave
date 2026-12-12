//! Fade curves. t runs 0..1 across the fade.
use tekwave_core::project::Curve;

/// Gain for a fade-in at position t (0 = start of fade, 1 = end).
#[inline]
pub fn fade_in_gain(curve: Curve, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    match curve {
        Curve::Linear => t,
        // Equal power: sin keeps the summed power of a crossfade constant.
        Curve::EqualPower => (t * std::f32::consts::FRAC_PI_2).sin(),
    }
}

/// Gain for a fade-out at position t (0 = start of fade, 1 = end).
#[inline]
pub fn fade_out_gain(curve: Curve, t: f32) -> f32 {
    fade_in_gain(curve, 1.0 - t)
}

/// The fade gain of a clip at frame i (0-based inside the clip).
#[inline]
pub fn clip_fade_gain(i: u64, len: u64, fade_in: Option<(u64, Curve)>, fade_out: Option<(u64, Curve)>) -> f32 {
    let mut g = 1.0;
    if let Some((n, c)) = fade_in {
        if n > 0 && i < n {
            g *= fade_in_gain(c, (i as f32 + 0.5) / n as f32);
        }
    }
    if let Some((n, c)) = fade_out {
        if n > 0 && i + n >= len {
            let into = i + n - len;
            g *= fade_out_gain(c, (into as f32 + 0.5) / n as f32);
        }
    }
    g
}
