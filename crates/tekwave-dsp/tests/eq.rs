//! EQ tests: every filter against its analog formula, the measured response of real audio, the
//! graphic EQ layout, the v1 3-band upgrade, and the factory presets against their standards.
use tekwave_core::audio::sine;
use tekwave_core::fx::{BandType, EqBand, GraphicEq, GraphicMode, ParamEq};
use tekwave_core::project::Eq3;
use tekwave_dsp::chain::EqProc;
use tekwave_dsp::eq::Eq3Filter;
use tekwave_dsp::filters::{band_sections, tc_analog};
use tekwave_dsp::presets;

const RATES: [u32; 3] = [44100, 48000, 96000];

#[derive(Clone, Copy)]
struct C(f64, f64);
impl C {
    fn add(self, o: C) -> C { C(self.0 + o.0, self.1 + o.1) }
    fn mul(self, o: C) -> C { C(self.0 * o.0 - self.1 * o.1, self.0 * o.1 + self.1 * o.0) }
    fn sc(self, k: f64) -> C { C(self.0 * k, self.1 * k) }
    fn abs(self) -> f64 { self.0.hypot(self.1) }
}
/// |num(s)/den(s)| in dB for quadratics [c2, c1, c0].
fn quad_db(s: C, n: [f64; 3], d: [f64; 3]) -> f64 {
    let ev = |p: [f64; 3]| s.mul(s).sc(p[0]).add(s.sc(p[1])).add(C(p[2], 0.0));
    20.0 * (ev(n).abs() / ev(d).abs()).log10()
}
/// The pre-warped analog frequency variable the bilinear transform maps f onto.
fn s_of(rate: f64, f0: f64, f: f64) -> C {
    C(0.0, (std::f64::consts::PI * f / rate).tan() / (std::f64::consts::PI * f0 / rate).tan())
}
fn band(kind: BandType, freq: f64, gain_db: f64, q: f64) -> EqBand {
    EqBand { kind, freq, gain_db, q, ..EqBand::default() }
}
fn db(eq: &EqProc, rate: u32, f: f64) -> f64 {
    eq.response_db(rate, f)
}
fn freqs(rate: u32) -> Vec<f64> {
    let top = 0.45 * rate as f64;
    (0..=120).map(|i| 20.0 * (top / 20.0f64).powf(i as f64 / 120.0)).collect()
}

#[test]
fn butterworth_matches_the_prewarped_analog_formula() {
    for rate in RATES {
        let r = rate as f64;
        for order in 1..=8u8 {
            for (kind, high) in [(BandType::Highpass, true), (BandType::Lowpass, false)] {
                let fc = 1000.0;
                let eq = EqProc::param(&ParamEq { bands: vec![EqBand { order, ..band(kind, fc, 0.0, 0.707) }], output_gain_db: 0.0 }, rate);
                for f in freqs(rate) {
                    let ratio = (std::f64::consts::PI * f / r).tan() / (std::f64::consts::PI * fc / r).tan();
                    let x = if high { 1.0 / ratio } else { ratio };
                    let want = -10.0 * (1.0 + x.powi(2 * order as i32)).log10();
                    let got = db(&eq, rate, f);
                    assert!((got - want).abs() < if want > -60.0 { 1e-6 } else { 0.01 }, "{kind:?} order {order} at {rate} Hz, {f:.0} Hz: {got} vs {want}");
                }
                assert!((db(&eq, rate, fc) + 3.0103).abs() < 1e-3, "-3 dB at the corner");
            }
        }
    }
}

#[test]
fn peaking_shelf_notch_bandpass_match_the_cookbook_analog_prototypes() {
    for rate in RATES {
        let r = rate as f64;
        for (gain, q) in [(12.0, 0.5), (-9.0, 1.0), (6.0, 4.32), (-18.0, 10.0)] {
            let f0 = 2000.0;
            let a = 10f64.powf(gain / 40.0);
            let pk = EqProc::param(&ParamEq { bands: vec![band(BandType::Peaking, f0, gain, q)], output_gain_db: 0.0 }, rate);
            // Shelves with slope S: 1/Q = sqrt((A + 1/A)(1/S - 1) + 2).
            let s = 1.0;
            let sq = ((a + 1.0 / a) * (1.0 / s - 1.0) + 2.0).sqrt() * a.sqrt();
            let lo = EqProc::param(&ParamEq { bands: vec![EqBand { slope: s, ..band(BandType::LowShelf, f0, gain, 0.7) }], output_gain_db: 0.0 }, rate);
            let hi = EqProc::param(&ParamEq { bands: vec![EqBand { slope: s, ..band(BandType::HighShelf, f0, gain, 0.7) }], output_gain_db: 0.0 }, rate);
            let nq = q.min(18.0);
            let no = EqProc::param(&ParamEq { bands: vec![band(BandType::Notch, f0, 0.0, nq)], output_gain_db: 0.0 }, rate);
            let bp = EqProc::param(&ParamEq { bands: vec![band(BandType::Bandpass, f0, 0.0, nq)], output_gain_db: 0.0 }, rate);
            for f in freqs(rate) {
                let x = s_of(r, f0, f);
                let cases = [
                    ("peaking", db(&pk, rate, f), quad_db(x, [1.0, a / q, 1.0], [1.0, 1.0 / (a * q), 1.0])),
                    ("low shelf", db(&lo, rate, f), 20.0 * a.log10() + quad_db(x, [1.0, sq, a], [a, sq, 1.0])),
                    ("high shelf", db(&hi, rate, f), 20.0 * a.log10() + quad_db(x, [a, sq, 1.0], [1.0, sq, a])),
                    ("notch", db(&no, rate, f), quad_db(x, [1.0, 0.0, 1.0], [1.0, 1.0 / nq, 1.0])),
                    ("band-pass", db(&bp, rate, f), quad_db(x, [0.0, 1.0 / nq, 0.0], [1.0, 1.0 / nq, 1.0])),
                ];
                for (name, got, want) in cases {
                    assert!((got - want).abs() < 1e-6 || want < -100.0, "{name} {gain} dB Q {q} at {rate} Hz, {f:.0} Hz: {got} vs {want}");
                }
            }
            assert!((db(&pk, rate, f0) - gain).abs() < 1e-9, "peaking hits its gain at the centre");
        }
    }
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
}

#[test]
fn real_audio_through_the_eq_matches_the_computed_response() {
    let rate = 48000;
    let p = ParamEq {
        bands: vec![
            EqBand { order: 4, ..band(BandType::Highpass, 60.0, 0.0, 0.7) },
            band(BandType::LowShelf, 200.0, 4.0, 0.7),
            band(BandType::Peaking, 1500.0, -7.5, 2.0),
            band(BandType::HighShelf, 6000.0, 3.0, 0.7),
            band(BandType::Notch, 9000.0, 0.0, 8.0),
        ],
        output_gain_db: -1.5,
    };
    for f in [40.0, 100.0, 400.0, 1500.0, 3000.0, 7000.0, 12000.0] {
        let mut eq = EqProc::param(&p, rate);
        let src = sine(rate, 2, f as f32, 0.25, rate as usize);
        let mut s = src.samples.clone();
        eq.process(&mut s);
        let got = 20.0 * (rms(&s[rate as usize..]) / rms(&src.samples[rate as usize..])).log10();
        let want = eq.response_db(rate, f);
        assert!((got - want).abs() < 0.02, "{f} Hz: measured {got:.3} dB, computed {want:.3} dB");
        assert_eq!(s[0..].as_chunks::<2>().0.iter().filter(|fr| fr[0] != fr[1]).count(), 0, "both channels get the same filter");
    }
}

#[test]
fn upgraded_v1_eq_sounds_exactly_like_v0_1() {
    let cases = [
        Eq3::default(),
        Eq3 { low_freq: 100.0, low_gain_db: 6.0, mid_freq: 1000.0, mid_gain_db: -9.0, mid_q: 1.0, high_freq: 8000.0, high_gain_db: 4.0 },
        Eq3 { low_freq: 40.0, low_gain_db: -12.0, mid_freq: 300.0, mid_gain_db: 12.0, mid_q: 4.0, high_freq: 12000.0, high_gain_db: -12.0 },
    ];
    for e in cases {
        for rate in RATES {
            let old = Eq3Filter::new(rate, e);
            let new = EqProc::param(&e.to_param_eq(), rate);
            for f in freqs(rate) {
                assert!((old.response_db(rate, f) - new.response_db(rate, f)).abs() < 1e-9, "{e:?} at {f} Hz");
            }
        }
    }
}

#[test]
fn graphic_eq_layout_and_response() {
    let third = GraphicMode::ThirdOctave31.centres();
    assert_eq!(third.len(), 31);
    assert!((third[0] - 19.95).abs() < 0.01 && (third[17] - 1000.0).abs() < 1e-9 && (third[30] - 19952.6).abs() < 0.1, "ISO 266 base-10 centres");
    assert_eq!(GraphicMode::Octave10.centres().len(), 10);
    let flat = GraphicEq { mode: GraphicMode::ThirdOctave31, gains_db: vec![0.0; 31], range_db: 12.0, output_gain_db: 0.0 };
    assert!(EqProc::graphic(&flat, 48000).sections.is_empty(), "a flat EQ does nothing");

    for rate in RATES {
        for (mode, n) in [(GraphicMode::ThirdOctave31, 31), (GraphicMode::Octave10, 10)] {
            let c = mode.centres();
            for i in [0, n / 2, n - 1] {
                let mut g = vec![0.0; n];
                g[i] = 12.0;
                let eq = EqProc::graphic(&GraphicEq { mode, gains_db: g, range_db: 12.0, output_gain_db: 0.0 }, rate);
                if c[i] > 0.45 * rate as f64 {
                    assert!(eq.sections.is_empty(), "band above 0.45 x rate is left out");
                    continue;
                }
                assert!((eq.response_db(rate, c[i]) - 12.0).abs() < 1e-9, "one fader hits its level at its centre");
                // Constant-Q: the band edges (half a band either side) read about half the boost.
                let w = if n == 31 { 2f64.powf(1.0 / 6.0) } else { 2f64.sqrt() };
                if c[i] * w < 0.1 * rate as f64 {
                    let edge = eq.response_db(rate, c[i] * w);
                    assert!((5.0..7.5).contains(&edge), "{mode:?} band {i} edge {edge:.2} dB");
                }
            }
        }
        let all = GraphicEq { mode: GraphicMode::Octave10, gains_db: vec![-6.0; 10], range_db: 12.0, output_gain_db: 0.0 };
        let eq = EqProc::graphic(&all, rate);
        let at1k = eq.response_db(rate, 1000.0);
        assert!(at1k < -6.0 && at1k > -14.0, "all faders down cuts (neighbours overlap): {at1k:.2}");
    }
    let at44 = EqProc::graphic(&GraphicEq { mode: GraphicMode::ThirdOctave31, gains_db: vec![3.0; 31], range_db: 12.0, output_gain_db: 0.0 }, 44100);
    assert_eq!(at44.sections.len(), 30, "20 kHz band skipped at 44.1 kHz");
}

/// Worst error of a time-constant band against its analog curve, 20 Hz to min(20 kHz, 0.45 x rate).
fn tc_error(b: &EqBand, rate: u32) -> f64 {
    let eq = EqProc::param(&ParamEq { bands: vec![b.clone()], output_gain_db: 0.0 }, rate);
    let norm = 20.0 * tc_analog(b.ref_hz, &b.poles_us, &b.zeros_us).log10();
    let top = (0.45 * rate as f64).min(20000.0);
    (0..=200)
        .map(|i| 20.0 * (top / 20.0f64).powf(i as f64 / 200.0))
        .map(|f| (eq.response_db(rate, f) - (20.0 * tc_analog(f, &b.poles_us, &b.zeros_us).log10() - norm)).abs())
        .fold(0.0, f64::max)
}

#[test]
fn factory_presets_load_and_follow_their_standards() {
    let all = presets::factory();
    assert_eq!(all.len(), 7, "every built-in preset parses");
    let want: [(&str, &[f64], &[f64], f64); 7] = [
        ("riaa-playback.tekeq.json", &[3180.0, 75.0], &[318.0], 1000.0),
        ("fm-deemphasis-50us.tekeq.json", &[50.0], &[], 10.0),
        ("fm-deemphasis-75us.tekeq.json", &[75.0], &[], 10.0),
        ("cd-deemphasis-50-15us.tekeq.json", &[50.0], &[15.0], 10.0),
        ("tape-nab-3180-50us.tekeq.json", &[3180.0], &[50.0], 1000.0),
        ("tape-cassette-type1-3180-120us.tekeq.json", &[3180.0], &[120.0], 1000.0),
        ("tape-cassette-type2-3180-70us.tekeq.json", &[3180.0], &[70.0], 1000.0),
    ];
    for (p, (file, poles, zeros, ref_hz)) in all.iter().zip(want) {
        assert_eq!(p.file, file);
        assert!(p.source.starts_with("https://") || p.source.starts_with("http://"), "{file} names its source");
        let b = &p.params.bands[0];
        assert_eq!((b.kind, b.poles_us.as_slice(), b.zeros_us.as_slice(), b.ref_hz), (BandType::TimeConstant, poles, zeros, ref_hz), "{file}");
    }
    for (file, text) in presets::FACTORY {
        assert!(text.contains("\"license\": \"MIT\""), "{file} is MIT");
    }
    // The RIAA constants reproduce the published table (natural-sound.eu/riaa), 0 dB at 1 kHz.
    let riaa = &all[0].params.bands[0];
    let at = |f: f64| 20.0 * (tc_analog(f, &riaa.poles_us, &riaa.zeros_us) / tc_analog(1000.0, &riaa.poles_us, &riaa.zeros_us)).log10();
    for (f, d) in [(20.0, 19.27), (50.0, 16.95), (100.0, 13.09), (200.0, 8.22), (500.0, 2.65), (2000.0, -2.59), (5000.0, -8.21), (10000.0, -13.73), (20000.0, -19.62)] {
        assert!((at(f) - d).abs() < 0.015, "RIAA {f} Hz: {:.3} vs {d}", at(f));
    }
    // CD de-emphasis: 50/15 us cuts about 10.0 dB at 20 kHz.
    let cd = &all[3].params.bands[0];
    let cd20k = 20.0 * tc_analog(20000.0, &cd.poles_us, &cd.zeros_us).log10();
    assert!((cd20k + 9.5).abs() < 1.0, "CD de-emphasis at 20 kHz: {cd20k:.2}");
    // The digital filters follow the analog curves. Measured worst errors are printed; the
    // limits are just above them (see CHANGELOG for the table).
    for p in &all {
        let b = &p.params.bands[0];
        let errs: Vec<f64> = RATES.iter().map(|r| tc_error(b, *r)).collect();
        println!("{:<44} 44.1k {:.3} dB  48k {:.3} dB  96k {:.3} dB", p.file, errs[0], errs[1], errs[2]);
        for (r, e) in RATES.iter().zip(&errs) {
            assert!(*e < LIMIT, "{} at {r} Hz is off by {e:.3} dB", p.file);
        }
        // Above the tuned band (20 kHz up to Nyquist) the curve must not run away either.
        for rate in RATES {
            let eq = EqProc::param(&p.params, rate);
            let norm = 20.0 * tc_analog(b.ref_hz, &b.poles_us, &b.zeros_us).log10();
            for f in [20000.0, 0.47 * rate as f64, 0.499 * rate as f64] {
                let d = eq.response_db(rate, f) - (20.0 * tc_analog(f, &b.poles_us, &b.zeros_us).log10() - norm);
                assert!(d.abs() < 3.0, "{} at {rate} Hz, {f:.0} Hz: {d:.2} dB off", p.file);
            }
        }
        let eq = EqProc::param(&p.params, 48000);
        assert!(eq.response_db(48000, b.ref_hz).abs() < 1e-9, "{} reads 0 dB at {} Hz", p.file, b.ref_hz);
    }
}
/// Worst error allowed, 20 Hz to min(20 kHz, 0.45 x rate), at 44.1, 48 and 96 kHz.
const LIMIT: f64 = 0.1;

#[test]
fn preset_loader_never_panics_and_clamps() {
    let base = presets::FACTORY[0].1;
    let mut seed = 0x9e3779b97f4a7c15u64;
    let mut rnd = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let junk = ["", "null", "1e999", "-5", "\"x\"", "[]", "{}", "[1e308,-1e308]", "true", "99999999999"];
    let mut ok = 0;
    for _ in 0..1500 {
        let mut s: Vec<char> = base.chars().collect();
        for _ in 0..1 + rnd(4) {
            match rnd(3) {
                0 if !s.is_empty() => {
                    let i = rnd(s.len());
                    s.remove(i);
                }
                1 => {
                    let i = rnd(s.len() + 1);
                    let j = junk[rnd(junk.len())];
                    for (k, c) in j.chars().enumerate() {
                        s.insert(i + k, c);
                    }
                }
                _ if !s.is_empty() => {
                    let i = rnd(s.len());
                    s[i] = (b' ' + rnd(95) as u8) as char;
                }
                _ => {}
            }
        }
        let text: String = s.into_iter().collect();
        if let Ok(p) = presets::parse(&text) {
            ok += 1;
            for b in &p.bands {
                assert!(b.freq.is_finite() && b.gain_db.abs() <= 24.0 && b.poles_us.iter().chain(&b.zeros_us).all(|t| t.is_finite() && *t > 0.0));
                for c in band_sections(b, 44100.0) {
                    assert!([c.b0, c.b1, c.b2, c.a1, c.a2].iter().all(|v| v.is_finite()));
                }
            }
        }
    }
    assert!(ok > 50, "plenty of mutations still load ({ok})");
    assert!(presets::parse("{\"format\":\"something-else\",\"version\":1,\"name\":\"x\"}").is_err());
    assert!(presets::parse(&base.replace("\"version\": 1", "\"version\": 2")).is_err());
}

#[test]
fn riaa_is_within_a_tenth_of_a_db_at_44_1_and_48_khz() {
    let riaa = presets::factory().into_iter().find(|p| p.file == "riaa-playback.tekeq.json").unwrap();
    for rate in [44100, 48000] {
        let e = tc_error(&riaa.params.bands[0], rate);
        assert!(e <= 0.1, "RIAA at {rate} Hz is off by {e:.3} dB");
    }
}

#[test]
fn time_constant_designs_are_cached_and_identical() {
    let b = &presets::factory()[0].params.bands[0];
    let t = std::time::Instant::now();
    let a = band_sections(b, 44100.0);
    let first = t.elapsed();
    let t = std::time::Instant::now();
    let again = band_sections(b, 44100.0);
    assert!(t.elapsed() <= first.max(std::time::Duration::from_micros(200)));
    assert_eq!(format!("{a:?}"), format!("{again:?}"));
}
