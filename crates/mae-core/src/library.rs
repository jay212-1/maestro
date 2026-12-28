//! The songs on disk: what the list shows of a file, names for new files, and
//! old shows with several songs split into one file per song.

use crate::export::{file_name, file_name_with, Cut};
use crate::file::{io_err, load, save, FileError, BACKUP_DIR, EXTENSION};
use crate::show::{Kind, Show, Song, TempoMode};
use crate::tempo::{normalized, Timeline};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// What the list of songs shows of a file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    /// The song's title, else the file's name. Of an old show: the show's.
    pub title: String,
    pub notes: String,
    /// The slowest and the fastest tempo.
    pub bpm: Option<(f64, f64)>,
    /// "4/4", or "4/4, 6/8".
    pub meter: String,
    /// The click follows every beat of the recording.
    pub free: bool,
    /// Length; none if it depends on the audio, or nobody knows.
    pub secs: Option<f64>,
    /// How many audio files it has.
    pub stems: usize,
    pub modified: Option<std::time::SystemTime>,
    /// More than one: an old show with several songs.
    pub songs: usize,
    /// Why it cannot be opened.
    pub problem: Option<String>,
}

/// What the list shows of the file at `path`. Never fails: a file that cannot
/// be read says why in `problem`.
pub fn entry(path: &Path) -> Entry {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut out = Entry {
        path: path.to_path_buf(),
        title: stem,
        modified: fs::metadata(path).and_then(|m| m.modified()).ok(),
        ..Entry::default()
    };
    let show = match load(path) {
        Ok(show) => show,
        Err(e) => {
            out.problem = Some(problem(&e));
            return out;
        }
    };
    let mut songs = show.songs.iter().filter(|s| !s.is_text());
    let first = songs.next();
    out.songs = usize::from(first.is_some()) + songs.count();
    match first {
        Some(song) if out.songs == 1 => about(&mut out, song),
        _ => {
            if !show.name.trim().is_empty() {
                out.title = show.name.trim().to_string();
            }
            out.notes = show.notes;
        }
    }
    out
}

/// Short: the list shows the file's name already.
fn problem(e: &FileError) -> String {
    match e {
        FileError::Io { source, .. } => match source.kind() {
            ErrorKind::NotFound => "file not found".into(),
            ErrorKind::PermissionDenied => "no permission to read the file".into(),
            // Not text at all.
            ErrorKind::InvalidData => "not a Maestro song file".into(),
            _ => source.to_string(),
        },
        e => e.to_string(),
    }
}

fn about(out: &mut Entry, song: &Song) {
    if !song.title.trim().is_empty() {
        out.title = song.title.trim().to_string();
    }
    out.notes = song.notes.clone();
    out.stems = song.stems.len();
    out.free = song.mode == TempoMode::Free;
    let every_beat = out.free && song.beats.len() >= 2;
    // The map as far as the song goes; its first entry is always at bar 1.
    let mut map = normalized(song);
    if song.bars > 0 && !every_beat {
        map.retain(|t| t.bar <= song.bars);
    }
    let mut meters: Vec<String> = Vec::new();
    for t in &map {
        let m = format!("{}/{}", t.beats, t.unit);
        if !meters.contains(&m) {
            meters.push(m);
        }
    }
    out.meter = meters.join(", ");
    // Without a number of bars a song ends with its audio.
    let audio = song.bars == 0 && song.stems.iter().any(|s| !s.mute);
    let known = !audio && (song.bars > 0 || every_beat);
    let line = (known || every_beat).then(|| Timeline::new(song));
    out.secs = line.as_ref().filter(|_| known).map(|l| l.end);
    let played = line.as_ref().filter(|_| every_beat).and_then(bar_tempos);
    out.bpm = played.or_else(|| range(map.iter().map(|t| t.bpm)));
}

/// The slowest and the fastest whole bar: single beats of a band vary too
/// much to say anything.
fn bar_tempos(line: &Timeline) -> Option<(f64, f64)> {
    range(
        line.beats
            .chunk_by(|a, b| a.bar == b.bar)
            .filter(|bar| {
                bar.first()
                    .is_some_and(|b| b.bar >= 1 && b.beats_in_bar as usize == bar.len())
            })
            .map(|bar| bar.iter().map(|b| b.bpm).sum::<f64>() / bar.len() as f64),
    )
}

fn range(bpm: impl Iterator<Item = f64>) -> Option<(f64, f64)> {
    bpm.fold(None, |r, b| match r {
        None => Some((b, b)),
        Some((lo, hi)) => Some((f64::min(lo, b), f64::max(hi, b))),
    })
}

/// The song files in `dir` and one level of folders in it, in order of their
/// names. Without backups and hidden files.
pub fn files_in(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for path in visible(dir) {
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n != BACKUP_DIR) {
                out.extend(visible(&path).into_iter().filter(|p| is_song(p)));
            }
        } else if is_song(&path) {
            out.push(path);
        }
    }
    out.sort();
    out
}

/// What is in a folder; nothing if it cannot be read.
fn visible(dir: &Path) -> Vec<PathBuf> {
    let Ok(all) = fs::read_dir(dir) else {
        return Vec::new();
    };
    all.flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.path())
        .collect()
}

fn is_song(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
        && path.is_file()
}

/// A free file name in `dir`: `<title>.maestro`, `<title> 2.maestro` ...
pub fn free_path(dir: &Path, title: &str) -> PathBuf {
    let mut n = 1u64;
    loop {
        let name = match n {
            1 => file_name(title),
            n => file_name_with(title, &format!(" {n}")),
        };
        let path = dir.join(format!("{name}.{EXTENSION}"));
        // Also taken: a link that leads nowhere.
        if path.symlink_metadata().is_err() {
            return path;
        }
        n += 1;
    }
}

/// A project holding `song`, with the click, rate, screen and export of `show`.
pub fn single(show: &Show, song: &Song) -> Show {
    let mut export = show.export.clone();
    export.cut = Cut::Songs;
    Show {
        name: song.title.clone(),
        click: show.click,
        rate: show.rate,
        screen: show.screen,
        songs: vec![Song {
            id: 1,
            ..song.clone()
        }],
        export,
        ..Show::default()
    }
}

/// An old show: several songs, or texts between them.
pub fn needs_split(show: &Show) -> bool {
    show.songs.len() > 1 || show.songs.iter().any(Song::is_text)
}

/// One new file per song, in the order of the show and in the folder of
/// `path`, so that audio and announcements are still found. Texts are left
/// out. The old file is not touched and nothing is overwritten. If a file
/// cannot be written, those already made go again.
pub fn split(show: &Show, path: &Path) -> Result<Vec<PathBuf>, FileError> {
    split_with(show, path, save)
}

fn split_with(
    show: &Show,
    path: &Path,
    mut write: impl FnMut(&Show, &Path) -> Result<(), FileError>,
) -> Result<Vec<PathBuf>, FileError> {
    let dir = path.parent().unwrap_or(Path::new(""));
    let mut made: Vec<PathBuf> = Vec::new();
    for song in show.songs.iter().filter(|s| !s.is_text()) {
        let done = reserve(dir, &song.title).and_then(|new| {
            made.push(new.clone());
            write(&single(show, song), &new)
        });
        if let Err(e) = done {
            for p in &made {
                let _ = fs::remove_file(p);
            }
            return Err(e);
        }
    }
    Ok(made)
}

/// Makes an empty file with a free name. Saving replaces it; a file somebody
/// else makes in the same moment is never overwritten.
fn reserve(dir: &Path, title: &str) -> Result<PathBuf, FileError> {
    let mut tries = 0;
    loop {
        let path = free_path(dir, title);
        match fs::File::create_new(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == ErrorKind::AlreadyExists && tries < 100 => tries += 1,
            Err(e) => return Err(io_err(&path)(e)),
        }
    }
}

/// A project without a song gets an empty one titled `name`. Old shows with
/// more entries are for [`split`] and stay as they are.
pub fn ensure_song(show: &mut Show, name: &str) {
    if show.songs.iter().any(|s| s.kind == Kind::Song) {
        return;
    }
    let title = name.trim().to_string();
    show.name = title.clone();
    let song = Song {
        id: show.next_id(),
        title,
        ..Song::default()
    };
    show.songs.insert(0, song);
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::show::{Stem, Tempo};

    fn song(title: &str, bars: u32) -> Song {
        Song {
            title: title.into(),
            bars,
            count_in: 0,
            ..Song::default()
        }
    }

    fn tempo(bar: u32, bpm: f64, beats: u32, unit: u32) -> Tempo {
        Tempo {
            bar,
            bpm,
            beats,
            unit,
            ramp: false,
        }
    }

    /// The entry of a file holding `song`.
    fn listed(song: Song) -> Entry {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("File.maestro");
        save(&single(&Show::default(), &song), &path).unwrap();
        let e = entry(&path);
        assert_eq!((e.songs, &e.problem), (1, &None));
        assert!(e.modified.is_some());
        e
    }

    #[test]
    fn the_list_shows_tempo_meter_and_length() {
        // 4 bars of 4/4 at 120 (8 s), 4 of 6/8 at 90 (8 s); the last entry
        // is after the end.
        let e = listed(Song {
            notes: "Capo 2".into(),
            tempo: vec![
                tempo(1, 120.0, 4, 4),
                tempo(5, 90.0, 6, 8),
                tempo(50, 200.0, 3, 4),
            ],
            stems: vec![Stem::default()],
            ..song("Opening", 8)
        });
        assert_eq!((e.title.as_str(), e.notes.as_str()), ("Opening", "Capo 2"));
        assert_eq!(e.bpm, Some((90.0, 120.0)));
        assert_eq!(e.meter, "4/4, 6/8");
        assert!((e.secs.unwrap() - 16.0).abs() < 1e-9);
        assert_eq!((e.stems, e.free), (1, false));
        // No title: the file's name.
        assert_eq!(listed(song(" ", 4)).title, "File");
    }

    #[test]
    fn a_length_nobody_knows_is_not_shown() {
        assert_eq!(listed(song("Open", 0)).secs, None);
        let e = listed(Song {
            stems: vec![Stem::default()],
            ..song("With audio", 0)
        });
        assert_eq!((e.secs, e.bpm), (None, Some((120.0, 120.0))));
    }

    #[test]
    fn a_free_song_shows_the_tempo_of_its_bars() {
        // A bar at 120, one at 100, and one beat more.
        let mut beats: Vec<f64> = (0..4i32).map(|i| f64::from(i) * 0.5).collect();
        beats.extend((0..5i32).map(|i| 2.0 + f64::from(i) * 0.6));
        let mut s = Song {
            mode: TempoMode::Free,
            beats,
            ..song("Live", 0)
        };
        let e = listed(s.clone());
        assert!(e.free);
        let (lo, hi) = e.bpm.unwrap();
        assert!((lo - 100.0).abs() < 1e-6 && (hi - 120.0).abs() < 1e-6);
        assert!((e.secs.unwrap() - 5.0).abs() < 1e-6);
        // With audio it ends where that ends.
        s.stems = vec![Stem::default()];
        let e = listed(s);
        assert!(e.secs.is_none() && e.bpm.is_some());
    }

    #[test]
    fn files_that_cannot_be_opened_say_why() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Gone.maestro");
        let e = entry(&path);
        assert_eq!(e.title, "Gone");
        assert_eq!(e.problem.as_deref(), Some("file not found"));
        fs::write(&path, r#"{"schema_version": 99}"#).unwrap();
        assert!(entry(&path).problem.unwrap().contains("newer Maestro"));
        fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
        assert!(entry(&path).problem.unwrap().contains("song file"));
    }

    #[test]
    fn an_old_show_is_listed_with_its_own_name() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Old.maestro");
        let mut show = Show {
            name: "Gala".into(),
            songs: vec![song("A", 4), song("B", 4)],
            ..Show::default()
        };
        save(&show, &path).unwrap();
        let e = entry(&path);
        assert_eq!((e.title.as_str(), e.songs, e.bpm), ("Gala", 2, None));
        show.name.clear();
        show.songs.clear();
        save(&show, &path).unwrap();
        let e = entry(&path);
        assert_eq!((e.title.as_str(), e.songs), ("Old", 0));
    }

    #[test]
    fn song_files_are_found_one_folder_deep() {
        let dir = tempfile::tempdir().unwrap();
        let at = |p: &str| dir.path().join(p);
        for p in [
            "B.maestro",
            "A.MAESTRO",
            "notes.txt",
            ".hidden.maestro",
            "Tour/C.maestro",
            "Tour/Deep/D.maestro",
            "Maestro backups/B~000000000001.maestro",
            ".trash/E.maestro",
        ] {
            fs::create_dir_all(at(p).parent().unwrap()).unwrap();
            fs::write(at(p), "x").unwrap();
        }
        assert_eq!(
            files_in(dir.path()),
            [at("A.MAESTRO"), at("B.maestro"), at("Tour/C.maestro")]
        );
        assert!(files_in(&at("nowhere")).is_empty());
    }

    #[test]
    fn new_files_get_a_free_name() {
        let dir = tempfile::tempdir().unwrap();
        let at = |p: &str| dir.path().join(p);
        assert_eq!(free_path(dir.path(), "AC/DC"), at("AC-DC.maestro"));
        assert_eq!(free_path(dir.path(), " "), at("Untitled.maestro"));
        for p in ["AC-DC.maestro", "AC-DC 2.maestro"] {
            fs::write(at(p), "x").unwrap();
        }
        assert_eq!(free_path(dir.path(), "AC/DC"), at("AC-DC 3.maestro"));
        // A long title keeps its number.
        let long = "a".repeat(300);
        let first = free_path(dir.path(), &long);
        fs::write(&first, "x").unwrap();
        let second = free_path(dir.path(), &long);
        assert_ne!(first, second);
        assert!(second.to_string_lossy().ends_with(" 2.maestro"));
    }

    #[test]
    fn a_split_that_fails_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Gala.maestro");
        let show = Show {
            songs: vec![song("A", 4), song("B", 4), song("C", 4)],
            ..Show::default()
        };
        save(&show, &path).unwrap();
        // Somebody's own file with the name of the first song.
        fs::write(dir.path().join("A.maestro"), "mine").unwrap();
        let mut n = 0;
        let r = split_with(&show, &path, |s, p| {
            n += 1;
            match n {
                3 => Err(io_err(p)(std::io::Error::other("disk full"))),
                _ => save(s, p),
            }
        });
        assert!(r.is_err());
        assert_eq!(n, 3);
        assert_eq!(
            files_in(dir.path()),
            [dir.path().join("A.maestro"), path.clone()]
        );
        assert_eq!(fs::read(dir.path().join("A.maestro")).unwrap(), b"mine");
        assert_eq!(load(&path).unwrap().songs.len(), 3);
    }

    #[test]
    fn a_project_always_has_a_song() {
        let mut show = Show::default();
        assert!(!needs_split(&show));
        ensure_song(&mut show, "New song");
        assert_eq!(show.songs.len(), 1);
        assert_eq!(
            (show.name.as_str(), show.songs[0].title.as_str()),
            ("New song", "New song")
        );
        assert_eq!(show.songs[0].id, 1);
        let before = show.clone();
        ensure_song(&mut show, "Other");
        assert_eq!(show, before);
        assert!(!needs_split(&show));
        show.songs.push(Song {
            kind: Kind::Text,
            ..Song::default()
        });
        assert!(needs_split(&show));
    }
}
