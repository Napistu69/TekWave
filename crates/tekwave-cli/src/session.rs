use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tekwave_core::audio::AudioBuffer;
use tekwave_core::project::Project;
use tekwave_core::store;

/// A folder that is deleted when dropped (used to unpack .tekwave.zip projects).
#[derive(Debug)]
pub struct ScratchDir(pub PathBuf);

impl ScratchDir {
    pub fn new(label: &str) -> std::io::Result<ScratchDir> {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("tekwave-{label}-{}-{stamp}", std::process::id()));
        std::fs::create_dir_all(&p)?;
        Ok(ScratchDir(p))
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub struct Session {
    pub project: Project,
    /// Folder that holds project.json and audio/ (the unpacked copy for a zip).
    pub dir: PathBuf,
    pub scratch: Option<ScratchDir>,
}

/// Open a project folder, project.json or .tekwave.zip.
pub fn open(path: &Path) -> Result<Session, String> {
    if store::is_zip(path) {
        let scratch = ScratchDir::new("open").map_err(|e| e.to_string())?;
        let (project, dir) = store::open(path, &scratch.0).map_err(|e| e.to_string())?;
        return Ok(Session { project, dir, scratch: Some(scratch) });
    }
    let (project, dir) = store::open(path, Path::new(".")).map_err(|e| e.to_string())?;
    Ok(Session { project, dir, scratch: None })
}

/// Decode every asset a clip uses (at the project rate).
pub fn load_audio(p: &Project, dir: &Path) -> Result<HashMap<String, Arc<AudioBuffer>>, String> {
    let mut out = HashMap::new();
    for (id, a) in &p.assets {
        if !p.clips.iter().any(|c| &c.asset == id) {
            continue;
        }
        let buf = tekwave_io::import::load_asset(dir, a, p.sample_rate).map_err(|e| format!("Audio {} could not be loaded: {e}", a.file))?;
        out.insert(id.clone(), Arc::new(buf));
    }
    Ok(out)
}
