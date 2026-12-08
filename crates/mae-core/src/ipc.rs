//! Messages between the window and the engine: one JSON object per line over
//! TCP on 127.0.0.1. The engine writes where it listens, and a key made anew
//! at every start, to [`RUN_FILE`]; only this user can read it.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// In the config folder.
pub const RUN_FILE: &str = "engine.json";

/// How to reach the running engine.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RunInfo {
    pub port: u16,
    pub key: String,
}

/// Window to engine.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ToEngine {
    /// Always first.
    Hello { key: String },
    /// What the window has open: a restarted window opens it again.
    Open {
        path: Option<PathBuf>,
        show_mode: bool,
    },
    /// Maestro is being quit.
    Quit,
}

/// Engine to window.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ToWindow {
    Welcome {
        version: String,
        pid: u32,
    },
    /// Another window is already connected.
    Busy,
    /// Twice a second: the engine is alive.
    Status {
        uptime_ms: u64,
    },
}
