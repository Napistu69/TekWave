//! Crash recovery for WAV takes: if TekWave stopped before it could update the header, the
//! sizes in the header are short. This rewrites them from the real file length (whole frames).
use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use crate::Result;

/// Fix the RIFF and data sizes of a WAV file in place. Returns the number of audio frames.
pub fn repair(path: &Path) -> Result<u64> {
    let mut f = OpenOptions::new().read(true).write(true).open(path).map_err(|e| format!("Could not open the take: {e}"))?;
    let len = f.metadata().map_err(|e| e.to_string())?.len();
    let mut head = [0u8; 12];
    f.read_exact(&mut head).map_err(|_| "The take is too short to hold any audio.".to_string())?;
    if &head[0..4] != b"RIFF" || &head[8..12] != b"WAVE" {
        return Err("The take is not a WAV file.".into());
    }
    let mut pos = 12u64;
    let mut block_align = 0u64;
    loop {
        let mut ch = [0u8; 8];
        f.seek(SeekFrom::Start(pos)).map_err(|e| e.to_string())?;
        if f.read_exact(&mut ch).is_err() {
            return Err("The take has no audio data section.".into());
        }
        let size = u32::from_le_bytes([ch[4], ch[5], ch[6], ch[7]]) as u64;
        let body = pos + 8;
        if &ch[0..4] == b"fmt " {
            let mut fmt = [0u8; 16];
            f.read_exact(&mut fmt).map_err(|e| e.to_string())?;
            block_align = u16::from_le_bytes([fmt[12], fmt[13]]) as u64;
        } else if &ch[0..4] == b"data" {
            if block_align == 0 {
                return Err("The take's format section is missing.".into());
            }
            let data = ((len - body) / block_align) * block_align;
            if data != size || len != body + data {
                f.set_len(body + data).map_err(|e| e.to_string())?;
                f.seek(SeekFrom::Start(pos + 4)).map_err(|e| e.to_string())?;
                f.write_all(&(data.min(u32::MAX as u64) as u32).to_le_bytes()).map_err(|e| e.to_string())?;
                f.seek(SeekFrom::Start(4)).map_err(|e| e.to_string())?;
                f.write_all(&((body + data - 8).min(u32::MAX as u64) as u32).to_le_bytes()).map_err(|e| e.to_string())?;
                f.sync_all().map_err(|e| e.to_string())?;
            }
            return Ok(data / block_align);
        }
        pos = body + size + (size & 1);
        if pos >= len {
            return Err("The take has no audio data section.".into());
        }
    }
}
