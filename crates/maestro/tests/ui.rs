//! UI tests. `MAESTRO_SHOTS=<folder>` saves pictures; then with `--test-threads=1`:
//! many graphics devices at once can crash the Vulkan loader.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use mae_core::ipc::{AudioStatus, Device, ToEngine};
use mae_core::show::{Cue, Kind, Show, Song, Stem, Tempo, TempoMode};
use mae_core::{file, library};
use maestro::settings::{Settings, Sort};
use maestro::App;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

type H = Harness<'static, App>;

/// Set in the process of a test that has the settings for itself.
const ALONE: &str = "MAESTRO_TEST_ALONE";

/// All tests share one settings folder (never the real one).
fn config() {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        if std::env::var_os(ALONE).is_some() {
            return mae_core::paths::config_dir().unwrap();
        }
        let dir = tempfile::tempdir().unwrap().keep();
        std::env::set_var("MAESTRO_CONFIG_DIR", &dir);
        dir
    });
}

/// For tests of what is kept after a restart: the other tests write the same
/// settings file, so such a test runs once more in a process and a folder of
/// its own. True there.
fn alone(test: &str) -> bool {
    if std::env::var_os(ALONE).is_some() {
        return true;
    }
    let dir = tempfile::tempdir().unwrap();
    let r = std::process::Command::new(std::env::current_exe().unwrap())
        .args([test, "--exact", "--nocapture"])
        .env(ALONE, "1")
        .env("MAESTRO_CONFIG_DIR", dir.path())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&r.stdout);
    assert!(
        r.status.success() && said.contains("1 passed"),
        "{said}\n{}",
        String::from_utf8_lossy(&r.stderr)
    );
    false
}

fn harness(songs: &Path) -> H {
    harness_sized(songs, 1280.0, 800.0)
}

/// The start window over the song files in `songs`, as on a new computer.
fn harness_sized(songs: &Path, w: f32, h: f32) -> H {
    config();
    let mut app = App::new(&egui::Context::default(), None);
    app.settings = Settings {
        folder: Some(songs.to_path_buf()),
        ..Settings::default()
    };
    window(app, w, h, 1.0)
}

fn window(mut app: App, w: f32, h: f32, scale: f32) -> H {
    app.dialogs = false;
    let mut b = Harness::builder()
        .with_size(egui::vec2(w, h))
        .with_pixels_per_point(scale);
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

fn settle(h: &mut H) {
    for _ in 0..4 {
        h.step();
    }
}

/// Until something done beside the window is there.
fn until(h: &mut H, what: &str, done: impl Fn(&H) -> bool) {
    for _ in 0..1500 {
        settle(h);
        if done(h) {
            settle(h);
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("waited in vain: {what} ({:?})", h.state().notice_text());
}

fn shot(h: &mut H, name: &str) {
    if let Some(dir) = std::env::var_os("MAESTRO_SHOTS").map(PathBuf::from) {
        let _ = std::fs::create_dir_all(&dir);
        h.render()
            .unwrap()
            .save(dir.join(format!("{name}.png")))
            .unwrap();
    }
}

fn click(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    settle(h);
}

/// Scroll there, then click.
fn press(h: &mut H, label: &str) {
    h.get_by_label(label).scroll_to_me();
    settle(h);
    click(h, label);
}

fn key(h: &mut H, k: Key) {
    h.key_press(k);
    settle(h);
}

fn says(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// The songs in the list as shown, from top to bottom.
fn listed(h: &H) -> Vec<String> {
    let mut rows: Vec<(f32, String)> = h
        .query_all_by_label_contains("Select ")
        .filter_map(|n| {
            let label = n.accesskit_node().label()?.to_string();
            let title = label.strip_prefix("Select ")?;
            (title != "all").then(|| (n.rect().top(), title.to_string()))
        })
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, t)| t).collect()
}

fn select(h: &mut H, title: &str) {
    h.get_by_role_and_label(Role::Button, title).click();
    settle(h);
}

/// Back to the list with the button at the top.
fn to_the_list(h: &mut H) {
    click(h, "Songs");
    assert!(h.state().doc.is_none());
}

fn the_song(h: &H) -> &Song {
    let songs = &h.state().doc.as_ref().unwrap().show.songs;
    assert_eq!(songs.len(), 1);
    &songs[0]
}

fn named(title: &str) -> Song {
    Song {
        title: title.into(),
        ..Song::default()
    }
}

fn steady(title: &str, bpm: f64, bars: u32) -> Song {
    Song {
        bars,
        tempo: vec![Tempo {
            bpm,
            ..Tempo::default()
        }],
        ..named(title)
    }
}

/// A song file with this title, last changed `ago` seconds ago.
fn song_file(dir: &Path, song: &Song, ago: u64) -> PathBuf {
    let path = library::free_path(dir, &song.title);
    file::save(&library::single(&Show::default(), song), &path).unwrap();
    let f = std::fs::File::options().write(true).open(&path).unwrap();
    f.set_modified(SystemTime::now() - Duration::from_secs(ago))
        .unwrap();
    path
}

/// Three songs whose order is a different one for each column.
fn three_songs(dir: &Path) {
    song_file(dir, &steady("Ballad", 72.0, 30), 100);
    song_file(
        dir,
        &Song {
            notes: "Capo on 2, wait for the lights".into(),
            ..steady("Anthem", 140.0, 120)
        },
        4_000,
    );
    song_file(dir, &steady("Closer", 100.0, 10), 200_000);
}

/// A song with tempo changes, cues and an announcement.
fn midnight_train() -> Song {
    Song {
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
        ..named("Midnight Train")
    }
}

/// The song is open, and there is a device to hear it on.
fn open_song(h: &mut H, dir: &Path) {
    let app = h.state_mut();
    assert!(app.create(&dir.join("Midnight Train.maestro"), midnight_train()));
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

fn sent(h: &mut H) -> Vec<ToEngine> {
    let mut all = std::mem::take(&mut h.state_mut().sent);
    all.retain(|m| !matches!(m, ToEngine::Load { .. }));
    all
}

/// A mono 16-bit WAV of `secs` seconds of silence.
fn wav(path: &Path, secs: u32) {
    sound(path, secs, false);
}

/// A WAV of silence, or of a drum-like beat at 120 BPM.
fn sound(path: &Path, secs: u32, beat: bool) {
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

// ------------------------------------------------------------ the start window

#[test]
fn an_empty_start_window_says_what_to_do() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness(dir.path());
    h.get_by_label("New song");
    h.get_by_label("Open file…");
    h.get_by_label("From Blueprint");
    until(&mut h, "the empty list", |h| says(h, "No songs yet"));
    shot(&mut h, "start-empty");
}

#[test]
fn songs_are_listed_searched_and_opened() {
    let dir = tempfile::tempdir().unwrap();
    three_songs(dir.path());
    let mut h = harness(dir.path());
    // The one changed last is on top.
    until(&mut h, "the songs", |h| {
        listed(h) == ["Ballad", "Anthem", "Closer"]
    });
    assert!(says(&h, "3 songs"));
    select(&mut h, "Anthem");
    shot(&mut h, "start");

    // Typed into the search field, wherever the keyboard was.
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    settle(&mut h);
    let field = h.get_by_label("Search songs");
    assert!(field.is_focused());
    field.type_text("capo lights");
    settle(&mut h);
    assert_eq!(listed(&h), ["Anthem"], "found by its notes");
    assert!(says(&h, "1 of 3 songs"));
    shot(&mut h, "start-search");
    h.get_by_label("Search songs").type_text(" polka");
    settle(&mut h);
    assert!(listed(&h).is_empty());
    assert!(says(&h, "No song has these words."));
    key(&mut h, Key::Escape);
    assert_eq!(listed(&h).len(), 3);

    // The arrows go through the list, Enter opens.
    select(&mut h, "Ballad");
    key(&mut h, Key::ArrowDown);
    key(&mut h, Key::ArrowDown);
    key(&mut h, Key::Enter);
    assert_eq!(the_song(&h).title, "Closer");
    to_the_list(&mut h);
    assert_eq!(listed(&h).len(), 3);
}

#[test]
fn the_list_is_sorted_by_each_column_and_keeps_its_order() {
    if !alone("the_list_is_sorted_by_each_column_and_keeps_its_order") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    three_songs(dir.path());
    let mut h = harness(dir.path());
    until(&mut h, "the songs", |h| {
        listed(h) == ["Ballad", "Anthem", "Closer"]
    });
    for (column, up) in [
        ("Sort by title", ["Anthem", "Ballad", "Closer"]),
        ("Sort by tempo", ["Ballad", "Closer", "Anthem"]),
        ("Sort by length", ["Closer", "Ballad", "Anthem"]),
    ] {
        click(&mut h, column);
        assert_eq!(listed(&h), up, "{column}");
        click(&mut h, column);
        let mut down = up;
        down.reverse();
        assert_eq!(listed(&h), down, "{column}, again");
    }
    // The latest first.
    click(&mut h, "Sort by changed");
    assert_eq!(listed(&h), ["Ballad", "Anthem", "Closer"]);
    click(&mut h, "Sort by changed");
    assert_eq!(listed(&h), ["Closer", "Anthem", "Ballad"]);

    // The own order, with the keyboard ...
    click(&mut h, "Own order");
    assert_eq!(listed(&h), ["Anthem", "Ballad", "Closer"]);
    select(&mut h, "Closer");
    h.key_press_modifiers(Modifiers::ALT, Key::ArrowUp);
    settle(&mut h);
    assert_eq!(listed(&h), ["Anthem", "Closer", "Ballad"]);
    // ... and with the mouse: the last one to the top.
    let at = |h: &H, title: &str| h.get_by_role_and_label(Role::Button, title).rect();
    let from = at(&h, "Ballad").center();
    let to = egui::pos2(from.x, at(&h, "Anthem").top() + 4.0);
    h.hover_at(from);
    h.drag_at(from);
    settle(&mut h);
    h.hover_at(from - egui::vec2(0.0, 30.0));
    h.hover_at(to);
    settle(&mut h);
    shot(&mut h, "start-drag");
    h.drop_at(to);
    settle(&mut h);
    let own = ["Ballad", "Anthem", "Closer"];
    assert_eq!(listed(&h), own);
    // Sorted by something else in between: the own order is still there.
    click(&mut h, "Sort by title");
    assert_eq!(listed(&h), ["Anthem", "Ballad", "Closer"]);
    click(&mut h, "Own order");
    assert_eq!(listed(&h), own);

    // The next start.
    h.state_mut().on_exit();
    drop(h);
    let restarted = || {
        let app = App::new(&egui::Context::default(), None);
        window(app, 1280.0, 800.0, 1.0)
    };
    let mut h = restarted();
    assert_eq!(h.state().settings.sort, Sort::Own);
    assert_eq!(h.state().settings.songs_dir(), dir.path());
    until(&mut h, "the songs", |h| says(h, "3 songs"));
    assert_eq!(listed(&h), own);
    // A column and its direction are kept too.
    click(&mut h, "Sort by tempo");
    click(&mut h, "Sort by tempo");
    h.state_mut().on_exit();
    drop(h);
    let mut h = restarted();
    until(&mut h, "the songs", |h| {
        listed(h) == ["Anthem", "Closer", "Ballad"]
    });
}

#[test]
fn a_missing_file_is_named_and_can_be_taken_off() {
    let dir = tempfile::tempdir().unwrap();
    three_songs(dir.path());
    let mut h = harness(dir.path());
    let gone = dir.path().join("Gone.maestro");
    h.state_mut().settings.library.push(gone.clone());
    until(&mut h, "the songs", |h| {
        listed(h).len() == 4 && h.query_by_label("Remove").is_some()
    });
    shot(&mut h, "start-missing");
    // It cannot be ticked, nor opened.
    click(&mut h, "Select all");
    assert!(h.query_by_label("Export 3 songs").is_some());
    select(&mut h, "Gone");
    key(&mut h, Key::Enter);
    assert!(h.state().doc.is_none());
    let said = h.state().notice_text().unwrap();
    assert!(said.contains("Could not open"), "{said}");
    click(&mut h, "Remove");
    assert_eq!(listed(&h).len(), 3);
    assert!(!h.state().settings.library.contains(&gone));
}

#[test]
fn a_song_off_the_list_keeps_its_file() {
    let dir = tempfile::tempdir().unwrap();
    three_songs(dir.path());
    let mut h = harness(dir.path());
    until(&mut h, "the songs", |h| listed(h).len() == 3);
    click(&mut h, "More for Closer");
    shot(&mut h, "start-menu");
    click(&mut h, "Remove from list");
    assert_eq!(listed(&h), ["Ballad", "Anthem"]);
    assert!(dir.path().join("Closer.maestro").is_file());
    // The next look at the folder does not bring it back.
    h.state_mut().start.refresh = true;
    for _ in 0..20 {
        settle(&mut h);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(listed(&h), ["Ballad", "Anthem"]);
    // A copy is a file of its own.
    click(&mut h, "More for Ballad");
    click(&mut h, "Duplicate");
    until(&mut h, "the copy", |h| {
        listed(h).contains(&"Ballad copy".to_string())
    });
    assert!(dir.path().join("Ballad copy.maestro").is_file());
}

/// Made in the form, edited, saved by itself, undone, closed, opened again.
#[test]
fn a_song_from_the_form_to_the_list_and_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness(dir.path());
    click(&mut h, "New song");
    // Without a title it cannot be made.
    click(&mut h, "Create song");
    assert!(h.state().start.form.is_some() && h.state().doc.is_none());
    click(&mut h, "Cancel");
    assert!(h.state().start.form.is_none());
    // Opened again: the title has the keyboard at once.
    click(&mut h, "New song");
    let title = h.get_by_label("Title");
    assert!(title.is_focused());
    title.type_text("Opening");
    settle(&mut h);
    h.state_mut().start.form.as_mut().unwrap().bpm = 96.0;
    settle(&mut h);
    shot(&mut h, "new-song");
    key(&mut h, Key::Enter);
    let path = dir.path().join("Opening.maestro");
    assert!(path.is_file());
    assert!(h.state().start.form.is_none());
    assert_eq!(h.state().doc.as_ref().unwrap().path, path);
    assert_eq!(the_song(&h).title, "Opening");
    assert_eq!(the_song(&h).tempo[0].bpm, 96.0);

    // An edit is saved without being asked for.
    let notes = |h: &mut H, text: &str| {
        let n = h.get_by_role_and_label(Role::MultilineTextInput, "Notes");
        n.click();
        n.type_text(text);
        settle(h);
    };
    let on_disk = |path: &Path| file::load(path).unwrap().songs[0].notes.clone();
    notes(&mut h, "Doors at seven");
    assert!(h.query_by_label("Not saved yet").is_some());
    std::thread::sleep(Duration::from_millis(900));
    settle(&mut h);
    assert_eq!(on_disk(&path), "Doors at seven");
    assert!(h.query_by_label("Saved").is_some());

    // Undo, outside the field; later than edits are taken together.
    std::thread::sleep(Duration::from_millis(300));
    press(&mut h, "Add cue");
    assert_eq!(the_song(&h).cues.len(), 1);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    settle(&mut h);
    assert!(the_song(&h).cues.is_empty());
    assert_eq!(the_song(&h).notes, "Doors at seven");

    // A new title: the file keeps its name. Going back saves at once.
    h.get_by_label("Title").scroll_to_me();
    settle(&mut h);
    let title = h.get_by_label("Title");
    title.click();
    title.type_text(" live");
    settle(&mut h);
    assert_eq!(the_song(&h).title, "Opening live");
    to_the_list(&mut h);
    let show = file::load(&path).unwrap();
    assert_eq!(show.name, "Opening live");
    assert_eq!(show.songs[0].title, "Opening live");
    until(&mut h, "the new title", |h| listed(h) == ["Opening live"]);

    select(&mut h, "Opening live");
    key(&mut h, Key::Enter);
    assert_eq!(the_song(&h).title, "Opening live");
    assert_eq!(the_song(&h).notes, "Doors at seven");
    // The next new song sounds like the last one.
    h.state_mut().doc.as_mut().unwrap().show.click.accent_db = -3.0;
    settle(&mut h);
    to_the_list(&mut h);
    assert!(h
        .state_mut()
        .create(&dir.path().join("Song 1.5"), named("Next")));
    let doc = h.state().doc.as_ref().unwrap();
    assert!(doc.path.ends_with("Song 1.5.maestro"));
    assert_eq!(doc.show.click.accent_db, -3.0);
}

/// One recording: a song with its tempo, open. Several: songs in the list.
#[test]
fn recordings_become_songs() {
    let dir = tempfile::tempdir().unwrap();
    let audio = tempfile::tempdir().unwrap();
    let groove = audio.path().join("Groove.wav");
    sound(&groove, 20, true);
    let mut h = harness(dir.path());
    h.state_mut().songs_from_audio(vec![groove.clone()]);
    settle(&mut h);
    assert!(h.state().detecting());
    until(&mut h, "the tempo", |h| !h.state().detecting());
    let s = the_song(&h);
    assert_eq!(s.title, "Groove");
    assert_eq!(s.stems[0].file, groove.to_string_lossy());
    assert!((s.tempo[0].bpm - 120.0).abs() < 0.2, "{:?}", s.tempo);
    assert!(dir.path().join("Groove.maestro").is_file());
    to_the_list(&mut h);

    let more = ["Intro.wav", "Outro.wav"].map(|n| audio.path().join(n));
    more.iter().for_each(|p| wav(p, 1));
    h.state_mut().songs_from_audio(more.to_vec());
    until(&mut h, "the songs", |h| listed(h).len() == 3);
    assert!(h.state().doc.is_none());
    for f in ["Intro", "Outro"] {
        let show = file::load(&dir.path().join(format!("{f}.maestro"))).unwrap();
        assert_eq!(show.songs[0].title, f);
        assert_eq!(show.songs[0].stems.len(), 1);
    }
}

#[test]
fn songs_come_from_blueprint() {
    let dir = tempfile::tempdir().unwrap();
    // This one is there already, with more in it than Blueprint knows.
    let there = song_file(dir.path(), &midnight_train(), 100);
    let before = std::fs::read(&there).unwrap();
    let mut h = harness(dir.path());
    let x = dir.path().join("Tour.showtime.json");
    std::fs::write(
        &x,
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
    h.state_mut().import_file(&x);
    settle(&mut h);
    shot(&mut h, "import-pick");
    click(&mut h, "Tour (2 songs)");
    until(&mut h, "the new song", |h| {
        listed(h).contains(&"New One".to_string())
    });
    assert_eq!(listed(&h).len(), 2);
    let said = h.state().notice_text().unwrap();
    assert!(said.contains("1 song added to the list"), "{said}");
    assert!(said.contains("1 song in the folder already"), "{said}");
    assert_eq!(std::fs::read(&there).unwrap(), before);
    let new = file::load(&dir.path().join("New One.maestro")).unwrap();
    let s = &new.songs[0];
    assert_eq!(
        (s.tempo[0].bpm, s.bars, s.notes.as_str()),
        (140.0, 70, "Drums start")
    );
    // Not an exchange file.
    std::fs::write(&x, "{}").unwrap();
    h.state_mut().import_file(&x);
    settle(&mut h);
    assert!(h.state().importing.is_none());
    assert!(h.state().notice_text().is_some());
}

/// A file of an older version with its setlist: one new file per song next
/// to it, and not a byte of it changes.
#[test]
fn an_old_show_is_split_into_songs() {
    let songs = tempfile::tempdir().unwrap();
    let old = tempfile::tempdir().unwrap();
    wav(&old.path().join("Audio/Opening.wav"), 1);
    let show = Show {
        name: "Gala".into(),
        songs: vec![
            Song {
                id: 1,
                stems: vec![Stem {
                    id: 1,
                    file: "Audio/Opening.wav".into(),
                    role: "Song".into(),
                    ..Stem::default()
                }],
                ..named("Opening")
            },
            Song {
                id: 2,
                kind: Kind::Text,
                text: "Thank you!".into(),
                ..Song::default()
            },
            Song {
                id: 3,
                ..midnight_train()
            },
            Song {
                id: 4,
                ..steady("Finale", 90.0, 16)
            },
        ],
        ..Show::default()
    };
    let path = old.path().join("Gala.maestro");
    file::save(&show, &path).unwrap();
    let bytes = std::fs::read(&path).unwrap();

    let mut h = harness(songs.path());
    h.state_mut().open(&path);
    settle(&mut h);
    shot(&mut h, "split");
    assert!(says(&h, "This file holds 3 songs."));
    // Not now: nothing happens.
    click(&mut h, "Cancel");
    assert!(h.state().split.is_none() && h.state().doc.is_none());
    assert_eq!(library::files_in(old.path()), std::slice::from_ref(&path));

    h.state_mut().open(&path);
    settle(&mut h);
    click(&mut h, "Split");
    assert!(h.state().doc.is_none(), "the list stays");
    let said = h.state().notice_text().unwrap();
    assert!(said.contains("3 songs made from Gala.maestro"), "{said}");
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "the old file");
    click(&mut h, "Own order");
    until(&mut h, "the songs", |h| {
        listed(h) == ["Opening", "Midnight Train", "Finale"]
    });
    shot(&mut h, "split-done");
    let made = |t: &str| file::load(&old.path().join(format!("{t}.maestro"))).unwrap();
    for t in ["Opening", "Midnight Train", "Finale"] {
        let s = made(t);
        assert_eq!((s.name.as_str(), s.songs.len()), (t, 1));
    }
    assert_eq!(
        made("Midnight Train").songs[0],
        Song {
            id: 1,
            ..midnight_train()
        }
    );
    // Its audio is still found.
    select(&mut h, "Opening");
    key(&mut h, Key::Enter);
    until(&mut h, "the audio", |h| says(h, "Opening.wav  0:01"));
    assert_eq!(the_song(&h).stems[0].file, "Audio/Opening.wav");
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "the old file");
}

// --------------------------------------------------------------- the song page

#[test]
fn a_song_that_cannot_be_saved_stays_open() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness(dir.path());
    let app = h.state_mut();
    assert!(app.create(&dir.path().join("A.maestro"), named("A")));
    let doc = app.doc.as_mut().unwrap();
    doc.dirty = true;
    // A file where the folder should be.
    std::fs::write(dir.path().join("x"), "").unwrap();
    doc.path = dir.path().join("x/A.maestro");
    let other = song_file(dir.path(), &named("B"), 0);
    h.state_mut().open(&other);
    assert!(!h.state_mut().close_song());
    settle(&mut h);
    click(&mut h, "Songs");
    let doc = h.state().doc.as_ref().unwrap();
    assert!(doc.dirty && doc.path.ends_with("x/A.maestro"));
    assert!(!h
        .state_mut()
        .create(&dir.path().join("C.maestro"), named("C")));
    assert!(!dir.path().join("C.maestro").exists());
}

#[test]
fn the_song_page_and_its_windows() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness(dir.path());
    open_song(&mut h, dir.path());
    shot(&mut h, "song");
    // Each part of the page once.
    for part in ["Timeline", "Tempo", "Audio", "Tempo changes", "Click sound"] {
        let n = h
            .query_all_by_role(Role::Label)
            .filter(|n| n.value().as_deref() == Some(part) && n.rect().height() > 16.0)
            .count();
        assert_eq!(n, 1, "{part}");
    }
    // Below the timeline: scrolled to first.
    press(&mut h, "Add tempo change");
    press(&mut h, "Add cue");
    shot(&mut h, "song-cues");
    let s = the_song(&h);
    assert_eq!((s.cues.len(), s.tempo.len()), (3, 3));
    assert_eq!((s.cues[2].bar, s.tempo[2].bar), (25, 41));
    sent(&mut h);

    // The device listened on.
    click(&mut h, "Preview output");
    shot(&mut h, "preview-output");
    click(&mut h, "Device");
    click(&mut h, "Test");
    let said = sent(&mut h);
    assert!(
        matches!(&said[..], [ToEngine::Audio { settings }] if settings.device.as_deref() == Some("Test")),
        "{said:?}"
    );
    click(&mut h, "Close window");
    assert!(h.state().audio.is_none());

    // The menu.
    click(&mut h, "File");
    shot(&mut h, "file-menu");
    h.get_by_label_contains("Close song").click();
    settle(&mut h);
    assert!(h.state().doc.is_none());
    h.get_by_label("New song");
}

#[test]
fn about_names_what_is_built_in() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness(dir.path());
    open_song(&mut h, dir.path());
    click(&mut h, "File");
    h.get_by_label_contains("About Maestro").click();
    settle(&mut h);
    shot(&mut h, "about");
    let version = format!("Maestro {}", env!("CARGO_PKG_VERSION"));
    assert!(h.query_by_label(&version).is_some());
    assert!(h.query_by_label("LAME").is_some());
    assert!(h.query_by_label("Symphonia").is_some());
}

#[test]
fn keys_listen_to_the_song() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness(dir.path());
    open_song(&mut h, dir.path());
    sent(&mut h);
    // Typing a title with a space does not play anything.
    click(&mut h, "Title");
    key(&mut h, Key::Space);
    key(&mut h, Key::T);
    assert!(sent(&mut h).is_empty());
    // Out of the field, Space listens to the song.
    key(&mut h, Key::Escape);
    key(&mut h, Key::Space);
    assert!(matches!(&sent(&mut h)[..], [ToEngine::Preview { song: 1, from, .. }] if *from == 0.0));
    // The arrows move the marker by a bar: over the count-in, and back.
    key(&mut h, Key::ArrowRight);
    key(&mut h, Key::Space);
    assert!(
        matches!(&sent(&mut h)[..], [ToEngine::Preview { from, .. }] if (*from - 2.0).abs() < 1e-6)
    );
    key(&mut h, Key::ArrowLeft);
    click(&mut h, "Listen");
    assert!(matches!(&sent(&mut h)[..], [ToEngine::Preview { from, .. }] if *from == 0.0));
    // T beats along only with something to hear.
    key(&mut h, Key::T);
    let said = h.state().notice_text().unwrap();
    assert!(said.contains("Listen to the song first"), "{said}");
}

#[test]
fn a_song_has_a_time_stamp() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness_sized(dir.path(), 1280.0, 1100.0);
    open_song(&mut h, dir.path());
    let field = |h: &H| h.get_by_role_and_label(Role::TextInput, "Starts at").rect();
    h.get_by_role_and_label(Role::TextInput, "Starts at")
        .scroll_to_me();
    settle(&mut h);
    assert!(h.ctx.content_rect().contains_rect(field(&h)));
    let f = h.get_by_role_and_label(Role::TextInput, "Starts at");
    f.click();
    f.type_text("01:02:03:04");
    settle(&mut h);
    shot(&mut h, "time-stamp");
    assert_eq!(
        the_song(&h).tc_start.map(|t| t.to_string()),
        Some("01:02:03:04".into())
    );
}

#[test]
fn announcement_files_and_the_spoken_count_in() {
    let dir = tempfile::tempdir().unwrap();
    let say = dir.path().join("Announcements");
    wav(&say.join("Chorus.wav"), 2);
    wav(&say.join("Old take.wav"), 3);
    wav(&say.join("Other song.wav"), 1);
    for n in 1..=4 {
        wav(&say.join(format!("Count-in/{n}.wav")), 1);
    }
    // Another song in the folder uses one of them.
    let other = Song {
        cues: vec![Cue {
            text: "Bridge".into(),
            audio: "Announcements/Other song.wav".into(),
            ..Cue::default()
        }],
        ..named("Ballad")
    };
    song_file(dir.path(), &other, 100);
    let mut h = harness_sized(dir.path(), 1280.0, 1100.0);
    open_song(&mut h, dir.path());
    // The numbers are there already: nothing is spoken in this test.
    click(&mut h, "Spoken");
    assert!(the_song(&h).spoken_count);
    click(&mut h, "Announcements");
    until(&mut h, "the files", |h| h.query_by_label("2.0 s").is_some());
    assert!(h.query_by_label("The numbers 1 to 4 are ready.").is_some());
    // Four files, and the timeline's legend.
    assert_eq!(h.query_all_by_label("count-in").count(), 5);
    assert_eq!(h.query_all_by_label("unused").count(), 1);
    shot(&mut h, "announcement-files");
    click(&mut h, "Delete unused files");
    assert!(h.query_by_label("Delete 1 unused file(s)?").is_some());
    h.get_all_by_label("Delete").last().unwrap().click();
    settle(&mut h);
    until(&mut h, "the files", |h| {
        h.query_by_label("unused").is_none()
    });
    assert!(!say.join("Old take.wav").exists());
    assert!(say.join("Chorus.wav").exists());
    assert!(say.join("Other song.wav").exists(), "of another song");
    // The song uses the numbers only while it counts aloud.
    click(&mut h, "Announcements");
    click(&mut h, "Spoken");
    assert!(!the_song(&h).spoken_count);
    click(&mut h, "Announcements");
    until(&mut h, "the files", |h| {
        h.query_all_by_label("unused").count() == 4
    });
    assert!(says(&h, "This song has no spoken count-in."));
}

#[test]
fn songs_get_their_audio() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness(dir.path());
    open_song(&mut h, dir.path());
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
    until(&mut h, "the waveforms", |h| {
        ["Midnight Train.wav  0:03", "Pads.wav  0:01"]
            .iter()
            .all(|t| h.query_by_label(t).is_some())
    });
    let files: Vec<(&str, &str)> = the_song(&h)
        .stems
        .iter()
        .map(|s| (s.file.as_str(), s.role.as_str()))
        .collect();
    assert_eq!(files[0], ("Audio/Midnight Train.wav", "Song"));
    assert_eq!(files[1], ("Audio/MT click.wav", "Click"));
    assert_eq!(files[2], (far.to_str().unwrap(), "Pads"));
    assert_eq!(files.len(), 3, "the broken file and the text are left out");
    assert!(says(&h, "broken.wav"));
    h.get_by_label("Add audio files").scroll_to_me();
    settle(&mut h);
    shot(&mut h, "audio");
    // Undone in one step.
    h.state_mut().undo();
    settle(&mut h);
    assert!(the_song(&h).stems.is_empty());
}

#[test]
fn the_tempo_is_found_in_the_audio() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness_sized(dir.path(), 1280.0, 1000.0);
    open_song(&mut h, dir.path());
    let song = dir.path().join("Audio/Groove.wav");
    sound(&song, 20, true);
    h.state_mut().add_stems(vec![song]);
    settle(&mut h);
    // Later than edits are taken together.
    std::thread::sleep(Duration::from_millis(1100));
    press(&mut h, "Detect tempo");
    until(&mut h, "the tempo", |h| !h.state().detecting());
    let s = the_song(&h).clone();
    assert_eq!(s.tempo.len(), 1, "{:?}", s.tempo);
    assert!((s.tempo[0].bpm - 120.0).abs() < 0.2, "{:?}", s.tempo);
    assert!(s.beats.len() >= 38, "{}", s.beats.len());
    assert!(s.start_secs < 0.01, "{}", s.start_secs);
    assert_eq!(s.tempo[0].beats, 4, "no accents: 4/4");
    assert_eq!(s.mode, TempoMode::Grid, "steady");
    assert!(says(&h, "120.0 BPM") && says(&h, "the tempo is steady"));
    shot(&mut h, "tempo");

    // Counted half as fast, and back.
    press(&mut h, "Half tempo");
    assert!((the_song(&h).tempo[0].bpm - 60.0).abs() < 0.1);
    press(&mut h, "Double tempo");
    assert!((the_song(&h).tempo[0].bpm - 120.0).abs() < 0.2);
    // The click on every beat of the recording.
    press(&mut h, "Every beat");
    assert_eq!(the_song(&h).mode, TempoMode::Free);
    press(&mut h, "Steady grid");
    assert_eq!(the_song(&h).mode, TempoMode::Grid);
    press(&mut h, "Tap along");
    assert!(says(&h, "Start listening, then press T on every beat"));
    shot(&mut h, "tempo-tap");
    // Undo takes it all back.
    for _ in 0..8 {
        h.state_mut().undo();
    }
    settle(&mut h);
    assert!(the_song(&h).beats.is_empty());
}

// -------------------------------------------------------------------- exporting

#[test]
fn a_song_is_exported() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness_sized(dir.path(), 1280.0, 1000.0);
    open_song(&mut h, dir.path());
    let audio = dir.path().join("Audio/Train.wav");
    sound(&audio, 3, true);
    h.state_mut().add_stems(vec![audio]);
    let song = &mut h.state_mut().doc.as_mut().unwrap().show.songs[0];
    song.tc_start = "01:00:00:00".parse().ok();
    settle(&mut h);
    click(&mut h, "Export");
    shot(&mut h, "export");
    let out = dir.path().join("Export");
    click(&mut h, "Export files");
    until(&mut h, "the export", |h| !h.state().exporting());
    assert!(says(&h, "Exported 1 file to"));
    let made = std::fs::read(out.join("Midnight Train.wav")).unwrap();
    assert_eq!(&made[..4], b"RIFF");
    let summary = std::fs::read_to_string(out.join("Export summary.txt")).unwrap();
    assert!(summary.contains("Midnight Train.wav"), "{summary}");
    assert!(summary.contains("TC 01:00:00:00"), "{summary}");

    // As MP3, under its own number.
    h.state_mut().doc.as_mut().unwrap().show.songs[0].number = "7a".into();
    click(&mut h, "MP3");
    shot(&mut h, "export-mp3");
    click(&mut h, "Export files");
    until(&mut h, "the export", |h| !h.state().exporting());
    let mp3 = std::fs::metadata(out.join("7a Midnight Train.mp3")).unwrap();
    assert!(mp3.len() > 10_000, "{}", mp3.len());
}

/// Ticked in the list, each with its own settings; one that is gone does not
/// stop the others.
/// The conductor screen as a video, set up in the window and made.
#[test]
fn a_video_is_exported() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness_sized(dir.path(), 1280.0, 1000.0);
    let path = dir.path().join("Midnight Train.maestro");
    let cue = |bar, text: &str, color: &str| Cue {
        bar,
        text: text.into(),
        color: color.into(),
        streamer_color: color.into(),
        ..Cue::default()
    };
    let mut show = Show {
        songs: vec![Song {
            id: 1,
            title: "Midnight Train".into(),
            bars: 4,
            cues: vec![cue(1, "Verse", "blue"), cue(3, "Chorus", "orange")],
            ..Song::default()
        }],
        ..Show::default()
    };
    (show.export.video.width, show.export.video.height) = (1280, 720);
    show.export.video.fps = 25;
    file::save(&show, &path).unwrap();
    h.state_mut().open(&path);
    settle(&mut h);
    click(&mut h, "Export");
    click(&mut h, "Conductor video");
    shot(&mut h, "export-video-off");
    click(&mut h, "Make a video of the conductor screen (MP4)");
    for part in ["Bar and beat", "Next cue", "Beat lights", "Streamer width"] {
        assert!(says(&h, part), "{part}");
    }
    shot(&mut h, "export-video");
    // Only the video.
    click(&mut h, "Audio files");
    click(&mut h, "Make audio files");
    shot(&mut h, "export-audio-off");
    if maestro::video::ffmpeg().is_none() {
        assert!(says(&h, "FFmpeg is missing"));
        return;
    }
    click(&mut h, "Export files");
    until(&mut h, "the export", |h| !h.state().exporting());
    assert!(
        says(&h, "Exported 1 file to"),
        "{:?}",
        h.state().notice_text()
    );
    let out = dir.path().join("Export");
    assert!(out.join("Midnight Train.mp4").metadata().unwrap().len() > 1000);
    assert!(!out.join("Midnight Train.wav").exists());
    let summary = std::fs::read_to_string(out.join("Export summary.txt")).unwrap();
    assert!(summary.contains("Midnight Train.mp4"), "{summary}");
    // Ended in the middle of it: nothing half made stays.
    std::fs::remove_dir_all(&out).unwrap();
    click(&mut h, "Export files");
    h.state_mut().on_exit();
    let left = std::fs::read_dir(&out).map_or(0, |d| d.count());
    assert_eq!(left, 0);
}

#[test]
fn several_songs_are_exported() {
    let dir = tempfile::tempdir().unwrap();
    for (title, format) in [
        ("One", mae_core::export::Format::Wav),
        ("Two", mae_core::export::Format::Mp3),
    ] {
        let path = song_file(dir.path(), &steady(title, 120.0, 4), 0);
        let mut show = file::load(&path).unwrap();
        show.export.format = format;
        file::save(&show, &path).unwrap();
    }
    song_file(dir.path(), &steady("Three", 120.0, 4), 0);
    let mut h = harness(dir.path());
    until(&mut h, "the songs", |h| listed(h).len() == 3);
    click(&mut h, "Select One");
    click(&mut h, "Select Two");
    shot(&mut h, "start-ticked");
    click(&mut h, "Export 2 songs");
    until(&mut h, "the export", |h| !h.state().exporting());
    assert!(h.query_by_label("2 songs exported").is_some());
    shot(&mut h, "export-songs");
    let out = dir.path().join("Export");
    for f in ["One.wav", "Two.mp3"] {
        assert!(out.join(f).is_file(), "{f}");
    }
    assert!(!out.join("Three.wav").exists());
    let summary = std::fs::read_to_string(out.join("Export summary.txt")).unwrap();
    assert!(summary.contains("One.wav") && summary.contains("Two.mp3"));
    click(&mut h, "Done");
    assert!(h.query_by_label("2 songs exported").is_none());

    h.state_mut().export_files(vec![
        dir.path().join("Gone.maestro"),
        dir.path().join("Three.maestro"),
    ]);
    until(&mut h, "the export", |h| !h.state().exporting());
    assert!(h.query_by_label("1 of 2 songs exported").is_some());
    assert!(says(&h, "Not exported: "));
    assert!(out.join("Three.wav").is_file());
    shot(&mut h, "export-songs-problem");
}

// ------------------------------------------------------------------------ sizes

/// The song page and its windows in the smallest window: everything can be reached.
#[test]
fn the_song_page_fits_the_smallest_window() {
    let dir = tempfile::tempdir().unwrap();
    let [w, height] = maestro::MIN_SIZE;
    let mut h = harness_sized(dir.path(), w, height);
    open_song(&mut h, dir.path());
    let audio = dir.path().join("Audio/Train.wav");
    sound(&audio, 3, true);
    h.state_mut().add_stems(vec![audio]);
    until(&mut h, "the waveform", |h| says(h, "Train.wav  0:03"));
    let window = h.ctx.content_rect();
    shot(&mut h, "small-song");
    for (label, name) in [
        ("Detect tempo", "small-song-tempo"),
        ("Add audio files", "small-song-audio"),
        ("Add tempo change", "small-song-changes"),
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
    let last = |h: &H| {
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
    h.get_by_label("Conductor video").scroll_to_me();
    settle(&mut h);
    click(&mut h, "Conductor video");
    click(&mut h, "Make a video of the conductor screen (MP4)");
    shot(&mut h, "small-export-video");
    h.get_by_label("Export files").scroll_to_me();
    settle(&mut h);
    shot(&mut h, "small-export-video-end");
    assert!(window.contains_rect(h.get_by_label("Export files").rect()));
}

/// The longest song there can be, with many cues, does not make the window slow.
#[test]
fn a_very_long_song_stays_fluent() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness(dir.path());
    open_song(&mut h, dir.path());
    let song = &mut h.state_mut().doc.as_mut().unwrap().show.songs[0];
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
/// Without what the song page has scrolled away under the bars at the bottom.
fn drawn(h: &H) -> Vec<(String, egui::Rect, bool)> {
    let bars = h.query_by_label("Listen").map(|listen| {
        // All of the page, but not the bars: as far up as "Listen" is not in it.
        let mut page = h.get_by_label("Add cue").accesskit_node();
        while let Some(up) = page.parent() {
            if listen.accesskit_node().is_descendant_of(&up) {
                break;
            }
            page = up;
        }
        (page, listen.rect().top())
    });
    let mut out = Vec::new();
    for node in h.root().children_recursive() {
        let n = node.accesskit_node();
        if n.bounding_box().is_none() {
            continue;
        }
        let hidden = |(page, top)| node.rect().bottom() > top && n.is_descendant_of(&page);
        if bars.is_some_and(hidden) {
            continue;
        }
        let text = n
            .label()
            .or_else(|| n.value())
            .unwrap_or_default()
            .to_string();
        if text.is_empty() {
            continue;
        }
        out.push((text, node.rect(), n.role() == Role::Label));
    }
    out
}

/// The list, the form for a new song and the song page at the minimum size, 1280×720,
/// 1920×1080 and 2560×1440, each at 100, 150 and 200 % display scaling: nothing cut off
/// at the sides, no texts on each other.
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
            let dir = tempfile::tempdir().unwrap();
            three_songs(dir.path());
            let mut app = App::new(&egui::Context::default(), None);
            app.settings = Settings {
                folder: Some(dir.path().to_path_buf()),
                ..Settings::default()
            };
            let mut h = window(app, size[0], size[1], scale);
            until(&mut h, "the songs", |h| listed(h).len() == 3);
            let area = h.ctx.content_rect();
            let name = format!("size-{}x{}@{scale}", size[0] as u32, size[1] as u32);
            let mut check = |h: &mut H, page: &str| {
                let items = drawn(h);
                assert!(items.len() > 5, "{page}: only {} texts seen", items.len());
                for p in maestro::ui_kit::layout_problems(area, &items) {
                    problems.push(format!("{name} {page}: {p}"));
                }
                shot(h, &format!("{name}-{page}"));
            };
            check(&mut h, "start");
            // Behind the form the list goes on: only the form is looked at.
            h.state_mut().open_new_form();
            settle(&mut h);
            let create = h.get_by_label("Create song").rect();
            assert!(area.contains_rect(create), "{name}: {create:?}");
            shot(&mut h, &format!("{name}-new-song"));
            h.state_mut().start.form = None;
            open_song(&mut h, dir.path());
            check(&mut h, "song");
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
