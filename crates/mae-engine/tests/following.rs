//! Following the timecode when things around it change: the source is
//! switched off, the engine was restarted, midnight, listening meanwhile.
#![allow(clippy::unwrap_used, clippy::panic)]

use mae_core::ipc::{RunInfo, Status, SyncSettings, TcSource, ToEngine, ToWindow, RUN_FILE};
use mae_core::show::{Show, Song, Stem};
use sm_timecode::{FrameRate, Timecode};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

type Reader = BufReader<TcpStream>;

struct Engine {
    dir: tempfile::TempDir,
    w: TcpStream,
    r: Reader,
    thread: std::thread::JoinHandle<bool>,
}

fn run(dir: &Path) -> std::thread::JoinHandle<bool> {
    let path = dir.to_path_buf();
    std::thread::spawn(move || {
        mae_engine::server::run(
            &path,
            false,
            |_| Ok(()),
            || Err(std::io::Error::other("no NDI here")),
        )
        .unwrap()
    })
}

fn send(s: &mut TcpStream, m: &ToEngine) {
    writeln!(s, "{}", serde_json::to_string(m).unwrap()).unwrap();
}

fn engine(source: TcSource, resume: Option<u64>) -> Engine {
    let dir = tempfile::tempdir().unwrap();
    let sync = SyncSettings {
        source,
        rtp_name: "Maestro Follow".into(),
        rtp_port: 0,
        ..SyncSettings::default()
    };
    std::fs::write(
        dir.path().join("sync.json"),
        serde_json::to_vec(&sync).unwrap(),
    )
    .unwrap();
    if let Some(song) = resume {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        std::fs::write(
            dir.path().join("resume.json"),
            format!(
                r#"{{"song":{song},"start_ms":{},"saved_ms":{}}}"#,
                now - 5000,
                now - 200
            ),
        )
        .unwrap();
    }
    let thread = run(dir.path());
    let t = Instant::now();
    let info: RunInfo = loop {
        if let Ok(text) = std::fs::read_to_string(dir.path().join(RUN_FILE)) {
            break serde_json::from_str(&text).unwrap();
        }
        assert!(t.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut w = TcpStream::connect(("127.0.0.1", info.port)).unwrap();
    w.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    send(&mut w, &ToEngine::Hello { key: info.key });
    let r = BufReader::new(w.try_clone().unwrap());
    Engine { dir, w, r, thread }
}

impl Engine {
    fn send(&mut self, m: ToEngine) {
        send(&mut self.w, &m);
    }

    /// The first status that is `ok`, within `secs`.
    fn wait(&mut self, what: &str, secs: u64, ok: impl Fn(&Status) -> bool) -> Status {
        let t = Instant::now();
        let mut line = String::new();
        while t.elapsed() < Duration::from_secs(secs) {
            line.clear();
            self.r.read_line(&mut line).unwrap();
            if let Ok(ToWindow::Status(s)) = serde_json::from_str(&line) {
                if ok(&s) {
                    return *s;
                }
            }
        }
        panic!("never happened: {what}");
    }

    fn load(&mut self, songs: Vec<Song>) {
        let show = Show {
            songs,
            ..Show::default()
        };
        let dir = self.dir.path().to_path_buf();
        self.send(ToEngine::Load {
            show: Box::new(show),
            dir,
        });
    }

    /// A connected sender of timecode; `None` without a network.
    fn sender(&mut self) -> Option<sm_rtpmidi::Session> {
        let s = self.wait("the input", 5, |s| {
            !s.tc.input.is_empty() || s.tc.error.is_some()
        });
        let port =
            s.tc.input
                .split("port ")
                .nth(1)?
                .split(')')
                .next()?
                .to_string();
        let mut c = sm_rtpmidi::SessionConfig::new("Follow Sender");
        c.port = 0;
        let sender = sm_rtpmidi::Session::start(c).unwrap();
        sender
            .connect(format!("127.0.0.1:{port}").parse().unwrap())
            .unwrap();
        let t = Instant::now();
        while sender
            .peers()
            .iter()
            .all(|p| p.state != sm_rtpmidi::PeerState::Connected)
        {
            assert!(t.elapsed() < Duration::from_secs(5), "no connection");
            std::thread::sleep(Duration::from_millis(20));
        }
        Some(sender)
    }

    fn quit(mut self) {
        self.send(ToEngine::Quit);
        self.thread.join().unwrap();
    }
}

fn song(id: u64, tc: &str) -> Song {
    Song {
        id,
        title: format!("Song {id}"),
        bars: 0,
        count_in: 0,
        tc_start: tc.parse().ok(),
        ..Song::default()
    }
}

/// Ends the sender also when a check fails.
struct Over<'a>(&'a AtomicBool);

impl Drop for Over<'_> {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

/// MIDI timecode at 25 fps from `from`, until `stop`.
fn mtc(sender: &sm_rtpmidi::Session, from: u64, stop: &AtomicBool) {
    let t0 = Instant::now();
    let day = FrameRate::F25.frames_per_day();
    let mut k = 0u64;
    while !stop.load(Relaxed) {
        let tc = Timecode::from_frame_number((from + k) % day, FrameRate::F25);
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
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            sender.send(&[0xF1, ((n as u8) << 4) | v]).unwrap();
        }
        k += 2;
    }
}

const HOUR: u64 = 3600 * 25;

#[test]
fn switching_the_timecode_off_stops_the_song() {
    let mut e = engine(TcSource::Mtc, None);
    e.load(vec![song(1, "01:00:00:00")]);
    let Some(sender) = e.sender() else { return };
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let _over = Over(&stop);
        scope.spawn(|| mtc(&sender, HOUR + 25, &stop));
        e.wait("the song runs", 5, |s| s.playing.is_some());
        stop.store(true, Relaxed);
    });
    // Nobody could stop it any more: the song has no end.
    e.send(ToEngine::Sync {
        settings: SyncSettings::default(),
    });
    e.wait("it stops", 5, |s| s.playing.is_none());
    e.quit();
}

#[test]
fn another_source_without_a_signal_stops_the_song_after_the_freewheel() {
    let mut e = engine(TcSource::Mtc, None);
    e.load(vec![song(1, "01:00:00:00")]);
    let Some(sender) = e.sender() else { return };
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let _over = Over(&stop);
        scope.spawn(|| mtc(&sender, HOUR + 25, &stop));
        e.wait("the song runs", 5, |s| s.playing.is_some());
        stop.store(true, Relaxed);
    });
    // Another rate starts the chase anew, and the timecode never comes back.
    let show = Show {
        rate: FrameRate::F30,
        songs: vec![song(1, "01:00:00:00")],
        ..Show::default()
    };
    e.send(ToEngine::Load {
        show: Box::new(show),
        dir: PathBuf::from("/nowhere"),
    });
    e.wait("it stops", 6, |s| s.playing.is_none());
    e.quit();
}

#[test]
fn after_a_crash_the_song_ends_if_the_timecode_stays_away() {
    let mut e = engine(TcSource::Mtc, Some(1));
    e.load(vec![song(1, "01:00:00:00")]);
    e.wait("it goes on", 5, |s| s.playing.is_some());
    e.wait("it stops", 6, |s| s.playing.is_none());
    e.quit();
}

#[test]
fn songs_are_followed_across_midnight() {
    let mut e = engine(TcSource::Mtc, None);
    e.load(vec![song(1, "23:59:00:00"), song(2, "00:00:01:00")]);
    let Some(sender) = e.sender() else { return };
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let _over = Over(&stop);
        scope.spawn(|| mtc(&sender, 24 * HOUR - 50, &stop));
        let s = e.wait("song 1", 5, |s| s.playing.is_some());
        assert_eq!(s.playing.unwrap().song, 1);
        let s = e.wait("song 2", 6, |s| {
            s.playing.as_ref().is_some_and(|p| p.song == 2)
        });
        let secs = s.playing.unwrap().secs;
        assert!((-0.1..0.5).contains(&secs), "{secs}");
        // Not the end of it: it goes on.
        std::thread::sleep(Duration::from_millis(500));
        e.wait("still there", 3, |s| {
            s.playing
                .as_ref()
                .is_some_and(|p| p.song == 2 && p.secs > 0.5)
        });
        stop.store(true, Relaxed);
    });
    e.quit();
}

/// The song before midnight is still running after it, wherever one starts.
#[test]
fn a_start_after_midnight_finds_the_song_from_before() {
    let mut e = engine(TcSource::Mtc, None);
    e.load(vec![song(1, "23:59:00:00")]);
    let Some(sender) = e.sender() else { return };
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let _over = Over(&stop);
        scope.spawn(|| mtc(&sender, 10 * 25, &stop));
        let s = e.wait("song 1", 5, |s| s.playing.is_some());
        let secs = s.playing.unwrap().secs;
        assert!((70.0..73.0).contains(&secs), "{secs}");
        stop.store(true, Relaxed);
    });
    e.quit();
}

/// A minute and a half of silence at 44.1 kHz: resampled when listened to.
fn long_wav(path: &Path) {
    let (rate, n) = (44_100u32, 44_100u32 * 90 * 4);
    let mut b = Vec::with_capacity(n as usize + 44);
    b.extend(b"RIFF");
    b.extend((36 + n).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(rate.to_le_bytes());
    b.extend((rate * 4).to_le_bytes());
    b.extend(4u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend(n.to_le_bytes());
    b.resize(n as usize + 44, 0);
    std::fs::write(path, b).unwrap();
}

fn listen(e: &mut Engine, from: f64) {
    long_wav(&e.dir.path().join("a.wav"));
    let mut s = song(1, "");
    s.stems.push(Stem {
        id: 1,
        file: "a.wav".into(),
        ..Stem::default()
    });
    e.load(vec![s, song(2, "")]);
    e.send(ToEngine::Preview {
        song: 1,
        from,
        click_db: 0.0,
        audio_db: 0.0,
    });
}

#[test]
fn listening_from_the_middle_does_not_hold_up_the_engine() {
    let mut e = engine(TcSource::Off, None);
    listen(&mut e, 80.0);
    e.send(ToEngine::Select { song: 2 });
    let t = Instant::now();
    e.wait("the other song", 20, |s| s.selected == Some(2));
    assert!(
        t.elapsed() < Duration::from_millis(700),
        "{:?}",
        t.elapsed()
    );
    let s = e.wait("the preview", 30, |s| {
        s.preview.is_some_and(|p| p.secs > 80.2)
    });
    assert_eq!(s.preview.unwrap().song, 1);
    e.send(ToEngine::PreviewStop);
    e.wait("the end of it", 5, |s| s.preview.is_none());
    e.quit();
}

#[test]
fn closing_the_show_ends_listening_to_it() {
    let mut e = engine(TcSource::Off, None);
    listen(&mut e, 0.0);
    e.wait("the preview", 10, |s| {
        s.preview.is_some_and(|p| p.secs > 0.1)
    });
    // What the window sends when a show is closed.
    e.load(Vec::new());
    e.wait("silence", 3, |s| s.preview.is_none());
    e.quit();
}

/// Settings changed while the engine is starting (again) arrive later.
#[test]
fn settings_wait_for_the_engine() {
    let dir = tempfile::tempdir().unwrap();
    // A program that ends at once stands in for the engine.
    let link = mae_engine::link::Link::start(
        dir.path().to_path_buf(),
        PathBuf::from("/usr/bin/true"),
        || {},
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    link.send(ToEngine::Sync {
        settings: SyncSettings {
            source: TcSource::Mtc,
            rtp_name: "First".into(),
            rtp_port: 0,
            ..SyncSettings::default()
        },
    });
    link.send(ToEngine::Sync {
        settings: SyncSettings {
            source: TcSource::Mtc,
            rtp_name: "Changed Early".into(),
            rtp_port: 0,
            ..SyncSettings::default()
        },
    });
    let engine = run(dir.path());
    let t = Instant::now();
    while link.status().sync.rtp_name != "Changed Early" {
        assert!(t.elapsed() < Duration::from_secs(8), "it never arrived");
        std::thread::sleep(Duration::from_millis(50));
    }
    link.quit();
    engine.join().unwrap();
}
