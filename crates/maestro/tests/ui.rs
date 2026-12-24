//! UI tests. `MAESTRO_SHOTS=<folder>` saves pictures.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use mae_core::ipc::{AudioStatus, Device, Playing, ToEngine};
use mae_core::show::{Cue, Song, Tempo};
use maestro::{App, Mode};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

/// All tests share one settings folder (never the real one).
fn config() {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap().keep();
        std::env::set_var("MAESTRO_CONFIG_DIR", &dir);
        dir
    });
}

fn harness() -> Harness<'static, App> {
    harness_sized(1280.0, 800.0)
}

fn harness_sized(w: f32, h: f32) -> Harness<'static, App> {
    config();
    let mut app = App::new(&egui::Context::default(), None, false);
    app.dialogs = false;
    let mut b = Harness::builder().with_size(egui::vec2(w, h));
    if std::env::var_os("MAESTRO_SHOTS").is_some() {
        b = b.wgpu();
    }
    let mut h = b.build_ui_state(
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

fn settle(h: &mut Harness<'static, App>) {
    for _ in 0..4 {
        h.step();
    }
}

fn shot(h: &mut Harness<'static, App>, name: &str) {
    if let Some(dir) = std::env::var_os("MAESTRO_SHOTS").map(PathBuf::from) {
        let _ = std::fs::create_dir_all(&dir);
        h.render()
            .unwrap()
            .save(dir.join(format!("{name}.png")))
            .unwrap();
    }
}

#[test]
fn start_page() {
    let mut h = harness();
    h.get_by_label("New show");
    h.get_by_label("Open show");
    h.get_by_label("From Blueprint");
    shot(&mut h, "start");
    // A show that is gone says so.
    let gone = std::env::temp_dir().join("maestro-gone-4711/Gone.maestro");
    h.state_mut().settings.recent.insert(0, gone);
    settle(&mut h);
    shot(&mut h, "start-recent");
    h.get_by_label("Gone").click();
    settle(&mut h);
    assert!(h.query_by_label_contains("Not there any more").is_some());
    assert!(h.state().doc.is_none());
    h.state_mut().settings.recent.remove(0);
}

/// The form makes the show; the setup goes through audio, screen and
/// timecode; nothing in it starts a song.
#[test]
fn a_new_show_is_set_up() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    h.state_mut().status.devices.push(Device {
        name: "Test".into(),
        channels: 8,
    });
    h.get_by_label("New show").click();
    settle(&mut h);
    h.state_mut().start.location = dir.path().to_path_buf();
    settle(&mut h);
    // Without a name it cannot be made.
    assert!(h.query_by_label("Give the show a name.").is_some());
    h.state_mut().start.name = "Summer tour".into();
    settle(&mut h);
    shot(&mut h, "new-show");
    h.get_by_label("Create show").click();
    settle(&mut h);
    let file = dir.path().join("Summer tour.maestro");
    assert!(file.is_file());
    assert_eq!(h.state().setup, Some(maestro::app_setup::Step::Audio));
    assert_eq!(h.state().doc.as_ref().unwrap().show.name, "Summer tour");
    shot(&mut h, "setup-audio");
    // The setup hides EDIT: no File menu, and Space does not play anything.
    assert!(h.query_by_label("File").is_none());
    h.key_press(egui::Key::Space);
    settle(&mut h);
    assert!(!sent(&mut h)
        .iter()
        .any(|m| matches!(m, ToEngine::Preview { .. })));
    // The device listened on.
    h.get_by_label("Device").click();
    settle(&mut h);
    h.get_by_label("Test").click();
    settle(&mut h);
    let audio = sent(&mut h)
        .iter()
        .rev()
        .find_map(|m| match m {
            ToEngine::Audio { settings } => Some(settings.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(audio.device.as_deref(), Some("Test"));
    h.get_by_label("Next").click();
    settle(&mut h);
    assert_eq!(h.state().setup, Some(maestro::app_setup::Step::Screen));
    h.get_by_label("Monitor");
    shot(&mut h, "setup-screen");
    h.get_by_label("Next").click();
    settle(&mut h);
    h.get_by_label("MTC (network)").click();
    settle(&mut h);
    shot(&mut h, "setup-timecode");
    assert!(sent(&mut h).iter().any(|m| matches!(m,
        ToEngine::Sync { settings } if settings.source == mae_core::ipc::TcSource::Mtc)));
    h.get_by_label("Next").click();
    settle(&mut h);
    shot(&mut h, "setup-ready");
    assert!(h.query_by_label("Empty – add songs in EDIT").is_some());
    assert!(h.query_by_label_contains("MTC over the network").is_some());
    // Back and forth keeps what was chosen.
    h.get_by_label("Back").click();
    settle(&mut h);
    assert_eq!(h.state().setup, Some(maestro::app_setup::Step::Timecode));
    h.get_by_label("Next").click();
    settle(&mut h);
    assert!(h.query_by_label_contains("MTC over the network").is_some());
    h.get_by_label("Go to the show").click();
    settle(&mut h);
    assert_eq!(h.state().setup, None);
    h.get_by_label("File");
    // The windows of the setup do not stay open.
    assert!(h.state().audio.is_none());
    assert!(h.query_by_label("Preview output").is_some());
    assert!(h
        .query_by_label("Screens go on by themselves for")
        .is_none());
    // The show is remembered.
    assert!(h
        .state()
        .settings
        .recent
        .first()
        .is_some_and(|p| p.ends_with("Summer tour.maestro")));
}

/// A new show from Blueprint: named after the setlist, its songs in it.
#[test]
fn a_new_show_from_blueprint() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness_sized(1024.0, 640.0);
    let file = dir.path().join("Tour.showtime.json");
    std::fs::write(
        &file,
        r#"{"format": "showtime-exchange", "version": 1, "generator": "Blueprint 1.0.1",
            "songs": [{"title": "Midnight Train", "bpm": 98.0, "duration": 200.0}],
            "setlists": [{"name": "Autumn 2027", "entries": [
                {"kind": "song", "title": "Midnight Train"},
                {"kind": "announcement", "title": "Hello Hamburg!"}]}]}"#,
    )
    .unwrap();
    h.state_mut().open_new_form(Some(file));
    h.state_mut().start.location = dir.path().to_path_buf();
    settle(&mut h);
    shot(&mut h, "new-show-blueprint");
    assert_eq!(h.state().start.name, "Autumn 2027");
    h.get_by_label("Create show").click();
    settle(&mut h);
    let d = h.state().doc.as_ref().unwrap();
    assert_eq!(d.show.songs.len(), 2);
    assert!(dir.path().join("Autumn 2027.maestro").is_file());
    shot(&mut h, "setup-small");
    h.get_by_label("Skip setup").click();
    settle(&mut h);
    assert_eq!(h.state().setup, None);
    // Closing the show goes back to the start screen.
    h.get_by_label("File").click();
    settle(&mut h);
    h.get_by_label_contains("Close show").click();
    settle(&mut h);
    h.get_by_label("From Blueprint");
    shot(&mut h, "start-small");
}

#[test]
fn edits_are_saved_and_show_mode_locks() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    h.state_mut().create(&dir.path().join("Tour 1.5"));
    settle(&mut h);
    let path = dir.path().join("Tour 1.5.maestro");
    assert!(path.is_file());

    h.state_mut().doc.as_mut().unwrap().dirty = false;
    let notes = h.get_by_role_and_label(egui::accesskit::Role::MultilineTextInput, "Notes");
    notes.click();
    notes.type_text("Doors at seven");
    settle(&mut h);
    std::thread::sleep(Duration::from_millis(900));
    settle(&mut h);
    assert_eq!(mae_core::file::load(&path).unwrap().notes, "Doors at seven");
    shot(&mut h, "edit");

    h.get_by_role_and_label(egui::accesskit::Role::Button, "Show")
        .click();
    settle(&mut h);
    assert_eq!(h.state().mode, Mode::Show);
    assert!(h
        .query_by_role_and_label(egui::accesskit::Role::MultilineTextInput, "Notes")
        .is_none());
    assert_eq!(h.state().doc.as_ref().unwrap().show.notes, "Doors at seven");

    // Leaving asks first.
    h.get_by_role_and_label(egui::accesskit::Role::Button, "Edit")
        .click();
    settle(&mut h);
    assert_eq!(h.state().mode, Mode::Show);
    shot(&mut h, "leave-show");
    h.get_by_label("Stay in show mode").click();
    settle(&mut h);
    assert_eq!(h.state().mode, Mode::Show);
    h.get_by_role_and_label(egui::accesskit::Role::Button, "Edit")
        .click();
    settle(&mut h);
    h.get_by_label("Leave show mode").click();
    settle(&mut h);
    assert_eq!(h.state().mode, Mode::Edit);
}

#[test]
fn a_show_that_cannot_be_saved_stays_open() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    h.state_mut().create(&dir.path().join("A.maestro"));
    let doc = h.state_mut().doc.as_mut().unwrap();
    doc.dirty = true;
    // A file where the folder should be.
    std::fs::write(dir.path().join("x"), "").unwrap();
    doc.path = dir.path().join("x/A.maestro");
    let other = dir.path().join("B.maestro");
    mae_core::file::save(&mae_core::Show::default(), &other).unwrap();
    h.state_mut().open(&other);
    let doc = h.state().doc.as_ref().unwrap();
    assert!(doc.dirty && doc.path.ends_with("x/A.maestro"));
}

/// A show with three songs, the second one playing.
fn concert(h: &mut Harness<'static, App>, dir: &std::path::Path) {
    let app = h.state_mut();
    app.create(&dir.join("Tour.maestro"));
    let doc = app.doc.as_mut().unwrap();
    for (i, t) in ["Opening", "Midnight Train", "Finale"].iter().enumerate() {
        doc.show.songs.push(Song {
            id: i as u64 + 1,
            title: t.to_string(),
            notes: "Capo on 2, wait for the lights".into(),
            bars: 64,
            tempo: vec![
                Tempo::default(),
                Tempo {
                    bar: 33,
                    bpm: 132.5,
                    beats: 6,
                    unit: 8,
                    ramp: false,
                },
            ],
            cues: vec![
                Cue {
                    bar: 9,
                    text: "Verse".into(),
                    color: "blue".into(),
                    ..Cue::default()
                },
                Cue {
                    bar: 17,
                    text: "Chorus".into(),
                    color: "orange".into(),
                    audio: "Announcements/Chorus.wav".into(),
                    ..Cue::default()
                },
            ],
            ..Song::default()
        });
    }
    app.edit = Some(2);
    app.status.selected = Some(2);
    app.status.audio = AudioStatus {
        device: "Test".into(),
        rate: 48_000,
        channels: 8,
        error: None,
    };
    app.status.devices.push(Device {
        name: "Test".into(),
        channels: 8,
    });
    settle(h);
}

fn sent(h: &mut Harness<'static, App>) -> Vec<ToEngine> {
    let mut all = std::mem::take(&mut h.state_mut().sent);
    all.retain(|m| !matches!(m, ToEngine::Load { .. }));
    all
}

#[test]
fn songs_are_edited_and_undone() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    concert(&mut h, dir.path());
    shot(&mut h, "song");
    h.get_by_label("Add cue").scroll_to_me();
    settle(&mut h);
    shot(&mut h, "song-cues");
    h.get_by_label("Delete").click();
    settle(&mut h);
    let titles = |h: &Harness<'static, App>| {
        let d = h.state().doc.as_ref().unwrap();
        let t: Vec<_> = d.show.songs.iter().map(|s| s.title.clone()).collect();
        t.join(",")
    };
    assert_eq!(titles(&h), "Opening,Finale");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    settle(&mut h);
    assert_eq!(titles(&h), "Opening,Midnight Train,Finale");
    h.state_mut().edit = Some(3);
    settle(&mut h);
    h.get_by_label("Up").click();
    settle(&mut h);
    h.get_by_label("Duplicate").click();
    settle(&mut h);
    assert_eq!(titles(&h), "Opening,Finale,Finale copy,Midnight Train");
    h.get_by_label("Add song").click();
    settle(&mut h);
    // Below the timeline: scrolled to first.
    for b in ["Add cue", "Add tempo change"] {
        h.get_by_label(b).scroll_to_me();
        settle(&mut h);
        h.get_by_label(b).click();
        settle(&mut h);
    }
    let d = h.state().doc.as_ref().unwrap();
    let s = d.show.song(h.state().edit.unwrap()).unwrap();
    assert_eq!((s.cues.len(), s.tempo.len()), (1, 2));

    h.get_by_label("Preview output").click();
    settle(&mut h);
    shot(&mut h, "audio");
    h.get_by_label("Device").click();
    settle(&mut h);
    h.get_by_label("Test").click();
    settle(&mut h);
    let said = sent(&mut h);
    assert!(
        matches!(&said[..], [ToEngine::Audio { settings }] if settings.device.as_deref() == Some("Test")),
        "{said:?}"
    );
}

#[test]
fn keys_run_the_show() {
    use egui::Key;
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    concert(&mut h, dir.path());
    sent(&mut h);
    // Typing a title with a space does not play anything.
    h.get_by_label("Title").click();
    settle(&mut h);
    h.key_press(Key::Space);
    settle(&mut h);
    assert!(sent(&mut h).is_empty());
    // Out of the field, Space listens to the song.
    h.key_press(Key::Escape);
    settle(&mut h);
    h.key_press(Key::Space);
    settle(&mut h);
    assert!(matches!(&sent(&mut h)[..], [ToEngine::Preview { song: 2, from, .. }] if *from == 0.0));
    h.get_by_role_and_label(egui::accesskit::Role::Button, "Show")
        .click();
    settle(&mut h);
    shot(&mut h, "ready");
    // In SHOW nothing plays: the arrows pick what the screens show.
    for k in [Key::ArrowDown, Key::ArrowUp, Key::Space, Key::Escape] {
        h.key_press(k);
        settle(&mut h);
    }
    assert_eq!(sent(&mut h), [ToEngine::Next, ToEngine::Previous]);
    assert!(h.query_by_label("GO").is_none() && h.query_by_label("STOP").is_none());
    h.get_by_label("TIMECODE IS OFF");

    let s = &mut h.state_mut().status;
    s.selected = Some(3);
    s.playing = Some(Playing {
        key: 1,
        song: 2,
        title: "Midnight Train".into(),
        secs: 33.0,
        length: 130.0,
        bar: 16,
        beat: 3,
        beats_in_bar: 4,
        bpm: 120.0,
        cue: "Verse".into(),
        next_cue: "Chorus".into(),
        next_in: 1.0,
    });
    settle(&mut h);
    shot(&mut h, "playing");
}

#[test]
fn a_playing_song_keeps_its_show_open() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    concert(&mut h, dir.path());
    h.state_mut().status.playing = Some(Playing {
        key: 1,
        song: 2,
        title: String::new(),
        secs: 0.0,
        length: 1.0,
        bar: 1,
        beat: 1,
        beats_in_bar: 4,
        bpm: 120.0,
        cue: String::new(),
        next_cue: String::new(),
        next_in: 0.0,
    });
    // `settle` keeps the status: there is no engine in tests.
    h.state_mut().create(&dir.path().join("Other.maestro"));
    let doc = h.state().doc.as_ref().unwrap();
    assert!(doc.path.ends_with("Tour.maestro"));
}

#[test]
fn timecode_start_and_settings() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness_sized(1280.0, 1100.0);
    concert(&mut h, dir.path());
    sent(&mut h);
    let field = h.get_by_label("Timecode start");
    field.click();
    field.type_text("01:02:03:04");
    settle(&mut h);
    let d = h.state().doc.as_ref().unwrap();
    let s = d.show.song(2).unwrap();
    assert_eq!(
        s.tc_start.map(|t| t.to_string()),
        Some("01:02:03:04".into())
    );
    h.get_by_label("Timecode").click();
    settle(&mut h);
    h.get_by_label("MTC (network)").click();
    settle(&mut h);
    shot(&mut h, "timecode");
    let said = sent(&mut h);
    assert!(
        matches!(&said[..], [.., ToEngine::Sync { settings }] if settings.source == mae_core::ipc::TcSource::Mtc),
        "{said:?}"
    );
    h.state_mut().status.sync.source = mae_core::ipc::TcSource::Mtc;
    h.state_mut().status.tc.state = "locked".into();
    h.state_mut().status.tc.timecode = "01:02:03:04".into();
    h.get_by_role_and_label(egui::accesskit::Role::Button, "Show")
        .click();
    settle(&mut h);
    h.get_by_label_contains("TC 01:02:03:04");
}

/// The conductor screen at a few moments, wide and 4:3, and a text.
#[test]
fn conductor_screen_pictures() {
    use mae_core::show::Screen;
    let Some(dir) = std::env::var_os("MAESTRO_SHOTS").map(PathBuf::from) else {
        return;
    };
    std::fs::create_dir_all(&dir).unwrap();
    let song = Song {
        title: "Midnight Train".into(),
        bars: 32,
        count_in: 1,
        cues: vec![
            Cue {
                bar: 3,
                text: "Verse".into(),
                ..Cue::default()
            },
            Cue {
                bar: 9,
                number: "12".into(),
                text: "Chorus – everybody in".into(),
                color: "orange".into(),
                streamer_color: "yellow".into(),
                ..Cue::default()
            },
        ],
        ..Song::default()
    };
    let time = mae_core::tempo::Timeline::new(&song);
    let mut moved = Screen::default();
    moved.bar_beat.place = mae_core::show::Place::TopRight;
    moved.cue_text.on = false;
    moved.song_line.place = mae_core::show::Place::Top;
    moved.streamer_width = 6.0;
    let scenes = [
        (
            "count",
            mae_view::scene(&song, &time, Screen::default(), 0.6),
        ),
        (
            "lead",
            mae_view::scene(&song, &time, Screen::default(), 16.9),
        ),
        (
            "punch",
            mae_view::scene(&song, &time, Screen::default(), 18.03),
        ),
        ("moved", mae_view::scene(&song, &time, moved, 16.9)),
        (
            "text",
            mae_view::text("Thank you, Hamburg!\nNext: Midnight Train"),
        ),
    ];
    for (name, scene) in scenes {
        for (shape, size) in [
            ("wide", egui::vec2(960.0, 540.0)),
            ("4-3", egui::vec2(800.0, 600.0)),
        ] {
            let s = scene.clone();
            let mut h = Harness::builder()
                .with_size(size)
                .wgpu()
                .build_ui(move |ui| {
                    mae_view::paint(ui.painter(), ui.ctx().content_rect(), &s);
                });
            h.run();
            h.render()
                .unwrap()
                .save(dir.join(format!("screen-{name}-{shape}.png")))
                .unwrap();
        }
    }
}

#[test]
fn conductor_switches_texts_and_monitor() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    concert(&mut h, dir.path());
    // What shows during songs.
    h.state_mut().edit = None;
    settle(&mut h);
    h.get_by_label("Cue").click();
    settle(&mut h);
    h.get_by_label("Conductor screen").scroll_to_me();
    settle(&mut h);
    shot(&mut h, "show-screen");
    let screen = |h: &Harness<'static, App>| h.state().doc.as_ref().unwrap().show.screen;
    assert!(!screen(&h).cue_text.on && screen(&h).bar_beat.on && screen(&h).song_line.on);
    // A text entry after song 2.
    h.state_mut().edit = Some(2);
    settle(&mut h);
    h.get_by_label("Add text").click();
    settle(&mut h);
    let field = h.get_by_label("Text on the conductor screen");
    field.click();
    field.type_text("Thank you!");
    settle(&mut h);
    shot(&mut h, "text-entry");
    let doc = h.state().doc.as_ref().unwrap();
    let names: Vec<_> = doc
        .show
        .songs
        .iter()
        .map(|s| (s.is_text(), s.text.clone()))
        .collect();
    assert_eq!(names[2], (true, "Thank you!".to_string()));
    let id = doc.show.songs[2].id;
    // Selected in SHOW mode: on the screen.
    h.get_by_role_and_label(egui::accesskit::Role::Button, "Show")
        .click();
    h.state_mut().status.selected = Some(id);
    settle(&mut h);
    shot(&mut h, "show-text");
    assert!(h.query_by_label("Thank you!").is_some());
    h.get_by_role_and_label(egui::accesskit::Role::Button, "Edit")
        .click();
    settle(&mut h);
    h.get_by_label("Leave show mode").click();
    settle(&mut h);
    // The monitor.
    h.state_mut().displays = vec![
        maestro::app_screen::Disp {
            name: "Built-in".into(),
            pos: [0.0, 0.0],
            size: [1440.0, 900.0],
            px: [2880, 1800],
            here: true,
            hz: Some(60),
        },
        maestro::app_screen::Disp {
            name: "Stage TV".into(),
            pos: [1440.0, 0.0],
            size: [1920.0, 1080.0],
            px: [1920, 1080],
            here: false,
            hz: Some(60),
        },
    ];
    h.get_by_label("Screen").click();
    settle(&mut h);
    h.get_by_label("Monitor").click();
    settle(&mut h);
    h.get_by_label("Stage TV (1920×1080, 60 Hz)").click();
    settle(&mut h);
    assert_eq!(
        h.state().settings.screen.display.as_deref(),
        Some("Stage TV")
    );
    h.state_mut().settings.screen.display = None;
    h.state().settings.save();
}

#[test]
fn songs_come_from_blueprint() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    concert(&mut h, dir.path());
    let file = dir.path().join("Tour.showtime.json");
    std::fs::write(
        &file,
        r#"{"format": "showtime-exchange", "version": 1, "generator": "Blueprint 1.0.1",
            "songs": [{"title": "Midnight Train", "bpm": 98.0, "duration": 200.0},
                      {"title": "New One", "bpm": 140.0, "duration": 120.0, "notes": "Drums start"}],
            "setlists": [
              {"name": "Short", "entries": [{"kind": "song", "title": "New One"}]},
              {"name": "Tour", "entries": [
                {"kind": "song", "title": "Midnight Train", "transition": "attacca"},
                {"kind": "announcement", "title": "Hello Hamburg!"},
                {"kind": "song", "title": "New One", "duration": 120.0}]}]}"#,
    )
    .unwrap();
    h.state_mut().import_file(&file);
    settle(&mut h);
    shot(&mut h, "import-pick");
    h.get_by_label("Tour (2 songs)").click();
    settle(&mut h);
    shot(&mut h, "import-missing");
    // Opening and Finale are not in the setlist.
    assert!(h.query_by_label("• Opening").is_some() && h.query_by_label("• Finale").is_some());
    h.get_by_label("Keep them at the end").click();
    settle(&mut h);
    let titles = |h: &Harness<'static, App>| -> Vec<String> {
        let d = h.state().doc.as_ref().unwrap();
        d.show
            .songs
            .iter()
            .map(|s| {
                if s.is_text() {
                    s.text.clone()
                } else {
                    s.title.clone()
                }
            })
            .collect()
    };
    assert_eq!(
        titles(&h),
        [
            "Midnight Train",
            "Hello Hamburg!",
            "New One",
            "Opening",
            "Finale"
        ]
    );
    // Midnight Train kept its tempo map (two tempos, 120 BPM), New One is new.
    let d = h.state().doc.as_ref().unwrap();
    assert_eq!(d.show.songs[0].tempo.len(), 2);
    let new = &d.show.songs[2];
    assert_eq!(
        (new.tempo[0].bpm, new.bars, new.notes.as_str()),
        (140.0, 70, "Drums start")
    );
    // Undo brings the old setlist back.
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    settle(&mut h);
    assert_eq!(titles(&h), ["Opening", "Midnight Train", "Finale"]);
    // Again, removing what is not in it.
    h.state_mut().import_file(&file);
    settle(&mut h);
    h.get_by_label("Tour (2 songs)").click();
    settle(&mut h);
    h.get_by_label("Remove them").click();
    settle(&mut h);
    assert_eq!(titles(&h), ["Midnight Train", "Hello Hamburg!", "New One"]);
    // Not an exchange file.
    std::fs::write(&file, "{}").unwrap();
    h.state_mut().import_file(&file);
    settle(&mut h);
    assert!(h.state().importing.is_none());
}

#[test]
fn ndi_is_set_up_beside_the_monitor() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    concert(&mut h, dir.path());
    h.get_by_label("Screen").click();
    settle(&mut h);
    h.get_by_label("NDI").click();
    settle(&mut h);
    let ndi = |h: &Harness<'static, App>| {
        h.state()
            .sent
            .iter()
            .rev()
            .find_map(|m| match m {
                ToEngine::Ndi { settings } => Some(settings.clone()),
                _ => None,
            })
            .unwrap()
    };
    assert!(ndi(&h).on);
    // The NDI licence: a link to ndi.video and the trademark next to it.
    assert!(h.query_by_label("ndi.video").is_some());
    assert!(h
        .query_by_label("NDI® is a registered trademark of Vizrt NDI AB.")
        .is_some());
    // In the window and in the status bar.
    assert_eq!(h.query_all_by_label("NDI starting").count(), 2);
    h.get_by_label("Size").click();
    settle(&mut h);
    h.get_by_label("1280×1024 (5:4)").click();
    settle(&mut h);
    assert_eq!((ndi(&h).width, ndi(&h).height), (1280, 1024));
    // What the engine reports.
    let n = &mut h.state_mut().status.ndi;
    n.running = true;
    n.report.size = [1280, 1024];
    n.report.fps = 59.9;
    n.report.receivers = Some(2);
    settle(&mut h);
    shot(&mut h, "ndi-running");
    assert_eq!(
        h.query_all_by_label("NDI: Maestro, 1280×1024, 60 fps")
            .count(),
        2
    );
    h.state_mut().status.ndi.report.error = "NDI runtime not found".into();
    settle(&mut h);
    assert_eq!(
        h.query_all_by_label("NDI: NDI runtime not found").count(),
        2
    );
}

#[test]
fn about_names_the_ndi_trademark() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    concert(&mut h, dir.path());
    h.get_by_label("File").click();
    settle(&mut h);
    shot(&mut h, "file-menu");
    h.get_by_label_contains("About Maestro").click();
    settle(&mut h);
    shot(&mut h, "about");
    assert!(h
        .query_by_label(&format!("Maestro {}", env!("CARGO_PKG_VERSION")))
        .is_some());
    assert!(h
        .query_by_label("NDI® is a registered trademark of Vizrt NDI AB.")
        .is_some());
    assert!(h.query_by_label("NDI SDK licence").is_some());
}

/// A mono 16-bit WAV of `secs` seconds of silence.
fn wav(path: &std::path::Path, secs: u32) {
    sound(path, secs, false);
}

/// A WAV of silence, or of a drum-like beat at 120 BPM.
fn sound(path: &std::path::Path, secs: u32, beat: bool) {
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
        let v = match beat {
            true => {
                let t = (i % 4000) as f32 / 8000.0;
                ((t * 900.0).sin() * (-t * 18.0).exp() * 20_000.0) as i16
            }
            false => 0,
        };
        b.extend(v.to_le_bytes());
    }
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b).unwrap();
}

#[test]
fn announcement_files_and_the_spoken_count_in() {
    let dir = tempfile::tempdir().unwrap();
    let say = dir.path().join("Announcements");
    wav(&say.join("Chorus.wav"), 2);
    wav(&say.join("Old take.wav"), 3);
    for n in 1..=4 {
        wav(&say.join(format!("Count-in/{n}.wav")), 1);
    }
    let mut h = harness_sized(1280.0, 1100.0);
    concert(&mut h, dir.path());
    // The numbers are there already: nothing is spoken in this test.
    h.get_by_label("Spoken").click();
    settle(&mut h);
    let song = |h: &Harness<'static, App>| {
        h.state()
            .doc
            .as_ref()
            .unwrap()
            .show
            .song(2)
            .unwrap()
            .clone()
    };
    assert!(song(&h).spoken_count);
    h.get_by_label("Announcements").click();
    settle(&mut h);
    assert!(h.query_by_label("The numbers 1 to 4 are ready.").is_some());
    // Four files, and the timeline's legend.
    assert_eq!(h.query_all_by_label("count-in").count(), 5);
    assert!(h.query_by_label("unused").is_some());
    assert!(h.query_by_label("2.0 s").is_some());
    shot(&mut h, "announcement-files");
    h.get_by_label("Delete unused files").click();
    settle(&mut h);
    assert!(h.query_by_label("Delete 1 unused file(s)?").is_some());
    h.get_all_by_label("Delete").last().unwrap().click();
    settle(&mut h);
    assert!(!say.join("Old take.wav").exists());
    assert!(say.join("Chorus.wav").exists());
    assert!(h.query_by_label("unused").is_none());
    // The song uses the numbers only while it counts aloud.
    h.get_by_label("Announcements").click();
    settle(&mut h);
    h.get_by_label("Spoken").click();
    settle(&mut h);
    assert!(!song(&h).spoken_count);
    h.get_by_label("Announcements").click();
    settle(&mut h);
    assert!(h.query_by_label("No song has a spoken count-in.").is_some());
    assert_eq!(h.query_all_by_label("unused").count(), 4);
}

#[test]
fn songs_get_numbers_of_their_own() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    concert(&mut h, dir.path());
    let doc = h.state_mut().doc.as_mut().unwrap();
    doc.show.songs[1].number = "12".into();
    doc.show.songs[2].number = "E1".into();
    settle(&mut h);
    for l in ["1  Opening", "12  Midnight Train", "E1  Finale"] {
        assert!(h.query_by_label(l).is_some(), "{l}");
    }
    assert!(h.query_by_label_contains("is used twice").is_none());
    shot(&mut h, "song-numbers");
    h.state_mut().doc.as_mut().unwrap().show.songs[0].number = "12".into();
    settle(&mut h);
    assert!(h.query_by_label_contains("No. 12 is used twice").is_some());
}

#[test]
fn songs_get_their_audio() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    concert(&mut h, dir.path());
    let song = dir.path().join("Audio/Midnight Train.wav");
    let click = dir.path().join("Audio/MT click.wav");
    sound(&song, 3, true);
    wav(&click, 2);
    std::fs::write(dir.path().join("Audio/broken.wav"), b"nothing").unwrap();
    let outside = tempfile::tempdir().unwrap();
    let far = outside.path().join("Pads.wav");
    wav(&far, 1);
    h.state_mut().add_stems(vec![
        song.clone(),
        click,
        far.clone(),
        dir.path().join("Audio/broken.wav"),
        dir.path().join("notes.txt"),
    ]);
    for _ in 0..100 {
        settle(&mut h);
        if h.query_by_label_contains("reading").is_none() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    settle(&mut h);
    let s = h.state().doc.as_ref().unwrap().show.songs[1].clone();
    let files: Vec<(&str, &str)> = s
        .stems
        .iter()
        .map(|s| (s.file.as_str(), s.role.as_str()))
        .collect();
    assert_eq!(files[0], ("Audio/Midnight Train.wav", "Song"));
    assert_eq!(files[1], ("Audio/MT click.wav", "Click"));
    assert_eq!(files[2], (far.to_str().unwrap(), "Pads"));
    assert_eq!(files.len(), 3, "the broken file and the text are left out");
    assert!(h.query_by_label_contains("broken.wav").is_some());
    assert!(h
        .query_by_label_contains("Midnight Train.wav  0:03")
        .is_some());
    shot(&mut h, "audio");
    // Undone in one step.
    h.state_mut().undo();
    settle(&mut h);
    assert!(h.state().doc.as_ref().unwrap().show.songs[1]
        .stems
        .is_empty());
}

#[test]
fn the_tempo_is_found_in_the_audio() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness_sized(1280.0, 1000.0);
    concert(&mut h, dir.path());
    let song = dir.path().join("Audio/Groove.wav");
    sound(&song, 20, true);
    h.state_mut().add_stems(vec![song]);
    settle(&mut h);
    h.get_by_label("Detect tempo").click();
    for _ in 0..500 {
        settle(&mut h);
        if !h.state().detecting() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    settle(&mut h);
    let s = h.state().doc.as_ref().unwrap().show.songs[1].clone();
    assert_eq!(s.tempo.len(), 1, "{:?}", s.tempo);
    assert!((s.tempo[0].bpm - 120.0).abs() < 0.2, "{:?}", s.tempo);
    assert!(s.beats.len() >= 38, "{}", s.beats.len());
    assert!(s.start_secs < 0.01, "{}", s.start_secs);
    assert_eq!(s.tempo[0].beats, 4, "no accents: 4/4");
    assert!(h.query_by_label_contains("120.0 BPM").is_some());
    shot(&mut h, "tempo");
    // Undo takes it all back.
    h.state_mut().undo();
    settle(&mut h);
    assert!(h.state().doc.as_ref().unwrap().show.songs[1]
        .beats
        .is_empty());
}

fn wait_export(h: &mut Harness<'static, App>) {
    for _ in 0..500 {
        settle(h);
        if !h.state().exporting() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("the export did not end");
}

#[test]
fn click_tracks_are_exported() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness_sized(1280.0, 1000.0);
    concert(&mut h, dir.path());
    sound(&dir.path().join("Audio/Train.wav"), 3, true);
    h.state_mut()
        .add_stems(vec![dir.path().join("Audio/Train.wav")]);
    h.state_mut().toggle_export();
    settle(&mut h);
    shot(&mut h, "export");
    h.get_by_label("Export files").click();
    settle(&mut h);
    wait_export(&mut h);
    let out = dir.path().join("Export");
    for f in [
        "1 Opening.wav",
        "2 Midnight Train.wav",
        "3 Finale.wav",
        "Export summary.txt",
    ] {
        assert!(out.join(f).exists(), "{f}");
    }
    assert!(h.query_by_label_contains("Exported 3 file(s)").is_some());

    // The setlist in one file sets the songs' timecode starts.
    h.get_by_label("The whole setlist in one file").click();
    settle(&mut h);
    shot(&mut h, "export-setlist");
    h.get_by_label("Export files").click();
    settle(&mut h);
    wait_export(&mut h);
    assert!(out.join("Tour.wav").exists());
    let show = &h.state().doc.as_ref().unwrap().show;
    let rate = show.rate;
    let starts: Vec<String> = show
        .songs
        .iter()
        .map(|s| s.tc_start.unwrap().format(rate))
        .collect();
    assert_eq!(starts[0], "00:00:00:00");
    // Song 1: count-in + 64 bars (32 of 4/4 at 120, 32 of 6/8 at 132.5) and 5 s between.
    assert!(starts[1] > starts[0] && starts[2] > starts[1], "{starts:?}");
    let summary = std::fs::read_to_string(out.join("Export summary.txt")).unwrap();
    assert!(summary.contains(&format!("TC {}", starts[2])), "{summary}");
}

/// The song page and its windows in the smallest window: everything can be reached.
#[test]
fn the_song_page_fits_the_smallest_window() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness_sized(maestro::MIN_SIZE[0], maestro::MIN_SIZE[1]);
    concert(&mut h, dir.path());
    sound(&dir.path().join("Audio/Train.wav"), 3, true);
    h.state_mut()
        .add_stems(vec![dir.path().join("Audio/Train.wav")]);
    for _ in 0..20 {
        settle(&mut h);
        std::thread::sleep(Duration::from_millis(10));
    }
    let window = h.ctx.content_rect();
    shot(&mut h, "small-song");
    for (label, name) in [
        ("Add audio files", "small-song-audio"),
        ("Add tempo change", "small-song-tempo"),
        ("Add cue", "small-song-cues"),
    ] {
        h.get_by_label(label).scroll_to_me();
        settle(&mut h);
        shot(&mut h, name);
        assert!(
            window.contains_rect(h.get_by_label(label).rect()),
            "{label}"
        );
    }
    // The end of a row, which is wider than the page.
    let last = |h: &Harness<'static, App>| {
        let r = h.get_all_by_label("Remove cue").last().unwrap().rect();
        r
    };
    h.get_all_by_label("Remove cue")
        .last()
        .unwrap()
        .scroll_to_me();
    settle(&mut h);
    assert!(window.contains_rect(last(&h)), "{:?}", last(&h));
    h.state_mut().toggle_export();
    settle(&mut h);
    shot(&mut h, "small-export");
    h.get_by_label("Export files").scroll_to_me();
    settle(&mut h);
    shot(&mut h, "small-export-end");
    assert!(window.contains_rect(h.get_by_label("Export files").rect()));
}

/// The longest song there can be, with many cues, does not make the window slow.
#[test]
fn a_very_long_song_stays_fluent() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    concert(&mut h, dir.path());
    let song = &mut h.state_mut().doc.as_mut().unwrap().show.songs[1];
    song.bars = mae_core::show::MAX_BARS;
    song.cues = (0..200)
        .map(|i| Cue {
            bar: 1 + i * 19,
            text: format!("Cue {i}"),
            ..Cue::default()
        })
        .collect();
    settle(&mut h);
    let t = std::time::Instant::now();
    for _ in 0..20 {
        h.step();
    }
    let one = t.elapsed() / 20;
    println!("a frame: {one:?}");
    // Unoptimized and beside other tests; a release build takes a fraction.
    assert!(one < Duration::from_millis(400), "{one:?}");
}

/// What the screen reader sees: text, its rectangle in points, whether it is a label.
fn drawn(h: &Harness<'static, App>, scale: f32) -> Vec<(String, egui::Rect, bool)> {
    use egui_kittest::kittest::NodeT;
    let mut out = Vec::new();
    for node in h.root().children_recursive() {
        let n = node.accesskit_node();
        let Some(b) = n.bounding_box() else { continue };
        let text = n
            .label()
            .or_else(|| n.value())
            .unwrap_or_default()
            .to_string();
        if text.is_empty() {
            continue;
        }
        let rect = egui::Rect::from_min_max(
            egui::pos2(b.x0 as f32 / scale, b.y0 as f32 / scale),
            egui::pos2(b.x1 as f32 / scale, b.y1 as f32 / scale),
        );
        out.push((text, rect, format!("{:?}", n.role()) == "Label"));
    }
    out
}

/// Start page, setup, EDIT and SHOW at the minimum size, 1280×720, 1920×1080 and 2560×1440,
/// each at 100, 150 and 200 % display scaling: nothing cut off at the sides, no texts on each other.
#[test]
fn every_size_and_scaling_fits() {
    config();
    let mut problems = Vec::new();
    for (w, h) in [
        (maestro::MIN_SIZE[0], maestro::MIN_SIZE[1]),
        (1280.0, 720.0),
        (1920.0, 1080.0),
        (2560.0, 1440.0),
    ] {
        for scale in [1.0f32, 1.5, 2.0] {
            let size = [
                (w / scale).max(maestro::MIN_SIZE[0]),
                (h / scale).max(maestro::MIN_SIZE[1]),
            ];
            let mut app = App::new(&egui::Context::default(), None, false);
            app.dialogs = false;
            let mut b = Harness::builder()
                .with_size(egui::vec2(size[0], size[1]))
                .with_pixels_per_point(scale);
            if std::env::var_os("MAESTRO_SHOTS").is_some() {
                b = b.wgpu();
            }
            let mut harness = b.build_ui_state(
                |ui, app: &mut App| {
                    maestro::theme::apply(ui.ctx());
                    app.logic(ui.ctx());
                    app.ui_root(ui);
                },
                app,
            );
            settle(&mut harness);
            let window = harness.ctx.content_rect();
            let name = format!("size-{}x{}@{scale}", size[0] as u32, size[1] as u32);
            let mut check = |h: &mut Harness<'static, App>, page: &str| {
                let items = drawn(h, scale);
                assert!(items.len() > 5, "{page}: only {} texts seen", items.len());
                for p in maestro::ui_kit::layout_problems(window, &items) {
                    problems.push(format!("{name} {page}: {p}"));
                }
                shot(h, &format!("{name}-{page}"));
            };
            check(&mut harness, "start");
            let dir = tempfile::tempdir().unwrap();
            harness.state_mut().create(&dir.path().join("Tour"));
            settle(&mut harness);
            check(&mut harness, "edit");
            for step in [
                maestro::app_setup::Step::Audio,
                maestro::app_setup::Step::Timecode,
            ] {
                harness.state_mut().setup = Some(step);
                settle(&mut harness);
                check(&mut harness, &format!("setup-{step:?}").to_lowercase());
            }
            harness.state_mut().setup = None;
            settle(&mut harness);
            harness
                .get_by_role_and_label(egui::accesskit::Role::Button, "Show")
                .click();
            settle(&mut harness);
            check(&mut harness, "show");
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
