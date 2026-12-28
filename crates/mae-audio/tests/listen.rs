//! Listening in the editor, on the silent output: no device is touched.
#![allow(clippy::unwrap_used, clippy::panic)]

use mae_audio::listen::Listener;
use mae_core::ipc::{AudioSettings, Status, ToEngine};
use mae_core::show::{Cue, Show, Song};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A listener that opens no device.
fn listener(config: Option<PathBuf>) -> (Listener, Arc<AtomicUsize>) {
    std::env::set_var("SHOWMASTER_NO_AUDIO_DEVICES", "1");
    let repaints = Arc::new(AtomicUsize::new(0));
    let r = repaints.clone();
    let l = Listener::start(config, move || {
        r.fetch_add(1, Relaxed);
    });
    (l.unwrap(), repaints)
}

fn until(l: &Listener, what: &str, ok: impl Fn(&Status) -> bool) -> Status {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let s = l.status_at().0;
        if ok(&s) {
            return s;
        }
        assert!(Instant::now() < end, "never: {what}; {s:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Two bars of 4/4 at 120: four seconds.
fn song() -> Song {
    Song {
        id: 1,
        title: "One".into(),
        bars: 2,
        count_in: 0,
        ..Song::default()
    }
}

fn load(l: &Listener, song: Song, dir: &Path) {
    let show = Box::new(Show {
        songs: vec![song],
        ..Show::default()
    });
    l.send(ToEngine::Load {
        show,
        dir: dir.to_path_buf(),
    });
}

fn preview(song: u64, from: f64) -> ToEngine {
    ToEngine::Preview {
        song,
        from,
        click_db: 0.0,
        audio_db: 0.0,
    }
}

#[test]
fn a_song_runs_from_where_it_is_started_to_its_end() {
    let dir = tempfile::tempdir().unwrap();
    let (l, repaints) = listener(None);
    let s = until(&l, "says that there is no sound", |s| {
        s.audio.error.is_some()
    });
    assert!(s.audio.device.is_empty() && s.devices.is_empty());
    assert!(s.preview.is_none());
    load(&l, song(), dir.path());
    let begun = Instant::now();
    l.send(preview(1, 3.0));
    until(&l, "plays", |s| s.preview.is_some());
    let mut last = 3.0;
    while let Some(p) = l.status_at().0.preview {
        assert_eq!(p.song, 1);
        assert!(p.secs >= last, "back from {last} to {}", p.secs);
        assert!(p.secs < 6.0);
        last = p.secs;
        assert!(begun.elapsed() < Duration::from_secs(20), "it never ends");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(last > 3.7, "it stopped at {last}");
    assert!(begun.elapsed() > Duration::from_millis(900), "in real time");
    assert!(repaints.load(Relaxed) > 5);
    assert!(l.status_at().0.warnings.is_empty());
}

#[test]
fn stops_at_once_and_ignores_songs_that_are_gone() {
    let dir = tempfile::tempdir().unwrap();
    let (l, _) = listener(None);
    load(&l, song(), dir.path());
    l.send(preview(1, 0.0));
    until(&l, "plays", |s| s.preview.is_some_and(|p| p.secs > 0.05));
    let asked = Instant::now();
    l.send(ToEngine::PreviewStop);
    until(&l, "stops", |s| s.preview.is_none());
    assert!(asked.elapsed() < Duration::from_secs(1));
    // Another project is opened while one plays.
    l.send(preview(1, 0.0));
    until(&l, "plays again", |s| s.preview.is_some());
    load(&l, Song { id: 2, ..song() }, dir.path());
    until(&l, "stops with its song", |s| s.preview.is_none());
    l.send(preview(1, 0.0));
    l.send(preview(2, 0.0));
    until(&l, "the other one plays", |s| {
        s.preview.is_some_and(|p| p.song == 2)
    });
}

#[test]
fn says_what_does_not_work() {
    let dir = tempfile::tempdir().unwrap();
    let (l, _) = listener(None);
    let cue = |bar, audio: &str| Cue {
        bar,
        audio: audio.into(),
        ..Cue::default()
    };
    let bad = Song {
        cues: vec![cue(1, "gone.wav"), cue(9, "")],
        ..song()
    };
    load(&l, bad, dir.path());
    let s = until(&l, "two warnings", |s| s.warnings.len() == 2);
    assert!(s.warnings[0].contains("gone.wav"), "{:?}", s.warnings);
    assert!(s.warnings[1].contains("no bar 9"), "{:?}", s.warnings);
    // No bars and no audio: nothing to play.
    load(&l, Song { bars: 0, ..song() }, dir.path());
    l.send(preview(1, 0.0));
    let s = until(&l, "says why", |s| {
        s.warnings.len() == 1 && s.preview.is_none()
    });
    assert!(s.warnings[0].contains("no length"), "{:?}", s.warnings);
}

#[test]
fn the_settings_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let mine = AudioSettings {
        device: Some("Interface".into()),
        ..AudioSettings::default()
    };
    let (l, _) = listener(Some(dir.path().to_path_buf()));
    l.send(ToEngine::Audio {
        settings: mine.clone(),
    });
    until(&l, "takes them", |s| s.settings == mine);
    let asked = Instant::now();
    drop(l);
    assert!(asked.elapsed() < Duration::from_millis(500), "never waits");
    let (l, _) = listener(Some(dir.path().to_path_buf()));
    until(&l, "reads them again", |s| s.settings == mine);
}
