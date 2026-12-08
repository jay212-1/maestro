//! Window and engine as real processes' worth of sockets: who may connect,
//! and what happens when a window vanishes.
#![allow(clippy::unwrap_used, clippy::panic)]

use mae_core::ipc::{RunInfo, ToEngine, ToWindow, RUN_FILE};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

struct Engine {
    dir: tempfile::TempDir,
    restarted: mpsc::Receiver<Vec<std::ffi::OsString>>,
    thread: std::thread::JoinHandle<bool>,
}

fn engine() -> Engine {
    engine_in(tempfile::tempdir().unwrap())
}

fn engine_in(dir: tempfile::TempDir) -> Engine {
    let path = dir.path().to_path_buf();
    let (tx, restarted) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        mae_engine::server::run(&path, false, |a| {
            let _ = tx.send(a.to_vec());
            Ok(())
        })
        .unwrap()
    });
    for _ in 0..100 {
        if dir.path().join(RUN_FILE).exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Engine {
        dir,
        restarted,
        thread,
    }
}

fn info(dir: &Path) -> RunInfo {
    serde_json::from_str(&std::fs::read_to_string(dir.join(RUN_FILE)).unwrap()).unwrap()
}

fn send(s: &mut TcpStream, m: &ToEngine) {
    writeln!(s, "{}", serde_json::to_string(m).unwrap()).unwrap();
}

fn window(dir: &Path) -> (TcpStream, ToWindow) {
    let i = info(dir);
    let mut s = TcpStream::connect(("127.0.0.1", i.port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    send(&mut s, &ToEngine::Hello { key: i.key });
    let mut line = String::new();
    BufReader::with_capacity(1, s.try_clone().unwrap())
        .read_line(&mut line)
        .unwrap();
    (s, serde_json::from_str(&line).unwrap())
}

#[test]
fn a_window_connects_and_quits() {
    let e = engine();
    let (mut w, hello) = window(e.dir.path());
    assert!(matches!(hello, ToWindow::Welcome { .. }));
    // A second window and a second engine are turned away.
    assert_eq!(window(e.dir.path()).1, ToWindow::Busy);
    assert!(!mae_engine::server::run(e.dir.path(), false, |_| Ok(())).unwrap());
    send(&mut w, &ToEngine::Quit);
    assert!(e.thread.join().unwrap());
    assert!(e.restarted.try_recv().is_err(), "quitting restarts nothing");
    assert!(!e.dir.path().join(RUN_FILE).exists());
}

#[test]
fn a_wrong_key_is_refused() {
    let e = engine();
    let mut s = TcpStream::connect(("127.0.0.1", info(e.dir.path()).port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    send(&mut s, &ToEngine::Hello { key: "no".into() });
    send(&mut s, &ToEngine::Quit);
    let mut all = Vec::new();
    let _ = s.read_to_end(&mut all);
    assert!(all.is_empty());
    let (mut w, hello) = window(e.dir.path());
    assert!(matches!(hello, ToWindow::Welcome { .. }));
    send(&mut w, &ToEngine::Quit);
    e.thread.join().unwrap();
}

#[test]
fn a_vanished_window_comes_back_with_its_show() {
    let e = engine();
    let (mut w, _) = window(e.dir.path());
    send(
        &mut w,
        &ToEngine::Open {
            path: Some(PathBuf::from("/a.maestro")),
            show_mode: true,
        },
    );
    std::thread::sleep(Duration::from_millis(200));
    drop(w);
    let args = e.restarted.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(args, ["--show", "/a.maestro"]);
    let (mut w, _) = window(e.dir.path());
    send(&mut w, &ToEngine::Quit);
    e.thread.join().unwrap();
}

fn status(
    r: &mut impl BufRead,
    ok: impl Fn(&mae_core::ipc::Status) -> bool,
) -> mae_core::ipc::Status {
    for _ in 0..200 {
        let mut line = String::new();
        r.read_line(&mut line).unwrap();
        if let ToWindow::Status(s) = serde_json::from_str(&line).unwrap() {
            if ok(&s) {
                return *s;
            }
        }
    }
    panic!("never happened");
}

fn show() -> ToEngine {
    use mae_core::show::{Cue, Show, Song};
    let song = |id, bars| Song {
        id,
        title: format!("Song {id}"),
        bars,
        count_in: 0,
        lead: false,
        ..Song::default()
    };
    let mut first = song(1, 100);
    first.cues.push(Cue {
        audio: "missing.wav".into(),
        ..Cue::default()
    });
    ToEngine::Load {
        show: Box::new(Show {
            songs: vec![first, song(2, 1), song(3, 1)],
            ..Show::default()
        }),
        dir: PathBuf::from("/nowhere"),
    }
}

#[test]
fn songs_start_stop_and_follow_each_other() {
    let e = engine();
    let (mut w, _) = window(e.dir.path());
    let mut r = BufReader::new(w.try_clone().unwrap());
    send(&mut w, &show());
    let s = status(&mut r, |s| s.selected == Some(1));
    assert!(s.playing.is_none() && s.audio.device.is_empty());
    assert!(s.warnings.iter().any(|w| w.contains("missing.wav")));
    send(&mut w, &ToEngine::Go);
    let s = status(&mut r, |s| s.playing.as_ref().is_some_and(|p| p.beat == 2));
    assert_eq!(s.playing.unwrap().title, "Song 1");
    // GO again does nothing; the next one can be prepared meanwhile.
    send(&mut w, &ToEngine::Go);
    send(&mut w, &ToEngine::Next);
    let s = status(&mut r, |s| s.selected == Some(2));
    assert!(s.playing.unwrap().secs > 0.4);
    send(&mut w, &ToEngine::Go);
    status(&mut r, |s| s.playing.as_ref().is_some_and(|p| p.song == 2));
    // Two seconds later it is over and the third one waits.
    let s = status(&mut r, |s| s.playing.is_none());
    assert_eq!(s.selected, Some(3));
    assert!(!e.dir.path().join("resume.json").exists());
    send(&mut w, &ToEngine::Next);
    send(&mut w, &ToEngine::Select { song: 1 });
    send(&mut w, &ToEngine::Go);
    status(&mut r, |s| s.playing.is_some());
    send(&mut w, &ToEngine::Stop);
    let s = status(&mut r, |s| s.playing.is_none());
    assert_eq!(s.selected, Some(1));
    send(&mut w, &ToEngine::Quit);
    e.thread.join().unwrap();
}

#[test]
fn after_a_crash_the_song_goes_on_where_it_would_be() {
    let dir = tempfile::tempdir().unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let resume = format!(
        r#"{{"song":1,"start_ms":{},"saved_ms":{}}}"#,
        now - 20_000,
        now - 2000
    );
    std::fs::write(dir.path().join("resume.json"), resume).unwrap();
    let e = engine_in(dir);
    let (mut w, _) = window(e.dir.path());
    let mut r = BufReader::new(w.try_clone().unwrap());
    send(&mut w, &show());
    let s = status(&mut r, |s| s.playing.is_some());
    let real = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as f64;
    let want = (real - (now as f64 - 20_000.0)) / 1000.0;
    let got = s.playing.unwrap().secs;
    assert!((got - want).abs() < 0.2, "{got} {want}");
    send(&mut w, &ToEngine::Quit);
    e.thread.join().unwrap();
}
