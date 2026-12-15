use std::fs;
use std::path::Path;

use tekwave_core::audio::{sine, AudioBuffer};
use tekwave_io::export::{flac_bytes, to_int, wav_bytes};
use tekwave_io::ffmpeg::{self, looks_like_url};
use tekwave_io::{conform, decode_file, export, import, wavfix, ExportFormat};

fn max_err(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
}

fn stereo_test_tone() -> AudioBuffer {
    let l = sine(48000, 1, 440.0, 0.5, 24000);
    let r = sine(48000, 1, 660.0, 0.25, 24000);
    let s = l.samples.iter().zip(&r.samples).flat_map(|(a, b)| [*a, *b]).collect();
    AudioBuffer::new(48000, 2, s)
}

#[test]
fn wav_roundtrip_all_depths() {
    let tmp = tempfile::tempdir().unwrap();
    let a = stereo_test_tone();
    for (fmt, tol) in [(ExportFormat::Wav16, 2.0 / 32768.0), (ExportFormat::Wav24, 2.0 / 8_388_608.0), (ExportFormat::Wav32f, 0.0)] {
        let p = tmp.path().join(format!("t-{}.wav", fmt.id()));
        export(&a, &p, fmt, None).unwrap();
        let b = decode_file(&p).unwrap();
        assert_eq!((b.rate, b.channels, b.frames()), (48000, 2, 24000));
        let e = max_err(&a.samples, &b.samples);
        assert!(e <= tol, "{}: error {e}", fmt.label());
    }
    // Exports are repeatable (fixed-seed dither) and leave no temp files.
    assert_eq!(wav_bytes(&a, 16, false).unwrap(), wav_bytes(&a, 16, false).unwrap());
    assert!(fs::read_dir(tmp.path()).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().contains("tmp")));
}

#[test]
fn flac_roundtrip_is_lossless() {
    let tmp = tempfile::tempdir().unwrap();
    let a = stereo_test_tone();
    for bits in [16u16, 24] {
        let p = tmp.path().join(format!("t{bits}.flac"));
        fs::write(&p, flac_bytes(&a, bits).unwrap()).unwrap();
        let b = decode_file(&p).unwrap();
        assert_eq!((b.rate, b.channels, b.frames()), (48000, 2, 24000));
        // Bit-exact against the dithered integers we fed in.
        let scale = (1i64 << (bits - 1)) as f32;
        let back: Vec<i32> = b.samples.iter().map(|v| (v * scale).round() as i32).collect();
        assert_eq!(back, to_int(&a.samples, bits), "FLAC {bits}-bit is lossless");
        let size = fs::metadata(&p).unwrap().len();
        let wav = wav_bytes(&a, bits, false).unwrap().len() as u64;
        assert!(size < wav, "FLAC is smaller than WAV ({size} vs {wav})");
    }
    export(&a, &tmp.path().join("x.flac"), ExportFormat::Flac16, None).unwrap();
}

#[test]
fn export_format_names() {
    assert_eq!(ExportFormat::parse("wav"), Some(ExportFormat::Wav24));
    assert_eq!(ExportFormat::parse("WAV16"), Some(ExportFormat::Wav16));
    assert_eq!(ExportFormat::from_path(Path::new("out/mix.flac")), Some(ExportFormat::Flac24));
    assert_eq!(ExportFormat::parse("aac"), Some(ExportFormat::M4a));
    assert!(ExportFormat::parse("wma").is_none());
    assert!(ExportFormat::Mp3.needs_ffmpeg() && !ExportFormat::Flac24.needs_ffmpeg());
    let err = export(&stereo_test_tone(), Path::new("/tmp/never.mp3"), ExportFormat::Mp3, None).unwrap_err();
    assert!(err.contains("needs FFmpeg"));
}

#[test]
fn resampling_keeps_length_and_pitch() {
    let a = sine(44100, 2, 1000.0, 0.5, 44100 * 2);
    let b = conform(&a, 48000).unwrap();
    assert_eq!(b.rate, 48000);
    assert!((b.frames() as i64 - 96000).abs() <= 1, "frames {}", b.frames());
    let left = b.channel(Some(0));
    let mid = &left[4800..4800 + 48000];
    let zc = mid.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count();
    assert!((1998..=2002).contains(&zc), "zero crossings {zc}");
    // Compare with an ideal 1 kHz sine at 48k (allowing for phase): RMS stays the same.
    let rms = (mid.iter().map(|v| v * v).sum::<f32>() / mid.len() as f32).sqrt();
    assert!((rms - 0.5 / 2f32.sqrt()).abs() < 0.005);
    assert_eq!(conform(&b, 48000).unwrap(), b);
}

#[test]
fn import_copies_lossless_and_converts_the_rest() {
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("P.tekwave");
    let src = tmp.path().join("voice.wav");
    fs::write(&src, wav_bytes(&stereo_test_tone(), 24, false).unwrap()).unwrap();
    let im = import::import_file(&proj, &src, 48000, None).unwrap();
    assert!(im.asset.file.starts_with("audio/") && im.asset.file.ends_with(".wav"));
    assert_eq!(fs::read(proj.join(&im.asset.file)).unwrap(), fs::read(&src).unwrap(), "same rate WAV is copied byte for byte");
    assert_eq!((im.asset.frames, im.asset.channels, im.asset.origin.name.as_str()), (24000, 2, "voice.wav"));
    assert_eq!(&im.asset.hash[..16], im.asset.file.trim_start_matches("audio/").trim_end_matches(".wav"));
    // Importing the same file again reuses the same asset file.
    let again = import::import_file(&proj, &src, 48000, None).unwrap();
    assert_eq!(again.asset.file, im.asset.file);
    // A 44.1k file is resampled into a new float WAV.
    let src2 = tmp.path().join("music.wav");
    fs::write(&src2, wav_bytes(&sine(44100, 1, 300.0, 0.4, 44100), 16, false).unwrap()).unwrap();
    let im2 = import::import_file(&proj, &src2, 48000, None).unwrap();
    assert_eq!(im2.asset.rate, 48000);
    assert!((im2.asset.frames as i64 - 48000).abs() <= 1);
    let back = import::load_asset(&proj, &im2.asset, 48000).unwrap();
    assert_eq!(back.frames() as u64, im2.asset.frames);
    // Only finished files remain in audio/.
    let names: Vec<String> = fs::read_dir(proj.join("audio")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names.len(), 2, "{names:?}");
    assert!(names.iter().all(|n| !n.starts_with('.')));
    // Not audio at all.
    let junk = tmp.path().join("notes.wav");
    fs::write(&junk, b"hello").unwrap();
    assert!(import::import_file(&proj, &junk, 48000, None).is_err());
}

#[test]
fn crashed_take_header_is_repaired() {
    let tmp = tempfile::tempdir().unwrap();
    let take = tmp.path().join("take-1.wav");
    let a = sine(48000, 2, 440.0, 0.5, 12000);
    let mut bytes = wav_bytes(&a, 32, true).unwrap();
    // Simulate a crash: header still says zero bytes, plus half a frame of junk at the end.
    let data_at = bytes.windows(4).position(|w| w == b"data").unwrap();
    bytes[data_at + 4..data_at + 8].copy_from_slice(&0u32.to_le_bytes());
    bytes[4..8].copy_from_slice(&36u32.to_le_bytes());
    bytes.extend_from_slice(&[1, 2, 3]);
    fs::write(&take, &bytes).unwrap();
    assert_eq!(wavfix::repair(&take).unwrap(), 12000);
    let back = decode_file(&take).unwrap();
    assert_eq!(back.frames(), 12000);
    assert_eq!(back.samples, a.samples);
    // Committing moves it into audio/ under its hash.
    let proj = tmp.path().to_path_buf();
    let im = import::commit_take(&proj, &take, "Take 1").unwrap();
    assert!(!take.exists() && proj.join(&im.asset.file).is_file());
    assert_eq!(im.asset.origin.kind, "recording");
    assert!(wavfix::repair(&tmp.path().join("missing.wav")).is_err());
}

#[test]
fn ffmpeg_never_gets_a_url_and_always_gets_the_safety_flags() {
    for bad in ["http://example.com/a.mp3", "https://x/y", "rtmp://live", "tcp:1.2.3.4:5", "concat:a|b", "ftp://f", "file://x", "pipe:0"] {
        assert!(looks_like_url(bad), "{bad}");
        assert!(ffmpeg::encode_args(Path::new(bad), Path::new("/tmp/o.mp3"), ExportFormat::Mp3).is_err(), "{bad} refused as input");
        assert!(ffmpeg::encode_args(Path::new("/tmp/i.wav"), Path::new(bad), ExportFormat::Mp3).is_err(), "{bad} refused as output");
        assert!(ffmpeg::decode_args(Path::new(bad), Path::new("/tmp/o.wav")).is_err());
    }
    for ok in ["C:\\Users\\me\\mix.wav", "/home/me/mix.wav", "relative/mix.wav", "D:/x.wav"] {
        assert!(!looks_like_url(ok), "{ok}");
    }
    let a = ffmpeg::encode_args(Path::new("/tmp/i.wav"), Path::new("/tmp/o.opus"), ExportFormat::Opus).unwrap();
    let s: Vec<String> = a.iter().map(|x| x.to_string_lossy().into_owned()).collect();
    let i = s.iter().position(|x| x == "-i").unwrap();
    let wl = s.iter().position(|x| x == "-protocol_whitelist").unwrap();
    assert!(wl < i && s[wl + 1] == "file,pipe", "whitelist comes before the input");
    assert!(s.contains(&"-y".to_string()) && s.contains(&"-nostdin".to_string()));
    assert!(s.contains(&"libopus".to_string()));
    assert!(ffmpeg::codec_args(ExportFormat::Wav24).is_err());
}

#[test]
fn ffmpeg_export_and_import_when_available() {
    let Some(ff) = ffmpeg::find(None) else {
        eprintln!("ffmpeg not on PATH; skipping the live FFmpeg check");
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let a = stereo_test_tone();
    let formats = ff.export_formats();
    for f in formats {
        let out = tmp.path().join(format!("mix.{}", f.extension()));
        export(&a, &out, f, Some(&ff)).unwrap();
        assert!(fs::metadata(&out).unwrap().len() > 100, "{} written", f.label());
        // Opus is read back through FFmpeg; the rest TekWave's own decoders read natively.
        let back = import::decode_any(&out, Some(&ff)).unwrap();
        assert!(back.seconds() > 0.4 && back.seconds() < 0.6, "{}: {} s", f.label(), back.seconds());
    }
    assert!(fs::read_dir(tmp.path()).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().contains("tekwave-tmp")));
}
