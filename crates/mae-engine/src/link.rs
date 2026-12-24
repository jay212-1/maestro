//! The window's side: keeps the engine running and the connection to it.

use crate::{spawn_detached, ENGINE_ARG};
use mae_core::ipc::{RunInfo, Status, ToEngine, ToWindow, RUN_FILE};
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Without a sign of life for this long the engine counts as not responding.
const SILENT: Duration = Duration::from_secs(3);
/// An engine just started gets this long before another one is tried.
const START_TIME: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineState {
    Starting,
    Running {
        pid: u32,
    },
    /// Connected, but silent. It is left alone: its click may well be running.
    Silent,
    /// Another Maestro window is open.
    Busy,
}

struct Inner {
    state: EngineState,
    /// Times the engine had to be started again.
    restarts: u32,
    out: Option<TcpStream>,
    /// Sent again after every (re)connection.
    open: Option<ToEngine>,
    load: Option<ToEngine>,
    /// Settings changed while there was no engine to take them (the latest
    /// of each kind): sent once it is there.
    waiting: Vec<ToEngine>,
    status: Status,
    /// When it came.
    received: Instant,
}

struct Shared {
    inner: Mutex<Inner>,
    stop: AtomicBool,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, state: EngineState) {
        let changed = {
            let mut i = self.lock();
            std::mem::replace(&mut i.state, state) != state
        };
        if changed {
            tracing::info!("engine: {state:?}");
            (self.wake)();
        }
    }
}

pub struct Link {
    shared: Arc<Shared>,
}

impl Link {
    /// `wake` is called (on another thread) when the state changes.
    pub fn start(
        config: PathBuf,
        program: PathBuf,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<Link> {
        let shared = Arc::new(Shared {
            inner: Mutex::new(Inner {
                state: EngineState::Starting,
                restarts: 0,
                out: None,
                open: None,
                load: None,
                waiting: Vec::new(),
                status: Status::default(),
                received: Instant::now(),
            }),
            stop: AtomicBool::new(false),
            wake: Box::new(wake),
        });
        let s = shared.clone();
        std::thread::Builder::new()
            .name("mae-link".into())
            .spawn(move || keep(&s, &config, &program))?;
        Ok(Link { shared })
    }

    pub fn state(&self) -> EngineState {
        self.shared.lock().state
    }

    pub fn restarts(&self) -> u32 {
        self.shared.lock().restarts
    }

    pub fn status(&self) -> Status {
        self.shared.lock().status.clone()
    }

    /// The status, and when it came: the screen follows the engine's clock.
    pub fn status_at(&self) -> (Status, Instant) {
        let i = self.shared.lock();
        (i.status.clone(), i.received)
    }

    pub fn send(&self, m: ToEngine) {
        let mut i = self.shared.lock();
        let mut sent = false;
        if let Some(s) = &i.out {
            match send(s, &m) {
                Ok(()) => sent = true,
                Err(e) => {
                    // Half a message may be out: start over.
                    tracing::error!("engine: {e}");
                    let _ = s.shutdown(std::net::Shutdown::Both);
                }
            }
        }
        let settings = matches!(
            m,
            ToEngine::Audio { .. } | ToEngine::Sync { .. } | ToEngine::Ndi { .. }
        );
        if settings && !sent {
            let kind = std::mem::discriminant(&m);
            i.waiting.retain(|w| std::mem::discriminant(w) != kind);
            i.waiting.push(m);
            return;
        }
        if matches!(m, ToEngine::Load { .. }) {
            i.load = Some(m);
        }
    }

    /// Tell the engine what is open.
    pub fn set_open(&self, path: Option<PathBuf>, show_mode: bool) {
        let m = ToEngine::Open { path, show_mode };
        let mut i = self.shared.lock();
        if i.open.as_ref() != Some(&m) {
            if let Some(s) = &i.out {
                let _ = send(s, &m);
            }
            i.open = Some(m);
        }
    }

    /// Quit Maestro: the engine ends too.
    pub fn quit(&self) {
        self.shared.stop.store(true, SeqCst);
        if let Some(s) = &self.shared.lock().out {
            let _ = send(s, &ToEngine::Quit);
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.shared.stop.store(true, SeqCst);
        if let Some(s) = &self.shared.lock().out {
            // Only our half: a Quit already sent still arrives.
            let _ = s.shutdown(std::net::Shutdown::Write);
        }
    }
}

fn send(mut s: &TcpStream, m: &ToEngine) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(m)?;
    line.push(b'\n');
    s.write_all(&line)
}

fn connect(config: &Path) -> Option<TcpStream> {
    let text = std::fs::read_to_string(config.join(RUN_FILE)).ok()?;
    let info: RunInfo = serde_json::from_str(&text).ok()?;
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, info.port));
    let s = TcpStream::connect_timeout(&addr, Duration::from_millis(500)).ok()?;
    let _ = s.set_nodelay(true);
    let _ = s.set_write_timeout(Some(Duration::from_millis(500)));
    send(&s, &ToEngine::Hello { key: info.key }).ok()?;
    Some(s)
}

fn keep(shared: &Shared, config: &Path, program: &Path) {
    let mut children: Vec<Child> = Vec::new();
    let mut started: Option<Instant> = None;
    let mut was_connected = false;
    while !shared.stop.load(SeqCst) {
        // Collect ended engines (no zombies).
        children.retain_mut(|c| matches!(c.try_wait(), Ok(None)));
        if let Some(s) = connect(config) {
            was_connected |= talk(shared, s);
            {
                let mut i = shared.lock();
                i.out = None;
                i.status.playing = None;
            }
            if shared.lock().state == EngineState::Busy {
                return;
            }
            started = None;
        } else if started.is_none_or(|t| t.elapsed() > START_TIME) {
            if was_connected {
                shared.lock().restarts += 1;
                was_connected = false;
            }
            shared.set(EngineState::Starting);
            match spawn_detached(program, &[ENGINE_ARG.into()]) {
                Ok(c) => children.push(c),
                Err(e) => tracing::error!("could not start the engine: {e}"),
            }
            started = Some(Instant::now());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Until the connection ends. True if it was a proper one.
fn talk(shared: &Shared, s: TcpStream) -> bool {
    let _ = s.set_read_timeout(Some(Duration::from_millis(250)));
    let Ok(read) = s.try_clone() else {
        return false;
    };
    let mut read = BufReader::new(read);
    // Bytes: a pause in the middle of a letter must not lose what is there.
    let mut line = Vec::new();
    let mut heard = Instant::now();
    let mut pid = None;
    loop {
        match read.read_until(b'\n', &mut line) {
            Ok(n) if n > 0 && line.ends_with(b"\n") => {}
            // Ended.
            Ok(_) => return pid.is_some(),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::Interrupted
                ) =>
            {
                // A part of a line stays in `line` and is completed later.
                if shared.stop.load(SeqCst) {
                    return pid.is_some();
                }
                if heard.elapsed() > SILENT {
                    if pid.is_none() {
                        return false;
                    }
                    shared.set(EngineState::Silent);
                }
                continue;
            }
            Err(_) => return pid.is_some(),
        }
        heard = Instant::now();
        match serde_json::from_slice(&line) {
            Ok(ToWindow::Welcome { version, pid: p }) => {
                if version != env!("CARGO_PKG_VERSION") {
                    // Left over from before an update.
                    tracing::warn!("replacing engine {version}");
                    let _ = send(&s, &ToEngine::Quit);
                    return false;
                }
                pid = Some(p);
                let mut i = shared.lock();
                for m in std::mem::take(&mut i.waiting) {
                    let _ = send(&s, &m);
                }
                for m in [&i.open, &i.load].into_iter().flatten() {
                    let _ = send(&s, m);
                }
                i.out = s.try_clone().ok();
            }
            Ok(ToWindow::Busy) => {
                shared.set(EngineState::Busy);
                return false;
            }
            Ok(ToWindow::Status(st)) => {
                let changed = {
                    let mut i = shared.lock();
                    let changed = i.status != *st;
                    i.status = *st;
                    i.received = Instant::now();
                    changed
                };
                if changed {
                    (shared.wake)();
                }
            }
            Ok(ToWindow::Show { .. }) => {}
            Err(e) => tracing::warn!("message from the engine: {e}"),
        }
        if let Some(pid) = pid {
            shared.set(EngineState::Running { pid });
        }
        line.clear();
    }
}
