#![allow(dead_code)]
use std::collections::HashMap;
use std::sync::Arc;

use tekwave_core::audio::AudioBuffer;
use tekwave_core::edit::Edit;
use tekwave_core::history::History;
use tekwave_core::project::{Asset, Origin, Project};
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

