#![allow(dead_code)]
use std::collections::HashMap;
use std::sync::Arc;

use tekwave_core::audio::AudioBuffer;
use tekwave_core::edit::Edit;
use tekwave_core::history::History;
use tekwave_core::project::{Asset, Origin, Project};
use tekwave_core::fx::{BandType, Builtin, Compressor, EqBand, Gate, GraphicEq, GraphicMode, Limiter, ParamEq};
use tekwave_dsp::mixer::MixGraph;

/// One track, one clip of constant 0.25 from frame 1000 to 11000.
pub fn graph(rate: u32) -> MixGraph {
    let mut p = Project::new("E", rate);
    let mut h = History::new();
    let t = h.apply(&mut p, &Edit::AddTrack { name: None, index: None }).unwrap().created[0].clone();
    h.apply(&mut p, &Edit::AddAsset { id: "a".into(), asset: Asset { file: "audio/a.wav".into(), hash: String::new(), rate, channels: 1, frames: 10000, origin: Origin::default(), unknown: Default::default() } }).unwrap();
    h.apply(&mut p, &Edit::AddClip { track: t, asset: "a".into(), pos: 1000, src_start: 0, len: None, name: None }).unwrap();
    let mut assets = HashMap::new();
    assets.insert("a".to_string(), Arc::new(AudioBuffer::new(rate, 1, vec![0.25; 10000])));
    MixGraph::build(&p, &assets).0
}


/// Every built-in processor on the track and the master, all doing real work: a parametric EQ
/// with every band type, a 31-band graphic EQ, and a true-peak limiter driven 12 dB into the
/// ceiling (the track limiter also exercises latency compensation).
pub fn graph_with_fx(rate: u32) -> MixGraph {
    let mut p = Project::new("E", rate);
    let mut h = History::new();
    let t = h.apply(&mut p, &Edit::AddTrack { name: None, index: None }).unwrap().created[0].clone();
    let t2 = h.apply(&mut p, &Edit::AddTrack { name: None, index: None }).unwrap().created[0].clone();
    h.apply(&mut p, &Edit::AddAsset { id: "a".into(), asset: Asset { file: "audio/a.wav".into(), hash: String::new(), rate, channels: 1, frames: 10000, origin: Origin::default(), unknown: Default::default() } }).unwrap();
    h.apply(&mut p, &Edit::AddClip { track: t.clone(), asset: "a".into(), pos: 1000, src_start: 0, len: None, name: None }).unwrap();
    h.apply(&mut p, &Edit::AddClip { track: t2.clone(), asset: "a".into(), pos: 0, src_start: 0, len: None, name: None }).unwrap();
    let b = |kind, freq, gain_db| EqBand { kind, freq, gain_db, q: 2.0, order: 8, ..EqBand::default() };
    let peq = ParamEq {
        bands: vec![
            b(BandType::Highpass, 40.0, 0.0),
            b(BandType::LowShelf, 120.0, 3.0),
            b(BandType::Peaking, 1000.0, -6.0),
            b(BandType::Notch, 3000.0, 0.0),
            b(BandType::HighShelf, 8000.0, 2.0),
            b(BandType::Lowpass, 18000.0, 0.0),
            b(BandType::Bandpass, 500.0, 0.0),
            EqBand { kind: BandType::TimeConstant, poles_us: vec![3180.0, 75.0], zeros_us: vec![318.0], ref_hz: 1000.0, ..EqBand::default() },
        ],
        output_gain_db: 1.0,
    };
    let geq = GraphicEq { mode: GraphicMode::ThirdOctave31, gains_db: (0..31).map(|i| (i % 7) as f64 - 3.0).collect(), range_db: 12.0, output_gain_db: 0.0 };
    let lim = Limiter { input_gain_db: 12.0, ..Limiter::default() };
    let add = |h: &mut History, p: &mut Project, target: &str, fx: Builtin| {
        h.apply(p, &Edit::AddInsert { target: target.into(), kind: fx.kind().into(), params: Some(fx.to_params()), index: None, preset_ref: None }).unwrap();
    };
    add(&mut h, &mut p, &t, Builtin::ParamEq(peq.clone()));
    add(&mut h, &mut p, &t, Builtin::GraphicEq(geq.clone()));
    add(&mut h, &mut p, &t, Builtin::Gate(Gate { threshold_db: -20.0, close_db: -26.0, ..Gate::default() }));
    add(&mut h, &mut p, &t, Builtin::Compressor(Compressor { threshold_db: -30.0, lookahead_ms: 2.0, rms_ms: 10.0, mix: 0.7, auto_makeup: true, sc_hpf_hz: 120.0, sidechain: Some(t2.clone()), ..Compressor::default() }));
    add(&mut h, &mut p, &t, Builtin::Limiter(lim.clone()));
    add(&mut h, &mut p, &t2, Builtin::ParamEq(peq.clone()));
    add(&mut h, &mut p, "master", Builtin::ParamEq(peq));
    add(&mut h, &mut p, "master", Builtin::GraphicEq(GraphicEq { mode: GraphicMode::Octave10, ..geq }));
    add(&mut h, &mut p, "master", Builtin::Gate(Gate { ratio: 2.0, ..Gate::default() }));
    add(&mut h, &mut p, "master", Builtin::Compressor(Compressor { sc_hpf_hz: 80.0, ..Compressor::default() }));
    add(&mut h, &mut p, "master", Builtin::Limiter(lim));
    let mut assets = HashMap::new();
    assets.insert("a".to_string(), Arc::new(AudioBuffer::new(rate, 1, (0..10000).map(|i| (i as f32 * 0.07).sin()).collect())));
    let (g, problems) = MixGraph::build(&p, &assets);
    assert!(problems.is_empty(), "{problems:?}");
    assert!(g.latency > 0, "the limiters add latency");
    g
}

/// One track, one clip: a 997 Hz sine at amplitude 0.1 (mono) for 5 s from frame 0.
pub fn sine_graph(rate: u32) -> MixGraph {
    let mut p = Project::new("S", rate);
    let mut h = History::new();
    let t = h.apply(&mut p, &Edit::AddTrack { name: None, index: None }).unwrap().created[0].clone();
    let n = 5 * rate as u64;
    h.apply(&mut p, &Edit::AddAsset { id: "s".into(), asset: Asset { file: "audio/s.wav".into(), hash: String::new(), rate, channels: 1, frames: n, origin: Origin::default(), unknown: Default::default() } }).unwrap();
    h.apply(&mut p, &Edit::AddClip { track: t, asset: "s".into(), pos: 0, src_start: 0, len: None, name: None }).unwrap();
    let mut assets = HashMap::new();
    let x: Vec<f32> = (0..n).map(|i| 0.1 * (std::f64::consts::TAU * 997.0 * i as f64 / rate as f64).sin() as f32).collect();
    assets.insert("s".to_string(), Arc::new(AudioBuffer::new(rate, 1, x)));
    MixGraph::build(&p, &assets).0
}
