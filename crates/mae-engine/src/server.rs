//! The engine process: one per user, reached by the window over loopback.

use mae_core::ipc::{RunInfo, ToEngine, ToWindow, RUN_FILE};
use std::ffi::OsString;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// A status goes out this often.
pub const STATUS_EVERY: Duration = Duration::from_millis(500);
/// An engine no window ever connected to ends after this time.
const ORPHAN: Duration = Duration::from_secs(30);
/// A vanished window is started again at most this often ...
const MAX_RESTARTS: usize = 3;
/// ... within this time.
const RESTART_WINDOW: Duration = Duration::from_secs(60);
/// The longest message accepted.
const MAX_LINE: u64 = 64 * 1024;

#[derive(Default)]
struct Shared {
    quit: AtomicBool,
    /// A window is connected.
    window: AtomicBool,
    /// A window was connected at some time.
    seen: AtomicBool,
    /// Arguments that open what the window had open.
    reopen: Mutex<Vec<OsString>>,
}

/// Ends when the window quits Maestro. `Ok(false)`: another engine is running.
/// `restart_window` starts the window with the arguments given.
pub fn run(
    config: &Path,
    mut restart_window: impl FnMut(&[OsString]) -> std::io::Result<()>,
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

    let shared = Arc::new(Shared::default());
    let started = Instant::now();
    let mut restarts: Vec<Instant> = Vec::new();
    let mut gone: Option<Instant> = None;
    let mut gave_up = false;
    while !shared.quit.load(SeqCst) {
        // Any error (none waiting, a client that left again) is tried again.
        if let Ok((stream, _)) = listener.accept() {
            let (shared, key) = (shared.clone(), key.clone());
            let _ = std::thread::Builder::new()
                .name("mae-client".into())
                .spawn(move || client(stream, &key, &shared, started));
        } else {
            std::thread::sleep(Duration::from_millis(50));
        }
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

fn receive(r: &mut impl BufRead) -> Option<ToEngine> {
    let mut line = String::new();
    r.by_ref().take(MAX_LINE).read_line(&mut line).ok()?;
    serde_json::from_str(&line).ok()
}

fn client(stream: TcpStream, key: &str, shared: &Arc<Shared>, started: Instant) {
    // Accepted sockets inherit non-blocking on some systems.
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let Ok(read) = stream.try_clone() else { return };
    let mut read = BufReader::new(read);
    match receive(&mut read) {
        Some(ToEngine::Hello { key: k }) if k == key => {}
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
        let over = over.clone();
        let _ = std::thread::Builder::new()
            .name("mae-status".into())
            .spawn(move || {
                while !over.load(SeqCst) {
                    let uptime_ms = started.elapsed().as_millis() as u64;
                    if send(&out, &ToWindow::Status { uptime_ms }).is_err() {
                        let _ = out.shutdown(std::net::Shutdown::Both);
                        break;
                    }
                    std::thread::sleep(STATUS_EVERY);
                }
            });
    }
    while let Some(m) = receive(&mut read) {
        match m {
            ToEngine::Hello { .. } => {}
            ToEngine::Open { path, show_mode } => {
                *lock_ok(&shared.reopen) = reopen_args(path, show_mode);
            }
            ToEngine::Quit => {
                shared.quit.store(true, SeqCst);
                break;
            }
        }
    }
    over.store(true, SeqCst);
    let _ = stream.shutdown(std::net::Shutdown::Both);
    shared.window.store(false, SeqCst);
    tracing::info!("window disconnected");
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
