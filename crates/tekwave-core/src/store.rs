//! Saving and opening projects.
//!
//! Folder form (default): MyShow.tekwave/ with project.json, audio/, recordings/.
//! Zip form: MyShow.tekwave.zip, the same tree stored uncompressed, so anyone can unzip it.
//! Every write goes to a temporary file first and is then renamed into place, so a crash or
//! power cut never leaves a half-written project.
use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use crate::error::{invalid, Error, Result};
use crate::project::Project;

pub const PROJECT_FILE: &str = "project.json";
pub const AUDIO_DIR: &str = "audio";
pub const RECORDINGS_DIR: &str = "recordings";

/// Write bytes to a file safely: temp file in the same folder, flushed to disk, then renamed.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let name = path.file_name().ok_or_else(|| Error::Invalid("A file name is needed.".into()))?;
    let tmp = dir.join(format!(".{}.tmp-{}", name.to_string_lossy(), std::process::id()));
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e.into())
        }
    }
}

/// BLAKE3 hash of a file, as hex.
pub fn hash_file(path: &Path) -> Result<String> {
    let mut f = fs::File::open(path)?;
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().to_hex().to_string())
}

/// True for "something.tekwave.zip" or any ".zip".
pub fn is_zip(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"))
}

pub fn read_project_dir(dir: &Path) -> Result<Project> {
    let f = dir.join(PROJECT_FILE);
    let text = fs::read_to_string(&f).map_err(|e| Error::Invalid(format!("No project.json in {} ({e}).", dir.display())))?;
    Project::from_json(&text)
}

/// Check that every audio file the project uses is present.
pub fn missing_assets(p: &Project, dir: &Path) -> Vec<String> {
    p.assets.values().filter(|a| !dir.join(&a.file).is_file()).map(|a| a.file.clone()).collect()
}

/// Asset files that are actually used by a clip (unused ones are left out of saves).
pub fn used_asset_files(p: &Project) -> Vec<String> {
    let mut v: Vec<String> = p.assets.iter().filter(|(id, _)| p.clips.iter().any(|c| &c.asset == *id)).map(|(_, a)| a.file.clone()).collect();
    v.sort();
    v.dedup();
    v
}

/// Save as a folder. Audio is copied from src_dir when saving somewhere new.
pub fn save_folder(p: &Project, src_dir: &Path, dest: &Path) -> Result<()> {
    p.validate()?;
    fs::create_dir_all(dest.join(AUDIO_DIR))?;
    let same = same_dir(src_dir, dest);
    for a in p.assets.values() {
        let to = dest.join(&a.file);
        if !same && !to.exists() {
            let from = src_dir.join(&a.file);
            if from.is_file() {
                if let Some(parent) = to.parent() {
                    fs::create_dir_all(parent)?;
                }
                let tmp = to.with_extension("copying");
                fs::copy(&from, &tmp)?;
                fs::rename(&tmp, &to)?;
            }
        }
    }
    atomic_write(&dest.join(PROJECT_FILE), p.to_json()?.as_bytes())
}

fn same_dir(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

/// Save as a single stored (uncompressed) zip: project.json plus every audio file it lists.
pub fn save_zip(p: &Project, src_dir: &Path, zip_path: &Path) -> Result<()> {
    p.validate()?;
    let dir = zip_path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".{}.tmp-{}", zip_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), std::process::id()));
    let res = (|| -> Result<()> {
        let f = fs::File::create(&tmp)?;
        let mut z = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored).large_file(true);
        z.start_file(PROJECT_FILE, opts)?;
        z.write_all(p.to_json()?.as_bytes())?;
        let mut files: Vec<&String> = p.assets.values().map(|a| &a.file).collect();
        files.sort();
        files.dedup();
        for file in files {
            let from = src_dir.join(file);
            if !from.is_file() {
                return invalid(format!("Audio file {file} is missing, so the zip would be incomplete."));
            }
            z.start_file(file.replace('\\', "/"), opts)?;
            let mut r = fs::File::open(&from)?;
            std::io::copy(&mut r, &mut z)?;
        }
        let f = z.finish()?;
        f.sync_all()?;
        Ok(())
    })();
    match res {
        Ok(()) => {
            fs::rename(&tmp, zip_path)?;
            Ok(())
        }
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Read only project.json from a zip (for "info", without unpacking audio).
pub fn read_zip_project(zip_path: &Path) -> Result<Project> {
    let f = fs::File::open(zip_path)?;
    let mut z = zip::ZipArchive::new(f)?;
    let mut entry = z.by_name(PROJECT_FILE).map_err(|_| Error::Invalid("This zip has no project.json, so it is not a TekWave project.".into()))?;
    let mut s = String::new();
    entry.read_to_string(&mut s)?;
    Project::from_json(&s)
}

/// Unpack a project zip into dest (which is created). Entries that try to escape dest are refused.
pub fn extract_zip(zip_path: &Path, dest: &Path) -> Result<Project> {
    let f = fs::File::open(zip_path)?;
    let mut z = zip::ZipArchive::new(f)?;
    fs::create_dir_all(dest)?;
    for i in 0..z.len() {
        let mut entry = z.by_index(i)?;
        let name = entry.name()?.to_string();
        let rel = PathBuf::from(&name);
        if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
            return invalid(format!("The zip contains an unsafe path ({name}), so it was not opened."));
        }
        let out = dest.join(&rel);
        if entry.is_dir() {
            fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut w = fs::File::create(&out)?;
        std::io::copy(&mut entry, &mut w)?;
    }
    read_project_dir(dest)
}

/// Open a project folder (or its project.json) in place, or a zip by unpacking it to unpack_to.
/// Returns the project and the folder its audio lives in.
pub fn open(path: &Path, unpack_to: &Path) -> Result<(Project, PathBuf)> {
    if path.is_dir() {
        return Ok((read_project_dir(path)?, path.to_path_buf()));
    }
    if path.file_name().is_some_and(|n| n == PROJECT_FILE) {
        let dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
        return Ok((read_project_dir(&dir)?, dir));
    }
    if is_zip(path) {
        let p = extract_zip(path, unpack_to)?;
        return Ok((p, unpack_to.to_path_buf()));
    }
    invalid("Open a .tekwave folder, its project.json, or a .tekwave.zip file.")
}

/// Recordings left behind by a crash: takes in recordings/ that no clip uses yet.
pub fn orphan_takes(p: &Project, dir: &Path) -> Vec<PathBuf> {
    let used: Vec<String> = p.assets.values().map(|a| a.file.replace('\\', "/")).collect();
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(dir.join(RECORDINGS_DIR)) {
        for e in rd.flatten() {
            let path = e.path();
            let rel = format!("{RECORDINGS_DIR}/{}", e.file_name().to_string_lossy());
            if path.extension().is_some_and(|x| x.eq_ignore_ascii_case("wav")) && !used.contains(&rel) {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}
