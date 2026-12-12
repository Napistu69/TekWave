use std::fs::File;
use std::path::Path;

use rubato::{Fft, FixedSync, Resampler};
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use tekwave_core::audio::AudioBuffer;

use crate::Result;

/// Decode a whole file to 32-bit float.
pub fn decode_file(path: &Path) -> Result<AudioBuffer> {
    let file = File::open(path).map_err(|e| format!("Could not open {}: {e}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(&ext.to_ascii_lowercase());
    }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut format = symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| format!("{name} is not an audio format TekWave can read on its own ({e})."))?;
    let track = format.default_track(TrackType::Audio).ok_or_else(|| format!("{name} has no audio track."))?;
    let track_id = track.id;
    let params = track.codec_params.as_ref().and_then(|c| c.audio()).ok_or_else(|| format!("{name}: unknown audio codec."))?.clone();
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(|e| format!("{name}: this codec is not supported ({e})."))?;
    let mut samples: Vec<f32> = Vec::new();
    let mut chunk: Vec<f32> = Vec::new();
    let mut rate = params.sample_rate.unwrap_or(0);
    let mut channels = params.channels.as_ref().map(|c| c.count()).unwrap_or(0);
    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(format!("{name}: could not read the file ({e}).")),
        };
        if packet.track_id != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buf) => {
                let spec = buf.spec();
                rate = spec.rate();
                channels = spec.channels().count();
                chunk.resize(buf.samples_interleaved(), 0.0);
                buf.copy_to_slice_interleaved(&mut chunk);
                samples.extend_from_slice(&chunk);
            }
            Err(SymError::DecodeError(_)) => continue,
            Err(e) => return Err(format!("{name}: decoding stopped ({e}).")),
        }
    }
    if channels == 0 || rate == 0 {
        return Err(format!("{name}: could not tell the sample rate or channels."));
    }
    let frames = samples.len() / channels;
    samples.truncate(frames * channels);
    if frames == 0 {
        return Err(format!("{name} contains no audio."));
    }
    // TekWave works in mono or stereo; more channels are folded down to stereo.
    let audio = AudioBuffer::new(rate, channels as u16, samples);
    Ok(if channels > 2 { fold_to_stereo(&audio) } else { audio })
}

/// Fold 3+ channels to stereo: even channels left, odd channels right, averaged.
pub fn fold_to_stereo(a: &AudioBuffer) -> AudioBuffer {
    let c = a.channels as usize;
    let mut out = Vec::with_capacity(a.frames() * 2);
    for f in a.samples.chunks_exact(c) {
        let (mut l, mut r, mut nl, mut nr) = (0.0, 0.0, 0, 0);
        for (i, v) in f.iter().enumerate() {
            if i % 2 == 0 {
                l += v;
                nl += 1;
            } else {
                r += v;
                nr += 1;
            }
        }
        out.push(l / nl.max(1) as f32);
        out.push(r / nr.max(1) as f32);
    }
    AudioBuffer::new(a.rate, 2, out)
}

/// Resample to a new rate (offline, high quality). Same rate returns a copy.
pub fn conform(audio: &AudioBuffer, rate: u32) -> Result<AudioBuffer> {
    if audio.rate == rate {
        return Ok(audio.clone());
    }
    let ch = audio.channels as usize;
    let frames = audio.frames();
    let mut r = Fft::<f32>::new(audio.rate as usize, rate as usize, 1024, ch, FixedSync::Input).map_err(|e| format!("Resampler: {e}"))?;
    let input = rubato::audioadapter_buffers::direct::InterleavedSlice::new(&audio.samples, ch, frames).map_err(|e| format!("Resampler: {e}"))?;
    let out = r.process_all(&input, frames, None).map_err(|e| format!("Resampler: {e}"))?;
    Ok(AudioBuffer::new(rate, audio.channels, out.take_data()))
}
