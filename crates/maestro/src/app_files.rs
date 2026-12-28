//! The announcement files next to the song: which cue uses which, speaking
//! them again, deleting, and the spoken numbers of the count-in. Songs in
//! one folder share these files, so the other songs are looked at too.

use crate::app::App;
use crate::look;
use crate::say::{self, Voice};
use crate::theme;
use crate::ui_buttons::{button, icon_only, Icon};
use crate::ui_kit::{meta, sp};
use egui::{Grid, RichText, ScrollArea};
use mae_core::show::Show;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

/// The count-in numbers' job.
const COUNT: &str = say::COUNT_IN_DIR;

/// A file job that is done: song file, job, result.
pub(crate) type Made = (PathBuf, String, Result<(), String>);

/// What is in the folder, looked up beside the window.
#[derive(Default)]
struct Folder {
    list: Vec<say::File>,
    others: Others,
}

/// The announcements that other songs in the folder use.
#[derive(Default)]
struct Others {
    /// File to the songs that use it.
    used: BTreeMap<String, Vec<String>>,
    /// Files that could not be read: nobody knows what they use.
    unread: Vec<String>,
}

#[derive(Default)]
pub(crate) struct FilesWindow {
    /// None: not looked up yet.
    folder: Option<Folder>,
    looking: Option<mpsc::Receiver<Folder>>,
    /// Asking before deleting: a file, or all unused ones (`None`).
    confirm: Option<Option<String>>,
}

pub(crate) struct Jobs {
    pub(crate) busy: Vec<String>,
    made: (mpsc::Sender<Made>, mpsc::Receiver<Made>),
    /// Speaking the count-in failed for numbers up to this; not tried again by itself.
    pub(crate) count_failed: u32,
}

impl Default for Jobs {
    fn default() -> Self {
        Jobs {
            busy: Vec::new(),
            made: mpsc::channel(),
            count_failed: 0,
        }
    }
}

/// Who uses a file: the cues by song and text, or the count-in.
fn users(show: &Show, file: &str) -> Vec<String> {
    let mut v: Vec<String> = show
        .songs
        .iter()
        .flat_map(|s| {
            s.cues
                .iter()
                .filter(|c| c.audio == file)
                .map(move |c| format!("{}: {}", s.title, c.text))
        })
        .collect();
    let count = (1..=show.spoken_count_up_to()).any(|n| say::count_in_file(n) == file);
    if count {
        v.push("count-in".into());
    }
    v
}

/// What the other `.maestro` files next to `own` use. Old shows that were
/// split into songs count too.
fn others(dir: &Path, own: &Path) -> Others {
    let mut out = Others::default();
    let near = mae_core::library::files_in(dir)
        .into_iter()
        // Songs in deeper folders have announcements of their own.
        .filter(|p| p.parent() == Some(dir) && p.file_name() != own.file_name());
    for p in near {
        let name = p
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let Ok(show) = mae_core::file::load(&p) else {
            out.unread.push(name);
            continue;
        };
        let mut files: HashSet<String> = show
            .songs
            .iter()
            .flat_map(|s| &s.cues)
            .filter(|c| !c.audio.is_empty())
            .map(|c| c.audio.clone())
            .collect();
        files.extend((1..=show.spoken_count_up_to()).map(say::count_in_file));
        for f in files {
            out.used.entry(f).or_default().push(name.clone());
        }
    }
    out
}

/// The text a cue speaks into `file`, if one does.
fn spoken_text(show: &Show, file: &str) -> Option<String> {
    if let Some(n) = file
        .strip_prefix(COUNT)
        .and_then(|f| f.trim_start_matches('/').strip_suffix(".wav"))
        .filter(|n| n.parse::<u32>().is_ok())
    {
        return Some(n.to_string());
    }
    show.songs
        .iter()
        .flat_map(|s| &s.cues)
        .find(|c| c.audio == file && !c.text.trim().is_empty())
        .map(|c| c.text.clone())
}

fn size(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / f64::from(1 << 20)),
        b => format!("{} kB", b.div_ceil(1024)),
    }
}

/// Open a file or folder as a double-click would. Failures are ignored.
pub(crate) fn open(path: &Path) {
    let prog = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(prog)
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

impl App {
    fn song_dir(&self) -> Option<PathBuf> {
        self.doc
            .as_ref()
            .and_then(|d| d.path.parent())
            .map(Path::to_path_buf)
    }

    pub(crate) fn toggle_files(&mut self) {
        self.files = match self.files {
            Some(_) => None,
            None => Some(FilesWindow::default()),
        };
        self.refresh_files();
    }

    /// Look the folder up again, if the window is open.
    pub(crate) fn refresh_files(&mut self) {
        let Some(own) = self.doc.as_ref().map(|d| d.path.clone()) else {
            return;
        };
        let (Some(w), Some(dir)) = (&mut self.files, own.parent().map(Path::to_path_buf)) else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        let ctx = self.ctx.clone();
        let started = std::thread::Builder::new()
            .name("announcements".into())
            .spawn(move || {
                let _ = tx.send(Folder {
                    list: say::list(&dir),
                    others: others(&dir, &own),
                });
                ctx.request_repaint();
            });
        // An earlier look is out of date: its answer is dropped.
        w.looking = started.is_ok().then_some(rx);
    }

    /// Run `work` beside the window; its result comes back to `take_made`.
    fn job(&mut self, name: String, work: impl FnOnce() -> Result<(), String> + Send + 'static) {
        let Some(path) = self.doc.as_ref().map(|d| d.path.clone()) else {
            return;
        };
        if self.jobs.busy.contains(&name) {
            return;
        }
        let (tx, ctx, label) = (self.jobs.made.0.clone(), self.ctx.clone(), name.clone());
        let made = std::thread::Builder::new().spawn(move || {
            let _ = tx.send((path, label, work()));
            ctx.request_repaint();
        });
        match made {
            Ok(_) => self.jobs.busy.push(name),
            Err(e) => self.say(format!("Could not speak: {e}"), theme::ERROR),
        }
    }

    /// File jobs that are done.
    pub(crate) fn take_made(&mut self) {
        let mut any = false;
        let mut count_again = false;
        while let Ok((path, name, result)) = self.jobs.made.1.try_recv() {
            self.jobs.busy.retain(|b| *b != name);
            let here = self.doc.as_ref().is_some_and(|d| d.path == path);
            // Another song's count-in was in the way of this one's.
            count_again |= name == COUNT && !here;
            match result {
                Err(e) if here && name == COUNT => {
                    self.jobs.count_failed =
                        self.doc.as_ref().map_or(0, |d| d.show.spoken_count_up_to());
                    self.say(format!("Could not speak the count-in: {e}"), theme::ERROR);
                }
                Err(e) => self.say(format!("Could not speak {name}: {e}"), theme::ERROR),
                Ok(()) => any |= here,
            }
        }
        if count_again {
            self.complete_count();
        }
        if any {
            self.refresh_files();
            // The listener reads the new files and forgets its warnings about them.
            self.reload_listener();
        }
    }

    /// Speak the count-in numbers the song needs and that are missing.
    pub(crate) fn complete_count(&mut self) {
        let (Some(doc), Some(dir)) = (&self.doc, self.song_dir()) else {
            return;
        };
        let up_to = doc.show.spoken_count_up_to();
        if up_to == 0 || up_to <= self.jobs.count_failed || say::count_is_complete(&dir, up_to) {
            return;
        }
        let voice = self.settings.voice;
        self.job(COUNT.into(), move || {
            say::speak_count(&dir, up_to, voice, false)
        });
    }

    fn speak_count_again(&mut self, up_to: u32) {
        let Some(dir) = self.song_dir() else { return };
        self.jobs.count_failed = 0;
        let voice = self.settings.voice;
        self.job(COUNT.into(), move || {
            say::speak_count(&dir, up_to, voice, true)
        });
    }

    fn speak_file_again(&mut self, file: String, text: String) {
        let Some(dir) = self.song_dir() else { return };
        let voice = self.settings.voice;
        let f = file.clone();
        self.job(file, move || say::speak_again(&dir, &f, &text, voice));
    }

    /// Delete files; cues that used them are left without an announcement.
    fn delete_files(&mut self, files: &[String]) {
        let (Some(dir), Some(doc)) = (self.song_dir(), self.doc.as_mut()) else {
            return;
        };
        let before = doc.show.clone();
        let mut failed = Vec::new();
        for f in files {
            match say::delete(&dir, f) {
                Ok(()) => {
                    for c in doc.show.songs.iter_mut().flat_map(|s| &mut s.cues) {
                        if c.audio == *f {
                            c.audio.clear();
                        }
                    }
                }
                Err(e) => failed.push(format!("{f}: {e}")),
            }
        }
        self.edited(before);
        if !failed.is_empty() {
            self.say(
                format!("Could not delete {}", failed.join(", ")),
                theme::ERROR,
            );
        }
        self.refresh_files();
    }

    pub(crate) fn files_window(&mut self, ctx: &egui::Context) {
        let Some(dir) = self.song_dir() else { return };
        let (Some(w), Some(doc)) = (&mut self.files, &self.doc) else {
            return;
        };
        match w.looking.as_ref().map(mpsc::Receiver::try_recv) {
            Some(Ok(found)) => {
                w.folder = Some(found);
                w.looking = None;
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => w.looking = None,
            Some(Err(mpsc::TryRecvError::Empty)) | None => {}
        }
        let show = &doc.show;
        let busy = &self.jobs.busy;
        let empty = Folder::default();
        let folder = w.folder.as_ref().unwrap_or(&empty);
        // Nothing is deleted on old knowledge.
        let sure = w.folder.is_some() && w.looking.is_none();
        let confirm = w.confirm.as_ref().filter(|_| sure);
        let others = &folder.others;
        // Who uses a file: this song's cues, then the other songs.
        let all_users = |file: &str| {
            let mut v = users(show, file);
            v.extend(others.used.get(file).into_iter().flatten().cloned());
            v
        };
        let mut voice = self.settings.voice;
        let mut todo: Option<Todo> = None;
        let up_to = show.spoken_count_up_to();
        let unused: Vec<String> = folder
            .list
            .iter()
            .filter(|f| all_users(&f.name).is_empty())
            .map(|f| f.name.clone())
            .collect();
        let open_window = look::dialog(ctx, Icon::Sound, "Announcement files", 700.0, |ui| {
            let place = say::folder(&dir).to_string_lossy().to_string();
            ui.add(egui::Label::new(meta(&place)).truncate())
                .on_hover_text(&place);
            ui.add_space(sp::XS);
            ui.horizontal(|ui| {
                if ui
                    .add(button(Icon::Folder, "Open folder").small())
                    .clicked()
                {
                    todo = Some(Todo::OpenFolder);
                }
                if ui.add(button(Icon::Refresh, "Refresh").small()).clicked() {
                    todo = Some(Todo::Refresh);
                }
                ui.add_space(12.0);
                voice_choice(ui, &mut voice);
            });
            look::section(ui, "Spoken count-in");
            ui.horizontal_wrapped(|ui| {
                let complete = say::count_is_complete(&dir, up_to);
                let (text, color) = match up_to {
                    0 => (
                        "This song has no spoken count-in.".to_string(),
                        theme::MUTED,
                    ),
                    n if complete => (format!("The numbers 1 to {n} are ready."), theme::OK),
                    n => (
                        format!("Some of the numbers 1 to {n} are missing."),
                        theme::WARN,
                    ),
                };
                look::state(ui, color, &text);
                if busy.iter().any(|b| b == COUNT) {
                    ui.spinner();
                } else if up_to > 0
                    && ui
                        .add(button(Icon::Sound, "Speak the numbers again").small())
                        .on_hover_text("In the voice chosen above")
                        .clicked()
                {
                    todo = Some(Todo::CountAgain(up_to));
                }
            });
            look::section(ui, "Files");
            if w.folder.is_none() {
                ui.label(meta("Looking for the files…"));
            } else if folder.list.is_empty() {
                look::empty(
                    ui,
                    Icon::Sound,
                    "No announcement files yet. Speak a cue of the song, or give it a WAV file.",
                );
            }
            ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                Grid::new("say_files")
                    .striped(true)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        if !folder.list.is_empty() {
                            for h in ["File", "Length", "Size", "Used by", ""] {
                                ui.label(meta(h));
                            }
                            ui.end_row();
                        }
                        for f in &folder.list {
                            let short = f.name.strip_prefix(say::FOLDER).unwrap_or(&f.name);
                            ui.label(short.trim_start_matches('/'));
                            ui.label(f.seconds.map_or("?".into(), |s| format!("{s:.1} s")));
                            ui.label(size(f.bytes));
                            let who = all_users(&f.name);
                            let who_text = match who.len() {
                                0 => RichText::new("unused").color(theme::WARN),
                                1 => RichText::new(&who[0]),
                                n => RichText::new(format!("{} and {} more", who[0], n - 1)),
                            };
                            ui.label(who_text).on_hover_text(who.join("\n"));
                            ui.horizontal(|ui| {
                                if confirm == Some(&Some(f.name.clone())) {
                                    let warn = match who.len() {
                                        0 => "Delete?".to_string(),
                                        n => format!("Delete? Used {n} time(s)."),
                                    };
                                    ui.label(RichText::new(warn).color(theme::WARN));
                                    let b = button(Icon::Trash, "Delete").danger().small();
                                    if ui.add(b).clicked() {
                                        todo = Some(Todo::Delete(vec![f.name.clone()]));
                                    }
                                    let b = button(Icon::Close, "Keep").small();
                                    if ui.add(b).clicked() {
                                        todo = Some(Todo::Keep);
                                    }
                                    return;
                                }
                                let b = icon_only(Icon::Play, "Play it").quiet().small();
                                if ui.add(b).clicked() {
                                    todo = Some(Todo::Open(f.name.clone()));
                                }
                                if busy.contains(&f.name) {
                                    ui.spinner();
                                } else if let Some(text) = spoken_text(show, &f.name) {
                                    let b = button(Icon::Sound, "Speak again").quiet().small();
                                    let b = ui.add(b).on_hover_text(format!(
                                        "\"{text}\" in the voice chosen above"
                                    ));
                                    if b.clicked() {
                                        todo = Some(Todo::Again(f.name.clone(), text));
                                    }
                                }
                                let b = look::remove(Icon::Trash, "Delete");
                                if ui.add_enabled(sure, b).clicked() {
                                    todo = Some(Todo::Ask(Some(f.name.clone())));
                                }
                            });
                            ui.end_row();
                        }
                    });
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if confirm == Some(&None) && others.unread.is_empty() {
                    ui.label(
                        RichText::new(format!("Delete {} unused file(s)?", unused.len()))
                            .color(theme::WARN),
                    );
                    if ui.add(button(Icon::Trash, "Delete").danger()).clicked() {
                        todo = Some(Todo::Delete(unused.clone()));
                    }
                    if ui.add(button(Icon::Close, "Keep")).clicked() {
                        todo = Some(Todo::Keep);
                    }
                } else {
                    let ok = sure && !unused.is_empty() && others.unread.is_empty();
                    let r = ui
                        .add_enabled(ok, button(Icon::Trash, "Delete unused files"))
                        .on_hover_text("Files that no song in this folder uses");
                    if r.clicked() {
                        todo = Some(Todo::Ask(None));
                    }
                    if !others.unread.is_empty() {
                        let text = format!(
                            "Cannot tell what is unused: {} cannot be read",
                            others.unread.join(", ")
                        );
                        look::state(ui, theme::WARN, &text);
                    }
                }
            });
        });
        if voice != self.settings.voice {
            self.settings.voice = voice;
            self.settings.save();
        }
        if !open_window {
            self.files = None;
            return;
        }
        match todo {
            None => {}
            Some(Todo::OpenFolder) => {
                let _ = std::fs::create_dir_all(say::folder(&dir));
                open(&say::folder(&dir));
            }
            Some(Todo::Refresh) => self.refresh_files(),
            Some(Todo::Open(f)) => open(&dir.join(f)),
            Some(Todo::Again(f, text)) => self.speak_file_again(f, text),
            Some(Todo::CountAgain(n)) => self.speak_count_again(n),
            Some(Todo::Ask(what)) => {
                if let Some(w) = &mut self.files {
                    w.confirm = Some(what);
                }
            }
            Some(Todo::Keep) => {
                if let Some(w) = &mut self.files {
                    w.confirm = None;
                }
            }
            Some(Todo::Delete(files)) => {
                if let Some(w) = &mut self.files {
                    w.confirm = None;
                }
                self.delete_files(&files);
            }
        }
    }
}

enum Todo {
    OpenFolder,
    Refresh,
    Open(String),
    Again(String, String),
    CountAgain(u32),
    Ask(Option<String>),
    Keep,
    Delete(Vec<String>),
}

/// Who speaks announcements and the count-in on this computer.
pub(crate) fn voice_choice(ui: &mut egui::Ui, voice: &mut Voice) {
    ui.label(RichText::new("Voice").color(theme::MUTED))
        .on_hover_text("Speaks announcements and the spoken count-in");
    egui::ComboBox::from_id_salt("voice")
        .width(90.0)
        .selected_text(voice.label())
        .show_ui(ui, |ui| {
            for v in Voice::ALL {
                ui.selectable_value(voice, v, v.label());
            }
        });
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use mae_core::show::{Cue, Song};

    #[test]
    fn files_know_their_cues_and_texts() {
        let show = Show {
            songs: vec![Song {
                title: "Opener".into(),
                count_in: 1,
                spoken_count: true,
                cues: vec![Cue {
                    text: "Chorus".into(),
                    audio: "Announcements/Chorus.wav".into(),
                    ..Cue::default()
                }],
                ..Song::default()
            }],
            ..Show::default()
        };
        assert_eq!(users(&show, "Announcements/Chorus.wav"), ["Opener: Chorus"]);
        assert_eq!(users(&show, "Announcements/Count-in/4.wav"), ["count-in"]);
        assert!(users(&show, "Announcements/Count-in/5.wav").is_empty());
        assert!(users(&show, "Announcements/Old.wav").is_empty());
        assert_eq!(
            spoken_text(&show, "Announcements/Chorus.wav").unwrap(),
            "Chorus"
        );
        assert_eq!(
            spoken_text(&show, "Announcements/Count-in/7.wav").unwrap(),
            "7"
        );
        assert_eq!(spoken_text(&show, "Announcements/Old.wav"), None);
        assert_eq!(size(500), "1 kB");
        assert_eq!(size(3 << 20), "3.0 MB");
    }
}
