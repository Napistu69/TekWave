//! Filter sections for the EQs: biquads from the RBJ "Audio EQ Cookbook" (bilinear transform with
//! frequency pre-warping), Butterworth cascades, and first-order sections for curves defined by
//! analog time constants. All f64, transposed direct form II, denormals flushed.
use std::f64::consts::PI;

use tekwave_core::fx::{BandType, EqBand};

use crate::eq::Coeffs;

/// One second-order section (b2 = a2 = 0 makes it first order) with state for 2 channels.
#[derive(Clone, Copy, Debug, Default)]
pub struct Section {
    pub c: Coeffs,
    z: [[f64; 2]; 2],
}

impl Section {
    pub fn new(c: Coeffs) -> Section {
        Section { c, z: [[0.0; 2]; 2] }
    }
    #[inline]
    pub fn tick(&mut self, ch: usize, x: f64) -> f64 {
        let c = &self.c;
        let z = &mut self.z[ch];
        let y = c.b0 * x + z[0];
        z[0] = c.b1 * x - c.a1 * y + z[1];
        z[1] = c.b2 * x - c.a2 * y;
        if z[0].abs() < 1e-25 {
            z[0] = 0.0;
        }
        if z[1].abs() < 1e-25 {
            z[1] = 0.0;
        }
        y
    }
    pub fn reset(&mut self) {
        self.z = [[0.0; 2]; 2];
    }
}

fn w0(rate: f64, freq: f64) -> f64 {
    2.0 * PI * (freq / rate).clamp(1e-6, 0.49)
}

fn norm(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Coeffs {
    Coeffs { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0 }
}

/// RBJ second-order low-pass or high-pass with quality q.
pub fn pass2(high: bool, rate: f64, freq: f64, q: f64) -> Coeffs {
    let w = w0(rate, freq);
    let (s, c) = (w.sin(), w.cos());
    let a = s / (2.0 * q);
    if high {
        norm((1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0, 1.0 + a, -2.0 * c, 1.0 - a)
    } else {
        norm((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0, 1.0 + a, -2.0 * c, 1.0 - a)
    }
}

/// First-order low-pass or high-pass (bilinear, pre-warped at freq).
pub fn pass1(high: bool, rate: f64, freq: f64) -> Coeffs {
    let k = (w0(rate, freq) / 2.0).tan();
    let a1 = (k - 1.0) / (k + 1.0);
    if high {
        let b0 = 1.0 / (1.0 + k);
        Coeffs { b0, b1: -b0, b2: 0.0, a1, a2: 0.0 }
    } else {
        let b0 = k / (1.0 + k);
        Coeffs { b0, b1: b0, b2: 0.0, a1, a2: 0.0 }
    }
}

/// Butterworth high/low-pass of the given order as cascaded sections.
/// Section k has Q = 1 / (2 sin((2k-1) pi / (2n))); odd orders add one first-order section.
pub fn butterworth(high: bool, rate: f64, freq: f64, order: u8) -> Vec<Coeffs> {
    let n = order.clamp(1, 8) as usize;
    let mut out: Vec<Coeffs> = (1..=n / 2).map(|k| pass2(high, rate, freq, 1.0 / (2.0 * ((2 * k - 1) as f64 * PI / (2 * n) as f64).sin()))).collect();
    if n % 2 == 1 {
        out.push(pass1(high, rate, freq));
    }
    out
}

/// RBJ shelf with slope s (s = 1 is the steepest without a bump).
pub fn shelf(high: bool, rate: f64, freq: f64, gain_db: f64, s: f64) -> Coeffs {
    let a = 10f64.powf(gain_db / 40.0);
    let w = w0(rate, freq);
    let (sw, cw) = (w.sin(), w.cos());
    let alpha = sw / 2.0 * ((a + 1.0 / a) * (1.0 / s - 1.0) + 2.0).max(0.0).sqrt();
    let k = 2.0 * a.sqrt() * alpha;
    if !high {
        norm(a * ((a + 1.0) - (a - 1.0) * cw + k), 2.0 * a * ((a - 1.0) - (a + 1.0) * cw), a * ((a + 1.0) - (a - 1.0) * cw - k), (a + 1.0) + (a - 1.0) * cw + k, -2.0 * ((a - 1.0) + (a + 1.0) * cw), (a + 1.0) + (a - 1.0) * cw - k)
    } else {
        norm(a * ((a + 1.0) + (a - 1.0) * cw + k), -2.0 * a * ((a - 1.0) + (a + 1.0) * cw), a * ((a + 1.0) + (a - 1.0) * cw - k), (a + 1.0) - (a - 1.0) * cw + k, 2.0 * ((a - 1.0) - (a + 1.0) * cw), (a + 1.0) - (a - 1.0) * cw - k)
    }
}

/// RBJ peaking EQ.
pub fn peaking(rate: f64, freq: f64, gain_db: f64, q: f64) -> Coeffs {
    let a = 10f64.powf(gain_db / 40.0);
    let w = w0(rate, freq);
    let alpha = w.sin() / (2.0 * q);
    norm(1.0 + alpha * a, -2.0 * w.cos(), 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * w.cos(), 1.0 - alpha / a)
}

/// RBJ notch.
pub fn notch(rate: f64, freq: f64, q: f64) -> Coeffs {
    let w = w0(rate, freq);
    let alpha = w.sin() / (2.0 * q);
    norm(1.0, -2.0 * w.cos(), 1.0, 1.0 + alpha, -2.0 * w.cos(), 1.0 - alpha)
}

/// RBJ band-pass, 0 dB at the centre.
pub fn bandpass(rate: f64, freq: f64, q: f64) -> Coeffs {
    let w = w0(rate, freq);
    let alpha = w.sin() / (2.0 * q);
    norm(alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * w.cos(), 1.0 - alpha)
}

/// Analog magnitude of a time-constant curve: prod |1 + j w tz| / prod |1 + j w tp| (linear).
pub fn tc_analog(freq: f64, poles_us: &[f64], zeros_us: &[f64]) -> f64 {
    let w = 2.0 * PI * freq;
    let m = |t: &f64| (1.0 + (w * t * 1e-6).powi(2)).sqrt();
    zeros_us.iter().map(m).product::<f64>() / poles_us.iter().map(m).product::<f64>()
}

/// A time-constant curve as first-order sections. Each analog root is placed with the matched-z
/// map (z = exp(-T / tau)), and each section gets one extra real root chosen so its gain at
/// Nyquist equals the analog gain there (DC is exact by construction). This avoids the large
/// treble error a plain bilinear transform gives near Nyquist at 44.1 and 48 kHz. Each section is
/// then tuned together (see refine) to follow the analog curve up to 20 kHz.
pub fn time_constant(rate: f64, poles_us: &[f64], zeros_us: &[f64]) -> Vec<Coeffs> {
    let t = 1.0 / rate;
    let wn = PI * rate; // Nyquist in rad/s
    let mut out = Vec::new();
    for &tp in poles_us {
        let tau = tp * 1e-6;
        let a = (-t / tau).exp();
        let r = 1.0 / (1.0 + (wn * tau).powi(2)).sqrt();
        let k = r * (1.0 + a) / (1.0 - a);
        let c = (1.0 - k) / (1.0 + k);
        let g = (1.0 - a) / (1.0 + c);
        out.push(Coeffs { b0: g, b1: g * c, b2: 0.0, a1: -a, a2: 0.0 });
    }
    for &tz in zeros_us {
        let tau = tz * 1e-6;
        let b = (-t / tau).exp();
        let r = (1.0 + (wn * tau).powi(2)).sqrt();
        let k = r * (1.0 - b) / (1.0 + b);
        let d = (k - 1.0) / (k + 1.0);
        let g = (1.0 + d) / (1.0 - b);
        out.push(Coeffs { b0: g, b1: -g * b, b2: 0.0, a1: d, a2: 0.0 });
    }
    refine(rate, &mut out, |f| tc_analog(f, poles_us, zeros_us));
    out
}

const GRID: usize = 64;

/// Log-spaced check points from 20 Hz to min(20 kHz, 0.45 x rate).
fn grid(rate: f64) -> [f64; GRID + 1] {
    let top = (0.45 * rate).min(20000.0);
    std::array::from_fn(|i| 20.0 * (top / 20.0f64).powf(i as f64 / GRID as f64))
}

/// |g(1 + c/z)/(1 + p/z)| at cos(w), with g set for unity gain at DC.
fn first_order_mag(c: f64, p: f64, cw: f64) -> f64 {
    (1.0 + p) / (1.0 + c) * ((1.0 + c * c + 2.0 * c * cw) / (1.0 + p * p + 2.0 * p * cw)).sqrt()
}

/// Tune the first-order sections' zeros and poles so their product follows the analog curve
/// across the audio band (worst-case dB error, Nelder-Mead per section, two rounds, starting
/// from the matched-z design). Runs when the chain is built, never on the audio thread. Keeps
/// the starting design if tuning does not make the whole curve better.
fn refine(rate: f64, secs: &mut [Coeffs], target: impl Fn(f64) -> f64) {
    let fr = grid(rate);
    let cw: [f64; GRID + 1] = fr.map(|f| (2.0 * PI * f / rate).cos());
    let want: [f64; GRID + 1] = fr.map(&target);
    let to_cp = |s: &Coeffs| [s.b1 / s.b0, s.a1];
    let total_err = |cps: &[[f64; 2]]| {
        (0..=GRID).map(|i| (20.0 * (cps.iter().map(|v| first_order_mag(v[0], v[1], cw[i])).product::<f64>() / want[i]).log10()).abs()).fold(0.0, f64::max)
    };
    let mut cps: Vec<[f64; 2]> = secs.iter().map(to_cp).collect();
    let start_err = total_err(&cps);
    for _round in 0..3 {
        for k in 0..cps.len() {
            let rest: [f64; GRID + 1] = std::array::from_fn(|i| cps.iter().enumerate().filter(|(j, _)| *j != k).map(|(_, v)| first_order_mag(v[0], v[1], cw[i])).product());
            let cost = |v: [f64; 2]| {
                if v[0].abs() >= 0.999 || v[1].abs() >= 0.999 {
                    return f64::INFINITY;
                }
                (0..=GRID).map(|i| (20.0 * (first_order_mag(v[0], v[1], cw[i]) * rest[i] / want[i]).log10()).abs()).fold(0.0, f64::max)
            };
            // Restarts shake the simplex loose from the kinks of a worst-case cost.
            for step in [0.05, 0.01, 0.002, 0.0005] {
                cps[k] = nelder_mead(cps[k], step, &cost);
            }
        }
    }
    if total_err(&cps) < start_err {
        for (s, v) in secs.iter_mut().zip(&cps) {
            let g = (1.0 + v[1]) / (1.0 + v[0]);
            *s = Coeffs { b0: g, b1: g * v[0], b2: 0.0, a1: v[1], a2: 0.0 };
        }
    }
}

fn nelder_mead(s0: [f64; 2], step: f64, cost: &impl Fn([f64; 2]) -> f64) -> [f64; 2] {
    let mut pts = [s0, [s0[0] + step, s0[1]], [s0[0], s0[1] + step]];
    let mut val = pts.map(cost);
    for _ in 0..300 {
        let mut idx = [0usize, 1, 2];
        idx.sort_by(|a, b| val[*a].total_cmp(&val[*b]));
        let (b, m, w) = (idx[0], idx[1], idx[2]);
        if (val[w] - val[b]).abs() < 1e-9 && (pts[w][0] - pts[b][0]).abs() + (pts[w][1] - pts[b][1]).abs() < 1e-10 {
            break;
        }
        let cen = [(pts[b][0] + pts[m][0]) / 2.0, (pts[b][1] + pts[m][1]) / 2.0];
        let at = |t: f64| [cen[0] + t * (pts[w][0] - cen[0]), cen[1] + t * (pts[w][1] - cen[1])];
        let r = at(-1.0);
        let fr = cost(r);
        if fr < val[b] {
            let e = at(-2.0);
            let fe = cost(e);
            (pts[w], val[w]) = if fe < fr { (e, fe) } else { (r, fr) };
        } else if fr < val[m] {
            (pts[w], val[w]) = (r, fr);
        } else {
            let k = at(0.5);
            let fk = cost(k);
            if fk < val[w] {
                (pts[w], val[w]) = (k, fk);
            } else {
                for i in [m, w] {
                    pts[i] = [(pts[i][0] + pts[b][0]) / 2.0, (pts[i][1] + pts[b][1]) / 2.0];
                    val[i] = cost(pts[i]);
                }
            }
        }
    }
    let best = (0..3).min_by(|a, b| val[*a].total_cmp(&val[*b])).unwrap_or(0);
    if val[best] < cost(s0) { pts[best] } else { s0 }
}

/// The sections for one EQ band at a sample rate (empty when the band does nothing).
pub fn band_sections(b: &EqBand, rate: f64) -> Vec<Coeffs> {
    let b = b.clamped();
    if b.is_neutral() {
        return Vec::new();
    }
    let f = b.freq.min(0.45 * rate);
    match b.kind {
        BandType::Highpass => butterworth(true, rate, f, b.order),
        BandType::Lowpass => butterworth(false, rate, f, b.order),
        BandType::LowShelf => vec![shelf(false, rate, f, b.gain_db, b.slope)],
        BandType::HighShelf => vec![shelf(true, rate, f, b.gain_db, b.slope)],
        BandType::Peaking => vec![peaking(rate, f, b.gain_db, b.q)],
        BandType::Notch => vec![notch(rate, f, b.q)],
        BandType::Bandpass => vec![bandpass(rate, f, b.q)],
        BandType::TimeConstant => {
            let mut s = time_constant(rate, &b.poles_us, &b.zeros_us);
            // 0 dB at the reference frequency (e.g. RIAA reads 0 dB at 1 kHz).
            let at_ref: f64 = s.iter().map(|c| c.response_db(rate, b.ref_hz.min(0.45 * rate))).sum();
            if let Some(first) = s.first_mut() {
                let g = 10f64.powf(-at_ref / 20.0);
                first.b0 *= g;
                first.b1 *= g;
                first.b2 *= g;
            }
            s
        }
    }
}
