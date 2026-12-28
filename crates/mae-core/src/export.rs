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
        /// Of all of them: without those with the role Click.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        no_click: bool,
    },
    Silence,
}

impl Content {
    pub fn label(&self) -> String {
        match self {
            Content::Click => "Click".into(),
            Content::Cues => "Cues".into(),
            Content::ClickCues => "Click + cues".into(),
            Content::Stems {
                role,
                side,
                no_click,
            } => {
                let what = match role.trim() {
                    "" if *no_click => "All audio, no click".to_string(),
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
    /// The setlist in one file (up to 1.4): exported like [`Cut::Songs`].
    Setlist,
}

/// What is heard in the video.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Sound {
    #[default]
    None,
    /// The stems, without click tracks.
    Song,
    ClickCues,
    All,
}

impl Sound {
    pub const ALL: [Sound; 4] = [Sound::None, Sound::Song, Sound::ClickCues, Sound::All];

    pub fn label(self) -> &'static str {
        match self {
            Sound::None => "No sound",
            Sound::Song => "Song",
            Sound::ClickCues => "Click + cues",
            Sound::All => "Song, click + cues",
        }
    }
}

/// The conductor screen as a video file.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct Video {
    pub on: bool,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub sound: Sound,
}

impl Video {
    pub const SIZES: [(u32, u32); 4] = [(1280, 720), (1920, 1080), (3840, 2160), (1024, 768)];
    pub const FPS: [u32; 5] = [24, 25, 30, 50, 60];
}

impl Default for Video {
    fn default() -> Self {
        Video {
            on: false,
            width: 1920,
            height: 1080,
            fps: 50,
            sound: Sound::None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Export {
    /// Audio files are made.
    pub audio: bool,
    pub video: Video,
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
    /// Not used any more, like `gap_secs`, `set_tc` and `start_tc`: kept as
    /// files up to 1.4 have them.
    pub cut: Cut,
    pub gap_secs: f64,
    pub set_tc: bool,
    /// Where the files go; empty: "Export" next to the song's file.
    pub folder: String,
    pub start_tc: Option<crate::show::Timecode>,
}

impl Default for Export {
    fn default() -> Self {
        Export {
            audio: true,
            video: Video::default(),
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
    /// Settings nobody can choose (a file edited by hand, a damaged one)
    /// become ones that work.
    pub fn repair(&mut self) {
        if ![44_100, 48_000].contains(&self.rate) {
            self.rate = 48_000;
        }
        if ![16, 24].contains(&self.bits) {
            self.bits = 24;
        }
        if !(96..=320).contains(&self.kbps) {
            self.kbps = 256;
        }
        self.gap_secs = match self.gap_secs.is_finite() {
            true => self.gap_secs.clamp(0.0, 600.0),
            false => 5.0,
        };
        let v = &mut self.video;
        if !Video::SIZES.contains(&(v.width, v.height)) {
            (v.width, v.height) = (1920, 1080);
        }
        if !Video::FPS.contains(&v.fps) {
            v.fps = 50;
        }
        for c in &mut self.channels {
            if !c.gain_db.is_finite() {
                c.gain_db = 0.0;
            }
        }
    }

    /// Files of `channels` channels each.
    pub fn file_channels(&self) -> usize {
        match self.split {
            true => 1,
            false => self.channels.len(),
        }
    }

    /// What keeps the export from being made.
    pub fn problem(&self) -> Option<String> {
        if !self.audio {
            return (!self.video.on).then(|| "Choose audio files, a video or both".into());
        }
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
            no_click: role.is_empty(),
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

/// Characters and bytes a file name may have; endings come on top (systems
/// allow 255).
const MAX_CHARS: usize = 120;
const MAX_BYTES: usize = 200;

/// Names Windows keeps for devices, whatever ending they have.
fn reserved(name: &str) -> bool {
    let first = name.split('.').next().unwrap_or_default().trim_end();
    let n = first.to_ascii_uppercase();
    ["CON", "PRN", "AUX", "NUL"].contains(&n.as_str())
        || ["COM", "LPT"].iter().any(|d| {
            n.strip_prefix(d)
                .is_some_and(|x| x.len() == 1 && ("1"..="9").contains(&x))
        })
}

/// The start of `s`, at most this long, without spaces and dots at its end.
fn cut(s: &str, chars: usize, bytes: usize) -> &str {
    let end = s
        .char_indices()
        .take(chars)
        .map(|(i, c)| i + c.len_utf8())
        .take_while(|end| *end <= bytes)
        .last()
        .unwrap_or(0);
    s[..end].trim_end_matches([' ', '.'])
}

/// A name that is safe as a file name on every system.
pub fn file_name(name: &str) -> String {
    file_name_with(name, "")
}

/// `name` and `end` (" - Click"): a long name is cut, not its end.
pub fn file_name_with(name: &str, end: &str) -> String {
    let end = clean(end);
    let end = cut(&end, MAX_CHARS / 2, MAX_BYTES / 2);
    let name = clean(name);
    let name = cut(
        name.trim_start_matches([' ', '.']),
        MAX_CHARS - end.chars().count(),
        MAX_BYTES - end.len(),
    );
    match name {
        "" => format!("Untitled{end}"),
        n if end.is_empty() && reserved(n) => format!("_{n}"),
        n => format!("{n}{end}"),
    }
}

fn clean(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn audio_or_video_or_both() {
        // A file from before the video: audio as ever.
        let mut e: Export = serde_json::from_str(r#"{"video":{"width":7,"fps":0}}"#).unwrap();
        e.repair();
        assert!(e.audio && e.video == Video::default());
        e.channels.clear();
        assert!(e.problem().is_some());
        e.audio = false;
        assert!(e.problem().is_some());
        e.video.on = true;
        assert_eq!(e.problem(), None);
    }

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
            "All audio, no click L"
        );
    }

    #[test]
    fn settings_of_a_setlist_export_are_still_read() {
        let text = r#"{"cut":"setlist","gap_secs":2.5,"set_tc":false,"start_tc":"01:00:00:00",
            "format":"mp3","folder":"Out"}"#;
        let e: Export = serde_json::from_str(text).unwrap();
        assert_eq!((e.cut, e.gap_secs, e.set_tc), (Cut::Setlist, 2.5, false));
        assert_eq!(e.start_tc.unwrap().to_string(), "01:00:00:00");
        assert_eq!((e.format, e.folder.as_str()), (Format::Mp3, "Out"));
        let back: Export = serde_json::from_str(&serde_json::to_string(&e).unwrap()).unwrap();
        assert_eq!(back, e);
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(file_name("AC/DC: Live?"), "AC-DC- Live-");
        assert_eq!(file_name("  ..  "), "Untitled");
        assert_eq!(file_name("Ünïcödé ok"), "Ünïcödé ok");
    }
}
