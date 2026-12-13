//! The sound device, after Show Master's. Without one a silent thread keeps
//! the time, so a song goes on and is heard again when the device is back.

use crate::render::{pair, Controller, Renderer};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::SampleFormat;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// Opening a device that takes longer has failed.
const OPEN_TIME: Duration = Duration::from_secs(20);
const SCRATCH: usize = 1024;

pub struct Output {
    pub controller: Controller,
    /// Empty: silent.
    pub device: String,
    pub rate: u32,
    pub channels: usize,
    failed: Arc<AtomicBool>,
    /// Dropped: the thread that holds the stream ends.
    _stop: mpsc::Sender<()>,
}

struct Opened {
    controller: Controller,
    device: String,
    rate: u32,
    channels: usize,
}

/// The outputs of this computer. Asking a device for its formats can take
/// seconds, so each is asked only once while it stays connected.
#[derive(Default)]
pub struct Devices(Vec<(String, Option<usize>)>);

impl Devices {
    pub fn list(&mut self) -> Vec<mae_core::ipc::Device> {
        // Not `output_devices`: it asks every device, every time.
        let Ok(all) = cpal::default_host().devices() else {
            return Vec::new();
        };
        let old = std::mem::take(&mut self.0);
        for d in all {
            let Ok(name) = d.name() else { continue };
            let known = old.iter().find(|(n, _)| *n == name).map(|(_, c)| *c);
            let channels = known.unwrap_or_else(|| most_channels(&d));
            // Input and output of one device may come as two of the same name.
            match self.0.iter_mut().find(|(n, _)| *n == name) {
                Some((_, c)) => *c = (*c).max(channels),
                None => self.0.push((name, channels)),
            }
        }
        self.0
            .iter()
            .filter_map(|(name, channels)| {
                Some(mae_core::ipc::Device {
                    name: name.clone(),
                    channels: (*channels)?.min(64),
                })
            })
            .collect()
    }
}

fn most_channels(d: &cpal::Device) -> Option<usize> {
    let all = d.supported_output_configs().ok()?;
    all.map(|c| usize::from(c.channels())).max()
}

impl Output {
    /// `device` `None`: the system's default. At least `channels` outputs if it has them.
    pub fn open(device: Option<String>, channels: usize) -> Result<Output, String> {
        let failed = Arc::new(AtomicBool::new(false));
        let (stop, stopped) = mpsc::channel::<()>();
        let (tx, rx) = mpsc::channel();
        let f = failed.clone();
        // Streams cannot change threads on every system: one thread for its whole life.
        std::thread::Builder::new()
            .name("mae-device".into())
            .spawn(move || match open(device, channels, f) {
                Ok((stream, o)) => {
                    if tx.send(Ok(o)).is_ok() {
                        let _ = stopped.recv();
                    }
                    drop(stream);
                }
                Err(e) => {
                    let _ = tx.send(Err(e));
                }
            })
            .map_err(|e| e.to_string())?;
        let o: Opened = rx
            .recv_timeout(OPEN_TIME)
            .map_err(|_| "the audio device does not answer".to_string())??;
        Ok(Output {
            controller: o.controller,
            device: o.device,
            rate: o.rate,
            channels: o.channels,
            failed,
            _stop: stop,
        })
    }

    /// No sound, only time.
    pub fn silent(rate: u32) -> std::io::Result<Output> {
        let (controller, renderer) = pair(rate);
        let failed = Arc::new(AtomicBool::new(false));
        let (stop, stopped) = mpsc::channel::<()>();
        let mut driver = Driver::new(renderer, failed.clone());
        std::thread::Builder::new()
            .name("mae-silent".into())
            .spawn(move || {
                const BLOCK: usize = 256;
                let mut buf = [0.0; BLOCK];
                let (mut epoch, mut blocks) = (Instant::now(), 0u64);
                loop {
                    driver.stamp(Duration::ZERO);
                    driver.run(&mut buf, 1);
                    blocks += 1;
                    let ns = u128::from(blocks) * BLOCK as u128 * 1_000_000_000 / u128::from(rate);
                    let due = epoch + Duration::from_nanos(ns as u64);
                    let now = Instant::now();
                    if now > due + Duration::from_millis(250) {
                        // The computer slept: do not race to catch up.
                        (epoch, blocks) = (now, 0);
                    }
                    let wait = due.saturating_duration_since(now);
                    if let Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) =
                        stopped.recv_timeout(wait)
                    {
                        return;
                    }
                }
            })?;
        Ok(Output {
            controller,
            device: String::new(),
            rate,
            channels: 0,
            failed,
            _stop: stop,
        })
    }

    /// The device is gone, or the audio thread broke down.
    pub fn failed(&self) -> bool {
        self.failed.load(Relaxed)
    }
}

/// A panic of the renderer must not take the process with it.
struct Driver {
    renderer: Renderer,
    failed: Arc<AtomicBool>,
    broken: bool,
}

impl Driver {
    fn new(renderer: Renderer, failed: Arc<AtomicBool>) -> Driver {
        Driver {
            renderer,
            failed,
            broken: false,
        }
    }

    fn stamp(&mut self, latency: Duration) {
        if !self.broken {
            self.renderer.stamp(latency);
        }
    }

    fn run(&mut self, out: &mut [f32], channels: usize) {
        if !self.broken {
            let r = &mut self.renderer;
            self.broken = catch_unwind(AssertUnwindSafe(|| r.render(out, channels))).is_err();
        }
        if self.broken {
            self.failed.store(true, Relaxed);
            out.fill(0.0);
        }
    }
}

/// From now until the buffer is heard, as far as the system knows.
fn latency(i: &cpal::OutputCallbackInfo) -> Duration {
    let t = i.timestamp();
    let d = t.playback.duration_since(&t.callback).unwrap_or_default();
    d.min(Duration::from_millis(500))
}

fn open(
    device: Option<String>,
    want: usize,
    failed: Arc<AtomicBool>,
) -> Result<(cpal::Stream, Opened), String> {
    let host = cpal::default_host();
    let d = match &device {
        None => host
            .default_output_device()
            .ok_or("this computer has no audio output")?,
        Some(n) => host
            .devices()
            .map_err(|e| e.to_string())?
            .find(|d| d.name().is_ok_and(|x| x == *n) && d.default_output_config().is_ok())
            .ok_or_else(|| format!("{n} is not connected"))?,
    };
    // The rate the device runs at: others may be using it too, and nothing
    // has to be converted on the audio thread.
    let rate = d
        .default_output_config()
        .map_err(|e| e.to_string())?
        .sample_rate();
    let want = want.max(2);
    let config = d
        .supported_output_configs()
        .map_err(|e| e.to_string())?
        .filter(|c| c.min_sample_rate() <= rate && rate <= c.max_sample_rate())
        .filter_map(|c| {
            let format = match c.sample_format() {
                SampleFormat::F32 => 0,
                SampleFormat::I32 => 1,
                SampleFormat::I16 => 2,
                _ => return None,
            };
            let n = usize::from(c.channels());
            let missing = want.saturating_sub(n);
            Some(((missing, n, format), c))
        })
        .min_by_key(|(k, _)| *k)
        .map(|(_, c)| c.with_sample_rate(rate))
        .ok_or("the audio device has no format Maestro can use")?;
    let channels = usize::from(config.channels());
    let rate = rate.0;
    let (controller, renderer) = pair(rate);
    let mut driver = Driver::new(renderer, failed.clone());
    let on_error = move |e: cpal::StreamError| {
        tracing::error!("audio: {e}");
        if matches!(e, cpal::StreamError::DeviceNotAvailable) {
            failed.store(true, Relaxed);
        }
    };
    let c = config.config();
    let mut scratch = vec![0f32; SCRATCH * channels];
    let stream = match config.sample_format() {
        SampleFormat::F32 => d.build_output_stream(
            &c,
            move |out: &mut [f32], i: &cpal::OutputCallbackInfo| {
                driver.stamp(latency(i));
                driver.run(out, channels);
            },
            on_error,
            None,
        ),
        SampleFormat::I32 => d.build_output_stream(
            &c,
            move |out: &mut [i32], i: &cpal::OutputCallbackInfo| {
                driver.stamp(latency(i));
                for part in out.chunks_mut(scratch.len()) {
                    let s = &mut scratch[..part.len()];
                    driver.run(s, channels);
                    for (o, x) in part.iter_mut().zip(s) {
                        *o = (f64::from(*x) * 2_147_483_647.0) as i32;
                    }
                }
            },
            on_error,
            None,
        ),
        _ => d.build_output_stream(
            &c,
            move |out: &mut [i16], i: &cpal::OutputCallbackInfo| {
                driver.stamp(latency(i));
                for part in out.chunks_mut(scratch.len()) {
                    let s = &mut scratch[..part.len()];
                    driver.run(s, channels);
                    for (o, x) in part.iter_mut().zip(s) {
                        *o = (*x * 32_767.0) as i16;
                    }
                }
            },
            on_error,
            None,
        ),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    let device = d.name().unwrap_or_default();
    Ok((
        stream,
        Opened {
            controller,
            device,
            rate,
            channels,
        },
    ))
}

/// The audio inputs of this computer (for LTC). Can take seconds.
pub fn inputs() -> Vec<mae_core::ipc::Device> {
    let Ok(all) = cpal::default_host().devices() else {
        return Vec::new();
    };
    all.filter_map(|d| {
        let c = d.default_input_config().ok()?;
        Some(mae_core::ipc::Device {
            name: d.name().ok()?,
            channels: usize::from(c.channels()),
        })
    })
    .collect()
}
