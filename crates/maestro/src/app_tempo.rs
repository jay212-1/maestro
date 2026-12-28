//! Finding the song's tempo in its audio (beside the window), and putting
//! what was found into the song: the tempo map, the beats and bar 1. The song
//! keeps both, the map and every beat, so the click can follow either.

use crate::app::App;
use crate::app_stems::resolve;
use crate::look;
use crate::theme;
use crate::ui_buttons::{button, Icon};
use crate::ui_kit::{meta, sp};
use egui::{DragValue, Ui};
use mae_core::show::{Id, Song, Tempo, TempoMode, BPM, MAX_BARS};
use mae_core::tempo::{normalized, Timeline};
use mae_tempo::{Analysis, Mode};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::Arc;

/// Rate the audio is analysed at.
const RATE: u32 = 44_100;
/// Longest audio analysed.
const MAX_SECS: f64 = 1800.0;
/// Two taps are never closer than this, in seconds.
const TAP_GAP: f64 = 0.15;
/// After a longer pause tapping starts anew.
const TAP_PAUSE: f64 = 3.0;
/// Below this the beat found is unclear, above the other it is clear.
const UNCLEAR: f32 = 0.35;
const CLEAR: f32 = 0.6;

/// Beats tapped along with the song, and what the last detection said.
#[derive(Default)]
pub(crate) struct Taps {
    /// Seconds of the song's audio, in order.
    at: Vec<f64>,
    /// The latest one of those being tapped now.
    last: Option<f64>,
    /// The part of the card to tap in is open.
    open: bool,
    /// The last detection: how clear the beat was, and whether it floats.
    found: Option<(f32, bool)>,
}

impl Taps {
    /// A beat at `t`. Tapping over a part again replaces what was there.
    fn tap(&mut self, t: f64) {
        if !t.is_finite() || t < 0.0 {
            return;
        }
        match self.last.filter(|l| t >= *l && t - l < TAP_PAUSE) {
            Some(l) if t - l < TAP_GAP => return,
            Some(l) => self.at.retain(|x| *x <= l || *x > t + TAP_GAP),
            None => self.at.retain(|x| (x - t).abs() > TAP_GAP),
        }
        let i = self.at.partition_point(|x| *x < t);
        self.at.insert(i, t);
        self.last = Some(t);
    }

    fn clear(&mut self) {
        self.at.clear();
        self.last = None;
    }
}

/// A detection running.
pub(crate) struct TempoJob {
    pub(crate) song: Id,
    /// The file it is in: ids are only unique there.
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
    (out, if click { Mode::Click } else { Mode::Music })
}

/// Decode, mix and analyse.
fn work(
    sources: Vec<Source>,
    mode: Mode,
    taps: &[f64],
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
    let taps: Vec<f64> = taps.iter().map(|t| t - start).collect();
    let analysis = mae_tempo::analyze(&mix, RATE, mode, &taps, cancel, &mut |p| set(0.3 + 0.7 * p))
        .map_err(|_| String::new())?;
    Ok(Found {
        analysis,
        offset: start,
    })
}

/// The first beat of each entry, counted from bar 1 (beat 0). The entries
/// are in order and start at bar 1.
fn firsts(tempo: &[Tempo]) -> Vec<usize> {
    let mut at = 0;
    let mut out = Vec::with_capacity(tempo.len());
    for (i, t) in tempo.iter().enumerate() {
        out.push(at);
        if let Some(next) = tempo.get(i + 1) {
            at += (next.bar.saturating_sub(t.bar) * t.beats) as usize;
        }
    }
    out
}

/// Entries that start at these beats (from bar 1, beat 0), moved to the
/// nearest whole bars. Of several in one bar the last one counts.
fn on_bars(parts: &[(i64, Tempo)]) -> Vec<Tempo> {
    let mut out: Vec<Tempo> = Vec::new();
    // Where the last entry starts.
    let mut at = 0i64;
    for (beat, t) in parts {
        let Some(last) = out.last_mut() else {
            out.push(Tempo { bar: 1, ..*t });
            continue;
        };
        let m = i64::from(last.beats.max(1));
        let bars = ((beat - at) as f64 / m as f64).round() as i64;
        if bars <= 0 {
            *last = Tempo {
                bar: last.bar,
                ..*t
            };
            continue;
        }
        at += bars * m;
        let bar = last.bar.saturating_add(bars as u32);
        out.push(Tempo { bar, ..*t });
    }
    out
}

/// The tempo a glide of `quarters` starts with, to last `secs` and end at `to`.
fn glide_from(quarters: f64, secs: f64, to: f64) -> f64 {
    let lasts = |from: f64| match (to - from).abs() < 1e-6 {
        true => 60.0 * quarters / to,
        false => 60.0 * quarters * (to / from).ln() / (to - from),
    };
    // The faster it starts the shorter it is.
    let (mut lo, mut hi) = (*BPM.start(), *BPM.end());
    for _ in 0..60 {
        let mid = (lo + hi) / 2.0;
        match lasts(mid) > secs {
            true => lo = mid,
            false => hi = mid,
        }
    }
    (lo + hi) / 2.0
}

/// Every entry lasts exactly as long as its beats (from bar 1 on): the grid
/// stays on the music to its end instead of drifting.
fn fit(tempo: &mut [Tempo], beats: &[f64]) {
    let starts = firsts(tempo);
    let last = beats.len().saturating_sub(1);
    // From the end: a glide has to know the tempo it goes to.
    let mut next: Option<f64> = None;
    for (i, t) in tempo.iter_mut().enumerate().rev() {
        let from = starts[i];
        let until = starts.get(i + 1).copied();
        let to = until.unwrap_or(last).min(last);
        if from < to {
            let secs = beats[to] - beats[from];
            let quarters = (to - from) as f64 * 4.0 / f64::from(t.unit.max(1));
            match next.filter(|_| t.ramp) {
                // A glide the beats end in stays as it is.
                Some(_) if until.is_some_and(|u| u > last) => {}
                Some(goal) if secs > 0.0 => t.bpm = glide_from(quarters, secs, goal),
                None if secs > 0.0 => t.bpm = 60.0 * quarters / secs,
                _ => {}
            }
        }
        t.bpm = t.bpm.clamp(*BPM.start(), *BPM.end());
        next = Some(t.bpm);
    }
}

/// A tempo map for beats that float: the mean of every eight bars, so a
/// steady grid still stays near the music.
fn phrases(beats: &[f64], m: u32) -> Vec<Tempo> {
    let entry = Tempo {
        beats: m,
        ..Tempo::default()
    };
    let bar = m as usize;
    let last = beats.len().saturating_sub(1);
    let parts: Vec<(i64, Tempo)> = (0..=last)
        .step_by(8 * bar)
        // A short rest belongs to the phrase before.
        .filter(|at| *at == 0 || at + 2 * bar <= last)
        .map(|at| (at as i64, entry))
        .collect();
    let mut all = on_bars(&parts);
    fit(&mut all, beats);
    // As good as the same tempo: one entry.
    let mut out: Vec<Tempo> = Vec::new();
    for t in all {
        if out
            .last()
            .is_none_or(|p| (t.bpm / p.bpm - 1.0).abs() > 0.01)
        {
            out.push(t);
        }
    }
    fit(&mut out, beats);
    out
}

/// The tempo map, beats and bar 1 from what was found; the click follows
/// every beat if the tempo floats. Err: nothing usable.
pub(crate) fn apply(song: &mut Song, a: &Analysis, offset: f64) -> Result<(), String> {
    let one = a.bar_one;
    if a.beats.len() < one + 2 {
        return Err("No beat found in the audio".into());
    }
    let m = a.meter.clamp(2, 12);
    let beats: Vec<f64> = a.beats[one..].iter().map(|b| b + offset).collect();
    let tempo = match a.floating || a.sections.is_empty() {
        true => phrases(&beats, m),
        false => {
            // The sections, starting on whole bars from bar 1.
            let parts: Vec<(i64, Tempo)> = a
                .sections
                .iter()
                .map(|s| {
                    let t = Tempo {
                        bpm: s.bpm,
                        beats: m,
                        ramp: s.ramp,
                        ..Tempo::default()
                    };
                    (s.start_beat as i64 - one as i64, t)
                })
                .collect();
            let mut t = on_bars(&parts);
            fit(&mut t, &beats);
            t
        }
    };
    song.tempo = tempo;
    song.start_secs = beats[0];
    song.bars = (beats.len() as u32).div_ceil(m).min(MAX_BARS);
    song.beats = beats;
    song.mode = match a.floating {
        true => TempoMode::Free,
        false => TempoMode::Grid,
    };
    Ok(())
}

/// Bar 1 on the beat nearest `at` seconds of the audio (or, without beats,
/// on that moment). Before the first beat, beats are added in its tempo.
/// The tempo changes stay where they are in the music.
pub(crate) fn bar_one_here(song: &mut Song, at: f64) {
    let at = at.max(0.0);
    let (Some(first), Some(second)) = (song.beats.first(), song.beats.get(1)) else {
        song.start_secs = at;
        return;
    };
    let (first, gap) = (*first, (second - first).max(0.05));
    // By how many beats bar 1 moves.
    let by = if at < first - gap / 2.0 {
        // None before the audio starts.
        let n = ((first - at) / gap).round().min((first / gap).floor()) as i64;
        let mut all: Vec<f64> = (1..=n).rev().map(|k| first - gap * k as f64).collect();
        all.append(&mut song.beats);
        song.beats = all;
        -n
    } else {
        let near = |t: &f64| (t - at).abs();
        let i = song
            .beats
            .iter()
            .enumerate()
            .min_by(|a, b| near(a.1).total_cmp(&near(b.1)))
            .map_or(0, |(i, _)| i);
        if i + 2 > song.beats.len() {
            song.start_secs = at;
            return;
        }
        song.beats.drain(..i);
        i as i64
    };
    song.start_secs = song.beats.first().copied().unwrap_or(at);
    if by == 0 {
        return;
    }
    let old = normalized(song);
    let bar = f64::from(old.first().map_or(4, |t| t.beats));
    let parts: Vec<(i64, Tempo)> = firsts(&old)
        .into_iter()
        .zip(&old)
        .map(|(b, t)| (b as i64 - by, *t))
        .collect();
    let mut tempo = on_bars(&parts);
    // A single tempo stays as it is; changes that no longer start on a bar,
    // or a glide that was cut, are fitted to the beats again.
    let whole = firsts(&tempo)
        .iter()
        .skip(1)
        .all(|b| parts.iter().any(|(p, _)| *p == *b as i64));
    if !whole || tempo.first().is_some_and(|t| t.ramp) {
        fit(&mut tempo, &song.beats);
    }
    song.tempo = tempo;
    if song.bars > 0 {
        let bars = i64::from(song.bars) - (by as f64 / bar).round() as i64;
        song.bars = bars.clamp(1, i64::from(MAX_BARS)) as u32;
    }
}

/// The click follows the tempo map or every beat. Where the click was moved
/// against the audio meanwhile, the other form comes along.
fn follow(song: &mut Song, mode: TempoMode) {
    if song.mode == mode {
        return;
    }
    match mode {
        TempoMode::Grid => {
            if let Some(b) = song.beats.first() {
                song.start_secs = *b;
            }
        }
        TempoMode::Free => {
            if song.beats.len() < 2 {
                return;
            }
            let start = song.start_secs;
            let i = song.beats.partition_point(|b| *b < start);
            // The nearer one of the two around it.
            let i = match (i.checked_sub(1).map(|k| song.beats[k]), song.beats.get(i)) {
                (Some(a), Some(b)) if start - a < b - start => i - 1,
                (Some(_), None) => i - 1,
                _ => i,
            };
            let by = start - song.beats[i];
            if by.abs() < 0.3 && i + 2 <= song.beats.len() {
                song.beats.drain(..i);
                song.beats.iter_mut().for_each(|b| *b += by);
            }
        }
    }
    song.mode = mode;
}

/// Bar and beat (from 1) of a beat counted from bar 1.
fn place(tempo: &[Tempo], starts: &[usize], beat: usize) -> (u32, u32) {
    let i = starts.partition_point(|s| *s <= beat).saturating_sub(1);
    let (Some(t), Some(s)) = (tempo.get(i), starts.get(i)) else {
        return (1, 1);
    };
    let (n, m) = (beat.saturating_sub(*s) as u32, t.beats.max(1));
    (t.bar + n / m, n % m + 1)
}

/// The other way round.
fn count(tempo: &[Tempo], starts: &[usize], bar: u32, beat: u32) -> usize {
    let i = tempo.partition_point(|t| t.bar <= bar).saturating_sub(1);
    let (Some(t), Some(s)) = (tempo.get(i), starts.get(i)) else {
        return 0;
    };
    s + (bar.saturating_sub(t.bar) * t.beats + beat.saturating_sub(1)) as usize
}

/// Twice (or half) as fast is still a tempo the click can have.
fn can_scale(song: &Song, double: bool) -> bool {
    let by = if double { 2.0 } else { 0.5 };
    normalized(song).iter().all(|t| BPM.contains(&(t.bpm * by)))
        && (double || song.beats.is_empty() || song.beats.len() >= 4)
}

/// The same music counted twice (or half) as fast: the tempo map and the
/// beats, with bar 1 where it is. Cues stay at their moment.
fn scale(song: &mut Song, double: bool) {
    if !can_scale(song, double) {
        return;
    }
    let old = normalized(song);
    let starts = firsts(&old);
    let by = if double { 2.0 } else { 0.5 };
    let to = |beat: usize| match double {
        true => beat * 2,
        false => beat.div_ceil(2),
    };
    let parts: Vec<(i64, Tempo)> = starts
        .iter()
        .zip(&old)
        .map(|(b, t)| {
            let bpm = t.bpm * by;
            (to(*b) as i64, Tempo { bpm, ..*t })
        })
        .collect();
    let mut tempo = on_bars(&parts);
    let new = firsts(&tempo);
    let moved =
        new.len() != parts.len() || new.iter().zip(&parts).any(|(a, (b, _))| *a as i64 != *b);
    if !double && (moved || starts.iter().any(|b| b % 2 == 1)) {
        // A change in the middle of a new bar moves to a whole one: each part
        // still lasts as long as it did.
        let alone = Song {
            tempo: old.clone(),
            bars: song.bars,
            count_in: 0,
            ..Song::default()
        };
        let time = Timeline::new(&alone);
        let ticks: Vec<f64> = time.beats.iter().step_by(2).map(|b| b.t).collect();
        fit(&mut tempo, &ticks);
    }
    if song.bars > 0 {
        let end = to(count(&old, &starts, song.bars + 1, 1));
        let (bar, beat) = place(&tempo, &new, end);
        // A bar only half full is a bar too.
        let bars = if beat == 1 { bar - 1 } else { bar };
        song.bars = bars.clamp(1, MAX_BARS);
    }
    for c in &mut song.cues {
        let at = count(&old, &starts, c.bar, c.beat);
        let at = if double { at * 2 } else { at / 2 };
        (c.bar, c.beat) = place(&tempo, &new, at);
        c.lead_beats = match double {
            true => (c.lead_beats * 2).min(64),
            false => c.lead_beats.div_ceil(2),
        };
    }
    song.tempo = tempo;
    song.beats = match double {
        true => {
            let b = &song.beats;
            let mut out = Vec::with_capacity(b.len() * 2);
            for (i, t) in b.iter().enumerate() {
                out.push(*t);
                // After the last one: half as long as before it.
                let half = match (b.get(i + 1), i.checked_sub(1)) {
                    (Some(n), _) => (n - t) / 2.0,
                    (None, Some(k)) => (t - b[k]) / 2.0,
                    (None, None) => continue,
                };
                out.push(t + half);
            }
            out
        }
        false => song.beats.iter().step_by(2).copied().collect(),
    };
}

/// "120.0", "120.0 / 96.0", or from the slowest to the fastest.
fn bpm_words(song: &Song) -> String {
    let all: Vec<f64> = song.tempo.iter().map(|t| t.bpm).collect();
    if all.len() <= 4 && song.mode == TempoMode::Grid {
        let words: Vec<String> = all.iter().map(|b| format!("{b:.1}")).collect();
        return words.join(" / ");
    }
    let lo = all.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = all.iter().copied().fold(0.0, f64::max);
    match hi - lo < 0.05 {
        true => format!("about {lo:.0}"),
        false => format!("{lo:.0} to {hi:.0}"),
    }
}

/// What the card says about the song's tempo.
fn result_line(song: &Song, found: Option<(f32, bool)>) -> String {
    if song.beats.is_empty() {
        return match song.stems.is_empty() {
            true => "Add the song's audio below, then its tempo can be found.".into(),
            false => "Not detected yet: the click follows the tempo changes below.".into(),
        };
    }
    let mut out = format!(
        "{}  ·  {} beats",
        crate::app_timeline::tempo_line(song),
        song.beats.len()
    );
    if let Some((clear, floating)) = found {
        out.push_str(match floating {
            true => "  ·  the tempo floats",
            false => "  ·  the tempo is steady",
        });
        out.push_str(match clear {
            c if c < UNCLEAR => "  ·  the beat is unclear: listen, or tap along",
            c if c < CLEAR => "  ·  the beat is fairly clear",
            _ => "  ·  the beat is clear",
        });
    }
    out
}

/// What the Tempo card wants done.
enum Act {
    Detect,
    Stop,
    Follow(TempoMode),
    Scale(bool),
    Start(f64),
    BarOne,
    Listen,
    Tap,
    TapPad(bool),
    ClearTaps,
}

impl App {
    /// Find the tempo of the song; beats tapped along lead the way.
    pub fn detect_tempo(&mut self) {
        if self.tempo_job.is_some() {
            return;
        }
        let (dir, taps) = (self.dir(), self.tap.at.clone());
        let Some(doc) = &self.doc else { return };
        let Some(song) = doc.show.songs.first() else {
            return;
        };
        let (id, show) = (song.id, doc.path.clone());
        let (sources, mode) = sources(song, &dir);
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
                let _ = tx.send(work(sources, mode, &taps, &c, &p));
                ctx.request_repaint();
            });
        match spawned {
            Ok(_) => {
                self.tempo_job = Some(TempoJob {
                    song: id,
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
        let unclear = a.confidence < UNCLEAR;
        let text = format!(
            "{} beats, {} BPM, {}/4, bar 1 at {:.3} s{}{}",
            song.beats.len(),
            bpm_words(song),
            a.meter,
            song.start_secs,
            match a.floating {
                true => ". The tempo floats: the click follows every beat",
                false => "",
            },
            match unclear {
                true => ". The beat is unclear: check by listening",
                false => "",
            }
        );
        let color = match unclear {
            true => theme::WARN,
            false => theme::OK,
        };
        self.tap.found = Some((a.confidence, a.floating));
        self.edited(before);
        self.say(text, color);
    }

    /// Seconds of the song's audio at `t` of the song.
    fn audio_secs(&mut self, t: f64) -> Option<f64> {
        let dir = self.dir();
        let song = self.audio_lengths.measured(self.song()?, &dir);
        Some(t - self.edit_time.get(&song).audio)
    }

    /// A beat, tapped at what is heard now.
    pub(crate) fn tap_key(&mut self) {
        let Some(heard) = self.heard() else {
            self.say(
                "Listen to the song first, then tap T on every beat".into(),
                theme::WARN,
            );
            return;
        };
        if let Some(at) = self.audio_secs(heard) {
            self.tap.open = true;
            self.tap.tap(at);
        }
    }

    /// Finding the tempo, and putting right what was found.
    pub(crate) fn tempo_card(&mut self, ui: &mut Ui) {
        let Some(song) = self.song().cloned() else {
            return;
        };
        let running = self.tempo_job.as_ref().map(TempoJob::progress);
        let listening = self.heard().is_some();
        let (taps, open, found) = (self.tap.at.len(), self.tap.open, self.tap.found);
        let audio = !song.stems.is_empty();
        let mut act = None;

        ui.add_space(sp::M);
        look::section(ui, "Tempo");
        ui.label(result_line(&song, found));
        ui.add_space(sp::XS);
        ui.horizontal_wrapped(|ui| match running {
            Some(p) => {
                look::progress(ui, p, 150.0);
                if ui.add(button(Icon::Stop, "Stop detecting")).clicked() {
                    act = Some(Act::Stop);
                }
            }
            None => {
                let detect = button(Icon::Pulse, "Detect tempo");
                let detect = match song.beats.is_empty() || taps > 0 {
                    true => detect.primary(),
                    false => detect,
                };
                if ui
                    .add_enabled(audio, detect)
                    .on_hover_text(
                        "Finds the beats, tempo changes, time signature and bar 1 in the \
                         song's audio. A file with the role Click gives an exact grid. \
                         Undo takes it back.",
                    )
                    .on_disabled_hover_text("Add the song's audio first")
                    .clicked()
                {
                    act = Some(Act::Detect);
                }
                if ui
                    .add_enabled(audio, button(Icon::Metronome, "Tap along").selected(open))
                    .on_hover_text(
                        "Tap a few bars yourself where the detection is wrong: \
                         it then follows your beats",
                    )
                    .clicked()
                {
                    act = Some(Act::TapPad(!open));
                }
                if taps > 0 && !open {
                    ui.label(meta(format!("Your {taps} taps lead the detection")));
                }
            }
        });
        if open && running.is_none() {
            ui.add_space(sp::XS);
            ui.label(meta(match (listening, taps) {
                (false, 0) => "Start listening, then press T on every beat, for two bars or more.",
                (false, _) => "Now detect the tempo again: it follows your taps.",
                (true, _) => {
                    "Press T (or the button) on every beat. Tapping over a part again replaces it."
                }
            }));
            ui.horizontal_wrapped(|ui| {
                let listen = match listening {
                    true => button(Icon::Stop, "Stop listening"),
                    false => button(Icon::Play, "Listen and tap"),
                };
                if ui.add(listen).clicked() {
                    act = Some(Act::Listen);
                }
                let r = ui.add_enabled(listening, button(Icon::Record, "Tap (T)"));
                // When the button goes down, not when it is let go: that is the beat.
                let (down, up) =
                    ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_released()));
                if listening && ((down && r.contains_pointer()) || (r.clicked() && !up)) {
                    act = Some(Act::Tap);
                }
                ui.label(match taps {
                    1 => "1 tap".to_string(),
                    n => format!("{n} taps"),
                });
                if ui
                    .add_enabled(taps > 0, button(Icon::Trash, "Clear taps").quiet())
                    .clicked()
                {
                    act = Some(Act::ClearTaps);
                }
            });
        }

        ui.add_space(sp::S);
        ui.horizontal_wrapped(|ui| {
            ui.label("Click follows");
            let mut mode = song.mode;
            look::choice(ui, &mut mode, TempoMode::Grid, Icon::Grid, "Steady grid");
            ui.add_enabled_ui(song.beats.len() >= 2, |ui| {
                look::choice(ui, &mut mode, TempoMode::Free, Icon::Pulse, "Every beat");
            });
            if mode != song.mode {
                act = Some(Act::Follow(mode));
            }
            ui.label(meta(match (song.beats.len() >= 2, mode) {
                (false, _) => "Every beat: after the tempo was detected",
                (true, TempoMode::Grid) => "For songs played to a click",
                (true, TempoMode::Free) => "For songs played freely",
            }));
        });
        ui.horizontal_wrapped(|ui| {
            for (double, icon, text, why) in [
                (
                    false,
                    Icon::Down,
                    "Half tempo",
                    "The click is twice as fast as the song: count half as many beats",
                ),
                (
                    true,
                    Icon::Up,
                    "Double tempo",
                    "The click is half as fast as the song: count twice as many beats",
                ),
            ] {
                if ui
                    .add_enabled(can_scale(&song, double), button(icon, text).quiet())
                    .on_hover_text(why)
                    .on_disabled_hover_text("The tempo would be out of range")
                    .clicked()
                {
                    act = Some(Act::Scale(double));
                }
            }
            ui.add_space(sp::S);
            ui.label("Bar 1 at");
            match song.mode {
                TempoMode::Grid => {
                    let mut at = song.start_secs;
                    let r = ui
                        .add(
                            DragValue::new(&mut at)
                                .range(0.0..=3600.0)
                                .speed(0.001)
                                .max_decimals(3)
                                .suffix(" s"),
                        )
                        .on_hover_text("Where bar 1 is in the audio. Or drag the timeline.");
                    if r.changed() && at != song.start_secs {
                        act = Some(Act::Start(at));
                    }
                }
                TempoMode::Free => {
                    let at = song.beats.first().copied().unwrap_or(0.0);
                    ui.label(format!("{at:.3} s"));
                }
            }
            if ui
                .add_enabled(audio, button(Icon::Flag, "Bar 1 here").quiet())
                .on_hover_text("Bar 1 on the beat nearest the marker in the timeline")
                .on_disabled_hover_text("Add the song's audio first")
                .clicked()
            {
                act = Some(Act::BarOne);
            }
        });
        if let Some(a) = act {
            self.tempo_act(a);
        }
    }

    fn tempo_act(&mut self, act: Act) {
        match act {
            Act::Detect => self.detect_tempo(),
            Act::Stop => self.stop_detect(),
            Act::Follow(mode) => self.change_tempo(|s| follow(s, mode)),
            Act::Scale(double) => self.change_tempo(|s| scale(s, double)),
            Act::Start(at) => self.change_tempo(|s| s.start_secs = at),
            Act::BarOne => {
                if let Some(at) = self.audio_secs(self.cursor) {
                    self.change_tempo(|s| bar_one_here(s, at));
                }
            }
            Act::Listen => {
                self.tap.last = None;
                self.listen_key();
            }
            Act::Tap => self.tap_key(),
            Act::TapPad(open) => self.tap.open = open,
            Act::ClearTaps => self.tap.clear(),
        }
    }

    /// Change the song's tempo (undoable). The marker stays where it is in the audio,
    /// even if the count-in before it gets longer or shorter.
    fn change_tempo(&mut self, f: impl FnOnce(&mut Song)) {
        let marker = self.audio_secs(self.cursor);
        self.change(|show| {
            if let Some(s) = show.songs.first_mut() {
                f(s);
            }
        });
        if let (Some(at), Some(zero)) = (marker, self.audio_secs(0.0)) {
            if self.cursor > 0.0 {
                self.cursor = (at - zero).max(0.0);
            }
        }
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
            floating: false,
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
        let was = s.clone();
        bar_one_here(&mut s, 3.3);
        assert!((s.start_secs - 3.25).abs() < 1e-9);
        assert_eq!(s.beats.len(), 44);
        // One bar later: the tempo change is still at its place in the music.
        assert_eq!((s.tempo[1].bar, s.bars), (8, 11));
        // And back, before the first beat.
        bar_one_here(&mut s, 1.2);
        assert_eq!(s.beats.len(), 48);
        assert_eq!((s.tempo.clone(), s.bars), (was.tempo.clone(), 12));
        near(s.start_secs, 1.25);
        // Not by whole bars: the grid still meets both ends of the first part.
        bar_one_here(&mut s, 1.75);
        near(s.start_secs, 1.75);
        let time = Timeline::new(&s);
        let change = time
            .beats
            .iter()
            .find(|b| b.bar == s.tempo[1].bar as i32)
            .unwrap();
        let beat = s
            .beats
            .iter()
            .map(|b| (b - (change.t - time.audio)).abs())
            .fold(f64::MAX, f64::min);
        assert!(beat < 1e-6, "{beat}");
    }

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "{a} is not {b}");
    }

    /// The song's clicks from bar 1 on, in seconds of its audio.
    fn clicks(s: &Song) -> Vec<f64> {
        let t = Timeline::new(s);
        t.beats
            .iter()
            .filter(|b| b.bar >= 1)
            .map(|b| b.t - t.audio)
            .collect()
    }

    #[test]
    fn a_glide_lasts_as_long_as_its_beats() {
        // 16 beats at 100, 8 from 100 to 140, 16 at 140; a glide that is a
        // little uneven must not move what comes after it.
        let mut beats = vec![1.0];
        for i in 0..40 {
            let bpm = match i {
                0..=15 => 100.0,
                16..=23 => 100.0 + 5.0 * f64::from(i - 16) + if i % 2 == 0 { 3.0 } else { 0.0 },
                _ => 140.0,
            };
            beats.push(beats[beats.len() - 1] + 60.0 / bpm);
        }
        let section = |start_beat: usize, bpm, ramp| Section {
            start_beat,
            start: beats[start_beat],
            bpm,
            ramp,
        };
        let a = Analysis {
            beats: beats.clone(),
            sections: vec![
                section(0, 100.0, false),
                section(16, 100.0, true),
                section(24, 140.0, false),
            ],
            floating: false,
            meter: 4,
            bar_one: 0,
            confidence: 0.9,
        };
        let mut s = Song::default();
        apply(&mut s, &a, 0.0).unwrap();
        assert_eq!(s.mode, TempoMode::Grid);
        let at = clicks(&s);
        for i in (0..=16).chain(24..=40) {
            near(at[i], beats[i]);
        }
        assert!(s.tempo[1].ramp && (s.tempo[1].bpm - 100.0).abs() < 8.0);
    }

    /// A band without a click: 80 beats, up to 8 % faster and slower.
    fn floating() -> Analysis {
        let mut beats = vec![0.7];
        for i in 0..81 {
            let bpm = 90.0 * (1.0 + 0.08 * (f64::from(i) / 9.0).sin());
            beats.push(beats[beats.len() - 1] + 60.0 / bpm);
        }
        Analysis {
            beats,
            sections: Vec::new(),
            floating: true,
            meter: 4,
            bar_one: 1,
            confidence: 0.5,
        }
    }

    #[test]
    fn a_floating_tempo_follows_every_beat_and_keeps_a_map() {
        let a = floating();
        let mut s = Song::default();
        apply(&mut s, &a, 0.0).unwrap();
        assert_eq!(s.mode, TempoMode::Free);
        assert_eq!(s.beats[..], a.beats[1..]);
        assert!(s.tempo.iter().all(|t| (80.0..100.0).contains(&t.bpm)));
        // The grid stays near the beats to the end.
        follow(&mut s, TempoMode::Grid);
        let at = clicks(&s);
        for (g, b) in at.iter().zip(&s.beats) {
            assert!((g - b).abs() < 1.0, "{g} {b}");
        }
        near(at[80], s.beats[80]);
        // There and back: nothing is lost.
        let was = s.beats.clone();
        follow(&mut s, TempoMode::Free);
        assert_eq!(s.beats, was);
        // Moved as a grid: the beats come along.
        follow(&mut s, TempoMode::Grid);
        s.start_secs += 0.05;
        follow(&mut s, TempoMode::Free);
        near(s.beats[0], was[0] + 0.05);
        near(s.beats[80], was[80] + 0.05);
        // Without beats there is nothing to follow.
        let mut none = Song::default();
        follow(&mut none, TempoMode::Free);
        assert_eq!(none.mode, TempoMode::Grid);
    }

    #[test]
    fn twice_and_half_the_tempo_keep_bar_one_and_the_music() {
        use mae_core::show::Cue;
        let mut s = Song {
            bars: 13,
            start_secs: 2.0,
            count_in: 1,
            tempo: vec![
                Tempo {
                    bpm: 120.0,
                    ..Tempo::default()
                },
                // After an odd number of bars: half a bar at half the tempo.
                Tempo {
                    bar: 6,
                    bpm: 90.0,
                    ..Tempo::default()
                },
            ],
            cues: vec![Cue {
                bar: 5,
                beat: 1,
                lead_beats: 4,
                ..Cue::default()
            }],
            ..Song::default()
        };
        s.beats = clicks(&s);
        let was = s.clone();
        let old = clicks(&s);

        scale(&mut s, true);
        assert_eq!((s.bars, s.tempo[1].bar), (26, 11));
        assert_eq!((s.tempo[0].bpm, s.tempo[1].bpm), (240.0, 180.0));
        assert_eq!((s.cues[0].bar, s.cues[0].lead_beats), (9, 8));
        assert_eq!(s.beats.len(), old.len() * 2);
        for (i, t) in old.iter().enumerate() {
            near(clicks(&s)[i * 2], *t);
            near(s.beats[i * 2], *t);
        }
        scale(&mut s, false);
        assert_eq!(s, was, "and back");

        for mode in [TempoMode::Grid, TempoMode::Free] {
            let mut s = was.clone();
            s.mode = mode;
            scale(&mut s, false);
            assert_eq!(s.mode, mode);
            assert_eq!(s.start_secs, 2.0);
            near(clicks(&s)[0], 2.0);
            assert_eq!(s.beats.len(), old.len() / 2);
            assert_eq!((s.cues[0].bar, s.cues[0].beat), (3, 1));
            assert_eq!(s.bars, 7);
        }
        // The grid still ends with the music.
        let mut s = was.clone();
        scale(&mut s, false);
        near(clicks(&s)[25], old[50]);

        // Out of range: nothing happens.
        let mut fast = Song::default();
        fast.tempo[0].bpm = 300.0;
        let was = fast.clone();
        assert!(!can_scale(&fast, true));
        scale(&mut fast, true);
        assert_eq!(fast, was);
    }

    #[test]
    fn tapping_over_a_part_again_replaces_it() {
        let mut t = Taps::default();
        for at in [10.0, 10.5, 11.0, 11.05, 11.5, f64::NAN, -1.0] {
            t.tap(at);
        }
        assert_eq!(t.at, [10.0, 10.5, 11.0, 11.5], "no beat twice");
        // From the start again, half as fast.
        for at in [10.02, 11.02] {
            t.tap(at);
        }
        assert_eq!(t.at, [10.02, 11.02, 11.5]);
        // Another place.
        t.tap(30.0);
        t.tap(30.5);
        assert_eq!(t.at.len(), 5);
        t.clear();
        assert!(t.at.is_empty() && t.last.is_none());
    }
}
