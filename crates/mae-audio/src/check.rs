//! Sync Check: how late a headphone is. One input carries the click from the
//! output (the reference), another one a microphone at the headphone.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use mae_core::ipc::Device;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// The headphone is looked for from so much before to so much after.
const EARLY_MS: f64 = 100.0;
pub const LATE_MS: f64 = 500.0;
/// How much of a click is compared.
const CLICK_MS: f64 = 30.0;
/// The reference is quieter than this: no click.
const FLOOR: f32 = 0.01;
/// How alike two clicks have to be (0 to 1).
const ALIKE: f64 = 0.4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// Since the start.
    pub secs: f64,
    /// How late the headphone was. `None`: not heard.
    pub ms: Option<f64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Summary {
    pub heard: usize,
    pub missed: usize,
    pub median: f64,
    /// 95 % are this close to the median.
    pub spread: f64,
    pub drift_per_min: f64,
}

pub fn summary(hits: &[Hit]) -> Summary {
    let got: Vec<(f64, f64)> = hits.iter().filter_map(|h| Some((h.secs, h.ms?))).collect();
    let mut s = Summary {
        heard: got.len(),
        missed: hits.len() - got.len(),
        ..Summary::default()
    };
    if got.is_empty() {
        return s;
    }
    let sorted = |x: Vec<f64>| {
        let mut x = x;
        x.sort_by(f64::total_cmp);
        x
    };
    let ms = sorted(got.iter().map(|g| g.1).collect());
    s.median = ms[ms.len() / 2];
    let off = sorted(ms.iter().map(|m| (m - s.median).abs()).collect());
    s.spread = off[(off.len() - 1) * 95 / 100];
    // One click far off says nothing about drift.
    let got: Vec<_> = got
        .into_iter()
        .filter(|g| (g.1 - s.median).abs() <= s.spread * 3.0 + 5.0)
        .collect();
    let n = got.len() as f64;
    let (x, y) = got
        .iter()
        .fold((0.0, 0.0), |(x, y), g| (x + g.0 / n, y + g.1 / n));
    let (xy, xx) = got.iter().fold((0.0, 0.0), |(a, b), g| {
        (a + (g.0 - x) * (g.1 - y), b + (g.0 - x).powi(2))
    });
    if xx > 0.0 {
        s.drift_per_min = xy / xx * 60.0;
    }
    s
}

/// Finds the clicks in what comes in.
pub struct Finder {
    rate: f64,
    /// Reference and microphone, from sample `base` on.
    reference: Vec<f32>,
    mic: Vec<f32>,
    base: u64,
    /// Looked through up to here (in the vectors).
    scan: usize,
    /// The loudest lately, and the last sample that was not silent.
    peak: f32,
    quiet: usize,
    pub hits: Vec<Hit>,
}

impl Finder {
    pub fn new(rate: u32) -> Finder {
        Finder {
            rate: f64::from(rate),
            reference: Vec::new(),
            mic: Vec::new(),
            base: 0,
            scan: 0,
            peak: 0.0,
            quiet: 0,
            hits: Vec::new(),
        }
    }

    fn n(&self, ms: f64) -> usize {
        (ms * self.rate / 1000.0) as usize
    }

    pub fn push(&mut self, both: &[[f32; 2]]) {
        self.reference.extend(both.iter().map(|b| b[0]));
        self.mic.extend(both.iter().map(|b| b[1]));
        let (early, late, len) = (self.n(EARLY_MS), self.n(LATE_MS), self.n(CLICK_MS));
        let fall = 0.5f32.powf(1.0 / (self.rate as f32 * 4.0));
        while self.scan + late + len < self.reference.len() {
            let x = self.reference[self.scan].abs();
            self.peak = (self.peak * fall).max(x);
            // The start of a click: loud after 80 ms of quiet.
            if x > (self.peak * 0.25).max(FLOOR) {
                if self.quiet > self.n(80.0) {
                    let ms = self.find(self.scan, early, late, len);
                    self.hits.push(Hit {
                        secs: (self.base + self.scan as u64) as f64 / self.rate,
                        ms,
                    });
                }
                self.quiet = 0;
            } else {
                self.quiet += 1;
            }
            self.scan += 1;
        }
        let drop = self.scan.saturating_sub(early);
        if drop > self.n(1000.0) {
            self.reference.drain(..drop);
            self.mic.drain(..drop);
            self.base += drop as u64;
            self.scan -= drop;
        }
    }

    /// Where the microphone has what the reference has at `at`.
    fn find(&self, at: usize, early: usize, late: usize, len: usize) -> Option<f64> {
        let click = self.reference.get(at..at + len)?;
        let from = at.saturating_sub(early);
        let mic = self.mic.get(from..at + late + len)?;
        let energy = |x: &[f32]| x.iter().map(|s| f64::from(s * s)).sum::<f64>();
        let own = energy(click);
        let mut e = energy(mic.get(..len)?);
        let mut best = (0.0, 0);
        for lag in 0..mic.len() - len {
            let dot: f32 = click.iter().zip(&mic[lag..]).map(|(a, b)| a * b).sum();
            // Alike, and loud: an echo in the noise does not count.
            let alike = f64::from(dot).abs() / (own * e.max(1e-9)).sqrt();
            if alike > ALIKE && f64::from(dot).abs() > best.0 {
                best = (f64::from(dot).abs(), lag);
            }
            e += f64::from(mic[lag + len].powi(2)) - f64::from(mic[lag].powi(2));
        }
        let lag = (from + best.1) as f64 - at as f64;
        (best.0 > 0.0).then_some(lag * 1000.0 / self.rate)
    }
}

#[derive(Clone, Default)]
pub struct State {
    /// The input is open and delivers.
    pub running: bool,
    /// Loudest sample of the reference and the microphone lately.
    pub levels: [f32; 2],
    pub hits: Vec<Hit>,
    pub error: Option<String>,
}

/// A check that is running. Ends when dropped.
pub struct Check {
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
}

fn lock(m: &Mutex<State>) -> MutexGuard<'_, State> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Check {
    pub fn start(device: String, inputs: [usize; 2]) -> std::io::Result<Check> {
        let state = Arc::new(Mutex::new(State::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (s, e) = (state.clone(), stop.clone());
        std::thread::Builder::new()
            .name("mae-check".into())
            .spawn(move || {
                if let Err(x) = listen(&device, inputs, &s, &e) {
                    lock(&s).error = Some(x);
                }
            })?;
        Ok(Check { state, stop })
    }

    pub fn state(&self) -> State {
        lock(&self.state).clone()
    }
}

impl Drop for Check {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

/// The inputs of this computer. Can take seconds.
pub fn inputs() -> Vec<Device> {
    let Ok(all) = cpal::default_host().devices() else {
        return Vec::new();
    };
    all.filter_map(|d| {
        let c = d.default_input_config().ok()?;
        Some(Device {
            name: d.name().ok()?,
            channels: usize::from(c.channels()),
        })
    })
    .collect()
}

type Part = Vec<[f32; 2]>;

fn listen(
    device: &str,
    inputs: [usize; 2],
    state: &Mutex<State>,
    stop: &AtomicBool,
) -> Result<(), String> {
    let text = |e: &dyn std::fmt::Display| e.to_string();
    let d = cpal::default_host()
        .devices()
        .map_err(|e| text(&e))?
        .find(|d| d.name().is_ok_and(|n| n == device) && d.default_input_config().is_ok())
        .ok_or_else(|| format!("{device} is not connected"))?;
    let c = d.default_input_config().map_err(|e| text(&e))?;
    let (tx, rx) = mpsc::channel();
    let stream = match c.sample_format() {
        cpal::SampleFormat::F32 => stream::<f32>(&d, &c.config(), inputs, tx),
        cpal::SampleFormat::I32 => stream::<i32>(&d, &c.config(), inputs, tx),
        cpal::SampleFormat::I16 => stream::<i16>(&d, &c.config(), inputs, tx),
        _ => return Err("the input has no format Maestro can use".into()),
    }
    .map_err(|e| text(&e))?;
    stream.play().map_err(|e| text(&e))?;
    let mut finder = Finder::new(c.sample_rate().0);
    while !stop.load(Relaxed) {
        let mut part: Part = match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(p) => p,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err("the input is gone".into()),
        };
        part.extend(rx.try_iter().flatten());
        finder.push(&part);
        let mut s = lock(state);
        s.running = true;
        for (i, l) in s.levels.iter_mut().enumerate() {
            *l = part.iter().fold(*l * 0.9, |m, x| m.max(x[i].abs()));
        }
        let have = s.hits.len();
        s.hits.extend_from_slice(&finder.hits[have..]);
    }
    Ok(())
}

fn stream<T: SizedSample>(
    d: &cpal::Device,
    c: &cpal::StreamConfig,
    inputs: [usize; 2],
    tx: mpsc::Sender<Part>,
) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    f32: FromSample<T>,
{
    use cpal::Sample;
    d.build_input_stream(
        c,
        {
            let n = usize::from(c.channels);
            move |x: &[T], _: &cpal::InputCallbackInfo| {
                let one = |f: &[T], i: usize| f.get(i).map_or(0.0, |s| f32::from_sample(*s));
                let part = x.chunks(n).map(|f| inputs.map(|i| one(f, i))).collect();
                let _ = tx.send(part);
            }
        },
        |e| tracing::error!("sync check: {e}"),
        None,
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use mae_core::show::ClickSound;

    /// Clicks every 700 ms; the microphone hears them later, quieter, upside
    /// down and in noise.
    fn run(late: impl Fn(usize) -> Option<usize>, count: usize) -> Finder {
        let click = crate::sound::click(ClickSound::Beep, 1.0, 16_000);
        let mut x = vec![[0f32; 2]; 11_200 * (count + 1)];
        let mut seed = 1u32;
        for s in &mut x {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            s[1] = (seed >> 16) as f32 / 65_536.0 * 0.02 - 0.01;
        }
        for i in 0..count {
            let at = 2000 + 11_200 * i;
            for (j, c) in click.iter().enumerate() {
                x[at + j][0] += c * 0.5;
                if let Some(l) = late(i) {
                    x[at + l + j][1] -= c * 0.1;
                }
            }
        }
        let mut f = Finder::new(16_000);
        x.chunks(777).for_each(|p| f.push(p));
        f
    }

    #[test]
    fn finds_delay_spread_and_drift() {
        // 180 ms, growing by 1 ms every click; the fourth is lost.
        let f = run(|i| (i != 3).then_some(2880 + 16 * i), 9);
        let s = summary(&f.hits);
        assert_eq!((s.heard, s.missed), (8, 1), "{:?}", f.hits);
        assert!((s.median - 185.0).abs() <= 1.1, "{s:?}");
        assert!(s.spread >= 4.0 && s.spread <= 6.0, "{s:?}");
        assert!((s.drift_per_min - 60.0 / 0.7).abs() < 2.0, "{s:?}");
    }

    #[test]
    fn silence_is_not_a_click() {
        let f = run(|_| None, 4);
        assert_eq!((summary(&f.hits).heard, f.hits.len()), (0, 4));
        assert_eq!(summary(&[]), Summary::default());
    }

    #[test]
    fn one_wrong_click_is_no_drift() {
        let hit = |i: u32| Hit {
            secs: f64::from(i),
            ms: Some(if i == 90 { -15.0 } else { 119.0 }),
        };
        let hits: Vec<_> = (0..100).map(hit).collect();
        assert!(summary(&hits).drift_per_min.abs() < 1e-6);
    }
}
