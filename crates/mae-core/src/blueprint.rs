//! Import from Blueprint: the songs and setlists of a Showtime exchange file
//! (`<name>.showtime.json`, written by Blueprint; format in Blueprint's
//! `docs/blueprint/exchange-format.md`).
//!
//! Each song of a setlist becomes a new song with title, tempo, length and
//! notes. Breaks, announcements, changeovers and encores are left out.

use crate::show::{Song, Tempo, BPM};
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

fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// The songs of setlist `setlist` of `x`, in order, each of them once. Breaks,
/// announcements and the like are left out.
pub fn songs(x: &Exchange, setlist: usize) -> Vec<Song> {
    let mut out: Vec<Song> = Vec::new();
    for e in x.setlists.get(setlist).iter().flat_map(|l| &l.entries) {
        let song = e.kind.trim().eq_ignore_ascii_case("song");
        if song && !out.iter().any(|s| same(&s.title, &e.title)) {
            out.push(new_song(x, e));
        }
    }
    out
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
        id: 1,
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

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
    fn a_setlist_gives_each_song_once() {
        let x = read(FILE).unwrap();
        let s = songs(&x, 0);
        let titles: Vec<_> = s.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, ["Opening", "ballad"]);
        assert!(s.iter().all(|s| s.id == 1 && !s.is_text()));
        // 180 s at 128 BPM in 4/4: 96 bars.
        assert_eq!(
            (s[0].bars, s[0].tempo[0].bpm, s[0].notes.as_str()),
            (96, 128.0, "Capo 2")
        );
        assert_eq!((s[1].bars, s[1].tempo[0].bpm), (0, 120.0));
        assert!(songs(&x, 1).is_empty(), "there is no second setlist");
    }

    #[test]
    fn other_files_are_refused() {
        assert!(read("{}").is_err());
        assert!(read(r#"{"format":"other"}"#).is_err());
        assert!(read(r#"{"format":"showtime-exchange","version":2,"setlists":[{}]}"#).is_err());
        assert!(read(r#"{"format":"showtime-exchange","version":1}"#).is_err());
    }
}
