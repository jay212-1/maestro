//! The window: the open song, saving and undoing, the bars around the page.

use crate::settings::{Defaults, Settings};
use crate::theme;
use crate::ui_buttons::{button, icon_only, Icon};
use crate::ui_kit::{sp, ts};
use egui::{Color32, RichText, Slider, ViewportCommand};
use mae_audio::listen::Listener;
use mae_core::export::Cut;
use mae_core::ipc::{AudioSettings, PreviewAt, Status, ToEngine};
use mae_core::show::{Kind, Song};
use mae_core::{file, library, Show};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// A change is written this long after the last edit.
const SAVE_AFTER: Duration = Duration::from_millis(800);
/// An edit reaches the listener this long after it was made.
const LOAD_AFTER: Duration = Duration::from_millis(200);
/// Edits closer together than this are undone together.
const UNDO_STEP: Duration = Duration::from_secs(1);
const MAX_UNDO: usize = 100;
const NOTICE: Duration = Duration::from_secs(6);
/// Something went wrong: longer, so it can be read.
const PROBLEM: Duration = Duration::from_secs(15);

/// The open file. Its show holds exactly one song.
pub struct Doc {
    pub show: Show,
    pub path: PathBuf,
    pub dirty: bool,
    /// The last edit (or the last try to save it).
    changed: Instant,
}

/// An old show with several songs: asking whether to make a file of each.
pub struct Split {
    path: PathBuf,
    show: Show,
    songs: usize,
}

/// An announcement that was made: song file, text, WAV file.
type Spoken = (PathBuf, String, Result<String, String>);

pub struct App {
    pub settings: Settings,
    pub doc: Option<Doc>,
    /// `None` in tests.
    pub listener: Option<Listener>,
    /// What the listener said last.
    pub status: Status,
    /// Without a listener (tests): what would have been sent.
    pub sent: Vec<ToEngine>,
    /// The preview output window is open.
    pub audio: Option<AudioSettings>,
    /// The start window's list and form.
    pub start: crate::app_start::StartState,
    pub importing: Option<crate::app_import::Importing>,
    /// File dialogs (off in tests).
    pub dialogs: bool,
    /// Asking whether to split an old show.
    pub split: Option<Split>,
    pub(crate) about_open: bool,
    pub(crate) ctx: egui::Context,
    /// Announcements being spoken: song file and text.
    pub(crate) speaking: Vec<(PathBuf, String)>,
    pub(crate) spoken: (mpsc::Sender<Spoken>, mpsc::Receiver<Spoken>),
    /// The announcement files window is open.
    pub(crate) files: Option<crate::app_files::FilesWindow>,
    pub(crate) jobs: crate::app_files::Jobs,
    /// The song and its beats, worked out once.
    pub(crate) edit_time: crate::song_time::Shown,
    pub(crate) waves: crate::app_stems::Waves,
    pub(crate) export: Option<crate::app_export::ExportWindow>,
    pub(crate) export_job: Option<crate::app_export::ExportJob>,
    /// Listening: where the listener said it was, and when.
    pub(crate) preview_seen: Option<(PreviewAt, Instant)>,
    /// The marker: where listening starts.
    pub(crate) cursor: f64,
    /// Which part of the song the timeline shows.
    pub(crate) view: crate::app_timeline::View,
    /// Levels of the click and of the audio when listening.
    pub(crate) preview_db: (f32, f32),
    /// Finding the song's tempo.
    pub(crate) tempo_job: Option<crate::app_tempo::TempoJob>,
    /// How long the song's audio is.
    pub(crate) audio_lengths: crate::app_lengths::Lengths,
    /// Beats tapped along with the song.
    pub(crate) tap: crate::app_tempo::Taps,
    /// Taps on a row of the tempo table.
    pub(crate) row_taps: Vec<(usize, Instant)>,
    pub(crate) tc_edit: crate::app_edit::TcEdit,
    /// The listener does not have the latest edit yet.
    load_at: Option<Instant>,
    undo: Vec<Show>,
    /// What was undone, until the next edit.
    redo: Vec<Show>,
    undo_at: Option<Instant>,
    /// All is saved and the window may close.
    closing: bool,
    told_pulse: Option<Instant>,
    notice: Option<(String, Color32, Instant)>,
}

impl App {
    pub fn new(ctx: &egui::Context, open: Option<PathBuf>) -> Self {
        theme::apply(ctx);
        let mut app = App {
            settings: Settings::load(),
            doc: None,
            listener: None,
            status: Status::default(),
            sent: Vec::new(),
            audio: None,
            start: Default::default(),
            importing: None,
            dialogs: true,
            split: None,
            about_open: false,
            ctx: ctx.clone(),
            speaking: Vec::new(),
            spoken: mpsc::channel(),
            files: None,
            jobs: Default::default(),
            edit_time: Default::default(),
            waves: Default::default(),
            export: None,
            export_job: None,
            preview_seen: None,
            cursor: 0.0,
            view: Default::default(),
            preview_db: (-6.0, 0.0),
            tempo_job: None,
            audio_lengths: Default::default(),
            tap: Default::default(),
            row_taps: Vec::new(),
            tc_edit: Default::default(),
            load_at: None,
            undo: Vec::new(),
            redo: Vec::new(),
            undo_at: None,
            closing: false,
            told_pulse: None,
            notice: None,
        };
        if let Some(p) = open {
            app.open(&p);
        }
        app
    }

    // -------------------------------------------------------------- file

    /// A new file with this song, opened. False: nothing changed (the
    /// message says why).
    pub fn create(&mut self, path: &Path, mut song: Song) -> bool {
        if !self.save() {
            return false;
        }
        // "Song 1.5" must not lose its ".5".
        let path = match path.extension() {
            Some(e) if e.eq_ignore_ascii_case(file::EXTENSION) => path.to_path_buf(),
            _ => {
                let mut p = path.as_os_str().to_owned();
                p.push(".");
                p.push(file::EXTENSION);
                PathBuf::from(p)
            }
        };
        if path.exists() {
            let text = format!("Could not make the song: {} exists already", path.display());
            self.say(text, theme::ERROR);
            return false;
        }
        song.id = 1;
        song.kind = Kind::Song;
        if song.title.trim().is_empty() {
            song.title = stem(&path);
        }
        // Click and export as in the song closed last.
        let show = Show {
            name: song.title.clone(),
            songs: vec![song],
            ..self.settings.blank()
        };
        if let Err(e) = file::save(&show, &path) {
            self.say(format!("Could not make the song: {e}"), theme::ERROR);
            return false;
        }
        let ok = self.close_song();
        if ok {
            self.set_doc(show, path);
        }
        ok
    }

    /// Open a song. An old show with several songs asks first (see `Split`).
    pub fn open(&mut self, path: &Path) {
        // Saved first: it may be the same file. Read before the open song is
        // closed: it stays if this one cannot be opened.
        if !self.save() {
            return;
        }
        let mut show = match file::load(path) {
            Ok(show) => show,
            Err(e) => {
                let text = format!("Could not open {}: {e}", path.display());
                return self.say(text, theme::ERROR);
            }
        };
        let path = std::path::absolute(path).unwrap_or(path.to_path_buf());
        if library::needs_split(&show) {
            let songs = show.songs.iter().filter(|s| !s.is_text()).count();
            if songs == 0 {
                let text = format!("There is no song in {}", path.display());
                return self.say(text, theme::WARN);
            }
            self.split = Some(Split { path, show, songs });
            return;
        }
        library::ensure_song(&mut show, &stem(&path));
        if !self.close_song() {
            return;
        }
        if let Err(e) = file::backup(&path) {
            tracing::warn!("backup: {e}");
        }
        self.set_doc(show, path);
    }

    fn set_doc(&mut self, show: Show, path: PathBuf) {
        // Absolute: the list must find it from anywhere.
        let path = std::path::absolute(&path).unwrap_or(path);
        self.settings.remember(&path);
        self.undo.clear();
        self.redo.clear();
        self.undo_at = None;
        self.cursor = 0.0;
        self.view = Default::default();
        self.tap = Default::default();
        self.row_taps.clear();
        self.tc_edit = Default::default();
        self.load_at = Some(Instant::now());
        self.doc = Some(Doc {
            show,
            path,
            dirty: false,
            changed: Instant::now(),
        });
        self.files = None;
        self.export = None;
        self.jobs.count_failed = 0;
        self.complete_count();
    }

    pub(crate) fn ask_open(&mut self) {
        if !self.dialogs {
            return;
        }
        let mut d = rfd::FileDialog::new().add_filter("Maestro song", &[file::EXTENSION]);
        if let Some(dir) = self.settings.recent.first().and_then(|p| p.parent()) {
            d = d.set_directory(dir);
        }
        if let Some(p) = d.pick_file() {
            self.open(&p);
        }
    }

    /// The form for a new song, on the start window.
    fn new_song(&mut self) {
        if self.close_song() {
            self.open_new_form();
        }
    }

    /// True when nothing is left to save.
    pub fn save(&mut self) -> bool {
        let Some(doc) = &mut self.doc else {
            return true;
        };
        if !doc.dirty {
            return true;
        }
        doc.changed = Instant::now();
        match file::save(&doc.show, &doc.path) {
            Ok(()) => {
                doc.dirty = false;
                true
            }
            Err(e) => {
                self.say(format!("Could not save: {e}"), theme::ERROR);
                false
            }
        }
    }

    /// Back to the list of songs. False (and the song stays open) when it
    /// could not be saved.
    pub fn close_song(&mut self) -> bool {
        if !self.save() {
            return false;
        }
        if self.doc.is_some() {
            self.keep_defaults();
            self.load_at = None;
            self.send(ToEngine::PreviewStop);
            self.send(ToEngine::Load {
                show: Box::default(),
                dir: PathBuf::new(),
            });
            self.stop_detect();
            self.doc = None;
            self.preview_seen = None;
            self.files = None;
            self.export = None;
        }
        self.start.refresh = true;
        true
    }

    /// The next new song sounds and is exported like this one.
    fn keep_defaults(&mut self) {
        let Some(doc) = &self.doc else { return };
        let mut export = doc.show.export.clone();
        // Of an old show with its setlist in one file.
        export.cut = Cut::Songs;
        export.start_tc = None;
        let new = Defaults {
            click: Some(doc.show.click),
            export: Some(export),
            screen: Some(doc.show.screen),
        };
        if self.settings.defaults != new {
            self.settings.defaults = new;
            self.settings.save();
        }
    }

    /// Make a file of each song of the show that was asked about.
    fn split_now(&mut self) {
        let Some(s) = self.split.take() else { return };
        if !self.close_song() {
            return;
        }
        let made = match library::split(&s.show, &s.path) {
            Ok(made) => made,
            Err(e) => {
                let text = format!("Could not split {}: {e}", s.path.display());
                return self.say(text, theme::ERROR);
            }
        };
        self.settings.add_all(&made);
        // Its songs are in the list now; the file itself stays.
        self.settings.remove(&s.path);
        self.start.refresh = true;
        let old = s.path.file_name().unwrap_or_default().to_string_lossy();
        let text = match made.len() {
            1 => format!("1 song made from {old}"),
            n => format!("{n} songs made from {old}"),
        };
        self.say(text, theme::OK);
    }

    // ---------------------------------------------------------- listener

    /// To the listener; it gets the latest edits first.
    pub(crate) fn send(&mut self, m: ToEngine) {
        if self.load_at.is_some() {
            self.load_listener();
        }
        match &self.listener {
            Some(l) => l.send(m),
            None => self.sent.push(m),
        }
    }

    fn load_listener(&mut self) {
        self.load_at = None;
        let Some(d) = &self.doc else { return };
        let dir = self.dir();
        let mut show = d.show.clone();
        for s in &mut show.songs {
            *s = self.audio_lengths.measured(s, &dir);
        }
        let load = ToEngine::Load {
            show: Box::new(show),
            dir,
        };
        self.send(load);
    }

    /// The listener reads the song again (and the files it uses).
    pub(crate) fn reload_listener(&mut self) {
        self.load_at.get_or_insert_with(Instant::now);
    }

    /// Where the song is heard now, in song time; none: not listening.
    pub(crate) fn heard(&self) -> Option<f64> {
        let id = self.song()?.id;
        self.preview_seen
            .filter(|(p, _)| p.song == id)
            .map(|(p, at)| p.secs + at.elapsed().as_secs_f64())
    }

    /// Listen to the song from `from` on.
    pub(crate) fn listen_from(&mut self, from: f64) {
        let Some(song) = self.song().map(|s| s.id) else {
            return;
        };
        let (click_db, audio_db) = self.preview_db;
        self.send(ToEngine::Preview {
            song,
            from,
            click_db,
            audio_db,
        });
    }

    /// Listen from the marker, or stop listening.
    pub(crate) fn listen_key(&mut self) {
        match self.preview_seen.is_some() {
            true => self.send(ToEngine::PreviewStop),
            false => self.listen_from(self.cursor),
        }
    }

    /// Put the marker at `t`; what is heard goes on from there.
    pub(crate) fn seek(&mut self, t: f64) {
        self.cursor = t.max(0.0);
        if self.heard().is_some() {
            self.listen_from(self.cursor);
        }
    }

    /// The marker one bar on or back.
    fn step_bar(&mut self, on: bool) {
        let at = self.heard().unwrap_or(self.cursor);
        // While listening it is a little past the bar already.
        let past = if self.heard().is_some() { 0.4 } else { 0.01 };
        let dir = self.dir();
        let Some(song) = self.doc.as_ref().and_then(|d| d.show.songs.first()) else {
            return;
        };
        let song = self.audio_lengths.measured(song, &dir);
        let beats = &self.edit_time.get(&song).beats;
        let mut bars = beats.iter().filter(|b| b.beat == 1).map(|b| b.t);
        let to = match on {
            true => bars.find(|t| *t > at + 0.01),
            false => Some(bars.take_while(|t| *t < at - past).last().unwrap_or(0.0)),
        };
        if let Some(t) = to {
            self.seek(t);
        }
    }

    /// Space, Esc, T and the arrows, while nothing is typed.
    fn keys(&mut self, ctx: &egui::Context) {
        use egui::Key;
        if ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        let pressed: Vec<Key> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        repeat: false,
                        modifiers,
                        ..
                    } if modifiers.is_none() => Some(*key),
                    _ => None,
                })
                .collect()
        });
        for k in pressed {
            match k {
                Key::Space => self.listen_key(),
                Key::Escape if self.preview_seen.is_some() => self.send(ToEngine::PreviewStop),
                Key::T => self.tap_key(),
                Key::Home => self.seek(0.0),
                Key::ArrowLeft => self.step_bar(false),
                Key::ArrowRight => self.step_bar(true),
                _ => {}
            }
        }
    }

    /// Why nothing can be heard.
    pub(crate) fn silent(&self) -> Option<String> {
        let a = &self.status.audio;
        a.device
            .is_empty()
            .then(|| a.error.clone().unwrap_or("no audio device yet".into()))
    }

    // -------------------------------------------------------------- song

    /// The one song of the open file.
    pub(crate) fn song(&self) -> Option<&Song> {
        self.doc.as_ref()?.show.songs.first()
    }

    /// The song's folder.
    pub(crate) fn dir(&self) -> PathBuf {
        let d = self.doc.as_ref().and_then(|d| d.path.parent());
        d.map(Path::to_path_buf).unwrap_or_default()
    }

    /// Change something of the file; it can be undone.
    pub(crate) fn change<R>(&mut self, f: impl FnOnce(&mut Show) -> R) -> Option<R> {
        let doc = self.doc.as_mut()?;
        let before = doc.show.clone();
        let r = f(&mut doc.show);
        self.edited(before);
        Some(r)
    }

    /// The show was `before` until now.
    pub(crate) fn edited(&mut self, before: Show) {
        let Some(doc) = self.doc.as_mut().filter(|d| d.show != before) else {
            return;
        };
        if let Some(s) = doc.show.songs.first() {
            if doc.show.name != s.title {
                doc.show.name = s.title.clone();
            }
        }
        doc.dirty = true;
        doc.changed = Instant::now();
        self.load_at.get_or_insert_with(Instant::now);
        if self.undo_at.is_none_or(|t| t.elapsed() > UNDO_STEP) {
            self.undo.push(before);
            if self.undo.len() > MAX_UNDO {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.undo_at = Some(Instant::now());
    }

    pub fn undo(&mut self) {
        let (Some(doc), Some(show)) = (&self.doc, self.undo.pop()) else {
            return;
        };
        self.redo.push(doc.show.clone());
        self.back_to(show);
    }

    pub fn redo(&mut self) {
        let (Some(doc), Some(show)) = (&self.doc, self.redo.pop()) else {
            return;
        };
        self.undo.push(doc.show.clone());
        self.back_to(show);
    }

    fn back_to(&mut self, show: Show) {
        let Some(doc) = &mut self.doc else { return };
        doc.show = show;
        doc.dirty = true;
        doc.changed = Instant::now();
        self.undo_at = None;
        self.load_at = Some(Instant::now());
    }

    // ---------------------------------------------------------- messages

    pub(crate) fn say(&mut self, text: String, color: Color32) {
        if color == theme::ERROR {
            tracing::error!("{text}");
        }
        self.notice = Some((text, color, Instant::now()));
    }

    /// The message at the bottom, while it is shown.
    pub fn notice_text(&self) -> Option<&str> {
        self.notice().map(|(t, _)| t)
    }

    pub(crate) fn notice(&self) -> Option<(&str, Color32)> {
        self.notice
            .as_ref()
            .filter(|(_, c, at)| {
                at.elapsed()
                    < match *c == theme::OK {
                        true => NOTICE,
                        false => PROBLEM,
                    }
            })
            .map(|(t, c, _)| (t.as_str(), *c))
    }

    /// How it looks here, for Pulse (see `suite_status`), twice a second.
    fn tell_pulse(&mut self) {
        if !crate::suite_status::on()
            || self
                .told_pulse
                .is_some_and(|t| t.elapsed() < Duration::from_millis(500))
        {
            return;
        }
        self.told_pulse = Some(Instant::now());
        crate::suite_status::set(match &self.doc {
            Some(doc) => crate::suite_status::State {
                show: Some(doc.show.name.clone()),
                live: false,
                unsaved: doc.dirty,
                errors: self.status.warnings.clone(),
                warnings: Vec::new(),
                files: crate::app_lengths::files(&doc.show, &self.dir()),
            },
            None => Default::default(),
        });
    }

    // ------------------------------------------------------------- frame

    /// Per frame, before drawing.
    pub fn logic(&mut self, ctx: &egui::Context) {
        if let Some(l) = &self.listener {
            let (status, at) = l.status_at();
            self.status = status;
            self.preview_seen = self.status.preview.map(|p| (p, at));
        }
        self.tell_pulse();
        self.poll_library();
        self.poll_tempo();
        self.take_spoken();
        self.take_made();
        // A question is open: the keys belong to it.
        let asking = self.split.is_some() || self.importing.is_some();
        if self.doc.is_some() && !asking {
            self.keys(ctx);
        }
        let cmd = egui::Modifiers::COMMAND;
        // A text field undoes its own typing.
        if self.doc.is_some() && !asking && ctx.memory(|m| m.focused().is_none()) {
            // With Shift first: the plain shortcut takes it too.
            let (redo, undo) = ctx.input_mut(|i| {
                (
                    i.consume_key(cmd | egui::Modifiers::SHIFT, egui::Key::Z)
                        || i.consume_key(cmd, egui::Key::Y),
                    i.consume_key(cmd, egui::Key::Z),
                )
            });
            if redo {
                self.redo();
            } else if undo {
                self.undo();
            }
        }
        let dir = self.dir();
        if let Some(d) = &self.doc {
            if self.audio_lengths.update(&d.show, &dir, ctx) {
                self.load_at.get_or_insert_with(Instant::now);
            }
        }
        if let Some(t) = self.load_at {
            match LOAD_AFTER.checked_sub(t.elapsed()) {
                Some(d) if !d.is_zero() => ctx.request_repaint_after(d),
                _ => self.load_listener(),
            }
        }
        let (save, open, new) = ctx.input_mut(|i| {
            (
                i.consume_key(cmd, egui::Key::S),
                i.consume_key(cmd, egui::Key::O),
                i.consume_key(cmd, egui::Key::N),
            )
        });
        if save && self.doc.is_some() && self.save() {
            self.say("Saved".into(), theme::OK);
        }
        if open && !asking {
            self.ask_open();
        }
        if new && !asking {
            self.new_song();
        }
        self.take_files(ctx);
        if self
            .doc
            .as_ref()
            .is_some_and(|d| d.dirty && d.changed.elapsed() >= SAVE_AFTER)
        {
            self.save();
        }
        if self.doc.as_ref().is_some_and(|d| d.dirty) {
            ctx.request_repaint_after(SAVE_AFTER);
        }
        if self.notice().is_some() {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.closing {
            match self.save() {
                true => self.closing = true,
                false => ctx.send_viewport_cmd(ViewportCommand::CancelClose),
            }
        }
    }

    /// Files dropped on the window or opened from the desktop.
    fn take_files(&mut self, ctx: &egui::Context) {
        let mut files = crate::open_files::take();
        files.extend(ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect::<Vec<_>>()
        }));
        if files.is_empty() {
            return;
        }
        let (songs, other): (Vec<PathBuf>, Vec<PathBuf>) = files.into_iter().partition(|p| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(file::EXTENSION))
        });
        let audio: Vec<PathBuf> = other
            .into_iter()
            .filter(|p| crate::app_stems::is_audio(p))
            .collect();
        if !audio.is_empty() {
            match self.doc.is_some() {
                true => self.add_stems(audio),
                false => self.songs_from_audio(audio),
            }
        }
        match songs.as_slice() {
            [] => {}
            [one] => self.open(one),
            all => {
                let all: Vec<PathBuf> = all
                    .iter()
                    .map(|p| std::path::absolute(p).unwrap_or(p.clone()))
                    .collect();
                self.settings.add_all(&all);
                self.start.refresh = true;
                self.say(format!("{} songs are in the list", all.len()), theme::OK);
            }
        }
    }

    /// The window is ending.
    pub fn on_exit(&mut self) {
        self.save();
        self.keep_defaults();
        self.stop_detect();
        self.end_export();
        // Stops the sound.
        self.listener = None;
    }

    pub fn ui_root(&mut self, ui: &mut egui::Ui) {
        let bar = |y| {
            egui::Frame::NONE
                .fill(theme::PANEL)
                .inner_margin(egui::Margin::symmetric(12, y))
        };
        if self.doc.is_some() {
            egui::Panel::top("top_bar")
                .frame(bar(8))
                .show(ui, |ui| self.top_bar(ui));
        }
        egui::Panel::bottom("status_bar")
            .frame(bar(5))
            .show(ui, |ui| self.status_bar(ui));
        // The bar above may have closed the song.
        let open = self.doc.is_some();
        if open {
            egui::Panel::bottom("transport")
                .frame(bar(8))
                .show(ui, |ui| self.transport(ui));
        }
        // The start window fills all of it with its banner.
        let margin = match open {
            true => egui::Margin::symmetric(18, 14),
            false => egui::Margin::ZERO,
        };
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(theme::BG).inner_margin(margin))
            .show(ui, |ui| match open {
                true => self.edit_page(ui),
                false => self.start_page(ui),
            });
        let ctx = ui.ctx().clone();
        self.audio_window(&ctx);
        self.about_window(&ctx);
        self.files_window(&ctx);
        self.export_window(&ctx);
        self.import_window(&ctx);
        self.split_window(&ctx);
        if let Some((text, color)) = self.notice().filter(|_| self.doc.is_some()) {
            // Above the bars at the bottom.
            let place = (egui::Align2::RIGHT_BOTTOM, -96.0);
            crate::look::toast(&ctx, text, color, place);
        }
        crate::look::focus_ring(&ctx);
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let mut close = ui
                .add(button(Icon::List, "Songs"))
                .on_hover_text("Back to the list of songs; this one is saved")
                .clicked();
            let file = ui.add(button(Icon::File, "File").quiet());
            egui::Popup::menu(&file).show(|ui| close |= self.file_menu(ui));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.tools(ui);
                let room = ui.available_width() - 20.0;
                if let Some(s) = self.song().filter(|_| room > 90.0) {
                    let title = match s.title.trim() {
                        "" => "Untitled song",
                        t => t,
                    };
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add_space(10.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(title)
                                    .size(ts::TITLE)
                                    .color(crate::ui_kit::c::TEXT_STRONG),
                            )
                            .truncate(),
                        );
                    });
                }
            });
            if close {
                self.close_song();
            }
        });
    }

    /// The windows of the editor, from right to left.
    fn tools(&mut self, ui: &mut egui::Ui) {
        if ui
            .add(button(Icon::Export, "Export").primary())
            .on_hover_text("Click, cues and audio as MP3 or WAV files")
            .clicked()
        {
            self.toggle_export();
        }
        let tool = |icon, text: &str, on: bool| button(icon, text).quiet().selected(on);
        if ui
            .add(tool(Icon::Settings, "Preview output", self.audio.is_some()))
            .on_hover_text("Where listening is heard")
            .clicked()
        {
            self.audio = match self.audio {
                Some(_) => None,
                None => Some(self.status.settings.clone()),
            };
        }
        if ui
            .add(tool(Icon::Sound, "Announcements", self.files.is_some()))
            .on_hover_text("The announcement files and the spoken count-in")
            .clicked()
        {
            self.toggle_files();
        }
    }

    /// True: the song is to be closed.
    fn file_menu(&mut self, ui: &mut egui::Ui) -> bool {
        ui.set_min_width(200.0);
        let item = |ui: &mut egui::Ui, t: &str, k: &str| {
            let hit = ui.add(egui::Button::new(t).shortcut_text(k)).clicked();
            if hit {
                ui.close();
            }
            hit
        };
        if item(ui, "New song…", "Cmd/Ctrl+N") {
            self.new_song();
        }
        if item(ui, "Open…", "Cmd/Ctrl+O") {
            self.ask_open();
        }
        if item(ui, "Save", "Cmd/Ctrl+S") && self.save() {
            self.say("Saved".into(), theme::OK);
        }
        ui.separator();
        if item(ui, "Import from Blueprint…", "") {
            self.ask_import();
        }
        ui.separator();
        if item(ui, "Undo", "Cmd/Ctrl+Z") {
            self.undo();
        }
        if item(ui, "Redo", "Cmd/Ctrl+Shift+Z") {
            self.redo();
        }
        ui.separator();
        let close = item(ui, "Close song", "");
        ui.separator();
        if item(ui, "About Maestro", "") {
            self.about_open = true;
        }
        close
    }

    /// Listening: start and stop, where it is, how loud.
    fn transport(&mut self, ui: &mut egui::Ui) {
        let heard = self.heard();
        if heard.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(40));
        }
        let at = heard.unwrap_or(self.cursor);
        let dir = self.dir();
        let Some(song) = self.doc.as_ref().and_then(|d| d.show.songs.first()) else {
            return;
        };
        let song = self.audio_lengths.measured(song, &dir);
        let time = self.edit_time.get(&song);
        let beat = time.beat_at(at).copied();
        let place = match beat {
            Some(b) if b.bar < 1 => format!("count-in  {}", b.beat),
            Some(b) => format!("bar {}  beat {}", b.bar, b.beat),
            None => "before bar 1".into(),
        };
        let bpm = beat.map_or(String::new(), |b| format!("{:.1} BPM", b.bpm));
        let length = match time.end < mae_core::tempo::OPEN_END {
            true => format!(" / {}", crate::app_edit::mmss(time.end)),
            false => String::new(),
        };
        let clock = format!("{}{length}", crate::app_edit::mmss(at));
        ui.horizontal(|ui| {
            // On what the listener says, not on the song: it can always be stopped.
            let (icon, text) = match self.preview_seen.is_some() {
                true => (Icon::Stop, "Stop"),
                false => (Icon::Play, "Listen"),
            };
            if ui
                .add(button(icon, text).primary().min_width(104.0))
                .on_hover_text("The song with click and cues, from the marker (Space)")
                .clicked()
            {
                self.listen_key();
            }
            if ui
                .add(icon_only(Icon::Previous, "Back to the start").quiet())
                .clicked()
            {
                self.seek(0.0);
            }
            ui.add_space(sp::S);
            ui.label(
                RichText::new(place)
                    .size(ts::TITLE)
                    .color(crate::ui_kit::c::TEXT_STRONG),
            );
            ui.add_space(sp::S);
            ui.label(RichText::new(clock).color(theme::TEXT));
            ui.add_space(sp::S);
            ui.label(RichText::new(bpm).color(theme::MUTED));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Narrow windows: shorter sliders, nothing falls off the edge.
                ui.spacing_mut().slider_width =
                    ((ui.available_width() - 270.0) / 2.0).clamp(40.0, 130.0);
                let mut set = false;
                let (click, audio) = &mut self.preview_db;
                for (name, db) in [("Audio", audio), ("Click", click)] {
                    let r = ui.add(Slider::new(db, -40.0..=6.0).suffix(" dB"));
                    ui.label(RichText::new(name).color(theme::MUTED))
                        .on_hover_text("Only for listening here; the export has levels of its own");
                    // Heard once it is let go: each change starts the song
                    // again from where it is.
                    set |= r.drag_stopped() || (r.changed() && !r.dragged());
                }
                if let Some(now) = self.heard().filter(|_| set) {
                    self.listen_from(now);
                }
            });
        });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let (text, color) = match self.silent() {
                Some(e) => (format!("Preview output: {e}"), theme::WARN),
                None => {
                    let a = &self.status.audio;
                    (format!("{}  {} Hz", a.device, a.rate), theme::OK)
                }
            };
            crate::look::state(ui, color, &text);
            let w = &self.status.warnings;
            if let Some(first) = w.first() {
                ui.separator();
                let t = match w.len() {
                    1 => first.clone(),
                    n => format!("{n} warnings"),
                };
                crate::look::state(ui, theme::WARN, &t).on_hover_text(w.join("\n"));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(d) = &self.doc {
                    let t = if d.dirty { "Not saved yet" } else { "Saved" };
                    ui.label(crate::ui_kit::meta(t))
                        .on_hover_text(d.path.display().to_string());
                }
            });
        });
    }

    /// "This file holds 12 songs": split it or leave it.
    fn split_window(&mut self, ctx: &egui::Context) {
        let Some(s) = &self.split else { return };
        let (head, text) = match s.songs {
            1 => (
                "This file holds a song and texts.".to_string(),
                "Maestro now keeps one file per song, without texts for a conductor screen: a new \
                 file is made next to it, the old file stays as it is."
                    .to_string(),
            ),
            n => (
                format!("This file holds {n} songs."),
                format!(
                    "Maestro now keeps one file per song: {n} new files are made next to it, the \
                     old file stays as it is."
                ),
            ),
        };
        let mut answer = None;
        let r = crate::look::modal(ctx, "split").show(ctx, |ui| {
            ui.set_width(440.0);
            crate::look::modal_head(ui, Icon::List, &head);
            ui.label(text);
            ui.label(crate::ui_kit::meta(s.path.display().to_string()));
            ui.add_space(sp::M);
            ui.horizontal(|ui| {
                if ui.add(button(Icon::Check, "Split").primary()).clicked() {
                    answer = Some(true);
                }
                if ui.add(button(Icon::Close, "Cancel")).clicked() {
                    answer = Some(false);
                }
            });
        });
        if answer.is_none() && r.should_close() {
            answer = Some(false);
        }
        match answer {
            None => {}
            Some(true) => self.split_now(),
            Some(false) => self.split = None,
        }
    }
}

/// A file's name without its ending.
fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
}
