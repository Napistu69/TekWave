//! Our own readers for uncompressed and simple compressed audio in WAV (RIFF/RF64) and AIFF/AIFC.
//! Written from the public format descriptions (Microsoft RIFF/WAVE, Apple AIFF/AIFC, ITU-T G.711,
//! IMA ADPCM and Microsoft ADPCM). Files are streamed, never loaded whole.
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};

use crate::Result;

/// How the sample bytes are coded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Codec {
    /// Signed integers (8-bit WAV is unsigned, see unsigned8), little or big endian, bytes per sample.
    Int { bytes: usize, big_endian: bool, unsigned8: bool },
    Float { bytes: usize, big_endian: bool },
    ALaw,
    MuLaw,
    ImaAdpcm { block_align: usize, samples_per_block: usize },
    MsAdpcm { block_align: usize, samples_per_block: usize },
}

/// Where the audio is and how to read it.
#[derive(Clone, Debug)]
pub struct Layout {
    pub rate: u32,
    pub channels: usize,
    pub codec: Codec,
    pub data_start: u64,
    pub data_len: u64,
    /// MS ADPCM coefficient pairs (the 7 standard ones unless the file lists its own).
    pub ms_coefs: Vec<(i32, i32)>,
}

fn le16(b: &[u8]) -> u16 { u16::from_le_bytes([b[0], b[1]]) }
fn le32(b: &[u8]) -> u32 { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) }
fn le64(b: &[u8]) -> u64 { u64::from_le_bytes(b[..8].try_into().unwrap()) }
fn be16(b: &[u8]) -> u16 { u16::from_be_bytes([b[0], b[1]]) }
fn be32(b: &[u8]) -> u32 { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) }

const MS_STD_COEFS: [(i32, i32); 7] = [(256, 0), (512, -256), (0, 0), (192, 64), (240, 0), (460, -208), (392, -232)];

/// Parse a RIFF/WAVE or RF64 header. name is only for messages.
pub fn wav_layout(f: &mut BufReader<File>, name: &str) -> Result<Layout> {
    let file_len = f.get_ref().metadata().map(|m| m.len()).unwrap_or(u64::MAX);
    let mut head = [0u8; 12];
    f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    f.read_exact(&mut head).map_err(|_| format!("{name} is too short to be a WAV file."))?;
    let rf64 = &head[0..4] == b"RF64" || &head[0..4] == b"BW64";
    if !(&head[0..4] == b"RIFF" || rf64) || &head[8..12] != b"WAVE" {
        return Err(format!("{name} is not a WAV file."));
    }
    let mut pos = 12u64;
    let mut fmt: Option<Vec<u8>> = None;
    let mut ds64_data: Option<u64> = None;
    let mut data: Option<(u64, u64)> = None;
    while pos + 8 <= file_len {
        f.seek(SeekFrom::Start(pos)).map_err(|e| e.to_string())?;
        let mut ch = [0u8; 8];
        if f.read_exact(&mut ch).is_err() {
            break;
        }
        let id = [ch[0], ch[1], ch[2], ch[3]];
        let size = le32(&ch[4..8]) as u64;
        let body = pos + 8;
        match &id {
            b"fmt " => {
                let mut v = vec![0u8; size.min(4096) as usize];
                f.read_exact(&mut v).map_err(|_| format!("{name}: the format block is cut short."))?;
                fmt = Some(v);
            }
            b"ds64" if size >= 16 => {
                let mut v = [0u8; 16];
                f.read_exact(&mut v).map_err(|e| e.to_string())?;
                ds64_data = Some(le64(&v[8..16]));
            }
            b"data" => {
                let mut len = if rf64 && size == 0xFFFF_FFFF { ds64_data.unwrap_or(u64::MAX) } else { size };
                // A recording cut short by a crash can claim 0 or more bytes than exist: read what is there.
                if len == 0 || body.saturating_add(len) > file_len {
                    len = file_len.saturating_sub(body);
                }
                data = Some((body, len));
                break;
            }
            _ => {}
        }
        pos = body.saturating_add(size + (size & 1));
    }
    let fmt = fmt.ok_or_else(|| format!("{name}: no format block, so the audio cannot be read."))?;
    let (data_start, data_len) = data.ok_or_else(|| format!("{name} contains no audio."))?;
    if fmt.len() < 16 {
        return Err(format!("{name}: the format block is too short."));
    }
    let mut tag = le16(&fmt[0..2]);
    let channels = le16(&fmt[2..4]) as usize;
    let rate = le32(&fmt[4..8]);
    let block_align = le16(&fmt[12..14]) as usize;
    let bits = le16(&fmt[14..16]) as usize;
    if tag == 0xFFFE && fmt.len() >= 26 {
        tag = le16(&fmt[24..26]);
    }
    if channels == 0 || rate == 0 {
        return Err(format!("{name}: could not tell the sample rate or channels."));
    }
    let ext = if fmt.len() > 18 { &fmt[18..] } else { &[][..] };
    let mut ms_coefs = MS_STD_COEFS.to_vec();
    let codec = match tag {
        1 => {
            // The container size (block_align / channels) decides the scale; valid bits are left-justified.
            let bytes = if block_align >= channels && block_align % channels == 0 { block_align / channels } else { bits.div_ceil(8) };
            if !(1..=4).contains(&bytes) {
                return Err(format!("{name}: {bits}-bit WAV is not supported."));
            }
            Codec::Int { bytes, big_endian: false, unsigned8: bytes == 1 }
        }
        3 => match bits {
            32 => Codec::Float { bytes: 4, big_endian: false },
            64 => Codec::Float { bytes: 8, big_endian: false },
            _ => return Err(format!("{name}: {bits}-bit float WAV is not supported.")),
        },
        6 => Codec::ALaw,
        7 => Codec::MuLaw,
        0x11 => {
            let spb = if ext.len() >= 2 { le16(ext) as usize } else { (block_align - 4 * channels) * 8 / (4 * channels) + 1 };
            if block_align < 4 * channels || spb == 0 {
                return Err(format!("{name}: damaged IMA ADPCM settings."));
            }
            Codec::ImaAdpcm { block_align, samples_per_block: spb }
        }
        2 => {
            if ext.len() < 4 || block_align < 7 * channels {
                return Err(format!("{name}: damaged MS ADPCM settings."));
            }
            let spb = le16(ext) as usize;
            let n = le16(&ext[2..4]) as usize;
            if ext.len() >= 4 + n * 4 && n > 0 {
                ms_coefs = (0..n).map(|i| (le16(&ext[4 + i * 4..]) as i16 as i32, le16(&ext[6 + i * 4..]) as i16 as i32)).collect();
            }
            Codec::MsAdpcm { block_align, samples_per_block: spb }
        }
        t => return Err(format!("{name} uses a WAV codec TekWave cannot read on its own (format tag {t:#06x}).")),
    };
    Ok(Layout { rate, channels, codec, data_start, data_len, ms_coefs })
}

/// IEEE 754 80-bit extended (AIFF sample rate) to f64.
pub fn extended_to_f64(b: &[u8]) -> f64 {
    let sign = if b[0] & 0x80 != 0 { -1.0 } else { 1.0 };
    let exp = (((b[0] & 0x7F) as i32) << 8) | b[1] as i32;
    let mant = u64::from_be_bytes(b[2..10].try_into().unwrap());
    if exp == 0 && mant == 0 {
        return 0.0;
    }
    sign * (mant as f64) * 2f64.powi(exp - 16383 - 63)
}

/// Parse an AIFF or AIFF-C header.
pub fn aiff_layout(f: &mut BufReader<File>, name: &str) -> Result<Layout> {
    let file_len = f.get_ref().metadata().map(|m| m.len()).unwrap_or(u64::MAX);
    let mut head = [0u8; 12];
    f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    f.read_exact(&mut head).map_err(|_| format!("{name} is too short to be an AIFF file."))?;
    let aifc = &head[8..12] == b"AIFC";
    if &head[0..4] != b"FORM" || !(aifc || &head[8..12] == b"AIFF") {
        return Err(format!("{name} is not an AIFF file."));
    }
    let mut pos = 12u64;
    let mut comm: Option<Vec<u8>> = None;
    let mut ssnd: Option<(u64, u64)> = None;
    while pos + 8 <= file_len {
        f.seek(SeekFrom::Start(pos)).map_err(|e| e.to_string())?;
        let mut ch = [0u8; 8];
        if f.read_exact(&mut ch).is_err() {
            break;
        }
        let size = be32(&ch[4..8]) as u64;
        let body = pos + 8;
        match &ch[0..4] {
            b"COMM" => {
                let mut v = vec![0u8; size.min(512) as usize];
                f.read_exact(&mut v).map_err(|_| format!("{name}: the format block is cut short."))?;
                comm = Some(v);
            }
            b"SSND" => {
                let mut v = [0u8; 8];
                f.read_exact(&mut v).map_err(|e| e.to_string())?;
                let offset = be32(&v[0..4]) as u64;
                let start = body + 8 + offset;
                let len = size.saturating_sub(8 + offset).min(file_len.saturating_sub(start));
                ssnd = Some((start, len));
            }
            _ => {}
        }
        pos = body.saturating_add(size + (size & 1));
    }
    let c = comm.ok_or_else(|| format!("{name}: no format block, so the audio cannot be read."))?;
    if c.len() < 18 {
        return Err(format!("{name}: the format block is too short."));
    }
    let channels = be16(&c[0..2]) as usize;
    let bits = be16(&c[6..8]) as usize;
    let rate = extended_to_f64(&c[8..18]).round();
    if channels == 0 || !(1.0..=1_000_000.0).contains(&rate) {
        return Err(format!("{name}: could not tell the sample rate or channels."));
    }
    let comp: [u8; 4] = if aifc && c.len() >= 22 { c[18..22].try_into().unwrap() } else { *b"NONE" };
    let bytes = bits.div_ceil(8);
    let codec = match &comp {
        b"NONE" | b"twos" => Codec::Int { bytes, big_endian: true, unsigned8: false },
        b"sowt" => Codec::Int { bytes, big_endian: false, unsigned8: false },
        b"raw " => Codec::Int { bytes: 1, big_endian: true, unsigned8: true },
        b"fl32" | b"FL32" => Codec::Float { bytes: 4, big_endian: true },
        b"fl64" | b"FL64" => Codec::Float { bytes: 8, big_endian: true },
        b"alaw" | b"ALAW" => Codec::ALaw,
        b"ulaw" | b"ULAW" => Codec::MuLaw,
        other => return Err(format!("{name} uses an AIFF-C codec TekWave cannot read on its own ({}).", String::from_utf8_lossy(other))),
    };
    if let Codec::Int { bytes, .. } = codec {
        if !(1..=4).contains(&bytes) {
            return Err(format!("{name}: {bits}-bit AIFF is not supported."));
        }
    }
    let (data_start, data_len) = ssnd.ok_or_else(|| format!("{name} contains no audio."))?;
    Ok(Layout { rate: rate as u32, channels, codec, data_start, data_len, ms_coefs: Vec::new() })
}

/// G.711 A-law byte to linear (16-bit scale).
pub fn alaw_to_linear(v: u8) -> i32 {
    let a = v ^ 0x55;
    let seg = ((a & 0x70) >> 4) as i32;
    let mut t = ((a & 0x0F) as i32) << 4;
    t = match seg {
        0 => t + 8,
        1 => t + 0x108,
        _ => (t + 0x108) << (seg - 1),
    };
    if a & 0x80 != 0 { t } else { -t }
}

/// G.711 mu-law byte to linear (16-bit scale).
pub fn mulaw_to_linear(v: u8) -> i32 {
    let u = !v;
    let mut t = ((((u & 0x0F) as i32) << 3) + 0x84) << ((u & 0x70) >> 4);
    t -= 0x84;
    if u & 0x80 != 0 { -t } else { t }
}

const IMA_STEPS: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230,
    253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272, 2499, 2749, 3024,
    3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493, 10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086,
    29794, 32767,
];
const IMA_INDEX: [i32; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];

fn ima_step(pred: &mut i32, index: &mut i32, nib: u8) -> i32 {
    let step = IMA_STEPS[*index as usize];
    let mut diff = step >> 3;
    if nib & 4 != 0 { diff += step; }
    if nib & 2 != 0 { diff += step >> 1; }
    if nib & 1 != 0 { diff += step >> 2; }
    if nib & 8 != 0 { *pred -= diff } else { *pred += diff }
    *pred = (*pred).clamp(-32768, 32767);
    *index = (*index + IMA_INDEX[nib as usize]).clamp(0, 88);
    *pred
}

/// Decode one IMA ADPCM block (WAV layout) to interleaved 16-bit values. Returns frames written.
pub fn ima_block(block: &[u8], channels: usize, spb: usize, out: &mut Vec<i32>) -> usize {
    if block.len() < 4 * channels {
        return 0;
    }
    let mut pred = vec![0i32; channels];
    let mut index = vec![0i32; channels];
    let mut chans: Vec<Vec<i32>> = vec![Vec::with_capacity(spb); channels];
    for c in 0..channels {
        let h = &block[c * 4..c * 4 + 4];
        pred[c] = le16(h) as i16 as i32;
        index[c] = (h[2] as i32).clamp(0, 88);
        chans[c].push(pred[c]);
    }
    // After the headers, 4 bytes (8 samples) per channel in turn.
    let body = &block[4 * channels..];
    for group in body.chunks(4 * channels) {
        for c in 0..channels {
            let Some(bytes) = group.get(c * 4..c * 4 + 4) else { continue };
            for b in bytes {
                for nib in [b & 0x0F, b >> 4] {
                    if chans[c].len() < spb {
                        let v = ima_step(&mut pred[c], &mut index[c], nib);
                        chans[c].push(v);
                    }
                }
            }
        }
    }
    let frames = chans.iter().map(|c| c.len()).min().unwrap_or(0);
    for i in 0..frames {
        for c in &chans {
            out.push(c[i]);
        }
    }
    frames
}

const MS_ADAPT: [i32; 16] = [230, 230, 230, 230, 307, 409, 512, 614, 768, 614, 512, 409, 307, 230, 230, 230];

/// Decode one Microsoft ADPCM block to interleaved 16-bit values. Returns frames written.
pub fn ms_block(block: &[u8], channels: usize, spb: usize, coefs: &[(i32, i32)], out: &mut Vec<i32>) -> usize {
    if block.len() < 7 * channels || coefs.is_empty() {
        return 0;
    }
    let mut c1 = vec![0i32; channels];
    let mut c2 = vec![0i32; channels];
    let mut delta = vec![0i32; channels];
    let mut s1 = vec![0i32; channels];
    let mut s2 = vec![0i32; channels];
    for c in 0..channels {
        let k = (block[c] as usize).min(coefs.len() - 1);
        c1[c] = coefs[k].0;
        c2[c] = coefs[k].1;
        let o = channels;
        delta[c] = le16(&block[o + 2 * c..]) as i16 as i32;
        s1[c] = le16(&block[o + 2 * channels + 2 * c..]) as i16 as i32;
        s2[c] = le16(&block[o + 4 * channels + 2 * c..]) as i16 as i32;
    }
    let start = out.len();
    // The two header samples come out oldest first.
    for c in 0..channels {
        out.push(s2[c]);
    }
    for c in 0..channels {
        out.push(s1[c]);
    }
    let mut written = 2usize;
    let mut c = 0usize;
    'outer: for b in &block[7 * channels..] {
        for nib in [b >> 4, b & 0x0F] {
            if written >= spb {
                break 'outer;
            }
            let signed = if nib & 8 != 0 { nib as i32 - 16 } else { nib as i32 };
            // i64 so a damaged block can never overflow.
            let pred = (s1[c] as i64 * c1[c] as i64 + s2[c] as i64 * c2[c] as i64) / 256;
            let v = (pred + signed as i64 * delta[c] as i64).clamp(-32768, 32767) as i32;
            s2[c] = s1[c];
            s1[c] = v;
            delta[c] = ((MS_ADAPT[nib as usize] as i64 * delta[c] as i64) / 256).clamp(16, 1 << 24) as i32;
            out.push(v);
            c += 1;
            if c == channels {
                c = 0;
                written += 1;
            }
        }
    }
    // Drop a half-written frame.
    let whole = (out.len() - start) / channels;
    out.truncate(start + whole * channels);
    whole
}

/// Read and convert every sample to f32, interleaved.
pub fn read_samples(f: &mut BufReader<File>, l: &Layout, name: &str) -> Result<Vec<f32>> {
    f.seek(SeekFrom::Start(l.data_start)).map_err(|e| e.to_string())?;
    let mut out: Vec<f32> = Vec::new();
    let mut remaining = l.data_len;
    match l.codec {
        Codec::ImaAdpcm { block_align, samples_per_block } | Codec::MsAdpcm { block_align, samples_per_block } => {
            let mut buf = vec![0u8; block_align];
            let mut tmp: Vec<i32> = Vec::with_capacity(samples_per_block * l.channels);
            while remaining > 0 {
                let n = (remaining as usize).min(block_align);
                let got = read_up_to(f, &mut buf[..n]).map_err(|e| format!("{name}: could not read the file ({e})."))?;
                if got == 0 {
                    break;
                }
                remaining -= got as u64;
                tmp.clear();
                match l.codec {
                    Codec::ImaAdpcm { .. } => ima_block(&buf[..got], l.channels, samples_per_block, &mut tmp),
                    _ => ms_block(&buf[..got], l.channels, samples_per_block, &l.ms_coefs, &mut tmp),
                };
                out.extend(tmp.iter().map(|&v| v as f32 / 32768.0));
            }
        }
        codec => {
            let width = match codec {
                Codec::Int { bytes, .. } | Codec::Float { bytes, .. } => bytes,
                _ => 1,
            };
            let frame = width * l.channels;
            let mut buf = vec![0u8; frame * 8192];
            if let Some(cap) = (l.data_len / width as u64).try_into().ok().filter(|&c: &usize| c < 1 << 31) {
                out.reserve(cap);
            }
            while remaining > 0 {
                let want = ((remaining as usize).min(buf.len()) / frame) * frame;
                if want == 0 {
                    break;
                }
                let got = read_up_to(f, &mut buf[..want]).map_err(|e| format!("{name}: could not read the file ({e})."))?;
                let got = got / frame * frame;
                if got == 0 {
                    break;
                }
                remaining -= got as u64;
                for s in buf[..got].chunks_exact(width) {
                    out.push(convert(codec, s));
                }
            }
        }
    }
    Ok(out)
}

#[inline]
fn convert(codec: Codec, s: &[u8]) -> f32 {
    match codec {
        Codec::Int { bytes, big_endian, unsigned8 } => {
            if bytes == 1 {
                return if unsigned8 { (s[0] as f32 - 128.0) / 128.0 } else { (s[0] as i8) as f32 / 128.0 };
            }
            let mut v: i32 = 0;
            for i in 0..bytes {
                let b = if big_endian { s[i] } else { s[bytes - 1 - i] };
                v = (v << 8) | b as i32;
            }
            // Sign-extend from the container width.
            let shift = 32 - 8 * bytes as u32;
            let v = (v << shift) >> shift;
            (v as f64 / (1u64 << (8 * bytes - 1)) as f64) as f32
        }
        Codec::Float { bytes: 4, big_endian } => {
            let a: [u8; 4] = s.try_into().unwrap();
            if big_endian { f32::from_be_bytes(a) } else { f32::from_le_bytes(a) }
        }
        Codec::Float { big_endian, .. } => {
            let a: [u8; 8] = s.try_into().unwrap();
            (if big_endian { f64::from_be_bytes(a) } else { f64::from_le_bytes(a) }) as f32
        }
        Codec::ALaw => alaw_to_linear(s[0]) as f32 / 32768.0,
        Codec::MuLaw => mulaw_to_linear(s[0]) as f32 / 32768.0,
        _ => 0.0,
    }
}

fn read_up_to(f: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut got = 0;
    while got < buf.len() {
        match f.read(&mut buf[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(got)
}
