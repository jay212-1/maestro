//! How long the songs' audio is: a song without a number of bars ends with
//! it on the timecode. The files are measured beside the window, again when
//! they changed (a new mix, a disk that is back).

use crate::app_stems::resolve;
use mae_core::show::{Show, Song};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant, SystemTime};

/// Files are looked at this often, new ones at once.
const LOOK: Duration = Duration::from_secs(5);

/// When a file was written and how large it is; none: it is not there.
type Stamp = Option<(SystemTime, u64)>;
/// What was found: the file's stamp and its length in seconds.
type Found = HashMap<PathBuf, (Stamp, Option<f64>)>;

#[derive(Default)]
pub(crate) struct Lengths {
    found: Found,
    looking: Option<Receiver<Found>>,
    looked: Option<Instant>,
}

fn stamp(path: &Path) -> Stamp {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// The audio files that decide where songs end.
fn needed(show: &Show, dir: &Path) -> Vec<PathBuf> {
    show.songs
        .iter()
        .filter(|s| s.bars == 0 && !s.is_text())
        .flat_map(|s| &s.stems)
        .filter(|s| !s.mute && !s.file.trim().is_empty())
        .map(|s| resolve(dir, &s.file))
        .collect()
}

impl Lengths {
    /// Now and then, per frame. `true`: a length is new or different.
    pub(crate) fn update(&mut self, show: &Show, dir: &Path, ctx: &egui::Context) -> bool {
        let mut news = false;
        match self.looking.as_ref().map(Receiver::try_recv) {
            Some(Ok(found)) => {
                self.looking = None;
                news = found
                    .iter()
                    .any(|(p, (_, secs))| self.found.get(p).and_then(|f| f.1) != *secs);
                self.found = found;
            }
            Some(Err(TryRecvError::Empty)) => return false,
            Some(Err(TryRecvError::Disconnected)) => self.looking = None,
            None => {}
        }
        let files = needed(show, dir);
        if files.is_empty() {
            return news;
        }
        ctx.request_repaint_after(LOOK);
        let new = files.iter().any(|f| !self.found.contains_key(f));
        // Also after a look that broke off: not every frame.
        let wait = if new {
            Duration::from_millis(200)
        } else {
            LOOK
        };
        if self.looked.is_some_and(|t| t.elapsed() < wait) {
            return news;
        }
        self.looked = Some(Instant::now());
        let (tx, rx) = std::sync::mpsc::channel();
        let (known, ctx) = (self.found.clone(), ctx.clone());
        let started = std::thread::Builder::new()
            .name("lengths".into())
            .spawn(move || {
                let mut found = Found::new();
                for p in files {
                    let now = stamp(&p);
                    let secs = match known.get(&p) {
                        Some((was, secs)) if *was == now => *secs,
                        _ => mae_audio::decode::frames(&p)
                            .ok()
                            .map(|(n, rate)| n as f64 / f64::from(rate.max(1))),
                    };
                    found.insert(p, (now, secs));
                }
                let _ = tx.send(found);
                ctx.request_repaint();
            });
        if started.is_ok() {
            self.looking = Some(rx);
        }
        news
    }

    /// The song with the lengths of its files filled in, as far as they are known.
    pub(crate) fn measured(&self, song: &Song, dir: &Path) -> Song {
        let mut song = song.clone();
        if song.bars == 0 {
            for s in song.stems.iter_mut().filter(|s| !s.mute) {
                s.secs = self.found.get(&resolve(dir, &s.file)).and_then(|f| f.1);
            }
        }
        song
    }
}

/// The files the show plays, for Pulse: missing ones are reported there.
pub(crate) fn files(show: &Show, dir: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = show
        .songs
        .iter()
        .filter(|s| !s.is_text())
        .flat_map(|s| &s.stems)
        .filter(|s| !s.mute && !s.file.trim().is_empty())
        .map(|s| resolve(dir, &s.file))
        .collect();
    all.sort();
    all.dedup();
    all
}
