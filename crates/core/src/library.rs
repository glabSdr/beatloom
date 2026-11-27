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

/// Substring match where `*` matches any run of characters: the pieces between `*`
/// must occur in `text` in order (e.g. `h*open` matches `hat_open.ogg`).
fn glob_match(pattern: &str, text: &str) -> bool {
    let mut pos = 0;
    for part in pattern.split('*').filter(|p| !p.is_empty()) {
        match text[pos..].find(part) {
            Some(at) => pos += at + part.len(),
            None => return false,
        }
    }
    true
}

/// Does a file name match a browser query? Terms separated by spaces must all match (AND);
/// `a|b` matches either (OR); a leading `-` excludes (NOT); `*` is a wildcard.
pub fn query_matches(query: &str, name: &str) -> bool {
    let name = name.to_lowercase();
    let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    !terms.is_empty()
        && terms.iter().all(|t| match t.strip_prefix('-') {
            Some(neg) if !neg.is_empty() => !neg.split('|').any(|alt| glob_match(alt, &name)),
            _ => t.split('|').any(|alt| !alt.is_empty() && glob_match(alt, &name)),
        })
}

/// Browser search (FL "Browser" › Search): find supported audio files under `root` whose
/// names match `query` (see [`query_matches`]). Skips hidden entries; depth ≤ 12; at most `limit`.
pub fn search_samples(root: &Path, query: &str, limit: usize) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if query.trim().is_empty() {
        return out;
    }
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let mut entries: Vec<_> = rd.filter_map(|e| e.ok()).collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let path = e.path();
            if path.is_dir() {
                if depth < 12 {
                    stack.push((path, depth + 1));
                }
            } else if crate::sample::is_supported(&path) && query_matches(query, &name) {
                out.push(path);
                if out.len() >= limit {
                    return out;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Channel;

    /// gap-57: browser search — recursive, case-insensitive, wildcards, AND / OR (|) / NOT (-).
    #[test]
    fn search_samples_by_name() {
        let root = std::env::temp_dir().join(format!("beatloom-search-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for f in ["drums/Kick 808.wav", "drums/kick acoustic.flac", "drums/Snare 808.wav", "drums/deep/hat_open.ogg", "fx/riser.mp3", "notes.txt", ".hidden/kick.wav"] {
            let p = root.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, b"x").unwrap();
        }
        let names = |q: &str| -> Vec<String> {
            let mut v: Vec<String> = search_samples(&root, q, 100).iter().map(|p| p.file_name().unwrap().to_string_lossy().to_string()).collect();
            v.sort();
            v
        };
        assert_eq!(names("kick"), vec!["Kick 808.wav", "kick acoustic.flac"], "case-insensitive, recursive, audio only, no hidden");
        assert_eq!(names("808 kick"), vec!["Kick 808.wav"], "AND");
        assert_eq!(names("kick|snare 808"), vec!["Kick 808.wav", "Snare 808.wav"], "OR within a term");
        assert_eq!(names("kick -808"), vec!["kick acoustic.flac"], "NOT");
        assert_eq!(names("h*open"), vec!["hat_open.ogg"], "wildcard, found in a sub-sub-folder");
        assert!(names("").is_empty() && names("txt").is_empty());
        assert_eq!(search_samples(&root, "8", 1).len(), 1, "result limit");
    }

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
