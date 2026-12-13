//! What an export makes: which channels, which files, which format.

use serde::{Deserialize, Serialize};

/// What a channel of the export carries.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Content {
    Click,
    /// Announcements.
    Cues,
    ClickCues,
    /// The stems with this role (empty: all of them), one side or both.
    Stems {
        role: String,
        side: Side,
    },
    Silence,
}

impl Content {
    pub fn label(&self) -> String {
        match self {
            Content::Click => "Click".into(),
            Content::Cues => "Cues".into(),
            Content::ClickCues => "Click + cues".into(),
            Content::Stems { role, side } => {
                let what = match role.trim() {
                    "" => "All audio".to_string(),
                    r => r.to_string(),
                };
                match side {
                    Side::Both => what,
                    s => format!("{what} {}", s.label()),
                }
            }
            Content::Silence => "Silence".into(),
        }
    }
}

/// Of a stereo file.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// Left and right together (mono).
    #[default]
    Both,
    Left,
    Right,
}

impl Side {
    pub const ALL: [Side; 3] = [Side::Both, Side::Left, Side::Right];

    pub fn label(self) -> &'static str {
        match self {
            Side::Both => "(mono)",
            Side::Left => "L",
            Side::Right => "R",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Channel {
    pub name: String,
    pub content: Content,
    pub gain_db: f32,
}

impl Default for Channel {
    fn default() -> Self {
        Channel {
            name: "Click".into(),
            content: Content::Click,
            gain_db: 0.0,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    #[default]
    Wav,
    /// Mono or stereo only.
    Mp3,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Cut {
    /// A file for each song.
    #[default]
    Songs,
    /// The setlist in one file, songs one after the other.
    Setlist,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Export {
    pub channels: Vec<Channel>,
    pub format: Format,
    /// 44100 or 48000.
    pub rate: u32,
    /// 16 or 24 (WAV).
    pub bits: u16,
    /// MP3 bit rate, kbit/s.
    pub kbps: u32,
    /// Each channel a file of its own (mono).
    pub split: bool,
    pub cut: Cut,
    /// Between songs of the setlist file.
    pub gap_secs: f64,
    /// After a setlist export, the songs' timecode starts follow the file.
    pub set_tc: bool,
    /// Where the files went last time; empty: "Export" next to the show.
    pub folder: String,
    /// Where the setlist file starts on the timecode; none: where its first
    /// song starts now, or 00:00:00:00.
    pub start_tc: Option<crate::show::Timecode>,
}

impl Default for Export {
    fn default() -> Self {
        Export {
            channels: Preset::Stereo.channels(),
            format: Format::Wav,
            rate: 48_000,
            bits: 24,
            kbps: 256,
            split: false,
            cut: Cut::Songs,
            gap_secs: 5.0,
            set_tc: true,
            folder: String::new(),
            start_tc: None,
        }
    }
}

impl Export {
    /// Files of `channels` channels each.
    pub fn file_channels(&self) -> usize {
        match self.split {
            true => 1,
            false => self.channels.len(),
        }
    }

    /// What keeps the export from being made.
    pub fn problem(&self) -> Option<String> {
        if self.channels.is_empty() {
            return Some("Add a channel first".into());
        }
        if self.format == Format::Mp3 && self.file_channels() > 2 {
            return Some(
                "MP3 holds one or two channels: split the channels into files, or export WAV"
                    .into(),
            );
        }
        None
    }
}

/// Layouts to start from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    /// Left click, right cues.
    Stereo,
    /// Click and cues on one channel.
    Mono,
    /// The song left and right, click, cues.
    WithSong,
    /// Eight channels for the playback rig.
    Rig,
}

impl Preset {
    pub const ALL: [Preset; 4] = [Preset::Stereo, Preset::Mono, Preset::WithSong, Preset::Rig];

    pub fn label(self) -> &'static str {
        match self {
            Preset::Stereo => "Stereo: click left, cues right",
            Preset::Mono => "Mono: click and cues",
            Preset::WithSong => "Song L/R, click, cues",
            Preset::Rig => "Playback rig, 8 channels",
        }
    }

    pub fn channels(self) -> Vec<Channel> {
        let ch = |name: &str, content: Content| Channel {
            name: name.into(),
            content,
            gain_db: 0.0,
        };
        let stems = |role: &str, side: Side| Content::Stems {
            role: role.into(),
            side,
        };
        match self {
            Preset::Stereo => vec![ch("Click", Content::Click), ch("Cues", Content::Cues)],
            Preset::Mono => vec![ch("Click + cues", Content::ClickCues)],
            Preset::WithSong => vec![
                ch("Song L", stems("", Side::Left)),
                ch("Song R", stems("", Side::Right)),
                ch("Click", Content::Click),
                ch("Cues", Content::Cues),
            ],
            Preset::Rig => vec![
                ch("Click", Content::Click),
                ch("Cues", Content::Cues),
                ch("Pads L", stems("Pads", Side::Left)),
                ch("Pads R", stems("Pads", Side::Right)),
                ch("BV L", stems("BV", Side::Left)),
                ch("BV R", stems("BV", Side::Right)),
                ch("Keys L", stems("Keys", Side::Left)),
                ch("Keys R", stems("Keys", Side::Right)),
            ],
        }
    }
}

/// A name that is safe as a file name on every system.
pub fn file_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let s = s.trim().trim_matches('.').trim().to_string();
    match s.is_empty() {
        true => "Untitled".into(),
        false => s.chars().take(120).collect(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn mp3_takes_two_channels_at_most() {
        let mut e = Export::default();
        assert_eq!(e.problem(), None);
        e.format = Format::Mp3;
        assert_eq!(e.problem(), None);
        e.channels = Preset::Rig.channels();
        assert!(e.problem().is_some());
        e.split = true;
        assert_eq!(e.problem(), None);
        e.channels.clear();
        assert!(e.problem().is_some());
    }

    #[test]
    fn settings_survive_the_file() {
        let e = Export {
            channels: Preset::Rig.channels(),
            ..Export::default()
        };
        let back: Export = serde_json::from_str(&serde_json::to_string(&e).unwrap()).unwrap();
        assert_eq!(back, e);
        assert_eq!(e.channels[2].content.label(), "Pads L");
        assert_eq!(
            Preset::WithSong.channels()[0].content.label(),
            "All audio L"
        );
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(file_name("AC/DC: Live?"), "AC-DC- Live-");
        assert_eq!(file_name("  ..  "), "Untitled");
        assert_eq!(file_name("Ünïcödé ok"), "Ünïcödé ok");
    }
}
