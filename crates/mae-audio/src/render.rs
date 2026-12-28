//! The audio thread's side. Nothing here allocates, frees, locks or waits.

use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::atomic::{fence, Ordering};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A stream that is ended fades out over this time.
const FADE_SECS: f32 = 0.005;

enum Cmd {
    /// Play interleaved stereo from here on outputs 1 and 2.
    Stream(Consumer<f32>),
    EndStream,
}

/// Written by the audio thread, read by the other side.
struct Shared {
    /// Frames rendered.
    clock: AtomicU64,
    /// Which frame of which stream is heard when (ns since `base`). Odd
    /// `turn`: just being written.
    base: Instant,
    turn: AtomicU32,
    of: AtomicU64,
    frame: AtomicU64,
    heard: AtomicU64,
    /// Frames of the stream played, and which stream (counted from 1).
    streamed: AtomicU64,
    stream: AtomicU64,
}

/// The control side.
pub struct Controller {
    tx: Producer<Cmd>,
    streams: Consumer<Consumer<f32>>,
    /// Streams sent.
    sent: u64,
    rate: f64,
    shared: Arc<Shared>,
}

impl Controller {
    /// Frames rendered: stands still when the device is gone.
    pub fn clock(&self) -> u64 {
        self.shared.clock.load(Relaxed)
    }

    /// Play a preview: interleaved stereo frames as they come. False: the
    /// audio thread takes no commands.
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

    /// Frames of the current stream handed to the device.
    pub fn streamed(&self) -> u64 {
        // Not those of the one before, until the audio thread has this one.
        match self.shared.stream.load(Ordering::Acquire) == self.sent {
            true => self.shared.streamed.load(Relaxed),
            false => 0,
        }
    }

    /// The frame of the current stream that is heard at `now`: what the
    /// device still holds back is not heard yet.
    pub fn heard(&self, now: Instant) -> f64 {
        let played = self.streamed() as f64;
        let Some((of, frame, at)) = self.stamped() else {
            return played;
        };
        if of != self.sent {
            return 0.0;
        }
        let since = match now.checked_duration_since(at) {
            Some(d) => d.as_secs_f64(),
            None => -at.duration_since(now).as_secs_f64(),
        };
        (frame as f64 + since * self.rate).clamp(0.0, played)
    }

    /// The last stamp: stream, frame, and when it is heard.
    fn stamped(&self) -> Option<(u64, u64, Instant)> {
        let s = &self.shared;
        for _ in 0..4 {
            let turn = s.turn.load(Ordering::Acquire);
            let (of, frame) = (s.of.load(Relaxed), s.frame.load(Relaxed));
            let ns = s.heard.load(Relaxed);
            fence(Ordering::Acquire);
            if turn > 0 && turn.is_multiple_of(2) && s.turn.load(Relaxed) == turn {
                return Some((of, frame, s.base + Duration::from_nanos(ns)));
            }
        }
        None
    }

    /// Free what the audio thread is done with.
    pub fn clean(&mut self) {
        while self.streams.pop().is_ok() {}
    }
}

pub struct Renderer {
    rx: Consumer<Cmd>,
    /// Streams that are over go back here to be freed elsewhere.
    streams: Producer<Consumer<f32>>,
    stream: Option<Consumer<f32>>,
    streamed: u64,
    stream_no: u64,
    /// The level of a stream that is being ended.
    level: f32,
    fading: bool,
    /// Less per frame while fading.
    fade: f32,
    clock: u64,
    shared: Arc<Shared>,
}

pub fn pair(rate: u32) -> (Controller, Renderer) {
    let (tx, rx) = RingBuffer::new(64);
    // Room for every stream the commands can bring, and the one playing.
    let (streams, back) = RingBuffer::new(128);
    let shared = Arc::new(Shared {
        clock: AtomicU64::new(0),
        base: Instant::now(),
        turn: AtomicU32::new(0),
        of: AtomicU64::new(0),
        frame: AtomicU64::new(0),
        heard: AtomicU64::new(0),
        streamed: AtomicU64::new(0),
        stream: AtomicU64::new(0),
    });
    let rate = rate.max(1);
    (
        Controller {
            tx,
            streams: back,
            sent: 0,
            rate: f64::from(rate),
            shared: shared.clone(),
        },
        Renderer {
            rx,
            streams,
            stream: None,
            streamed: 0,
            stream_no: 0,
            level: 1.0,
            fading: false,
            fade: 1.0 / (FADE_SECS * rate as f32),
            clock: 0,
            shared,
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
        s.of.store(self.stream_no, Relaxed);
        s.frame.store(self.streamed, Relaxed);
        s.heard.store(ns, Relaxed);
        s.turn.store(turn.wrapping_add(2), Ordering::Release);
    }

    /// Fill `out` (interleaved).
    pub fn render(&mut self, out: &mut [f32], channels: usize) {
        out.fill(0.0);
        while let Ok(c) = self.rx.pop() {
            match c {
                Cmd::Stream(c) => {
                    self.drop_stream();
                    self.stream = Some(c);
                    self.streamed = 0;
                    self.stream_no += 1;
                    self.level = 1.0;
                    self.fading = false;
                }
                Cmd::EndStream => self.fading = true,
            }
        }
        if channels > 0 {
            self.play_stream(out, channels);
            self.clock += (out.len() / channels) as u64;
        }
        self.shared.clock.store(self.clock, Relaxed);
        self.shared.streamed.store(self.streamed, Relaxed);
        self.shared.stream.store(self.stream_no, Ordering::Release);
    }

    /// The stream, on the first two outputs (one: both on it).
    fn play_stream(&mut self, out: &mut [f32], channels: usize) {
        let Some(c) = &mut self.stream else { return };
        let mut over = false;
        for frame in out.chunks_exact_mut(channels) {
            if self.fading {
                self.level -= self.fade;
            }
            if self.level <= 0.0 || c.slots() < 2 {
                over = self.fading;
                break;
            }
            let (Ok(l), Ok(r)) = (c.pop(), c.pop()) else {
                break;
            };
            let (l, r) = (l * self.level, r * self.level);
            match frame {
                [a, b, ..] => {
                    *a = l.clamp(-1.0, 1.0);
                    *b = r.clamp(-1.0, 1.0);
                }
                [a] => *a = ((l + r) * 0.5).clamp(-1.0, 1.0),
                [] => {}
            }
            self.streamed += 1;
        }
        if over {
            self.drop_stream();
        }
    }

    /// Hand the stream back to be freed elsewhere.
    fn drop_stream(&mut self) {
        if let Some(c) = self.stream.take() {
            if let Err(rtrb::PushError::Full(c)) = self.streams.push(c) {
                // Cannot happen; leaking it beats freeing it here.
                std::mem::forget(c);
            }
        }
    }
}
