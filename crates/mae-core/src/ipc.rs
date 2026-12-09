//! Messages between the window and the engine: one JSON object per line over
//! TCP on 127.0.0.1. The engine writes where it listens, and a key made anew
//! at every start, to [`RUN_FILE`]; only this user can read it.

use crate::show::{Id, Show};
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
    Hello {
        key: String,
    },
    /// What the window has open: a restarted window opens it again.
    Open {
        path: Option<PathBuf>,
        show_mode: bool,
    },
    /// The show as it is now. A song that is playing goes on as it was.
    Load {
        show: Box<Show>,
        /// Where its sound files are.
        dir: PathBuf,
    },
    /// Make a song the next one to start.
    Select {
        song: Id,
    },
    Next,
    Previous,
    /// Start the selected song. Nothing happens if it is playing already.
    Go,
    Stop,
    Audio {
        settings: AudioSettings,
    },
    Sync {
        settings: SyncSettings,
    },
    /// Silence; the timecode is ignored until `Resume`.
    Panic,
    Resume,
    /// Start the song at this place of the setlist (from 1); remote control.
    Start {
        number: usize,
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
    /// Twenty times a second.
    Status(Box<Status>),
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub audio: AudioStatus,
    pub settings: AudioSettings,
    pub devices: Vec<Device>,
    pub selected: Option<Id>,
    pub playing: Option<Playing>,
    /// Things in the show that do not work, e.g. a sound file that is missing.
    pub warnings: Vec<String>,
    pub phones: Phones,
    pub sync: SyncSettings,
    pub tc: TcInfo,
}

/// Where the timecode comes from (per computer).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum TcSource {
    #[default]
    Off,
    /// MIDI timecode over the network (RTP-MIDI).
    Mtc,
    /// Linear timecode on an audio input.
    Ltc,
}

impl TcSource {
    pub const ALL: [TcSource; 3] = [TcSource::Off, TcSource::Mtc, TcSource::Ltc];

    pub fn label(self) -> &'static str {
        match self {
            TcSource::Off => "Off",
            TcSource::Mtc => "MTC (network)",
            TcSource::Ltc => "LTC (audio input)",
        }
    }
}

/// Timecode and remote control, per computer.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct SyncSettings {
    pub source: TcSource,
    /// The RTP-MIDI session others connect to.
    pub rtp_name: String,
    pub rtp_port: u16,
    /// Sessions (`ip:port`) this one connects to.
    pub connect_to: Vec<String>,
    /// `None`: the system's default input.
    pub ltc_device: Option<String>,
    /// From 0.
    pub ltc_channel: u16,
    pub lock_frames: u32,
    /// The click goes on for so long when the timecode stops coming.
    pub freewheel_ms: u32,
    /// The timecode comes this much late.
    pub latency_ms: i32,
    /// HTTP and OSC commands are taken.
    pub remote: bool,
    /// From these addresses only; empty: from all.
    pub allow: Vec<String>,
}

impl Default for SyncSettings {
    fn default() -> Self {
        SyncSettings {
            source: TcSource::Off,
            rtp_name: "Maestro".into(),
            rtp_port: 5010,
            connect_to: Vec::new(),
            ltc_device: None,
            ltc_channel: 0,
            lock_frames: 4,
            freewheel_ms: 2000,
            latency_ms: 0,
            remote: false,
            allow: Vec::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct TcInfo {
    /// What the input does ("waiting for MTC on ..."), or why not.
    pub input: String,
    pub error: Option<String>,
    /// locked, freewheel, lost ... (as in Show Master).
    pub state: String,
    /// The last timecode, e.g. "01:00:12:05".
    pub timecode: String,
    /// The song there (also while stopped: where it would be).
    pub song: Option<Id>,
    pub held: bool,
    /// RTP-MIDI sessions connected, and others found on the network (name, address).
    pub peers: Vec<String>,
    pub found: Vec<(String, String)>,
    /// Something wrong with HTTP / OSC.
    pub remote_error: Option<String>,
}

/// Phones that play the click.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Phones {
    /// Where they find the page.
    pub urls: Vec<String>,
    pub error: Option<String>,
    pub list: Vec<Phone>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Phone {
    pub name: String,
    /// 0: it is gone.
    pub connections: u32,
    pub headphones: String,
    /// The click is pulled forward by this much.
    pub delay_ms: f64,
    /// How well it knows the time (95 %).
    pub sync_ms: Option<f64>,
    /// What its browser says: "running" is good.
    pub audio: String,
    /// Clicks that came too late to be played.
    pub missed: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct AudioStatus {
    /// Empty: no sound comes out.
    pub device: String,
    pub rate: u32,
    pub channels: usize,
    pub error: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Device {
    pub name: String,
    pub channels: usize,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Playing {
    pub song: Id,
    /// New whenever the song starts or moves.
    pub key: u64,
    pub title: String,
    /// Negative until the first click.
    pub secs: f64,
    pub length: f64,
    /// Count-in bars are 0, -1, ...
    pub bar: i32,
    /// 0 until the first click.
    pub beat: u32,
    pub beats_in_bar: u32,
    pub bpm: f64,
    /// The cue reached last.
    pub cue: String,
    pub next_cue: String,
    /// Seconds until it.
    pub next_in: f64,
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
