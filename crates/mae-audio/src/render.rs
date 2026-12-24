//! The audio thread's side. Nothing here allocates, frees, locks or waits.

use crate::score::Score;
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::atomic::{fence, Ordering};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Samples worked on at a time.
const CHUNK: usize = 256;
const VOICES: usize = 32;
/// A song that is stopped fades out over this time.
const FADE_SECS: f32 = 0.005;

enum Cmd {
    /// The first click sounds at `start` of the output's clock.
    Play {
        score: Arc<Score>,
        start: i64,
    },
    Stop,
    /// Play interleaved stereo from here (a preview) on outputs 1 and 2.
    Stream(Consumer<f32>),
    EndStream,
}

/// Read and written from both sides.
pub struct Shared {
    /// Samples rendered.
    clock: AtomicU64,
    /// When which sample is heard: sample and ns since `base`. Odd `turn`:
    /// just being written.
    base: Instant,
    turn: AtomicU32,
    sample: AtomicU64,
    heard: AtomicU64,
    /// Per bus: a bit for every output it goes to, and its level.
    outs: [AtomicU64; 2],
    gains: [AtomicU32; 2],
    /// Frames of the stream played, and which stream (counted from 1).
    streamed: AtomicU64,
    stream: AtomicU64,
}

/// The control side.
pub struct Controller {
    tx: Producer<Cmd>,
    trash: Consumer<Arc<Score>>,
    streams: Consumer<Consumer<f32>>,
    /// Streams sent.
    sent: u64,
    shared: Arc<Shared>,
}

impl Controller {
    pub fn clock(&self) -> u64 {
        self.shared.clock.load(Relaxed)
    }

    /// A sample, and when it is heard.
    pub fn heard(&self) -> Option<(u64, Instant)> {
        let s = &self.shared;
        for _ in 0..4 {
            let turn = s.turn.load(Ordering::Acquire);
            let (sample, ns) = (s.sample.load(Relaxed), s.heard.load(Relaxed));
            fence(Ordering::Acquire);
            if turn > 0 && turn.is_multiple_of(2) && s.turn.load(Relaxed) == turn {
                return Some((sample, s.base + Duration::from_nanos(ns)));
            }
        }
        None
    }

    /// Replaces what is playing. False: the audio thread takes no commands.
    pub fn play(&mut self, score: Arc<Score>, start: i64) -> bool {
        self.clean();
        self.tx.push(Cmd::Play { score, start }).is_ok()
    }

    pub fn stop(&mut self) -> bool {
        self.clean();
        self.tx.push(Cmd::Stop).is_ok()
    }

    /// Outputs and level of the click (0) and the announcements (1).
    pub fn set_bus(&self, bus: usize, outs: &[u16], gain: f32) {
        let mask = outs
            .iter()
            .filter(|o| **o < 64)
            .fold(0u64, |m, o| m | 1 << o);
        if let (Some(o), Some(g)) = (self.shared.outs.get(bus), self.shared.gains.get(bus)) {
            o.store(mask, Relaxed);
            g.store(gain.to_bits(), Relaxed);
        }
    }

    /// Play a preview: interleaved stereo frames as they come.
    pub fn stream(&mut self, c: Consumer<f32>) -> bool {
        self.clean();
        let ok = self.tx.push(Cmd::Stream(c)).is_ok();
        self.sent += u64::from(ok);
        ok
    }

    pub fn end_stream(&mut self) -> bool {
        self.clean();
        self.tx.push(Cmd::EndStream).is_ok()
    }

    /// Frames of the current stream played.
    pub fn streamed(&self) -> u64 {
        // Not those of the one before, until the audio thread has this one.
        match self.shared.stream.load(Ordering::Acquire) == self.sent {
            true => self.shared.streamed.load(Relaxed),
            false => 0,
        }
    }

    /// Free what the audio thread is done with.
    pub fn clean(&mut self) {
        while self.trash.pop().is_ok() {}
        while self.streams.pop().is_ok() {}
    }
}

#[derive(Clone, Copy, Default)]
struct Voice {
    on: bool,
    /// Which deck's score it belongs to.
    deck: usize,
    sound: usize,
    bus: usize,
    gain: f32,
    /// Next sample of the sound.
    pos: usize,
    /// Samples of this chunk to leave out first.
    skip: usize,
}

/// A song being played, or fading out.
struct Deck {
    score: Option<Arc<Score>>,
    start: i64,
    next: usize,
    level: f32,
    fading: bool,
}

impl Deck {
    const EMPTY: Deck = Deck {
        score: None,
        start: 0,
        next: 0,
        level: 0.0,
        fading: false,
    };
}

pub struct Renderer {
    rx: Consumer<Cmd>,
    trash: Producer<Arc<Score>>,
    streams: Producer<Consumer<f32>>,
    stream: Option<Consumer<f32>>,
    streamed: u64,
    stream_no: u64,
    shared: Arc<Shared>,
    clock: u64,
    fade: f32,
    decks: [Deck; 2],
    current: usize,
    voices: [Voice; VOICES],
    bus: [[f32; CHUNK]; 2],
    gains: [f32; 2],
}

pub fn pair(rate: u32) -> (Controller, Renderer) {
    let (tx, rx) = RingBuffer::new(64);
    // Room for every score the commands can bring, and the two playing.
    let (trash, back) = RingBuffer::new(256);
    let (streams, streams_back) = RingBuffer::new(64);
    let shared = Arc::new(Shared {
        clock: AtomicU64::new(0),
        base: Instant::now(),
        turn: AtomicU32::new(0),
        sample: AtomicU64::new(0),
        heard: AtomicU64::new(0),
        outs: [AtomicU64::new(0), AtomicU64::new(0)],
        gains: [AtomicU32::new(0), AtomicU32::new(0)],
        streamed: AtomicU64::new(0),
        stream: AtomicU64::new(0),
    });
    (
        Controller {
            tx,
            trash: back,
            streams: streams_back,
            sent: 0,
            shared: shared.clone(),
        },
        Renderer {
            rx,
            trash,
            streams,
            stream: None,
            streamed: 0,
            stream_no: 0,
            shared,
            clock: 0,
            fade: 1.0 / (FADE_SECS * rate as f32),
            decks: [Deck::EMPTY, Deck::EMPTY],
            current: 0,
            voices: [Voice::default(); VOICES],
            bus: [[0.0; CHUNK]; 2],
            gains: [0.0; 2],
        },
    )
}

impl Renderer {
    /// What is rendered next is heard after `latency`.
    pub fn stamp(&mut self, latency: Duration) {
        let s = &self.shared;
        let ns = (s.base.elapsed() + latency).as_nanos() as u64;
        let turn = s.turn.load(Relaxed);
        s.turn.store(turn.wrapping_add(1), Relaxed);
        fence(Ordering::Release);
        s.sample.store(self.clock, Relaxed);
        s.heard.store(ns, Relaxed);
        s.turn.store(turn.wrapping_add(2), Ordering::Release);
    }

    /// Fill `out` (interleaved).
    pub fn render(&mut self, out: &mut [f32], channels: usize) {
        out.fill(0.0);
        while let Ok(c) = self.rx.pop() {
            let cur = self.current;
            match c {
                Cmd::Stream(c) => {
                    self.drop_stream();
                    self.stream = Some(c);
                    self.streamed = 0;
                    self.stream_no += 1;
                }
                Cmd::EndStream => self.drop_stream(),
                Cmd::Stop => self.fade_out(cur),
                Cmd::Play { score, start } => {
                    self.fade_out(cur);
                    self.current = 1 - cur;
                    self.empty(1 - cur);
                    let now = self.clock as i64 - start;
                    if let Some(d) = self.decks.get_mut(1 - cur) {
                        d.next = score.hits.partition_point(|h| (h.at as i64) < now);
                        d.score = Some(score);
                        d.start = start;
                        d.level = 1.0;
                        d.fading = false;
                    }
                }
            }
        }
        if channels > 0 {
            for chunk in out.chunks_mut(CHUNK * channels) {
                self.chunk(chunk, channels);
            }
            self.play_stream(out, channels);
        }
        self.shared.clock.store(self.clock, Relaxed);
        self.shared.streamed.store(self.streamed, Relaxed);
        self.shared.stream.store(self.stream_no, Ordering::Release);
    }

    /// The preview, on the first two outputs (one: both on it).
    fn play_stream(&mut self, out: &mut [f32], channels: usize) {
        let Some(c) = &mut self.stream else { return };
        for frame in out.chunks_exact_mut(channels) {
            if c.slots() < 2 {
                break;
            }
            let (Ok(l), Ok(r)) = (c.pop(), c.pop()) else {
                break;
            };
            match frame {
                [a, b, ..] => {
                    *a = (*a + l).clamp(-1.0, 1.0);
                    *b = (*b + r).clamp(-1.0, 1.0);
                }
                [a] => *a = (*a + (l + r) * 0.5).clamp(-1.0, 1.0),
                [] => {}
            }
            self.streamed += 1;
        }
    }

    /// Hand the stream back to be freed elsewhere.
    fn drop_stream(&mut self) {
        if let Some(c) = self.stream.take() {
            if let Err(rtrb::PushError::Full(c)) = self.streams.push(c) {
                std::mem::forget(c);
            }
        }
    }

    fn fade_out(&mut self, deck: usize) {
        if let Some(d) = self.decks.get_mut(deck) {
            d.fading = true;
        }
    }

    /// Silence a deck and hand its score back to be freed elsewhere.
    fn empty(&mut self, deck: usize) {
        for v in &mut self.voices {
            if v.deck == deck {
                v.on = false;
            }
        }
        if let Some(s) = self.decks.get_mut(deck).and_then(|d| d.score.take()) {
            if let Err(rtrb::PushError::Full(s)) = self.trash.push(s) {
                // Cannot happen; leaking it beats freeing it here.
                std::mem::forget(s);
            }
        }
    }

    fn chunk(&mut self, out: &mut [f32], channels: usize) {
        let n = out.len() / channels;
        let end = self.clock as i64 + n as i64;
        for b in &mut self.bus {
            b.fill(0.0);
        }
        // Sounds that start in this chunk.
        for (i, d) in self.decks.iter_mut().enumerate() {
            let Some(score) = d.score.as_ref().filter(|_| !d.fading) else {
                continue;
            };
            while let Some(h) = score.hits.get(d.next) {
                let at = d.start.saturating_add(h.at as i64);
                if at >= end {
                    break;
                }
                d.next += 1;
                let slot = self.voices.iter().position(|v| !v.on).unwrap_or(0);
                if let Some(v) = self.voices.get_mut(slot) {
                    *v = Voice {
                        on: true,
                        deck: i,
                        sound: h.sound,
                        bus: h.bus as usize,
                        gain: h.gain,
                        pos: 0,
                        skip: (at - self.clock as i64).max(0) as usize,
                    };
                }
            }
        }
        for v in self.voices.iter_mut().filter(|v| v.on) {
            let Some(d) = self.decks.get(v.deck) else {
                continue;
            };
            let sound = d.score.as_ref().and_then(|s| s.sounds.get(v.sound));
            let (Some(sound), Some(bus)) = (sound, self.bus.get_mut(v.bus)) else {
                v.on = false;
                continue;
            };
            let rest = sound.get(v.pos..).unwrap_or_default();
            for (i, (o, x)) in (v.skip..).zip(bus[..n].iter_mut().skip(v.skip).zip(rest)) {
                let level = if d.fading {
                    (d.level - self.fade * i as f32).max(0.0)
                } else {
                    d.level
                };
                *o += x * v.gain * level;
            }
            v.pos += n.saturating_sub(v.skip);
            v.skip = 0;
            v.on = v.pos < sound.len();
        }
        for i in 0..2 {
            let done = self.decks.get_mut(i).is_some_and(|d| {
                if d.fading && d.score.is_some() {
                    d.level -= self.fade * n as f32;
                }
                d.fading && d.level <= 0.0 && d.score.is_some()
            });
            if done {
                self.empty(i);
            }
        }
        for (b, bus) in self.bus.iter().enumerate() {
            let mask = self.shared.outs.get(b).map_or(0, |o| o.load(Relaxed));
            let to = self
                .shared
                .gains
                .get(b)
                .map_or(0.0, |g| f32::from_bits(g.load(Relaxed)));
            let Some(g) = self.gains.get_mut(b) else {
                continue;
            };
            let step = (to - *g) / n.max(1) as f32;
            for (frame, x) in out.chunks_exact_mut(channels).zip(bus) {
                *g += step;
                if *x == 0.0 {
                    continue;
                }
                for (c, o) in frame.iter_mut().enumerate().take(64) {
                    if mask >> c & 1 == 1 {
                        *o = (*o + x * *g).clamp(-1.0, 1.0);
                    }
                }
            }
            *g = to;
        }
        self.clock = end as u64;
    }
}
