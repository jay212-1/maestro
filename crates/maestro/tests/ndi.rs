//! The NDI process as it really runs: started by the engine, all sizes,
//! killed while a song plays: the song's time goes on, NDI comes back.
//! Without the NDI runtime (`MAESTRO_NDI_FAKE`): the pictures are drawn, not sent.
#![allow(clippy::unwrap_used, clippy::panic)]
#![cfg(unix)]

use mae_core::ipc::{
    NdiSettings, RunInfo, Status, ToEngine, ToWindow, NDI_RATES, NDI_SIZES, RUN_FILE,
};
use mae_core::show::{Show, Song};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn send(s: &mut TcpStream, m: &ToEngine) {
    writeln!(s, "{}", serde_json::to_string(m).unwrap()).unwrap();
}

fn next(r: &mut impl BufRead) -> Status {
    loop {
        let mut line = String::new();
        r.read_line(&mut line).unwrap();
        if let Ok(ToWindow::Status(s)) = serde_json::from_str(&line) {
            return *s;
        }
    }
}

fn wait(r: &mut impl BufRead, secs: u64, what: &str, ok: impl Fn(&Status) -> bool) -> Status {
    let end = Instant::now() + Duration::from_secs(secs);
    let mut last = None;
    while Instant::now() < end {
        let s = next(r);
        if ok(&s) {
            return s;
        }
        last = Some(s.ndi);
    }
    panic!("never happened: {what}; NDI: {last:?}");
}

struct Running {
    dir: tempfile::TempDir,
    engine: std::thread::JoinHandle<bool>,
    started: mpsc::Receiver<u32>,
    w: TcpStream,
    r: BufReader<TcpStream>,
}

/// An engine that runs the real NDI process; `fake`: without the NDI runtime;
/// `playing`: song 1 is playing (as after a crash of the engine).
fn start(fake: bool, playing: bool) -> Running {
    let dir = tempfile::tempdir().unwrap();
    if playing {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        let resume = format!(r#"{{"song":1,"start_ms":{},"saved_ms":{}}}"#, now, now);
        std::fs::write(dir.path().join("resume.json"), resume).unwrap();
    }
    let path = dir.path().to_path_buf();
    let (pids, started) = mpsc::channel::<u32>();
    let engine = std::thread::spawn(move || {
        let config = path.clone();
        mae_engine::server::run(
            &path,
            false,
            |_| Ok(()),
            move || {
                let mut c = std::process::Command::new(env!("CARGO_BIN_EXE_maestro"));
                c.arg(maestro::ndi::NDI_ARG)
                    .env("MAESTRO_CONFIG_DIR", &config);
                if fake {
                    c.env(maestro::ndi::FAKE_ENV, "1");
                }
                let c = c.spawn()?;
                let _ = pids.send(c.id());
                Ok(c)
            },
        )
        .unwrap()
    });
    for _ in 0..100 {
        if dir.path().join(RUN_FILE).exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let info: RunInfo =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join(RUN_FILE)).unwrap()).unwrap();
    let mut w = TcpStream::connect(("127.0.0.1", info.port)).unwrap();
    w.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    send(&mut w, &ToEngine::Hello { key: info.key });
    let r = BufReader::new(w.try_clone().unwrap());
    Running {
        dir,
        engine,
        started,
        w,
        r,
    }
}

#[test]
fn ndi_crashes_do_not_touch_the_song() {
    let Running {
        dir,
        engine,
        started,
        mut w,
        mut r,
    } = start(true, true);
    let song = Song {
        id: 1,
        title: "Long".into(),
        bars: 400,
        count_in: 0,
        ..Song::default()
    };
    let show = Show {
        songs: vec![song],
        ..Show::default()
    };
    send(
        &mut w,
        &ToEngine::Load {
            show: Box::new(show),
            dir: PathBuf::from("/nowhere"),
        },
    );
    let mut ndi = NdiSettings {
        on: true,
        fps: 30,
        ..NdiSettings::default()
    };

    // Every size, and one typed in.
    for (width, height) in NDI_SIZES.into_iter().chain([(1000, 562)]) {
        (ndi.width, ndi.height) = (width, height);
        send(
            &mut w,
            &ToEngine::Ndi {
                settings: ndi.clone(),
            },
        );
        let s = wait(&mut r, 20, &format!("{width}×{height}"), |s| {
            s.ndi.running && s.ndi.report.size == [width, height] && s.ndi.report.fps > 20.0
        });
        assert!(s.ndi.report.error.is_empty(), "{}", s.ndi.report.error);
        eprintln!(
            "{width}×{height}: {:.1} fps, longest {:.1} ms",
            s.ndi.report.fps, s.ndi.report.longest_ms
        );
    }
    let first = started.try_iter().collect::<Vec<_>>();
    assert_eq!(first.len(), 1, "one process for all sizes");

    // A song plays; NDI is killed twice. The song's time keeps up with the wall clock.
    wait(&mut r, 5, "playing", |s| {
        s.playing.as_ref().is_some_and(|p| p.secs > 0.5)
    });
    let mut killed = 0;
    let mut pid = first[0];
    let t0 = Instant::now();
    let mut last: Option<(Instant, f64)> = None;
    let mut worst = 0f64;
    while t0.elapsed() < Duration::from_secs(14) {
        let s = next(&mut r);
        let now = Instant::now();
        let secs = s.playing.as_ref().unwrap().secs;
        if let Some((t, v)) = last {
            let off = (secs - v) - now.duration_since(t).as_secs_f64();
            worst = worst.max(off.abs());
        }
        last = Some((now, secs));
        if let Ok(p) = started.try_recv() {
            pid = p;
        }
        let due = [2, 8]
            .get(killed)
            .is_some_and(|s| t0.elapsed() > Duration::from_secs(*s));
        if due && pid != 0 {
            std::process::Command::new("kill")
                .args(["-9", &pid.to_string()])
                .status()
                .unwrap();
            killed += 1;
            pid = 0;
        }
    }
    assert!(pid != 0 && killed == 2, "NDI started again");
    eprintln!(
        "song: worst step against the wall clock {:.1} ms",
        worst * 1000.0
    );
    assert!(worst < 0.05, "the song's time stumbled: {worst}");
    let s = wait(&mut r, 10, "NDI back", |s| {
        s.ndi.running && s.ndi.report.fps > 20.0
    });
    assert_eq!(s.ndi.restarts, 2);
    assert!(s.playing.is_some());

    // Off: the process ends.
    ndi.on = false;
    send(
        &mut w,
        &ToEngine::Ndi {
            settings: ndi.clone(),
        },
    );
    wait(&mut r, 5, "NDI off", |s| !s.ndi.running);
    std::thread::sleep(Duration::from_millis(300));
    let alive = std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .status()
        .unwrap()
        .success();
    assert!(!alive, "the NDI process ended");
    // The setting stays for the next start.
    let saved: NdiSettings =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("ndi.json")).unwrap())
            .unwrap();
    assert_eq!((saved.width, saved.on), (1000, false));
    send(&mut w, &ToEngine::Quit);
    assert!(engine.join().unwrap());
}

/// A minimal NDI receiver (the runtime's own functions), for the real test.
#[allow(unsafe_code)]
mod receiver {
    use std::ffi::{c_char, c_void, CStr};

    #[repr(C)]
    struct FindCreate {
        show_local_sources: bool,
        groups: *const c_char,
        extra_ips: *const c_char,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Source {
        name: *const c_char,
        url: *const c_char,
    }
    #[repr(C)]
    struct RecvCreate {
        source: Source,
        color_format: i32,
        bandwidth: i32,
        allow_video_fields: bool,
        name: *const c_char,
    }
    #[repr(C)]
    pub struct Video {
        pub xres: i32,
        pub yres: i32,
        fourcc: u32,
        rate_n: i32,
        rate_d: i32,
        aspect: f32,
        format: i32,
        timecode: i64,
        data: *const u8,
        stride: i32,
        metadata: *const c_char,
        timestamp: i64,
    }
    type H = *mut c_void;

    pub struct Receiver {
        lib: libloading::Library,
        find: H,
        recv: H,
    }

    impl Receiver {
        pub fn new() -> Receiver {
            let dir =
                std::env::var("NDI_RUNTIME_DIR_V6").unwrap_or_else(|_| "/usr/local/lib".into());
            let lib = unsafe { libloading::Library::new(format!("{dir}/libndi.dylib")) }.unwrap();
            unsafe {
                let init: libloading::Symbol<unsafe extern "C" fn() -> bool> =
                    lib.get(b"NDIlib_initialize\0").unwrap();
                assert!(init());
                let create: libloading::Symbol<unsafe extern "C" fn(*const FindCreate) -> H> =
                    lib.get(b"NDIlib_find_create_v2\0").unwrap();
                let f = FindCreate {
                    show_local_sources: true,
                    groups: std::ptr::null(),
                    extra_ips: std::ptr::null(),
                };
                let find = create(&f);
                assert!(!find.is_null());
                Receiver {
                    lib,
                    find,
                    recv: std::ptr::null_mut(),
                }
            }
        }

        /// Connects to the source whose name contains `name`.
        pub fn connect(&mut self, name: &str) {
            unsafe {
                let wait: libloading::Symbol<unsafe extern "C" fn(H, u32) -> bool> =
                    self.lib.get(b"NDIlib_find_wait_for_sources\0").unwrap();
                let current: libloading::Symbol<
                    unsafe extern "C" fn(H, *mut u32) -> *const Source,
                > = self.lib.get(b"NDIlib_find_get_current_sources\0").unwrap();
                let create: libloading::Symbol<unsafe extern "C" fn(*const RecvCreate) -> H> =
                    self.lib.get(b"NDIlib_recv_create_v3\0").unwrap();
                for _ in 0..30 {
                    wait(self.find, 1000);
                    let mut n = 0;
                    let list = current(self.find, &mut n);
                    for i in 0..n as usize {
                        let s = *list.add(i);
                        let found = CStr::from_ptr(s.name).to_string_lossy().into_owned();
                        if found.contains(name) {
                            let c = RecvCreate {
                                source: s,
                                color_format: 2, // RGBX / RGBA
                                bandwidth: 100,  // highest
                                allow_video_fields: false,
                                name: std::ptr::null(),
                            };
                            self.recv = create(&c);
                            assert!(!self.recv.is_null());
                            return;
                        }
                    }
                }
                panic!("NDI source {name} not found");
            }
        }

        /// The next picture's size and how much of it is lit (0..1).
        pub fn picture(&mut self) -> Option<(i32, i32, f64)> {
            unsafe {
                let capture: libloading::Symbol<
                    unsafe extern "C" fn(H, *mut Video, *mut c_void, *mut c_void, u32) -> i32,
                > = self.lib.get(b"NDIlib_recv_capture_v3\0").unwrap();
                let free: libloading::Symbol<unsafe extern "C" fn(H, *const Video)> =
                    self.lib.get(b"NDIlib_recv_free_video_v2\0").unwrap();
                let mut v: Video = std::mem::zeroed();
                if capture(
                    self.recv,
                    &mut v,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    1000,
                ) != 1
                {
                    return None;
                }
                let (w, h, stride) = (v.xres as usize, v.yres as usize, v.stride as usize);
                let mut lit = 0usize;
                for y in (0..h).step_by(4) {
                    let row = std::slice::from_raw_parts(v.data.add(y * stride), w * 4);
                    lit += row.chunks_exact(16).filter(|p| p[0] > 128).count();
                }
                let share = lit as f64 / ((w / 4) * (h / 4)).max(1) as f64;
                free(self.recv, &v);
                Some((v.xres, v.yres, share))
            }
        }
    }

    impl Drop for Receiver {
        fn drop(&mut self) {
            unsafe {
                if !self.recv.is_null() {
                    let d: libloading::Symbol<unsafe extern "C" fn(H)> =
                        self.lib.get(b"NDIlib_recv_destroy\0").unwrap();
                    d(self.recv);
                }
                let d: libloading::Symbol<unsafe extern "C" fn(H)> =
                    self.lib.get(b"NDIlib_find_destroy\0").unwrap();
                d(self.find);
            }
        }
    }
}

/// With the real NDI runtime: every size goes out and arrives at a receiver.
/// `cargo test -p maestro --test ndi -- --ignored`
#[test]
#[ignore = "needs the NDI runtime and the network"]
fn every_size_arrives_over_ndi() {
    let Running {
        dir,
        engine,
        mut w,
        mut r,
        ..
    } = start(false, false);
    eprintln!("config: {}", dir.keep().display());
    let text = Song {
        id: 1,
        title: "Text".into(),
        kind: mae_core::show::Kind::Text,
        text: "Hello NDI".into(),
        ..Song::default()
    };
    let show = Show {
        songs: vec![text],
        ..Show::default()
    };
    send(
        &mut w,
        &ToEngine::Load {
            show: Box::new(show),
            dir: PathBuf::from("/nowhere"),
        },
    );
    send(&mut w, &ToEngine::Select { song: 1 });
    let name = format!("Maestro test {}", std::process::id());
    let mut ndi = NdiSettings {
        on: true,
        name: name.clone(),
        fps: 60,
        width: 640,
        height: 480,
        ..NdiSettings::default()
    };
    send(
        &mut w,
        &ToEngine::Ndi {
            settings: ndi.clone(),
        },
    );
    let s = wait(&mut r, 20, "NDI running", |s| {
        s.ndi.running || !s.ndi.report.error.is_empty()
    });
    assert!(s.ndi.report.error.is_empty(), "{}", s.ndi.report.error);
    let mut rx = receiver::Receiver::new();
    rx.connect(&name);
    for (width, height) in NDI_SIZES.into_iter().chain([(1000, 562)]) {
        {
            let fps = 60;
            (ndi.width, ndi.height, ndi.fps) = (width, height, fps);
            send(
                &mut w,
                &ToEngine::Ndi {
                    settings: ndi.clone(),
                },
            );
            let end = Instant::now() + Duration::from_secs(10);
            let mut got = None;
            while Instant::now() < end {
                if let Some(p) = rx
                    .picture()
                    .filter(|p| (p.0, p.1) == (width as i32, height as i32))
                {
                    got = Some(p);
                    break;
                }
            }
            let (_, _, lit) = got.unwrap_or_else(|| panic!("{width}×{height} never arrived"));
            assert!(lit > 0.01, "{width}×{height}: the text is missing ({lit})");
            let s = wait(&mut r, 5, "report", |s| {
                s.ndi.report.size == [width, height] && s.ndi.report.fps > 0.0
            });
            eprintln!(
                "{width}×{height} @ {fps}: arrived, {:.0} % lit; sent {:.1} fps, longest draw {:.1} ms, receivers {:?}",
                lit * 100.0,
                s.ndi.report.fps,
                s.ndi.report.longest_ms,
                s.ndi.report.receivers
            );
        }
    }
    // Every rate at 1920×1080: sent and received about as often.
    for fps in NDI_RATES {
        (ndi.width, ndi.height, ndi.fps) = (1920, 1080, fps);
        send(
            &mut w,
            &ToEngine::Ndi {
                settings: ndi.clone(),
            },
        );
        // Taken all the time: the receiver queues what is not taken.
        let settle = Instant::now();
        while settle.elapsed() < Duration::from_secs(2) {
            rx.picture();
        }
        let t = Instant::now();
        let mut n = 0;
        while t.elapsed() < Duration::from_secs(3) {
            if rx.picture().is_some_and(|p| (p.0, p.1) == (1920, 1080)) {
                n += 1;
            }
        }
        let got = f64::from(n) / t.elapsed().as_secs_f64();
        let s = wait(&mut r, 3, "report", |s| {
            (s.ndi.report.fps - f64::from(fps)).abs() < f64::from(fps) * 0.1
        });
        eprintln!(
            "1920×1080 @ {fps}: sent {:.1} fps, received {got:.1} fps, longest draw {:.1} ms",
            s.ndi.report.fps, s.ndi.report.longest_ms
        );
        assert!(
            (got - f64::from(fps)).abs() < f64::from(fps) * 0.1,
            "{fps}: {got}"
        );
    }
    drop(rx);
    send(&mut w, &ToEngine::Quit);
    assert!(engine.join().unwrap());
}

/// How the runtime counts receivers: a fixed source, a receiver that connects,
/// takes pictures for a while and goes again. Prints what it sees.
/// `cargo test --release -p maestro --test ndi -- --ignored receivers --nocapture`
#[test]
#[ignore = "needs the NDI runtime and the network"]
fn receivers_are_counted() {
    let name = format!("Maestro count {}", std::process::id());
    let px = vec![200u8; 640 * 360 * 4];
    let source = name.clone();
    let (stop_tx, stop) = mpsc::channel::<()>();
    let (counts_tx, counts) = mpsc::channel::<(f64, Option<u32>)>();
    let t0 = Instant::now();
    let sender = std::thread::spawn(move || {
        let s = maestro::ndi::out::Sender::start(&source, (640, 360), 25).unwrap();
        let mut last = Instant::now();
        while stop.try_recv().is_err() {
            s.send(&px);
            if last.elapsed() > Duration::from_millis(100) {
                last = Instant::now();
                let _ = counts_tx.send((t0.elapsed().as_secs_f64(), s.receivers()));
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    });
    std::thread::sleep(Duration::from_secs(2));
    let before: Vec<_> = counts.try_iter().collect();
    let mut rx = receiver::Receiver::new();
    let connected = t0.elapsed().as_secs_f64();
    rx.connect(&name);
    let mut got = 0;
    let end = Instant::now() + Duration::from_secs(6);
    while Instant::now() < end {
        if rx.picture().is_some() {
            got += 1;
        }
    }
    let during: Vec<_> = counts.try_iter().collect();
    drop(rx);
    let gone = t0.elapsed().as_secs_f64();
    std::thread::sleep(Duration::from_secs(3));
    let after: Vec<_> = counts.try_iter().collect();
    let _ = stop_tx.send(());
    sender.join().unwrap();
    let show = |v: &[(f64, Option<u32>)]| {
        v.iter()
            .map(|(t, c)| format!("{t:.1}s:{c:?}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    eprintln!("before: {}", show(&before));
    eprintln!("receiver from {connected:.1}s, {got} pictures");
    eprintln!("during: {}", show(&during));
    eprintln!("gone at {gone:.1}s");
    eprintln!("after: {}", show(&after));
    let first = during.iter().find(|(_, c)| *c == Some(1)).map(|(t, _)| *t);
    let zeros_after_first = first.map_or(0, |f| {
        during
            .iter()
            .filter(|(t, c)| *t > f && *c == Some(0))
            .count()
    });
    eprintln!("first counted at {first:?}, zeros after that while receiving: {zeros_after_first}");
}
