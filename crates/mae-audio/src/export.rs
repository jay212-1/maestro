//! Export: a song into WAV or MP3 files, as its export settings say.

use crate::bounce::{Bounce, Part, StemIn, BLOCK};
use crate::score::Score;
use crate::sound;
use mae_core::export::{file_name, file_name_with, Export, Format};
use mae_core::show::{Id, Show, Song};
use mae_core::tempo::Timeline;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// The song in a file.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub song: Id,
    pub title: String,
    pub number: String,
    pub secs: f64,
    /// Its time stamp: where the file starts on the timecode.
    pub tc: Option<String>,
}

/// A file to be made, before it is made.
#[derive(Clone, Debug)]
pub struct Planned {
    /// Without the ending (and without " - channel").
    pub name: String,
    pub part: Part,
    pub song: Placed,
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

/// The name a song's file gets: its title, after its number if it has one.
fn song_name(song: &Song) -> String {
    let title = match song.title.trim() {
        "" => "Untitled",
        t => t,
    };
    match song.number.trim() {
        "" => file_name(title),
        n => file_name(&format!("{n} {title}")),
    }
}

/// The files an export makes: one for each song, whatever `Export::cut` says
/// (a file holds one song; one of an older Maestro may hold several). Also
/// what is wrong: songs left out, announcements that are missing.
pub fn plan(show: &Show, dir: &Path) -> (Vec<Planned>, Vec<String>) {
    let rate = show.export.rate;
    let mut sounds = Sounds::new(dir, rate);
    let mut files = Vec::new();
    let mut problems = Vec::new();
    for song in show.songs.iter().filter(|s| !s.is_text()) {
        let name = song_name(song);
        let part = match part(show, song, &mut sounds) {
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
        files.push(Planned {
            name,
            song: Placed {
                song: song.id,
                title: song.title.clone(),
                number: song.number.clone(),
                secs: part.len as f64 / f64::from(rate),
                tc: song.tc_start.map(|t| t.format(show.rate)),
            },
            part,
        });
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

/// The files made so far. Kept over the exports of several songs, so that
/// two with the same title in one folder do not overwrite each other.
#[derive(Debug, Default)]
pub struct Names(HashSet<String>);

impl Names {
    /// A name no other file has (systems differ on whether "Click" and
    /// "click" are the same: here they are).
    pub fn unique(&mut self, folder: &Path, name: &str, ext: &str) -> PathBuf {
        // One folder can be written in several ways.
        let real = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
        let mut n = 1;
        loop {
            let try_it = match n {
                1 => format!("{name}.{ext}"),
                n => format!("{}.{ext}", file_name_with(name, &format!(" ({n})"))),
            };
            let key = real.join(&try_it).to_string_lossy().to_lowercase();
            if self.0.insert(key) {
                return folder.join(try_it);
            }
            n += 1;
        }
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

/// Make the files in `folder`; files from earlier exports are replaced, those
/// in `names` are not. `progress(done, all)` in frames.
pub fn run(
    e: &Export,
    planned: Vec<Planned>,
    folder: &Path,
    names: &mut Names,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64, u64),
) -> Result<Report, String> {
    if let Some(p) = e.problem() {
        return Err(p);
    }
    if let Some(p) = planned.iter().find(|p| too_large(e, p.part.len)) {
        return Err(format!(
            "\"{}\" would be larger than 4 GB, which is all a WAV file holds: make a file for \
             each channel",
            p.name
        ));
    }
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let ext = match e.format {
        Format::Wav => "wav",
        Format::Mp3 => "mp3",
    };
    let all: u64 = planned.iter().map(|p| p.part.len).sum();
    let mut done = 0u64;
    let mut report = Report::default();
    for Planned { name, part, song } in planned {
        let mut outs = Vec::new();
        let made: Result<(), String> = (|| {
            match e.split {
                false => outs.push(Out::create(
                    names.unique(folder, &name, ext),
                    (0..e.channels.len()).collect(),
                    e,
                )?),
                true => {
                    for (i, c) in e.channels.iter().enumerate() {
                        let ch = match c.name.trim() {
                            "" => format!("{}", i + 1),
                            n => n.to_string(),
                        };
                        let name = file_name_with(&name, &format!(" - {ch}"));
                        outs.push(Out::create(names.unique(folder, &name, ext), vec![i], e)?);
                    }
                }
            }
            let mut b = Bounce::new(e.channels.clone(), e.rate, vec![part]);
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
            report.songs.push((p, song));
        }
    }
    Ok(report)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use mae_core::export::{Channel, Content, Cut, Preset};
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

    fn go(show: &Show, files: Vec<Planned>, out: &Path, names: &mut Names) -> Report {
        run(
            &show.export,
            files,
            out,
            names,
            &AtomicBool::new(false),
            |_, _| {},
        )
        .unwrap()
    }

    #[test]
    fn a_song_is_exported_as_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut show = Show {
            songs: vec![song(1, "Opening", 2)],
            ..Show::default()
        };
        // As a file of an older Maestro may have it: no difference.
        show.export.cut = Cut::Setlist;
        show.songs[0].tc_start = "01:00:00:00".parse().ok();
        let (files, problems) = plan(&show, dir.path());
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "Opening");
        assert_eq!(files[0].song.tc.as_deref(), Some("01:00:00:00"));
        let out = dir.path().join("Export");
        let r = go(&show, files, &out, &mut Names::default());
        assert_eq!(r.files, [out.join("Opening.wav")]);
        // Count-in bar + 2 bars at 120 = 6 s, plus the last click's ring.
        let (ch, x) = read(&r.files[0]);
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

        // Its number is part of the name; an open end has no length.
        show.songs[0].number = "7a".into();
        assert_eq!(plan(&show, dir.path()).0[0].name, "7a Opening");
        show.songs[0].bars = 0;
        let (files, problems) = plan(&show, dir.path());
        assert!(files.is_empty());
        assert_eq!(problems.len(), 1);
    }

    #[test]
    fn songs_with_one_title_do_not_overwrite_each_other() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("Export");
        let of = |title: &str| Show {
            songs: vec![song(1, title, 1)],
            ..Show::default()
        };
        let (a, b) = (of("Reprise"), of("reprise"));
        let mut names = Names::default();
        let first = go(&a, plan(&a, dir.path()).0, &out, &mut names);
        // The same folder, written another way.
        let same = dir.path().join("Export/../Export");
        let second = go(&b, plan(&b, dir.path()).0, &same, &mut names);
        assert_eq!(first.files, [out.join("Reprise.wav")]);
        assert_eq!(second.files, [same.join("reprise (2).wav")]);
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 2);
        // The next export replaces them.
        go(&a, plan(&a, dir.path()).0, &out, &mut Names::default());
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 2);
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
        let (files, problems) = plan(&show, dir.path());
        assert!(problems.is_empty(), "{problems:?}");
        let r = go(&show, files, dir.path(), &mut Names::default());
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
        let (files, _) = plan(&show, dir.path());
        let out = dir.path().join("stopped");
        let (names, stop) = (&mut Names::default(), AtomicBool::new(true));
        assert!(run(&show.export, files, &out, names, &stop, |_, _| {}).is_err());
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0);
    }
}
