//! The click on phones: a web page (`phone.html`) and a WebSocket that gives
//! it the time and the song. Phones cannot command anything.
//!
//! Times are milliseconds since this server started (its "epoch"). A phone
//! finds out how far its own clock is off, gets all clicks of a song at once
//! and plays them by itself.

pub mod remote;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::serve::ListenerExt;
use mae_core::ipc::{Phone, Phones};
use mae_core::show::{Click, ClickSound};
use mae_core::tempo::Timeline;
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::watch;

pub const PORT: u16 = 7480;
/// More connections are refused.
const MAX_CLIENTS: usize = 64;
/// Phones remembered, with those that left.
const MAX_PHONES: usize = 64;
/// A phone speaks every second.
const SILENT: Duration = Duration::from_secs(10);
pub(crate) const RETRY: Duration = Duration::from_secs(5);
const RATE: u32 = 48_000;

/// What the phones should play.
#[derive(Clone, Default)]
pub struct Now {
    /// New for every start of a song. 0: nothing plays.
    pub key: u64,
    /// The message that describes the song.
    song: Option<Arc<str>>,
    /// The first click (ms).
    start: f64,
}

struct Inner {
    base: Instant,
    epoch: u64,
    /// `None`: not known yet (after a crash, until the show is back).
    now: watch::Sender<Option<Now>>,
    phones: Mutex<BTreeMap<String, Phone>>,
    clients: AtomicUsize,
    port: AtomicU16,
    error: Mutex<Option<String>>,
    allow: Mutex<remote::Allow>,
    commands: Mutex<Option<std::sync::mpsc::Sender<mae_core::ipc::ToEngine>>>,
    osc_error: Mutex<Option<String>>,
}

#[derive(Clone)]
pub struct Net(Arc<Inner>);

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Net {
    /// Serve on a thread of its own. Port 0 (tests): any.
    pub fn start(port: u16) -> std::io::Result<Net> {
        let net = Net(Arc::new(Inner {
            base: Instant::now(),
            epoch: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64),
            now: watch::Sender::new(None),
            phones: Mutex::default(),
            clients: AtomicUsize::new(0),
            port: AtomicU16::new(0),
            error: Mutex::default(),
            allow: Mutex::default(),
            commands: Mutex::default(),
            osc_error: Mutex::default(),
        }));
        let n = net.clone();
        std::thread::Builder::new()
            .name("mae-net".into())
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .thread_name("mae-net")
                    .enable_all()
                    .build();
                match rt {
                    Ok(rt) => {
                        // Tests (port 0) leave OSC alone.
                        if port != 0 {
                            rt.spawn(remote::osc(n.clone()));
                        }
                        rt.block_on(serve(n, port));
                    }
                    Err(e) => *lock(&n.0.error) = Some(e.to_string()),
                }
            })?;
        Ok(net)
    }

    pub fn ms(&self, t: Instant) -> f64 {
        match t.checked_duration_since(self.0.base) {
            Some(d) => d.as_secs_f64() * 1000.0,
            None => self.0.base.duration_since(t).as_secs_f64() * -1000.0,
        }
    }

    /// The port in use; 0 until there is one.
    pub fn port(&self) -> u16 {
        self.0.port.load(SeqCst)
    }

    pub fn silence(&self) {
        self.set(Now::default());
    }

    /// `song` is asked for only if `key` is a new one.
    pub fn play<'a>(
        &self,
        key: u64,
        start: Instant,
        song: impl FnOnce() -> (&'a str, &'a Timeline, &'a Click),
    ) {
        let have = (self.0.now.borrow().as_ref()).and_then(|n| match n.key == key {
            true => n.song.clone(),
            false => None,
        });
        let text = have.unwrap_or_else(|| {
            let (title, time, click) = song();
            self.song_message(key, title, time, click).into()
        });
        self.set(Now {
            key,
            song: Some(text),
            start: self.ms(start),
        });
    }

    fn set(&self, now: Now) {
        self.0.now.send_if_modified(|old| {
            let same = old
                .as_ref()
                .is_some_and(|o| o.key == now.key && (o.start - now.start).abs() < 0.5);
            if !same {
                *old = Some(now);
            }
            !same
        });
    }

    fn song_message(&self, key: u64, title: &str, time: &Timeline, c: &Click) -> String {
        let round = |t: f64| (t * 100_000.0).round() / 100.0;
        // Time in ms, and which of the three sounds.
        let mut clicks: Vec<(f64, u8)> = time
            .beats
            .iter()
            .map(|b| (round(b.t), u8::from(b.beat != 1)))
            .chain(time.subs.iter().map(|t| (round(*t), 2)))
            .collect();
        clicks.sort_by(|a, b| a.0.total_cmp(&b.0));
        let gains = [c.accent_db, c.beat_db, c.sub_db].map(mae_audio::gain);
        json!({
            "t": "song",
            "key": format!("{}-{key}", self.0.epoch),
            "title": title,
            "sound": c.sound,
            "gains": gains,
            "clicks": clicks,
        })
        .to_string()
    }

    pub fn phones(&self) -> Phones {
        Phones {
            error: lock(&self.0.error).clone(),
            list: lock(&self.0.phones).values().cloned().collect(),
            ..Phones::default()
        }
    }

    /// Where phones find the page. May take a moment.
    pub fn urls(&self) -> Vec<String> {
        let port = self.port();
        if port == 0 {
            return Vec::new();
        }
        if_addrs::get_if_addrs()
            .unwrap_or_default()
            .iter()
            .filter(|i| !i.is_loopback())
            .filter_map(|i| match i.ip() {
                std::net::IpAddr::V4(a) if !a.is_link_local() => Some(format!("http://{a}:{port}")),
                _ => None,
            })
            .collect()
    }
}

async fn serve(net: Net, port: u16) {
    let app = axum::Router::new()
        .route("/", get(page))
        .route("/click/{sound}/{n}", get(click))
        .route("/ws", get(connect))
        .route("/api/v1/{name}", get(remote::http).post(remote::http))
        .with_state(net.clone());
    loop {
        let e = match tokio::net::TcpListener::bind(("0.0.0.0", port)).await {
            Ok(l) => {
                let at = l.local_addr().map_or(port, |a| a.port());
                net.0.port.store(at, SeqCst);
                *lock(&net.0.error) = None;
                tracing::info!(port = at, "phones");
                let l = l.tap_io(|s| {
                    let _ = s.set_nodelay(true);
                });
                let app = app
                    .clone()
                    .into_make_service_with_connect_info::<std::net::SocketAddr>();
                match axum::serve(l, app).await {
                    Ok(()) => "the web server ended".to_string(),
                    Err(e) => e.to_string(),
                }
            }
            Err(e) => format!("port {port}: {e}"),
        };
        net.0.port.store(0, SeqCst);
        if lock(&net.0.error).replace(e.clone()) != Some(e.clone()) {
            tracing::error!("phones: {e}");
        }
        tokio::time::sleep(RETRY).await;
    }
}

async fn page() -> Response {
    let head = [(header::CACHE_CONTROL, "no-store")];
    (head, Html(include_str!("phone.html"))).into_response()
}

async fn click(Path((sound, n)): Path<(String, usize)>) -> Response {
    let sound: Result<ClickSound, _> = serde_json::from_value(sound.into());
    let (Ok(sound), Some(pitch)) = (sound, mae_audio::score::PITCH.get(n)) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match wav(&mae_audio::sound::click(sound, *pitch, RATE)) {
        Ok(w) => ([(header::CONTENT_TYPE, "audio/wav")], w).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

fn wav(x: &[f32]) -> Result<Vec<u8>, hound::Error> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut out = std::io::Cursor::new(Vec::new());
    let mut w = hound::WavWriter::new(&mut out, spec)?;
    for s in x {
        w.write_sample((s.clamp(-1.0, 1.0) * 32_767.0) as i16)?;
    }
    w.finalize()?;
    Ok(out.into_inner())
}

async fn connect(ws: WebSocketUpgrade, State(net): State<Net>) -> Response {
    if net.0.clients.load(SeqCst) >= MAX_CLIENTS {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    ws.max_message_size(4096).on_upgrade(move |s| async move {
        net.0.clients.fetch_add(1, SeqCst);
        let mut id = None;
        let _ = client(s, &net, &mut id).await;
        net.0.clients.fetch_sub(1, SeqCst);
        if let Some(p) = id.and_then(|i| lock(&net.0.phones).get_mut(&i).map(left)) {
            tracing::info!("phone left: {p}");
        }
    })
}

fn left(p: &mut Phone) -> String {
    // Unless it came back on a new connection already.
    p.connections = p.connections.saturating_sub(1);
    p.name.clone()
}

#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum FromPhone {
    Hi {
        id: String,
    },
    /// The phone's clock, to be sent back.
    Ping {
        c: f64,
    },
    Report {
        name: String,
        headphones: String,
        delay: f64,
        sync: Option<f64>,
        audio: String,
        missed: u32,
    },
}

fn short(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(40).collect()
}

/// Until it leaves (`None`).
async fn client(mut s: WebSocket, net: &Net, id: &mut Option<String>) -> Option<()> {
    let mut now = net.0.now.subscribe();
    now.mark_changed();
    let hello = json!({"t": "welcome", "epoch": net.0.epoch}).to_string();
    s.send(Message::Text(hello.into())).await.ok()?;
    let mut key = 0;
    loop {
        tokio::select! {
            m = tokio::time::timeout(SILENT, s.recv()) => {
                let at = net.ms(Instant::now());
                let Message::Text(text) = m.ok()??.ok()? else { continue };
                match serde_json::from_str(&text) {
                    Ok(FromPhone::Ping { c }) => {
                        let m = json!({"t": "pong", "c": c, "s": at}).to_string();
                        s.send(Message::Text(m.into())).await.ok()?;
                    }
                    Ok(FromPhone::Hi { id: i }) if id.is_none() => {
                        let i = short(&i);
                        let mut all = lock(&net.0.phones);
                        if !all.contains_key(&i) && all.len() >= MAX_PHONES {
                            let old = all.iter().find(|(_, p)| p.connections == 0);
                            let old = old.map(|(k, _)| k.clone())?;
                            all.remove(&old);
                        }
                        all.entry(i.clone()).or_default().connections += 1;
                        *id = Some(i);
                    }
                    Ok(FromPhone::Report { name, headphones, delay, sync, audio, missed }) => {
                        let mut all = lock(&net.0.phones);
                        if let Some(p) = id.as_ref().and_then(|i| all.get_mut(i)) {
                            p.name = short(&name);
                            p.headphones = short(&headphones);
                            p.delay_ms = delay;
                            p.sync_ms = sync;
                            p.audio = short(&audio);
                            p.missed = missed;
                        }
                    }
                    _ => {}
                }
            }
            c = now.changed() => {
                c.ok()?;
                let Some(n) = now.borrow_and_update().clone() else { continue };
                if n.key != key {
                    key = n.key;
                    if let Some(song) = &n.song {
                        s.send(Message::Text(song.as_ref().into())).await.ok()?;
                    }
                }
                let k = (n.key != 0).then(|| format!("{}-{}", net.0.epoch, n.key));
                let m = json!({"t": "at", "key": k, "start": n.start}).to_string();
                s.send(Message::Text(m.into())).await.ok()?;
            }
        }
    }
}
