//! What a `.maestro` file holds: a project with one song. Files from before
//! 2.0 are shows with a setlist of songs; `library::split` makes one file of
//! each. What only those used (texts for the conductor screen) stays
//! in the model, so that nothing is lost when a file is written again.

use serde::{Deserialize, Serialize};
pub use sm_timecode::{FrameRate, Timecode};

/// Raised when the file changes in a way older versions cannot read.
pub const SCHEMA_VERSION: u32 = 2;

pub type Id = u64;

pub const MAX_BARS: u32 = 4000;
pub const BPM: std::ops::RangeInclusive<f64> = 20.0..=400.0;
/// Colours of cues (the words the whole suite uses).
pub const COLORS: [&str; 6] = ["red", "orange", "yellow", "green", "blue", "purple"];
/// The spoken numbers of the count-in, relative to the show file.
pub const COUNT_IN_DIR: &str = "Announcements/Count-in";

/// The spoken number `n` of the count-in, relative to the show file.
pub fn count_in_file(n: u32) -> String {
    format!("{COUNT_IN_DIR}/{n}.wav")
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Show {
    pub schema_version: u32,
    pub name: String,
    pub notes: String,
    pub click: Click,
    /// Of the timecode that starts the songs.
    pub rate: FrameRate,
    /// What the conductor screen shows during songs.
    pub screen: Screen,
    pub songs: Vec<Song>,
    /// How click tracks and stems are exported.
    pub export: crate::export::Export,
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
            export: crate::export::Export::default(),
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
    /// Chosen freely, e.g. "12" or "3a"; empty: its place in the setlist.
    pub number: String,
    pub title: String,
    pub notes: String,
    /// Length; 0: as long as its audio, without any until stopped (at most half an hour).
    pub bars: u32,
    pub count_in: u32,
    /// The computer's voice counts the count-in instead of the click.
    pub spoken_count: bool,
    /// Clicks per beat.
    pub subdivision: u32,
    pub tempo: Vec<Tempo>,
    pub cues: Vec<Cue>,
    /// Where its export file starts (the first click of the count-in, or
    /// the audio if earlier) on the timecode; none: not on the timecode.
    pub tc_start: Option<Timecode>,
    pub kind: Kind,
    /// For [`Kind::Text`]: what the conductor screen shows.
    pub text: String,
    /// The song's audio: the recording, or its parts for the playback rig.
    pub stems: Vec<Stem>,
    /// The stem the tempo is found in; none: all of them together.
    pub analyze: Option<Id>,
    pub mode: TempoMode,
    /// Where bar 1 is, in seconds of the audio.
    pub start_secs: f64,
    /// [`TempoMode::Free`]: every beat from bar 1 on, in seconds of the audio.
    pub beats: Vec<f64>,
}

/// How the click follows the song.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum TempoMode {
    /// The tempo map: steady tempos and glides (a song recorded to a click).
    #[default]
    Grid,
    /// Each beat where the band played it.
    Free,
}

impl TempoMode {
    pub fn label(self) -> &'static str {
        match self {
            TempoMode::Grid => "Grid",
            TempoMode::Free => "Free",
        }
    }
}

/// An audio file of a song.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Stem {
    /// Unique in its song.
    pub id: Id,
    /// Relative to the show file, or absolute.
    pub file: String,
    /// What it is ("Pads", "BV", "Click" ...); export channels pick roles.
    pub role: String,
    pub gain_db: f32,
    /// It starts this much after the start of the song's audio.
    pub offset_secs: f64,
    pub mute: bool,
    /// How long the file is. Measured by the window for the listener; not part
    /// of the song file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secs: Option<f64>,
}

impl Default for Stem {
    fn default() -> Self {
        Stem {
            id: 0,
            file: String::new(),
            role: String::new(),
            gain_db: 0.0,
            offset_secs: 0.0,
            mute: false,
            secs: None,
        }
    }
}

impl Default for Song {
    fn default() -> Self {
        Song {
            id: 0,
            number: String::new(),
            title: String::new(),
            notes: String::new(),
            bars: 0,
            count_in: 1,
            spoken_count: false,
            subdivision: 1,
            tempo: vec![Tempo::default()],
            cues: Vec::new(),
            tc_start: None,
            kind: Kind::Song,
            text: String::new(),
            stems: Vec::new(),
            analyze: None,
            mode: TempoMode::Grid,
            start_secs: 0.0,
            beats: Vec::new(),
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
    /// Shown with the song title, e.g. "12" or "3a"; may be empty.
    pub number: String,
    /// A streamer runs into the cue.
    pub streamer: bool,
    /// One of [`COLORS`], or empty: white.
    pub streamer_color: String,
    /// The streamer starts this many beats before the cue.
    pub streamer_beats: u32,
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
            number: String::new(),
            streamer: true,
            streamer_color: String::new(),
            streamer_beats: 4,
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
        for song in &mut self.songs {
            song.repair_audio();
            song.repair_values();
        }
        let c = &mut self.click;
        for db in [&mut c.accent_db, &mut c.beat_db, &mut c.sub_db] {
            *db = if db.is_finite() {
                db.clamp(-40.0, 0.0)
            } else {
                0.0
            };
        }
        self.export.repair();
    }
}

/// One of nine places on the conductor screen.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    TopLeft,
    Top,
    TopRight,
    Left,
    #[default]
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Place {
    pub const ALL: [Place; 9] = [
        Place::TopLeft,
        Place::Top,
        Place::TopRight,
        Place::Left,
        Place::Center,
        Place::Right,
        Place::BottomLeft,
        Place::Bottom,
        Place::BottomRight,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Place::TopLeft => "Top left",
            Place::Top => "Top",
            Place::TopRight => "Top right",
            Place::Left => "Left",
            Place::Center => "Centre",
            Place::Right => "Right",
            Place::BottomLeft => "Bottom left",
            Place::Bottom => "Bottom",
            Place::BottomRight => "Bottom right",
        }
    }

    /// Column and row, 0..=2.
    pub fn grid(self) -> (u8, u8) {
        let i = Place::ALL.iter().position(|p| *p == self).unwrap_or(4) as u8;
        (i % 3, i / 3)
    }
}

/// A part of the conductor screen: where, and how tall.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct Item {
    pub on: bool,
    pub place: Place,
    /// Height of its text, percent of the screen's height.
    pub size: f32,
}

impl Default for Item {
    fn default() -> Self {
        Item {
            on: true,
            place: Place::Center,
            size: 20.0,
        }
    }
}

/// What the conductor screen shows during a song. Everything else is black.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct Screen {
    /// Bar and beat, e.g. 17.3.
    pub bar_beat: Item,
    /// The text of the cue reached last.
    pub cue_text: Item,
    /// Song title and the number of the cue reached last.
    pub song_line: Item,
    /// The cue that comes next, and how long until then.
    pub next_cue: Item,
    /// A light for each beat of the bar, along the upper edge.
    pub beat_lights: bool,
    /// Width of streamers, percent of the screen's width.
    pub streamer_width: f32,
}

pub const MIN_ITEM: f32 = 3.0;
pub const MAX_ITEM: f32 = 60.0;

impl Default for Screen {
    fn default() -> Self {
        Screen {
            bar_beat: Item {
                on: true,
                place: Place::TopLeft,
                size: 22.0,
            },
            cue_text: Item {
                on: true,
                place: Place::Center,
                size: 24.0,
            },
            song_line: Item {
                on: true,
                place: Place::Bottom,
                size: 8.0,
            },
            next_cue: Item {
                on: true,
                place: Place::TopRight,
                size: 8.0,
            },
            beat_lights: true,
            streamer_width: 2.5,
        }
    }
}

/// What an entry of the setlist is.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Song,
    /// No click: its text fills the conductor screen while it is selected
    /// (e.g. for the host).
    Text,
}

impl Song {
    /// Stems with ids of their own, times that can be played.
    pub fn repair_audio(&mut self) {
        let mut seen = std::collections::HashSet::new();
        let mut next = self.next_stem_id().min(u64::MAX / 2);
        for st in &mut self.stems {
            if st.id == 0 || st.id > u64::MAX / 2 || !seen.insert(st.id) {
                next += 1;
                st.id = next;
                seen.insert(next);
            }
            if !st.offset_secs.is_finite() || st.offset_secs < 0.0 {
                st.offset_secs = 0.0;
            }
            if !st.gain_db.is_finite() {
                st.gain_db = 0.0;
            }
        }
        if self
            .analyze
            .is_some_and(|a| !self.stems.iter().any(|s| s.id == a))
        {
            self.analyze = None;
        }
        if !self.start_secs.is_finite() || self.start_secs < 0.0 {
            self.start_secs = 0.0;
        }
        self.beats.retain(|b| b.is_finite() && *b >= 0.0);
        self.beats.sort_by(f64::total_cmp);
        self.beats.dedup_by(|a, b| (*a - *b).abs() < 0.02);
    }

    /// Values as the editor offers them: it would put them right by itself
    /// as soon as the song is looked at, and that would count as an edit.
    fn repair_values(&mut self) {
        self.bars = self.bars.min(MAX_BARS);
        self.count_in = self.count_in.min(8);
        self.subdivision = self.subdivision.clamp(1, 4);
        for t in &mut self.tempo {
            t.bar = t.bar.clamp(1, MAX_BARS);
            t.beats = t.beats.clamp(1, 32);
            t.bpm = match t.bpm.is_finite() {
                true => t.bpm.clamp(*BPM.start(), *BPM.end()),
                false => 120.0,
            };
        }
        for c in &mut self.cues {
            c.bar = c.bar.clamp(1, MAX_BARS);
            c.beat = c.beat.clamp(1, 32);
            c.lead_beats = c.lead_beats.min(64);
            c.streamer_beats = c.streamer_beats.clamp(1, 64);
        }
    }

    /// An id for a new stem.
    pub fn next_stem_id(&self) -> Id {
        self.stems
            .iter()
            .map(|s| s.id)
            .max()
            .unwrap_or(0)
            .saturating_add(1)
    }

    pub fn is_text(&self) -> bool {
        self.kind == Kind::Text
    }

    /// Its own number, or `index + 1`.
    pub fn number_at(&self, index: usize) -> String {
        match self.number.trim() {
            "" => (index + 1).to_string(),
            n => n.to_string(),
        }
    }

    /// Beats in a bar of the count-in.
    pub fn count_in_beats(&self) -> u32 {
        crate::tempo::normalized(self)
            .first()
            .map_or(4, |t| t.beats)
    }
}

impl Show {
    /// The number the setlist shows for the entry at `index`.
    pub fn number(&self, index: usize) -> String {
        self.songs
            .get(index)
            .map_or((index + 1).to_string(), |s| s.number_at(index))
    }

    /// The entry with this number (letters in any case); a chosen number
    /// wins over a place in the setlist.
    pub fn by_number(&self, number: &str) -> Option<&Song> {
        let n = number.trim();
        if n.is_empty() {
            return None;
        }
        let chosen = self
            .songs
            .iter()
            .find(|s| s.number.trim().eq_ignore_ascii_case(n));
        chosen.or_else(|| {
            let place = n.parse::<usize>().ok()?.checked_sub(1)?;
            self.songs.get(place).filter(|s| s.number.trim().is_empty())
        })
    }

    /// Numbers that more than one entry has.
    pub fn twice(&self) -> Vec<String> {
        let all: Vec<String> = (0..self.songs.len())
            .map(|i| self.number(i).to_lowercase())
            .collect();
        let mut v: Vec<String> = (0..self.songs.len())
            .filter(|i| all.iter().filter(|n| **n == all[*i]).count() > 1)
            .map(|i| self.number(i))
            .collect();
        v.sort_by_key(|n| n.to_lowercase());
        v.dedup_by_key(|n| n.to_lowercase());
        v
    }

    /// The highest number the spoken count-ins need; 0: none.
    pub fn spoken_count_up_to(&self) -> u32 {
        self.songs
            .iter()
            .filter(|s| s.spoken_count && s.count_in > 0 && !s.is_text())
            .map(Song::count_in_beats)
            .max()
            .unwrap_or(0)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn songs_have_chosen_numbers_or_their_place() {
        let song = |id, number: &str| Song {
            id,
            number: number.into(),
            ..Song::default()
        };
        let show = Show {
            songs: vec![
                song(1, ""),
                song(2, "12"),
                song(3, ""),
                song(4, "3a"),
                song(5, ""),
            ],
            ..Show::default()
        };
        let numbers: Vec<String> = (0..5).map(|i| show.number(i)).collect();
        assert_eq!(numbers, ["1", "12", "3", "3a", "5"]);
        let id = |n: &str| show.by_number(n).map(|s| s.id);
        assert_eq!(id("12"), Some(2));
        assert_eq!(id(" 3A "), Some(4));
        assert_eq!(id("3"), Some(3));
        // Place 2 has a number of its own.
        assert_eq!(id("2"), None);
        assert_eq!(id(""), None);
        assert_eq!(id("99"), None);
        assert!(show.twice().is_empty());
        let mut s = show.clone();
        s.songs[4].number = "12".into();
        s.songs[0].number = "3".into();
        assert_eq!(s.twice(), ["12", "3"]);
        // A chosen number wins over a place.
        assert_eq!(s.by_number("3").map(|s| s.id), Some(1));
    }
}
