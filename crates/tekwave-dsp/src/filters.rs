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

/// A time-constant curve (analog poles and zeros given as time constants) as first-order digital
/// sections. Design:
/// 1. Start from the matched-z map: each root at z = exp(-T / tau).
/// 2. Tune all zeros and poles together (Nelder-Mead, adaptive) so the curve, read relative to
///    ref_hz, follows the analog one on a log grid from 20 Hz to min(20 kHz, 0.45 x rate). The
///    error measure tightens step by step from an L2 norm to the worst case, which keeps the
///    search out of the kinks of a pure worst-case cost.
/// 3. If the worst error is still above 0.02 dB (curves with treble poles at 44.1 and 48 kHz,
///    such as RIAA and FM de-emphasis), add one more first-order section and tune again.
///
/// Results are cached per rate and curve, because the search takes tens of milliseconds and
/// chains are rebuilt on every edit. Never called on the audio thread.
pub fn time_constant(rate: f64, poles_us: &[f64], zeros_us: &[f64], ref_hz: f64) -> Vec<Coeffs> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    type Key = (u64, Vec<u64>, Vec<u64>, u64);
    static CACHE: OnceLock<Mutex<HashMap<Key, Vec<Coeffs>>>> = OnceLock::new();
    let key: Key = (rate.to_bits(), poles_us.iter().map(|v| v.to_bits()).collect(), zeros_us.iter().map(|v| v.to_bits()).collect(), ref_hz.to_bits());
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(hit) = cache.lock().ok().and_then(|c| c.get(&key).cloned()) {
        return hit;
    }
    let out = design_time_constant(rate, poles_us, zeros_us, ref_hz);
    if let Ok(mut c) = cache.lock() {
        if c.len() > 256 {
            c.clear();
        }
        c.insert(key, out.clone());
    }
    out
}

/// Worst error in dB of a time-constant design against the analog curve (both read relative to
/// ref_hz), on the same grid the design uses.
pub fn time_constant_error(rate: f64, secs: &[Coeffs], poles_us: &[f64], zeros_us: &[f64], ref_hz: f64) -> f64 {
    let fit = Fit::new(rate, poles_us, zeros_us, ref_hz);
    let v: Vec<f64> = secs.iter().flat_map(|s| [s.b1 / s.b0, s.a1]).collect();
    fit.cost(&v, 0.0)
}

const GRID: usize = 64;

struct Fit {
    cw: [f64; GRID + 1],
    cw_ref: f64,
    want_db: [f64; GRID + 1],
}

impl Fit {
    fn new(rate: f64, poles_us: &[f64], zeros_us: &[f64], ref_hz: f64) -> Fit {
        let top = (0.45 * rate).min(20000.0);
        let fr: [f64; GRID + 1] = std::array::from_fn(|i| 20.0 * (top / 20.0f64).powf(i as f64 / GRID as f64));
        let r = ref_hz.clamp(1.0, 0.45 * rate);
        let at_ref = tc_analog(r, poles_us, zeros_us);
        Fit {
            cw: fr.map(|f| (2.0 * PI * f / rate).cos()),
            cw_ref: (2.0 * PI * r / rate).cos(),
            want_db: fr.map(|f| 20.0 * (tc_analog(f, poles_us, zeros_us) / at_ref).log10()),
        }
    }
    /// dB of the sections (pairs zero c, pole p; unity at DC) at cos(w).
    fn db(v: &[f64], cw: f64) -> f64 {
        v.as_chunks::<2>().0.iter().map(|[c, p]| 20.0 * first_order_mag(*c, *p, cw).log10()).sum()
    }
    /// L-norm of the error (0 = worst case). Roots must stay inside the unit circle.
    fn cost(&self, v: &[f64], norm: f64) -> f64 {
        if v.iter().any(|x| !x.is_finite() || x.abs() >= 0.999) {
            return 1e9;
        }
        let r = Fit::db(v, self.cw_ref);
        let errs = self.cw.iter().zip(&self.want_db).map(|(cw, w)| (Fit::db(v, *cw) - r - w).abs());
        if norm == 0.0 {
            errs.fold(0.0, f64::max)
        } else {
            errs.map(|e| e.powf(norm)).sum::<f64>().powf(1.0 / norm)
        }
    }
    fn tune(&self, mut v: Vec<f64>) -> (Vec<f64>, f64) {
        for norm in [2.0, 4.0, 8.0, 16.0, 32.0, 64.0, 0.0] {
            v = nelder_mead(v, |x| self.cost(x, norm));
        }
        let e = self.cost(&v, 0.0);
        (v, e)
    }
}

/// |g(1 + c/z)/(1 + p/z)| at cos(w), with g set for unity gain at DC.
fn first_order_mag(c: f64, p: f64, cw: f64) -> f64 {
    (1.0 + p) / (1.0 + c) * ((1.0 + c * c + 2.0 * c * cw) / (1.0 + p * p + 2.0 * p * cw)).sqrt()
}

fn design_time_constant(rate: f64, poles_us: &[f64], zeros_us: &[f64], ref_hz: f64) -> Vec<Coeffs> {
    let t = 1.0 / rate;
    let mut start = Vec::new();
    for &tp in poles_us {
        start.extend([0.0, -(-t / (tp * 1e-6)).exp()]);
    }
    for &tz in zeros_us {
        start.extend([-(-t / (tz * 1e-6)).exp(), 0.0]);
    }
    if start.is_empty() {
        return Vec::new();
    }
    let fit = Fit::new(rate, poles_us, zeros_us, ref_hz);
    let (mut best, mut err) = fit.tune(start.clone());
    let start_err = fit.cost(&start, 0.0);
    if start_err < err {
        (best, err) = (start, start_err);
    }
    if err > 0.02 {
        let mut more = best.clone();
        more.extend([0.0, 0.0]);
        let (m, e) = fit.tune(more);
        if e < err {
            best = m;
        }
    }
    best.as_chunks::<2>()
        .0
        .iter()
        .map(|[c, p]| {
            let g = (1.0 + p) / (1.0 + c);
            Coeffs { b0: g, b1: g * c, b2: 0.0, a1: *p, a2: 0.0 }
        })
        .collect()
}

/// Adaptive Nelder-Mead (Gao and Han 2012 parameters), stopping like SciPy's: when the simplex
/// spans less than 1e-12 in every coordinate and in cost, or after 4000 x n iterations.
fn nelder_mead(x0: Vec<f64>, f: impl Fn(&[f64]) -> f64) -> Vec<f64> {
    let n = x0.len();
    let nf = n as f64;
    let (rho, chi, psi, sigma) = (1.0, 1.0 + 2.0 / nf, 0.75 - 1.0 / (2.0 * nf), 1.0 - 1.0 / nf);
    let mut sim: Vec<Vec<f64>> = vec![x0.clone()];
    for k in 0..n {
        let mut y = x0.clone();
        y[k] = if y[k] != 0.0 { 1.05 * y[k] } else { 0.00025 };
        sim.push(y);
    }
    let mut fs: Vec<f64> = sim.iter().map(|x| f(x)).collect();
    let mut order: Vec<usize> = (0..=n).collect();
    for _ in 0..4000 * n {
        order.sort_by(|a, b| fs[*a].total_cmp(&fs[*b]));
        sim = order.iter().map(|i| sim[*i].clone()).collect();
        fs = order.iter().map(|i| fs[*i]).collect();
        order = (0..=n).collect();
        let spread_x = sim[1..].iter().flat_map(|x| x.iter().zip(&sim[0]).map(|(a, b)| (a - b).abs())).fold(0.0, f64::max);
        let spread_f = fs[1..].iter().map(|v| (v - fs[0]).abs()).fold(0.0, f64::max);
        if spread_x <= 1e-12 && spread_f <= 1e-14 {
            break;
        }
        let xbar: Vec<f64> = (0..n).map(|j| sim[..n].iter().map(|x| x[j]).sum::<f64>() / nf).collect();
        let pt = |t: f64| -> Vec<f64> { (0..n).map(|j| (1.0 + t) * xbar[j] - t * sim[n][j]).collect() };
        let xr = pt(rho);
        let fr = f(&xr);
        let mut shrink = false;
        if fr < fs[0] {
            let xe = pt(rho * chi);
            let fe = f(&xe);
            if fe < fr {
                (sim[n], fs[n]) = (xe, fe);
            } else {
                (sim[n], fs[n]) = (xr, fr);
            }
        } else if fr < fs[n - 1] {
            (sim[n], fs[n]) = (xr, fr);
        } else if fr < fs[n] {
            let xc = pt(psi * rho);
            let fc = f(&xc);
            if fc <= fr {
                (sim[n], fs[n]) = (xc, fc);
            } else {
                shrink = true;
            }
        } else {
            let xcc = pt(-psi);
            let fcc = f(&xcc);
            if fcc < fs[n] {
                (sim[n], fs[n]) = (xcc, fcc);
            } else {
                shrink = true;
            }
        }
        if shrink {
            for k in 1..=n {
                sim[k] = (0..n).map(|j| sim[0][j] + sigma * (sim[k][j] - sim[0][j])).collect();
                fs[k] = f(&sim[k]);
            }
        }
    }
    let best = (0..=n).min_by(|a, b| fs[*a].total_cmp(&fs[*b])).unwrap_or(0);
    sim.swap_remove(best)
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
            let mut s = time_constant(rate, &b.poles_us, &b.zeros_us, b.ref_hz);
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
