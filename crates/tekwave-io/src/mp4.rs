//! A small MP4/M4A reader written from ISO/IEC 14496-12 (the ISO base media file format) and
//! 14496-14: finds the first sound track, its codec settings and where every packet is.
use crate::Result;

#[derive(Clone, Debug, PartialEq)]
pub enum Mp4Codec {
    /// AudioSpecificConfig bytes from the esds box.
    Aac(Vec<u8>),
    /// ALAC magic cookie (the ALACSpecificConfig).
    Alac(Vec<u8>),
}

#[derive(Clone, Debug)]
pub struct Mp4Track {
    pub codec: Mp4Codec,
    /// (byte offset, byte size) of every packet in order.
    pub packets: Vec<(u64, u32)>,
    /// The track's media time scale (samples per second for audio).
    pub media_timescale: u32,
    /// From the edit list: packets' leading samples to skip (encoder delay), in media time.
    pub skip: u64,
    /// From the edit list: how much to play, in media time (None = all).
    pub play: Option<u64>,
}

fn be16(b: &[u8]) -> u16 { u16::from_be_bytes([b[0], b[1]]) }
fn be32(b: &[u8]) -> u32 { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) }
fn be64(b: &[u8]) -> u64 { u64::from_be_bytes(b[..8].try_into().unwrap()) }

/// The boxes directly inside data: (type, body).
fn boxes(data: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut p = 0usize;
    while p + 8 <= data.len() {
        let mut size = be32(&data[p..]) as u64;
        let ty: [u8; 4] = data[p + 4..p + 8].try_into().unwrap();
        let mut head = 8u64;
        if size == 1 {
            if p + 16 > data.len() {
                break;
            }
            size = be64(&data[p + 8..]);
            head = 16;
        } else if size == 0 {
            size = (data.len() - p) as u64;
        }
        if size < head || p as u64 + size > data.len() as u64 {
            // Damaged or cut short: keep what is whole.
            let end = data.len();
            if (p as u64 + head) <= end as u64 {
                out.push((ty, &data[p + head as usize..end]));
            }
            break;
        }
        out.push((ty, &data[p + head as usize..p + size as usize]));
        p += size as usize;
    }
    out
}

fn child<'a>(data: &'a [u8], ty: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(data).into_iter().find(|(t, _)| t == ty).map(|(_, b)| b)
}

fn path<'a>(data: &'a [u8], tys: &[&[u8; 4]]) -> Option<&'a [u8]> {
    let mut cur = data;
    for t in tys {
        cur = child(cur, t)?;
    }
    Some(cur)
}

/// Read an MPEG-4 descriptor length (1 to 4 bytes, 7 bits each).
fn desc_len(b: &[u8], p: &mut usize) -> Option<usize> {
    let mut n = 0usize;
    for _ in 0..4 {
        let v = *b.get(*p)?;
        *p += 1;
        n = (n << 7) | (v & 0x7F) as usize;
        if v & 0x80 == 0 {
            break;
        }
    }
    Some(n)
}

/// AudioSpecificConfig from an esds box body (after version and flags).
pub fn esds_asc(esds: &[u8]) -> Option<Vec<u8>> {
    let b = esds.get(4..)?;
    let mut p = 0usize;
    if *b.get(p)? != 0x03 {
        return None;
    }
    p += 1;
    desc_len(b, &mut p)?;
    p += 2; // ES_ID
    let flags = *b.get(p)?;
    p += 1;
    if flags & 0x80 != 0 {
        p += 2;
    }
    if flags & 0x40 != 0 {
        let l = *b.get(p)? as usize;
        p += 1 + l;
    }
    if flags & 0x20 != 0 {
        p += 2;
    }
    if *b.get(p)? != 0x04 {
        return None;
    }
    p += 1;
    desc_len(b, &mut p)?;
    let object_type = *b.get(p)?;
    // 0x40 MPEG-4 audio, 0x66-0x68 MPEG-2 AAC profiles.
    if !matches!(object_type, 0x40 | 0x66 | 0x67 | 0x68) {
        return None;
    }
    p += 13;
    if *b.get(p)? != 0x05 {
        return None;
    }
    p += 1;
    let l = desc_len(b, &mut p)?;
    Some(b.get(p..p + l)?.to_vec())
}

/// The codec boxes inside a sound sample entry (mp4a or alac), after the fixed fields.
fn sample_entry_children(entry: &[u8]) -> Option<&[u8]> {
    // 6 reserved + 2 data reference index, then the sound description.
    let version = be16(entry.get(8..10)?);
    let fixed = 8 + 20 + match version {
        1 => 16,
        2 => 36,
        _ => 0,
    };
    entry.get(fixed..)
}

/// Find the first sound track and its packets. moov is the body of the moov box.
pub fn parse_moov(moov: &[u8], name: &str) -> Result<Mp4Track> {
    let movie_timescale = path(moov, &[b"mvhd"]).and_then(|m| if m.first() == Some(&1) { m.get(20..24).map(be32) } else { m.get(12..16).map(be32) }).unwrap_or(0);
    let mut unsupported: Option<String> = None;
    for (ty, trak) in boxes(moov) {
        if &ty != b"trak" {
            continue;
        }
        let Some(mdia) = child(trak, b"mdia") else { continue };
        let is_sound = child(mdia, b"hdlr").and_then(|h| h.get(8..12)).is_some_and(|h| h == b"soun");
        if !is_sound {
            continue;
        }
        let media_timescale = child(mdia, b"mdhd").and_then(|m| if m.first() == Some(&1) { m.get(20..24).map(be32) } else { m.get(12..16).map(be32) }).unwrap_or(0);
        let Some(stbl) = path(mdia, &[b"minf", b"stbl"]) else { continue };
        let Some(stsd) = child(stbl, b"stsd") else { continue };
        let entries = boxes(stsd.get(8..).unwrap_or(&[]));
        let Some((fourcc, entry)) = entries.first() else { continue };
        let codec = match fourcc {
            b"mp4a" => {
                let kids = sample_entry_children(entry).unwrap_or(&[]);
                let esds = child(kids, b"esds").or_else(|| child(kids, b"wave").and_then(|w| child(w, b"esds")));
                match esds.and_then(esds_asc) {
                    Some(asc) => Mp4Codec::Aac(asc),
                    None => {
                        unsupported = Some(format!("{name}: this M4A holds audio in a codec TekWave cannot read on its own."));
                        continue;
                    }
                }
            }
            b"alac" => {
                let kids = sample_entry_children(entry).unwrap_or(&[]);
                match child(kids, b"alac").and_then(|a| a.get(4..)) {
                    Some(cookie) => Mp4Codec::Alac(cookie.to_vec()),
                    None => {
                        unsupported = Some(format!("{name}: the Apple Lossless settings are missing."));
                        continue;
                    }
                }
            }
            other => {
                unsupported = Some(format!("{name} holds audio in a codec TekWave cannot read on its own ({}).", String::from_utf8_lossy(other)));
                continue;
            }
        };
        let packets = packet_table(stbl).ok_or_else(|| format!("{name}: the packet table is damaged."))?;
        let (mut skip, mut play) = (0u64, None);
        if let Some(elst) = path(trak, &[b"edts", b"elst"]) {
            let v1 = elst.first() == Some(&1);
            let count = elst.get(4..8).map(be32).unwrap_or(0) as usize;
            let w = if v1 { 20 } else { 12 };
            for i in 0..count {
                let Some(e) = elst.get(8 + i * w..8 + (i + 1) * w) else { break };
                let (dur, mt) = if v1 { (be64(&e[0..8]), be64(&e[8..16]) as i64) } else { (be32(&e[0..4]) as u64, be32(&e[4..8]) as i32 as i64) };
                if mt < 0 {
                    continue; // an empty edit (a delay), not a trim
                }
                skip = mt as u64;
                if dur > 0 && movie_timescale > 0 && media_timescale > 0 {
                    play = Some((dur as u128 * media_timescale as u128 / movie_timescale as u128) as u64);
                }
                break;
            }
        }
        return Ok(Mp4Track { codec, packets, media_timescale, skip, play });
    }
    Err(unsupported.unwrap_or_else(|| format!("{name} has no audio track.")))
}

fn packet_table(stbl: &[u8]) -> Option<Vec<(u64, u32)>> {
    let stsz = child(stbl, b"stsz")?;
    let fixed = be32(stsz.get(4..8)?);
    let count = be32(stsz.get(8..12)?) as usize;
    // A damaged table can claim billions of packets; real files stay far below this.
    if count > 1 << 26 {
        return None;
    }
    let sizes: Vec<u32> = if fixed != 0 {
        vec![fixed; count]
    } else {
        (0..count).map(|i| stsz.get(12 + i * 4..16 + i * 4).map(be32)).collect::<Option<Vec<_>>>()?
    };
    let offsets: Vec<u64> = if let Some(stco) = child(stbl, b"stco") {
        let n = be32(stco.get(4..8)?) as usize;
        (0..n).map(|i| stco.get(8 + i * 4..12 + i * 4).map(|b| be32(b) as u64)).collect::<Option<Vec<_>>>()?
    } else {
        let co = child(stbl, b"co64")?;
        let n = be32(co.get(4..8)?) as usize;
        (0..n).map(|i| co.get(8 + i * 8..16 + i * 8).map(be64)).collect::<Option<Vec<_>>>()?
    };
    let stsc = child(stbl, b"stsc")?;
    let n = be32(stsc.get(4..8)?) as usize;
    let runs: Vec<(usize, usize)> = (0..n).map(|i| stsc.get(8 + i * 12..16 + i * 12).map(|b| (be32(b) as usize, be32(&b[4..]) as usize))).collect::<Option<Vec<_>>>()?;
    let mut out = Vec::with_capacity(count);
    let mut s = 0usize;
    for (ci, &off) in offsets.iter().enumerate() {
        let chunk = ci + 1;
        let per = runs.iter().rev().find(|r| r.0 <= chunk).map(|r| r.1).unwrap_or(0);
        let mut o = off;
        for _ in 0..per {
            if s >= count {
                break;
            }
            out.push((o, sizes[s]));
            o += sizes[s] as u64;
            s += 1;
        }
    }
    Some(out)
}

/// The body of the top-level moov box from a whole file's bytes, or from a reader.
pub fn find_moov<R: std::io::Read + std::io::Seek>(f: &mut R) -> std::io::Result<Option<Vec<u8>>> {
    use std::io::SeekFrom;
    let len = f.seek(SeekFrom::End(0))?;
    let mut p = 0u64;
    while p + 8 <= len {
        f.seek(SeekFrom::Start(p))?;
        let mut h = [0u8; 16];
        f.read_exact(&mut h[..8])?;
        let mut size = be32(&h[0..4]) as u64;
        let mut head = 8u64;
        if size == 1 {
            f.read_exact(&mut h[8..16])?;
            size = be64(&h[8..16]);
            head = 16;
        } else if size == 0 {
            size = len - p;
        }
        if size < head {
            return Ok(None);
        }
        if &h[4..8] == b"moov" {
            let body = (size - head).min(len - p - head);
            if body > 256 << 20 {
                return Ok(None);
            }
            let mut v = vec![0u8; body as usize];
            f.read_exact(&mut v)?;
            return Ok(Some(v));
        }
        p += size;
    }
    Ok(None)
}
