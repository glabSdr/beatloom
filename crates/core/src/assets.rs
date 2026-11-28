//! Bringing audio files into a project's `assets/` folder: copy (never move) with progress,
//! content dedupe, and atomic placement (`.part` then rename, removed on any failure).
//! Runs on worker threads only — never on the audio thread.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

/// Copy chunk size.
const CHUNK: usize = 1 << 20;

/// Imports run one at a time, so two rapid drops of the same file cannot both copy it.
static IMPORT_LOCK: Mutex<()> = Mutex::new(());

/// Live progress of an import (readable from the UI thread).
#[derive(Default, Debug)]
pub struct ImportProgress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub finished: AtomicBool,
}

impl ImportProgress {
    /// 0..=1.
    pub fn fraction(&self) -> f32 {
        let t = self.total.load(Ordering::Relaxed);
        if t == 0 { 0.0 } else { (self.done.load(Ordering::Relaxed) as f64 / t as f64).min(1.0) as f32 }
    }
}

/// How the file got into the project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Imported {
    /// Copied to this relative path.
    Copied(String),
    /// Identical content was already in `assets/`: reused, nothing copied.
    Reused(String),
    /// The file already lives in this project's `assets/` folder.
    InPlace(String),
}

impl Imported {
    pub fn rel_path(&self) -> &str {
        match self {
            Imported::Copied(p) | Imported::Reused(p) | Imported::InPlace(p) => p,
        }
    }
}

/// A file name inside `assets_dir` that is not taken yet (keeps unicode names).
pub fn unique_name(assets_dir: &Path, file_name: &str) -> String {
    let p = Path::new(file_name);
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "audio".into());
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let mut name = format!("{stem}{ext}");
    let mut i = 2;
    while assets_dir.join(&name).exists() || assets_dir.join(format!("{name}.part")).exists() {
        name = format!("{stem} {i}{ext}");
        i += 1;
    }
    name
}

/// FNV-1a 64 of a file, streamed.
pub fn file_hash(path: &Path) -> std::io::Result<u64> {
    let mut f = std::fs::File::open(path)?;
    let mut buf = vec![0u8; CHUNK];
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(h);
        }
        for b in &buf[..n] {
            h = (h ^ *b as u64).wrapping_mul(0x100_0000_01b3);
        }
    }
}

fn same_bytes(a: &Path, b: &Path) -> std::io::Result<bool> {
    let (mut fa, mut fb) = (std::fs::File::open(a)?, std::fs::File::open(b)?);
    let (mut ba, mut bb) = (vec![0u8; CHUNK], vec![0u8; CHUNK]);
    loop {
        let na = read_full(&mut fa, &mut ba)?;
        let nb = read_full(&mut fb, &mut bb)?;
        if na != nb || ba[..na] != bb[..nb] {
            return Ok(false);
        }
        if na == 0 {
            return Ok(true);
        }
    }
}

fn read_full(f: &mut std::fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

/// An existing file in `assets_dir` with exactly the content of `src` (size, then hash, then bytes).
fn find_duplicate(assets_dir: &Path, src: &Path, len: u64) -> Option<String> {
    let entries = std::fs::read_dir(assets_dir).ok()?;
    let mut src_hash: Option<u64> = None;
    for e in entries.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if name.ends_with(".part") || !p.is_file() || e.metadata().map(|m| m.len()).ok() != Some(len) {
            continue;
        }
        let h = match src_hash {
            Some(h) => h,
            None => {
                let h = file_hash(src).ok()?;
                src_hash = Some(h);
                h
            }
        };
        if file_hash(&p).ok() == Some(h) && same_bytes(src, &p).unwrap_or(false) {
            return Some(name);
        }
    }
    None
}

/// Bring `src` into `<root>/assets/`. The source is only ever read. Failure leaves no file behind.
/// `cancel` aborts a copy in progress (the `.part` file is removed).
pub fn import_file(root: &Path, src: &Path, progress: Option<&ImportProgress>, cancel: Option<&AtomicBool>) -> Result<Imported, String> {
    let result = import_inner(root, src, progress, cancel);
    if let Some(p) = progress {
        p.finished.store(true, Ordering::Release);
    }
    result
}

fn import_inner(root: &Path, src: &Path, progress: Option<&ImportProgress>, cancel: Option<&AtomicBool>) -> Result<Imported, String> {
    let name_of = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.display().to_string());
    if !crate::sample::is_supported(src) {
        return Err(format!("{} is not a supported audio file (WAV, MP3, OGG, FLAC)", name_of(src)));
    }
    let meta = std::fs::metadata(src).map_err(|e| format!("cannot read {}: {e}", name_of(src)))?;
    if !meta.is_file() {
        return Err(format!("{} is not a file", name_of(src)));
    }
    let assets = root.join("assets");
    // Already inside this project's assets folder: reference it where it is.
    if let (Ok(s), Ok(a)) = (src.canonicalize(), assets.canonicalize()) {
        if let Ok(r) = s.strip_prefix(&a) {
            return Ok(Imported::InPlace(format!("assets/{}", r.to_string_lossy().replace('\\', "/"))));
        }
    }
    let _guard = IMPORT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::create_dir_all(&assets).map_err(|e| format!("cannot create {}: {e}", assets.display()))?;
    let len = meta.len();
    if let Some(p) = progress {
        p.total.store(len, Ordering::Relaxed);
    }
    if let Some(dup) = find_duplicate(&assets, src, len) {
        if let Some(p) = progress {
            p.done.store(len, Ordering::Relaxed);
        }
        return Ok(Imported::Reused(format!("assets/{dup}")));
    }
    let file = unique_name(&assets, &name_of(src));
    let dest = assets.join(&file);
    let part = assets.join(format!("{file}.part"));
    match copy_chunked(src, &part, progress, cancel) {
        Ok(()) => {
            std::fs::rename(&part, &dest).map_err(|e| {
                let _ = std::fs::remove_file(&part);
                format!("cannot place {} in the project: {e}", file)
            })?;
            Ok(Imported::Copied(format!("assets/{file}")))
        }
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(format!("copying {} failed: {e}", name_of(src)))
        }
    }
}

fn copy_chunked(src: &Path, part: &Path, progress: Option<&ImportProgress>, cancel: Option<&AtomicBool>) -> std::io::Result<()> {
    let mut from = std::fs::File::open(src)?;
    let mut to = std::fs::OpenOptions::new().write(true).create_new(true).open(part)?;
    let mut buf = vec![0u8; CHUNK];
    loop {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "canceled"));
        }
        let n = from.read(&mut buf)?;
        if n == 0 {
            break;
        }
        to.write_all(&buf[..n])?;
        if let Some(p) = progress {
            p.done.fetch_add(n as u64, Ordering::Relaxed);
        }
    }
    to.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("beatloom-assets-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn copies_with_progress_and_leaves_the_source_alone() {
        let d = dir("copy");
        let src = d.join("src ♪ тест.wav");
        std::fs::write(&src, vec![7u8; 3 * CHUNK + 5]).unwrap();
        let h0 = file_hash(&src).unwrap();
        let root = d.join("proj");
        let prog = ImportProgress::default();
        let r = import_file(&root, &src, Some(&prog), None).unwrap();
        assert_eq!(r, Imported::Copied("assets/src ♪ тест.wav".into()));
        assert!(prog.finished.load(Ordering::Relaxed) && prog.fraction() == 1.0);
        assert_eq!(file_hash(&root.join(r.rel_path())).unwrap(), h0);
        assert_eq!(file_hash(&src).unwrap(), h0, "source unchanged");
        assert!(src.exists(), "copied, not moved");
    }

    #[test]
    fn same_content_is_reused_not_copied_again() {
        let d = dir("dedupe");
        let a = d.join("kick.wav");
        let b = d.join("other name.wav");
        std::fs::write(&a, b"RIFF same bytes").unwrap();
        std::fs::write(&b, b"RIFF same bytes").unwrap();
        let root = d.join("proj");
        let r1 = import_file(&root, &a, None, None).unwrap();
        let r2 = import_file(&root, &a, None, None).unwrap();
        let r3 = import_file(&root, &b, None, None).unwrap();
        assert_eq!(r1, Imported::Copied("assets/kick.wav".into()));
        assert_eq!(r2, Imported::Reused("assets/kick.wav".into()));
        assert_eq!(r3, Imported::Reused("assets/kick.wav".into()), "dedupe by content, not name");
        // Same name, different content → a second file.
        std::fs::write(&a, b"RIFF diff bytes").unwrap();
        assert_eq!(import_file(&root, &a, None, None).unwrap(), Imported::Copied("assets/kick 2.wav".into()));
        assert_eq!(std::fs::read_dir(root.join("assets")).unwrap().count(), 2);
        // A file already in assets is referenced in place.
        assert_eq!(import_file(&root, &root.join("assets/kick.wav"), None, None).unwrap(), Imported::InPlace("assets/kick.wav".into()));
    }

    #[test]
    fn read_only_source_imports() {
        let d = dir("ro");
        let src = d.join("ro.flac");
        std::fs::write(&src, b"fLaC....").unwrap();
        let mut perm = std::fs::metadata(&src).unwrap().permissions();
        perm.set_readonly(true);
        std::fs::set_permissions(&src, perm).unwrap();
        let root = d.join("proj");
        let r = import_file(&root, &src, None, None).unwrap();
        assert!(!std::fs::metadata(root.join(r.rel_path())).unwrap().permissions().readonly(), "the copy is a normal file");
    }

    #[test]
    fn failures_leave_nothing_behind() {
        let d = dir("fail");
        let root = d.join("proj");
        assert!(import_file(&root, &d.join("missing.wav"), None, None).is_err());
        std::fs::write(d.join("notes.txt"), b"hi").unwrap();
        assert!(import_file(&root, &d.join("notes.txt"), None, None).unwrap_err().contains("not a supported"));
        // Canceled mid-copy (stands in for a disconnected mount / full disk): no partial file.
        let src = d.join("big.wav");
        std::fs::write(&src, vec![1u8; 4 * CHUNK]).unwrap();
        let cancel = AtomicBool::new(true);
        assert!(import_file(&root, &src, None, Some(&cancel)).is_err());
        let left: Vec<_> = std::fs::read_dir(root.join("assets")).unwrap().flatten().map(|e| e.file_name()).collect();
        assert!(left.is_empty(), "left behind: {left:?}");
    }

    /// A big import runs on a worker thread and streams: the observer (the UI) sees progress
    /// advance while the copy is under way, and memory stays at one chunk.
    fn big_import(mb: usize) {
        let d = dir(&format!("big{mb}"));
        let src = d.join("big.flac");
        {
            let mut f = std::fs::File::create(&src).unwrap();
            let block: Vec<u8> = (0..CHUNK).map(|i| (i * 31 % 251) as u8).collect();
            for _ in 0..mb {
                f.write_all(&block).unwrap();
            }
        }
        let root = d.join("proj");
        let prog = std::sync::Arc::new(ImportProgress::default());
        let p2 = prog.clone();
        let src2 = src.clone();
        let worker = std::thread::spawn(move || import_file(&root, &src2, Some(&p2), None));
        let mut seen = Vec::new();
        while !prog.finished.load(Ordering::Acquire) {
            let f = prog.fraction();
            if seen.last() != Some(&f) {
                seen.push(f);
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(worker.join().unwrap().is_ok());
        assert!(seen.windows(2).all(|w| w[1] >= w[0]), "progress only grows");
        assert!(seen.iter().filter(|f| **f > 0.0 && **f < 1.0).count() >= 2, "intermediate progress observed: {seen:?}");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn large_import_streams_with_progress() {
        big_import(24);
    }

    #[test]
    #[ignore]
    fn two_hundred_mb_import_streams_with_progress() {
        big_import(200);
    }
}
