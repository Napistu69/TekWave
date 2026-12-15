use tekwave_core::audio::AudioBuffer;
use tekwave_dsp::duck::{auto_duck, gain_curve, talk_regions, Duck};

const R: u32 = 48000;

fn db(x: f32) -> f32 {
    20.0 * x.abs().log10()
}

/// Voice: silence 0-2 s, talk 2-4 s, a 0.3 s breath, talk 4.3-5 s, silence to 10 s, talk 10-11 s.
fn voice() -> Vec<f32> {
    let talk = |f: usize| matches!(f, 96000..=191999 | 206400..=239999 | 480000..=527999);
    (0..12 * R as usize).map(|f| if talk(f) { 0.3 * (f as f32 * 0.05).sin() } else { 0.0 }).collect()
}

#[test]
fn finds_talk_and_bridges_short_breaths() {
    let d = Duck::default(); // min pause 1 s bridges the 0.3 s breath, not the 5 s silence
    assert_eq!(talk_regions(&voice(), R, &d), vec![(96000, 240000), (480000, 528000)]);
    let tight = Duck { min_pause_ms: 100.0, ..d };
    assert_eq!(talk_regions(&voice(), R, &tight).len(), 3);
}

#[test]
fn music_is_lowered_by_exactly_duck_db_with_ramps_either_side() {
    let d = Duck { duck_db: -12.0, fade_down_ms: 500.0, fade_up_ms: 250.0, ..Duck::default() };
    let mut music = AudioBuffer::new(R, 2, vec![0.5; 2 * 12 * R as usize]);
    assert_eq!(auto_duck(&mut music, &voice(), &d), 2);
    let at = |f: usize| db(music.samples[2 * f] / 0.5);
    assert!(at(48000).abs() < 1e-6, "well before the talk: untouched");
    assert!((at(96000) + 12.0).abs() < 1e-4 && (at(200000) + 12.0).abs() < 1e-4, "during talk and the bridged breath: -12 dB");
    assert!((at(96000 - 12000) + 6.0).abs() < 0.01, "half way down the 0.5 s ramp: -6 dB");
    assert!(at(96000 - 24001).abs() < 1e-6, "the ramp starts 0.5 s before the talk");
    assert!((at(240000 + 6000) + 6.0).abs() < 0.01, "half way up the 0.25 s ramp: -6 dB");
    assert!(at(240000 + 12000).abs() < 1e-6, "back to full 0.25 s after the talk");
    assert_eq!(music.samples[2 * 200000], music.samples[2 * 200000 + 1], "both channels the same");
    // Monotone ramps: no clicks from steps the wrong way.
    let c = gain_curve(&[(96000, 240000)], 300000, R, &d);
    assert!(c[72000..96000].windows(2).all(|w| w[1] <= w[0]));
    assert!(c[240000..252000].windows(2).all(|w| w[1] >= w[0]));
}

#[test]
fn silent_control_leaves_music_alone_and_overlapping_ramps_take_the_lower_gain() {
    let mut music = AudioBuffer::new(R, 1, vec![0.25; R as usize]);
    let before = music.clone();
    assert_eq!(auto_duck(&mut music, &vec![0.0; R as usize], &Duck::default()), 0);
    assert_eq!(music.samples, before.samples);
    let d = Duck { duck_db: -20.0, fade_down_ms: 1000.0, fade_up_ms: 1000.0, ..Duck::default() };
    let c = gain_curve(&[(0, 1000), (60000, 61000)], 61000, R, &d);
    // At frame 20000 the first stretch's ramp up says -12.08 dB and the second's ramp down -3.33 dB.
    let up = -20.0 * (1.0 - 19001.0 / 48001.0);
    assert!((c[20000] - up).abs() < 1e-4, "overlapping ramps: the lower one wins ({})", c[20000]);
    assert!(c.iter().all(|v| *v <= 0.0 && *v >= -20.0));
}
