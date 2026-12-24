//! Import from Blueprint: the songs and setlists of a Showtime exchange file
//! (`<name>.showtime.json`, written by Blueprint; format in Blueprint's
//! `docs/blueprint/exchange-format.md`).
//!
//! A song already in the show (same title) keeps everything it has here:
//! tempo map, cues, notes. New songs get title, tempo, length and notes.
//! Breaks, announcements, changeovers and encores become text entries.

use crate::show::{Id, Kind, Show, Song, Tempo, BPM};
use serde::Deserialize;

pub const FORMAT: &str = "showtime-exchange";
pub const VERSION: u32 = 1;

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Exchange {
    pub format: String,
    pub version: u32,
    pub songs: Vec<ExSong>,
    pub setlists: Vec<ExSetlist>,
}

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct ExSong {
    pub title: String,
    pub bpm: Option<f64>,
    pub duration: Option<f64>,
    pub notes: String,
}

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct ExSetlist {
    pub name: String,
    pub entries: Vec<ExEntry>,
}

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct ExEntry {
    pub kind: String,
    pub title: String,
    pub duration: Option<f64>,
    pub notes: String,
}

/// Read an exchange file; refuses other files and newer versions.
pub fn read(json: &str) -> Result<Exchange, String> {
    let x: Exchange = serde_json::from_str(json.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("This is not a Showtime exchange file: {e}"))?;
    if x.format != FORMAT {
        return Err("This is not a Showtime exchange file.".into());
    }
    if x.version > VERSION {
        return Err(format!(
            "The file is from a newer Blueprint (version {}): update Maestro.",
            x.version
        ));
    }
    if x.setlists.is_empty() {
        return Err("The file has no setlist. Blueprint 1.0.1 or newer writes them.".into());
    }
    Ok(x)
}

/// The show after the import, and what of the old setlist is not in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Import {
    pub show: Show,
    /// Entries of the show that the setlist does not have (in their order).
    pub missing: Vec<Id>,
}

fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

fn label(kind: &str) -> String {
    let mut c = kind.trim().chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => "Text".into(),
    }
}

/// The setlist `n` of `x` as the show's setlist. Nothing is removed yet:
/// [`Import::finish`] decides about [`Import::missing`].
pub fn import(show: &Show, x: &Exchange, n: usize) -> Import {
    let mut out = show.clone();
    out.songs.clear();
    let mut left: Vec<Song> = show.songs.clone();
    let mut next = show.next_id();
    let Some(list) = x.setlists.get(n) else {
        return Import {
            missing: Vec::new(),
            show: show.clone(),
        };
    };
    for e in &list.entries {
        let text = e.kind.trim().to_lowercase() != "song";
        let words = match e.title.trim() {
            "" => label(&e.kind),
            t => t.to_string(),
        };
        let found = left.iter().position(|s| match text {
            false => !s.is_text() && same(&s.title, &e.title),
            true => s.is_text() && same(&s.text, &words) && same(&s.title, &label(&e.kind)),
        });
        if let Some(i) = found {
            out.songs.push(left.remove(i));
            continue;
        }
        // The same song a second time: a copy of the one already taken.
        let again = (!text)
            .then(|| {
                out.songs
                    .iter()
                    .find(|s| !s.is_text() && same(&s.title, &e.title))
            })
            .flatten();
        let mut song = match (again, text) {
            // Its place on the timecode and its number stay with the first.
            (Some(s), _) => Song {
                tc_start: None,
                number: String::new(),
                ..s.clone()
            },
            (None, false) => new_song(x, e),
            (None, true) => Song {
                title: label(&e.kind),
                kind: Kind::Text,
                text: words.clone(),
                ..Song::default()
            },
        };
        song.id = next;
        next += 1;
        out.songs.push(song);
    }
    let missing = left.iter().map(|s| s.id).collect();
    out.songs.extend(left);
    Import { show: out, missing }
}

fn new_song(x: &Exchange, e: &ExEntry) -> Song {
    let lib = x.songs.iter().find(|s| same(&s.title, &e.title));
    let bpm = lib
        .and_then(|s| s.bpm)
        .filter(|b| b.is_finite())
        .unwrap_or(120.0)
        .clamp(*BPM.start(), *BPM.end());
    let secs = e
        .duration
        .or(lib.and_then(|s| s.duration))
        .filter(|d| d.is_finite() && *d > 0.0);
    // In 4/4: the length as bars, 0 (until stopped) if it is not known.
    let bars = secs.map_or(0, |d| {
        ((d * bpm / 60.0 / 4.0).round() as u32).clamp(1, crate::show::MAX_BARS)
    });
    let notes = [lib.map_or("", |s| s.notes.trim()), e.notes.trim()]
        .iter()
        .filter(|n| !n.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join("\n");
    Song {
        title: e.title.trim().to_string(),
        bars,
        notes,
        tempo: vec![Tempo {
            bpm,
            ..Tempo::default()
        }],
        ..Song::default()
    }
}

impl Import {
    /// `keep`: the missing entries stay, after the setlist; else they go.
    pub fn finish(mut self, keep: bool) -> Show {
        if !keep {
            self.show.songs.retain(|s| !self.missing.contains(&s.id));
        }
        self.show
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::show::Cue;

    const FILE: &str = r#"{
      "format": "showtime-exchange", "version": 1, "inputs": [{"channel": 1}],
      "songs": [
        {"title": "Opening", "bpm": 128.0, "duration": 180.0, "notes": "Capo 2", "key": "E"},
        {"title": "Ballad", "bpm": null, "duration": null}
      ],
      "setlists": [{"name": "Tour", "entries": [
        {"kind": "song", "title": "Opening", "duration": 180.0, "transition": "gap"},
        {"kind": "announcement", "title": "Thank you!", "duration": 60.0},
        {"kind": "song", "title": "ballad"},
        {"kind": "break", "title": ""},
        {"kind": "song", "title": "Opening"}
      ]}]
    }"#;

    #[test]
    fn a_new_show_gets_songs_and_texts() {
        let x = read(FILE).unwrap();
        let i = import(&Show::default(), &x, 0);
        assert!(i.missing.is_empty());
        let s = &i.show.songs;
        let t: Vec<_> = s
            .iter()
            .map(|s| (s.is_text(), s.title.as_str(), s.text.as_str()))
            .collect();
        assert_eq!(
            t,
            [
                (false, "Opening", ""),
                (true, "Announcement", "Thank you!"),
                (false, "ballad", ""),
                (true, "Break", "Break"),
                (false, "Opening", ""),
            ]
        );
        // 180 s at 128 BPM in 4/4: 96 bars.
        assert_eq!(
            (s[0].bars, s[0].tempo[0].bpm, s[0].notes.as_str()),
            (96, 128.0, "Capo 2")
        );
        assert_eq!((s[2].bars, s[2].tempo[0].bpm), (0, 120.0));
        let ids: std::collections::HashSet<_> = s.iter().map(|s| s.id).collect();
        assert_eq!(ids.len(), 5);
    }

    #[test]
    fn again_keeps_tempo_maps_and_asks_about_the_rest() {
        let x = read(FILE).unwrap();
        let mut show = import(&Show::default(), &x, 0).finish(true);
        // Edited in Maestro since.
        show.songs[0].tempo[0].bpm = 131.0;
        show.songs[0].cues.push(Cue::default());
        let extra = Song {
            id: 99,
            title: "Not in Blueprint".into(),
            ..Song::default()
        };
        show.songs.insert(1, extra);
        let i = import(&show, &x, 0);
        assert_eq!(i.missing, [99]);
        let s = &i.show.songs;
        assert_eq!((s[0].tempo[0].bpm, s[0].cues.len()), (131.0, 1));
        assert_eq!(s.last().unwrap().id, 99);
        let ids: Vec<_> = show
            .songs
            .iter()
            .filter(|s| s.id != 99)
            .map(|s| s.id)
            .collect();
        let again: Vec<_> = s.iter().filter(|s| s.id != 99).map(|s| s.id).collect();
        assert_eq!(ids, again, "the same entries, nothing new");
        assert_eq!(i.clone().finish(false).songs.len(), 5);
        assert_eq!(i.finish(true).songs.len(), 6);
    }

    #[test]
    fn other_files_are_refused() {
        assert!(read("{}").is_err());
        assert!(read(r#"{"format":"other"}"#).is_err());
        assert!(read(r#"{"format":"showtime-exchange","version":2,"setlists":[{}]}"#).is_err());
        assert!(read(r#"{"format":"showtime-exchange","version":1}"#).is_err());
    }
}
