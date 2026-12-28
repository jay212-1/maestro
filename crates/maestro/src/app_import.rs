//! New song files made beside the window: the songs of a Blueprint setlist
//! (the exchange file is picked, then the setlist), a song for each of
//! several recordings, a copy of a song. They all go into the list.

use crate::app::App;
use crate::app_stems::refer;
use crate::look;
use crate::theme;
use crate::ui_buttons::{button, Icon};
use mae_core::blueprint::{read, songs, Exchange};
use mae_core::show::{Song, Stem};
use mae_core::{file, library, Show};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};

/// A Blueprint file is read: which setlist?
pub struct Importing {
    x: Exchange,
    /// Name and number of songs of each setlist.
    lists: Vec<(String, usize)>,
}

/// Which song files to make.
pub(crate) enum NewSongs {
    /// From Blueprint: those not in the folder yet.
    Titles(Vec<Song>),
    /// One for each recording.
    Recordings(Vec<PathBuf>),
    /// Another one like this, next to it.
    Copy(PathBuf),
}

/// What became of them.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Made {
    files: Vec<PathBuf>,
    /// Songs that were in the folder already.
    there: usize,
    problems: Vec<String>,
}

impl App {
    pub(crate) fn ask_import(&mut self) {
        if !self.dialogs {
            return;
        }
        let d = rfd::FileDialog::new().add_filter("Showtime exchange file", &["json"]);
        if let Some(p) = d.pick_file() {
            self.import_file(&p);
        }
    }

    /// Read `path`; with one setlist it goes on at once.
    pub fn import_file(&mut self, path: &Path) {
        let read = std::fs::read_to_string(path)
            .map_err(|e| format!("{}: {e}", path.display()))
            .and_then(|t| read(&t));
        let x = match read {
            Ok(x) => x,
            Err(e) => return self.say(e, theme::ERROR),
        };
        if x.setlists.len() == 1 {
            return self.import_setlist(&x, 0);
        }
        let lists = x
            .setlists
            .iter()
            .enumerate()
            .map(|(n, s)| {
                let name = match s.name.trim() {
                    "" => format!("Setlist {}", n + 1),
                    name => name.to_string(),
                };
                (name, songs(&x, n).len())
            })
            .collect();
        self.importing = Some(Importing { x, lists });
    }

    fn import_setlist(&mut self, x: &Exchange, n: usize) {
        let songs = songs(x, n);
        if songs.is_empty() {
            self.say("This setlist has no songs".into(), theme::WARN);
            return;
        }
        self.make_songs(NewSongs::Titles(songs));
    }

    pub(crate) fn import_window(&mut self, ctx: &egui::Context) {
        let Some(i) = &self.importing else { return };
        let mut pick = None;
        let mut cancel = false;
        let r = look::modal(ctx, "import").show(ctx, |ui| {
            ui.set_width(420.0);
            look::modal_head(ui, Icon::Import, "Songs of which setlist?");
            let room = (ctx.content_rect().height() - 220.0).max(120.0);
            egui::ScrollArea::vertical()
                .max_height(room)
                .show(ui, |ui| {
                    for (n, (name, count)) in i.lists.iter().enumerate() {
                        let b = button(Icon::List, format!("{name} ({count} songs)"));
                        if ui.add(b.min_width(ui.available_width())).clicked() {
                            pick = Some(n);
                        }
                    }
                });
            ui.add_space(10.0);
            if ui.add(button(Icon::Close, "Cancel").quiet()).clicked() {
                cancel = true;
            }
        });
        if cancel || r.should_close() {
            self.importing = None;
        } else if let Some(n) = pick {
            if let Some(i) = self.importing.take() {
                self.import_setlist(&i.x, n);
            }
        }
    }

    /// New song files, made beside the window; [`App::take_made_songs`] puts
    /// them into the list.
    pub(crate) fn make_songs(&mut self, what: NewSongs) {
        if self.making_songs() {
            self.say(
                "Songs are being made already: try again in a moment".into(),
                theme::WARN,
            );
            return;
        }
        let (tx, rx) = channel();
        let (blank, dir) = (self.settings.blank(), self.settings.songs_dir());
        let ctx = self.ctx.clone();
        let started = std::thread::Builder::new()
            .name("new songs".into())
            .spawn(move || {
                let _ = tx.send(make(what, &blank, &dir));
                ctx.request_repaint();
            });
        match started {
            Ok(_) => self.start.making = Some(rx),
            Err(e) => self.say(format!("Could not start: {e}"), theme::ERROR),
        }
    }

    pub(crate) fn making_songs(&self) -> bool {
        self.start.making.is_some()
    }

    /// Per frame: songs that are ready go into the list.
    pub(crate) fn take_made_songs(&mut self) {
        let made = match self.start.making.as_ref().map(Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => return,
            Some(Ok(made)) => made,
            Some(Err(TryRecvError::Disconnected)) => Made {
                problems: vec!["the songs could not be made".into()],
                ..Made::default()
            },
        };
        self.start.making = None;
        if !made.files.is_empty() {
            self.settings.add_all(&made.files);
            self.start.select(made.files.first().cloned());
        }
        self.start.refresh = true;
        let color = match made.problems.is_empty() {
            true => theme::OK,
            false => theme::ERROR,
        };
        self.say(made.text(), color);
    }
}

impl Made {
    fn text(&self) -> String {
        let songs = |n: usize| match n {
            1 => "1 song".to_string(),
            n => format!("{n} songs"),
        };
        let mut parts = Vec::new();
        if !self.files.is_empty() {
            parts.push(format!("{} added to the list", songs(self.files.len())));
        }
        if self.there > 0 {
            parts.push(format!("{} in the folder already", songs(self.there)));
        }
        parts.extend(self.problems.iter().cloned());
        match parts.is_empty() {
            true => "No songs added".into(),
            false => parts.join("; "),
        }
    }
}

/// Make the files. Not on the window's thread.
fn make(what: NewSongs, blank: &Show, dir: &Path) -> Made {
    let mut made = Made::default();
    match what {
        NewSongs::Titles(songs) => {
            let mut there = titles_in(dir);
            for song in songs {
                if !there.insert(song.title.trim().to_lowercase()) {
                    made.there += 1;
                    continue;
                }
                made.write(blank, &song, dir);
            }
        }
        NewSongs::Recordings(files) => {
            for f in files {
                let name = file_title(&f);
                if let Err(e) = mae_audio::decode::info(&f) {
                    made.problems.push(format!("{name}: {e}"));
                    continue;
                }
                let song = Song {
                    title: name,
                    stems: vec![Stem {
                        id: 1,
                        file: refer(dir, &f),
                        role: "Song".into(),
                        ..Stem::default()
                    }],
                    ..Song::default()
                };
                made.write(blank, &song, dir);
            }
        }
        NewSongs::Copy(path) => match file::load(&path) {
            Ok(show) => match show.songs.first() {
                Some(song) => {
                    let old = match song.title.trim() {
                        "" => file_title(&path),
                        t => t.to_string(),
                    };
                    let song = Song {
                        title: format!("{old} copy"),
                        ..song.clone()
                    };
                    // Next to it: its audio is found from there.
                    made.write(&show, &song, path.parent().unwrap_or(dir));
                }
                None => made.problems.push("there is no song in the file".into()),
            },
            Err(e) => made.problems.push(e.to_string()),
        },
    }
    made
}

impl Made {
    /// A file of its own for `song`, with the rest from `like`.
    fn write(&mut self, like: &Show, song: &Song, dir: &Path) {
        let done = std::fs::create_dir_all(dir)
            .map_err(|e| format!("{}: {e}", dir.display()))
            .and_then(|()| {
                let path = library::free_path(dir, &song.title);
                file::save(&library::single(like, song), &path)
                    .map_err(|e| e.to_string())
                    .map(|()| path)
            });
        match done {
            Ok(path) => self.files.push(path),
            Err(e) => self.problems.push(e),
        }
    }
}

/// A title from a file's name.
pub(crate) fn file_title(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "New song".into())
}

/// The songs in the folder, in small letters.
fn titles_in(dir: &Path) -> HashSet<String> {
    library::files_in(dir)
        .iter()
        .map(|p| library::entry(p))
        .filter(|e| e.problem.is_none() && e.songs == 1)
        .map(|e| e.title.trim().to_lowercase())
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use mae_core::show::{Click, ClickSound};

    fn named(title: &str) -> Song {
        Song {
            title: title.into(),
            ..Song::default()
        }
    }

    #[test]
    fn a_setlist_becomes_files_and_only_once() {
        let dir = tempfile::tempdir().unwrap();
        let songs_dir = dir.path().join("Songs");
        let blank = Show {
            click: Click {
                sound: ClickSound::Tick,
                ..Click::default()
            },
            ..Show::default()
        };
        let titles = |t: &[&str]| NewSongs::Titles(t.iter().map(|t| named(t)).collect());
        let made = make(titles(&["Opening", "Ballad"]), &blank, &songs_dir);
        assert_eq!(
            made.files,
            [
                songs_dir.join("Opening.maestro"),
                songs_dir.join("Ballad.maestro")
            ]
        );
        assert_eq!(made.text(), "2 songs added to the list");
        let show = file::load(&made.files[0]).unwrap();
        assert_eq!((show.name.as_str(), show.songs.len()), ("Opening", 1));
        assert_eq!(show.click.sound, ClickSound::Tick);
        // Again, with one more: only that one is new.
        let made = make(
            titles(&["opening ", "Ballad", "Encore"]),
            &blank,
            &songs_dir,
        );
        assert_eq!(made.files, [songs_dir.join("Encore.maestro")]);
        assert_eq!(
            made.text(),
            "1 song added to the list; 2 songs in the folder already"
        );
    }

    #[test]
    fn a_copy_is_a_file_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Opening.maestro");
        let song = Song {
            bars: 12,
            ..named("Opening")
        };
        file::save(&library::single(&Show::default(), &song), &path).unwrap();
        let elsewhere = dir.path().join("Songs");
        let made = make(NewSongs::Copy(path.clone()), &Show::default(), &elsewhere);
        assert_eq!(made.files, [dir.path().join("Opening copy.maestro")]);
        let copy = file::load(&made.files[0]).unwrap();
        assert_eq!(copy.songs[0].title, "Opening copy");
        assert_eq!(copy.songs[0].bars, 12);
        assert_eq!(file::load(&path).unwrap().songs[0].title, "Opening");
    }

    #[test]
    fn what_is_no_recording_makes_no_song() {
        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("Demo.wav");
        std::fs::write(&bad, "not audio").unwrap();
        let made = make(
            NewSongs::Recordings(vec![bad]),
            &Show::default(),
            &dir.path().join("Songs"),
        );
        assert!(made.files.is_empty());
        assert!(made.text().starts_with("Demo: "), "{}", made.text());
    }
}
