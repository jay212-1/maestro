//! Things that went wrong in the window once, each driven as a person does.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use mae_core::ipc::ToEngine;
use mae_core::show::{Cue, Show, Song, Stem};
use maestro::{App, Mode};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

type H = Harness<'static, App>;

fn config() {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap().keep();
        std::env::set_var("MAESTRO_CONFIG_DIR", &dir);
        dir
    });
}

fn harness() -> H {
    config();
    let mut app = App::new(&egui::Context::default(), None, false);
    app.dialogs = false;
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 1000.0))
        .build_ui_state(
            |ui, app: &mut App| {
                maestro::theme::apply(ui.ctx());
                app.logic(ui.ctx());
                app.ui_root(ui);
            },
            app,
        );
    settle(&mut h);
    h
}

fn settle(h: &mut H) {
    for _ in 0..4 {
        h.step();
    }
}

fn song(id: u64, title: &str) -> Song {
    Song {
        id,
        title: title.into(),
        bars: 16,
        ..Song::default()
    }
}

/// A show file with these songs, open.
fn open(h: &mut H, dir: &Path, name: &str, songs: Vec<Song>) -> PathBuf {
    let path = file(dir, name, songs);
    h.state_mut().open(&path);
    settle(h);
    path
}

fn file(dir: &Path, name: &str, songs: Vec<Song>) -> PathBuf {
    let path = dir.join(format!("{name}.maestro"));
    let show = Show {
        name: name.into(),
        songs,
        ..Show::default()
    };
    mae_core::file::save(&show, &path).unwrap();
    path
}

fn show(h: &H) -> &Show {
    &h.state().doc.as_ref().unwrap().show
}

fn undo(h: &mut H) {
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    settle(h);
}

fn press(h: &mut H, label: &str) {
    h.get_by_label(label).scroll_to_me();
    settle(h);
    h.get_by_label(label).click();
    settle(h);
}

/// A beat at 120 BPM.
fn beat(path: &Path, secs: u32) {
    let (rate, n) = (8000u32, 8000 * secs);
    let mut b = Vec::new();
    b.extend(b"RIFF");
    b.extend((36 + n * 2).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(rate.to_le_bytes());
    b.extend((rate * 2).to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend((n * 2).to_le_bytes());
    for i in 0..n {
        let t = (i % 4000) as f32 / 8000.0;
        let v = ((t * 900.0).sin() * (-t * 18.0).exp() * 20_000.0) as i16;
        b.extend(v.to_le_bytes());
    }
    std::fs::write(path, b).unwrap();
}

#[test]
fn undo_goes_past_a_cue_that_moved_in_the_list() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    let cue = |bar, text: &str| Cue {
        bar,
        text: text.into(),
        ..Cue::default()
    };
    // Out of order, as after typing a new bar: EDIT puts them in order.
    let mut s = song(1, "Opening");
    s.cues = vec![cue(9, "Chorus"), cue(3, "Verse")];
    open(&mut h, dir.path(), "Tour", vec![s, song(2, "Finale")]);
    press(&mut h, "Duplicate");
    assert_eq!(show(&h).songs.len(), 3);
    std::thread::sleep(Duration::from_millis(1100));
    h.state_mut().edit = Some(1);
    settle(&mut h);
    assert_eq!(show(&h).songs[0].cues[0].text, "Verse", "in order");
    for _ in 0..3 {
        // Slower than edits are taken together.
        std::thread::sleep(Duration::from_millis(1100));
        undo(&mut h);
    }
    assert_eq!(show(&h).songs.len(), 2, "the copy is gone again");
}

#[test]
fn undo_and_redo() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    open(&mut h, dir.path(), "Tour", vec![song(1, "A"), song(2, "B")]);
    press(&mut h, "Delete");
    std::thread::sleep(Duration::from_millis(1100));
    press(&mut h, "Delete");
    assert!(show(&h).songs.is_empty());
    undo(&mut h);
    assert_eq!(show(&h).songs.len(), 1);
    // Shift brings back what was undone; it must not undo once more.
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    settle(&mut h);
    assert!(show(&h).songs.is_empty(), "{}", show(&h).songs.len());
    undo(&mut h);
    undo(&mut h);
    assert_eq!(show(&h).songs.len(), 2);
}

#[test]
fn a_damaged_file_does_not_close_the_open_show() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    let path = open(&mut h, dir.path(), "Tour", vec![song(1, "A")]);
    let bad = dir.path().join("Bad.maestro");
    std::fs::write(&bad, "{ \"schema_version\": 2, \"songs\": [").unwrap();
    h.state_mut().open(&bad);
    settle(&mut h);
    assert!(h.state().notice_text().unwrap().contains("Could not open"));
    assert_eq!(h.state().doc.as_ref().unwrap().path, path);
}

#[test]
fn a_copy_of_a_song_is_not_on_the_timecode() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    let mut s = song(1, "Opening");
    s.tc_start = "01:00:00:00".parse().ok();
    open(&mut h, dir.path(), "Tour", vec![s]);
    press(&mut h, "Duplicate");
    let s = &show(&h).songs;
    assert_eq!(s.len(), 2);
    // Two songs at one place: the screens would follow the copy.
    assert!(s[0].tc_start.is_some() && s[1].tc_start.is_none());
}

#[test]
fn a_tempo_found_for_one_show_stays_out_of_the_next() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    beat(&dir.path().join("a.wav"), 40);
    let mut s = song(1, "Opening");
    s.stems = vec![Stem {
        id: 1,
        file: "a.wav".into(),
        role: "Song".into(),
        ..Stem::default()
    }];
    open(&mut h, dir.path(), "One", vec![s]);
    press(&mut h, "Detect tempo");
    assert!(h.state().detecting());
    let other = file(dir.path(), "Two", vec![song(1, "Something else")]);
    h.state_mut().open(&other);
    for _ in 0..500 {
        settle(&mut h);
        if !h.state().detecting() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    settle(&mut h);
    let s = &show(&h).songs[0];
    assert_eq!(s.title, "Something else");
    assert!(s.beats.is_empty(), "{} beats", s.beats.len());
}

#[test]
fn an_export_sets_the_starts_only_in_its_own_show() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    let path = file(dir.path(), "One", vec![song(1, "A"), song(2, "B")]);
    let mut s = mae_core::file::load(&path).unwrap();
    s.export.cut = mae_core::export::Cut::Setlist;
    mae_core::file::save(&s, &path).unwrap();
    h.state_mut().open(&path);
    settle(&mut h);
    h.state_mut().start_export();
    assert!(h.state().exporting());
    // Before the result is taken: another show, songs with the same ids.
    let other = file(dir.path(), "Two", vec![song(1, "X"), song(2, "Y")]);
    h.state_mut().open(&other);
    for _ in 0..500 {
        settle(&mut h);
        if !h.state().exporting() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!h.state().exporting());
    assert!(show(&h).songs.iter().all(|s| s.tc_start.is_none()));
}

#[test]
fn the_export_window_changes_nothing_by_itself() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    let path = file(dir.path(), "Tour", vec![song(1, "A"), song(2, "B")]);
    let mut s = mae_core::file::load(&path).unwrap();
    s.export.cut = mae_core::export::Cut::Setlist;
    mae_core::file::save(&s, &path).unwrap();
    h.state_mut().open(&path);
    settle(&mut h);
    let before = show(&h).clone();
    h.state_mut().toggle_export();
    settle(&mut h);
    assert_eq!(*show(&h), before);
    assert!(!h.state().doc.as_ref().unwrap().dirty);
}

#[test]
fn a_new_show_starts_listening_at_its_beginning() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    open(&mut h, dir.path(), "One", vec![song(1, "A")]);
    // The marker, set by a click into the timeline.
    h.drag_at(egui::pos2(800.0, 330.0));
    h.drop_at(egui::pos2(800.0, 330.0));
    settle(&mut h);
    let from = |h: &mut H| {
        h.state_mut().sent.clear();
        h.key_press(Key::Space);
        settle(h);
        h.state()
            .sent
            .iter()
            .find_map(|m| match m {
                ToEngine::Preview { from, .. } => Some(*from),
                _ => None,
            })
            .unwrap()
    };
    assert!(from(&mut h) > 1.0, "the marker is set");
    open(&mut h, dir.path(), "Two", vec![song(1, "B")]);
    assert_eq!(from(&mut h), 0.0);
}

#[test]
fn audio_that_comes_back_or_changes_is_read_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    let mut s = song(1, "Opening");
    s.stems = vec![Stem {
        id: 1,
        file: "a.wav".into(),
        role: "Song".into(),
        ..Stem::default()
    }];
    open(&mut h, dir.path(), "Tour", vec![s]);
    let wait = |h: &mut H, text: &str| {
        for _ in 0..200 {
            settle(h);
            if h.query_by_label_contains(text).is_some() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        false
    };
    assert!(wait(&mut h, "a.wav: "), "it says that the file is missing");
    // The disk is plugged in.
    beat(&dir.path().join("a.wav"), 3);
    assert!(wait(&mut h, "0:03"), "still missing");
    // A new mix with the same name.
    std::thread::sleep(Duration::from_millis(20));
    beat(&dir.path().join("a.wav"), 5);
    assert!(wait(&mut h, "0:05"), "still the old one");
}

#[test]
fn quitting_says_what_stops() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    open(&mut h, dir.path(), "Tour", vec![song(1, "A")]);
    h.state_mut().mode = Mode::Show;
    h.input_mut()
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);
    settle(&mut h);
    h.get_by_label("Quit Maestro?");
    // Maestro plays no click since 1.0.
    assert!(h.query_by_label_contains("Click and cues stop").is_none());
    assert!(h.query_by_label_contains("screens go black").is_some());
}

/// A song without bars played for half an hour on the timecode, however short its audio.
#[test]
fn the_engine_is_told_how_long_the_audio_is() {
    let dir = tempfile::tempdir().unwrap();
    let write = |secs: usize| {
        // 8 kHz, 16 bit, mono, silence.
        let data = vec![0u8; 16_000 * secs];
        let mut f = b"RIFF".to_vec();
        f.extend((36 + data.len() as u32).to_le_bytes());
        f.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        f.extend(8000u32.to_le_bytes());
        f.extend(16_000u32.to_le_bytes());
        f.extend(b"\x02\0\x10\0data");
        f.extend((data.len() as u32).to_le_bytes());
        f.extend(data);
        std::fs::write(dir.path().join("a.wav"), f).unwrap();
    };
    write(3);
    let mut h = harness();
    let mut s = song(1, "Open");
    s.bars = 0;
    s.stems = vec![Stem {
        id: 1,
        file: "a.wav".into(),
        ..Stem::default()
    }];
    let path = open(&mut h, dir.path(), "Gala", vec![s]);
    let told = |h: &mut H, want: f64| {
        (0..800).any(|_| {
            h.step();
            std::thread::sleep(Duration::from_millis(10));
            h.state().sent.iter().rev().any(|m| match m {
                ToEngine::Load { show, .. } => show.songs[0].stems[0].secs == Some(want),
                _ => false,
            })
        })
    };
    assert!(told(&mut h, 3.0));
    // A longer mix.
    write(5);
    assert!(told(&mut h, 5.0));
    // Not an edit: nothing to save, nothing in the file.
    assert!(!h.state().doc.as_ref().unwrap().dirty);
    assert!(!std::fs::read_to_string(path).unwrap().contains("secs\": 3"));
}
