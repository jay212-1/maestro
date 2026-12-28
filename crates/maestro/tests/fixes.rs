//! Things that went wrong in the window once, each driven as a person does.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use mae_core::ipc::ToEngine;
use mae_core::library;
use mae_core::show::{Cue, Show, Song, Stem};
use maestro::settings::Settings;
use maestro::App;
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
    let mut app = App::new(&egui::Context::default(), None);
    // A list of its own, in a folder that is not there.
    app.settings = Settings {
        folder: Some(mae_core::paths::config_dir().unwrap().join("Nothing")),
        ..Settings::default()
    };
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

fn song(title: &str) -> Song {
    Song {
        title: title.into(),
        bars: 16,
        ..Song::default()
    }
}

fn with_audio(title: &str, file: &str) -> Song {
    Song {
        stems: vec![Stem {
            id: 1,
            file: file.into(),
            role: "Song".into(),
            ..Stem::default()
        }],
        ..song(title)
    }
}

/// A file with this song, open.
fn open(h: &mut H, dir: &Path, name: &str, song: Song) -> PathBuf {
    let path = file(dir, name, song);
    h.state_mut().open(&path);
    settle(h);
    path
}

fn file(dir: &Path, name: &str, song: Song) -> PathBuf {
    let path = dir.join(format!("{name}.maestro"));
    mae_core::file::save(&library::single(&Show::default(), &song), &path).unwrap();
    path
}

fn show(h: &H) -> &Show {
    &h.state().doc.as_ref().unwrap().show
}

fn the_song(h: &H) -> &Song {
    &show(h).songs[0]
}

/// Longer than edits are taken together.
fn pause() {
    std::thread::sleep(Duration::from_millis(1100));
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
    // Out of order, as after typing a new bar: the page puts them in order.
    let mut s = song("Opening");
    s.cues = vec![cue(9, "Chorus"), cue(3, "Verse")];
    open(&mut h, dir.path(), "Opening", s);
    assert_eq!(the_song(&h).cues[0].text, "Verse", "in order");
    press(&mut h, "Add tempo change");
    assert_eq!(the_song(&h).tempo.len(), 2);
    pause();
    // Again out of order, in an edit that can be undone.
    press(&mut h, "Add cue");
    h.state_mut().doc.as_mut().unwrap().show.songs[0].cues[0].bar = 30;
    settle(&mut h);
    assert_eq!(the_song(&h).cues[0].text, "Chorus", "in order");
    for _ in 0..3 {
        pause();
        undo(&mut h);
    }
    let s = the_song(&h);
    assert_eq!((s.tempo.len(), s.cues.len()), (1, 2), "all is undone");
}

#[test]
fn undo_and_redo() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    open(&mut h, dir.path(), "A", song("A"));
    press(&mut h, "Add cue");
    pause();
    press(&mut h, "Add cue");
    let cues = |h: &H| the_song(h).cues.len();
    assert_eq!(cues(&h), 2);
    undo(&mut h);
    assert_eq!(cues(&h), 1);
    // Shift brings back what was undone; it must not undo once more.
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    settle(&mut h);
    assert_eq!(cues(&h), 2);
    undo(&mut h);
    undo(&mut h);
    assert_eq!(cues(&h), 0);
}

#[test]
fn a_damaged_file_does_not_close_the_open_song() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    let path = open(&mut h, dir.path(), "A", song("A"));
    let bad = dir.path().join("Bad.maestro");
    std::fs::write(&bad, "{ \"schema_version\": 2, \"songs\": [").unwrap();
    h.state_mut().open(&bad);
    settle(&mut h);
    assert!(h.state().notice_text().unwrap().contains("Could not open"));
    assert_eq!(h.state().doc.as_ref().unwrap().path, path);
}

#[test]
fn a_tempo_found_for_one_song_stays_out_of_the_next() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    beat(&dir.path().join("a.wav"), 40);
    open(&mut h, dir.path(), "One", with_audio("Opening", "a.wav"));
    press(&mut h, "Detect tempo");
    assert!(h.state().detecting());
    // The song in there has the same id.
    let other = file(dir.path(), "Two", song("Something else"));
    h.state_mut().open(&other);
    for _ in 0..500 {
        settle(&mut h);
        if !h.state().detecting() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!h.state().detecting());
    settle(&mut h);
    let s = the_song(&h);
    assert_eq!(s.title, "Something else");
    assert!(s.beats.is_empty(), "{} beats", s.beats.len());
}

#[test]
fn the_export_window_changes_nothing_by_itself() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    let path = file(dir.path(), "Tour", song("A"));
    let mut s = mae_core::file::load(&path).unwrap();
    // As old files may have it.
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
fn the_next_song_starts_listening_at_its_beginning() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    open(&mut h, dir.path(), "One", song("A"));
    // The marker, set by a click into the timeline (right above its legend).
    let at = egui::pos2(800.0, h.get_by_label("count-in").rect().top() - 120.0);
    h.drag_at(at);
    h.drop_at(at);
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
    open(&mut h, dir.path(), "Two", song("B"));
    assert_eq!(from(&mut h), 0.0);
}

#[test]
fn audio_that_comes_back_or_changes_is_read_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    open(&mut h, dir.path(), "Tour", with_audio("Opening", "a.wav"));
    let wait = |h: &mut H, text: &str| {
        for _ in 0..300 {
            settle(h);
            if h.query_all_by_label_contains(text).next().is_some() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        false
    };
    assert!(wait(&mut h, "a.wav: "), "it says that the file is missing");
    // The disk is plugged in.
    beat(&dir.path().join("a.wav"), 3);
    assert!(wait(&mut h, "a.wav  0:03"), "still missing");
    // A new mix with the same name.
    std::thread::sleep(Duration::from_millis(20));
    beat(&dir.path().join("a.wav"), 5);
    assert!(wait(&mut h, "a.wav  0:05"), "still the old one");
}

/// Closing the window saves the last edit; what cannot be saved keeps it open.
#[test]
fn quitting_loses_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    let path = open(&mut h, dir.path(), "Tour", song("A"));
    // One frame with the request; true: the window may close.
    let quit = |h: &mut H| {
        h.input_mut()
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .events
            .push(egui::ViewportEvent::Close);
        h.step();
        let out = &h.output().viewport_output[&egui::ViewportId::ROOT];
        !out.commands.contains(&egui::ViewportCommand::CancelClose)
    };
    let doc = h.state_mut().doc.as_mut().unwrap();
    doc.show.songs[0].notes = "Capo on 2".into();
    doc.dirty = true;
    // A file where the folder should be.
    std::fs::write(dir.path().join("x"), "").unwrap();
    doc.path = dir.path().join("x/A.maestro");
    assert!(!quit(&mut h), "it was not saved");
    assert!(h.state().notice_text().unwrap().contains("Could not save"));
    h.state_mut().doc.as_mut().unwrap().path = path.clone();
    assert!(quit(&mut h));
    assert_eq!(
        mae_core::file::load(&path).unwrap().songs[0].notes,
        "Capo on 2"
    );
}

/// A song without bars played for half an hour, however short its audio.
#[test]
fn the_listener_is_told_how_long_the_audio_is() {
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
    let s = Song {
        bars: 0,
        ..with_audio("Open", "a.wav")
    };
    let path = open(&mut h, dir.path(), "Gala", s);
    let told = |h: &mut H, want: f64| {
        (0..1200).any(|_| {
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
