//! The show: what a `.maestro` file holds. The songs are the setlist, in order.

use serde::{Deserialize, Serialize};
pub use sm_timecode::{FrameRate, Timecode};

/// Raised when the file changes in a way older versions cannot read.
pub const SCHEMA_VERSION: u32 = 1;

pub type Id = u64;

pub const MAX_BARS: u32 = 4000;
pub const BPM: std::ops::RangeInclusive<f64> = 20.0..=400.0;
/// Colours of cues (the words the whole suite uses).
pub const COLORS: [&str; 6] = ["red", "orange", "yellow", "green", "blue", "purple"];

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Show {
    pub schema_version: u32,
    pub name: String,
    pub notes: String,
    pub click: Click,
    /// Of the timecode that starts the songs.
    pub rate: FrameRate,
    /// The conductor screen, unless a song has its own.
    pub screen: Screen,
    pub songs: Vec<Song>,
}

impl Default for Show {
    fn default() -> Self {
        Show {
            schema_version: SCHEMA_VERSION,
            name: String::new(),
            notes: String::new(),
            click: Click::default(),
            rate: FrameRate::default(),
            screen: Screen::default(),
            songs: Vec::new(),
        }
    }
}

/// How the click sounds. Levels in dB.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct Click {
    pub sound: ClickSound,
    pub accent_db: f32,
    pub beat_db: f32,
    pub sub_db: f32,
}

impl Default for Click {
    fn default() -> Self {
        Click {
            sound: ClickSound::Beep,
            accent_db: -6.0,
            beat_db: -9.0,
            sub_db: -18.0,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ClickSound {
    #[default]
    Beep,
    Wood,
    Tick,
}

impl ClickSound {
    pub const ALL: [ClickSound; 3] = [ClickSound::Beep, ClickSound::Wood, ClickSound::Tick];

    pub fn label(self) -> &'static str {
        match self {
            ClickSound::Beep => "Beep",
            ClickSound::Wood => "Wood",
            ClickSound::Tick => "Tick",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Song {
    pub id: Id,
    pub title: String,
    pub notes: String,
    /// Length; 0: until stopped (at most half an hour).
    pub bars: u32,
    pub count_in: u32,
    /// Clicks per beat.
    pub subdivision: u32,
    /// Half a second between GO and the first click.
    pub lead: bool,
    pub tempo: Vec<Tempo>,
    pub cues: Vec<Cue>,
    /// Where its first click is on the timecode; none: started by GO.
    pub tc_start: Option<Timecode>,
    pub on_loss: OnLoss,
    /// Its own conductor screen; `None`: the show's.
    pub screen: Option<Screen>,
}

/// What happens when the timecode stays away during the song.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum OnLoss {
    #[default]
    Stop,
    /// Play on to its end.
    Run,
}

impl Default for Song {
    fn default() -> Self {
        Song {
            id: 0,
            title: String::new(),
            notes: String::new(),
            bars: 0,
            count_in: 1,
            subdivision: 1,
            lead: true,
            tempo: vec![Tempo::default()],
            cues: Vec::new(),
            tc_start: None,
            on_loss: OnLoss::Stop,
            screen: None,
        }
    }
}

/// Tempo and time signature from `bar` on.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct Tempo {
    pub bar: u32,
    /// Quarter notes per minute, whatever the time signature.
    pub bpm: f64,
    pub beats: u32,
    /// 1, 2, 4, 8 or 16.
    pub unit: u32,
    /// Glide to the tempo of the next entry.
    pub ramp: bool,
}

impl Default for Tempo {
    fn default() -> Self {
        Tempo {
            bar: 1,
            bpm: 120.0,
            beats: 4,
            unit: 4,
            ramp: false,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Cue {
    pub bar: u32,
    pub beat: u32,
    pub text: String,
    /// One of [`COLORS`], or empty.
    pub color: String,
    /// A WAV file, relative to the show file; empty: not spoken.
    pub audio: String,
    /// The announcement starts this many beats before the cue.
    pub lead_beats: u32,
}

impl Default for Cue {
    fn default() -> Self {
        Cue {
            bar: 1,
            beat: 1,
            text: String::new(),
            color: String::new(),
            audio: String::new(),
            lead_beats: 4,
        }
    }
}

impl Show {
    pub fn song(&self, id: Id) -> Option<&Song> {
        self.songs.iter().find(|s| s.id == id)
    }

    pub fn next_id(&self) -> Id {
        self.songs
            .iter()
            .map(|s| s.id)
            .max()
            .unwrap_or(0)
            .saturating_add(1)
    }

    /// Every song has an id of its own (a hand-edited file may be off).
    pub fn repair(&mut self) {
        let mut seen = std::collections::HashSet::new();
        for i in 0..self.songs.len() {
            if self.songs[i].id == 0
                || self.songs[i].id > u64::MAX / 2
                || !seen.insert(self.songs[i].id)
            {
                let id = seen.iter().max().copied().unwrap_or(0).max(
                    self.songs
                        .iter()
                        .map(|s| s.id)
                        .filter(|i| *i <= u64::MAX / 2)
                        .max()
                        .unwrap_or(0),
                ) + 1;
                self.songs[i].id = id;
                seen.insert(id);
            }
        }
    }
}

/// How the conductor screen is arranged.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    /// Everything in rows.
    #[default]
    Stack,
    /// Position left, cues right (wide screens; rows on 4:3 and 5:4).
    Split,
    /// The beat as large as possible.
    Beat,
}

impl Layout {
    pub const ALL: [Layout; 3] = [Layout::Stack, Layout::Split, Layout::Beat];

    pub fn label(self) -> &'static str {
        match self {
            Layout::Stack => "Rows",
            Layout::Split => "Side by side",
            Layout::Beat => "Big beat",
        }
    }
}

/// How large a part of the conductor screen is.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Size {
    Off,
    S,
    #[default]
    M,
    L,
}

impl Size {
    pub const ALL: [Size; 4] = [Size::Off, Size::S, Size::M, Size::L];

    pub fn label(self) -> &'static str {
        match self {
            Size::Off => "Off",
            Size::S => "S",
            Size::M => "M",
            Size::L => "L",
        }
    }

    /// Height of its row, relative.
    pub fn weight(self) -> f32 {
        match self {
            Size::Off => 0.0,
            Size::S => 1.0,
            Size::M => 1.6,
            Size::L => 2.4,
        }
    }
}

/// The conductor screen: a layout and its parts.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct Screen {
    pub layout: Layout,
    pub title: Size,
    /// BPM and time signature.
    pub tempo: Size,
    pub time_left: Size,
    /// Bar and beat as numbers.
    pub position: Size,
    /// A field per beat of the bar.
    pub beats: Size,
    pub cue: Size,
    /// The next cue and how far it is.
    pub next: Size,
    /// The bar that runs into the next cue.
    pub streamer: Size,
    /// The whole song with its cues.
    pub song_bar: Size,
    /// 4, 3, 2, 1 during the count-in.
    pub count_in: Size,
}

impl Default for Screen {
    fn default() -> Self {
        Screen {
            layout: Layout::Stack,
            title: Size::S,
            tempo: Size::S,
            time_left: Size::S,
            position: Size::L,
            beats: Size::M,
            cue: Size::M,
            next: Size::M,
            streamer: Size::M,
            song_bar: Size::S,
            count_in: Size::L,
        }
    }
}

impl Screen {
    /// The parts, for settings pages.
    pub fn parts(&mut self) -> [(&'static str, &mut Size); 10] {
        [
            ("Song title", &mut self.title),
            ("Tempo", &mut self.tempo),
            ("Time left", &mut self.time_left),
            ("Bar and beat", &mut self.position),
            ("Beat fields", &mut self.beats),
            ("Cue", &mut self.cue),
            ("Next cue", &mut self.next),
            ("Streamer", &mut self.streamer),
            ("Song bar", &mut self.song_bar),
            ("Count-in", &mut self.count_in),
        ]
    }
}
