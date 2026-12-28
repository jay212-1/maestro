//! Listening to a song in the editor: its audio with the click and cues,
//! bounced a little ahead on a thread of its own and played as a stream.

use crate::bounce::{Bounce, Part};
use mae_core::export::{Channel, Content, Side};
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Frames bounced at a time.
const STEP: usize = 1024;

/// A preview that is being fed.
pub struct Feed {
    stop: Arc<AtomicBool>,
    over: Arc<AtomicBool>,
    /// Frames it plays, from where it started.
    pub frames: u64,
}

impl Feed {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// Nothing more is coming: all of it is on its way, or it broke down.
    pub fn over(&self) -> bool {
        self.over.load(Ordering::Relaxed)
    }
}

/// Says that the feeding thread has ended, however it ended.
struct Ended(Arc<AtomicBool>);

impl Drop for Ended {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Start feeding `part` from frame `from` at `rate`. The consumer goes to
/// the audio thread.
pub fn start(
    part: Part,
    rate: u32,
    from: u64,
    click: f32,
    audio: f32,
) -> std::io::Result<(Consumer<f32>, Feed)> {
    let stems = |side| Content::Stems {
        role: String::new(),
        side,
        no_click: false,
    };
    let ch = |content| Channel {
        name: String::new(),
        content,
        gain_db: 0.0,
    };
    let mut b = Bounce::new(
        vec![
            ch(stems(Side::Left)),
            ch(stems(Side::Right)),
            ch(Content::ClickCues),
        ],
        rate,
        vec![part],
    );
    let frames = b.len.saturating_sub(from);
    // Half a second ahead.
    let (tx, rx) = RingBuffer::new(rate as usize);
    let stop = Arc::new(AtomicBool::new(false));
    let s = stop.clone();
    let over = Arc::new(AtomicBool::new(false));
    let ended = Ended(over.clone());
    std::thread::Builder::new()
        .name("preview".into())
        .spawn(move || {
            let _ended = ended;
            // Opening the stems reads what is before `from`: not on the
            // caller's time.
            b.seek(from);
            feed(b, tx, &s, click, audio);
        })?;
    Ok((rx, Feed { stop, over, frames }))
}

fn feed(mut b: Bounce, mut tx: Producer<f32>, stop: &AtomicBool, click: f32, audio: f32) {
    let mut out = Vec::new();
    let mut ready: Vec<f32> = Vec::with_capacity(STEP * 2);
    loop {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        if ready.is_empty() {
            let n = b.next(&mut out, STEP);
            if n == 0 {
                return;
            }
            let (l, r, k) = (&out[0][..n], &out[1][..n], &out[2][..n]);
            for ((l, r), k) in l.iter().zip(r).zip(k) {
                ready.push(l * audio + k * click);
                ready.push(r * audio + k * click);
            }
        }
        let room = tx.slots() & !1;
        if room == 0 {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }
        let n = room.min(ready.len());
        for s in ready.drain(..n) {
            if tx.push(s).is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::score::{Bus, Hit, Score};

    #[test]
    fn the_stream_brings_the_click_from_where_it_starts() {
        let score = Score {
            hits: vec![
                Hit {
                    at: 100,
                    sound: 0,
                    bus: Bus::Click,
                    gain: 1.0,
                },
                Hit {
                    at: 5000,
                    sound: 0,
                    bus: Bus::Click,
                    gain: 1.0,
                },
            ],
            sounds: vec![Arc::new(vec![0.5; 4])],
            end: 6000,
        };
        let part = Part {
            score: Arc::new(score),
            stems: Vec::new(),
            at: 0,
            len: 6000,
        };
        let (mut rx, feed) = start(part, 48_000, 4000, 0.5, 1.0).unwrap();
        assert_eq!(feed.frames, 2000);
        let mut got = Vec::new();
        let end = std::time::Instant::now() + Duration::from_secs(5);
        while got.len() < 4000 && std::time::Instant::now() < end {
            match rx.pop() {
                Ok(s) => got.push(s),
                Err(_) => std::thread::sleep(Duration::from_millis(1)),
            }
        }
        assert_eq!(got.len(), 4000);
        let loud: Vec<usize> = (0..2000).filter(|f| got[2 * f] != 0.0).collect();
        assert_eq!(loud, [1000, 1001, 1002, 1003]);
        assert_eq!(got[2000], 0.25);
        assert_eq!(got[2001], 0.25);
        while !feed.over() && std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(feed.over());
    }
}
