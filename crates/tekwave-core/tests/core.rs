use std::collections::BTreeMap;
use std::fs;

use tekwave_core::audio::{sine, AudioBuffer};
use tekwave_core::edit::Edit;
use tekwave_core::history::History;
use tekwave_core::peaks::Peaks;
use tekwave_core::fx::{Builtin, Insert, PARAM_EQ};
use tekwave_core::project::{Asset, Curve, Edge, Eq3, Origin, Project, MASTER};
use tekwave_core::settings::Settings;
use tekwave_core::spectrogram::{row_freq, tile, SpecOptions};
use tekwave_core::store;

fn asset(frames: u64) -> Asset {
    Asset { file: "audio/a1.wav".into(), hash: String::new(), rate: 48000, channels: 2, frames, origin: Origin { kind: "import".into(), name: "voice.wav".into() }, unknown: Default::default() }
}

/// A project with two tracks; track 1 has clips c at 0..1000 and 2000..3000 (asset of 10000 frames).
fn base() -> (Project, History, String, String) {
    let mut p = Project::new("Test", 48000);
    let mut h = History::new();
    let t1 = h.apply(&mut p, &Edit::AddTrack { name: Some("Host".into()), index: None }).unwrap().created[0].clone();
    let _t2 = h.apply(&mut p, &Edit::AddTrack { name: None, index: None }).unwrap().created[0].clone();
    h.apply(&mut p, &Edit::AddAsset { id: "a1".into(), asset: asset(10000) }).unwrap();
    h.apply(&mut p, &Edit::AddClip { track: t1.clone(), asset: "a1".into(), pos: 0, src_start: 0, len: Some(1000), name: None }).unwrap();
    h.apply(&mut p, &Edit::AddClip { track: t1.clone(), asset: "a1".into(), pos: 2000, src_start: 5000, len: Some(1000), name: None }).unwrap();
    let c1 = p.clips[0].id.clone();
    (p, h, t1, c1)
}

#[test]
fn project_json_roundtrip_keeps_unknown_fields_and_integer_positions() {
    let (mut p, _, _, _) = base();
    p.unknown.insert("future_feature".into(), serde_json::json!({"x": 1}));
    p.tracks[0].unknown.insert("lane_height".into(), serde_json::json!(88));
    p.tracks[0].inserts.push(Insert::new("fx1".into(), &Builtin::ParamEq(Eq3::default().to_param_eq())));
    let text = p.to_json().unwrap();
    for key in ["\"version\": 2", "\"inserts\"", "builtin:param_eq", "\"name\": \"Test\"", "\"sample_rate\": 48000", "\"tracks\"", "\"clips\"", "\"fades\"", "\"markers\"", "\"master\"", "\"future_feature\"", "\"lane_height\": 88", "\"pos\": 2000"] {
        assert!(text.contains(key), "missing {key} in\n{text}");
    }
    let back = Project::from_json(&text).unwrap();
    assert_eq!(back, p);
}

#[test]
fn validation_rejects_bad_references_and_paths() {
    let (p, ..) = base();
    let mut bad = p.clone();
    bad.clips[0].track = "nope".into();
    assert!(bad.validate().is_err());
    let mut bad = p.clone();
    bad.clips[0].len = 20000;
    assert!(bad.validate().is_err());
    let mut bad = p.clone();
    bad.assets.get_mut("a1").unwrap().file = "../../etc/passwd".into();
    assert!(bad.validate().is_err());
    let mut bad = p.clone();
    bad.version = 99;
    assert!(bad.validate().unwrap_err().to_string().contains("newer TekWave"));
    assert!(Project::from_json("{\"format\":\"other\",\"version\":1,\"name\":\"x\",\"sample_rate\":48000}").is_err());
}

#[test]
fn split_trim_and_fades() {
    let (mut p, mut h, _, c1) = base();
    h.apply(&mut p, &Edit::SetFade { clip: c1.clone(), edge: Edge::Out, len: 100, curve: Curve::Linear }).unwrap();
    let o = h.apply(&mut p, &Edit::Split { clips: vec![c1.clone()], at: 400 }).unwrap();
    let right = o.select[0].clone();
    let l = p.clip(&c1).unwrap();
    let r = p.clip(&right).unwrap();
    assert_eq!((l.pos, l.src_start, l.len), (0, 0, 400));
    assert_eq!((r.pos, r.src_start, r.len), (400, 400, 600));
    assert!(p.fade(&c1, Edge::Out).is_none(), "fade-out moved to the right half");
    assert_eq!(p.fade(&right, Edge::Out).unwrap().len, 100);
    // Trim the right half's left edge in, then all the way back out: the audio is still there.
    h.apply(&mut p, &Edit::TrimClip { clip: right.clone(), edge: Edge::In, to: 500 }).unwrap();
    assert_eq!(p.clip(&right).map(|c| (c.pos, c.src_start, c.len)), Some((500, 500, 500)));
    h.apply(&mut p, &Edit::TrimClip { clip: right.clone(), edge: Edge::In, to: 0 }).unwrap();
    assert_eq!(p.clip(&right).map(|c| (c.pos, c.src_start, c.len)), Some((0, 0, 1000)), "left edge stops at the start of the audio");
    h.apply(&mut p, &Edit::TrimClip { clip: right.clone(), edge: Edge::Out, to: 999_999 }).unwrap();
    assert_eq!(p.clip(&right).unwrap().len, 10000, "right edge stops at the end of the audio");
    h.apply(&mut p, &Edit::TrimClip { clip: right.clone(), edge: Edge::Out, to: 50 }).unwrap();
    assert_eq!(p.clip(&right).unwrap().len, 50);
    assert_eq!(p.fade(&right, Edge::Out).unwrap().len, 50, "fade shortened with its clip");
    assert!(h.apply(&mut p, &Edit::Split { clips: vec![], at: 1_000_000 }).is_err());
}

#[test]
fn ripple_delete_closes_the_gap_on_that_track_only() {
    let (mut p, mut h, t1, c1) = base();
    let t2 = p.tracks[1].id.clone();
    h.apply(&mut p, &Edit::AddClip { track: t2.clone(), asset: "a1".into(), pos: 2500, src_start: 0, len: Some(100), name: None }).unwrap();
    let other = p.clips.iter().find(|c| c.track == t2).unwrap().id.clone();
    let second = p.clips.iter().find(|c| c.track == t1 && c.pos == 2000).unwrap().id.clone();
    h.apply(&mut p, &Edit::DeleteClips { clips: vec![c1.clone()], ripple: true }).unwrap();
    assert!(p.clip(&c1).is_none());
    assert_eq!(p.clip(&second).unwrap().pos, 1000, "slid left by the deleted clip's length");
    assert_eq!(p.clip(&other).unwrap().pos, 2500, "other tracks untouched");
    h.undo(&mut p);
    h.apply(&mut p, &Edit::DeleteClips { clips: vec![c1.clone()], ripple: false }).unwrap();
    assert_eq!(p.clip(&second).unwrap().pos, 2000, "plain delete leaves the gap");
}

#[test]
fn move_duplicate_gain_markers_tracks_and_eq() {
    let (mut p, mut h, t1, c1) = base();
    let t2 = p.tracks[1].id.clone();
    let both: Vec<String> = p.clips.iter().map(|c| c.id.clone()).collect();
    h.apply(&mut p, &Edit::MoveClips { clips: both.clone(), delta: -5000, track_offset: 0 }).unwrap();
    assert_eq!(p.clip(&c1).unwrap().pos, 0, "group clamps at zero, keeping spacing");
    assert_eq!(p.clip(&both[1]).unwrap().pos, 2000);
    h.apply(&mut p, &Edit::MoveClips { clips: vec![c1.clone()], delta: 10, track_offset: 5 }).unwrap();
    assert_eq!(p.clip(&c1).unwrap().track, t2, "track offset clamps to the last track");
    let o = h.apply(&mut p, &Edit::DuplicateClips { clips: vec![both[1].clone()] }).unwrap();
    assert_eq!(p.clip(&o.select[0]).unwrap().pos, 3000);
    h.apply(&mut p, &Edit::SetClipGain { clips: both.clone(), gain_db: 99.0 }).unwrap();
    assert_eq!(p.clip(&c1).unwrap().gain_db, 24.0);
    h.apply(&mut p, &Edit::AddMarker { pos: 500, text: String::new() }).unwrap();
    h.apply(&mut p, &Edit::AddMarker { pos: 100, text: "Intro".into() }).unwrap();
    assert_eq!(p.markers[0].text, "Intro", "markers kept in time order");
    h.apply(&mut p, &Edit::SetTrack { track: t1.clone(), name: None, gain_db: Some(-6.0), pan: Some(3.0), mute: Some(true), solo: None, arm: Some(true), color: Some("#00ff7f".into()), view: None }).unwrap();
    let t = p.track(&t1).unwrap();
    assert_eq!((t.gain_db, t.pan, t.mute, t.arm, t.color.as_str()), (-6.0, 1.0, true, true, "#00FF7F"));
    let params = serde_json::to_value(Eq3 { low_gain_db: 50.0, ..Eq3::default() }.to_param_eq()).unwrap();
    let mut wild = params.clone();
    wild["bands"][0]["gain_db"] = serde_json::json!(50.0);
    let fx = h.apply(&mut p, &Edit::AddInsert { target: MASTER.into(), kind: PARAM_EQ.into(), params: Some(wild), index: None, preset_ref: None }).unwrap().created[0].clone();
    let Some(Builtin::ParamEq(eq)) = p.master.inserts[0].builtin() else { panic!("not an EQ") };
    assert_eq!((p.master.inserts[0].id.as_str(), eq.bands[0].gain_db), (fx.as_str(), 24.0), "settings are clamped");
    h.apply(&mut p, &Edit::MoveTrack { track: t2.clone(), to: 0 }).unwrap();
    assert_eq!(p.tracks[0].id, t2);
    h.apply(&mut p, &Edit::RemoveTrack { track: t2.clone() }).unwrap();
    assert!(p.clips.iter().all(|c| c.track != t2));
    p.validate().unwrap();
}

#[test]
fn undo_redo_is_exact_and_tracks_dirty_state() {
    let (mut p, mut h, _, c1) = base();
    h.mark_saved();
    assert!(!h.state().dirty);
    let snapshot = p.clone();
    h.apply(&mut p, &Edit::Split { clips: vec![c1.clone()], at: 300 }).unwrap();
    h.apply(&mut p, &Edit::DeleteClips { clips: vec![c1.clone()], ripple: true }).unwrap();
    assert!(h.state().dirty);
    assert_eq!(h.state().undo_label.as_deref(), Some("Ripple delete"));
    let after = p.clone();
    assert_eq!(h.undo(&mut p).as_deref(), Some("Ripple delete"));
    assert_eq!(h.undo(&mut p).as_deref(), Some("Split"));
    assert_eq!(p, snapshot);
    assert!(!h.state().dirty, "back at the saved state");
    h.redo(&mut p);
    h.redo(&mut p);
    assert_eq!(p, after);
    assert!(h.redo(&mut p).is_none());
    // A failed edit changes nothing and adds no step.
    let steps = h.state().steps;
    assert!(h.apply(&mut p, &Edit::DeleteClips { clips: vec!["missing".into()], ripple: false }).is_err());
    assert_eq!(p, after);
    assert_eq!(h.state().steps, steps);
    // A batch is one undo step.
    let ids: Vec<String> = p.clips.iter().map(|c| c.id.clone()).collect();
    h.apply(&mut p, &Edit::Batch { label: "Fade both".into(), edits: ids.iter().map(|id| Edit::SetFade { clip: id.clone(), edge: Edge::In, len: 10, curve: Curve::EqualPower }).collect() }).unwrap();
    assert_eq!(h.undo(&mut p).as_deref(), Some("Fade both"));
    assert_eq!(p, after);
}

#[test]
fn edits_parse_from_window_json() {
    let e: Edit = serde_json::from_str("{\"op\":\"delete_clips\",\"clips\":[\"c1\"],\"ripple\":true}").unwrap();
    assert_eq!(e, Edit::DeleteClips { clips: vec!["c1".into()], ripple: true });
    let e: Edit = serde_json::from_str("{\"op\":\"set_fade\",\"clip\":\"c1\",\"edge\":\"in\",\"len\":480,\"curve\":\"linear\"}").unwrap();
    assert!(matches!(e, Edit::SetFade { len: 480, curve: Curve::Linear, .. }));
}

fn noise(frames: usize, ch: u16) -> AudioBuffer {
    let mut x: u32 = 12345;
    let s = (0..frames * ch as usize)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x as f32 / u32::MAX as f32) * 2.0 - 1.0
        })
        .collect();
    AudioBuffer::new(48000, ch, s)
}

#[test]
fn peak_pyramid_matches_brute_force() {
    let a = noise(100_000, 2);
    let pk = Peaks::build(&a);
    assert!(pk.channels[0].len() >= 6, "several zoom levels");
    for (cols, start, end) in [(100usize, 0usize, 102_400usize), (1000, 1024, 1024 + 64 * 1000), (37, 5, 99_000), (2000, 0, 1000)] {
        let got = pk.query(&a, 1, start, end, cols);
        assert_eq!(got.len(), cols);
        let end = end.min(a.frames());
        let per = (end - start) as f64 / cols as f64;
        for (i, col) in got.iter().enumerate() {
            let s = start + (i as f64 * per).floor() as usize;
            let e = (start + ((i + 1) as f64 * per).ceil() as usize).min(end).max(s + 1);
            let seg: Vec<f32> = (s..e).map(|f| a.sample(f, 1)).collect();
            let mn = seg.iter().cloned().fold(f32::INFINITY, f32::min);
            let mx = seg.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
            // Pyramid columns cover whole buckets, so they can only widen, never miss a peak.
            assert!(col.min <= mn + 1e-6 && col.max >= mx - 1e-6, "column {i} misses a peak");
            if per <= 16.0 {
                assert_eq!((col.min, col.max), (mn, mx), "raw samples when zoomed in");
            }
        }
    }
    // Bucket-aligned columns are exact.
    let got = pk.query(&a, 0, 0, 64 * 100, 100);
    for (i, col) in got.iter().enumerate() {
        let seg: Vec<f32> = (i * 64..(i + 1) * 64).map(|f| a.sample(f, 0)).collect();
        assert_eq!(col.max, seg.iter().cloned().fold(f32::NEG_INFINITY, f32::max));
        let rms = (seg.iter().map(|v| v * v).sum::<f32>() / 64.0).sqrt();
        assert!((col.rms - rms).abs() < 1e-4);
    }
}

#[test]
fn spectrogram_puts_a_tone_on_the_right_row() {
    for (freq, log) in [(1000.0f32, true), (5000.0, false), (200.0, true)] {
        let a = sine(48000, 1, freq, 0.5, 48000);
        let opts = SpecOptions { fft_size: 4096, rows: 200, log_scale: log, floor_db: -96.0 };
        let t = tile(&a, 0, 48000, 20, opts);
        assert_eq!(t.data.len(), 200 * 20);
        let col = 10;
        let (best, _) = (0..t.rows).map(|r| (r, t.data[r * t.columns + col])).max_by_key(|x| x.1).unwrap();
        let f = row_freq(best, t.rows, 48000, log);
        let ratio = f / freq;
        assert!((0.85..1.18).contains(&ratio), "tone {freq} Hz landed at {f} Hz");
        // -6 dBFS sine reads about 90/96 of full brightness.
        let v = t.data[best * t.columns + col] as f32 / 255.0;
        assert!((v - 90.0 / 96.0).abs() < 0.04, "level {v}");
    }
    let silent = AudioBuffer::silent(48000, 2, 4800);
    assert!(tile(&silent, 0, 4800, 4, SpecOptions::default()).data.iter().all(|&v| v == 0));
}

fn write_assets(dir: &std::path::Path, p: &Project) {
    for a in p.assets.values() {
        let f = dir.join(&a.file);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(f, b"RIFF-not-really-audio").unwrap();
    }
}

#[test]
fn folder_and_zip_save_load_roundtrip_atomically() {
    let tmp = tempfile::tempdir().unwrap();
    let (p, ..) = base();
    let work = tmp.path().join("work");
    write_assets(&work, &p);
    // Folder save to a new place copies the audio.
    let dest = tmp.path().join("Show.tekwave");
    store::save_folder(&p, &work, &dest).unwrap();
    assert!(dest.join("audio/a1.wav").is_file());
    let (back, dir) = store::open(&dest, &tmp.path().join("unused")).unwrap();
    assert_eq!(back, p);
    assert_eq!(dir, dest);
    // No temp files are left behind.
    let leftovers: Vec<_> = fs::read_dir(&dest).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains(".tmp-")).collect();
    assert!(leftovers.is_empty());
    // Re-saving in place overwrites project.json safely.
    let mut p2 = p.clone();
    p2.name = "Renamed".into();
    store::save_folder(&p2, &dest, &dest).unwrap();
    assert_eq!(store::read_project_dir(&dest).unwrap().name, "Renamed");
    // Zip: stored, opens without TekWave (plain entries), and round-trips.
    let zp = tmp.path().join("Show.tekwave.zip");
    store::save_zip(&p2, &dest, &zp).unwrap();
    assert_eq!(store::read_zip_project(&zp).unwrap(), p2);
    let mut z = zip::ZipArchive::new(fs::File::open(&zp).unwrap()).unwrap();
    let names: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().unwrap().to_string()).collect();
    assert_eq!(names, vec!["project.json".to_string(), "audio/a1.wav".to_string()]);
    assert_eq!(z.by_index(1).unwrap().compression(), zip::CompressionMethod::Stored);
    drop(z);
    let un = tmp.path().join("unpacked");
    let (back, dir) = store::open(&zp, &un).unwrap();
    assert_eq!(back, p2);
    assert_eq!(fs::read(dir.join("audio/a1.wav")).unwrap(), b"RIFF-not-really-audio");
    // A zip save that fails (missing audio) leaves the old zip untouched.
    let before = fs::read(&zp).unwrap();
    assert!(store::save_zip(&p2, &tmp.path().join("empty"), &zp).is_err());
    assert_eq!(fs::read(&zp).unwrap(), before);
    assert!(fs::read_dir(tmp.path()).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().contains(".tmp-")));
}

#[test]
fn zip_with_escaping_path_is_refused() {
    use std::io::Write;
    let tmp = tempfile::tempdir().unwrap();
    let zp = tmp.path().join("evil.zip");
    let mut z = zip::ZipWriter::new(fs::File::create(&zp).unwrap());
    let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    z.start_file("../escape.txt", o).unwrap();
    z.write_all(b"x").unwrap();
    z.finish().unwrap();
    assert!(store::extract_zip(&zp, &tmp.path().join("out")).is_err());
    assert!(!tmp.path().join("escape.txt").exists());
}

#[test]
fn orphan_takes_are_found() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut p, ..) = base();
    fs::create_dir_all(tmp.path().join("recordings")).unwrap();
    fs::write(tmp.path().join("recordings/take-1.wav"), b"x").unwrap();
    fs::write(tmp.path().join("recordings/take-2.wav"), b"x").unwrap();
    p.assets.insert("a2".into(), Asset { file: "recordings/take-1.wav".into(), ..asset(10) });
    let o = store::orphan_takes(&p, tmp.path());
    assert_eq!(o.len(), 1);
    assert!(o[0].ends_with("take-2.wav"));
}

#[test]
fn settings_defaults_and_repair() {
    let d = Settings::default();
    assert_eq!(d.theme, "ember");
    assert!(!d.update_check, "update check is off by default");
    let mut s = Settings { theme: "TekTribe Ember".into(), font_size: 99, default_sample_rate: 12345, font_family: "Comic".into(), ..d.clone() };
    s.custom.accent = Some("#ABCDEF".into());
    s.custom.text = Some("red".into());
    let n = s.normalized();
    assert_eq!((n.theme.as_str(), n.font_size, n.default_sample_rate, n.font_family.as_str()), ("ember", 24, 48000, "Segoe UI"));
    assert_eq!(n.custom.accent.as_deref(), Some("#abcdef"));
    assert_eq!(n.custom.text, None);
    let tmp = tempfile::tempdir().unwrap();
    let f = tmp.path().join("settings.json");
    let j = Settings { theme: "jungle".into(), ..Settings::default() };
    j.save(&f).unwrap();
    assert_eq!(Settings::load(&f), j);
    fs::write(&f, "not json").unwrap();
    assert_eq!(Settings::load(&f), Settings::default());
}

#[test]
fn hashes_are_stable() {
    let tmp = tempfile::tempdir().unwrap();
    let f = tmp.path().join("x.bin");
    fs::write(&f, b"abc").unwrap();
    assert_eq!(store::hash_file(&f).unwrap(), "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85");
    let _ = BTreeMap::<u8, u8>::new();
}
