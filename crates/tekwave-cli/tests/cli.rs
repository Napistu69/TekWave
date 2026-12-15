use std::process::Command;

use tekwave_cli::cli::run;
use tekwave_cli::LINKED_CRATES;

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

#[test]
fn demo_info_render_roundtrip() {
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("Show.tekwave");
    let p = proj.to_str().unwrap();
    let (code, out) = run(&s(&["demo", p]), LINKED_CRATES);
    assert_eq!(code, 0, "{out}");
    let (code, out) = run(&s(&["info", p]), LINKED_CRATES);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("3 tracks") && out.contains("All audio files present") && out.contains("\"Main\""), "{out}");
    // Podcast loudness WAV.
    let wav = tmp.path().join("mix.wav");
    let (code, out) = run(&s(&["render", p, "-o", wav.to_str().unwrap(), "--lufs", "-16"]), LINKED_CRATES);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("-16.0 LUFS"), "{out}");
    let a = tekwave_io::decode_file(&wav).unwrap();
    assert_eq!((a.rate, a.channels, a.frames()), (48000, 2, 480000));
    let l = tekwave_dsp::loudness::measure(&a).integrated_lufs.unwrap();
    assert!((l + 16.0).abs() < 0.15, "file measures {l}");
    // FLAC 16-bit of a 2-second range.
    let flac = tmp.path().join("part.flac");
    let (code, out) = run(&s(&["render", p, "-o", flac.to_str().unwrap(), "--format", "flac16", "--start", "1", "--end", "3"]), LINKED_CRATES);
    assert_eq!(code, 0, "{out}");
    assert_eq!(tekwave_io::decode_file(&flac).unwrap().frames(), 96000);
    // The same project as a zip renders the same audio.
    let zip = tmp.path().join("Show.tekwave.zip");
    let (code, out) = run(&s(&["demo", zip.to_str().unwrap()]), LINKED_CRATES);
    assert_eq!(code, 0, "{out}");
    let wav2 = tmp.path().join("mix2.wav");
    let (code, _) = run(&s(&["render", zip.to_str().unwrap(), "-o", wav2.to_str().unwrap(), "--lufs", "-16"]), LINKED_CRATES);
    assert_eq!(code, 0);
    assert_eq!(std::fs::read(&wav).unwrap(), std::fs::read(&wav2).unwrap(), "folder and zip render identically");
    // Peak normalisation.
    let pk = tmp.path().join("peak.wav");
    let (code, _) = run(&s(&["render", p, "-o", pk.to_str().unwrap(), "--format", "wav32f", "--peak", "-1"]), LINKED_CRATES);
    assert_eq!(code, 0);
    let b = tekwave_io::decode_file(&pk).unwrap();
    assert!((20.0 * (b.peak() as f64).log10() + 1.0).abs() < 0.01);
}

#[test]
fn friendly_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let (code, out) = run(&s(&["render"]), LINKED_CRATES);
    assert_eq!(code, 1);
    assert!(out.contains("needs a project"));
    let (code, out) = run(&s(&["render", tmp.path().to_str().unwrap(), "-o", "x.xyz"]), LINKED_CRATES);
    assert_eq!(code, 1);
    assert!(out.contains("--format"), "{out}");
    let (code, out) = run(&s(&["render", tmp.path().to_str().unwrap(), "-o", "x.wav", "--lufs", "loud"]), LINKED_CRATES);
    assert!(code == 1 && out.contains("needs a number"));
    let (code, out) = run(&s(&["info", tmp.path().to_str().unwrap()]), LINKED_CRATES);
    assert!(code == 1 && out.contains("No project.json"), "{out}");
    let (code, out) = run(&s(&["frobnicate"]), LINKED_CRATES);
    assert!(code == 1 && out.contains("Unknown command"));
    let (code, out) = run(&[], LINKED_CRATES);
    assert!(code == 2 && out.contains("Usage"));
    let demo = tmp.path().join("D.tekwave");
    run(&s(&["demo", demo.to_str().unwrap()]), LINKED_CRATES);
    let (code, out) = run(&s(&["demo", demo.to_str().unwrap()]), LINKED_CRATES);
    assert!(code == 1 && out.contains("already holds a project"), "never overwrites a project");
}

#[test]
fn diagnose_passes_offline() {
    let (code, out) = run(&s(&["diagnose"]), LINKED_CRATES);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("RESULT: PASS (9/9 checks passed)"), "{out}");
    assert!(out.contains("ASIO off") && out.contains("no network"));
    // The linked-crate list is real and clean.
    assert!(LINKED_CRATES.lines().any(|l| l == "claxon" || l == "lewton"));
    // symphonia (MPL-2.0) was replaced in 0.2 by permissive decoders.
    assert!(!LINKED_CRATES.lines().any(|l| l.starts_with("symphonia")));
    assert!(!LINKED_CRATES.lines().any(|l| l == "reqwest" || l == "asio-sys" || l == "hyper"));
}

#[test]
fn the_binary_runs() {
    let exe = env!("CARGO_BIN_EXE_tekwave-cli");
    let o = Command::new(exe).arg("--version").output().unwrap();
    assert!(o.status.success());
    assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), format!("TekWave {}", tekwave_core::VERSION));
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path().join("B.tekwave");
    let o = Command::new(exe).arg("demo").arg(&d).output().unwrap();
    assert!(o.status.success());
    let o = Command::new(exe).args(["render"]).arg(&d).args(["-o"]).arg(tmp.path().join("b.wav")).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let o = Command::new(exe).arg("nope").output().unwrap();
    assert_eq!(o.status.code(), Some(1));
}

#[test]
fn timecodes() {
    assert_eq!(tekwave_cli::timecode(0, 48000), "00:00.000");
    assert_eq!(tekwave_cli::timecode(48000 * 61 + 24000, 48000), "01:01.500");
    assert_eq!(tekwave_cli::timecode(44100 * 3600, 44100), "60:00.000");
}

#[test]
fn presets_and_dither_flags() {
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("demo.tekwave");
    assert_eq!(run(&s(&["demo", proj.to_str().unwrap()]), LINKED_CRATES).0, 0);
    let p = proj.to_str().unwrap();
    // master16: WAV 16-bit, peak -1 dB, shaped dither; the .wav name alone would have meant 24-bit.
    let m = tmp.path().join("m.wav");
    let (code, out) = run(&s(&["render", p, "-o", m.to_str().unwrap(), "--preset", "master16"]), LINKED_CRATES);
    assert_eq!(code, 0, "{out}");
    let bytes = std::fs::read(&m).unwrap();
    assert_eq!(u16::from_le_bytes([bytes[34], bytes[35]]), 16, "16-bit");
    let b = tekwave_io::decode_file(&m).unwrap();
    assert!((20.0 * (b.peak() as f64).log10() + 1.0).abs() < 0.01, "peak -1 dB");
    // Same with TPDF: same level, different noise, so different bytes.
    let t = tmp.path().join("t.wav");
    assert_eq!(run(&s(&["render", p, "-o", t.to_str().unwrap(), "--preset", "master16", "--dither", "tpdf"]), LINKED_CRATES).0, 0);
    assert_ne!(std::fs::read(&t).unwrap(), bytes);
    // --format beats the preset's format.
    let f = tmp.path().join("f.flac");
    assert_eq!(run(&s(&["render", p, "-o", f.to_str().unwrap(), "--preset", "master16", "--format", "flac24"]), LINKED_CRATES).0, 0);
    assert!(f.is_file());
    let (code, out) = run(&s(&["render", p, "-o", "x.wav", "--preset", "loud"]), LINKED_CRATES);
    assert_ne!(code, 0);
    assert!(out.contains("unknown preset"), "{out}");
    let (code, out) = run(&s(&["render", p, "-o", "x.wav", "--dither", "fancy"]), LINKED_CRATES);
    assert_ne!(code, 0);
    assert!(out.contains("unknown dither"), "{out}");
}

#[test]
fn every_preset_is_consistent() {
    use tekwave_cli::render::{preset, PRESETS};
    let mut ids = std::collections::HashSet::new();
    for p in PRESETS {
        assert!(ids.insert(p.id), "duplicate id {}", p.id);
        assert_eq!(preset(p.id), Some(p));
        assert_eq!(tekwave_io::ExportFormat::parse(p.format.id()), Some(p.format));
        assert!(!(p.lufs.is_some() && p.peak_db.is_some()), "{}: one level target at most", p.id);
        if let Some(l) = p.lufs {
            assert!((-40.0..=-5.0).contains(&l), "{}", p.id);
        }
        assert!(!p.note.is_empty() && !p.label.is_empty());
    }
}

#[test]
fn rms_target_with_ceiling() {
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("demo.tekwave");
    assert_eq!(run(&s(&["demo", proj.to_str().unwrap()]), LINKED_CRATES).0, 0);
    let out = tmp.path().join("r.wav");
    let (code, text) = run(&s(&["render", proj.to_str().unwrap(), "-o", out.to_str().unwrap(), "--format", "wav32f", "--rms", "-20", "--ceiling", "-3"]), LINKED_CRATES);
    assert_eq!(code, 0, "{text}");
    let b = tekwave_io::decode_file(&out).unwrap();
    let m = tekwave_dsp::loudness::measure(&b);
    // Either exactly -20 dB RMS, or held by the -3 dBTP ceiling (then it says so).
    if text.contains("held back") {
        assert!((m.true_peak_db + 3.0).abs() < 0.05, "{text}");
        assert!(text.contains("-3 dBTP"));
    } else {
        assert!((m.rms_db + 20.0).abs() < 0.01, "{}", m.rms_db);
        assert!(m.true_peak_db <= -2.95);
    }
    assert!(text.contains("RMS"), "{text}");
    let (code, text) = run(&s(&["render", proj.to_str().unwrap(), "-o", "x.wav", "--rms", "5"]), LINKED_CRATES);
    assert_ne!(code, 0);
    assert!(text.contains("--rms"), "{text}");
}
