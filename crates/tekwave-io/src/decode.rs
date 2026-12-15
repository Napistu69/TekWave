//! Decoding any supported file to 32-bit float, with permissively licensed decoders only:
//! WAV/RF64 and AIFF/AIFF-C (our own reader, pcm.rs), FLAC (claxon, Apache-2.0), MP3 (nanomp3,
//! MIT OR Apache-2.0), Ogg Vorbis (lewton, MIT OR Apache-2.0), AAC in M4A/MP4 or ADTS .aac
//! (aac-decoder, MIT) and Apple Lossless in M4A (alac, MIT OR Apache-2.0; our own MP4 reader).
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use rubato::{Fft, FixedSync, Resampler};
use tekwave_core::audio::AudioBuffer;

use crate::{mp4, pcm, Result};

/// What a file holds, told from its first bytes (never from the name alone).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Container {
    Wav,
    Aiff,
    Flac,
    Ogg,
    Mp4,
    Adts,
    Mp3,
}

/// Size of an ID3v2 tag at the start of b (0 if none).
fn id3_len(b: &[u8]) -> usize {
    if b.len() >= 10 && &b[0..3] == b"ID3" {
        let s = ((b[6] as usize & 0x7F) << 21) | ((b[7] as usize & 0x7F) << 14) | ((b[8] as usize & 0x7F) << 7) | (b[9] as usize & 0x7F);
        10 + s + if b[5] & 0x10 != 0 { 10 } else { 0 }
    } else {
        0
    }
}

/// Tell the container from the head of the file (after any ID3 tag).
pub fn sniff(head: &[u8]) -> Option<Container> {
    if head.len() >= 12 && (&head[0..4] == b"RIFF" || &head[0..4] == b"RF64" || &head[0..4] == b"BW64") && &head[8..12] == b"WAVE" {
        return Some(Container::Wav);
    }
    if head.len() >= 12 && &head[0..4] == b"FORM" && (&head[8..12] == b"AIFF" || &head[8..12] == b"AIFC") {
        return Some(Container::Aiff);
    }
    if head.len() >= 4 && &head[0..4] == b"fLaC" {
        return Some(Container::Flac);
    }
    if head.len() >= 4 && &head[0..4] == b"OggS" {
        return Some(Container::Ogg);
    }
    if head.len() >= 8 && &head[4..8] == b"ftyp" {
        return Some(Container::Mp4);
    }
    if head.len() >= 2 && head[0] == 0xFF && head[1] & 0xF6 == 0xF0 {
        return Some(Container::Adts);
    }
    if head.len() >= 2 && head[0] == 0xFF && head[1] & 0xE0 == 0xE0 {
        return Some(Container::Mp3);
    }
    None
}

/// Decode a whole file to 32-bit float.
pub fn decode_file(path: &Path) -> Result<AudioBuffer> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let file = File::open(path).map_err(|e| format!("Could not open {}: {e}", path.display()))?;
    let mut f = BufReader::with_capacity(1 << 16, file);
    let mut head = vec![0u8; 64];
    let n = read_head(&mut f, &mut head).map_err(|e| format!("Could not read {name}: {e}"))?;
    head.truncate(n);
    let mut skip = id3_len(&head) as u64;
    if skip > 0 {
        f.seek(SeekFrom::Start(skip)).map_err(|e| e.to_string())?;
        head.resize(64, 0);
        let n = read_head(&mut f, &mut head).map_err(|e| e.to_string())?;
        head.truncate(n);
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let kind = match sniff(&head) {
        Some(k) => k,
        // MP3 files sometimes start with junk before the first frame; the MP3 reader scans for it.
        None if ext == "mp3" => Container::Mp3,
        None => return Err(format!("{name} is not an audio format TekWave can read on its own.")),
    };
    if kind == Container::Mp3 || kind == Container::Adts {
        skip = 0; // these readers skip tags themselves (or we do it below)
    }
    f.seek(SeekFrom::Start(skip)).map_err(|e| e.to_string())?;
    let (rate, channels, samples) = match kind {
        Container::Wav => {
            let l = pcm::wav_layout(&mut f, &name)?;
            (l.rate, l.channels, pcm::read_samples(&mut f, &l, &name)?)
        }
        Container::Aiff => {
            let l = pcm::aiff_layout(&mut f, &name)?;
            (l.rate, l.channels, pcm::read_samples(&mut f, &l, &name)?)
        }
        Container::Flac => decode_flac(f, &name)?,
        Container::Ogg => decode_vorbis(f, &name)?,
        Container::Mp3 => decode_mp3(f, &name)?,
        Container::Adts => decode_adts(f, &name)?,
        Container::Mp4 => decode_mp4(f, &name)?,
    };
    finish(&name, rate, channels, samples)
}

fn read_head(f: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut got = 0;
    while got < buf.len() {
        match f.read(&mut buf[got..])? {
            0 => break,
            n => got += n,
        }
    }
    Ok(got)
}

fn finish(name: &str, rate: u32, channels: usize, mut samples: Vec<f32>) -> Result<AudioBuffer> {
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

type Decoded = (u32, usize, Vec<f32>);

fn decode_flac(f: BufReader<File>, name: &str) -> Result<Decoded> {
    let mut r = claxon::FlacReader::new(f).map_err(|e| format!("{name}: this FLAC file could not be read ({e})."))?;
    let info = r.streaminfo();
    let channels = info.channels as usize;
    let scale = 1.0 / (1u64 << (info.bits_per_sample - 1)) as f64;
    // The header's length is only a hint (a damaged file can claim anything).
    let mut out = Vec::with_capacity((info.samples.unwrap_or(0) as usize).saturating_mul(channels).min(1 << 24));
    let mut blocks = r.blocks();
    let mut buf = Vec::new();
    loop {
        match blocks.read_next_or_eof(buf) {
            Ok(Some(block)) => {
                for i in 0..block.duration() {
                    for c in 0..block.channels() {
                        out.push((block.sample(c, i) as f64 * scale) as f32);
                    }
                }
                buf = block.into_buffer();
            }
            Ok(None) => break,
            // A damaged tail keeps everything decoded before it.
            Err(_) if !out.is_empty() => break,
            Err(e) => return Err(format!("{name}: decoding stopped ({e}).")),
        }
    }
    Ok((info.sample_rate, channels, out))
}

fn decode_vorbis(f: BufReader<File>, name: &str) -> Result<Decoded> {
    use lewton::inside_ogg::OggStreamReader;
    use lewton::samples::InterleavedSamples;
    let mut r = OggStreamReader::new(f).map_err(|e| format!("{name}: only Ogg Vorbis can be read on its own; this Ogg file could not be read ({e})."))?;
    let rate = r.ident_hdr.audio_sample_rate;
    let channels = r.ident_hdr.audio_channels as usize;
    let mut out = Vec::new();
    let mut last_gp: Option<u64> = None;
    loop {
        match r.read_dec_packet_generic::<InterleavedSamples<f32>>() {
            Ok(Some(p)) => {
                out.extend_from_slice(&p.samples);
                last_gp = r.get_last_absgp().or(last_gp);
            }
            Ok(None) => break,
            Err(_) if !out.is_empty() => break,
            Err(e) => return Err(format!("{name}: decoding stopped ({e}).")),
        }
    }
    // The last page's granule position is the true length; the final packet is padded past it.
    if let Some(gp) = last_gp {
        let end = (gp as usize).saturating_mul(channels);
        if channels > 0 && end < out.len() {
            out.truncate(end);
        }
    }
    Ok((rate, channels, out))
}

fn decode_mp3(mut f: BufReader<File>, name: &str) -> Result<Decoded> {
    let mut data = Vec::new();
    f.read_to_end(&mut data).map_err(|e| format!("Could not read {name}: {e}"))?;
    let mut r = nanomp3::SliceReader::<f32>::new(&data);
    let mut out = Vec::new();
    let mut buf = vec![0f32; 1152 * 2 * 8];
    loop {
        let n = r.read(&mut buf).map_err(|e| format!("{name}: decoding stopped ({e:?})."))?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
    }
    let channels = r.channels().map(|c| c as usize).unwrap_or(0);
    Ok((r.sample_rate(), channels, out))
}

fn decode_adts(mut f: BufReader<File>, name: &str) -> Result<Decoded> {
    use aac_decoder::adts::Frame;
    let mut data = Vec::new();
    f.read_to_end(&mut data).map_err(|e| format!("Could not read {name}: {e}"))?;
    let mut p = id3_len(&data);
    let mut dec: Option<aac_decoder::Decoder> = None;
    let (mut rate, mut channels, mut out) = (0u32, 0usize, Vec::new());
    while p + 7 <= data.len() {
        let frame = match Frame::parse(&data[p..]) {
            Ok(fr) => fr,
            Err(_) if !out.is_empty() => break,
            Err(e) => return Err(format!("{name}: this AAC file could not be read ({e:?}).")),
        };
        let len = frame.header().frame_length();
        if len == 0 {
            break;
        }
        let d = dec.get_or_insert_with(|| aac_decoder::Decoder::from_adts(frame.header()));
        match d.decode_adts(&frame) {
            Ok(s) => {
                rate = s.sample_rate();
                channels = s.channels();
                out.extend_from_slice(s.interleaved());
            }
            Err(_) if !out.is_empty() => {}
            Err(e) => return Err(format!("{name}: decoding stopped ({e:?}).")),
        }
        p += len;
    }
    Ok((rate, channels, out))
}

fn decode_mp4(mut f: BufReader<File>, name: &str) -> Result<Decoded> {
    let moov = mp4::find_moov(&mut f).map_err(|e| format!("Could not read {name}: {e}"))?.ok_or_else(|| format!("{name}: the file's index (moov) is missing or damaged."))?;
    let track = mp4::parse_moov(&moov, name)?;
    let mut packet = Vec::new();
    let file_len = f.get_ref().metadata().map(|m| m.len()).unwrap_or(0);
    let read_packet = |f: &mut BufReader<File>, off: u64, size: u32, buf: &mut Vec<u8>| -> Result<()> {
        if off.saturating_add(size as u64) > file_len {
            return Err(format!("{name}: the audio data is cut short."));
        }
        buf.resize(size as usize, 0);
        f.seek(SeekFrom::Start(off)).map_err(|e| e.to_string())?;
        f.read_exact(buf).map_err(|_| format!("{name}: the audio data is cut short."))
    };
    let (rate, channels, mut out) = match &track.codec {
        mp4::Mp4Codec::Aac(asc) => {
            let cfg = aac_decoder::AudioSpecificConfig::parse(asc).map_err(|e| format!("{name}: unreadable AAC settings ({e:?})."))?;
            let mut d = aac_decoder::Decoder::new(&cfg);
            let (mut rate, mut channels, mut out) = (0u32, 0usize, Vec::new());
            for &(off, size) in &track.packets {
                if read_packet(&mut f, off, size, &mut packet).is_err() && !out.is_empty() {
                    break;
                }
                match d.decode(&packet) {
                    Ok(s) => {
                        rate = s.sample_rate();
                        channels = s.channels();
                        out.extend_from_slice(s.interleaved());
                    }
                    Err(_) if !out.is_empty() => {}
                    Err(e) => return Err(format!("{name}: decoding stopped ({e:?}).")),
                }
            }
            (rate, channels, out)
        }
        mp4::Mp4Codec::Alac(cookie) => {
            let info = alac::StreamInfo::from_cookie(cookie).map_err(|e| format!("{name}: unreadable Apple Lossless settings ({e:?})."))?;
            let channels = info.channels() as usize;
            let rate = info.sample_rate();
            let bits = info.bit_depth() as u32;
            let mut d = alac::Decoder::new(info);
            let mut buf = vec![0i32; d.stream_info().max_samples_per_packet() as usize];
            let mut out = Vec::new();
            // Samples come left-justified in i32 whatever the bit depth.
            let scale = 1.0 / 2147483648.0f64;
            let _ = bits;
            for &(off, size) in &track.packets {
                if read_packet(&mut f, off, size, &mut packet).is_err() && !out.is_empty() {
                    break;
                }
                match d.decode_packet(&packet, &mut buf) {
                    Ok(s) => out.extend(s.iter().map(|&v| (v as f64 * scale) as f32)),
                    Err(_) if !out.is_empty() => {}
                    Err(e) => return Err(format!("{name}: decoding stopped ({e:?}).")),
                }
            }
            (rate, channels, out)
        }
    };
    // Apply the edit list: drop the encoder delay and the padding at the end.
    if channels > 0 && track.media_timescale > 0 && rate > 0 {
        let conv = |t: u64| (t as u128 * rate as u128 / track.media_timescale as u128) as usize;
        let start = conv(track.skip).min(out.len() / channels);
        let end = track.play.map(|pl| (start + conv(pl)).min(out.len() / channels)).unwrap_or(out.len() / channels);
        out.truncate(end * channels);
        out.drain(..start * channels);
    }
    Ok((rate, channels, out))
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
