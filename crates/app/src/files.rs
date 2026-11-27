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

pub fn new_project(s: Studio) {
    let mut s = s;
    s.stop();
    s.library.set(SampleLibrary::default());
    s.project.set(Project::empty());
    s.history.write().clear();
    let mut ui = UiState::default();
    ui.view = s.ui.peek().view;
    s.ui.set(ui);
    s.notify("New project", false);
}

/// Load a project. Missing samples mark channels as missing; the project still opens.
pub fn open_project(s: Studio, path: &Path) -> bool {
    let mut s = s;
    match Project::load(path) {
        Ok(mut p) => {
            s.stop();
            let mut lib = SampleLibrary::new(path.parent().map(Path::to_path_buf));
            let warnings = lib.resolve_project(&mut p);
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
            s.ui.set(UiState { view, pattern: first_pattern, channel: first_channel, project_path: Some(path.to_path_buf()), ..UiState::default() });
            {
                let mut st = s.settings.write();
                st.last_project = Some(path.display().to_string());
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
