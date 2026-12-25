//! The window: the open show, EDIT and SHOW, the top bar and the status bar.

use crate::settings::Settings;
use crate::theme;
use crate::ui_buttons::{button, Icon, H};
use egui::{Color32, RichText, ViewportCommand};
use mae_core::ipc::{AudioSettings, Status, ToEngine};
use mae_core::show::{Id, Song};
use mae_core::{file, Show};
use mae_engine::link::{EngineState, Link};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// A change is written this long after the last edit.
const SAVE_AFTER: Duration = Duration::from_millis(800);
/// An edit reaches the engine this long after it was made.
const LOAD_AFTER: Duration = Duration::from_millis(200);
/// Edits closer together than this are undone together.
const UNDO_STEP: Duration = Duration::from_secs(1);
const MAX_UNDO: usize = 100;
const NOTICE: Duration = Duration::from_secs(6);
/// Something went wrong: longer, so it can be read.
const PROBLEM: Duration = Duration::from_secs(15);

/// EDIT (prepare) and SHOW (nothing can be changed by accident).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Edit,
    Show,
}

pub struct Doc {
    pub show: Show,
    pub path: PathBuf,
    pub dirty: bool,
    /// The last edit (or the last try to save it).
    changed: Instant,
}

/// What a confirmed "leave show mode" leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    Edit,
    Quit,
}

/// An announcement that was made: show, song, text, file.
type Spoken = (PathBuf, Id, String, Result<String, String>);

pub struct App {
    pub settings: Settings,
    pub doc: Option<Doc>,
    pub mode: Mode,
    /// `None` in tests.
    pub link: Option<Link>,
    /// What the engine said last.
    pub status: Status,
    /// Without a link (tests): what would have been sent.
    pub sent: Vec<ToEngine>,
    /// The song being edited; none: the show's settings.
    pub edit: Option<Id>,
    /// The audio window is open.
    pub audio: Option<AudioSettings>,
    /// The start screen's form.
    pub start: crate::app_start::StartState,
    /// The new show is being set up: which step.
    pub setup: Option<crate::app_setup::Step>,
    pub importing: Option<crate::app_import::Importing>,
    /// The NDI name being typed.
    pub(crate) ndi_name: Option<String>,
    /// NDI settings the engine may not have answered yet.
    pub(crate) ndi_sent: Option<(mae_core::ipc::NdiSettings, Instant)>,
    pub(crate) about_open: bool,
    pub displays: Vec<crate::app_screen::Disp>,
    pub(crate) displays_at: Option<std::time::Instant>,
    pub(crate) clock: mae_view::clock::ViewClock,
    pub(crate) shown: mae_view::clock::Shown,
    pub(crate) screen_started: Option<std::time::Instant>,
    pub(crate) screen_open: bool,
    pub(crate) frames: crate::app_screen::FrameMeter,
    pub(crate) sync: Option<crate::app_sync::SyncWindow>,
    pub(crate) tc_edit: crate::app_sync::TcEdit,
    pub(crate) ctx: egui::Context,
    pub(crate) taps: Vec<(usize, Instant)>,
    pub(crate) speaking: Vec<(Id, String)>,
    pub(crate) spoken: (mpsc::Sender<Spoken>, mpsc::Receiver<Spoken>),
    /// The announcement files window is open.
    pub(crate) files: Option<crate::app_files::FilesWindow>,
    pub(crate) jobs: crate::app_files::Jobs,
    /// The song being edited and its beats, worked out once.
    pub(crate) edit_time: mae_view::clock::Shown,
    pub(crate) waves: crate::app_stems::Waves,
    pub(crate) export: Option<crate::app_export::ExportWindow>,
    pub(crate) export_job: Option<crate::app_export::ExportJob>,
    /// Listening in the editor: where the engine said it was, and when.
    pub(crate) preview_seen: Option<(mae_core::ipc::PreviewAt, Instant)>,
    /// Where listening starts, per song.
    pub(crate) cursor: std::collections::HashMap<Id, f64>,
    /// Which part of a song the timeline shows.
    pub(crate) views: std::collections::HashMap<Id, crate::app_timeline::View>,
    /// Levels of the click and of the audio when listening.
    pub(crate) preview_db: (f32, f32),
    /// Finding a song's tempo.
    pub(crate) tempo_job: Option<crate::app_tempo::TempoJob>,
    /// Lengths for the setlist, worked out once per change.
    pub(crate) lengths: std::collections::HashMap<Id, (Song, f64)>,
    /// How long the songs' audio is.
    pub(crate) audio_lengths: crate::app_lengths::Lengths,
    pub(crate) seen_selected: Option<Id>,
    /// The engine does not have the latest edit yet.
    load_at: Option<Instant>,
    undo: Vec<Show>,
    /// What was undone, until the next edit.
    redo: Vec<Show>,
    undo_at: Option<Instant>,
    /// File dialogs (off in tests).
    pub dialogs: bool,
    ask: Option<Ask>,
    /// The person confirmed closing the window.
    closing: bool,
    told_pulse: Option<Instant>,
    notice: Option<(String, Color32, Instant)>,
}

impl App {
    pub fn new(ctx: &egui::Context, open: Option<PathBuf>, show_mode: bool) -> Self {
        theme::apply(ctx);
        let mut app = App {
            settings: Settings::load(),
            doc: None,
            mode: Mode::Edit,
            link: None,
            status: Status::default(),
            sent: Vec::new(),
            edit: None,
            audio: None,
            start: Default::default(),
            setup: None,
            importing: None,
            ndi_name: None,
            about_open: false,
            displays: Vec::new(),
            displays_at: None,
            clock: Default::default(),
            shown: Default::default(),
            screen_started: None,
            screen_open: false,
            frames: Default::default(),
            sync: None,
            tc_edit: Default::default(),
            ctx: ctx.clone(),
            taps: Vec::new(),
            speaking: Vec::new(),
            spoken: mpsc::channel(),
            files: None,
            jobs: Default::default(),
            edit_time: Default::default(),
            waves: Default::default(),
            export: None,
            export_job: None,
            preview_seen: None,
            cursor: Default::default(),
            views: Default::default(),
            preview_db: (-6.0, 0.0),
            tempo_job: None,
            lengths: Default::default(),
            seen_selected: None,
            load_at: None,
            audio_lengths: Default::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            ndi_sent: None,
            undo_at: None,
            dialogs: true,
            ask: None,
            closing: false,
            told_pulse: None,
            notice: None,
        };
        if let Some(p) = open {
            app.open(&p);
            if show_mode && app.doc.is_some() {
                app.mode = Mode::Show;
            }
        }
        app
    }

    // -------------------------------------------------------------- show

    /// False: the show that was open stays (the message says why).
    pub fn create(&mut self, path: &Path) -> bool {
        // The open show first: the new one may replace its file.
        if self.busy() || !self.save() {
            return false;
        }
        // "Tour 1.5" must not lose its ".5".
        let path = match path.extension() {
            Some(e) if e == file::EXTENSION => path.to_path_buf(),
            _ => {
                let mut p = path.as_os_str().to_owned();
                p.push(".");
                p.push(file::EXTENSION);
                PathBuf::from(p)
            }
        };
        let show = Show {
            name: path
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default(),
            ..Show::default()
        };
        if let Err(e) = file::save(&show, &path) {
            self.say(format!("Could not create the show: {e}"), theme::ERROR);
            return false;
        }
        let ok = self.close_show();
        if ok {
            self.set_doc(show, path);
        }
        ok
    }

    pub fn open(&mut self, path: &Path) {
        // Saved first: it may be the same file. Read before the open show is
        // closed: it stays if this one cannot be opened.
        if self.busy() || !self.save() {
            return;
        }
        match file::load(path) {
            Ok(show) => {
                if !self.close_show() {
                    return;
                }
                if let Err(e) = file::backup(path) {
                    tracing::warn!("backup: {e}");
                }
                self.set_doc(show, path.to_path_buf());
            }
            Err(e) => self.say(
                format!("Could not open {}: {e}", path.display()),
                theme::ERROR,
            ),
        }
    }

    fn set_doc(&mut self, show: Show, path: PathBuf) {
        // Absolute: a restarted window may start in another folder.
        let path = std::path::absolute(&path).unwrap_or(path);
        self.settings.remember(&path);
        self.finish_setup();
        self.mode = Mode::Edit;
        self.edit = show.songs.first().map(|s| s.id);
        self.undo.clear();
        self.redo.clear();
        self.cursor.clear();
        self.views.clear();
        self.taps.clear();
        self.undo_at = None;
        self.load_at = Some(Instant::now());
        self.doc = Some(Doc {
            show,
            path,
            dirty: false,
            changed: Instant::now(),
        });
        self.files = None;
        self.complete_count();
    }

    pub(crate) fn ask_create(&mut self) {
        if !self.dialogs {
            return;
        }
        let dir = crate::settings::default_show_dir();
        let _ = std::fs::create_dir_all(&dir);
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("Maestro show", &[file::EXTENSION])
            .set_directory(dir)
            .set_file_name(format!("New show.{}", file::EXTENSION))
            .save_file()
        {
            if self.create(&p) {
                self.start_setup();
            }
        }
    }

    pub(crate) fn ask_open(&mut self) {
        if !self.dialogs {
            return;
        }
        let mut d = rfd::FileDialog::new().add_filter("Maestro show", &[file::EXTENSION]);
        if let Some(dir) = self.settings.recent.first().and_then(|p| p.parent()) {
            d = d.set_directory(dir);
        }
        if let Some(p) = d.pick_file() {
            self.open(&p);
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

    /// The timecode runs a song: no other show now.
    fn busy(&mut self) -> bool {
        let busy = self.doc.is_some() && self.status.playing.is_some();
        if busy {
            self.say(
                "The timecode is running a song: stop it there first".into(),
                theme::WARN,
            );
        }
        busy
    }

    /// False (and the show stays open) when it could not be saved.
    fn close_show(&mut self) -> bool {
        if self.busy() {
            return false;
        }
        let ok = self.save();
        if ok && self.doc.is_some() {
            self.load_at = None;
            self.send(ToEngine::Load {
                show: Box::default(),
                dir: PathBuf::new(),
            });
        }
        if ok {
            self.stop_detect();
            self.doc = None;
            self.mode = Mode::Edit;
            self.finish_setup();
        }
        ok
    }

    /// To the engine; it gets the latest edits first.
    pub(crate) fn send(&mut self, m: ToEngine) {
        if self.load_at.is_some() {
            self.load_engine();
        }
        match &self.link {
            Some(l) => l.send(m),
            None => self.sent.push(m),
        }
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
        let live = self.mode == Mode::Show;
        let mut errors = Vec::new();
        let mut warnings = Vec::new();
        if let Some(doc) = &self.doc {
            if !self.connected() {
                errors.push("the engine is not running".to_string());
            }
            errors.extend(self.status.warnings.iter().cloned());
            if let Some(e) = &self.status.tc.error {
                errors.push(format!("timecode: {e}"));
            }
            if live && self.status.tc.state == "lost" {
                warnings.push("timecode lost".to_string());
            }
            if !self.status.ndi.problem.is_empty() {
                errors.push(format!("NDI: {}", self.status.ndi.problem));
            }
            crate::suite_status::set(crate::suite_status::State {
                show: Some(doc.show.name.clone()),
                live,
                unsaved: doc.dirty,
                errors,
                warnings,
                files: crate::app_lengths::files(&doc.show, &self.dir()),
            });
        } else {
            crate::suite_status::set(Default::default());
        }
    }

    /// The show's folder.
    pub(crate) fn dir(&self) -> PathBuf {
        let d = self.doc.as_ref().and_then(|d| d.path.parent());
        d.map(Path::to_path_buf).unwrap_or_default()
    }

    fn load_engine(&mut self) {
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

    /// The engine reads the show again (and the files it uses).
    pub(crate) fn reload_engine(&mut self) {
        self.load_at.get_or_insert_with(Instant::now);
    }

    /// The show was `before` until now.
    pub(crate) fn edited(&mut self, before: Show) {
        let Some(doc) = self.doc.as_mut().filter(|d| d.show != before) else {
            return;
        };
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
        if self.edit.is_some_and(|id| doc.show.song(id).is_none()) {
            self.edit = None;
        }
        self.undo_at = None;
        self.load_at = Some(Instant::now());
    }

    pub(crate) fn connected(&self) -> bool {
        match &self.link {
            Some(l) => matches!(l.state(), EngineState::Running { .. }),
            None => true,
        }
    }

    /// Why nothing can be heard.
    pub(crate) fn silent(&self) -> Option<String> {
        if !self.connected() {
            return Some("the engine is not running".into());
        }
        let a = &self.status.audio;
        a.device
            .is_empty()
            .then(|| a.error.clone().unwrap_or("no audio device".into()))
    }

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

    // ------------------------------------------------------------- frame

    /// Per frame, before drawing.
    pub fn logic(&mut self, ctx: &egui::Context) {
        if let Some(l) = &self.link {
            let (status, at) = l.status_at();
            self.status = status;
            // Not back to the old value while the engine answers.
            match &self.ndi_sent {
                Some((s, t)) if t.elapsed() < Duration::from_millis(500) => {
                    self.status.ndi.settings = s.clone();
                }
                _ => self.ndi_sent = None,
            }
            self.clock.observe(self.status.playing.as_ref(), at);
            self.preview_seen = self.status.preview.map(|p| (p, at));
        }
        self.tell_pulse();
        self.poll_tempo();
        self.take_spoken();
        self.take_made();
        let editable = self.mode == Mode::Edit;
        // Not while setting up: Space would start a song.
        if self.doc.is_some() && self.ask.is_none() && self.setup.is_none() {
            self.keys(ctx);
        }
        // A text field undoes its own typing.
        if editable && ctx.memory(|m| m.focused().is_none()) {
            let cmd = egui::Modifiers::COMMAND;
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
                self.lengths.clear();
                self.load_at.get_or_insert_with(Instant::now);
            }
        }
        if let Some(t) = self.load_at {
            match LOAD_AFTER.checked_sub(t.elapsed()) {
                Some(d) if !d.is_zero() => ctx.request_repaint_after(d),
                _ => self.load_engine(),
            }
        }
        let cmd = egui::Modifiers::COMMAND;
        let (save, open, new) = ctx.input_mut(|i| {
            (
                i.consume_key(cmd, egui::Key::S),
                i.consume_key(cmd, egui::Key::O),
                i.consume_key(cmd, egui::Key::N),
            )
        });
        if save && self.save() {
            self.say("Saved".into(), theme::OK);
        }
        if open && editable {
            self.ask_open();
        }
        if new && editable {
            self.ask_create();
        }
        let mut files = crate::open_files::take();
        files.extend(ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect::<Vec<_>>()
        }));
        let audio: Vec<PathBuf> = files
            .iter()
            .filter(|p| crate::app_stems::is_audio(p))
            .cloned()
            .collect();
        if !audio.is_empty() && editable && self.mode == Mode::Edit {
            self.add_stems(audio);
        }
        let wanted = files
            .into_iter()
            .find(|p| p.extension().is_some_and(|e| e == file::EXTENSION));
        if let Some(p) = wanted {
            if editable {
                self.open(&p);
            } else {
                self.say("Show mode: no other show is opened".into(), theme::WARN);
            }
        }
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
        if let Some(l) = &self.link {
            l.set_open(
                self.doc.as_ref().map(|d| d.path.clone()),
                self.mode == Mode::Show,
            );
            if l.state() == EngineState::Busy {
                // Another window is open already; this one must not edit too.
                self.closing = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.closing {
            if self.mode == Mode::Show || self.status.playing.is_some() {
                self.ask = Some(Ask::Quit);
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            } else if self.save() {
                self.closing = true;
            } else {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            }
        }
    }

    /// The window is ending. Without a confirmed quit the engine keeps
    /// running in show mode, and brings the window back.
    pub fn on_exit(&mut self) {
        self.save();
        if let Some(l) = &self.link {
            if self.closing || (self.mode == Mode::Edit && self.status.playing.is_none()) {
                l.quit();
            }
        }
    }

    pub fn ui_root(&mut self, ui: &mut egui::Ui) {
        let bar = |y| {
            egui::Frame::NONE
                .fill(theme::PANEL)
                .inner_margin(egui::Margin::symmetric(12, y))
        };
        let setup = self.setup.filter(|_| self.doc.is_some());
        let main = self.doc.is_some() && setup.is_none();
        if main {
            egui::Panel::top("top_bar")
                .frame(bar(8))
                .show(ui, |ui| self.top_bar(ui));
        }
        egui::Panel::bottom("status_bar")
            .frame(bar(5))
            .show(ui, |ui| self.status_bar(ui));
        let editing = self.mode == Mode::Edit;
        if main {
            egui::Panel::bottom("transport")
                .frame(bar(8))
                .show(ui, |ui| self.transport(ui));
            egui::Panel::left("setlist")
                .frame(bar(10))
                .resizable(false)
                .exact_size(300.0)
                .show(ui, |ui| match editing {
                    true => self.setlist_edit(ui),
                    false => self.setlist_show(ui),
                });
        }
        // Start screen and setup fill the window with their banner.
        let margin = match main {
            true => egui::Margin::symmetric(18, 14),
            false => egui::Margin::ZERO,
        };
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(theme::BG).inner_margin(margin))
            .show(ui, |ui| {
                if let Some(step) = setup {
                    self.setup_page(ui, step);
                } else if self.doc.is_none() {
                    self.start_page(ui);
                } else if editing {
                    self.edit_page(ui);
                } else {
                    self.show_page(ui);
                }
            });
        if editing && setup.is_none() {
            self.audio_window(ui.ctx());
            self.sync_window(ui.ctx());
            self.screen_settings(ui.ctx());
            self.about_window(ui.ctx());
            self.files_window(ui.ctx());
            self.export_window(ui.ctx());
        }
        // Also during the setup: a Blueprint file with several setlists asks which.
        self.import_window(ui.ctx());
        self.screen_window(ui.ctx());
        self.ask_window(ui.ctx());
        if let Some((text, color)) = self.notice().filter(|_| self.doc.is_some()) {
            // It hides neither the timecode nor the buttons of the setup.
            let place = match main {
                true => (egui::Align2::RIGHT_BOTTOM, -96.0),
                false => (egui::Align2::RIGHT_TOP, 16.0),
            };
            crate::look::toast(ui.ctx(), text, color, place);
        }
        if editing {
            crate::look::focus_ring(ui.ctx());
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let editable = self.mode == Mode::Edit;
        let narrow = ui.available_width() < 1040.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if !(narrow && editable) {
                let (m, _) = ui.allocate_exact_size(egui::Vec2::splat(H), egui::Sense::hover());
                crate::app_start::maestro_mark(ui.painter(), m);
            }
            let file = ui.add_enabled(editable, button(Icon::File, "File").quiet());
            egui::Popup::menu(&file).show(|ui| self.file_menu(ui));
            ui.add_space(6.0);
            for (m, icon, label, hint) in [
                (Mode::Edit, Icon::Edit, "Edit", "Prepare the show"),
                (
                    Mode::Show,
                    Icon::Screen,
                    "Show",
                    "During the show: nothing can be changed",
                ),
            ] {
                let on = self.mode == m;
                let b = button(icon, label).selected(on);
                if ui.add(b).on_hover_text(hint).clicked() && !on {
                    match m {
                        // Never lock a show whose last edits are not on disk.
                        Mode::Show if self.save() => {
                            if self.preview_seen.is_some() {
                                self.send(ToEngine::PreviewStop);
                            }
                            // Nothing changes the show from here on.
                            self.stop_detect();
                            self.export = None;
                            self.mode = Mode::Show;
                            self.audio = None;
                            self.sync = None;
                            self.screen_open = false;
                            self.files = None;
                            self.seen_selected = None;
                        }
                        Mode::Show => {}
                        Mode::Edit => self.ask = Some(Ask::Edit),
                    }
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if editable {
                    self.tools(ui, narrow);
                } else {
                    ui.label(crate::ui_kit::meta("Nothing can be changed here"));
                    let (r, _) =
                        ui.allocate_exact_size(egui::Vec2::splat(14.0), egui::Sense::hover());
                    crate::ui_buttons::paint(ui.painter(), r, Icon::Lock, theme::BRAND);
                }
                let room = ui.available_width() - 20.0;
                if let Some(d) = self.doc.as_ref().filter(|_| room > 90.0) {
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add_space(10.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(&d.show.name)
                                    .size(crate::ui_kit::ts::TITLE)
                                    .color(crate::ui_kit::c::TEXT_STRONG),
                            )
                            .truncate(),
                        );
                    });
                }
            });
        });
    }

    /// The windows of the editor, from right to left.
    fn tools(&mut self, ui: &mut egui::Ui, narrow: bool) {
        let tool = |icon, text: &str, on: bool| {
            let b = button(icon, text).quiet().selected(on);
            if narrow {
                b.small()
            } else {
                b
            }
        };
        if ui
            .add(tool(Icon::Clock, "Timecode", self.sync.is_some()))
            .on_hover_text("Where the timecode for the conductor screens comes from")
            .clicked()
        {
            self.toggle_sync();
        }
        if ui
            .add(tool(Icon::Screen, "Screen", self.screen_open))
            .on_hover_text("The monitor and the NDI source of the conductor screen")
            .clicked()
        {
            self.toggle_screen();
        }
        if ui
            .add(tool(Icon::Settings, "Preview output", self.audio.is_some()))
            .on_hover_text("Where listening in the editor is heard")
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
        if ui
            .add(tool(Icon::Export, "Export", self.export.is_some()))
            .on_hover_text("Click tracks, cues and stems as audio files")
            .clicked()
        {
            self.toggle_export();
        }
    }

    fn file_menu(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(200.0);
        let item = |ui: &mut egui::Ui, t: &str, k: &str| {
            let hit = ui.add(egui::Button::new(t).shortcut_text(k)).clicked();
            if hit {
                ui.close();
            }
            hit
        };
        if item(ui, "New show…", "Cmd/Ctrl+N") {
            self.ask_create();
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
        if item(ui, "Close show", "") {
            self.close_show();
        }
        ui.separator();
        if item(ui, "About Maestro", "") {
            self.about_open = true;
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if let Some(l) = &self.link {
                let (text, color) = match l.state() {
                    EngineState::Running { .. } => ("Engine running", crate::ui_kit::Status::Ok),
                    EngineState::Starting => ("Engine starting", crate::ui_kit::Status::Warn),
                    EngineState::Silent => ("Engine not responding", crate::ui_kit::Status::Error),
                    EngineState::Busy => ("Maestro is already open", crate::ui_kit::Status::Warn),
                };
                crate::look::state(ui, color.color(), text);
                let n = l.restarts();
                if n > 0 {
                    ui.label(
                        RichText::new(format!("restarted {n}×"))
                            .small()
                            .color(theme::WARN),
                    );
                }
                ui.separator();
            }
            let (text, color) = match self.silent() {
                Some(e) => (format!("Preview output: {e}"), theme::WARN),
                None => {
                    let a = &self.status.audio;
                    (format!("{}  {} Hz", a.device, a.rate), theme::OK)
                }
            };
            crate::look::state(ui, color, &text);
            for (text, color) in [self.screen_line(), self.ndi_line(), self.tc_line()]
                .into_iter()
                .flatten()
            {
                ui.separator();
                crate::look::state(ui, color, &text);
            }
            let w = &self.status.warnings;
            if !w.is_empty() {
                ui.separator();
                let t = match w.len() {
                    1 => w[0].clone(),
                    n => format!("{n} warnings"),
                };
                crate::look::state(ui, theme::WARN, &t).on_hover_text(w.join("\n"));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(d) = &self.doc {
                    let t = if d.dirty { "Not saved yet" } else { "Saved" };
                    ui.label(RichText::new(t).small().color(theme::MUTED));
                }
            });
        });
    }

    fn ask_window(&mut self, ctx: &egui::Context) {
        let Some(ask) = self.ask else { return };
        let (icon, text, yes) = match ask {
            Ask::Edit => (Icon::Unlock, "Leave show mode?", "Leave show mode"),
            Ask::Quit => (Icon::Power, "Quit Maestro?", "Quit Maestro"),
        };
        let mut answer = None;
        let r = crate::look::modal(ctx, "ask").show(ctx, |ui| {
            ui.set_width(380.0);
            crate::look::modal_head(ui, icon, text);
            if ask == Ask::Edit {
                ui.label("From then on the show can be changed again.");
            }
            if ask == Ask::Quit {
                ui.label("The conductor screens go black and stop following the timecode.");
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let (keep, stay) = match self.mode {
                    Mode::Show => (Icon::Lock, "Stay in show mode"),
                    Mode::Edit => (Icon::Close, "Cancel"),
                };
                if ui.add(button(keep, stay)).clicked() {
                    answer = Some(false);
                }
                if ui.add(button(icon, yes).danger()).clicked() {
                    answer = Some(true);
                }
            });
        });
        if answer.is_none() && r.should_close() {
            answer = Some(false);
        }
        match answer {
            None => return,
            Some(false) => {}
            Some(true) if ask == Ask::Edit => self.mode = Mode::Edit,
            Some(true) => {
                self.closing = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
        self.ask = None;
    }
}
