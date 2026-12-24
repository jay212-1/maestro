//! The NDI process (`maestro --ndi`): the conductor screen as an NDI source.
//! The engine starts it while NDI is on and starts it again when it crashes;
//! it gets the show and the status from the engine like the window does, and
//! ends when the engine is gone. Nothing waits on it.

pub mod out;
pub mod render;

use mae_core::ipc::{NdiReport, NdiSettings, RunInfo, Status, ToEngine, ToWindow, RUN_FILE};
use mae_core::Show;
use mae_view::clock::{shift, Shown, ViewClock};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

pub const NDI_ARG: &str = "--ndi";
/// Tests: no NDI runtime, the pictures are only drawn and counted.
pub const FAKE_ENV: &str = "MAESTRO_NDI_FAKE";

#[derive(Default)]
struct Latest {
    show: Option<Arc<Show>>,
    status: Option<Status>,
    clock: ViewClock,
    gone: bool,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where the pictures go.
enum Out {
    Ndi(out::Sender),
    /// Tests: drawn, not sent.
    Fake {
        size: (u32, u32),
        fps: u32,
        name: String,
    },
}

impl Out {
    fn start(s: &NdiSettings) -> Result<Out, String> {
        let size = (s.width, s.height);
        if std::env::var_os(FAKE_ENV).is_some() {
            return Ok(Out::Fake {
                size,
                fps: s.fps,
                name: s.name.clone(),
            });
        }
        out::Sender::start(&s.name, size, s.fps).map(Out::Ndi)
    }

    fn fits(&self, s: &NdiSettings) -> bool {
        let (name, size, fps) = match self {
            Out::Ndi(o) => (&o.name, o.size, o.fps),
            Out::Fake { size, fps, name } => (name, *size, *fps),
        };
        *name == s.name && size == (s.width, s.height) && fps == s.fps
    }

    fn receivers(&self) -> Option<u32> {
        match self {
            Out::Ndi(o) => o.receivers(),
            Out::Fake { .. } => Some(1),
        }
    }

    fn send(&mut self, px: &[u8]) {
        if let Out::Ndi(o) = self {
            o.send(px);
        }
    }
}

/// The frame rate, on fixed times (no drift); late frames are not caught up.
struct Pace {
    next: Instant,
}

impl Pace {
    fn wait(&mut self, fps: u32) {
        let frame = Duration::from_secs(1) / fps.max(1);
        self.next += frame;
        let now = Instant::now();
        match self.next.checked_duration_since(now) {
            Some(d) => std::thread::sleep(d),
            None if now.duration_since(self.next) > frame => self.next = now,
            None => {}
        }
    }
}

fn send(mut s: &TcpStream, m: &ToEngine) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(m)?;
    line.push(b'\n');
    s.write_all(&line)
}

/// Runs until the engine is gone.
pub fn run(config: &Path) {
    let Some(info) = std::fs::read_to_string(config.join(RUN_FILE))
        .ok()
        .and_then(|t| serde_json::from_str::<RunInfo>(&t).ok())
    else {
        tracing::error!("ndi: no engine");
        return;
    };
    let Ok(stream) = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, info.port)) else {
        tracing::error!("ndi: the engine does not answer");
        return;
    };
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    if send(&stream, &ToEngine::NdiHello { key: info.key }).is_err() {
        return;
    }
    let latest = Arc::new(Mutex::new(Latest::default()));
    let Ok(read) = stream.try_clone() else { return };
    {
        let latest = latest.clone();
        let _ = std::thread::Builder::new()
            .name("mae-ndi-in".into())
            .spawn(move || listen(read, &latest));
    }
    tracing::info!("NDI process started");
    let mut out: Option<Out> = None;
    let mut gpu: Option<eframe::egui_wgpu::RenderState> = None;
    let mut draw: Option<render::Render> = None;
    let mut shown = Shown::default();
    let mut px = Vec::new();
    let mut pace = Pace {
        next: Instant::now(),
    };
    let mut report = NdiReport::default();
    let (mut second, mut frames, mut longest) = (Instant::now(), 0u32, 0f64);
    loop {
        let (settings, show) = {
            let l = lock(&latest);
            if l.gone {
                break;
            }
            let Some(st) = &l.status else {
                drop(l);
                std::thread::sleep(Duration::from_millis(50));
                continue;
            };
            (st.ndi.settings.clone().checked(), l.show.clone())
        };
        if second.elapsed() >= Duration::from_secs(1) {
            let secs = second.elapsed().as_secs_f64();
            report.fps = f64::from(frames) / secs;
            report.longest_ms = longest;
            report.receivers = out.as_ref().and_then(Out::receivers);
            report.size = draw.as_ref().map_or([0, 0], |d| [d.size.0, d.size.1]);
            if send(
                &stream,
                &ToEngine::NdiReport {
                    report: report.clone(),
                },
            )
            .is_err()
            {
                break;
            }
            (second, frames, longest) = (Instant::now(), 0, 0.0);
        }
        if out.as_ref().is_none_or(|o| !o.fits(&settings)) {
            out = None;
            match Out::start(&settings) {
                Ok(o) => {
                    out = Some(o);
                    report.error.clear();
                }
                Err(e) => {
                    if report.error != e {
                        tracing::error!("ndi: {e}");
                    }
                    report.error = e;
                    std::thread::sleep(Duration::from_millis(500));
                    continue;
                }
            }
        }
        if gpu.is_none() {
            match render::gpu() {
                Ok(g) => gpu = Some(g),
                Err(e) => {
                    tracing::error!("ndi: {e}");
                    report.error = e;
                    std::thread::sleep(Duration::from_millis(500));
                    continue;
                }
            }
        }
        let (Some(g), Some(o)) = (&gpu, &mut out) else {
            continue;
        };
        let size = (settings.width, settings.height);
        let d = match &mut draw {
            Some(d) if d.size == size => d,
            _ => draw.insert(render::Render::new(g, size)),
        };
        // Always drawn, watched or not: a receiver that connects sees the picture of now.
        let ahead = 1.0 / f64::from(settings.fps.max(1)) + f64::from(settings.latency_ms) / 1000.0;
        let at = shift(Instant::now(), ahead);
        let scene = match &show {
            None => mae_view::Scene::default(),
            Some(show) => {
                let l = lock(&latest);
                let st = l.status.as_ref();
                mae_view::clock::now(
                    show,
                    st.and_then(|s| s.playing.as_ref()),
                    st.and_then(|s| s.selected),
                    &l.clock,
                    &mut shown,
                    at,
                )
            }
        };
        let t = Instant::now();
        if let Err(e) = d.draw(&scene, &mut px) {
            tracing::error!("ndi: {e}");
            report.error = e;
            draw = None;
            gpu = None;
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        // Whatever was wrong before: there are pictures again.
        report.error.clear();
        longest = longest.max(t.elapsed().as_secs_f64() * 1000.0);
        o.send(&px);
        frames += 1;
        pace.wait(settings.fps);
    }
    tracing::info!("NDI process ended");
}

/// The engine's messages; `gone` when it ends.
fn listen(read: TcpStream, latest: &Mutex<Latest>) {
    let mut r = BufReader::new(read);
    loop {
        let mut line = String::new();
        match r.by_ref().take(64 * 1024 * 1024).read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let at = Instant::now();
        match serde_json::from_str::<ToWindow>(&line) {
            Ok(ToWindow::Status(st)) => {
                let mut l = lock(latest);
                l.clock.observe(st.playing.as_ref(), at);
                l.status = Some(*st);
            }
            Ok(ToWindow::Show { show }) => lock(latest).show = Some(Arc::new(*show)),
            Ok(_) => {}
            Err(e) => tracing::warn!("ndi: message from the engine: {e}"),
        }
    }
    lock(latest).gone = true;
}
