//! Songs into channels, sample-exact and not in real time: the click, the
//! announcements and the stems, as an export or a preview lays them out.

use crate::decode::Stream;
use crate::score::{Bus, Score};
use mae_core::export::{Channel, Content, Side};
use std::path::PathBuf;
use std::sync::Arc;

/// Frames rendered at a time.
pub const BLOCK: usize = 16_384;

/// A stem of a part, ready to be read.
#[derive(Clone, Debug)]
pub struct StemIn {
    pub path: PathBuf,
    pub role: String,
    pub gain: f32,
    /// First frame, from the start of its part.
    pub start: u64,
}

/// A song placed in the output.
#[derive(Clone, Debug)]
pub struct Part {
    pub score: Arc<Score>,
    pub stems: Vec<StemIn>,
    /// Where the song's time 0 is in the output, in frames.
    pub at: u64,
    /// Frames it lasts; nothing of it sounds after.
    pub len: u64,
}

/// What a channel takes in.
#[derive(Clone, Copy, Debug, Default)]
struct Takes {
    click: bool,
    cues: bool,
}

fn takes(c: &Content) -> Takes {
    match c {
        Content::Click => Takes {
            click: true,
            cues: false,
        },
        Content::Cues => Takes {
            click: false,
            cues: true,
        },
        Content::ClickCues => Takes {
            click: true,
            cues: true,
        },
        _ => Takes::default(),
    }
}

/// Does a channel play this stem, and which side of it.
fn stem_side(c: &Content, role: &str) -> Option<Side> {
    match c {
        Content::Stems {
            role: r,
            side,
            no_click,
        } => {
            let (r, role) = (r.trim(), role.trim());
            let plays = match r {
                "" => !(*no_click && role.eq_ignore_ascii_case("click")),
                r => r.eq_ignore_ascii_case(role),
            };
            plays.then_some(*side)
        }
        _ => None,
    }
}

/// An open stem: its reader and its place.
struct Open {
    stream: Stream,
    /// First frame in the output.
    start: u64,
    /// Frames of the part after which it is cut.
    end: u64,
    gain: f32,
    role: String,
    /// For messages.
    file: String,
    done: bool,
}

/// Renders the parts block by block.
pub struct Bounce {
    channels: Vec<Channel>,
    takes: Vec<Takes>,
    gains: Vec<f32>,
    rate: u32,
    parts: Vec<Part>,
    /// Stems not opened yet: (part, stem).
    waiting: Vec<(usize, usize)>,
    open: Vec<Open>,
    /// Next output frame.
    pos: u64,
    pub len: u64,
    scratch: Vec<f32>,
    /// Stems that could not be read.
    pub problems: Vec<String>,
}

impl Bounce {
    pub fn new(channels: Vec<Channel>, rate: u32, parts: Vec<Part>) -> Bounce {
        let len = parts.iter().map(|p| p.at + p.len).max().unwrap_or(0);
        let mut waiting: Vec<(usize, usize)> = parts
            .iter()
            .enumerate()
            .flat_map(|(i, p)| (0..p.stems.len()).map(move |j| (i, j)))
            .collect();
        // Latest first: they are popped from the end.
        waiting.sort_by_key(|&(i, j)| std::cmp::Reverse(parts[i].at + parts[i].stems[j].start));
        Bounce {
            takes: channels.iter().map(|c| takes(&c.content)).collect(),
            gains: channels.iter().map(|c| crate::gain(c.gain_db)).collect(),
            channels,
            rate,
            parts,
            waiting,
            open: Vec::new(),
            pos: 0,
            len,
            scratch: Vec::new(),
            problems: Vec::new(),
        }
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn channels(&self) -> usize {
        self.channels.len()
    }

    pub fn position(&self) -> u64 {
        self.pos
    }

    /// Skip ahead to `frame` (for a preview from the middle).
    pub fn seek(&mut self, frame: u64) {
        if self.open.is_empty() {
            // Clicks are found by their place, stems skip when they open.
            self.pos = self.pos.max(frame.min(self.len));
            return;
        }
        while self.pos + (BLOCK as u64) < frame {
            let mut out = Vec::new();
            if self.render(&mut out, BLOCK.min((frame - self.pos) as usize), false) == 0 {
                break;
            }
        }
        if self.pos < frame {
            let mut out = Vec::new();
            self.render(&mut out, (frame - self.pos) as usize, false);
        }
    }

    /// The next frames, planar (`out[channel]`), at most `frames`; 0 at the end.
    pub fn next(&mut self, out: &mut Vec<Vec<f32>>, frames: usize) -> usize {
        self.render(out, frames, true)
    }

    fn render(&mut self, out: &mut Vec<Vec<f32>>, frames: usize, keep: bool) -> usize {
        let n = (self.len.saturating_sub(self.pos)).min(frames as u64) as usize;
        let chs = self.channels.len();
        out.resize_with(chs, Vec::new);
        for o in out.iter_mut() {
            o.clear();
            o.resize(if keep { n } else { 0 }, 0.0);
        }
        if n == 0 {
            return 0;
        }
        let (b0, b1) = (self.pos, self.pos + n as u64);
        if keep {
            self.hits(out, b0, b1);
        }
        self.stems(out, b0, b1, keep);
        if keep {
            for (o, g) in out.iter_mut().zip(&self.gains) {
                if *g != 1.0 {
                    o.iter_mut().for_each(|s| *s *= g);
                }
            }
        }
        self.pos = b1;
        n
    }

    /// Clicks and announcements sounding in [b0, b1).
    fn hits(&self, out: &mut [Vec<f32>], b0: u64, b1: u64) {
        for part in &self.parts {
            let end = part.at + part.len;
            if part.at >= b1 || end <= b0 {
                continue;
            }
            let longest = part.score.sounds.iter().map(|s| s.len()).max().unwrap_or(0) as u64;
            let from = part
                .score
                .hits
                .partition_point(|h| part.at + h.at + longest <= b0);
            for h in &part.score.hits[from..] {
                let start = part.at + h.at;
                if start >= b1 {
                    break;
                }
                let Some(sound) = part.score.sounds.get(h.sound) else {
                    continue;
                };
                for (ch, t) in self.takes.iter().enumerate() {
                    let wanted = match h.bus {
                        Bus::Click => t.click,
                        Bus::Say => t.cues,
                    };
                    if !wanted {
                        continue;
                    }
                    let o = &mut out[ch];
                    let a = start.max(b0);
                    let b = (start + sound.len() as u64).min(b1).min(end);
                    for f in a..b {
                        o[(f - b0) as usize] += sound[(f - start) as usize] * h.gain;
                    }
                }
            }
        }
    }

    fn stems(&mut self, out: &mut [Vec<f32>], b0: u64, b1: u64, keep: bool) {
        // Open what starts before the block ends.
        while let Some(&(i, j)) = self.waiting.last() {
            let (part, st) = (&self.parts[i], &self.parts[i].stems[j]);
            let start = part.at + st.start;
            if start >= b1 {
                break;
            }
            self.waiting.pop();
            let end = part.at + part.len;
            match Stream::open(&st.path, self.rate) {
                Ok(mut stream) => {
                    // Starting late (a seek): skip what is over.
                    let skip = b0.saturating_sub(start);
                    if skip > 0 {
                        if let Err(e) = stream.skip(skip as usize) {
                            self.problems.push(format!("{}: {e}", st.path.display()));
                            continue;
                        }
                    }
                    self.open.push(Open {
                        stream,
                        start: start.max(b0),
                        end,
                        gain: st.gain,
                        role: st.role.clone(),
                        file: st.path.display().to_string(),
                        done: false,
                    });
                }
                Err(e) => self.problems.push(format!("{}: {e}", st.path.display())),
            }
        }
        for o in &mut self.open {
            if o.done || o.start >= b1 {
                continue;
            }
            let a = o.start.max(b0);
            let b = b1.min(o.end);
            if b <= a {
                o.done = o.end <= b0;
                continue;
            }
            let want = (b - a) as usize;
            self.scratch.clear();
            let got = match o.stream.read(want, &mut self.scratch) {
                Ok(n) => n,
                Err(e) => {
                    self.problems.push(format!("{}: {e}", o.file));
                    o.done = true;
                    continue;
                }
            };
            if got < want {
                o.done = true;
            }
            o.start = a + got as u64;
            if !keep {
                continue;
            }
            let sc = o.stream.channels.max(1);
            for (ch, c) in self.channels.iter().enumerate() {
                let Some(side) = stem_side(&c.content, &o.role) else {
                    continue;
                };
                let dst = &mut out[ch][(a - b0) as usize..];
                for (k, frame) in self.scratch.chunks(sc).take(got).enumerate() {
                    let v = match (side, sc) {
                        (_, 1) => frame[0],
                        (Side::Left, _) => frame[0],
                        (Side::Right, _) => frame[1],
                        (Side::Both, _) => frame.iter().sum::<f32>() / sc as f32,
                    };
                    dst[k] += v * o.gain;
                }
            }
        }
        self.open.retain(|o| !o.done);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::score::Hit;

    fn score(hits: &[(u64, Bus)]) -> Arc<Score> {
        Arc::new(Score {
            hits: hits
                .iter()
                .map(|&(at, bus)| Hit {
                    at,
                    sound: usize::from(bus == Bus::Say),
                    bus,
                    gain: 0.5,
                })
                .collect(),
            sounds: vec![Arc::new(vec![1.0; 10]), Arc::new(vec![-1.0; 30])],
            end: 0,
        })
    }

    fn channels(c: &[Content]) -> Vec<Channel> {
        c.iter()
            .map(|c| Channel {
                name: String::new(),
                content: c.clone(),
                gain_db: 0.0,
            })
            .collect()
    }

    fn all(b: &mut Bounce, block: usize) -> Vec<Vec<f32>> {
        let mut acc = vec![Vec::new(); b.channels()];
        let mut out = Vec::new();
        while b.next(&mut out, block) > 0 {
            for (a, o) in acc.iter_mut().zip(&out) {
                a.extend_from_slice(o);
            }
        }
        acc
    }

    #[test]
    fn clicks_and_cues_go_where_they_belong() {
        let parts = vec![
            Part {
                score: score(&[(0, Bus::Click), (100, Bus::Say), (995, Bus::Click)]),
                stems: Vec::new(),
                at: 7,
                len: 1000,
            },
            Part {
                score: score(&[(0, Bus::Click)]),
                stems: Vec::new(),
                at: 1500,
                len: 20,
            },
        ];
        for block in [1, 13, 4096] {
            let mut b = Bounce::new(
                channels(&[
                    Content::Click,
                    Content::Cues,
                    Content::ClickCues,
                    Content::Silence,
                ]),
                48_000,
                parts.clone(),
            );
            let x = all(&mut b, block);
            assert_eq!(x[0].len(), 1520);
            let ones = |v: &Vec<f32>, want: f32| {
                v.iter()
                    .enumerate()
                    .filter(|(_, s)| **s == want)
                    .map(|(i, _)| i)
                    .collect::<Vec<_>>()
            };
            let click: Vec<usize> = (7..17).chain(1002..1007).chain(1500..1510).collect();
            assert_eq!(ones(&x[0], 0.5), click, "cut at the end of its part");
            assert_eq!(ones(&x[1], -0.5), (107..137).collect::<Vec<_>>());
            assert_eq!(
                ones(&x[2], 0.5).len() + ones(&x[2], -0.5).len(),
                15 + 10 + 30
            );
            assert!(x[3].iter().all(|s| *s == 0.0));
        }
    }

    #[test]
    fn stems_land_on_their_frame_and_side() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pads.wav");
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 48_000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut w = hound::WavWriter::create(&path, spec).unwrap();
        for i in 0..1000 {
            w.write_sample(i as f32 / 1000.0).unwrap();
            w.write_sample(-0.25f32).unwrap();
        }
        w.finalize().unwrap();
        let stem = StemIn {
            path: path.clone(),
            role: "Pads".into(),
            gain: 2.0,
            start: 50,
        };
        let part = Part {
            score: score(&[]),
            stems: vec![
                stem.clone(),
                StemIn {
                    path: dir.path().join("gone.wav"),
                    ..stem
                },
            ],
            at: 100,
            len: 900,
        };
        let stems = |role: &str, side| Content::Stems {
            role: role.into(),
            side,
            no_click: false,
        };
        let no_click = Content::Stems {
            role: String::new(),
            side: Side::Both,
            no_click: true,
        };
        assert_eq!(stem_side(&no_click, " click "), None);
        assert_eq!(stem_side(&no_click, "Clicks"), Some(Side::Both));
        assert_eq!(stem_side(&stems("", Side::Both), "Click"), Some(Side::Both));
        assert_eq!(
            stem_side(&stems("Click", Side::Both), "click"),
            Some(Side::Both)
        );
        let chs = channels(&[
            stems("pads", Side::Left),
            stems("", Side::Right),
            stems("Pads", Side::Both),
            stems("BV", Side::Both),
        ]);
        for block in [7, 4096] {
            let mut b = Bounce::new(chs.clone(), 48_000, vec![part.clone()]);
            let x = all(&mut b, block);
            assert_eq!(b.problems.len(), 1, "the missing file is named");
            assert_eq!(x[0].len(), 1000);
            assert_eq!(x[0][149], 0.0);
            assert_eq!(x[0][150], 0.0);
            assert!((x[0][151] - 0.002).abs() < 1e-6);
            // Cut at the end of the part (frame 1000): 850 frames of the file.
            assert!((x[0][999] - 2.0 * 849.0 / 1000.0).abs() < 1e-6);
            assert!((x[1][500] + 0.5).abs() < 1e-6);
            assert!((x[2][151] - (0.001 - 0.25)).abs() < 1e-6);
            assert!(x[3].iter().all(|s| *s == 0.0));
        }
        // From the middle.
        let mut b = Bounce::new(chs, 48_000, vec![part]);
        b.seek(600);
        let mut out = Vec::new();
        b.next(&mut out, 10);
        assert!((out[0][0] - 2.0 * 450.0 / 1000.0).abs() < 1e-6);
    }
}
