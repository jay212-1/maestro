//! The engine process: one per user, reached by the window over loopback.

use crate::player::Player;
use mae_core::ipc::{Device, RunInfo, Status, ToEngine, ToWindow, RUN_FILE};
use mae_core::Show;
use std::ffi::OsString;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// A status goes out this often.
pub const STATUS_EVERY: Duration = Duration::from_millis(50);
/// An engine no window ever connected to ends after this time.
const ORPHAN: Duration = Duration::from_secs(30);
/// A vanished window is started again at most this often ...
const MAX_RESTARTS: usize = 3;
/// ... within this time.
const RESTART_WINDOW: Duration = Duration::from_secs(60);
/// The longest message accepted (a whole show).
const MAX_LINE: u64 = 16 * 1024 * 1024;
/// The same before the key was checked.
const MAX_HELLO: u64 = 1024;
/// The list of devices is made anew this often, while nothing plays.
const DEVICES_EVERY: Duration = Duration::from_secs(3);

struct Shared {
    player: Mutex<mpsc::Sender<ToEngine>>,
    status: Arc<Mutex<Status>>,
    quit: AtomicBool,
    /// A window is connected.
    window: AtomicBool,
    /// A window was connected at some time.
    seen: AtomicBool,
    /// Arguments that open what the window had open.
    reopen: Mutex<Vec<OsString>>,
    /// The show the window sent last, counted (for the NDI process).
    show: Mutex<(u64, Option<Show>)>,
    /// The NDI process is connected.
    ndi: AtomicBool,
    ndi_reported: Arc<Mutex<Option<Instant>>>,
    config: PathBuf,
}

/// Ends when the window quits Maestro. `Ok(false)`: another engine is running.
/// `audio`: false in tests. `restart_window` starts the window with the arguments given,
/// `start_ndi` the NDI process (while NDI is on).
pub fn run(
    config: &Path,
    audio: bool,
    mut restart_window: impl FnMut(&[OsString]) -> std::io::Result<()>,
    mut start_ndi: impl FnMut() -> std::io::Result<std::process::Child>,
) -> std::io::Result<bool> {
    std::fs::create_dir_all(config)?;
    // Held until this process ends, however it ends.
    let lock = File::create(config.join("engine.lock"))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Ok(false),
        Err(TryLockError::Error(e)) => return Err(e),
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let mut key = [0u8; 16];
    getrandom::fill(&mut key).map_err(|e| std::io::Error::other(e.to_string()))?;
    let key: String = key.iter().map(|b| format!("{b:02x}")).collect();
    let run_file = config.join(RUN_FILE);
    write_run_file(
        &run_file,
        &RunInfo {
            port: listener.local_addr()?.port(),
            key: key.clone(),
        },
    )?;
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "engine started");

    let status = Arc::new(Mutex::new(Status::default()));
    lock_ok(&status).ndi.settings = crate::ndi::load(config);
    let mut watch = crate::ndi::Watch::new();
    let devices = Arc::new(Mutex::new(Vec::<Device>::new()));
    let (tx, commands) = mpsc::channel();
    let net = match audio {
        true => mae_net::Net::start(mae_net::PORT)
            .map_err(|e| tracing::error!("phones: {e}"))
            .ok(),
        false => None,
    };
    if let Some(n) = &net {
        n.set_commands(tx.clone());
    }
    let player = Player::new(config, audio, net.clone(), status.clone(), devices.clone());
    let player = std::thread::Builder::new()
        .name("mae-player".into())
        .spawn(move || player.run(&commands))?;
    if audio {
        mae_audio::keep_awake();
        let status = status.clone();
        std::thread::Builder::new()
            .name("mae-devices".into())
            .spawn(move || {
                let mut all = mae_audio::output::Devices::default();
                loop {
                    let urls = net.as_ref().map(|n| n.urls()).unwrap_or_default();
                    lock_ok(&status).phones.urls = urls;
                    let playing = {
                        let s = lock_ok(&status);
                        s.playing.is_some() && !s.audio.device.is_empty()
                    };
                    if !playing {
                        let found = all.list();
                        *lock_ok(&devices) = found;
                    }
                    std::thread::sleep(DEVICES_EVERY);
                }
            })?;
    }
    let shared = Arc::new(Shared {
        player: Mutex::new(tx),
        status,
        quit: AtomicBool::new(false),
        window: AtomicBool::new(false),
        seen: AtomicBool::new(false),
        reopen: Mutex::new(Vec::new()),
        show: Mutex::new((0, None)),
        ndi: AtomicBool::new(false),
        ndi_reported: watch.reported.clone(),
        config: config.to_path_buf(),
    });
    let started = Instant::now();
    let mut restarts: Vec<Instant> = Vec::new();
    let mut gone: Option<Instant> = None;
    let mut gave_up = false;
    while !shared.quit.load(SeqCst) {
        if player.is_finished() {
            // It panicked. The window starts a new engine, which goes on.
            return Err(std::io::Error::other("the player ended"));
        }
        // Any error (none waiting, a client that left again) is tried again.
        if let Ok((stream, _)) = listener.accept() {
            let (shared, key) = (shared.clone(), key.clone());
            let _ = std::thread::Builder::new()
                .name("mae-client".into())
                .spawn(move || client(stream, &key, &shared));
        } else {
            std::thread::sleep(Duration::from_millis(50));
        }
        watch.tick(&shared.status, &mut start_ndi);
        if shared.window.load(SeqCst) {
            (gone, gave_up) = (None, false);
        } else if !shared.seen.load(SeqCst) {
            if started.elapsed() > ORPHAN {
                tracing::warn!("no window connected");
                break;
            }
        } else if !gave_up {
            // A moment's grace: it may be reconnecting, or starting up.
            let grace = if restarts.is_empty() { 2 } else { 10 };
            if gone.get_or_insert_with(Instant::now).elapsed() < Duration::from_secs(grace) {
                continue;
            }
            restarts.retain(|t| t.elapsed() < RESTART_WINDOW);
            if restarts.len() >= MAX_RESTARTS {
                tracing::error!("the window keeps crashing; it is not started again");
                gave_up = true;
                continue;
            }
            let args = lock_ok(&shared.reopen).clone();
            tracing::warn!("the window is gone; starting it again");
            if let Err(e) = restart_window(&args) {
                tracing::error!("could not start the window: {e}");
            }
            restarts.push(Instant::now());
            gone = Some(Instant::now());
        }
    }
    watch.end();
    let _ = lock_ok(&shared.player).send(ToEngine::Quit);
    let _ = player.join();
    let _ = std::fs::remove_file(run_file);
    tracing::info!("engine ended");
    Ok(true)
}

fn write_run_file(path: &Path, info: &RunInfo) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut o = OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(&tmp)?.write_all(&serde_json::to_vec(info)?)?;
    std::fs::rename(tmp, path)
}

fn lock_ok<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn send(mut s: &TcpStream, m: &ToWindow) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(m)?;
    line.push(b'\n');
    s.write_all(&line)
}

fn receive(r: &mut impl BufRead, most: u64) -> Option<ToEngine> {
    let mut line = String::new();
    r.by_ref().take(most).read_line(&mut line).ok()?;
    serde_json::from_str(&line).ok()
}

fn client(stream: TcpStream, key: &str, shared: &Arc<Shared>) {
    // Accepted sockets inherit non-blocking on some systems.
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let Ok(read) = stream.try_clone() else { return };
    let mut read = BufReader::new(read);
    match receive(&mut read, MAX_HELLO) {
        Some(ToEngine::Hello { key: k }) if k == key => {}
        Some(ToEngine::NdiHello { key: k }) if k == key => {
            ndi_client(&stream, read, shared);
            return;
        }
        _ => return,
    }
    if shared.window.swap(true, SeqCst) {
        let _ = send(&stream, &ToWindow::Busy);
        return;
    }
    shared.seen.store(true, SeqCst);
    tracing::info!("window connected");
    let _ = stream.set_read_timeout(None);
    let _ = send(
        &stream,
        &ToWindow::Welcome {
            version: env!("CARGO_PKG_VERSION").into(),
            pid: std::process::id(),
        },
    );
    let over = Arc::new(AtomicBool::new(false));
    if let Ok(out) = stream.try_clone() {
        let (over, status) = (over.clone(), shared.status.clone());
        let _ = std::thread::Builder::new()
            .name("mae-status".into())
            .spawn(move || {
                while !over.load(SeqCst) {
                    let now = lock_ok(&status).clone();
                    if send(&out, &ToWindow::Status(Box::new(now))).is_err() {
                        let _ = out.shutdown(std::net::Shutdown::Both);
                        break;
                    }
                    std::thread::sleep(STATUS_EVERY);
                }
            });
    }
    while let Some(m) = receive(&mut read, MAX_LINE) {
        match m {
            ToEngine::Hello { .. } => {}
            ToEngine::Open { path, show_mode } => {
                *lock_ok(&shared.reopen) = reopen_args(path, show_mode);
            }
            ToEngine::Quit => {
                shared.quit.store(true, SeqCst);
                break;
            }
            ToEngine::Ndi { settings } => {
                let settings = settings.checked();
                crate::ndi::save(&shared.config, &settings);
                lock_ok(&shared.status).ndi.settings = settings;
            }
            ToEngine::NdiHello { .. } | ToEngine::NdiReport { .. } => {}
            ToEngine::Load { show, dir } => {
                {
                    let mut s = lock_ok(&shared.show);
                    s.0 += 1;
                    s.1 = Some((*show).clone());
                }
                let _ = lock_ok(&shared.player).send(ToEngine::Load { show, dir });
            }
            m => {
                let _ = lock_ok(&shared.player).send(m);
            }
        }
    }
    over.store(true, SeqCst);
    let _ = stream.shutdown(std::net::Shutdown::Both);
    shared.window.store(false, SeqCst);
    tracing::info!("window disconnected");
}

/// The NDI process: it gets the show and the status, and reports.
fn ndi_client(stream: &TcpStream, mut read: BufReader<TcpStream>, shared: &Arc<Shared>) {
    if shared.ndi.swap(true, SeqCst) {
        return;
    }
    tracing::info!("NDI process connected");
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let over = Arc::new(AtomicBool::new(false));
    if let Ok(out) = stream.try_clone() {
        let (over, shared) = (over.clone(), shared.clone());
        let _ = std::thread::Builder::new()
            .name("mae-ndi-status".into())
            .spawn(move || {
                let mut sent = 0;
                while !over.load(SeqCst) {
                    let show = {
                        let s = lock_ok(&shared.show);
                        (s.0 != sent).then(|| (s.0, s.1.clone()))
                    };
                    if let Some((n, Some(show))) = show {
                        sent = n;
                        let m = ToWindow::Show {
                            show: Box::new(show),
                        };
                        if send(&out, &m).is_err() {
                            break;
                        }
                    }
                    let now = lock_ok(&shared.status).clone();
                    if send(&out, &ToWindow::Status(Box::new(now))).is_err() {
                        break;
                    }
                    std::thread::sleep(STATUS_EVERY);
                }
                let _ = out.shutdown(std::net::Shutdown::Both);
            });
    }
    while let Some(m) = receive(&mut read, MAX_HELLO * 4) {
        if let ToEngine::NdiReport { report } = m {
            *lock_ok(&shared.ndi_reported) = Some(Instant::now());
            lock_ok(&shared.status).ndi.report = report;
        }
    }
    over.store(true, SeqCst);
    let _ = stream.shutdown(std::net::Shutdown::Both);
    shared.ndi.store(false, SeqCst);
    tracing::info!("NDI process disconnected");
}

fn reopen_args(path: Option<PathBuf>, show_mode: bool) -> Vec<OsString> {
    let mut args = Vec::new();
    if let Some(p) = path {
        if show_mode {
            args.push(crate::SHOW_ARG.into());
        }
        args.push(p.into());
    }
    args
}
