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
        for a in &mut project.assets {
            let path = a.path.clone();
            match self.load(&path) {
                Ok(data) => {
                    a.missing = false;
                    a.length = crate::items::frames_to_flicks(data.frames() as u64, data.sample_rate);
                }
                Err(e) => {
                    a.missing = true;
                    warnings.push(format!("{} (audio item source): {e}", a.name));
                }
            }
        }
        warnings
    }
}

// ---------------------------------------------------------------------------------------------
// Zipped projects (FL "FL Studio project files" › .zip: the project plus its samples).
// Minimal ZIP: STORED entries only, UTF-8 names, CRC-32. Archive entry names are validated so a
// crafted archive cannot write outside the extraction folder.

/// Archive entry holding the project JSON.
pub const ZIP_PROJECT_ENTRY: &str = "project.beatloom.json";

fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, t) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *t = c;
    }
    !data.iter().fold(!0u32, |c, &b| table[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8))
}

/// Build a ZIP archive of uncompressed (STORED) entries.
pub fn zip_stored(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut out, mut central) = (Vec::new(), Vec::new());
    let le16 = |v: &mut Vec<u8>, x: u16| v.extend_from_slice(&x.to_le_bytes());
    let le32 = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&x.to_le_bytes());
    for (name, data) in entries {
        let (crc, size, offset) = (crc32(data), data.len() as u32, out.len() as u32);
        // Local file header.
        le32(&mut out, 0x0403_4B50);
        le16(&mut out, 20); // version needed
        le16(&mut out, 0x0800); // UTF-8 names
        le16(&mut out, 0); // stored
        le16(&mut out, 0); // time
        le16(&mut out, 0x21); // date: 1980-01-01
        le32(&mut out, crc);
        le32(&mut out, size);
        le32(&mut out, size);
        le16(&mut out, name.len() as u16);
        le16(&mut out, 0);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        // Central directory entry.
        le32(&mut central, 0x0201_4B50);
        le16(&mut central, 20); // made by
        le16(&mut central, 20); // needed
        le16(&mut central, 0x0800);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le16(&mut central, 0x21);
        le32(&mut central, crc);
        le32(&mut central, size);
        le32(&mut central, size);
        le16(&mut central, name.len() as u16);
        le16(&mut central, 0); // extra
        le16(&mut central, 0); // comment
        le16(&mut central, 0); // disk
        le16(&mut central, 0); // internal attrs
        le32(&mut central, 0); // external attrs
        le32(&mut central, offset);
        central.extend_from_slice(name.as_bytes());
    }
    let (cd_offset, cd_size) = (out.len() as u32, central.len() as u32);
    out.extend_from_slice(&central);
    le32(&mut out, 0x0605_4B50);
    le16(&mut out, 0);
    le16(&mut out, 0);
    le16(&mut out, entries.len() as u16);
    le16(&mut out, entries.len() as u16);
    le32(&mut out, cd_size);
    le32(&mut out, cd_offset);
    le16(&mut out, 0);
    out
}

/// A safe relative path for an archive entry (no absolute paths, drive letters or `..`).
fn safe_entry_path(name: &str) -> Option<PathBuf> {
    if name.is_empty() || name.starts_with('/') || name.starts_with('\\') || name.contains(':') {
        return None;
    }
    let mut p = PathBuf::new();
    for part in name.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => return None,
            x => p.push(x),
        }
    }
    (!p.as_os_str().is_empty()).then_some(p)
}

/// Read the entries of a STORED-only ZIP archive (as written by [`zip_stored`]).
fn unzip_stored(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let rd16 = |o: usize| bytes.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).ok_or("truncated zip");
    let rd32 = |o: usize| bytes.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).ok_or("truncated zip");
    let eocd = (0..=bytes.len().saturating_sub(22)).rev().find(|&i| bytes[i..].starts_with(&[0x50, 0x4B, 0x05, 0x06])).ok_or("not a zip archive")?;
    let (count, mut cd) = (rd16(eocd + 10)?, rd32(eocd + 16)?);
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        if rd32(cd)? != 0x0201_4B50 {
            return Err("corrupt zip central directory".into());
        }
        let (method, size, name_len, extra, comment, local) = (rd16(cd + 10)?, rd32(cd + 20)?, rd16(cd + 28)?, rd16(cd + 30)?, rd16(cd + 32)?, rd32(cd + 42)?);
        let name = String::from_utf8_lossy(bytes.get(cd + 46..cd + 46 + name_len).ok_or("truncated zip")?).to_string();
        if method != 0 {
            return Err(format!("{name}: compressed zip entries are not supported (Beatloom writes uncompressed zips)"));
        }
        let data_at = local + 30 + rd16(local + 26)? + rd16(local + 28)?;
        let data = bytes.get(data_at..data_at + size).ok_or("truncated zip entry")?.to_vec();
        if crc32(&data) != rd32(cd + 16)? as u32 {
            return Err(format!("{name}: checksum mismatch"));
        }
        out.push((name, data));
        cd += 46 + name_len + extra + comment;
    }
    Ok(out)
}

/// Save `project` with its samples as one ZIP: sampler paths become `samples/<file>` inside the
/// archive. Samples that cannot be read are reported and keep their old path.
pub fn save_project_zip(project: &Project, lib: &SampleLibrary, path: &Path) -> Result<Vec<String>, String> {
    let mut p = project.clone();
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut by_source: HashMap<PathBuf, String> = HashMap::new();
    let mut warnings = Vec::new();
    for ch in &mut p.channels {
        let ChannelKind::Sampler { path: sp } = &mut ch.kind else { continue };
        if sp.is_empty() {
            continue;
        }
        let full = lib.resolve(sp);
        if let Some(name) = by_source.get(&full) {
            *sp = name.clone();
            continue;
        }
        match std::fs::read(&full) {
            Ok(bytes) => {
                let file = full.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "sample".into());
                let mut name = format!("samples/{file}");
                let mut n = 2;
                while files.iter().any(|(f, _)| *f == name) {
                    name = format!("samples/{n}_{file}");
                    n += 1;
                }
                files.push((name.clone(), bytes));
                by_source.insert(full, name.clone());
                *sp = name;
            }
            Err(e) => warnings.push(format!("{}: {e} (not included)", ch.name)),
        }
    }
    // Audio item sources keep their relative `assets/…` path inside the archive.
    for a in &mut p.assets {
        let full = lib.resolve(&a.path);
        let rel = Path::new(&a.path);
        let name = if rel.is_relative() && !a.path.contains("..") {
            a.path.replace('\\', "/")
        } else {
            format!("assets/{}", full.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "audio".into()))
        };
        if files.iter().any(|(f, _)| *f == name) {
            a.path = name;
            continue;
        }
        match std::fs::read(&full) {
            Ok(bytes) => {
                files.push((name.clone(), bytes));
                a.path = name;
            }
            Err(e) => warnings.push(format!("{}: {e} (not included)", a.name)),
        }
    }
    let json = p.to_json();
    let mut entries: Vec<(&str, &[u8])> = vec![(ZIP_PROJECT_ENTRY, json.as_bytes())];
    entries.extend(files.iter().map(|(n, b)| (n.as_str(), b.as_slice())));
    std::fs::write(path, zip_stored(&entries)).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(warnings)
}

/// Extract a zipped project into `dir` and load it. Returns the project and the folder its
/// relative sample paths resolve against.
pub fn load_project_zip(path: &Path, dir: &Path) -> Result<(Project, PathBuf), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let entries = unzip_stored(&bytes)?;
    // Validate every name before writing anything.
    let mut planned = Vec::new();
    for (name, data) in &entries {
        let rel = safe_entry_path(name).ok_or_else(|| format!("unsafe path in archive: {name}"))?;
        planned.push((rel, data));
    }
    let json = entries.iter().find(|(n, _)| n == ZIP_PROJECT_ENTRY).map(|(_, d)| d).ok_or("the archive has no project.beatloom.json")?;
    for (rel, data) in planned {
        let target = dir.join(rel);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
        std::fs::write(&target, data).map_err(|e| format!("cannot write {}: {e}", target.display()))?;
    }
    let project = Project::from_json(&String::from_utf8_lossy(json)).map_err(|e| e.to_string())?;
    Ok((project, dir.to_path_buf()))
}

/// How several tags combine in the browser tag filter (FL Browser › Search: Any / All).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagMatch {
    Any,
    All,
}

/// Browser tags (FL "Browser" › File Menu › Tags): file path → tags. Stored in user settings.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TagStore {
    #[serde(default)]
    files: std::collections::BTreeMap<String, Vec<String>>,
}

/// Sort case-insensitively (exact spelling breaks ties) and drop case-insensitive duplicates.
fn sort_dedup_ci(v: &mut Vec<String>) {
    v.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b)));
    v.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
}

fn parse_tags(csv: &str) -> Vec<String> {
    let mut v: Vec<String> = csv.split(',').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
    sort_dedup_ci(&mut v);
    v
}

impl TagStore {
    /// Replace a file's tags with a comma-separated list (empty clears them).
    pub fn set_tags(&mut self, path: &str, csv: &str) {
        let tags = parse_tags(csv);
        if tags.is_empty() {
            self.files.remove(path);
        } else {
            self.files.insert(path.to_string(), tags);
        }
    }

    /// Add comma-separated tags to a file.
    pub fn add_tags(&mut self, path: &str, csv: &str) {
        let merged = format!("{},{csv}", self.tags_of(path).join(","));
        self.set_tags(path, &merged);
    }

    pub fn tags_of(&self, path: &str) -> Vec<String> {
        self.files.get(path).cloned().unwrap_or_default()
    }

    /// Every tag in use (case-insensitive; the sorted-first spelling wins).
    pub fn all_tags(&self) -> Vec<String> {
        let mut v: Vec<String> = self.files.values().flatten().cloned().collect();
        sort_dedup_ci(&mut v);
        v
    }

    /// Files carrying any / all of `tags` (case-insensitive), sorted by path.
    pub fn files_with(&self, tags: &[String], how: TagMatch) -> Vec<String> {
        let has = |ft: &Vec<String>, t: &String| ft.iter().any(|x| x.eq_ignore_ascii_case(t));
        self.files
            .iter()
            .filter(|(_, ft)| match how {
                TagMatch::Any => tags.iter().any(|t| has(ft, t)),
                TagMatch::All => !tags.is_empty() && tags.iter().all(|t| has(ft, t)),
            })
            .map(|(p, _)| p.clone())
            .collect()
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

    /// gap-56: browser tags — comma-separated tags per file, Any / All filtering, JSON round trip.
    #[test]
    fn browser_tags() {
        let mut t = TagStore::default();
        t.set_tags("/s/kick808.wav", "Kick, 808 ,C#");
        t.set_tags("/s/snare.wav", "Snare,808");
        t.add_tags("/s/kick2.wav", "kick");
        assert_eq!(t.tags_of("/s/kick808.wav"), vec!["808", "C#", "Kick"], "trimmed, sorted");
        assert_eq!(t.all_tags(), vec!["808", "C#", "Kick", "Snare"], "case-insensitive merge; the sorted-first spelling wins");
        let mut any = t.files_with(&["kick".into(), "snare".into()], TagMatch::Any);
        any.sort();
        assert_eq!(any, vec!["/s/kick2.wav", "/s/kick808.wav", "/s/snare.wav"]);
        assert_eq!(t.files_with(&["Kick".into(), "808".into()], TagMatch::All), vec!["/s/kick808.wav"]);
        t.set_tags("/s/snare.wav", "");
        assert!(t.tags_of("/s/snare.wav").is_empty(), "clearing removes the entry");
        let json = serde_json::to_string(&t).unwrap();
        assert_eq!(serde_json::from_str::<TagStore>(&json).unwrap(), t);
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
