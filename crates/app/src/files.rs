//! New / open / save project, with user-facing messages.

use std::path::{Path, PathBuf};

use beatloom_core::{Project, SampleLibrary};
use dioxus::prelude::*;

use crate::settings::documents_dir;
use crate::state::{Studio, UiState};

pub fn default_project_path(name: &str) -> PathBuf {
    let safe: String = name.chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { '_' }).collect();
    let safe = if safe.trim().is_empty() { "Untitled".to_string() } else { safe.trim().to_string() };
    documents_dir().join(format!("{safe}.beatloom.json"))
}

/// Result of importing a file: (relative asset path, display name, decoded audio).
pub type Imported = (String, String, std::sync::Arc<beatloom_core::sample::SampleData>);

/// Folder that holds `assets/` for a project that has not been saved yet.
pub fn session_dir() -> PathBuf {
    std::env::temp_dir().join(format!("beatloom-session-{}", std::process::id()))
}

/// Folder that asset paths are relative to: the project folder, else the session folder.
pub fn asset_root(s: Studio) -> PathBuf {
    s.library.peek().base_dir.clone().unwrap_or_else(session_dir)
}

/// Bring an audio file into the project's `assets/` folder and decode it — the one import
/// pipeline used by Browser drops, desktop file drops and recording read-back.
/// The copy runs on a worker thread (progress in the status bar), identical content already in
/// `assets/` is reused, and a failure leaves no file behind. The original is never modified.
pub async fn import_audio(s: Studio, src: PathBuf) -> Result<Imported, String> {
    use beatloom_core::assets::{import_file, ImportProgress};
    use std::sync::Arc;
    let root = asset_root(s);
    let name = src.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Audio".into());
    let progress = Arc::new(ImportProgress::default());
    // Status-bar progress while the copy runs (silent for quick copies).
    let (p2, label) = (progress.clone(), name.clone());
    spawn(async move {
        let mut ui = s.ui;
        loop {
            crate::asyncx::sleep(std::time::Duration::from_millis(120)).await;
            if p2.finished.load(std::sync::atomic::Ordering::Acquire) {
                break;
            }
            ui.write().import_status = Some(format!("Copying {label}… {:.0}%", p2.fraction() * 100.0));
        }
        if ui.peek().import_status.is_some() {
            ui.write().import_status = None;
        }
    });
    let p3 = progress.clone();
    let imported = crate::asyncx::background(move || import_file(&root, &src, Some(&p3), None)).await?;
    let rel = imported.rel_path().to_string();
    let cached = s.library.peek().get(&rel);
    let data = match cached {
        Some(d) => d,
        None => {
            let full = asset_root(s).join(&rel);
            let d = crate::asyncx::background(move || beatloom_core::sample::decode_file(&full)).await.map_err(|e| e.to_string())?;
            let d = Arc::new(d);
            let mut lib = s.library;
            lib.write().insert(&rel, d.clone());
            d
        }
    };
    Ok((rel, name, data))
}

/// Write dropped file bytes (a desktop drop without a usable path) to a temporary file, then
/// import it through the same pipeline.
pub async fn import_bytes(s: Studio, file_name: String, bytes: Vec<u8>) -> Result<Imported, String> {
    let dir = session_dir().join("incoming");
    let tmp = dir.join(&file_name);
    let tmp2 = tmp.clone();
    crate::asyncx::background(move || -> Result<(), String> {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        std::fs::write(&tmp2, bytes).map_err(|e| e.to_string())
    })
    .await?;
    let r = import_audio(s, tmp.clone()).await;
    let _ = std::fs::remove_file(tmp);
    r
}

/// Drop pipeline for a Browser (or desktop) file released over a playlist lane: import, then
/// asset + item (+ new track) in ONE undo step; the item is selected, the project marked dirty,
/// and its peaks are computed by the background peak cache.
pub fn drop_on_timeline(s: Studio, path: PathBuf, track: u32, tick: u32) {
    spawn(async move {
        match import_audio(s, path).await {
            Ok((rel, name, data)) => {
                let len = beatloom_core::items::frames_to_flicks(data.frames() as u64, data.sample_rate).max(1);
                let mut id = 0;
                s.edit(|p| {
                    let start = beatloom_core::items::ticks_to_flicks(tick as f64, p.bpm);
                    id = p.drop_audio(&rel, &name, len, track, start);
                });
                let mut ui = s.ui;
                ui.write().selected_items = vec![id];
                s.notify(format!("Added {name} to track {}", track + 1), false);
            }
            Err(e) => s.notify(e, true),
        }
    });
}

pub fn new_project(s: Studio) {
    let mut s = s;
    s.stop();
    crate::recording::disarm(s);
    s.library.set(SampleLibrary::new(Some(session_dir())));
    s.project.set(Project::empty());
    s.history.write().clear();
    let mut ui = UiState::default();
    ui.view = s.ui.peek().view;
    s.ui.set(ui);
    s.notify("New project", false);
}

/// Save the project and its samples as `<project>.zip` next to the project file (or in Documents).
pub fn save_zip(s: Studio) {
    let base = s.ui.peek().project_path.clone().unwrap_or_else(|| default_project_path(&s.project.peek().name));
    let stem = base.file_name().map(|n| n.to_string_lossy().replace(".beatloom.json", "").replace(".json", "")).unwrap_or_else(|| "project".into());
    let zip = base.with_file_name(format!("{stem}.zip"));
    if let Some(dir) = zip.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match beatloom_core::library::save_project_zip(&s.project.peek(), &s.library.peek(), &zip) {
        Ok(w) if w.is_empty() => s.notify(format!("Saved project with samples to {}", zip.display()), false),
        Ok(w) => s.notify(format!("Saved {} — not included: {}", zip.display(), w.join("; ")), true),
        Err(e) => s.notify(e, true),
    }
}

/// Load a project. Missing samples mark channels as missing; the project still opens.
/// A `.zip` (saved with [`save_zip`]) is extracted into `<name>_unzipped` next to it first.
pub fn open_project(s: Studio, path: &Path) -> bool {
    let mut s = s;
    let loaded = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
        let stem = path.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "project".into());
        let dir = path.with_file_name(format!("{stem}_unzipped"));
        // Saving afterwards writes the extracted project file, never over the archive.
        beatloom_core::library::load_project_zip(path, &dir)
            .map(|(p, d)| (p, Some(d.clone()), d.join(beatloom_core::library::ZIP_PROJECT_ENTRY)))
            .map_err(beatloom_core::model::ProjectError::Io)
    } else {
        Project::load(path).map(|p| (p, path.parent().map(Path::to_path_buf), path.to_path_buf()))
    };
    match loaded {
        Ok((mut p, base, proj_path)) => {
            s.stop();
            crate::recording::disarm(s);
            let mut lib = SampleLibrary::new(base);
            let mut warnings = lib.resolve_project(&mut p);
            // Poly-synth preset references: resolve against the user's presets too.
            beatloom_core::polysynth::presets::resolve_project(&mut p, &crate::views::synth::user_presets());
            for c in p.channels.iter().filter(|c| c.missing && c.synth_patch().is_none() && matches!(c.kind, beatloom_core::ChannelKind::PolySynth { .. })) {
                warnings.push(format!("{}: preset not found — playing INIT", c.name));
            }
            let first_pattern = p.patterns.first().map(|p| p.id).unwrap_or(1);
            let first_channel = p.channels.first().map(|c| c.id);
            if let Some(folder) = &p.browser_folder {
                if Path::new(folder).is_dir() {
                    s.settings.write().browser_folder = Some(folder.clone());
                }
            }
            s.library.set(lib);
            s.project.set(p);
            s.history.write().clear();
            let view = s.ui.peek().view;
            s.ui.set(UiState { view, pattern: first_pattern, channel: first_channel, project_path: Some(proj_path.clone()), ..UiState::default() });
            {
                let mut st = s.settings.write();
                st.last_project = Some(proj_path.display().to_string());
                st.save();
            }
            if warnings.is_empty() {
                s.notify(format!("Opened {}", path.display()), false);
            } else {
                s.notify(format!("Opened with {} missing sample(s): {}", warnings.len(), warnings.join("; ")), true);
            }
            true
        }
        Err(e) => {
            s.notify(e.to_string(), true);
            false
        }
    }
}

pub fn save(s: Studio) {
    let path = s.ui.peek().project_path.clone();
    match path {
        Some(p) => {
            save_to(s, &p);
        }
        None => {
            let mut ui = s.ui;
            ui.write().modal = crate::state::Modal::SaveAs;
        }
    }
}

pub fn save_to(s: Studio, path: &Path) -> bool {
    let mut s = s;
    if let Some(dir) = path.parent() {
        if let Err(e) = std::fs::create_dir_all(dir) {
            s.notify(format!("Cannot create folder {}: {e}", dir.display()), true);
            return false;
        }
    }
    // Rebase sample paths: relative to the new project folder when inside it, else absolute.
    let new_base = path.parent().map(Path::to_path_buf);
    let mut project = s.project.peek().clone();
    project.browser_folder = s.settings.peek().browser_folder.clone();
    for c in &mut project.channels {
        if let beatloom_core::ChannelKind::Sampler { path: sp } = &mut c.kind {
            if sp.is_empty() {
                continue;
            }
            let abs = s.library.peek().resolve(sp);
            let rel = new_base.as_ref().and_then(|b| abs.strip_prefix(b).ok().map(Path::to_path_buf));
            *sp = rel.unwrap_or(abs).display().to_string();
        }
    }
    // Assets are relative to the project folder: bring them along when it changes
    // (first save of a new project, Save As elsewhere). Existing files are never overwritten.
    let old_root = asset_root(s);
    if let Some(nb) = &new_base {
        if *nb != old_root {
            for a in &project.assets {
                if Path::new(&a.path).is_absolute() {
                    continue;
                }
                let (from, to) = (old_root.join(&a.path), nb.join(&a.path));
                if from.exists() && !to.exists() {
                    if let Some(d) = to.parent() {
                        let _ = std::fs::create_dir_all(d);
                    }
                    if let Err(e) = std::fs::copy(&from, &to) {
                        s.notify(format!("Could not copy {} into the project folder: {e}", a.path), true);
                        return false;
                    }
                }
            }
        }
    }
    match project.save(path) {
        Ok(()) => {
            if s.library.peek().base_dir != new_base {
                let mut lib = SampleLibrary::new(new_base);
                let mut p = project.clone();
                lib.resolve_project(&mut p);
                s.library.set(lib);
                s.project.set(p);
            } else {
                s.project.set(project);
            }
            {
                let mut ui = s.ui.write();
                ui.project_path = Some(path.to_path_buf());
                ui.dirty = false;
            }
            {
                let mut st = s.settings.write();
                st.last_project = Some(path.display().to_string());
                st.save();
            }
            s.notify(format!("Saved {}", path.display()), false);
            true
        }
        Err(e) => {
            s.notify(e.to_string(), true);
            false
        }
    }
}
