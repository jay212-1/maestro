//! Song files from elsewhere: old ones, damaged ones, ones edited by hand,
//! and old shows split into songs.
#![allow(clippy::unwrap_used)]

use mae_core::export::{file_name, Cut};
use mae_core::file::{load, parse, save};
use mae_core::library::{needs_split, split};
use mae_core::show::{ClickSound, Cue, FrameRate, Kind, Show, Song, Stem};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A show as Maestro 0.x wrote it, with the fields that are gone since 1.0.
const OLD: &str = r#"{
  "schema_version": 1, "name": "Gala", "rate": "25", "lead": 3, "on_loss": "stop",
  "songs": [
    {"id": 1, "title": "Opening", "bars": 16, "count_in": 2, "goes_on": true,
     "tempo": [{"bar": 1, "bpm": 98.5, "beats": 4, "unit": 4}, {"bar": 9, "bpm": 120, "ramp": true}],
     "cues": [{"bar": 5, "beat": 1, "text": "Verse", "audio": "Announcements/Verse.wav", "lead_beats": 4}],
     "tc_start": "01:00:00:00"},
    {"id": 2, "kind": "text", "text": "Hello"}
  ]}"#;

#[test]
fn old_shows_open_and_are_written_as_new_ones() {
    let s = parse(OLD).unwrap();
    assert_eq!(s.songs.len(), 2);
    let a = &s.songs[0];
    assert_eq!((a.bars, a.count_in, a.tempo.len()), (16, 2, 2));
    assert_eq!(a.tempo[1].bpm, 120.0);
    assert_eq!(a.cues[0].audio, "Announcements/Verse.wav");
    assert_eq!(a.tc_start.unwrap().to_string(), "01:00:00:00");
    assert!(s.songs[1].is_text());
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("Gala.maestro");
    save(&s, &p).unwrap();
    assert_eq!(load(&p).unwrap(), s);
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(text.contains(&format!(
        "\"schema_version\": {}",
        mae_core::show::SCHEMA_VERSION
    )));
}

#[test]
fn a_file_saved_by_a_text_editor_opens() {
    let s = parse("\u{feff}{\"schema_version\": 2, \"name\": \"Gala\"}").unwrap();
    assert_eq!(s.name, "Gala");
}

#[test]
fn export_settings_nobody_can_choose_are_put_right() {
    let s = parse(
        r#"{"schema_version": 2, "export": {"rate": 0, "bits": 7, "kbps": 1, "gap_secs": -4}}"#,
    )
    .unwrap();
    let e = &s.export;
    assert_eq!((e.rate, e.bits, e.kbps, e.gap_secs), (48_000, 24, 256, 0.0));
}

#[test]
fn file_names_fit_every_disk() {
    for name in ["夜".repeat(300), "a".repeat(300), "é ".repeat(200)] {
        let n = file_name(&name);
        assert!(n.len() <= 200, "{} bytes", n.len());
        assert_eq!(n, n.trim_end_matches([' ', '.']));
    }
    // Names Windows keeps for devices.
    for name in ["con", "AUX", "Nul.tar", "lpt1"] {
        assert_ne!(file_name(name), name);
    }
    assert_eq!(file_name("Console"), "Console");
}

/// Every file in `dir` with what is in it.
fn contents(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_file())
        .map(|p| (p.clone(), std::fs::read(&p).unwrap()))
        .collect()
}

/// An old show with a text, two songs of the same name and one that has the
/// name of the show file.
fn setlist() -> Show {
    let song = |id, title: &str| Song {
        id,
        title: title.into(),
        bars: 8,
        ..Song::default()
    };
    let mut show = Show {
        name: "Gala".into(),
        rate: FrameRate::F30,
        songs: vec![
            Song {
                number: "7".into(),
                tc_start: "01:00:00:00".parse().ok(),
                stems: vec![Stem {
                    id: 1,
                    file: "Audio/Opening.wav".into(),
                    ..Stem::default()
                }],
                cues: vec![Cue {
                    audio: "Announcements/Verse.wav".into(),
                    streamer_beats: 8,
                    ..Cue::default()
                }],
                ..song(4, "Opening")
            },
            Song {
                kind: Kind::Text,
                text: "Hello".into(),
                ..song(5, "Welcome")
            },
            song(6, "Opening"),
            song(7, "Gala"),
        ],
        ..Show::default()
    };
    show.click.sound = ClickSound::Wood;
    show.export.cut = Cut::Setlist;
    show.export.kbps = 320;
    show
}

#[test]
fn an_old_show_becomes_one_file_per_song() {
    let dir = tempfile::tempdir().unwrap();
    let at = |p: &str| dir.path().join(p);
    let show = setlist();
    // As an old version wrote it: not a byte of it may change.
    let old = serde_json::to_string(&show).unwrap();
    std::fs::write(at("Gala.maestro"), &old).unwrap();
    std::fs::write(at("Opening.maestro"), "somebody's own file").unwrap();
    let before = contents(dir.path());

    let loaded = load(&at("Gala.maestro")).unwrap();
    assert!(needs_split(&loaded));
    let made = split(&loaded, &at("Gala.maestro")).unwrap();
    assert_eq!(
        made,
        [
            at("Opening 2.maestro"),
            at("Opening 3.maestro"),
            at("Gala 2.maestro")
        ],
        "in the order of the show, without the text"
    );
    let after = contents(dir.path());
    assert_eq!(after.len(), before.len() + 3, "nothing else is left there");
    for (path, was) in &before {
        assert_eq!(after.get(path), Some(was), "{}", path.display());
    }

    let first = load(&made[0]).unwrap();
    assert!(!needs_split(&first));
    assert_eq!(first.name, "Opening");
    assert_eq!((first.click, first.rate), (show.click, show.rate));
    assert_eq!((first.export.cut, first.export.kbps), (Cut::Songs, 320));
    // The song as it was, its files still relative to the same folder.
    assert_eq!(first.songs[0].stems[0].file, "Audio/Opening.wav");
    assert_eq!(
        first.songs,
        [Song {
            id: 1,
            ..show.songs[0].clone()
        }]
    );
    for p in &made {
        assert_eq!(load(p).unwrap().songs.len(), 1);
    }
}

#[test]
fn a_show_without_songs_gives_no_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Gala.maestro");
    let mut show = Show::default();
    assert!(split(&show, &path).unwrap().is_empty());
    show.songs.push(Song {
        kind: Kind::Text,
        ..Song::default()
    });
    assert!(split(&show, &path).unwrap().is_empty());
    assert!(contents(dir.path()).is_empty());
}

#[test]
fn a_split_into_a_folder_that_is_gone_fails() {
    let dir = tempfile::tempdir().unwrap();
    let gone = dir.path().join("gone");
    assert!(split(&setlist(), &gone.join("Gala.maestro")).is_err());
    assert!(!gone.exists());
}
