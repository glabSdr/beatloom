//! Per-user settings stored as JSON in the platform config directory.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub last_project: Option<String>,
    #[serde(default)]
    pub browser_folder: Option<String>,
    #[serde(default)]
    pub export_path: Option<String>,
    #[serde(default)]
    pub export_24bit: bool,
    /// 32-bit float export (takes precedence over `export_24bit`).
    #[serde(default)]
    pub export_float: bool,
    /// Export sample rate in Hz; `None` = 44.1 kHz.
    #[serde(default)]
    pub export_rate: Option<u32>,
    /// FLAC instead of WAV.
    #[serde(default)]
    pub export_flac: bool,
    /// Browser tags (file path → tags).
    #[serde(default)]
    pub tags: beatloom_core::library::TagStore,
    /// Output device name; `None` = system default.
    #[serde(default)]
    pub output_device: Option<String>,
    /// AI settings live here as raw JSON so builds without the `ai` feature keep them intact.
    #[serde(default)]
    pub ai: serde_json::Value,
}

pub fn config_dir() -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    };
    base.unwrap_or_else(std::env::temp_dir).join("beatloom")
}

pub fn home_dir() -> PathBuf {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
}

pub fn documents_dir() -> PathBuf {
    let docs = home_dir().join("Documents");
    let base = if docs.is_dir() { docs } else { home_dir() };
    base.join("Beatloom")
}

impl Settings {
    fn path() -> PathBuf {
        config_dir().join("settings.json")
    }

    pub fn load() -> Settings {
        std::fs::read_to_string(Self::path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn save(&self) {
        let p = Self::path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(p, s);
        }
    }
}
