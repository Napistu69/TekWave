//! Every format TekWave reads on its own, decoded from small files made from one known tone
//! (scripts/make_decode_fixtures.sh). Lossless formats must match the reference within their
//! quantisation step; lossy ones must keep the tone (signal-to-noise) and the length.
use std::path::PathBuf;

use tekwave_core::audio::AudioBuffer;
use tekwave_io::decode::{sniff, Container};
use tekwave_io::decode_file;

const FRAMES: usize = 11025; // 0.25 s at 44.1 kHz

fn fx(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn reference() -> AudioBuffer {
    let r = decode_file(&fx("ref-f32.wav")).unwrap();
    assert_eq!((r.rate, r.channels, r.frames()), (44100, 2, FRAMES));
    // Sanity: the reference really is our tone (left 0.5 at 440 Hz).
    let peak = r.samples.iter().step_by(2).fold(0.0f32, |m, v| m.max(v.abs()));
    assert!((peak - 0.5).abs() < 0.001, "reference peak {peak}");
    r
}

/// Signal-to-noise ratio in dB of b against a, with b shifted by lag frames.
fn snr_db(a: &AudioBuffer, b: &AudioBuffer, lag: usize) -> f64 {
    let n = a.frames().min(b.frames().saturating_sub(lag));
    let (mut sig, mut err) = (0f64, 0f64);
    for i in 200..n.saturating_sub(200) {
        for c in 0..2 {
            let x = a.samples[i * 2 + c] as f64;
            let y = b.samples[(i + lag) * 2 + c] as f64;
            sig += x * x;
            err += (x - y) * (x - y);
        }
    }
    10.0 * (sig / err.max(1e-30)).log10()
}

fn best_snr(a: &AudioBuffer, b: &AudioBuffer, max_lag: usize) -> (f64, usize) {
    (0..=max_lag).map(|l| (snr_db(a, b, l), l)).fold((f64::MIN, 0), |m, x| if x.0 > m.0 { x } else { m })
}

#[test]
fn lossless_formats_match_the_reference() {
    let r = reference();
    // (file, worst allowed sample error)
    let cases: [(&str, f32); 13] = [
        ("pcm-u8.wav", 1.0 / 128.0),
        ("pcm-s16.wav", 1.0 / 32768.0),
        ("pcm-s16-rf64.wav", 1.0 / 32768.0),
        ("pcm-s24.wav", 1.0 / 8388608.0),
        ("pcm-s32.wav", 1e-7),
        ("pcm-f64.wav", 1e-7),
        ("s16.aiff", 1.0 / 32768.0),
        ("s24.aiff", 1.0 / 8388608.0),
        ("f32.aifc", 0.0),
        ("s16.flac", 1.0 / 32768.0),
        ("s24.flac", 1.0 / 8388608.0),
        ("alac16.m4a", 1.0 / 32768.0),
        ("alac24.m4a", 1.0 / 8388608.0),
    ];
    for (name, tol) in cases {
        let b = decode_file(&fx(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!((b.rate, b.channels, b.frames()), (44100, 2, FRAMES), "{name}");
        let e = r.samples.iter().zip(&b.samples).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
        assert!(e <= tol, "{name}: worst error {e} > {tol}");
    }
}

#[test]
fn companded_and_adpcm_wav_keep_the_tone() {
    let r = reference();
    for (name, min_snr) in [("alaw.wav", 30.0), ("mulaw.wav", 30.0), ("ima-adpcm.wav", 20.0), ("ms-adpcm.wav", 20.0)] {
        let b = decode_file(&fx(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!((b.rate, b.channels), (44100, 2), "{name}");
        // ADPCM blocks may pad the last block with a few extra frames.
        assert!(b.frames() >= FRAMES && b.frames() < FRAMES + 2048, "{name}: {} frames", b.frames());
        let snr = snr_db(&r, &b, 0);
        assert!(snr > min_snr, "{name}: SNR {snr:.1} dB");
    }
}

#[test]
fn lossy_formats_keep_the_tone_and_length() {
    let r = reference();
    // (file, allowed lag in frames, allowed extra frames)
    for (name, max_lag, extra) in [("tone.mp3", 0, 0), ("tone.ogg", 0, 0), ("aac.m4a", 0, 0), ("tone.aac", 2048, 2048)] {
        let b = decode_file(&fx(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!((b.rate, b.channels), (44100, 2), "{name}");
        assert!(b.frames() >= FRAMES && b.frames() <= FRAMES + extra, "{name}: {} frames", b.frames());
        let (snr, lag) = best_snr(&r, &b, max_lag);
        assert!(snr > 20.0, "{name}: SNR {snr:.1} dB at lag {lag}");
    }
}

#[test]
fn unsupported_formats_say_so_plainly() {
    // Opus was never read without FFmpeg; it still points to FFmpeg through import.
    let e = decode_file(&fx("opus.ogg")).unwrap_err();
    assert!(e.contains("Ogg Vorbis"), "{e}");
    let tmp = tempfile::tempdir().unwrap();
    let junk = tmp.path().join("junk.wav");
    std::fs::write(&junk, b"this is not audio at all, just text").unwrap();
    assert!(decode_file(&junk).unwrap_err().contains("not an audio format"));
    let empty = tmp.path().join("empty.wav");
    std::fs::write(&empty, b"").unwrap();
    assert!(decode_file(&empty).is_err());
}

#[test]
fn damaged_files_never_panic() {
    // Cut every fixture at many points: decoding must return Ok or a plain error, never panic.
    let tmp = tempfile::tempdir().unwrap();
    for entry in std::fs::read_dir(fx("")).unwrap().flatten() {
        let bytes = std::fs::read(entry.path()).unwrap();
        let name = entry.file_name().to_string_lossy().into_owned();
        for cut in [5, 13, 40, 100, 300, bytes.len() / 3, bytes.len() / 2, bytes.len() - 7] {
            if cut >= bytes.len() {
                continue;
            }
            let p = tmp.path().join(format!("cut-{cut}-{name}"));
            std::fs::write(&p, &bytes[..cut]).unwrap();
            let _ = decode_file(&p);
            // And with flipped bytes in the middle.
            let mut v = bytes.clone();
            for i in (cut..v.len()).step_by(97).take(20) {
                v[i] ^= 0x5A;
            }
            std::fs::write(&p, &v).unwrap();
            let _ = decode_file(&p);
        }
    }
}

#[test]
fn sniffing_uses_the_bytes_not_the_name() {
    assert_eq!(sniff(b"RIFF\0\0\0\0WAVEfmt "), Some(Container::Wav));
    assert_eq!(sniff(b"FORM\0\0\0\0AIFC"), Some(Container::Aiff));
    assert_eq!(sniff(b"fLaC\0\0\0\x22"), Some(Container::Flac));
    assert_eq!(sniff(b"\0\0\0\x20ftypM4A "), Some(Container::Mp4));
    assert_eq!(sniff(&[0xFF, 0xF1, 0x50, 0x80]), Some(Container::Adts));
    assert_eq!(sniff(&[0xFF, 0xFB, 0x90, 0x64]), Some(Container::Mp3));
    // A FLAC file named .wav still opens.
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("really-flac.wav");
    std::fs::copy(fx("s16.flac"), &p).unwrap();
    assert_eq!(decode_file(&p).unwrap().frames(), FRAMES);
}
