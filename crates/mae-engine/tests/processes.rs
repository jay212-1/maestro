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
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_path_buf();
    let (tx, restarted) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        mae_engine::server::run(&path, |a| {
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
    BufReader::new(s.try_clone().unwrap())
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
    assert!(!mae_engine::server::run(e.dir.path(), |_| Ok(())).unwrap());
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
