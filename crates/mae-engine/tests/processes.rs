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

fn no_ndi() -> std::io::Result<std::process::Child> {
    Err(std::io::Error::other("no NDI here"))
}

fn engine() -> Engine {
    engine_in(tempfile::tempdir().unwrap())
}

fn engine_in(dir: tempfile::TempDir) -> Engine {
    let path = dir.path().to_path_buf();
    let (tx, restarted) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        mae_engine::server::run(
            &path,
            false,
            |a| {
                let _ = tx.send(a.to_vec());
                Ok(())
            },
            no_ndi,
        )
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
    assert!(!mae_engine::server::run(e.dir.path(), false, |_| Ok(()), no_ndi).unwrap());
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

/// A song playing since `ago_ms`, as an engine that crashed leaves it:
/// the way to make a song play without timecode.
fn playing_since(dir: &Path, song: u64, ago_ms: u64) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let resume = format!(
        r#"{{"song":{song},"start_ms":{},"saved_ms":{}}}"#,
        now - ago_ms,
        now - 100
    );
    std::fs::write(dir.join("resume.json"), resume).unwrap();
}

#[test]
fn the_setlist_is_stepped_and_a_song_that_ends_moves_on() {
    let dir = tempfile::tempdir().unwrap();
    playing_since(dir.path(), 2, 500);
    let e = engine_in(dir);
    let (mut w, _) = window(e.dir.path());
    let mut r = BufReader::new(w.try_clone().unwrap());
    send(&mut w, &show());
    let s = status(&mut r, |s| s.playing.as_ref().is_some_and(|p| p.song == 2));
    assert!(s.audio.device.is_empty());
    assert!(s.warnings.iter().any(|w| w.contains("missing.wav")));
    // Song 2 lasts a bar: then the third one waits.
    let s = status(&mut r, |s| s.playing.is_none());
    assert_eq!(s.selected, Some(3));
    assert!(!e.dir.path().join("resume.json").exists());
    send(&mut w, &ToEngine::Previous);
    status(&mut r, |s| s.selected == Some(2));
    send(&mut w, &ToEngine::Select { song: 1 });
    status(&mut r, |s| s.selected == Some(1));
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

/// Sends MIDI timecode at 25 fps from `from` (frame number) for `frames` frames,
/// as Show Master does: quarter frames, a full cycle every two frames.
fn mtc(sender: &sm_rtpmidi::Session, from: u64, frames: u64) {
    use sm_timecode::{FrameRate, Timecode};
    let t0 = std::time::Instant::now();
    for k in (0..frames).step_by(2) {
        let tc = Timecode::from_frame_number(from + k, FrameRate::F25);
        let (h, m, s, f) = (tc.hours, tc.minutes, tc.seconds, tc.frames);
        let pieces = [
            f & 15,
            f >> 4,
            s & 15,
            s >> 4,
            m & 15,
            m >> 4,
            h & 15,
            (h >> 4) | 2,
        ];
        for (n, v) in pieces.iter().enumerate() {
            let due = t0 + Duration::from_micros((k * 40_000) + n as u64 * 10_000);
            std::thread::sleep(due.saturating_duration_since(std::time::Instant::now()));
            sender.send(&[0xF1, ((n as u8) << 4) | v]).unwrap();
        }
    }
}

#[test]
fn timecode_picks_the_song_and_where_it_is() {
    use mae_core::ipc::{SyncSettings, TcSource};
    use mae_core::show::{Show, Song};
    let dir = tempfile::tempdir().unwrap();
    let sync = SyncSettings {
        source: TcSource::Mtc,
        rtp_name: "Maestro Test".into(),
        rtp_port: 0,
        ..SyncSettings::default()
    };
    std::fs::write(
        dir.path().join("sync.json"),
        serde_json::to_vec(&sync).unwrap(),
    )
    .unwrap();
    let e = engine_in(dir);
    let (mut w, _) = window(e.dir.path());
    let mut r = BufReader::new(w.try_clone().unwrap());
    let song = |id, tc: &str| Song {
        id,
        title: format!("Song {id}"),
        bars: 0,
        count_in: 0,
        tc_start: tc.parse().ok(),
        ..Song::default()
    };
    let show = Show {
        songs: vec![song(1, "01:00:00:00"), song(2, "02:00:00:00")],
        ..Show::default()
    };
    send(
        &mut w,
        &ToEngine::Load {
            show: Box::new(show),
            dir: PathBuf::from("/nowhere"),
        },
    );
    let s = status(&mut r, |s| s.tc.input.contains("port"));
    // Without a network (sandbox) there is nothing to test.
    let Some(port) =
        s.tc.input
            .split("port ")
            .nth(1)
            .and_then(|p| p.split(')').next())
    else {
        return;
    };
    let mut c = sm_rtpmidi::SessionConfig::new("Sender");
    c.port = 0;
    let sender = sm_rtpmidi::Session::start(c).unwrap();
    sender
        .connect(format!("127.0.0.1:{port}").parse().unwrap())
        .unwrap();
    let t0 = std::time::Instant::now();
    while sender
        .peers()
        .iter()
        .all(|p| p.state != sm_rtpmidi::PeerState::Connected)
    {
        assert!(t0.elapsed() < Duration::from_secs(5), "no connection");
        std::thread::sleep(Duration::from_millis(20));
    }
    // From 00:59:59:00, two seconds; the song is followed while it comes.
    let hour = 3600 * 25;
    let s = std::thread::scope(|scope| {
        let t0 = std::time::Instant::now();
        scope.spawn(|| mtc(&sender, hour - 25, 50));
        let s = status(&mut r, |s| s.playing.as_ref().is_some_and(|p| p.secs > 0.5));
        let want = t0.elapsed().as_secs_f64() - 1.0;
        let got = s.playing.as_ref().map_or(0.0, |p| p.secs);
        assert!((got - want).abs() < 0.1, "{got} {want}");
        s
    });
    assert_eq!(
        (s.playing.unwrap().song, s.tc.state.as_str()),
        (1, "locked")
    );
    assert!(s.tc.peers.iter().any(|p| p == "Sender"), "{:?}", s.tc.peers);
    // It goes on by itself for two seconds, then stops.
    let s = status(&mut r, |s| s.tc.state == "freewheel");
    assert!(s.playing.is_some());
    let s = status(&mut r, |s| s.playing.is_none());
    assert_eq!(s.tc.state, "lost");
    // A jump to the second song.
    std::thread::scope(|scope| {
        let t0 = std::time::Instant::now();
        scope.spawn(|| mtc(&sender, 2 * hour + 50, 25));
        let s = status(&mut r, |s| s.playing.as_ref().is_some_and(|p| p.secs > 2.5));
        let p = s.playing.unwrap();
        let want = 2.0 + t0.elapsed().as_secs_f64();
        assert_eq!(p.song, 2);
        assert!((p.secs - want).abs() < 0.1, "{} {want}", p.secs);
    });
    // A full frame stops it at once.
    sender
        .send(&[0xF0, 0x7F, 0x7F, 0x01, 0x01, (1 << 5) | 1, 0, 30, 0, 0xF7])
        .unwrap();
    let s = status(&mut r, |s| s.playing.is_none());
    assert_eq!((s.tc.state.as_str(), s.tc.song), ("stopped", Some(1)));
    send(&mut w, &ToEngine::Quit);
    e.thread.join().unwrap();
}

/// Timecode over RTP-MIDI to the song's place, to the millisecond: where the
/// engine puts the song against where the timecode says it is.
#[test]
fn the_song_meets_the_timecode_within_two_milliseconds() {
    use mae_core::ipc::{SyncSettings, TcSource};
    use mae_core::show::{Show, Song};
    let dir = tempfile::tempdir().unwrap();
    let sync = SyncSettings {
        source: TcSource::Mtc,
        rtp_name: "Maestro Exact".into(),
        rtp_port: 0,
        ..SyncSettings::default()
    };
    std::fs::write(
        dir.path().join("sync.json"),
        serde_json::to_vec(&sync).unwrap(),
    )
    .unwrap();
    let e = engine_in(dir);
    let (mut w, _) = window(e.dir.path());
    let mut r = BufReader::new(w.try_clone().unwrap());
    let show = Show {
        songs: vec![Song {
            id: 1,
            title: "Song".into(),
            bars: 0,
            count_in: 0,
            tc_start: "01:00:00:00".parse().ok(),
            ..Song::default()
        }],
        ..Show::default()
    };
    send(
        &mut w,
        &ToEngine::Load {
            show: Box::new(show),
            dir: PathBuf::from("/nowhere"),
        },
    );
    let s = status(&mut r, |s| s.tc.input.contains("port"));
    let Some(port) =
        s.tc.input
            .split("port ")
            .nth(1)
            .and_then(|p| p.split(')').next())
    else {
        return;
    };
    let mut c = sm_rtpmidi::SessionConfig::new("Exact");
    c.port = 0;
    let sender = sm_rtpmidi::Session::start(c).unwrap();
    sender
        .connect(format!("127.0.0.1:{port}").parse().unwrap())
        .unwrap();
    let t0 = std::time::Instant::now();
    while sender
        .peers()
        .iter()
        .all(|p| p.state != sm_rtpmidi::PeerState::Connected)
    {
        assert!(t0.elapsed() < Duration::from_secs(5), "no connection");
        std::thread::sleep(Duration::from_millis(20));
    }
    // One second before the song, then six seconds of it.
    let hour = 3600 * 25;
    let (truth, starts) = std::thread::scope(|scope| {
        let t0 = std::time::Instant::now();
        scope.spawn(|| mtc(&sender, hour - 25, 175));
        let truth = t0 + Duration::from_secs(1);
        // Once locked and settled, the song start each status implies.
        status(&mut r, |s| s.playing.as_ref().is_some_and(|p| p.secs > 2.0));
        let mut starts = Vec::new();
        while t0.elapsed() < Duration::from_secs(6) {
            let s = status(&mut r, |s| s.playing.is_some());
            let at = std::time::Instant::now();
            starts.push(at - Duration::from_secs_f64(s.playing.unwrap().secs));
        }
        (truth, starts)
    });
    // Statuses arrive late, never early: the earliest is the engine's start.
    let start = starts.into_iter().min().unwrap();
    let off = match start > truth {
        true => (start - truth).as_secs_f64(),
        false => -(truth - start).as_secs_f64(),
    };
    println!("the song is {:+.2} ms off the timecode", off * 1000.0);
    assert!(off.abs() < 0.002, "{:+.2} ms", off * 1000.0);
    send(&mut w, &ToEngine::Quit);
    e.thread.join().unwrap();
}

/// A request to Show Master on this computer.
fn sm(port: u16, method: &str, path: &str, body: &str) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    s.write_all(req.as_bytes()).unwrap();
    let mut answer = String::new();
    s.read_to_string(&mut answer).unwrap();
    answer
        .split("\r\n\r\n")
        .nth(1)
        .unwrap_or_default()
        .to_string()
}

/// Against a real Show Master (`showmaster --headless --local-only --port N`):
/// `SHOWMASTER_PORT=N cargo test -p mae-engine --test processes -- --ignored`
#[test]
#[ignore]
fn follows_a_real_show_master() {
    use mae_core::ipc::{SyncSettings, TcSource};
    use mae_core::show::{Show, Song};
    let port: u16 = std::env::var("SHOWMASTER_PORT").unwrap().parse().unwrap();
    let session: serde_json::Value =
        serde_json::from_str(&sm(port, "GET", "/api/session", "")).unwrap();
    let token = session["token"].as_str().unwrap().to_string();
    let cmd = |c: serde_json::Value| {
        let a = sm(
            port,
            "POST",
            &format!("/api/v1/command?token={token}"),
            &c.to_string(),
        );
        assert!(a.contains("\"ok\":true"), "{c}: {a}");
    };
    let dir = tempfile::tempdir().unwrap();
    let sync = SyncSettings {
        source: TcSource::Mtc,
        rtp_name: "Maestro SM Test".into(),
        rtp_port: 5110,
        ..SyncSettings::default()
    };
    std::fs::write(
        dir.path().join("sync.json"),
        serde_json::to_vec(&sync).unwrap(),
    )
    .unwrap();
    let e = engine_in(dir);
    let (mut w, _) = window(e.dir.path());
    let mut r = BufReader::new(w.try_clone().unwrap());
    let show = Show {
        songs: vec![Song {
            id: 1,
            title: "Opener".into(),
            bars: 0,
            count_in: 0,
            tc_start: "01:00:00:00".parse().ok(),
            ..Song::default()
        }],
        ..Show::default()
    };
    send(
        &mut w,
        &ToEngine::Load {
            show: Box::new(show),
            dir: PathBuf::from("/nowhere"),
        },
    );
    status(&mut r, |s| s.tc.input.contains("5110"));
    cmd(serde_json::json!({"cmd": "tc_stop"}));
    cmd(serde_json::json!({"cmd": "update_show", "patch": {
        "rtp_midi": {"enabled": true, "session_name": "Show Master", "port": 5104},
        "timecode": {"rate": "25", "start": "00:59:58:00", "mode": "freerun",
                     "mtc_enabled": true, "mtc_port": "rtp:Show Master", "source": "generator"}}}));
    std::thread::sleep(Duration::from_secs(1));
    cmd(serde_json::json!({"cmd": "rtp_connect", "addr": "127.0.0.1:5110"}));
    // Show Master invites again every few seconds.
    let t0 = std::time::Instant::now();
    while status(&mut r, |_| true).tc.peers.is_empty() {
        assert!(
            t0.elapsed() < Duration::from_secs(30),
            "Show Master did not connect"
        );
    }
    cmd(serde_json::json!({"cmd": "tc_start", "from": "00:59:58:00"}));
    let s = status(&mut r, |s| s.playing.as_ref().is_some_and(|p| p.secs > 1.0));
    assert_eq!(s.tc.state, "locked");
    // Maestro against Show Master's own clock for ten seconds.
    let mut worst = 0.0f64;
    for _ in 0..20 {
        // Status comes 20 times a second: the newest, then Show Master's.
        for _ in 0..9 {
            status(&mut r, |_| true);
        }
        let s = status(&mut r, |_| true);
        let state: serde_json::Value = serde_json::from_str(&sm(
            port,
            "GET",
            &format!("/api/v1/state?token={token}"),
            "",
        ))
        .unwrap();
        let tc: sm_timecode::Timecode = state["tick"]["tc"]["position"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        let theirs = tc.to_frame_number(sm_timecode::FrameRate::F25) as f64 / 25.0 - 3600.0;
        let ours = s.playing.as_ref().map_or(f64::NAN, |p| p.secs);
        println!("Show Master {theirs:.3}  Maestro {ours:.3}  {}", s.tc.state);
        worst = worst.max((theirs - ours).abs());
    }
    println!("largest difference {worst:.3} s (the state is read in frames)");
    assert!(worst < 0.1, "{worst}");
    cmd(serde_json::json!({"cmd": "tc_stop"}));
    let s = status(&mut r, |s| s.playing.is_none());
    println!("after tc_stop: {}", s.tc.state);
    send(&mut w, &ToEngine::Quit);
    e.thread.join().unwrap();
}

/// The window works out where the song is from statuses that arrive a
/// little late: how late, over TCP, with the real engine?
#[test]
fn statuses_arrive_soon_enough_for_the_screen() {
    use mae_core::show::{Show, Song};
    let dir = tempfile::tempdir().unwrap();
    playing_since(dir.path(), 1, 100);
    let e = engine_in(dir);
    let (mut w, _) = window(e.dir.path());
    let mut r = BufReader::new(w.try_clone().unwrap());
    let show = Show {
        songs: vec![Song {
            id: 1,
            title: "A".into(),
            ..Song::default()
        }],
        ..Show::default()
    };
    send(
        &mut w,
        &ToEngine::Load {
            show: Box::new(show),
            dir: PathBuf::from("/nowhere"),
        },
    );
    status(&mut r, |s| s.playing.is_some());
    // The start each status implies, on this process's clock.
    let t0 = std::time::Instant::now();
    let mut starts = Vec::new();
    while t0.elapsed() < Duration::from_secs(3) {
        let s = status(&mut r, |s| s.playing.is_some());
        let at = t0.elapsed().as_secs_f64();
        starts.push(at - s.playing.unwrap().secs);
    }
    let best = starts.iter().copied().fold(f64::INFINITY, f64::min);
    let mut late: Vec<f64> = starts.iter().map(|s| (s - best) * 1000.0).collect();
    late.sort_by(f64::total_cmp);
    let q = |p: f64| late[((late.len() - 1) as f64 * p) as usize];
    println!(
        "{} statuses, late by ms: median {:.2}, 95 % {:.2}, max {:.2}",
        late.len(),
        q(0.5),
        q(0.95),
        q(1.0)
    );
    // The window takes the least late of the last 20. A frame is 16 ms: the
    // estimate may move by up to half of one (a loaded machine, e.g. during a
    // release build, has measured 4.6 ms).
    let windows: Vec<f64> = starts
        .windows(20)
        .map(|w| w.iter().copied().fold(f64::INFINITY, f64::min))
        .collect();
    let spread = windows.iter().copied().fold(f64::NEG_INFINITY, f64::max) - best;
    println!("estimate moves by at most {:.2} ms", spread * 1000.0);
    assert!(spread < 0.008, "{spread}");
    send(&mut w, &ToEngine::Quit);
    e.thread.join().unwrap();
}

#[test]
fn a_song_is_listened_to_from_a_point_and_ends() {
    let e = engine();
    let (mut w, _) = window(e.dir.path());
    let mut r = BufReader::new(w.try_clone().unwrap());
    send(&mut w, &show());
    status(&mut r, |s| s.selected == Some(1));
    // Song 2 lasts a bar (two seconds); from 1.2 s it plays 0.8 s.
    send(
        &mut w,
        &ToEngine::Preview {
            song: 2,
            from: 1.2,
            click_db: 0.0,
            audio_db: 0.0,
        },
    );
    let s = status(&mut r, |s| s.preview.is_some_and(|p| p.secs > 1.3));
    assert_eq!(s.preview.unwrap().song, 2);
    assert!(s.playing.is_none(), "no song is started");
    status(&mut r, |s| s.preview.is_none());
    // Stopped by hand.
    send(
        &mut w,
        &ToEngine::Preview {
            song: 1,
            from: 0.0,
            click_db: 0.0,
            audio_db: 0.0,
        },
    );
    status(&mut r, |s| s.preview.is_some());
    send(&mut w, &ToEngine::PreviewStop);
    status(&mut r, |s| s.preview.is_none());
    send(&mut w, &ToEngine::Quit);
    e.thread.join().unwrap();
}

/// Long run: MTC loops through three songs for `SOAK_MINUTES` (default 60);
/// the engine must be in the timecode's song, the song's start as the window
/// estimates it must not move by half a frame (8 ms), and memory must stay.
/// `SOAK_MINUTES=480 cargo test --release -p mae-engine --test processes soak -- --ignored --nocapture`
#[test]
#[ignore = "takes an hour"]
fn soak() {
    use mae_core::ipc::{SyncSettings, TcSource};
    use mae_core::show::{Show, Song};
    let minutes: u64 = std::env::var("SOAK_MINUTES")
        .ok()
        .and_then(|m| m.parse().ok())
        .unwrap_or(60);
    let dir = tempfile::tempdir().unwrap();
    let sync = SyncSettings {
        source: TcSource::Mtc,
        rtp_name: "Maestro Soak".into(),
        rtp_port: 0,
        ..SyncSettings::default()
    };
    std::fs::write(
        dir.path().join("sync.json"),
        serde_json::to_vec(&sync).unwrap(),
    )
    .unwrap();
    let e = engine_in(dir);
    let (mut w, _) = window(e.dir.path());
    let mut r = BufReader::new(w.try_clone().unwrap());
    // Three songs of 60 bars at 120 (two minutes), ten seconds apart.
    let song = |id: u64, tc: &str| Song {
        id,
        title: format!("Song {id}"),
        bars: 60,
        count_in: 1,
        tc_start: tc.parse().ok(),
        ..Song::default()
    };
    let show = Show {
        songs: vec![
            song(1, "01:00:00:00"),
            song(2, "01:02:10:00"),
            song(3, "01:04:20:00"),
        ],
        ..Show::default()
    };
    send(
        &mut w,
        &ToEngine::Load {
            show: Box::new(show),
            dir: PathBuf::from("/nowhere"),
        },
    );
    let s = status(&mut r, |s| s.tc.input.contains("port"));
    let Some(port) =
        s.tc.input
            .split("port ")
            .nth(1)
            .and_then(|p| p.split(')').next())
    else {
        return;
    };
    let mut c = sm_rtpmidi::SessionConfig::new("Soak");
    c.port = 0;
    let sender = sm_rtpmidi::Session::start(c).unwrap();
    sender
        .connect(format!("127.0.0.1:{port}").parse().unwrap())
        .unwrap();
    let t0 = std::time::Instant::now();
    while sender
        .peers()
        .iter()
        .all(|p| p.state != sm_rtpmidi::PeerState::Connected)
    {
        assert!(t0.elapsed() < Duration::from_secs(5), "no connection");
        std::thread::sleep(Duration::from_millis(20));
    }
    let rss = || -> u64 {
        let out = std::process::Command::new("ps")
            .args(["-o", "rss=", "-p", &std::process::id().to_string()])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse()
            .unwrap_or(0)
    };
    let end = std::time::Instant::now() + Duration::from_secs(minutes * 60);
    let done = std::sync::atomic::AtomicBool::new(false);
    let hour = 3600 * 25;
    std::thread::scope(|scope| {
        // Six and a half minutes from 00:59:59:00, again and again.
        scope.spawn(|| {
            while std::time::Instant::now() < end {
                mtc(&sender, hour - 25, 25 * 390);
            }
            done.store(true, std::sync::atomic::Ordering::Relaxed);
        });
        let (mut statuses, mut wrong, mut stumbles) = (0u64, 0u64, 0u64);
        let mut worst = 0f64;
        let mut last: Option<(u64, Vec<std::time::Instant>, std::time::Instant)> = None;
        // The longest time between two statuses.
        let (mut late, mut previous) = (0f64, None::<std::time::Instant>);
        let mut memory = Vec::new();
        let mut next_minute = std::time::Instant::now();
        while !done.load(std::sync::atomic::Ordering::Relaxed) {
            let s = status(&mut r, |_| true);
            let now = std::time::Instant::now();
            statuses += 1;
            // Locked inside a song: that song plays.
            if s.tc.state == "locked" {
                if let Some(id) = s.tc.song {
                    let at = s.playing.as_ref().map(|p| p.song);
                    if at != Some(id) {
                        wrong += 1;
                    }
                }
            }
            // As the window does: the song's start is the earliest of the
            // last 20 that the statuses imply (they arrive late, never early).
            if let Some(p) = &s.playing {
                let start = match p.secs >= 0.0 {
                    true => now - Duration::from_secs_f64(p.secs),
                    false => now + Duration::from_secs_f64(-p.secs),
                };
                match &mut last {
                    Some((song, starts, estimate)) if *song == p.song => {
                        starts.push(start);
                        if starts.len() > 20 {
                            starts.remove(0);
                        }
                        let new = *starts.iter().min().unwrap();
                        if starts.len() == 20 {
                            let moved = match new > *estimate {
                                true => (new - *estimate).as_secs_f64(),
                                false => (*estimate - new).as_secs_f64(),
                            };
                            worst = worst.max(moved);
                            if moved > 0.008 {
                                stumbles += 1;
                                println!(
                                    "stumble: song {} at {:.3} s, the start moved {:.1} ms, TC {} {}",
                                    p.song,
                                    p.secs,
                                    moved * 1000.0,
                                    s.tc.timecode,
                                    s.tc.state
                                );
                            }
                        }
                        *estimate = new;
                    }
                    _ => last = Some((p.song, vec![start], start)),
                }
            } else {
                last = None;
            }
            if let Some(t) = previous {
                late = late.max(now.duration_since(t).as_secs_f64());
            }
            previous = Some(now);
            if now >= next_minute {
                next_minute += Duration::from_secs(60);
                memory.push(rss());
                println!(
                    "{:>4} min  {} statuses (longest gap {:.0} ms)  memory {} kB  start moved at most {:.1} ms  wrong song {}  stumbles {}",
                    memory.len() - 1,
                    statuses,
                    late * 1000.0,
                    memory.last().unwrap(),
                    worst * 1000.0,
                    wrong,
                    stumbles
                );
            }
        }
        // A status or two at a song change may lag the timecode's song.
        let ratio = wrong as f64 / statuses.max(1) as f64;
        assert!(
            ratio < 0.001,
            "{wrong} of {statuses} statuses in the wrong song"
        );
        assert_eq!(stumbles, 0, "song time stumbled; worst {worst}");
        // After the first ten minutes memory stays (within 10 MB).
        if memory.len() > 12 {
            let settled = memory[10];
            let most = memory[10..].iter().copied().max().unwrap();
            println!("memory after 10 min {settled} kB, most {most} kB");
            assert!(
                most < settled + 10_000,
                "memory grows: {settled} -> {most} kB"
            );
        }
    });
    send(&mut w, &ToEngine::Quit);
    e.thread.join().unwrap();
}
