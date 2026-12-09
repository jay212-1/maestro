//! Per-computer settings, in `<config dir>/maestro/settings.json`.

use mae_core::paths::config_dir;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Recent shows listed on the start page.
const MAX_RECENT: usize = 10;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub recent: Vec<PathBuf>,
    /// Who speaks announcements.
    pub voice: crate::say::Voice,
    pub screen: ScreenSettings,
}

/// The conductor screen on this computer.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct ScreenSettings {
    /// The monitor's name; `None`: no screen.
    pub display: Option<String>,
    /// The monitor shows the picture this much late.
    pub latency_ms: i32,
}

/// Where new shows go unless another place is chosen: Documents/Maestro.
pub fn default_show_dir() -> PathBuf {
    dirs::document_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Documents")))
        .map(|d| d.join("Maestro"))
        .unwrap_or_default()
}

impl Settings {
    pub fn load() -> Settings {
        config_dir()
            .map(|d| d.join("settings.json"))
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// Put `path` first in the recent list.
    pub fn remember(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_path_buf());
        self.recent.truncate(MAX_RECENT);
        self.save();
    }

    pub fn save(&self) {
        let Some(dir) = config_dir() else { return };
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = mae_core::file::atomic_write(&dir.join("settings.json"), text.as_bytes());
        }
    }
}
