//! Timecode in: MIDI timecode over the network (RTP-MIDI, announced with
//! Bonjour so Show Master finds it), or LTC on an audio input. Each frame
//! becomes a [`Heard`]; the player decides what it means.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use mae_core::ipc::{SyncSettings, TcSource};
use sm_timecode::{LtcDecoder, MtcEvent, MtcReceiver, Timecode};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// A frame of timecode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub tc: Timecode,
    /// Frames to add: LTC is read when the frame is over.
    pub after: u64,
    /// When it began.
    pub at: Instant,
    /// MTC Full Frame: the sender stopped or located there.
    pub full: bool,
    /// MTC's rate code (0 = 24, 1 = 25, 2 = 29.97 drop, 3 = 30 fps).
    pub mtc_rate: Option<u8>,
}

/// Bonjour is looked after this often.
const LOOK: Duration = Duration::from_millis(250);

#[derive(Default)]
struct Shared {
    input: String,
    error: Option<String>,
}

fn lock(m: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Input {
    tx: Sender<Heard>,
    settings: Option<SyncSettings>,
    shared: Arc<Mutex<Shared>>,
    rtp: Option<sm_rtpmidi::Session>,
    /// Set: the LTC thread ends.
    ltc: Option<Arc<AtomicBool>>,
    mdns: Option<sm_mdns::Mdns>,
    looked: Instant,
    advertised: Option<sm_mdns::Desired>,
    /// The input could not start: tried again from then on.
    retry: Option<Instant>,
}

impl Input {
    /// `bonjour`: false in tests.
    pub fn new(tx: Sender<Heard>, bonjour: bool) -> Input {
        let name = sm_mdns::computer_name();
        Input {
            tx,
            settings: None,
            shared: Arc::default(),
            rtp: None,
            ltc: None,
            mdns: bonjour
                .then(|| sm_mdns::Mdns::with_options(sm_mdns::MDNS_PORT, "maestro", &name)),
            looked: Instant::now(),
            advertised: None,
            retry: None,
        }
    }

    /// Follow the settings; starts the input anew when they changed.
    pub fn apply(&mut self, s: &SyncSettings) {
        let same = self.settings.as_ref().is_some_and(|o| {
            (
                o.source,
                &o.rtp_name,
                o.rtp_port,
                &o.ltc_device,
                o.ltc_channel,
            ) == (
                s.source,
                &s.rtp_name,
                s.rtp_port,
                &s.ltc_device,
                s.ltc_channel,
            )
        });
        let waiting = self.retry.is_some_and(|t| Instant::now() < t);
        if same && (self.retry.is_none() || waiting) {
            self.connect(s);
            self.settings = Some(s.clone());
            return;
        }
        self.close();
        self.settings = Some(s.clone());
        let started = match s.source {
            TcSource::Off => Ok("Off".to_string()),
            TcSource::Mtc => self.start_rtp(s),
            TcSource::Ltc => self.start_ltc(s),
        };
        self.retry = started
            .is_err()
            .then(|| Instant::now() + Duration::from_secs(2));
        let mut sh = lock(&self.shared);
        match started {
            Ok(t) => (sh.input, sh.error) = (t, None),
            Err(e) => {
                if sh.error.as_ref() != Some(&e) {
                    tracing::error!("timecode: {e}");
                }
                (sh.input, sh.error) = (String::new(), Some(e));
            }
        }
    }

    fn close(&mut self) {
        if let Some(s) = self.rtp.take() {
            s.close();
        }
        if let Some(stop) = self.ltc.take() {
            stop.store(true, Relaxed);
        }
    }

    /// Invite the sessions in the settings (again, if they failed).
    fn connect(&self, s: &SyncSettings) {
        let Some(rtp) = &self.rtp else { return };
        let had = self.settings.as_ref().map(|o| o.connect_to.clone());
        if had.as_ref() == Some(&s.connect_to) && self.retry.is_none() {
            return;
        }
        for a in &s.connect_to {
            match a.parse() {
                Ok(addr) => {
                    if let Err(e) = rtp.connect(addr) {
                        tracing::warn!("RTP-MIDI {a}: {e}");
                    }
                }
                Err(_) => tracing::warn!("RTP-MIDI: {a} is no address"),
            }
        }
        if let Some(old) = had {
            for a in old.iter().filter(|a| !s.connect_to.contains(a)) {
                if let Ok(addr) = a.parse() {
                    rtp.disconnect(addr);
                }
            }
        }
    }

    /// Now and then: retry, Bonjour.
    pub fn poll(&mut self, web_port: Option<u16>) {
        if self.looked.elapsed() < LOOK {
            return;
        }
        self.looked = Instant::now();
        if self.retry.is_some_and(|t| Instant::now() >= t) {
            if let Some(s) = self.settings.clone() {
                self.apply(&s);
            }
        }
        let rtp = self.rtp.as_ref().map(|r| sm_mdns::RtpAdvert {
            name: r.name().to_string(),
            port: r.local_addr().port(),
        });
        let want = sm_mdns::Desired {
            http_port: web_port,
            browse_rtp: rtp.is_some(),
            rtp,
            ..sm_mdns::Desired::default()
        };
        if let Some(m) = &mut self.mdns {
            if self.advertised.as_ref() != Some(&want) {
                m.apply(&want);
                self.advertised = Some(want);
            }
            m.poll();
        }
    }

    pub fn input(&self) -> (String, Option<String>) {
        let sh = lock(&self.shared);
        (sh.input.clone(), sh.error.clone())
    }

    /// Connected sessions.
    pub fn peers(&self) -> Vec<String> {
        let Some(r) = &self.rtp else {
            return Vec::new();
        };
        r.peers()
            .into_iter()
            .filter(|p| p.state == sm_rtpmidi::PeerState::Connected)
            .map(|p| match p.name.is_empty() {
                true => p.addr.to_string(),
                false => p.name,
            })
            .collect()
    }

    /// Other sessions on the network, and the web address by name.
    pub fn bonjour(&self) -> (Vec<(String, String)>, Option<String>) {
        let Some(m) = &self.mdns else {
            return (Vec::new(), None);
        };
        let s = m.status();
        let found = s.discovered.into_iter().map(|d| (d.name, d.addr)).collect();
        (found, s.url)
    }

    /// The port of the RTP-MIDI session while it runs.
    pub fn rtp_port(&self) -> Option<u16> {
        self.rtp.as_ref().map(|r| r.local_addr().port())
    }

    fn start_rtp(&mut self, s: &SyncSettings) -> Result<String, String> {
        let mut c = sm_rtpmidi::SessionConfig::new(s.rtp_name.clone());
        c.port = s.rtp_port;
        let session = sm_rtpmidi::Session::start(c).map_err(|e| format!("RTP-MIDI: {e}"))?;
        let mut sink = mtc(self.tx.clone());
        session.set_receiver(Box::new(move |bytes| sink(bytes)));
        let port = session.local_addr().port();
        self.rtp = Some(session);
        self.settings = None;
        self.connect(s);
        Ok(format!(
            "RTP-MIDI session \"{}\" (port {port}) waits for MIDI timecode",
            s.rtp_name
        ))
    }

    fn start_ltc(&mut self, s: &SyncSettings) -> Result<String, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, shared, device, channel) = (
            self.tx.clone(),
            self.shared.clone(),
            s.ltc_device.clone(),
            usize::from(s.ltc_channel),
        );
        let st = stop.clone();
        // Opening an input can take seconds.
        std::thread::Builder::new()
            .name("mae-ltc".into())
            .spawn(move || {
                keep_open(&st, &shared, Duration::from_secs(2), || {
                    ltc(device.clone(), channel, &tx, &shared, &st)
                });
            })
            .map_err(|e| e.to_string())?;
        self.ltc = Some(stop);
        Ok("Opening the audio input for LTC".into())
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        self.close();
    }
}

/// Quarter frames and full frames.
fn mtc(tx: Sender<Heard>) -> impl FnMut(&[u8]) + Send + 'static {
    let base = Instant::now();
    let mut rx = MtcReceiver::new();
    move |bytes| {
        let now = base.elapsed().as_micros() as u64;
        let (tc, code, at, full) = match rx.push(bytes, now) {
            Some(MtcEvent::Frame {
                timecode,
                rate_code,
                at,
            }) => (timecode, rate_code, at, false),
            Some(MtcEvent::FullFrame {
                timecode,
                rate_code,
                at,
            }) => (timecode, rate_code, at, true),
            None => return,
        };
        let _ = tx.send(Heard {
            tc,
            after: 0,
            at: base + Duration::from_micros(at),
            full,
            mtc_rate: Some(code),
        });
    }
}

/// `open` runs until `stop`; when it fails (the device is not there yet, or
/// was unplugged) it is tried again after `pause`.
fn keep_open(
    stop: &AtomicBool,
    shared: &Mutex<Shared>,
    pause: Duration,
    mut open: impl FnMut() -> Result<(), String>,
) {
    while !stop.load(Relaxed) {
        let Err(e) = open() else { return };
        let failed = Instant::now();
        {
            let mut sh = lock(shared);
            // By now another input may have taken over.
            if stop.load(Relaxed) {
                return;
            }
            if sh.error.as_ref() != Some(&e) {
                tracing::error!("LTC: {e}");
            }
            (sh.input, sh.error) = (String::new(), Some(e));
        }
        while failed.elapsed() < pause && !stop.load(Relaxed) {
            std::thread::sleep(pause.min(Duration::from_millis(100)));
        }
    }
}

/// An audio input that brings nothing for this long is gone.
const LTC_SILENT: Duration = Duration::from_secs(3);

/// Until `stop`, or until the input fails.
fn ltc(
    device: Option<String>,
    channel: usize,
    tx: &Sender<Heard>,
    shared: &Mutex<Shared>,
    stop: &AtomicBool,
) -> Result<(), String> {
    let host = cpal::default_host();
    let d = match &device {
        None => host.default_input_device(),
        Some(n) => host
            .devices()
            .map_err(|e| e.to_string())?
            .find(|d| d.name().is_ok_and(|x| x == *n) && d.default_input_config().is_ok()),
    }
    .ok_or("the audio input for LTC is not connected")?;
    let name = d.name().unwrap_or_default();
    let c = d
        .default_input_config()
        .map_err(|e| format!("{name}: {e}"))?;
    let n = usize::from(c.channels());
    let ch = channel.min(n.saturating_sub(1));
    let rate = c.sample_rate().0;
    let mut decoder = LtcDecoder::new(rate);
    let (mut mono, mut frames, mut pushed) = (Vec::new(), Vec::new(), 0u64);
    let tx = tx.clone();
    let blocks = Arc::new(AtomicU64::new(0));
    let count = blocks.clone();
    let mut feed = move |x: &mut dyn Iterator<Item = f32>| {
        let now = Instant::now();
        count.fetch_add(1, Relaxed);
        mono.clear();
        mono.extend(x.skip(ch).step_by(n.max(1)));
        pushed += mono.len() as u64;
        frames.clear();
        decoder.push(&mono, &mut frames);
        for f in &frames {
            // How long ago the frame ended.
            let ago = pushed.saturating_sub(f.end_sample) as f64 / f64::from(rate);
            let _ = tx.send(Heard {
                tc: f.timecode,
                after: u64::from(!f.reverse),
                at: now.checked_sub(Duration::from_secs_f64(ago)).unwrap_or(now),
                full: false,
                mtc_rate: None,
            });
        }
    };
    let failed = Arc::new(AtomicBool::new(false));
    let f = failed.clone();
    let err = move |e: cpal::StreamError| {
        tracing::error!("LTC input: {e}");
        if matches!(e, cpal::StreamError::DeviceNotAvailable) {
            f.store(true, Relaxed);
        }
    };
    let cfg: cpal::StreamConfig = c.config();
    let stream = match c.sample_format() {
        cpal::SampleFormat::F32 => d.build_input_stream(
            &cfg,
            move |x: &[f32], _: &_| feed(&mut x.iter().copied()),
            err,
            None,
        ),
        cpal::SampleFormat::I16 => d.build_input_stream(
            &cfg,
            move |x: &[i16], _: &_| feed(&mut x.iter().map(|s| f32::from(*s) / 32_768.0)),
            err,
            None,
        ),
        cpal::SampleFormat::I32 => d.build_input_stream(
            &cfg,
            move |x: &[i32], _: &_| feed(&mut x.iter().map(|s| *s as f32 / 2_147_483_648.0)),
            err,
            None,
        ),
        f => return Err(format!("{name}: sample format {f} is not supported")),
    }
    .map_err(|e| format!("{name}: {e}"))?;
    stream.play().map_err(|e| format!("{name}: {e}"))?;
    {
        let mut sh = lock(shared);
        if stop.load(Relaxed) {
            return Ok(());
        }
        sh.input = format!("LTC on \"{name}\", input {}", ch + 1);
        sh.error = None;
    }
    let (mut seen, mut at) = (0, Instant::now());
    while !stop.load(Relaxed) {
        std::thread::sleep(Duration::from_millis(100));
        let n = blocks.load(Relaxed);
        if n != seen {
            (seen, at) = (n, Instant::now());
        }
        if failed.load(Relaxed) || at.elapsed() > LTC_SILENT {
            return Err(format!("{name}: the audio input for LTC is gone"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_input_that_comes_later_is_found() {
        let (stop, shared) = (AtomicBool::new(false), Mutex::new(Shared::default()));
        let mut tries = 0;
        keep_open(&stop, &shared, Duration::from_millis(5), || {
            tries += 1;
            if tries < 3 {
                return Err("not connected".into());
            }
            assert_eq!(lock(&shared).error.as_deref(), Some("not connected"));
            stop.store(true, Relaxed);
            Ok(())
        });
        assert_eq!(tries, 3);
        // Told to stop meanwhile: the message of the next input stays.
        let stop = AtomicBool::new(false);
        lock(&shared).error = None;
        keep_open(&stop, &shared, Duration::from_millis(5), || {
            stop.store(true, Relaxed);
            Err("late".into())
        });
        assert_eq!(lock(&shared).error, None);
    }
}
