//! Messages between the window and the listener (the threads that play a song
//! in the editor). Both are in one process; only [`AudioSettings`] is kept in
//! a file.

use crate::show::{Id, Show};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Window to listener.
#[derive(Clone, Debug, PartialEq)]
pub enum ToEngine {
    /// The project as it is now.
    Load {
        show: Box<Show>,
        /// Where its sound files are.
        dir: PathBuf,
    },
    Audio {
        settings: AudioSettings,
    },
    /// Listen to a song from `from` seconds (song time): its audio, click and
    /// cues.
    Preview {
        song: Id,
        from: f64,
        click_db: f32,
        audio_db: f32,
    },
    PreviewStop,
}

/// Listener to window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub audio: AudioStatus,
    pub settings: AudioSettings,
    pub devices: Vec<Device>,
    /// Things in the song that do not work, e.g. a sound file that is missing.
    pub warnings: Vec<String>,
    /// The song being listened to, and where it is.
    pub preview: Option<PreviewAt>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreviewAt {
    pub song: Id,
    /// Song time of what is heard now.
    pub secs: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioStatus {
    /// Empty: no sound comes out.
    pub device: String,
    pub rate: u32,
    pub channels: usize,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub name: String,
    pub channels: usize,
}

/// Per computer. Outputs count from 0; levels in dB.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct AudioSettings {
    /// `None`: the system's default output.
    pub device: Option<String>,
    pub click_out: Vec<u16>,
    pub say_out: Vec<u16>,
    pub click_db: f32,
    pub say_db: f32,
}

impl Default for AudioSettings {
    fn default() -> Self {
        AudioSettings {
            device: None,
            click_out: vec![0, 1],
            say_out: vec![0, 1],
            click_db: 0.0,
            say_db: 0.0,
        }
    }
}
