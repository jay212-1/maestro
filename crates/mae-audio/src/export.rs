//! Export: songs of a show into WAV or MP3 files, as its export settings say.

use crate::bounce::{Bounce, Part, StemIn, BLOCK};
use crate::score::Score;
use crate::sound;
use mae_core::export::{file_name, file_name_with, Cut, Export, Format};
use mae_core::show::{FrameRate, Id, Show, Song};
use mae_core::tempo::Timeline;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// A song in a file.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub song: Id,
    pub title: String,
    pub number: String,
    /// Seconds from the start of its file.
    pub at: f64,
    pub secs: f64,
    /// Whole timecode frames from the start of its file (setlist files start
    /// songs on a frame).
    pub frames: u64,
}

/// A file to be made, before it is made.
#[derive(Clone, Debug)]
pub struct Planned {
    /// Without the ending (and without " - channel").
    pub name: String,
    pub parts: Vec<Part>,
    pub songs: Vec<Placed>,
}

/// What was made.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub files: Vec<PathBuf>,
    pub songs: Vec<(PathBuf, Placed)>,
    /// Songs left out, files that could not be read.
    pub problems: Vec<String>,
    /// Samples over full scale (cut off).
    pub clipped: u64,
}

/// Frames of a stem at `rate`.
fn stem_frames(path: &Path, rate: u32) -> Result<u64, String> {
    let (n, own) = crate::decode::frames(path)?;
    Ok((n as f64 * f64::from(rate) / f64::from(own.max(1))).round() as u64)
}

/// A stem's file on this computer.
pub fn resolve(dir: &Path, file: &str) -> PathBuf {
    let p = Path::new(file);
    match p.is_absolute() {
        true => p.to_path_buf(),
        false => dir.join(p),
    }
}

/// Announcements and count-in numbers, read once.
pub struct Sounds {
    dir: PathBuf,
    rate: u32,
    cache: HashMap<String, Result<Arc<Vec<f32>>, String>>,
    /// Files asked for that could not be read.
    missing: Vec<String>,
}

impl Sounds {
    pub fn new(dir: &Path, rate: u32) -> Sounds {
        Sounds {
            dir: dir.to_path_buf(),
            rate,
            cache: HashMap::new(),
            missing: Vec::new(),
        }
    }

    /// What could not be read since the last time this was asked.
    fn take_missing(&mut self) -> Vec<String> {
        std::mem::take(&mut self.missing)
    }

    fn get(&mut self, file: &str) -> Option<Arc<Vec<f32>>> {
        let (dir, rate) = (&self.dir, self.rate);
        let found = self
            .cache
            .entry(file.to_string())
            .or_insert_with(|| sound::read_wav(&dir.join(file), rate).map(Arc::new));
        match found {
            Ok(s) => Some(s.clone()),
            Err(e) => {
                let e = format!("{file}: {e}");
                if !self.missing.contains(&e) {
                    self.missing.push(e);
                }
                None
            }
        }
    }
}

/// A song as a part starting at frame 0: its click, cues and stems.
pub fn part(show: &Show, song: &Song, sounds: &mut Sounds) -> Result<Part, String> {
    let rate = sounds.rate;
    let time = Timeline::new(song);
    let score = Score::new(song, &time, &show.click, rate, |f| sounds.get(f));
    let audio = (time.audio * f64::from(rate)).round() as u64;
    let mut stems = Vec::new();
    let mut audio_end = 0u64;
    for st in song.stems.iter().filter(|s| !s.mute) {
        let path = resolve(&sounds.dir, &st.file);
        let frames = stem_frames(&path, rate).map_err(|e| format!("{}: {e}", st.file))?;
        let start = audio + (st.offset_secs * f64::from(rate)).round() as u64;
        audio_end = audio_end.max(start + frames);
        stems.push(StemIn {
            path,
            role: st.role.clone(),
            gain: crate::gain(st.gain_db),
            start,
        });
    }
    let len = match song.bars {
        0 if audio_end == 0 => {
            return Err("it has no length: give it bars, or add its audio".into());
        }
        0 => audio_end,
        _ => score.end.max(audio_end),
    };
    Ok(Part {
        score: Arc::new(score),
        stems,
        at: 0,
        len,
    })
}

/// The name a song's file gets: "12 Title".
fn song_name(show: &Show, i: usize, song: &Song) -> String {
    let title = match song.title.trim() {
        "" => "Untitled",
        t => t,
    };
    file_name(&format!("{} {title}", show.number(i)))
}

/// The files an export makes, from the songs picked (setlist order).
pub fn plan(
    show: &Show,
    dir: &Path,
    pick: &[Id],
    tc_rate: FrameRate,
) -> (Vec<Planned>, Vec<String>) {
    let e = &show.export;
    let mut sounds = Sounds::new(dir, e.rate);
    let mut files = Vec::new();
    let mut problems = Vec::new();
    let (num, den) = tc_rate.rational();
    let frame = |f: u64| f as f64 * den as f64 / num as f64;
    let mut setlist = Planned {
        name: file_name(match show.name.trim() {
            "" => "Setlist",
            n => n,
        }),
        parts: Vec::new(),
        songs: Vec::new(),
    };
    let mut next = 0u64;
    for (i, song) in show.songs.iter().enumerate() {
        if song.is_text() || !pick.contains(&song.id) {
            continue;
        }
        let name = song_name(show, i, song);
        let mut p = match part(show, song, &mut sounds) {
            Ok(p) => p,
            Err(err) => {
                sounds.take_missing();
                problems.push(format!("{name}: {err}"));
                continue;
            }
        };
        // Exported all the same, but it has to be known.
        for m in sounds.take_missing() {
            problems.push(format!("{name}: an announcement is missing: {m}"));
        }
        let secs = p.len as f64 / f64::from(e.rate);
        match e.cut {
            Cut::Songs => {
                files.push(Planned {
                    name: name.clone(),
                    parts: vec![p],
                    songs: vec![Placed {
                        song: song.id,
                        title: song.title.clone(),
                        number: show.number(i),
                        at: 0.0,
                        secs,
                        frames: 0,
                    }],
                });
            }
            Cut::Setlist => {
                p.at = (frame(next) * f64::from(e.rate)).round() as u64;
                let end = frame(next) + secs + e.gap_secs.clamp(0.0, 600.0);
                setlist.songs.push(Placed {
                    song: song.id,
                    title: song.title.clone(),
                    number: show.number(i),
                    at: frame(next),
                    secs,
                    frames: next,
                });
                setlist.parts.push(p);
                next = (end * num as f64 / den as f64).ceil() as u64;
            }
        }
    }
    if e.cut == Cut::Setlist && !setlist.parts.is_empty() {
        files.push(setlist);
    }
    (files, problems)
}

/// One output file.
enum Sink {
    Wav(hound::WavWriter<BufWriter<File>>, u16),
    Mp3(crate::mp3::Writer),
}

struct Out {
    tmp: PathBuf,
    path: PathBuf,
    sink: Sink,
    /// Channels of the bounce it takes.
    take: Vec<usize>,
    frame: Vec<f32>,
}

impl Out {
    fn create(path: PathBuf, take: Vec<usize>, e: &Export) -> Result<Out, String> {
        let mut tmp = path.clone().into_os_string();
        tmp.push(".part");
        let tmp = PathBuf::from(tmp);
        let channels = take.len().max(1);
        let sink = match e.format {
            Format::Wav => {
                let bits = if e.bits == 16 { 16 } else { 24 };
                let spec = hound::WavSpec {
                    channels: channels as u16,
                    sample_rate: e.rate,
                    bits_per_sample: bits,
                    sample_format: hound::SampleFormat::Int,
                };
                let w = hound::WavWriter::create(&tmp, spec).map_err(|e| e.to_string())?;
                Sink::Wav(w, bits)
            }
            Format::Mp3 => Sink::Mp3(crate::mp3::Writer::create(&tmp, channels, e.rate, e.kbps)?),
        };
        Ok(Out {
            tmp,
            path,
            sink,
            frame: Vec::with_capacity(channels),
            take,
        })
    }

    // Frame by frame across channels: an index reads clearer than zipped iterators.
    #[allow(clippy::needless_range_loop)]
    fn write(&mut self, out: &[Vec<f32>], n: usize, clipped: &mut u64) -> Result<(), String> {
        match &mut self.sink {
            Sink::Wav(w, bits) => {
                let full = if *bits == 16 { 32_767.0 } else { 8_388_607.0 };
                for i in 0..n {
                    for &c in &self.take {
                        let s = out[c][i];
                        if s.abs() > 1.0 {
                            *clipped += 1;
                        }
                        let v = (s.clamp(-1.0, 1.0) * full).round() as i32;
                        w.write_sample(v).map_err(|e| e.to_string())?;
                    }
                }
                Ok(())
            }
            Sink::Mp3(m) => {
                for i in 0..n {
                    self.frame.clear();
                    for &c in &self.take {
                        let s = out[c][i];
                        if s.abs() > 1.0 {
                            *clipped += 1;
                        }
                        self.frame.push(s.clamp(-1.0, 1.0));
                    }
                    m.push(&self.frame)?;
                }
                Ok(())
            }
        }
    }

    fn finish(self) -> Result<PathBuf, String> {
        let written = match self.sink {
            Sink::Wav(w, _) => w.finalize().map_err(|e| e.to_string()),
            Sink::Mp3(m) => m.finish(),
        };
        let done = written
            .and_then(|()| std::fs::rename(&self.tmp, &self.path).map_err(|e| e.to_string()));
        match done {
            Ok(()) => Ok(self.path),
            Err(e) => {
                let _ = std::fs::remove_file(&self.tmp);
                Err(format!("{}: {e}", self.path.display()))
            }
        }
    }

    fn abandon(self) {
        drop(self.sink);
        let _ = std::fs::remove_file(&self.tmp);
    }
}

/// A name no other file of this export has (systems differ on whether
/// "Click" and "click" are the same: here they are).
fn unique(used: &mut HashSet<String>, name: &str) -> String {
    let mut n = 1;
    loop {
        let try_it = match n {
            1 => name.to_string(),
            n => file_name_with(name, &format!(" ({n})")),
        };
        if used.insert(try_it.to_lowercase()) {
            return try_it;
        }
        n += 1;
    }
}

/// A WAV file counts its bytes in 32 bits.
fn too_large(e: &Export, frames: u64) -> bool {
    let bytes = if e.bits == 16 { 2 } else { 3 };
    let all = frames
        .saturating_mul(e.file_channels() as u64)
        .saturating_mul(bytes);
    e.format == Format::Wav && all > u64::from(u32::MAX) - 1024
}

/// Make the files in `folder`. `progress(done, all)` in frames.
pub fn run(
    e: &Export,
    planned: Vec<Planned>,
    folder: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64, u64),
) -> Result<Report, String> {
    if let Some(p) = e.problem() {
        return Err(p);
    }
    let frames = |p: &Planned| p.parts.iter().map(|p| p.at + p.len).max().unwrap_or(0);
    if let Some(p) = planned.iter().find(|p| too_large(e, frames(p))) {
        return Err(format!(
            "\"{}\" would be larger than 4 GB, which is all a WAV file holds: make a file for \
             each channel or for each song",
            p.name
        ));
    }
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let ext = match e.format {
        Format::Wav => "wav",
        Format::Mp3 => "mp3",
    };
    let all: u64 = planned.iter().map(frames).sum();
    let mut used = HashSet::new();
    let mut done = 0u64;
    let mut report = Report::default();
    for file in planned {
        let mut outs = Vec::new();
        let made: Result<(), String> = (|| {
            match e.split {
                false => outs.push(Out::create(
                    folder.join(format!("{}.{ext}", unique(&mut used, &file.name))),
                    (0..e.channels.len()).collect(),
                    e,
                )?),
                true => {
                    for (i, c) in e.channels.iter().enumerate() {
                        let ch = match c.name.trim() {
                            "" => format!("{}", i + 1),
                            n => n.to_string(),
                        };
                        let name = file_name_with(&file.name, &format!(" - {ch}"));
                        let name = unique(&mut used, &name);
                        outs.push(Out::create(
                            folder.join(format!("{name}.{ext}")),
                            vec![i],
                            e,
                        )?);
                    }
                }
            }
            let mut b = Bounce::new(e.channels.clone(), e.rate, file.parts.clone());
            let mut buf = Vec::new();
            loop {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Export stopped".into());
                }
                let n = b.next(&mut buf, BLOCK);
                if n == 0 {
                    break;
                }
                for o in &mut outs {
                    o.write(&buf, n, &mut report.clipped)?;
                }
                done += n as u64;
                progress(done, all);
            }
            report.problems.append(&mut b.problems);
            Ok(())
        })();
        if let Err(err) = made {
            for o in outs {
                o.abandon();
            }
            return Err(err);
        }
        let mut first = None;
        let mut failed = None;
        for o in outs {
            if failed.is_some() {
                o.abandon();
                continue;
            }
            match o.finish() {
                Ok(p) => {
                    first.get_or_insert(p.clone());
                    report.files.push(p);
                }
                Err(e) => failed = Some(e),
            }
        }
        if let Some(e) = failed {
            return Err(e);
        }
        if let Some(p) = first {
            for s in file.songs {
                report.songs.push((p.clone(), s));
            }
        }
    }
    Ok(report)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use mae_core::export::{Channel, Content, Preset};
    use mae_core::show::{Stem, Tempo};

    fn song(id: Id, title: &str, bars: u32) -> Song {
        Song {
            id,
            title: title.into(),
            bars,
            count_in: 1,
            tempo: vec![Tempo {
                bpm: 120.0,
                ..Tempo::default()
            }],
            ..Song::default()
        }
    }

    fn read(path: &Path) -> (u16, Vec<i32>) {
        let mut r = hound::WavReader::open(path).unwrap();
        let ch = r.spec().channels;
        (ch, r.samples::<i32>().map(|s| s.unwrap()).collect())
    }

    #[test]
    fn songs_and_a_setlist_are_exported() {
        let dir = tempfile::tempdir().unwrap();
        let mut show = Show {
            name: "Tour/26".into(),
            songs: vec![
                song(1, "Opening", 2),
                song(2, "Ballad", 1),
                song(3, "Open", 0),
            ],
            ..Show::default()
        };
        show.songs[1].number = "7a".into();
        let pick = [1, 2, 3];
        let (files, problems) = plan(&show, dir.path(), &pick, FrameRate::F25);
        assert_eq!(files.len(), 2);
        assert_eq!(problems.len(), 1, "an open end without audio has no length");
        assert_eq!(files[0].name, "1 Opening");
        assert_eq!(files[1].name, "7a Ballad");
        let out = dir.path().join("Export");
        let r = run(
            &show.export,
            files,
            &out,
            &AtomicBool::new(false),
            |_, _| {},
        )
        .unwrap();
        assert_eq!(r.files.len(), 2);
        // Count-in bar + 2 bars at 120 = 6 s, plus the last click's ring.
        let (ch, x) = read(&out.join("1 Opening.wav"));
        assert_eq!(ch, 2);
        let frames = x.len() / 2;
        assert!(
            (6 * 48_000..6 * 48_000 + 4800).contains(&frames),
            "{frames}"
        );
        // Every beat starts on its sample, on the click channel only.
        for b in 0..12 {
            let at = b * 24_000;
            assert_eq!(x[2 * at.max(1) - 2], 0, "silence before beat {b}");
            assert!(
                x[2 * at + 2].abs() > 0 || x[2 * at + 4].abs() > 0,
                "beat {b}"
            );
        }
        assert!(x.iter().skip(1).step_by(2).all(|s| *s == 0), "no cues");

        // The setlist: one file, songs start on a frame after the gap.
        show.export.cut = Cut::Setlist;
        show.export.gap_secs = 1.01;
        show.export.split = true;
        let (files, _) = plan(&show, dir.path(), &pick, FrameRate::F25);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "Tour-26");
        let s = &files[0].songs;
        assert_eq!(s[0].frames, 0);
        let want = ((s[0].secs + 1.01) * 25.0).ceil() as u64;
        assert_eq!(s[1].frames, want);
        assert_eq!(files[0].parts[1].at, want * 48_000 / 25);
        let r = run(
            &show.export,
            files,
            &out,
            &AtomicBool::new(false),
            |_, _| {},
        )
        .unwrap();
        let names: Vec<String> = r
            .files
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["Tour-26 - Click.wav", "Tour-26 - Cues.wav"]);
        assert_eq!(read(&r.files[0]).0, 1);
        assert!(!out.join("Tour-26 - Click.wav.part").exists());
    }

    #[test]
    fn stems_set_the_length_and_go_to_their_channels() {
        let dir = tempfile::tempdir().unwrap();
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 44_100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(dir.path().join("pads.wav"), spec).unwrap();
        for _ in 0..44_100 * 10 {
            w.write_sample(8000i16).unwrap();
            w.write_sample(-8000i16).unwrap();
        }
        w.finalize().unwrap();
        let mut s = song(1, "Pads song", 0);
        s.count_in = 0;
        s.stems.push(Stem {
            id: 1,
            file: "pads.wav".into(),
            role: "Pads".into(),
            offset_secs: 0.5,
            ..Stem::default()
        });
        let mut show = Show {
            songs: vec![s],
            ..Show::default()
        };
        show.export.channels = Preset::Rig.channels();
        show.export.channels.push(Channel {
            name: "x".into(),
            content: Content::Silence,
            gain_db: 0.0,
        });
        let (files, problems) = plan(&show, dir.path(), &[1], FrameRate::F25);
        assert!(problems.is_empty(), "{problems:?}");
        let r = run(
            &show.export,
            files,
            dir.path(),
            &AtomicBool::new(false),
            |_, _| {},
        )
        .unwrap();
        let (ch, x) = read(&r.files[0]);
        assert_eq!(ch, 9);
        let frames = x.len() / 9;
        assert_eq!(
            frames,
            48_000 * 21 / 2,
            "half a second, then ten seconds of pads"
        );
        let at = |f: usize, c: usize| x[f * 9 + c];
        assert_eq!(at(23_000, 2), 0);
        let v = 8000 * 256;
        assert!((at(30_000, 2) - v).abs() < 600, "{}", at(30_000, 2));
        assert!((at(30_000, 3) + v).abs() < 600);
        assert_eq!(at(30_000, 4), 0, "no BV");
        // Stopped: nothing is left behind.
        let (files, _) = plan(&show, dir.path(), &[1], FrameRate::F25);
        let out = dir.path().join("stopped");
        assert!(run(&show.export, files, &out, &AtomicBool::new(true), |_, _| {}).is_err());
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0);
    }
}
