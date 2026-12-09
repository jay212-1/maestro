//! Keeps the NDI process running while NDI is on: starts it, starts it again
//! when it crashes or hangs, ends it when NDI goes off. Nothing here waits on
//! that process; the click never depends on it.

use mae_core::ipc::{NdiInfo, NdiSettings, Status};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

const FILE: &str = "ndi.json";
/// Started again at most this often ...
const MAX_STARTS: usize = 5;
/// ... within this time.
const STARTS_WINDOW: Duration = Duration::from_secs(60);
/// Not started again sooner after it ended.
const PAUSE: Duration = Duration::from_secs(1);
/// A process that has not reported for so long is ended (it hangs).
const SILENT: Duration = Duration::from_secs(10);
/// A report older than this: not running.
const STALE: Duration = Duration::from_secs(3);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn load(config: &Path) -> NdiSettings {
    std::fs::read_to_string(config.join(FILE))
        .ok()
        .and_then(|t| serde_json::from_str::<NdiSettings>(&t).ok())
        .unwrap_or_default()
        .checked()
}

pub fn save(config: &Path, s: &NdiSettings) {
    let path = config.join(FILE);
    let tmp: PathBuf = path.with_extension("tmp");
    let r = serde_json::to_vec_pretty(s)
        .map_err(std::io::Error::other)
        .and_then(|t| std::fs::write(&tmp, t))
        .and_then(|()| std::fs::rename(&tmp, &path));
    if let Err(e) = r {
        tracing::error!("ndi settings: {e}");
    }
}

pub struct Watch {
    child: Option<(Child, Instant)>,
    starts: Vec<Instant>,
    ended: Option<Instant>,
    /// When the NDI process reported last.
    pub reported: Arc<Mutex<Option<Instant>>>,
}

impl Watch {
    pub fn new() -> Self {
        Watch {
            child: None,
            starts: Vec::new(),
            ended: None,
            reported: Arc::default(),
        }
    }

    /// Called often (every 50 ms) by the engine's main loop.
    pub fn tick(
        &mut self,
        status: &Mutex<Status>,
        start: &mut impl FnMut() -> std::io::Result<Child>,
    ) {
        let on = lock(status).ndi.settings.on;
        let reported = *lock(&self.reported);
        let mut problem = None;
        if let Some((c, since)) = &mut self.child {
            let last = reported.filter(|r| r > since).unwrap_or(*since);
            match c.try_wait() {
                Ok(None) if !on => {
                    let _ = c.kill();
                    let _ = c.wait();
                    self.child = None;
                }
                Ok(None) if last.elapsed() > SILENT => {
                    tracing::warn!("the NDI process does not answer; ending it");
                    let _ = c.kill();
                    let _ = c.wait();
                    self.child = None;
                    self.ended = Some(Instant::now());
                }
                Ok(None) => {}
                Ok(Some(code)) => {
                    tracing::warn!("the NDI process ended ({code})");
                    self.child = None;
                    self.ended = Some(Instant::now());
                }
                Err(e) => {
                    tracing::error!("NDI process: {e}");
                    self.child = None;
                    self.ended = Some(Instant::now());
                }
            }
        }
        if on && self.child.is_none() && self.ended.is_none_or(|t| t.elapsed() > PAUSE) {
            self.starts.retain(|t| t.elapsed() < STARTS_WINDOW);
            if self.starts.len() >= MAX_STARTS {
                problem = Some("NDI keeps crashing; it was stopped. Switch it off and on again.");
            } else {
                match start() {
                    Ok(c) => {
                        tracing::info!("NDI process started");
                        self.child = Some((c, Instant::now()));
                    }
                    Err(e) => tracing::error!("could not start the NDI process: {e}"),
                }
                self.starts.push(Instant::now());
            }
        }
        let running = self.child.is_some() && reported.is_some_and(|r| r.elapsed() < STALE);
        let mut s = lock(status);
        let n: &mut NdiInfo = &mut s.ndi;
        n.running = running && on;
        n.restarts = self.starts.len().saturating_sub(1) as u32;
        n.problem = problem.unwrap_or_default().to_string();
        if !on {
            self.starts.clear();
            n.restarts = 0;
        }
    }

    /// Switching off and on again tries anew.
    pub fn reset(&mut self) {
        self.starts.clear();
    }

    pub fn end(&mut self) {
        if let Some((c, _)) = &mut self.child {
            let _ = c.kill();
            let _ = c.wait();
        }
        self.child = None;
    }
}

impl Default for Watch {
    fn default() -> Self {
        Self::new()
    }
}
