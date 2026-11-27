//! Sample cache: resolves sampler paths, decodes files once, flags missing ones.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::model::{ChannelKind, Project};
use crate::sample::{decode_file, SampleData};

#[derive(Default)]
pub struct SampleLibrary {
    /// Directory relative sample paths are resolved against (the project's folder).
    pub base_dir: Option<PathBuf>,
    cache: HashMap<PathBuf, Arc<SampleData>>,
    errors: HashMap<PathBuf, String>,
}

impl SampleLibrary {
    pub fn new(base_dir: Option<PathBuf>) -> Self {
        SampleLibrary { base_dir, ..Default::default() }
    }

    pub fn resolve(&self, path: &str) -> PathBuf {
        let p = Path::new(path);
        if p.is_absolute() {
            p.to_path_buf()
        } else if let Some(b) = &self.base_dir {
            b.join(p)
        } else {
            p.to_path_buf()
        }
    }

    /// Decode (or fetch from cache). Failures are remembered until [`Self::forget`].
    pub fn load(&mut self, path: &str) -> Result<Arc<SampleData>, String> {
        let full = self.resolve(path);
        if let Some(s) = self.cache.get(&full) {
            return Ok(s.clone());
        }
        if let Some(e) = self.errors.get(&full) {
            return Err(e.clone());
        }
        match decode_file(&full) {
            Ok(s) => {
                let s = Arc::new(s);
                self.cache.insert(full, s.clone());
                Ok(s)
            }
            Err(e) => {
                self.errors.insert(full, e.0.clone());
                Err(e.0)
            }
        }
    }

    /// Cached sample only (never touches disk) — used by the compiler.
    pub fn get(&self, path: &str) -> Option<Arc<SampleData>> {
        self.cache.get(&self.resolve(path)).cloned()
    }

    pub fn insert(&mut self, path: &str, data: Arc<SampleData>) {
        let full = self.resolve(path);
        self.errors.remove(&full);
        self.cache.insert(full, data);
    }

    /// Clear a cached failure so the file is retried.
    pub fn forget(&mut self, path: &str) {
        let full = self.resolve(path);
        self.errors.remove(&full);
        self.cache.remove(&full);
    }

    /// Load every sampler channel; mark the ones that fail as `missing`.
    /// Returns human-readable warnings. The project always stays usable.
    pub fn resolve_project(&mut self, project: &mut Project) -> Vec<String> {
        let mut warnings = Vec::new();
        for ch in &mut project.channels {
            if let ChannelKind::Sampler { path } = &ch.kind {
                let path = path.clone();
                match self.load(&path) {
                    Ok(_) => ch.missing = false,
                    Err(e) => {
                        ch.missing = true;
                        warnings.push(format!("{}: {e}", ch.name));
                    }
                }
            }
        }
        warnings
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Channel;

    #[test]
    fn missing_sample_marks_channel_but_loads() {
        let mut p = Project::starter();
        p.add_channel(|id| Channel::sampler(id, "Vox", "does/not/exist.wav"));
        let json = p.to_json();
        let mut loaded = Project::from_json(&json).unwrap();
        let mut lib = SampleLibrary::new(Some(std::env::temp_dir()));
        let w = lib.resolve_project(&mut loaded);
        assert_eq!(w.len(), 1);
        assert!(loaded.channels.last().unwrap().missing);
        assert!(!loaded.channels[0].missing);
    }
}
