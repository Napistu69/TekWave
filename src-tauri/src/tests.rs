//! Bridge tests: every command path the window uses, without a window or a sound card.
use super::*;
use serde_json::json;
use tekwave_core::audio::sine;

fn state(dir: &Path) -> AppState {
    AppState::new(dir.to_path_buf(), Settings::default()).unwrap()
}

fn tone_file(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    tekwave_io::export(&sine(44100, 2, 440.0, 0.25, 44100), &p, ExportFormat::Wav16, None).unwrap();
    p
}

#[test]
fn diagnose_passes_with_the_real_config() {
    let r = diagnose();
    println!("{}", r.to_text());
    assert!(r.ok, "{}", r.to_text());
    assert_eq!(r.checks.len(), 10);
    assert!(LINKED_CRATES.lines().count() > 50, "linked crate list is empty");
    assert!(LINKED_CRATES.lines().any(|l| l == "tauri"));
}

#[test]
fn config_is_offline_and_frameless() {
    check_window_config(TAURI_CONF, CAPABILITIES).unwrap();
    let v: serde_json::Value = serde_json::from_str(TAURI_CONF).unwrap();
    assert_eq!(v["mainBinaryName"], json!("TekWave"));
    assert_eq!(v["bundle"]["targets"], json!(["nsis"]));
    let bad_caps = CAPABILITIES.replace("\"dialog:allow-open\"", "\"opener:default\"");
    assert!(check_window_config(TAURI_CONF, &bad_caps).is_err());
    let bad_conf = TAURI_CONF.replace("\"decorations\": false", "\"decorations\": true");
    assert!(check_window_config(&bad_conf, CAPABILITIES).is_err());
}

#[test]
fn only_our_own_links_open() {
    assert!(check_link("https://github.com/Napistu69/TekWave").is_ok());
    assert!(check_link("https://overseer.ae").is_ok());
    for bad in ["https://evil.example", "http://overseer.ae", "file:///C:/Windows/system32/calc.exe", "https://github.com/Napistu69/TekWave/../../x", ""] {
        assert!(check_link(bad).is_err(), "{bad}");
    }
}

#[test]
fn settings_default_offline_and_round_trip() {
    let d = tempfile::tempdir().unwrap();
    let st = state(d.path());
    let s = st.get_settings().unwrap();
    assert_eq!(s.theme, "ember");
    assert!(!s.update_check, "update check must be off by default");
    let mut s2 = s.clone();
    s2.theme = "Jungle".into();
    s2.font_size = 99;
    s2.custom.accent = Some("#00FF7F".into());
    let saved = st.save_settings(s2).unwrap();
    assert_eq!(saved.theme, "jungle");
    assert_eq!(saved.font_size, 24);
    assert_eq!(saved.custom.accent.as_deref(), Some("#00ff7f"));
    assert_eq!(Settings::load(&d.path().join("settings.json")), saved);
    // Close the gap: on by default, an old settings file without it reads as on, off is kept.
    assert!(s.close_gaps);
    let old = d.path().join("old.json");
    std::fs::write(&old, r#"{"theme":"jungle","rippleDefault":true}"#).unwrap();
    assert!(Settings::load(&old).close_gaps);
    let off = st.save_settings(Settings { close_gaps: false, ..saved }).unwrap();
    assert!(!off.close_gaps);
    assert!(!Settings::load(&d.path().join("settings.json")).close_gaps);
}

#[test]
fn gain_reduction_readings_pair_with_track_ids_and_end_with_the_master() {
    let mut m = tekwave_engine::Meters::default();
    m.gr_tracks[0] = 3.5;
    m.gr_tracks[1] = 0.0;
    m.gr_master = 1.25;
    let ids = vec!["t1".to_string(), "t2".to_string()];
    let v = crate::gain_reductions(&ids, &m);
    assert_eq!(v, vec![
        crate::GainReduction { target: "t1".into(), db: 3.5 },
        crate::GainReduction { target: "t2".into(), db: 0.0 },
        crate::GainReduction { target: "master".into(), db: 1.25 },
    ]);
    let many: Vec<String> = (0..40).map(|i| format!("t{i}")).collect();
    assert_eq!(crate::gain_reductions(&many, &m).len(), tekwave_engine::shared::MAX_GR_TRACKS + 1, "tracks past the limit get no meter");
}

#[test]
fn window_json_shapes_deserialize() {
    let e: Edit = serde_json::from_value(json!({"op": "split", "clips": [], "at": 1000})).unwrap();
    assert_eq!(e, Edit::Split { clips: vec![], at: 1000 });
    let e: Edit = serde_json::from_value(json!({"op": "set_track", "track": "t1", "mute": true})).unwrap();
    assert!(matches!(e, Edit::SetTrack { mute: Some(true), .. }));
    let fx: ClipFx = serde_json::from_value(json!({"kind": "normalize_lufs", "lufs": -16.0})).unwrap();
    assert_eq!(fx, ClipFx::NormalizeLufs { lufs: -16.0 });
    let fx: ClipFx = serde_json::from_value(json!({"kind": "fade", "edge": "out", "len": 4800})).unwrap();
    assert!(matches!(fx, ClipFx::Fade { len: 4800, .. }));
    for (j, want) in [
        (json!({"kind": "remove_dc"}), ClipFx::RemoveDc),
        (json!({"kind": "invert"}), ClipFx::Invert),
        (json!({"kind": "denoise", "mix": 0.5}), ClipFx::Denoise { mix: 0.5 }),
        (json!({"kind": "normalize_rms", "db": -20.0}), ClipFx::NormalizeRms { db: -20.0 }),
        (json!({"kind": "stretch", "tempo": 1.25, "semitones": -2.0}), ClipFx::Stretch { tempo: 1.25, semitones: -2.0, ripple: true }),
        (
            json!({"kind": "auto_duck", "control_track": "t2", "duck_db": -12.0, "threshold_db": -30.0, "fade_down_ms": 500.0, "fade_up_ms": 500.0, "min_pause_ms": 1000.0}),
            ClipFx::AutoDuck { control_track: "t2".into(), duck_db: -12.0, threshold_db: -30.0, fade_down_ms: 500.0, fade_up_ms: 500.0, min_pause_ms: 1000.0 },
        ),
        (json!({"kind": "truncate_silence", "threshold_db": -50.0, "min_ms": 500.0, "keep_ms": 200.0}), ClipFx::TruncateSilence { threshold_db: -50.0, min_ms: 500.0, keep_ms: 200.0, ripple: true }),
        (json!({"kind": "truncate_silence", "threshold_db": -50.0, "min_ms": 500.0, "keep_ms": 200.0, "ripple": false}), ClipFx::TruncateSilence { threshold_db: -50.0, min_ms: 500.0, keep_ms: 200.0, ripple: false }),
    ] {
        assert_eq!(serde_json::from_value::<ClipFx>(j).unwrap(), want);
    }
    let req: ExportRequest = serde_json::from_value(json!({"path": "x.wav", "format": "wav24", "lufs": -16.0})).unwrap();
    assert_eq!(req.lufs, Some(-16.0));
    let d = tempfile::tempdir().unwrap();
    let st = state(d.path());
    let t = serde_json::to_value(st.transport().unwrap()).unwrap();
    for k in ["position", "rate", "playing", "recording", "loopOn", "master", "input"] {
        assert!(t.get(k).is_some(), "{k} missing from {t}");
    }
    assert!(t["master"].get("clipped").is_some());
    let v = serde_json::to_value(st.view().unwrap()).unwrap();
    for k in ["project", "history", "length", "loaded", "problems"] {
        assert!(v.get(k).is_some(), "{k} missing");
    }
}

#[test]
fn demo_edit_undo_redo_and_effects() {
    let d = tempfile::tempdir().unwrap();
    let st = state(d.path());
    let v = st.create_demo().unwrap();
    assert_eq!(v.project.tracks.len(), 3);
    assert_eq!(v.loaded.len(), 3, "{:?}", v.problems);
    assert!(!v.history.can_undo);
    let before = v.project.clone();
    let clip = v.project.clips[0].id.clone();
    let mid = v.project.clips[0].pos + v.project.clips[0].len / 2;
    let r = st.apply_edit(&Edit::Split { clips: vec![clip.clone()], at: mid }).unwrap();
    assert_eq!(r.view.project.clips.len(), 4);
    st.apply_edit(&Edit::DeleteClips { clips: r.outcome.select.clone(), ripple: true }).unwrap();
    st.apply_edit(&Edit::SetTrack { track: before.tracks[0].id.clone(), name: None, gain_db: Some(-3.0), pan: Some(-0.5), mute: Some(true), solo: None, arm: None, color: None, view: None }).unwrap();
    st.undo().unwrap();
    st.undo().unwrap();
    let back = st.undo().unwrap();
    assert_eq!(back.project, before, "three undos return to the demo exactly");
    let fwd = st.redo().unwrap();
    assert_eq!(fwd.project.clips.len(), 4);

    let fx = st.apply_clip_dsp(std::slice::from_ref(&clip), &ClipFx::Reverse).unwrap();
    let c = fx.view.project.clip(&clip).unwrap();
    assert_ne!(c.asset, before.clips[0].asset, "processed audio is a new file; the original stays");
    st.apply_clip_dsp(std::slice::from_ref(&clip), &ClipFx::Fade { edge: tekwave_core::project::Edge::In, len: 4800, curve: Default::default() }).unwrap();
    st.apply_clip_dsp(std::slice::from_ref(&clip), &ClipFx::NormalizePeak { db: -1.0 }).unwrap();
    let m = st.measure_loudness(Some(&clip)).unwrap();
    assert!((m.sample_peak_db + 1.0).abs() < 0.05, "{m:?}");
    assert!(st.apply_clip_dsp(&[], &ClipFx::Reverse).is_err());
}

#[test]
fn import_peaks_spectrogram_export_save_and_reopen() {
    let d = tempfile::tempdir().unwrap();
    let st = state(d.path());
    let src = tone_file(d.path(), "tone.wav");
    let r = st.import_audio(&[src, d.path().join("missing.wav")], None, 0).unwrap();
    assert_eq!(r.clips.len(), 1);
    assert_eq!(r.errors.len(), 1);
    let rate = r.view.project.sample_rate;
    assert_eq!(rate, 48000);
    let clip = r.view.project.clip(&r.clips[0]).unwrap().clone();
    assert!(clip.len.abs_diff(48000) <= 2, "44.1 kHz file conformed to the 48 kHz project: {}", clip.len);

    let pk = st.waveform_peaks(&clip.asset, 0, 0, clip.len, 3840).unwrap();
    assert_eq!(pk.len(), 3840 * 3);
    let max = pk.chunks(3).map(|c| c[1]).fold(0.0f32, f32::max);
    assert!((max - 0.25).abs() < 0.01, "{max}");
    let sp = st.spectrogram(&clip.asset, 0, clip.len, 200, Some(64)).unwrap();
    assert_eq!(u32::from_le_bytes(sp[0..4].try_into().unwrap()), 200);
    assert_eq!(u32::from_le_bytes(sp[4..8].try_into().unwrap()), 64);
    assert_eq!(sp.len(), 8 + 200 * 64);

    let out = d.path().join("mix");
    let rep = st.export_mixdown(&ExportRequest { path: out.display().to_string(), format: "wav24".into(), lufs: Some(-16.0), ..Default::default() }).unwrap();
    assert!(rep.path.ends_with("mix.wav"));
    let back = tekwave_io::decode_file(Path::new(&rep.path)).unwrap();
    let l = loudness::measure(&back).integrated_lufs.unwrap();
    assert!((l + 16.0).abs() < 0.3, "{l}");
    let flac = st.export_mixdown(&ExportRequest { path: d.path().join("mix.flac").display().to_string(), format: "flac16".into(), peak_db: Some(-1.0), ..Default::default() }).unwrap();
    assert!(Path::new(&flac.path).is_file());
    assert!(st.export_mixdown(&ExportRequest { path: "x".into(), format: "bogus".into(), ..Default::default() }).is_err());
    let ff = st.check_ffmpeg();
    assert!(ff.formats.iter().any(|f| f == "flac24"));

    assert!(st.save_project().is_err(), "a new project asks where to save first");
    let folder = d.path().join("Show.tekwave");
    st.save_project_as(&folder).unwrap();
    assert!(!st.view().unwrap().history.dirty);
    let zip = d.path().join("Show.tekwave.zip");
    st.save_project_as(&zip).unwrap();
    let project = st.view().unwrap().project;
    let st2 = state(&d.path().join("second"));
    assert_eq!(st2.open_project(&folder).unwrap().project, project);
    let z = st2.open_project(&zip).unwrap();
    assert_eq!(z.project, project);
    assert_eq!(z.loaded.len(), 1);
    assert_eq!(st2.get_settings().unwrap().recent[0], zip.display().to_string());
}

#[test]
fn transport_without_a_sound_card_stays_safe() {
    let d = tempfile::tempdir().unwrap();
    let st = state(d.path());
    let t = st.set_loop(true, 1000, 48000).unwrap();
    assert!(t.loop_on && t.loop_start == 1000 && t.loop_end == 48000);
    let t = st.set_loop(true, 500, 500).unwrap();
    assert!(!t.loop_on, "an empty loop is switched off");
    st.seek(2400).unwrap();
    let t = st.pause().unwrap();
    assert!(!t.playing && !t.recording);
    assert!(st.record_stop().is_err(), "stopping when not recording is a plain error");
    // Play may or may not find a device on a CI runner; it must never panic.
    let _ = st.play();
    st.stop().unwrap();
    let nv = st.new_project(Some("  ".into()), Some(44100)).unwrap();
    assert_eq!(nv.project.sample_rate, 44100);
    assert_eq!(nv.project.name, "Untitled");
    assert_eq!(nv.project.tracks.len(), 1);
}

#[test]
fn whole_mix_loudness_is_measured() {
    let d = tempfile::tempdir().unwrap();
    let st = state(d.path());
    st.create_demo().unwrap();
    let t = std::time::Instant::now();
    let m = st.measure_loudness(None).unwrap();
    println!("mix {:?} in {:?}", m, t.elapsed());
    let l = m.integrated_lufs.expect("the demo mix is loud enough to measure");
    assert!((-40.0..0.0).contains(&l), "{l}");
    let j = serde_json::to_value(m).unwrap();
    assert!(j["integratedLufs"].is_number(), "{j}");
}

/// Field names of a TypeScript interface in src/lib/types.ts (top level only).
fn ts_fields(src: &str, name: &str) -> Vec<String> {
    let start = src.find(&format!("export interface {name} {{")).unwrap_or_else(|| panic!("{name} missing from types.ts")) + format!("export interface {name} {{").len();
    let (mut depth, mut out, mut word, mut prev_word) = (0i32, Vec::new(), String::new(), String::new());
    for ch in src[start..].chars() {
        match ch {
            '{' | '<' | '[' | '(' => depth += 1,
            '}' | '>' | ']' | ')' if depth == 0 && ch == '}' => break,
            '}' | '>' | ']' | ')' => depth -= 1,
            _ => {}
        }
        if ch.is_alphanumeric() || ch == '_' {
            word.push(ch);
            continue;
        }
        if !word.is_empty() {
            prev_word = std::mem::take(&mut word);
        }
        if depth == 0 && (ch == ':' || ch == '?') && !prev_word.is_empty() {
            if !out.contains(&prev_word) {
                out.push(prev_word.clone());
            }
            prev_word.clear();
        } else if !ch.is_whitespace() {
            prev_word.clear();
        }
    }
    out.sort();
    out
}

fn json_keys(v: &serde_json::Value) -> Vec<String> {
    let mut k: Vec<String> = v.as_object().expect("an object").keys().cloned().collect();
    k.sort();
    k
}

/// The window's TypeScript types must name exactly the fields Rust sends.
#[test]
fn types_ts_matches_what_rust_sends() {
    const TYPES: &str = include_str!("../../src/lib/types.ts");
    let d = tempfile::tempdir().unwrap();
    let st = state(d.path());
    let v = st.create_demo().unwrap();
    let clip = v.project.clips[0].id.clone();
    let edit = st.apply_edit(&Edit::Split { clips: vec![clip.clone()], at: v.project.clips[0].pos + 100 }).unwrap();
    let fx = st.apply_clip_dsp(std::slice::from_ref(&clip), &ClipFx::Reverse).unwrap();
    let src = tone_file(d.path(), "t.wav");
    let imp = st.import_audio(&[src], None, 0).unwrap();
    let exp = st.export_mixdown(&ExportRequest { path: d.path().join("m.wav").display().to_string(), format: "wav16".into(), ..Default::default() }).unwrap();
    let tr = st.transport().unwrap();
    let r = diagnose();
    let diag = DiagnoseSummary { ok: r.ok, passed: r.checks.iter().filter(|c| c.ok).count(), total: r.checks.len(), text: r.to_text() };
    let dev = tekwave_engine::DeviceInfo { name: "x".into(), is_default: true, channels: 2, sample_rate: 48000 };
    let out = OutputInfo { name: "x".into(), sample_rate: 48000, channels: 2, converting: false };
    let cases: Vec<(&str, serde_json::Value)> = vec![
        ("ProjectView", serde_json::to_value(&v).unwrap()),
        ("HistoryState", serde_json::to_value(&v.history).unwrap()),
        ("EditResult", serde_json::to_value(&edit).unwrap()),
        ("Outcome", serde_json::to_value(&edit.outcome).unwrap()),
        ("FxResult", serde_json::to_value(&fx).unwrap()),
        ("ImportResult", serde_json::to_value(&imp).unwrap()),
        ("ExportReport", serde_json::to_value(&exp).unwrap()),
        ("Measurement", serde_json::to_value(exp.before).unwrap()),
        ("ExportPreset", serde_json::to_value(&crate::export_preset_views()[0]).unwrap()),
        ("TransportState", serde_json::to_value(&tr).unwrap()),
        ("Meter", serde_json::to_value(&tr.master).unwrap()),
        ("FfmpegStatus", serde_json::to_value(st.check_ffmpeg()).unwrap()),
        ("DiagnoseSummary", serde_json::to_value(&diag).unwrap()),
        ("DeviceList", serde_json::to_value(tekwave_engine::list_devices()).unwrap()),
        ("DeviceInfo", serde_json::to_value(&dev).unwrap()),
        ("OutputInfo", serde_json::to_value(&out).unwrap()),
        ("Settings", serde_json::to_value(st.get_settings().unwrap()).unwrap()),
        ("Track", serde_json::to_value(&v.project.tracks[0]).unwrap()),
        ("Clip", serde_json::to_value(&v.project.clips[0]).unwrap()),
        ("Fade", serde_json::to_value(&v.project.fades[0]).unwrap()),
        ("Eq3", serde_json::to_value(tekwave_core::project::Eq3::default()).unwrap()),
        ("Insert", serde_json::to_value(v.project.all_inserts().next().expect("the demo has an EQ insert")).unwrap()),
        ("Master", serde_json::to_value(&v.project.master).unwrap()),
        ("Marker", serde_json::to_value(&v.project.markers[0]).unwrap()),
        ("Asset", serde_json::to_value(v.project.assets.values().next().unwrap()).unwrap()),
    ];
    for (name, val) in cases {
        let rust = json_keys(&val);
        let ts = ts_fields(TYPES, name);
        let missing: Vec<&String> = rust.iter().filter(|k| !ts.contains(k)).collect();
        let extra: Vec<&String> = ts.iter().filter(|k| !rust.contains(k)).collect();
        assert!(missing.is_empty() && extra.is_empty(), "{name}: Rust sends {rust:?}, types.ts has {ts:?}");
    }
}

// The linked-crate list behind the "Offline build" self-check must name only crates compiled
// into the app for this target: not other platforms' crates (reqwest and hyper come in through
// tauri on mobile/Apple targets only), and not build-time-only crates.
include!("../linked_names.rs");

fn tree_for(target: &str, root: &str) -> String {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let out = std::process::Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args(tree_args(target, root))
        .arg("--offline")
        .arg("--manifest-path")
        .arg(&manifest)
        .output()
        .expect("run cargo tree");
    assert!(out.status.success(), "cargo tree failed for {target}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn linked_crates_for_windows_and_linux_have_no_network_or_build_only_crates() {
    for target in ["x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"] {
        let names = linked_names(&tree_for(target, "tekwave"), "tekwave").unwrap_or_else(|e| panic!("{target}: {e}"));
        assert!(names.len() > 50, "{target}: linked crate list too short ({})", names.len());
        for need in ["tauri", "tauri-utils", "cpal", "nnnoiseless", "signalsmith-stretch"] {
            assert!(names.iter().any(|n| n == need), "{target}: {need} missing");
        }
        for bad in tekwave_cli::diagnose::FORBIDDEN_CRATES.iter().chain(&["dom_query", "cssparser", "selectors", "dtoa-short", "serde_derive", "tauri-macros", "bindgen", "clang-sys", "cc"]) {
            assert!(!names.iter().any(|n| n == bad), "{target}: {bad} must not be in the linked list");
        }
    }
}

#[test]
fn linked_names_parses_cargo_tree_output() {
    let t = "tekwave v0.1.0 (/x/src-tauri)\ntauri v2.13.0\nserde v1.0.230\ntauri v2.13.0\n\nwarning: something\n";
    assert_eq!(linked_names(t, "tekwave").unwrap(), ["serde", "tauri", "tekwave"]);
    assert!(linked_names("serde v1.0.0\n", "tekwave").is_err(), "root missing");
}

#[test]
fn built_linked_crate_list_matches_cargo_tree() {
    let built: Vec<&str> = LINKED_CRATES.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    assert!(built.len() > 50, "linked crate list is empty");
    // cfg! follows the target this test was built for.
    let host = if cfg!(all(windows, target_arch = "x86_64", target_env = "msvc")) {
        "x86_64-pc-windows-msvc"
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")) {
        "x86_64-unknown-linux-gnu"
    } else {
        ""
    };
    if !host.is_empty() {
        let expected = linked_names(&tree_for(host, "tekwave"), "tekwave").unwrap();
        assert_eq!(built, expected.iter().map(String::as_str).collect::<Vec<_>>(), "built linked-crates.txt differs from cargo tree");
    }
    for bad in tekwave_cli::diagnose::FORBIDDEN_CRATES {
        assert!(!built.contains(&bad), "{bad} in built linked-crates.txt");
    }
}

/// Shorten pauses with ripple: the clip gets shorter and later clips on the same track move up
/// by exactly what was cut; other tracks and earlier clips stay; undo puts everything back.
#[test]
fn shorten_pauses_ripples_later_clips_on_the_same_track() {
    use tekwave_core::audio::AudioBuffer;
    for ripple in [true, false] {
        let d = tempfile::tempdir().unwrap();
        let st = state(d.path());
        st.new_project(None, Some(48000)).unwrap();
        let tone = |n: usize| -> Vec<f32> { (0..n).flat_map(|i| { let v = 0.5 * ((i as f32) * 0.07 + 1.0).sin(); [v, v] }).collect() };
        let mut talk = tone(24000);
        talk.extend(vec![0.0; 2 * 48000]); // a 1.0 s pause
        talk.extend(tone(24000));
        let a = d.path().join("talk.wav");
        tekwave_io::export(&AudioBuffer::new(48000, 2, talk), &a, ExportFormat::Wav16, None).unwrap();
        let b = d.path().join("b.wav");
        tekwave_io::export(&AudioBuffer::new(48000, 2, tone(24000)), &b, ExportFormat::Wav16, None).unwrap();
        let first = st.import_audio(std::slice::from_ref(&a), None, 0).unwrap();
        let track = first.view.project.clips[0].track.clone();
        let c1 = first.clips[0].clone();
        let c2 = st.import_audio(std::slice::from_ref(&b), Some(&track), 96000 + 4800).unwrap().clips[0].clone();
        let other = st.import_audio(std::slice::from_ref(&b), None, 96000 + 4800).unwrap();
        let c3 = other.clips[0].clone();
        let before = other.view.project.clone();
        assert_ne!(before.clip(&c3).unwrap().track, track, "c3 is on another track");
        let r = st.apply_clip_dsp(std::slice::from_ref(&c1), &ClipFx::TruncateSilence { threshold_db: -50.0, min_ms: 500.0, keep_ms: 200.0, ripple }).unwrap();
        let p = r.view.project;
        let cut = 48000 - 9600;
        assert_eq!(p.clip(&c1).unwrap().len, 96000 - cut, "the clip is shorter");
        assert_eq!(p.clip(&c1).unwrap().pos, 0);
        let want_c2 = if ripple { 96000 + 4800 - cut } else { 96000 + 4800 };
        assert_eq!(p.clip(&c2).unwrap().pos, want_c2, "later clip on the track (ripple {ripple})");
        assert_eq!(p.clip(&c3).unwrap().pos, 96000 + 4800, "other tracks never move");
        let back = st.undo().unwrap().project;
        assert_eq!(back.clip(&c2).unwrap().pos, before.clip(&c2).unwrap().pos);
        assert_eq!(back.clip(&c1).unwrap().len, 96000);
    }
}

/// Auto duck through the app: music on one track drops by duck_db while the voice track talks,
/// stays full elsewhere, the voice is untouched, and picking the same track is refused.
#[test]
fn auto_duck_lowers_music_under_the_voice_track() {
    use tekwave_core::audio::AudioBuffer;
    let d = tempfile::tempdir().unwrap();
    let st = state(d.path());
    st.new_project(None, Some(48000)).unwrap();
    let m = d.path().join("music.wav");
    tekwave_io::export(&AudioBuffer::new(48000, 2, vec![0.5; 2 * 6 * 48000]), &m, ExportFormat::Wav24, None).unwrap();
    let v = d.path().join("voice.wav");
    let talk: Vec<f32> = (0..48000).flat_map(|i| { let s = 0.3 * (i as f32 * 0.05).sin(); [s, s] }).collect();
    tekwave_io::export(&AudioBuffer::new(48000, 2, talk), &v, ExportFormat::Wav24, None).unwrap();
    let music = st.import_audio(std::slice::from_ref(&m), None, 0).unwrap();
    let mc = music.clips[0].clone();
    let voice = st.import_audio(std::slice::from_ref(&v), None, 2 * 48000).unwrap(); // talks 2-3 s
    let vp = voice.view.project.clone();
    let (vtrack, vasset) = { let c = vp.clip(&voice.clips[0]).unwrap(); (c.track.clone(), c.asset.clone()) };
    let mtrack = vp.clip(&mc).unwrap().track.clone();
    assert_ne!(vtrack, mtrack);
    let fx = |track: &str| ClipFx::AutoDuck { control_track: track.into(), duck_db: -12.0, threshold_db: -30.0, fade_down_ms: 500.0, fade_up_ms: 500.0, min_pause_ms: 1000.0 };
    assert!(st.apply_clip_dsp(std::slice::from_ref(&mc), &fx(&mtrack)).is_err(), "ducking under itself is refused");
    let r = st.apply_clip_dsp(std::slice::from_ref(&mc), &fx(&vtrack)).unwrap();
    let asset = r.view.project.clip(&mc).unwrap().asset.clone();
    let pk = st.waveform_peaks(&asset, 0, 0, 6 * 48000, 60).unwrap(); // 0.1 s columns
    let col = |i: usize| 20.0 * (pk[3 * i + 1] / 0.5).log10();
    assert!(col(5).abs() < 0.01 && col(55).abs() < 0.01, "full level away from the talk");
    assert!((col(25) + 12.0).abs() < 0.05, "-12 dB while the voice talks: {}", col(25));
    // Ramp starts at 1.5 s and reaches -12 dB at 2.0 s.
    // (The exact ramp shape is checked in tekwave-dsp's duck tests.)
    assert!(col(14).abs() < 0.01 && col(17) < -1.0 && col(19) < col(17) && col(19) > -12.0, "ramps down over the half second before: {} {}", col(17), col(19));
    let vpk = st.waveform_peaks(&vasset, 0, 0, 48000, 10).unwrap();
    assert!((vpk[1] - 0.3).abs() < 0.01, "the voice is not changed");
}

/// Change speed through the app: half speed doubles the clip and pushes the next clip on the
/// track back (no overlap); with ripple off it stays put; pitch alone keeps the length.
#[test]
fn speed_change_resizes_the_clip_and_ripples() {
    use tekwave_core::audio::AudioBuffer;
    for ripple in [true, false] {
        let d = tempfile::tempdir().unwrap();
        let st = state(d.path());
        st.new_project(None, Some(48000)).unwrap();
        let a = d.path().join("a.wav");
        tekwave_io::export(&tekwave_core::audio::sine(48000, 2, 440.0, 0.3, 48000), &a, ExportFormat::Wav24, None).unwrap();
        let b = d.path().join("b.wav");
        tekwave_io::export(&AudioBuffer::new(48000, 2, vec![0.1; 2 * 24000]), &b, ExportFormat::Wav16, None).unwrap();
        let first = st.import_audio(std::slice::from_ref(&a), None, 0).unwrap();
        let track = first.view.project.clips[0].track.clone();
        let c1 = first.clips[0].clone();
        let c2 = st.import_audio(std::slice::from_ref(&b), Some(&track), 72000).unwrap().clips[0].clone();
        let r = st.apply_clip_dsp(std::slice::from_ref(&c1), &ClipFx::Stretch { tempo: 0.5, semitones: 0.0, ripple }).unwrap();
        let p = r.view.project;
        assert_eq!(p.clip(&c1).unwrap().len, 96000, "half speed: twice as long");
        assert_eq!(p.clip(&c2).unwrap().pos, if ripple { 72000 + 48000 } else { 72000 });
        let r = st.apply_clip_dsp(std::slice::from_ref(&c1), &ClipFx::Stretch { tempo: 1.0, semitones: 7.0, ripple }).unwrap();
        assert_eq!(r.view.project.clip(&c1).unwrap().len, 96000, "pitch alone keeps the length");
        st.undo().unwrap();
        let back = st.undo().unwrap().project;
        assert_eq!(back.clip(&c1).unwrap().len, 48000);
        assert_eq!(back.clip(&c2).unwrap().pos, 72000);
    }
}
