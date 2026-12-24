//! Finding a song's tempo in its audio (beside the window), and putting
//! what was found into the song: the tempo map, the beats and bar 1.

use crate::app::App;
use crate::app_stems::resolve;
use crate::theme;
use mae_core::show::{Id, Song, Tempo};
use mae_tempo::{Analysis, Mode};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::Arc;

/// Rate the audio is analysed at.
const RATE: u32 = 44_100;
/// Longest audio analysed.
const MAX_SECS: f64 = 1800.0;

/// A detection running.
pub(crate) struct TempoJob {
    pub(crate) song: Id,
    /// The show it is in: ids are only unique there.
    show: PathBuf,
    cancel: Arc<AtomicBool>,
    /// 0..1 as f32 bits.
    progress: Arc<AtomicU32>,
    rx: mpsc::Receiver<Result<Found, String>>,
}

impl TempoJob {
    pub(crate) fn progress(&self) -> f32 {
        f32::from_bits(self.progress.load(Ordering::Relaxed))
    }
}

/// What was found, with the audio second of the analysed sound's start.
pub(crate) struct Found {
    analysis: Analysis,
    offset: f64,
}

/// A file to analyse and where it starts in the song's audio.
struct Source {
    path: PathBuf,
    offset: f64,
    gain: f32,
}

/// The files the tempo is found in.
fn sources(song: &Song, dir: &Path) -> (Vec<Source>, Mode) {
    let pick: Vec<_> = match song
        .analyze
        .and_then(|a| song.stems.iter().find(|s| s.id == a))
    {
        Some(s) => vec![s],
        None => song.stems.iter().filter(|s| !s.mute).collect(),
    };
    let click = pick.len() == 1 && pick[0].role.eq_ignore_ascii_case("click");
    let out = pick
        .iter()
        .map(|s| Source {
            path: resolve(dir, &s.file),
            offset: s.offset_secs,
            gain: 10f32.powf(s.gain_db / 20.0),
        })
        .collect();
    (out, if click { Mode::Click } else { Mode::Grid })
}

/// Decode, mix and analyse.
fn work(
    sources: Vec<Source>,
    mode: Mode,
    cancel: &AtomicBool,
    progress: &AtomicU32,
) -> Result<Found, String> {
    let set = |p: f32| progress.store(p.to_bits(), Ordering::Relaxed);
    let start = sources.iter().map(|s| s.offset).fold(0.0, f64::min);
    let mut mix: Vec<f32> = Vec::new();
    let n = sources.len().max(1);
    for (k, s) in sources.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(String::new());
        }
        // Piece by piece, mixed to one channel at once: a long file in many
        // channels never sits in memory as a whole.
        let mut stream = mae_audio::decode::Stream::open(&s.path, RATE)?;
        let channels = stream.channels.max(1);
        let g = s.gain / channels as f32;
        let most = (MAX_SECS * f64::from(RATE)) as usize;
        let mut at = ((s.offset - start) * f64::from(RATE)).round().max(0.0) as usize;
        let mut piece = Vec::new();
        let mut read = 0;
        while read < most {
            if cancel.load(Ordering::Relaxed) {
                return Err(String::new());
            }
            piece.clear();
            let got = stream.read(65_536.min(most - read), &mut piece)?;
            if got == 0 {
                break;
            }
            let frames = piece.len() / channels;
            if mix.len() < at + frames {
                mix.resize(at + frames, 0.0);
            }
            for (o, f) in mix[at..].iter_mut().zip(piece.chunks_exact(channels)) {
                *o += f.iter().sum::<f32>() * g;
            }
            at += frames;
            read += frames;
        }
        set(0.3 * (k + 1) as f32 / n as f32);
    }
    if mix.is_empty() {
        return Err("no audio to find the tempo in".into());
    }
    let analysis = mae_tempo::analyze(&mix, RATE, mode, cancel, &mut |p| set(0.3 + 0.7 * p))
        .map_err(|_| String::new())?;
    Ok(Found {
        analysis,
        offset: start,
    })
}

/// The tempo map, beats and bar 1 from what was found. Err: nothing usable.
pub(crate) fn apply(song: &mut Song, a: &Analysis, offset: f64) -> Result<(), String> {
    let one = a.bar_one;
    if a.beats.len() < one + 2 {
        return Err("No beat found in the audio".into());
    }
    let m = a.meter.clamp(2, 12);
    let beats: Vec<f64> = a.beats.iter().map(|b| b + offset).collect();
    // The sections, starting on whole bars from bar 1.
    let mut tempo: Vec<Tempo> = Vec::new();
    let mut starts: Vec<usize> = Vec::new();
    for s in &a.sections {
        let bar = match s.start_beat <= one {
            true => 1,
            false => ((s.start_beat - one) as f64 / f64::from(m)).round() as u32 + 1,
        };
        let entry = Tempo {
            bar,
            bpm: s.bpm,
            beats: m,
            unit: 4,
            ramp: s.ramp,
        };
        match tempo.last_mut() {
            Some(t) if t.bar == bar => *t = entry,
            _ => tempo.push(entry),
        }
        starts.push(one + (bar as usize - 1) * m as usize);
        starts.dedup();
    }
    if tempo.is_empty() {
        let n = beats.len() - one - 1;
        tempo.push(Tempo {
            bar: 1,
            bpm: 60.0 * n as f64 / (beats[beats.len() - 1] - beats[one]),
            beats: m,
            unit: 4,
            ramp: false,
        });
        starts.push(one);
    }
    // A steady section lasts exactly as long as its beats did: the grid
    // stays on the music to its end instead of drifting.
    for (i, t) in tempo.iter_mut().enumerate() {
        let from = starts[i];
        let to = starts.get(i + 1).copied().unwrap_or(beats.len() - 1);
        if !t.ramp && to > from && to < beats.len() {
            t.bpm = 60.0 * (to - from) as f64 / (beats[to] - beats[from]);
        }
        t.bpm = t.bpm.clamp(20.0, 400.0);
    }
    song.tempo = tempo;
    song.start_secs = beats[one];
    song.beats = beats[one..].to_vec();
    song.bars = (song.beats.len() as u32).div_ceil(m);
    Ok(())
}

/// Bar 1 on the beat (or, without beats, the moment) nearest `at` seconds of
/// the audio.
pub(crate) fn bar_one_here(song: &mut Song, at: f64) {
    let nearest = song
        .beats
        .iter()
        .enumerate()
        .min_by(|a, b| (a.1 - at).abs().total_cmp(&(b.1 - at).abs()))
        .map(|(i, t)| (i, *t));
    match nearest {
        Some((i, t)) if (t - at).abs() < 0.3 => {
            song.start_secs = t;
            song.beats.drain(..i);
        }
        _ => song.start_secs = at.max(0.0),
    }
}

impl App {
    /// Find the tempo of the song being edited.
    pub(crate) fn detect_tempo(&mut self) {
        if self.tempo_job.is_some() {
            return;
        }
        let Some(dir) = self
            .doc
            .as_ref()
            .and_then(|d| d.path.parent())
            .map(Path::to_path_buf)
        else {
            return;
        };
        let id = self.edit;
        let Some(song) = self
            .doc
            .as_ref()
            .and_then(|d| d.show.songs.iter().find(|s| Some(s.id) == id))
        else {
            return;
        };
        let (sources, mode) = sources(song, &dir);
        let show = self
            .doc
            .as_ref()
            .map(|d| d.path.clone())
            .unwrap_or_default();
        if sources.is_empty() {
            self.say("Add the song's audio first".into(), theme::WARN);
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(AtomicU32::new(0));
        let (tx, rx) = mpsc::channel();
        let (c, p, ctx) = (cancel.clone(), progress.clone(), self.ctx.clone());
        let spawned = std::thread::Builder::new()
            .name("mae-tempo".into())
            .spawn(move || {
                let _ = tx.send(work(sources, mode, &c, &p));
                ctx.request_repaint();
            });
        match spawned {
            Ok(_) => {
                self.tempo_job = Some(TempoJob {
                    song: song.id,
                    show,
                    cancel,
                    progress,
                    rx,
                })
            }
            Err(e) => self.say(format!("Could not start: {e}"), theme::ERROR),
        }
    }

    /// A detection is running.
    pub fn detecting(&self) -> bool {
        self.tempo_job.is_some()
    }

    pub(crate) fn stop_detect(&mut self) {
        if let Some(j) = self.tempo_job.take() {
            j.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Put what was found into the song (undoable).
    pub(crate) fn poll_tempo(&mut self) {
        let Some(job) = &self.tempo_job else { return };
        self.ctx
            .request_repaint_after(std::time::Duration::from_millis(100));
        let r = match job.rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("the detection stopped".into()),
        };
        let (id, show) = (job.song, job.show.clone());
        self.tempo_job = None;
        let found = match r {
            Ok(f) => f,
            Err(e) if e.is_empty() => return,
            Err(e) => return self.say(format!("Tempo not found: {e}"), theme::ERROR),
        };
        let Some(doc) = self.doc.as_mut().filter(|d| d.path == show) else {
            return;
        };
        let before = doc.show.clone();
        let Some(song) = doc.show.songs.iter_mut().find(|s| s.id == id) else {
            return;
        };
        if let Err(e) = apply(song, &found.analysis, found.offset) {
            return self.say(e, theme::WARN);
        }
        let a = &found.analysis;
        let bpm: Vec<String> = song.tempo.iter().map(|t| format!("{:.1}", t.bpm)).collect();
        let text = format!(
            "{} beats, {} BPM, {}/4, bar 1 at {:.3} s{}",
            song.beats.len(),
            bpm.join(" / "),
            a.meter,
            song.start_secs,
            match a.confidence < 0.35 {
                true => ". The beat is unclear: check by listening",
                false => "",
            }
        );
        let color = match a.confidence < 0.35 {
            true => theme::WARN,
            false => theme::OK,
        };
        self.edited(before);
        self.say(text, color);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use mae_tempo::Section;

    #[test]
    fn found_sections_become_bars_that_stay_on_the_beats() {
        // Two pickup beats, 8 bars at 120, then 96 (a little off the bar).
        let mut beats = vec![0.0, 0.5];
        let mut t = 1.0;
        for _ in 0..32 {
            beats.push(t);
            t += 0.5;
        }
        for _ in 0..16 {
            beats.push(t);
            t += 0.625;
        }
        let a = Analysis {
            beats: beats.clone(),
            sections: vec![
                Section {
                    start_beat: 0,
                    start: 0.0,
                    bpm: 120.01,
                    ramp: false,
                },
                Section {
                    start_beat: 33,
                    start: 16.5,
                    bpm: 96.0,
                    ramp: false,
                },
            ],
            meter: 4,
            bar_one: 2,
            confidence: 1.0,
        };
        let mut s = Song::default();
        apply(&mut s, &a, 0.25).unwrap();
        assert_eq!(s.tempo.len(), 2);
        assert_eq!((s.tempo[0].bar, s.tempo[1].bar), (1, 9));
        assert!((s.tempo[0].bpm - 120.0).abs() < 1e-9, "{:?}", s.tempo);
        assert!((s.start_secs - 1.25).abs() < 1e-9);
        assert_eq!(s.beats.len(), 48);
        assert_eq!(s.bars, 12);
        // The grid of the timeline meets every beat.
        let time = mae_core::tempo::Timeline::new(&s);
        for b in &s.beats {
            assert!(
                time.beats
                    .iter()
                    .any(|g| (g.t - time.audio - b).abs() < 1e-6),
                "{b}"
            );
        }
        bar_one_here(&mut s, 3.3);
        assert!((s.start_secs - 3.25).abs() < 1e-9);
        assert_eq!(s.beats.len(), 44);
    }
}
