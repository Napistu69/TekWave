use std::path::{Path, PathBuf};

use tekwave_core::audio::AudioBuffer;
use tekwave_core::store::atomic_write;

use crate::Result;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Wav16,
    Wav24,
    Wav32f,
    Flac16,
    Flac24,
    Mp3,
    Opus,
    Ogg,
    M4a,
}

impl ExportFormat {
    pub const ALL: [ExportFormat; 9] = [ExportFormat::Wav16, ExportFormat::Wav24, ExportFormat::Wav32f, ExportFormat::Flac16, ExportFormat::Flac24, ExportFormat::Mp3, ExportFormat::Opus, ExportFormat::Ogg, ExportFormat::M4a];

    pub fn id(self) -> &'static str {
        match self {
            ExportFormat::Wav16 => "wav16",
            ExportFormat::Wav24 => "wav24",
            ExportFormat::Wav32f => "wav32f",
            ExportFormat::Flac16 => "flac16",
            ExportFormat::Flac24 => "flac24",
            ExportFormat::Mp3 => "mp3",
            ExportFormat::Opus => "opus",
            ExportFormat::Ogg => "ogg",
            ExportFormat::M4a => "m4a",
        }
    }

    pub fn parse(s: &str) -> Option<ExportFormat> {
        let s = s.trim().to_ascii_lowercase();
        let s = match s.as_str() {
            "wav" => "wav24",
            "flac" => "flac24",
            "wav32" | "float" => "wav32f",
            "aac" => "m4a",
            "vorbis" => "ogg",
            other => other,
        };
        ExportFormat::ALL.into_iter().find(|f| f.id() == s)
    }

    /// Guess from an output file's extension (WAV and FLAC default to 24-bit).
    pub fn from_path(p: &Path) -> Option<ExportFormat> {
        ExportFormat::parse(p.extension()?.to_str()?)
    }

    pub fn extension(self) -> &'static str {
        match self {
            ExportFormat::Wav16 | ExportFormat::Wav24 | ExportFormat::Wav32f => "wav",
            ExportFormat::Flac16 | ExportFormat::Flac24 => "flac",
            ExportFormat::Mp3 => "mp3",
            ExportFormat::Opus => "opus",
            ExportFormat::Ogg => "ogg",
            ExportFormat::M4a => "m4a",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ExportFormat::Wav16 => "WAV 16-bit",
            ExportFormat::Wav24 => "WAV 24-bit",
            ExportFormat::Wav32f => "WAV 32-bit float",
            ExportFormat::Flac16 => "FLAC 16-bit",
            ExportFormat::Flac24 => "FLAC 24-bit",
            ExportFormat::Mp3 => "MP3 (192 kbps, needs FFmpeg)",
            ExportFormat::Opus => "Opus (128 kbps, needs FFmpeg)",
            ExportFormat::Ogg => "Ogg Vorbis (needs FFmpeg)",
            ExportFormat::M4a => "M4A / AAC (192 kbps, needs FFmpeg)",
        }
    }

    pub fn needs_ffmpeg(self) -> bool {
        matches!(self, ExportFormat::Mp3 | ExportFormat::Opus | ExportFormat::Ogg | ExportFormat::M4a)
    }
}

/// Write audio to path in the chosen format. Built-in formats are written atomically; the
/// FFmpeg formats need ffmpeg (from crate::ffmpeg::find).
pub fn export(audio: &AudioBuffer, path: &Path, format: ExportFormat, ffmpeg: Option<&crate::ffmpeg::Ffmpeg>) -> Result<()> {
    export_with(audio, path, format, ffmpeg, Dither::Tpdf)
}

/// export with a chosen dither for the 16- and 24-bit formats (float and FFmpeg formats ignore it).
pub fn export_with(audio: &AudioBuffer, path: &Path, format: ExportFormat, ffmpeg: Option<&crate::ffmpeg::Ffmpeg>, dither: Dither) -> Result<()> {
    match format {
        ExportFormat::Wav16 => atomic_write(path, &wav_bytes_with(audio, 16, dither)?).map_err(|e| e.to_string()),
        ExportFormat::Wav24 => atomic_write(path, &wav_bytes_with(audio, 24, dither)?).map_err(|e| e.to_string()),
        ExportFormat::Wav32f => atomic_write(path, &wav_bytes(audio, 32, true)?).map_err(|e| e.to_string()),
        ExportFormat::Flac16 => atomic_write(path, &flac_bytes_with(audio, 16, dither)?).map_err(|e| e.to_string()),
        ExportFormat::Flac24 => atomic_write(path, &flac_bytes_with(audio, 24, dither)?).map_err(|e| e.to_string()),
        _ => {
            let ff = ffmpeg.ok_or("This format needs FFmpeg. Install FFmpeg or set its path in Settings, or export WAV or FLAC.")?;
            let tmp_wav = temp_beside(path, "wav");
            atomic_write(&tmp_wav, &wav_bytes(audio, 32, true)?).map_err(|e| e.to_string())?;
            let res = ff.encode(&tmp_wav, path, format);
            let _ = std::fs::remove_file(&tmp_wav);
            res
        }
    }
}

pub(crate) fn temp_beside(path: &Path, ext: &str) -> PathBuf {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "export".into());
    dir.join(format!(".{stem}.tekwave-tmp-{}.{ext}", std::process::id()))
}

/// How float audio is rounded to 16 or 24 bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dither {
    /// Plain rounding (only for audio that is already on the integer grid).
    None,
    /// Triangular (TPDF) noise of +/- 1 LSB: the rounding error becomes steady, signal-free hiss.
    #[default]
    Tpdf,
    /// TPDF with second-order error feedback, noise transfer (1 - z^-1)^2 (Lipshitz, Vanderkooy
    /// and Wannamaker, JAES 1991): the hiss is pushed up toward the top of the band, where the
    /// ear is least sensitive, and is much quieter in the low and middle range.
    Shaped,
}

impl Dither {
    pub const ALL: [Dither; 3] = [Dither::None, Dither::Tpdf, Dither::Shaped];
    pub fn id(self) -> &'static str {
        match self {
            Dither::None => "none",
            Dither::Tpdf => "tpdf",
            Dither::Shaped => "shaped",
        }
    }
    pub fn parse(s: &str) -> Option<Dither> {
        let s = s.trim().to_ascii_lowercase();
        Dither::ALL.into_iter().find(|d| d.id() == s)
    }
}

/// Triangular (TPDF) dither noise of +/- 1 LSB, from a fixed-seed generator so exports are repeatable.
struct Noise(u64);

impl Noise {
    fn next_unit(&mut self) -> f64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545F4914F6CDD1D) >> 11) as f64 / (1u64 << 53) as f64
    }
    fn tpdf(&mut self) -> f64 {
        self.next_unit() - self.next_unit()
    }
}

/// Float samples to integers with TPDF dither, clamped to full scale.
pub fn to_int(samples: &[f32], bits: u16) -> Vec<i32> {
    to_int_with(samples, bits, 1, Dither::Tpdf)
}

/// Interleaved float samples to integers with the chosen dither, clamped to full scale. Noise
/// shaping keeps its error memory per channel.
pub fn to_int_with(samples: &[f32], bits: u16, channels: u16, dither: Dither) -> Vec<i32> {
    let max = ((1i64 << (bits - 1)) - 1) as f64;
    let min = -((1i64 << (bits - 1)) as f64);
    let ch = channels.max(1) as usize;
    let mut d = Noise(0x9E3779B97F4A7C15);
    let mut err = vec![[0.0f64; 2]; ch];
    samples
        .iter()
        .enumerate()
        .map(|(i, &s)| {
            let x = s as f64 * max;
            match dither {
                Dither::None => x.round().clamp(min, max) as i32,
                Dither::Tpdf => (x + d.tpdf()).round().clamp(min, max) as i32,
                Dither::Shaped => {
                    let e = &mut err[i % ch];
                    let v = x - (2.0 * e[0] - e[1]);
                    let q = (v + d.tpdf()).round().clamp(min, max);
                    // Clipping makes a huge error; cap it so the loop settles instead of ringing.
                    *e = [(q - v).clamp(-4.0, 4.0), e[0]];
                    q as i32
                }
            }
        })
        .collect()
}

pub fn wav_bytes(audio: &AudioBuffer, bits: u16, float: bool) -> Result<Vec<u8>> {
    if float {
        write_wav(audio, bits, true, Dither::Tpdf)
    } else {
        wav_bytes_with(audio, bits, Dither::Tpdf)
    }
}

pub fn wav_bytes_with(audio: &AudioBuffer, bits: u16, dither: Dither) -> Result<Vec<u8>> {
    write_wav(audio, bits, false, dither)
}

fn write_wav(audio: &AudioBuffer, bits: u16, float: bool, dither: Dither) -> Result<Vec<u8>> {
    let spec = hound::WavSpec { channels: audio.channels, sample_rate: audio.rate, bits_per_sample: bits, sample_format: if float { hound::SampleFormat::Float } else { hound::SampleFormat::Int } };
    let mut cur = std::io::Cursor::new(Vec::with_capacity(audio.samples.len() * (bits as usize / 8) + 64));
    {
        let mut w = hound::WavWriter::new(&mut cur, spec).map_err(|e| format!("WAV: {e}"))?;
        if float {
            for &s in &audio.samples {
                w.write_sample(s).map_err(|e| format!("WAV: {e}"))?;
            }
        } else {
            for s in to_int_with(&audio.samples, bits, audio.channels, dither) {
                w.write_sample(s).map_err(|e| format!("WAV: {e}"))?;
            }
        }
        w.finalize().map_err(|e| format!("WAV: {e}"))?;
    }
    Ok(cur.into_inner())
}

pub fn flac_bytes(audio: &AudioBuffer, bits: u16) -> Result<Vec<u8>> {
    flac_bytes_with(audio, bits, Dither::Tpdf)
}

pub fn flac_bytes_with(audio: &AudioBuffer, bits: u16, dither: Dither) -> Result<Vec<u8>> {
    use flacenc::component::BitRepr;
    use flacenc::error::Verify;
    let ints = to_int_with(&audio.samples, bits, audio.channels, dither);
    let config = flacenc::config::Encoder::default().into_verified().map_err(|e| format!("FLAC settings: {e:?}"))?;
    let source = flacenc::source::MemSource::from_samples(&ints, audio.channels as usize, bits as usize, audio.rate as usize);
    let stream = flacenc::encode_with_fixed_block_size(&config, source, config.block_size).map_err(|e| format!("FLAC: {e:?}"))?;
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream.write(&mut sink).map_err(|e| format!("FLAC: {e:?}"))?;
    let mut bytes = sink.as_slice().to_vec();
    // This is a fixed-block-size stream, and the FLAC spec says STREAMINFO's minimum block size
    // excludes the short last block. The encoder records the last block's size there, which makes
    // some decoders treat the file as variable-block and refuse it, so set minimum = maximum.
    if bytes.len() > 12 && &bytes[0..4] == b"fLaC" && bytes[4] & 0x7f == 0 {
        let (min, max) = (8usize, 10usize);
        let m = [bytes[max], bytes[max + 1]];
        bytes[min..min + 2].copy_from_slice(&m);
    }
    Ok(bytes)
}
