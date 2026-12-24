//! Show files from elsewhere: old ones, damaged ones, ones edited by hand.
#![allow(clippy::unwrap_used)]

use mae_core::blueprint;
use mae_core::export::file_name;
use mae_core::file::{load, parse, save};
use mae_core::show::{Show, Song};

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

#[test]
fn a_song_played_twice_gets_no_second_timecode_start() {
    let show = Show {
        songs: vec![Song {
            id: 1,
            title: "Opening".into(),
            number: "7".into(),
            bars: 40,
            tc_start: "01:00:00:00".parse().ok(),
            ..Song::default()
        }],
        ..Show::default()
    };
    let x = blueprint::read(
        r#"{"format": "showtime-exchange", "version": 1, "setlists": [{"entries": [
            {"kind": "song", "title": "Opening"}, {"kind": "song", "title": "Opening"}]}]}"#,
    )
    .unwrap();
    let out = blueprint::import(&show, &x, 0).finish(true);
    assert_eq!(out.songs.len(), 2);
    assert!(out.songs[0].tc_start.is_some());
    assert_eq!(
        (out.songs[1].tc_start, out.songs[1].number.as_str()),
        (None, "")
    );
    assert_eq!(out.songs[1].bars, 40);
}
