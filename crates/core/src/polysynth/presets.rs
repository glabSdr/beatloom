//! Preset bank: the factory presets (read-only, compiled into the app from
//! `crates/core/presets/factory/*.json`) and user presets (JSON files in the app data dir).
//!
//! * A preset file is `{ "name": "...", "patch": { ... } }`.
//! * Ids: `factory:<file stem>` and `user:<file stem>`.
//! * Assigning a preset **copies** its patch into the channel: channels never share a patch,
//!   and editing a channel never changes the preset (or another channel).
//! * User presets live on this machine only — a project carries its channels' patches inline,
//!   never the user preset files.
//! * A preset that fails to parse is skipped and reported (logged by the app); a missing user
//!   folder is simply an empty list.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::SynthPatch;
use crate::model::{ChannelKind, Project};

pub const FACTORY_PREFIX: &str = "factory:";
pub const USER_PREFIX: &str = "user:";

#[derive(Serialize, Deserialize)]
struct PresetFile {
    name: String,
    patch: SynthPatch,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub patch: SynthPatch,
    /// Factory presets are read-only ("Save As" only).
    pub factory: bool,
}

/// The factory bank's sources, embedded at build time (stem, JSON).
pub const FACTORY_SOURCES: &[(&str, &str)] = &[
    ("init", include_str!("../../presets/factory/init.json")),
    ("deep-bass", include_str!("../../presets/factory/deep-bass.json")),
    ("sub-bass", include_str!("../../presets/factory/sub-bass.json")),
    ("pluck", include_str!("../../presets/factory/pluck.json")),
    ("saw-lead", include_str!("../../presets/factory/saw-lead.json")),
    ("detuned-pad", include_str!("../../presets/factory/detuned-pad.json")),
    ("soft-keys", include_str!("../../presets/factory/soft-keys.json")),
    ("brass-stab", include_str!("../../presets/factory/brass-stab.json")),
    // Guitar phase: plucked strings (Karplus–Strong `pluck` slots). Appended, so the first eight
    // keep their order (the poly-synth golden render iterates them).
    ("electric-guitar", include_str!("../../presets/factory/electric-guitar.json")),
    ("bass-guitar", include_str!("../../presets/factory/bass-guitar.json")),
    ("electric-guitar-palm", include_str!("../../presets/factory/electric-guitar-palm.json")),
    ("bass-guitar-mute", include_str!("../../presets/factory/bass-guitar-mute.json")),
    // Kick phase: bass drums (`kick` slots), appended like the guitars.
    ("kick-808", include_str!("../../presets/factory/kick-808.json")),
    ("kick-punch", include_str!("../../presets/factory/kick-punch.json")),
    ("kick-909", include_str!("../../presets/factory/kick-909.json")),
    ("808-bass", include_str!("../../presets/factory/808-bass.json")),
];

/// Parse preset sources; unreadable ones are skipped and described in the error list.
pub fn parse_bank(sources: &[(&str, &str)], factory: bool) -> (Vec<Preset>, Vec<String>) {
    let prefix = if factory { FACTORY_PREFIX } else { USER_PREFIX };
    let mut out = Vec::new();
    let mut errors = Vec::new();
    for (stem, json) in sources {
        match serde_json::from_str::<PresetFile>(json) {
            Ok(f) => out.push(Preset { id: format!("{prefix}{stem}"), name: f.name, patch: f.patch.sanitized(), factory }),
            Err(e) => errors.push(format!("preset {stem}: {e}")),
        }
    }
    (out, errors)
}

/// The factory bank (parsed once; problems are printed to stderr and the preset skipped).
pub fn factory() -> &'static [Preset] {
    static BANK: std::sync::OnceLock<Vec<Preset>> = std::sync::OnceLock::new();
    BANK.get_or_init(|| {
        let (bank, errors) = parse_bank(FACTORY_SOURCES, true);
        for e in errors {
            eprintln!("beatloom: factory {e}");
        }
        bank
    })
}

/// Load every `*.json` preset in `dir` (sorted by name). A missing folder is an empty list.
pub fn load_user_presets(dir: &Path) -> (Vec<Preset>, Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return (Vec::new(), Vec::new()) };
    let mut files: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    files.sort();
    let mut sources = Vec::new();
    let mut errors = Vec::new();
    for f in &files {
        let stem = f.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        match std::fs::read_to_string(f) {
            Ok(s) => sources.push((stem, s)),
            Err(e) => errors.push(format!("preset {}: {e}", f.display())),
        }
    }
    let refs: Vec<(&str, &str)> = sources.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let (mut presets, mut errs) = parse_bank(&refs, false);
    errors.append(&mut errs);
    presets.sort_by_key(|p| p.name.to_lowercase());
    (presets, errors)
}

/// A file-name-safe stem for a preset name (Unicode letters and digits are kept).
pub fn file_stem_for(name: &str) -> String {
    let t: String = name.trim().chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '_' }).collect();
    let t = t.trim().to_string();
    if t.is_empty() { "Preset".into() } else { t }
}

/// Save (or overwrite) a user preset named `name`. Written to a temporary file and renamed, so
/// a crash never leaves a half-written preset; safe to call during playback (nothing here
/// touches the audio thread).
pub fn save_user_preset(dir: &Path, name: &str, patch: &SynthPatch) -> Result<Preset, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let stem = file_stem_for(name);
    let path = dir.join(format!("{stem}.json"));
    let tmp = dir.join(format!("{stem}.json.part"));
    let file = PresetFile { name: name.trim().to_string(), patch: patch.clone().sanitized() };
    let json = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, json).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("cannot save {}: {e}", path.display()))?;
    Ok(Preset { id: format!("{USER_PREFIX}{stem}"), name: file.name, patch: file.patch, factory: false })
}

/// Find a preset by id among the factory bank and `user`.
pub fn find<'a>(id: &str, user: &'a [Preset]) -> Option<&'a Preset> {
    factory().iter().chain(user.iter()).find(|p| p.id == id)
}

/// Copy `preset` into channel `ch` (copy-on-assign); the channel becomes a poly-synth if it was
/// not one. Returns false if the channel does not exist.
pub fn assign(project: &mut Project, ch: crate::model::ChannelId, preset: &Preset) -> bool {
    let Some(c) = project.channel_mut(ch) else { return false };
    c.kind = ChannelKind::PolySynth { patch: super::PatchField::new(preset.patch.clone()), preset: Some(preset.id.clone()) };
    c.missing = false;
    true
}

/// After loading: give every poly-synth channel its patch and set its missing marker.
/// * an inline patch plays as is (the preset id is only where it came from);
/// * an unreadable inline patch → missing, plays INIT (kept verbatim for saving);
/// * no inline patch but a preset id → the preset is copied in; unknown id → missing, INIT.
pub fn resolve_project(project: &mut Project, user: &[Preset]) {
    for c in &mut project.channels {
        // String-model channels: an unreadable patch (kept verbatim) → missing, plays the default.
        if let ChannelKind::StringModel { patch } = &c.kind {
            c.missing = patch.patch.is_none();
            continue;
        }
        let ChannelKind::PolySynth { patch, preset } = &mut c.kind else { continue };
        c.missing = if patch.raw.is_some() {
            true
        } else if patch.patch.is_some() {
            false
        } else if let Some(id) = preset.as_deref() {
            match find(id, user) {
                Some(p) => {
                    patch.patch = Some(p.patch.clone());
                    false
                }
                None => true,
            }
        } else {
            false
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn factory_bank_has_every_preset_and_init_is_init() {
        let names: Vec<&str> = factory().iter().map(|p| p.name.as_str()).collect();
        for want in ["Init", "Deep Bass", "Sub Bass", "Pluck", "Saw Lead", "Detuned Pad", "Soft Keys", "Brass Stab", "Electric Guitar", "Bass Guitar", "Electric Guitar (Palm)", "Bass Guitar (Mute)", "Kick 808", "Kick Punch", "Kick 909", "808 Bass"] {
            assert!(names.contains(&want), "{want} in {names:?}");
        }
        assert!(factory().iter().all(|p| p.factory && p.id.starts_with(FACTORY_PREFIX)));
        assert_eq!(find("factory:init", &[]).unwrap().patch, SynthPatch::init());
        // Every factory preset is inside the parameter ranges as shipped.
        for (stem, json) in FACTORY_SOURCES {
            let f: PresetFile = serde_json::from_str(json).unwrap();
            assert_eq!(f.patch.clone().sanitized(), f.patch, "{stem} ships in range");
        }
    }

    #[test]
    fn a_broken_bank_entry_is_skipped_and_reported() {
        let (bank, errors) = parse_bank(&[("ok", FACTORY_SOURCES[0].1), ("bad", "{ not json"), ("wave", r#"{"name":"x","patch":{"osc":[{"wave":"wavetable"}]}}"#)], true);
        assert_eq!(bank.len(), 1);
        assert_eq!(errors.len(), 2);
        // No files at all: an empty list, the app keeps running.
        assert!(parse_bank(&[], true).0.is_empty());
        let (user, errs) = load_user_presets(Path::new("/definitely/not/here"));
        assert!(user.is_empty() && errs.is_empty());
    }

    #[test]
    fn file_stems_keep_unicode_and_drop_path_characters() {
        assert_eq!(file_stem_for("Тёплый бас ✓"), "Тёплый бас _");
        assert_eq!(file_stem_for("../../etc/passwd"), "______etc_passwd");
        assert_eq!(file_stem_for("  "), "Preset");
    }
}
