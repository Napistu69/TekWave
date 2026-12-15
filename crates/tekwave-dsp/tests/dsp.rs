use std::collections::HashMap;
use std::sync::Arc;

use tekwave_core::audio::{db_to_gain, sine, AudioBuffer};
use tekwave_core::edit::Edit;
use tekwave_core::history::History;
use tekwave_core::project::{Asset, Curve, Edge, Eq3, Origin, Project};
use tekwave_dsp::eq::{Band, Coeffs, Eq3Filter};
use tekwave_dsp::fade::{clip_fade_gain, fade_in_gain, fade_out_gain};
use tekwave_dsp::loudness::{self, Preset, Target};
use tekwave_dsp::mixer::{pan_gains, render_range, MixGraph};
use tekwave_dsp::ops;
use tekwave_dsp::resample::LinearResampler;

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / x.len() as f64).sqrt()
}

/// Gain (dB) a filter applies to a steady sine, measured after it settles.
fn measured_db(params: Eq3, freq: f32) -> f64 {
    let a = sine(48000, 1, freq, 0.25, 48000);
    let mut f = Eq3Filter::new(48000, params);
    let mut s = a.samples.clone();
    f.process_buffer(&mut s, 1);
    20.0 * (rms(&s[24000..]) / rms(&a.samples[24000..])).log10()
}

#[test]
fn eq_bands_hit_their_targets() {
    let p = Eq3 { low_freq: 100.0, low_gain_db: 6.0, mid_freq: 1000.0, mid_gain_db: -9.0, mid_q: 1.0, high_freq: 8000.0, high_gain_db: 4.0 };
    // Low shelf: full boost well below its corner.
    assert!((measured_db(Eq3 { mid_gain_db: 0.0, high_gain_db: 0.0, ..p }, 30.0) - 6.0).abs() < 0.4);
    // Peaking: exact gain at its centre.
    assert!((measured_db(Eq3 { low_gain_db: 0.0, high_gain_db: 0.0, ..p }, 1000.0) + 9.0).abs() < 0.1);
    // High shelf: full boost well above.
    assert!((measured_db(Eq3 { low_gain_db: 0.0, mid_gain_db: 0.0, ..p }, 18000.0) - 4.0).abs() < 0.3);
    // Measured response matches the analytic response everywhere we look.
    let f = Eq3Filter::new(48000, p);
    for freq in [50.0, 200.0, 700.0, 1000.0, 3000.0, 12000.0] {
        let m = measured_db(p, freq);
        let a = f.response_db(48000, freq as f64);
        assert!((m - a).abs() < 0.15, "{freq} Hz: measured {m:.2} vs analytic {a:.2}");
    }
    // Flat EQ is bit-exact bypass.
    assert!(Eq3Filter::new(48000, Eq3::default()).bypass);
    let c = Coeffs::design(Band::Peaking, 48000.0, 1000.0, 0.0, 1.0);
    assert!(c.response_db(48000.0, 440.0).abs() < 1e-9);
}

#[test]
fn ebu_r128_reference_tone_reads_minus_23_lufs() {
    // EBU Tech 3341 case 1: stereo 1 kHz sine at -23 dBFS reads -23.0 LUFS.
    let a = sine(48000, 2, 1000.0, db_to_gain(-23.0), 48000 * 20);
    let m = loudness::measure(&a);
    let l = m.integrated_lufs.unwrap();
    assert!((l + 23.0).abs() < 0.1, "got {l}");
    assert!((m.sample_peak_db + 23.0).abs() < 0.05);
    assert!(loudness::measure(&AudioBuffer::silent(48000, 2, 48000)).integrated_lufs.is_none());
}

#[test]
fn loudness_presets_normalize_accurately() {
    for preset in [Preset::Podcast, Preset::Streaming, Preset::Broadcast] {
        let mut a = sine(48000, 2, 440.0, 0.05, 48000 * 10);
        let rep = loudness::normalize(&mut a, preset.target()).unwrap();
        assert!(!rep.peak_limited);
        let Target::Lufs { lufs, .. } = preset.target() else { unreachable!() };
        let after = loudness::measure(&a).integrated_lufs.unwrap();
        assert!((after - lufs).abs() < 0.1, "{}: {after}", preset.label());
    }
    let mut a = sine(48000, 1, 440.0, 0.3, 48000);
    loudness::normalize(&mut a, Preset::Peak.target()).unwrap();
    assert!((20.0 * (a.peak() as f64).log10() + 1.0).abs() < 0.01);
    // A loud-peak, quiet-average signal: the ceiling wins and says so.
    let mut s = vec![0.001f32; 48000 * 2 * 6];
    for i in (0..s.len()).step_by(9600) {
        s[i] = 0.9;
    }
    let mut spiky = AudioBuffer::new(48000, 2, s);
    let rep = loudness::normalize(&mut spiky, Preset::Podcast.target()).unwrap();
    assert!(rep.peak_limited);
    assert!(loudness::measure(&spiky).true_peak_db <= -0.95);
}

#[test]
fn fade_curves() {
    for i in 0..=10 {
        let t = i as f32 / 10.0;
        let (a, b) = (fade_in_gain(Curve::EqualPower, t), fade_out_gain(Curve::EqualPower, t));
        assert!((a * a + b * b - 1.0).abs() < 1e-5, "equal power keeps power constant");
        assert!((fade_in_gain(Curve::Linear, t) + fade_out_gain(Curve::Linear, t) - 1.0).abs() < 1e-6, "linear keeps amplitude constant");
    }
    assert!(clip_fade_gain(0, 1000, Some((100, Curve::Linear)), None) < 0.01);
    assert_eq!(clip_fade_gain(500, 1000, Some((100, Curve::Linear)), Some((100, Curve::Linear))), 1.0);
    assert!(clip_fade_gain(999, 1000, None, Some((100, Curve::Linear))) < 0.01);
}

#[test]
fn buffer_ops() {
    let mut a = AudioBuffer::new(48000, 2, vec![1.0, -1.0, 2.0, -2.0, 3.0, -3.0]);
    ops::reverse(&mut a);
    assert_eq!(a.samples, vec![3.0, -3.0, 2.0, -2.0, 1.0, -1.0]);
    ops::silence(&mut a, 1, 2);
    assert_eq!(a.samples, vec![3.0, -3.0, 0.0, 0.0, 1.0, -1.0]);
    let g = ops::peak_normalize(&mut a, -6.0).unwrap();
    assert!((a.peak() - db_to_gain(-6.0)).abs() < 1e-6 && g < 0.0);
    ops::gain(&mut a, -120.0);
    assert_eq!(a.peak(), 0.0);
    let mut b = AudioBuffer::new(48000, 1, vec![1.0; 10]);
    ops::bake_fade(&mut b, Edge::Out, 4, Curve::Linear);
    assert_eq!(&b.samples[..6], &[1.0; 6]);
    assert!(b.samples[9] < 0.2);
}

#[test]
fn constant_power_pan_law() {
    for i in -10..=10 {
        let (l, r) = pan_gains(i as f32 / 10.0);
        assert!((l * l + r * r - 2.0).abs() < 1e-5);
    }
    let (l, r) = pan_gains(0.0);
    assert!((l - 1.0).abs() < 1e-6 && (r - 1.0).abs() < 1e-6, "centre is unity");
    let (l, r) = pan_gains(-1.0);
    assert!(r.abs() < 1e-6 && (l - std::f32::consts::SQRT_2).abs() < 1e-6);
}

/// Three tracks of constant DC so sums are easy to check: 0.1, 0.2, 0.4 (mono assets).
fn dc_project() -> (Project, HashMap<String, Arc<AudioBuffer>>, Vec<String>) {
    let mut p = Project::new("Mix", 48000);
    let mut h = History::new();
    let mut assets = HashMap::new();
    let mut tracks = Vec::new();
    for (i, v) in [0.1f32, 0.2, 0.4].iter().enumerate() {
        let t = h.apply(&mut p, &Edit::AddTrack { name: None, index: None }).unwrap().created[0].clone();
        let id = format!("a{i}");
        let buf = AudioBuffer::new(48000, 1, vec![*v; 10000]);
        h.apply(&mut p, &Edit::AddAsset { id: id.clone(), asset: Asset { file: format!("audio/{id}.wav"), hash: String::new(), rate: 48000, channels: 1, frames: 10000, origin: Origin::default(), unknown: Default::default() } }).unwrap();
        h.apply(&mut p, &Edit::AddClip { track: t.clone(), asset: id.clone(), pos: 1000, src_start: 0, len: Some(5000), name: None }).unwrap();
        assets.insert(id, Arc::new(buf));
        tracks.push(t);
    }
    (p, assets, tracks)
}

fn at(buf: &AudioBuffer, frame: usize) -> (f32, f32) {
    (buf.sample(frame, 0), buf.sample(frame, 1))
}

#[test]
fn mixer_sums_mutes_solos_and_pans() {
    let (mut p, assets, tracks) = dc_project();
    let (mut g, problems) = MixGraph::build(&p, &assets);
    assert!(problems.is_empty());
    assert_eq!(g.length, 6000);
    let (out, m) = render_range(&mut g, 0, 7000);
    assert_eq!(at(&out, 500), (0.0, 0.0), "silence before the clips");
    let (l, r) = at(&out, 3000);
    assert!((l - 0.7).abs() < 1e-6 && (r - 0.7).abs() < 1e-6, "sum of the three tracks, centred at unity");
    assert_eq!(at(&out, 6500), (0.0, 0.0));
    assert!((m.peak[0] - 0.7).abs() < 1e-6 && m.clipped == 0);
    // Mute track 3, solo track 1.
    p.tracks[2].mute = true;
    let (mut g, _) = MixGraph::build(&p, &assets);
    assert!((at(&render_range(&mut g, 0, 7000).0, 3000).0 - 0.3).abs() < 1e-6);
    p.tracks[0].solo = true;
    let (mut g, _) = MixGraph::build(&p, &assets);
    assert!((at(&render_range(&mut g, 0, 7000).0, 3000).0 - 0.1).abs() < 1e-6);
    // Hard-left pan on the soloed track.
    p.tracks[0].pan = -1.0;
    let (mut g, _) = MixGraph::build(&p, &assets);
    let (l, r) = at(&render_range(&mut g, 0, 7000).0, 3000);
    assert!((l - 0.1 * std::f32::consts::SQRT_2).abs() < 1e-6 && r.abs() < 1e-6);
    // Track gain, clip gain, master gain all in dB.
    p.tracks[0].pan = 0.0;
    p.tracks[0].gain_db = -6.0;
    p.clips[0].gain_db = -6.0;
    p.master.gain_db = 6.0;
    let (mut g, _) = MixGraph::build(&p, &assets);
    assert!((at(&render_range(&mut g, 0, 7000).0, 3000).0 - 0.1 * db_to_gain(-6.0)).abs() < 1e-5);
    let _ = tracks;
}

#[test]
fn mixer_applies_fades_and_detects_clipping() {
    let (mut p, assets, _) = dc_project();
    let c = p.clips[2].id.clone();
    p.fades.push(tekwave_core::project::Fade { clip: c.clone(), edge: Edge::In, len: 1000, curve: Curve::Linear });
    p.fades.push(tekwave_core::project::Fade { clip: c, edge: Edge::Out, len: 1000, curve: Curve::EqualPower });
    let (mut g, _) = MixGraph::build(&p, &assets);
    let (out, _) = render_range(&mut g, 0, 7000);
    let expect_mid_fade = 0.3 + 0.4 * ((500.0f32 + 0.5) / 1000.0);
    assert!((at(&out, 1500).0 - expect_mid_fade).abs() < 1e-5);
    assert!((at(&out, 5999).0 - 0.3).abs() < 0.01, "fade-out reaches almost zero at the clip end");
    p.master.gain_db = 6.0;
    let (mut g, _) = MixGraph::build(&p, &assets);
    let (_, m) = render_range(&mut g, 0, 7000);
    assert!(m.clipped > 0, "0.7 * 2 is past full scale");
}

#[test]
fn offline_render_is_deterministic_and_block_size_independent() {
    let (mut p, mut assets, _) = dc_project();
    // Make it interesting: a sine asset and an EQ on master and a track.
    assets.insert("a0".into(), Arc::new(sine(48000, 1, 220.0, 0.3, 10000)));
    use tekwave_core::fx::{Builtin, Insert, Limiter};
    p.master.inserts.push(Insert::new("fx1".into(), &Builtin::ParamEq(Eq3 { low_gain_db: 3.0, high_gain_db: -3.0, ..Eq3::default() }.to_param_eq())));
    p.master.inserts.push(Insert::new("fx3".into(), &Builtin::Limiter(Limiter { input_gain_db: 6.0, ..Limiter::default() })));
    p.tracks[0].inserts.push(Insert::new("fx2".into(), &Builtin::ParamEq(Eq3 { mid_gain_db: 6.0, ..Eq3::default() }.to_param_eq())));
    let (mut g, _) = MixGraph::build(&p, &assets);
    let (a, _) = render_range(&mut g, 0, 7000);
    let (b, _) = render_range(&mut g, 0, 7000);
    assert_eq!(a, b, "null test: rendering twice gives identical samples");
    // Live playback renders in small blocks; the result must be the same.
    let (mut g2, _) = MixGraph::build(&p, &assets);
    let mut live = vec![0.0f32; 7000 * 2];
    let mut pos = 0usize;
    for (i, n) in [256usize, 441, 1, 4096, 5000].iter().cycle().enumerate() {
        if pos >= 7000 || i > 100 {
            break;
        }
        let n = (*n).min(7000 - pos);
        g2.render(pos as u64, &mut live[pos * 2..(pos + n) * 2]);
        pos += n;
    }
    assert_eq!(live, a.samples);
}

#[test]
fn linear_resampler_is_exact_and_keeps_pitch() {
    let mut r = LinearResampler::new(48000, 44100);
    let src = sine(48000, 2, 1000.0, 0.5, 48000 * 2);
    let mut consumed = 0usize;
    let mut out_all = Vec::new();
    for _ in 0..80 {
        let n_out = 1024;
        let need = r.input_needed(n_out);
        let input = &src.samples[consumed * 2..(consumed + need) * 2];
        let mut out = vec![0.0f32; n_out * 2];
        r.process(input, &mut out);
        consumed += need;
        out_all.extend_from_slice(&out);
    }
    // 80 * 1024 output frames at 44.1k take 80 * 1024 * 48000 / 44100 input frames.
    assert_eq!(consumed, (80u64 * 1024 * 48000 / 44100) as usize);
    // Count zero crossings in a second of output: about 2000 for a 1 kHz tone.
    let left: Vec<f32> = out_all.as_chunks::<2>().0.iter().map(|f| f[0]).skip(100).take(44100).collect();
    let zc = left.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count();
    assert!((1995..=2005).contains(&zc), "zero crossings {zc}");
    assert!(LinearResampler::new(48000, 48000).is_passthrough());
}

#[test]
fn rms_level_and_rms_normalize() {
    use tekwave_dsp::loudness::{gain_for, measure, normalize, rms_db, Target};
    // A sine of amplitude A has RMS A / sqrt(2): 0.5 -> -9.03 dB.
    let a = tekwave_core::audio::sine(48000, 2, 997.0, 0.5, 48000);
    let want = 20.0 * (0.5f64 / 2f64.sqrt()).log10();
    assert!((rms_db(&a) - want).abs() < 0.01, "{}", rms_db(&a));
    assert!((measure(&a).rms_db - want).abs() < 0.01);
    let mut b = a.clone();
    let r = normalize(&mut b, Target::Rms { db: -20.0, ceiling_db: Some(-3.0) }).unwrap();
    assert!(!r.peak_limited);
    assert!((rms_db(&b) + 20.0).abs() < 0.01, "{}", rms_db(&b));
    // Asking for -5 dB RMS would put the peak at +4 dB: the -3 dBTP ceiling holds it back.
    let m = measure(&a);
    let (g, limited) = gain_for(&m, Target::Rms { db: -5.0, ceiling_db: Some(-3.0) }).unwrap();
    assert!(limited && (m.true_peak_db + g + 3.0).abs() < 1e-9);
    assert_eq!(rms_db(&tekwave_core::audio::AudioBuffer::new(48000, 1, vec![0.0; 100])), -120.0);
    assert!(gain_for(&measure(&tekwave_core::audio::AudioBuffer::new(48000, 1, vec![0.0; 4800])), Target::Rms { db: -20.0, ceiling_db: None }).is_none());
}
