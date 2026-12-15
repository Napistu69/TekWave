//! A small synthetic multitrack project: a voice-like track with EQ, a stereo music bed with
//! fades, and a beeping tone track panned right, plus markers. No recordings or downloads.
use std::path::Path;

use tekwave_core::audio::AudioBuffer;
use tekwave_core::edit::Edit;
use tekwave_core::history::History;
use tekwave_core::project::{Curve, Edge, Eq3, Origin, Project};
use tekwave_core::store;

use crate::session::ScratchDir;

const TAU: f64 = std::f64::consts::TAU;

/// A buzzy 140 Hz "voice" in syllable-sized bursts.
pub fn voice(rate: u32, secs: f64) -> AudioBuffer {
    let n = (rate as f64 * secs) as usize;
    let s = (0..n)
        .map(|i| {
            let t = i as f64 / rate as f64;
            let syl = (t * 3.3).fract();
            let env = if syl < 0.7 { (syl / 0.7 * std::f64::consts::PI).sin() } else { 0.0 };
            let f0 = 140.0 + 15.0 * (t * 0.7 * TAU).sin();
            let ph = f0 * t * TAU;
            let v = (ph.sin() + 0.5 * (2.0 * ph).sin() + 0.35 * (3.0 * ph).sin() + 0.2 * (7.0 * ph).sin() + 0.15 * (16.0 * ph).sin()) / 2.2;
            (0.5 * env * v) as f32
        })
        .collect();
    AudioBuffer::new(rate, 1, s)
}

/// A soft stereo A-minor chord, slightly detuned between left and right.
pub fn music_bed(rate: u32, secs: f64) -> AudioBuffer {
    let n = (rate as f64 * secs) as usize;
    let mut s = Vec::with_capacity(n * 2);
    for i in 0..n {
        let t = i as f64 / rate as f64;
        let chord = |d: f64| [220.0, 261.63, 329.63].iter().map(|f| ((f + d) * t * TAU).sin()).sum::<f64>() / 3.0;
        s.push((0.18 * chord(0.0)) as f32);
        s.push((0.18 * chord(0.6)) as f32);
    }
    AudioBuffer::new(rate, 2, s)
}

/// 1 kHz beeps, 0.1 s long, every 2 s.
pub fn beeps(rate: u32, secs: f64) -> AudioBuffer {
    let n = (rate as f64 * secs) as usize;
    let s = (0..n)
        .map(|i| {
            let t = i as f64 / rate as f64;
            if t % 2.0 < 0.1 { (0.3 * (1000.0 * t * TAU).sin()) as f32 } else { 0.0 }
        })
        .collect();
    AudioBuffer::new(rate, 1, s)
}

/// Build the demo into dir (a project folder). Returns the project.
pub fn build_into(dir: &Path, rate: u32) -> Result<Project, String> {
    let mut p = Project::new("TekWave demo", rate);
    let mut h = History::new();
    let ap = |h: &mut History, p: &mut Project, e: Edit| h.apply(p, &e).map_err(|e| e.to_string());
    let parts = [("Voice", voice(rate, 8.0), 0.5f64), ("Music bed", music_bed(rate, 10.0), 0.0), ("Tones", beeps(rate, 9.0), 1.0)];
    for (i, (name, audio, start)) in parts.into_iter().enumerate() {
        let t = ap(&mut h, &mut p, Edit::AddTrack { name: Some(name.into()), index: None })?.created[0].clone();
        let asset = tekwave_io::import::write_asset(dir, &audio, Origin { kind: "import".into(), name: format!("{}.wav", name.to_lowercase().replace(' ', "-")) })?;
        let id = format!("a{}", i + 1);
        ap(&mut h, &mut p, Edit::AddAsset { id: id.clone(), asset })?;
        let c = ap(&mut h, &mut p, Edit::AddClip { track: t.clone(), asset: id, pos: (start * rate as f64) as u64, src_start: 0, len: None, name: Some(name.into()) })?.created[0].clone();
        match name {
            "Voice" => {
                let eq = Eq3 { low_gain_db: -6.0, mid_freq: 3000.0, mid_gain_db: 3.0, ..Eq3::default() }.to_param_eq();
                ap(&mut h, &mut p, Edit::AddInsert { target: t.clone(), kind: tekwave_core::fx::PARAM_EQ.into(), params: Some(tekwave_core::fx::Builtin::ParamEq(eq).to_params()), index: None, preset_ref: None })?;
            }
            "Music bed" => {
                ap(&mut h, &mut p, Edit::SetTrack { track: t.clone(), name: None, gain_db: Some(-4.0), pan: None, mute: None, solo: None, arm: None, color: None, view: None })?;
                ap(&mut h, &mut p, Edit::SetFade { clip: c.clone(), edge: Edge::In, len: rate as u64, curve: Curve::EqualPower })?;
                ap(&mut h, &mut p, Edit::SetFade { clip: c, edge: Edge::Out, len: 2 * rate as u64, curve: Curve::EqualPower })?;
            }
            _ => {
                ap(&mut h, &mut p, Edit::SetTrack { track: t.clone(), name: None, gain_db: Some(-8.0), pan: Some(0.5), mute: None, solo: None, arm: None, color: None, view: None })?;
            }
        }
    }
    ap(&mut h, &mut p, Edit::AddMarker { pos: 0, text: "Intro".into() })?;
    ap(&mut h, &mut p, Edit::AddMarker { pos: 4 * rate as u64, text: "Main".into() })?;
    ap(&mut h, &mut p, Edit::SetMasterGain { gain_db: -1.0 })?;
    Ok(p)
}

/// Create the demo at dest: a .tekwave folder, or a .tekwave.zip file.
pub fn create(dest: &Path, rate: u32) -> Result<Project, String> {
    if store::is_zip(dest) {
        let scratch = ScratchDir::new("demo").map_err(|e| e.to_string())?;
        let p = build_into(&scratch.0, rate)?;
        store::save_zip(&p, &scratch.0, dest).map_err(|e| e.to_string())?;
        Ok(p)
    } else {
        if dest.join(store::PROJECT_FILE).exists() {
            return Err(format!("{} already holds a project; choose a new folder.", dest.display()));
        }
        std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
        let p = build_into(dest, rate)?;
        store::save_folder(&p, dest, dest).map_err(|e| e.to_string())?;
        Ok(p)
    }
}
