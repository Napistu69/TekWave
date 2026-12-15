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
