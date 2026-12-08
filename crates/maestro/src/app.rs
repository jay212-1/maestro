//! The window: the open show, EDIT and SHOW, the top bar and the status bar.

use crate::settings::Settings;
use crate::theme;
use egui::{Color32, RichText, ViewportCommand};
use mae_core::{file, Show};
use mae_engine::link::{EngineState, Link};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A change is written this long after the last edit.
const SAVE_AFTER: Duration = Duration::from_millis(800);
const NOTICE: Duration = Duration::from_secs(6);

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

pub struct App {
    pub settings: Settings,
    pub doc: Option<Doc>,
    pub mode: Mode,
    /// `None` in tests.
    pub link: Option<Link>,
    /// File dialogs (off in tests).
    pub dialogs: bool,
    ask: Option<Ask>,
    /// The person confirmed closing the window.
    closing: bool,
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
            dialogs: true,
            ask: None,
            closing: false,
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

    pub fn create(&mut self, path: &Path) {
        if !self.close_show() {
            return;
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
        match file::save(&show, &path) {
            Ok(()) => self.set_doc(show, path),
            Err(e) => self.say(format!("Could not create the show: {e}"), theme::ERROR),
        }
    }

    pub fn open(&mut self, path: &Path) {
        if !self.close_show() {
            return;
        }
        match file::load(path) {
            Ok(show) => self.set_doc(show, path.to_path_buf()),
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
        self.mode = Mode::Edit;
        self.doc = Some(Doc {
            show,
            path,
            dirty: false,
            changed: Instant::now(),
        });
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
            self.create(&p);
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

    /// False (and the show stays open) when it could not be saved.
    fn close_show(&mut self) -> bool {
        let ok = self.save();
        if ok {
            self.doc = None;
            self.mode = Mode::Edit;
        }
        ok
    }

    fn say(&mut self, text: String, color: Color32) {
        if color == theme::ERROR {
            tracing::error!("{text}");
        }
        self.notice = Some((text, color, Instant::now()));
    }

    pub(crate) fn notice(&self) -> Option<(&str, Color32)> {
        self.notice
            .as_ref()
            .filter(|(_, _, at)| at.elapsed() < NOTICE)
            .map(|(t, c, _)| (t.as_str(), *c))
    }

    // ------------------------------------------------------------- frame

    /// Per frame, before drawing.
    pub fn logic(&mut self, ctx: &egui::Context) {
        let editable = self.mode == Mode::Edit;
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
            if self.mode == Mode::Show {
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
            if self.closing || self.mode == Mode::Edit {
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
        if self.doc.is_some() {
            egui::Panel::top("top_bar")
                .frame(bar(8))
                .show(ui, |ui| self.top_bar(ui));
        }
        egui::Panel::bottom("status_bar")
            .frame(bar(5))
            .show(ui, |ui| self.status_bar(ui));
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(theme::BG)
                    .inner_margin(egui::Margin::symmetric(18, 14)),
            )
            .show(ui, |ui| {
                if self.doc.is_some() {
                    self.show_page(ui);
                } else {
                    self.start_page(ui);
                }
            });
        self.ask_window(ui.ctx());
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Maestro")
                    .strong()
                    .color(theme::BRAND)
                    .size(16.0),
            );
            ui.separator();
            let editable = self.mode == Mode::Edit;
            ui.add_enabled_ui(editable, |ui| {
                ui.menu_button("File", |ui| self.file_menu(ui));
            });
            if let Some(d) = &self.doc {
                ui.label(RichText::new(&d.show.name).strong().size(15.0));
            }
            ui.add_space(16.0);
            for (m, label, hint) in [
                (Mode::Edit, "EDIT", "Prepare the show"),
                (
                    Mode::Show,
                    "SHOW",
                    "During the show: nothing can be changed",
                ),
            ] {
                let on = self.mode == m;
                let (ink, fill) = match on {
                    true => (theme::ON_BRAND, theme::BRAND),
                    false => (theme::MUTED, theme::CARD),
                };
                let b = egui::Button::new(RichText::new(label).strong().color(ink)).fill(fill);
                if ui.add(b.selected(on)).on_hover_text(hint).clicked() && !on {
                    match m {
                        // Never lock a show whose last edits are not on disk.
                        Mode::Show if self.save() => self.mode = Mode::Show,
                        Mode::Show => {}
                        Mode::Edit => self.ask = Some(Ask::Edit),
                    }
                }
            }
        });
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
        if item(ui, "Close show", "") {
            self.close_show();
        }
    }

    fn show_page(&mut self, ui: &mut egui::Ui) {
        let editable = self.mode == Mode::Edit;
        let Some(doc) = &mut self.doc else { return };
        let before = doc.show.clone();
        ui.add_enabled_ui(editable, |ui| {
            let l = ui.label("Show name");
            ui.add(egui::TextEdit::singleline(&mut doc.show.name).desired_width(420.0))
                .labelled_by(l.id);
            ui.add_space(8.0);
            let l = ui.label("Notes");
            ui.add(
                egui::TextEdit::multiline(&mut doc.show.notes)
                    .desired_width(420.0)
                    .desired_rows(6),
            )
            .labelled_by(l.id);
        });
        if doc.show != before {
            doc.dirty = true;
            doc.changed = Instant::now();
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if let Some(l) = &self.link {
                let (text, color) = match l.state() {
                    EngineState::Running { .. } => ("Engine running", theme::OK),
                    EngineState::Starting => ("Engine starting", theme::WARN),
                    EngineState::Silent => ("Engine not responding", theme::ERROR),
                    EngineState::Busy => ("Maestro is already open", theme::WARN),
                };
                let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                ui.painter().circle_filled(r.center(), 4.0, color);
                ui.label(RichText::new(text).small().color(color));
                let n = l.restarts();
                if n > 0 {
                    ui.label(
                        RichText::new(format!("restarted {n}×"))
                            .small()
                            .color(theme::WARN),
                    );
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(d) = &self.doc {
                    let t = if d.dirty { "Not saved yet" } else { "Saved" };
                    ui.label(RichText::new(t).small().color(theme::MUTED));
                }
                if let Some((text, color)) = self.notice() {
                    ui.label(RichText::new(text).small().color(color));
                }
            });
        });
    }

    fn ask_window(&mut self, ctx: &egui::Context) {
        let Some(ask) = self.ask else { return };
        let (text, yes) = match ask {
            Ask::Edit => ("Leave show mode?", "Leave show mode"),
            Ask::Quit => ("Quit Maestro during the show?", "Quit Maestro"),
        };
        let mut answer = None;
        let r = egui::Modal::new(egui::Id::unique("ask")).show(ctx, |ui| {
            ui.set_width(340.0);
            ui.heading(text);
            if ask == Ask::Quit {
                ui.label("Click and cues stop for everyone.");
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button("Stay in show mode").clicked() {
                    answer = Some(false);
                }
                if ui.button(RichText::new(yes).color(theme::ERROR)).clicked() {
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
