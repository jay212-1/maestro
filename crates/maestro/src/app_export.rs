//! The Export window: which channels carry what, the format, songs or the
//! whole setlist; the export runs beside the window.

use crate::app::App;
use crate::look;
use crate::theme;
use crate::ui_buttons::{button, icon_only, Icon};
use crate::ui_kit::{meta, sp};
use egui::{ComboBox, DragValue, Grid, TextEdit, Ui};
use mae_audio::export::{Placed, Report};
use mae_core::export::{Channel, Content, Cut, Export, Format, Preset, Side};
use mae_core::show::{FrameRate, Id, Show, Timecode};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};

/// The window's own state (the settings are the show's).
#[derive(Default)]
pub struct ExportWindow {
    /// Songs not exported.
    pub(crate) left_out: Vec<Id>,
    start_text: String,
    /// The start has the focus: it is what was typed, not what is set.
    start_typing: bool,
}

/// An export that is running.
pub struct ExportJob {
    done: Arc<AtomicU64>,
    all: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<Result<Report, String>>,
    /// Set the songs' timecode starts from the setlist file.
    set_tc: Option<(Timecode, FrameRate)>,
    folder: PathBuf,
    /// The show it is of.
    show: PathBuf,
}

/// The folder exports go to.
pub(crate) fn folder(show_dir: &Path, e: &Export) -> PathBuf {
    match e.folder.trim() {
        "" => show_dir.join("Export"),
        f => crate::app_stems::resolve(show_dir, f),
    }
}

/// Roles the show's stems have, for the channel menus.
fn roles(show: &Show) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for s in show.songs.iter().flat_map(|s| &s.stems) {
        let r = s.role.trim();
        if !r.is_empty() && !v.iter().any(|x| x.eq_ignore_ascii_case(r)) {
            v.push(r.to_string());
        }
    }
    for r in ["Song", "Pads", "BV", "Keys"] {
        if !v.iter().any(|x| x.eq_ignore_ascii_case(r)) {
            v.push(r.to_string());
        }
    }
    v
}

fn content_menu(ui: &mut Ui, id: usize, c: &mut Content, roles: &[String]) {
    ComboBox::from_id_salt(("content", id))
        .selected_text(c.label())
        .width(150.0)
        .show_ui(ui, |ui| {
            ui.selectable_value(c, Content::Click, "Click");
            ui.selectable_value(c, Content::Cues, "Cues");
            ui.selectable_value(c, Content::ClickCues, "Click + cues");
            ui.separator();
            let side = match c {
                Content::Stems { side, .. } => *side,
                _ => Side::Both,
            };
            for (no_click, text, hint) in [
                (
                    true,
                    "All audio, no click",
                    "Every stem but those with the role Click",
                ),
                (false, "All audio", "Every stem, click tracks too"),
            ] {
                let all = Content::Stems {
                    role: String::new(),
                    side,
                    no_click,
                };
                ui.selectable_value(c, all, text).on_hover_text(hint);
            }
            for r in roles {
                let v = Content::Stems {
                    role: r.clone(),
                    side,
                    no_click: false,
                };
                ui.selectable_value(c, v, r.as_str());
            }
            ui.separator();
            ui.selectable_value(c, Content::Silence, "Silence");
        });
    if let Content::Stems { side, .. } = c {
        ComboBox::from_id_salt(("side", id))
            .selected_text(match side {
                Side::Both => "L+R",
                Side::Left => "L",
                Side::Right => "R",
            })
            .width(48.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(side, Side::Both, "L+R (mono)");
                ui.selectable_value(side, Side::Left, "L");
                ui.selectable_value(side, Side::Right, "R");
            });
    }
}

/// What the window wants done.
enum Do {
    Run,
    Stop,
    Choose,
    OpenFolder,
}

impl App {
    pub fn toggle_export(&mut self) {
        self.export = match self.export {
            Some(_) => None,
            None => Some(ExportWindow::default()),
        };
    }

    pub(crate) fn export_window(&mut self, ctx: &egui::Context) {
        self.poll_export();
        let Some(dir) = self
            .doc
            .as_ref()
            .and_then(|d| d.path.parent())
            .map(Path::to_path_buf)
        else {
            return;
        };
        let (Some(w), Some(doc)) = (&mut self.export, &mut self.doc) else {
            return;
        };
        let before = doc.show.clone();
        let rate = doc.show.rate;
        if !w.start_typing {
            w.start_text = start_tc(&doc.show).format(rate);
        }
        let roles = roles(&doc.show);
        let mut todo = None;
        let job = self.export_job.as_ref();
        let open = look::dialog(ctx, Icon::Export, "Export audio files", 700.0, |ui| {
            let show = &mut doc.show;
            look::section(ui, "Channels");
            let e = &mut show.export;
            let mut gone = None;
            let mut up = None;
            Grid::new("export channels")
                .num_columns(5)
                .spacing([10.0, 6.0])
                .striped(true)
                .show(ui, |ui| {
                    for h in ["", "Name", "Carries", "Gain", ""] {
                        ui.label(meta(h));
                    }
                    ui.end_row();
                    let n = e.channels.len();
                    for (i, c) in e.channels.iter_mut().enumerate() {
                        ui.label(format!("{}", i + 1));
                        ui.add_sized([110.0, 26.0], TextEdit::singleline(&mut c.name));
                        ui.horizontal(|ui| content_menu(ui, i, &mut c.content, &roles));
                        ui.add(
                            DragValue::new(&mut c.gain_db)
                                .range(-60.0..=12.0)
                                .speed(0.1)
                                .suffix(" dB"),
                        );
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(i > 0, icon_only(Icon::Up, "Up").quiet().small())
                                .clicked()
                            {
                                up = Some(i);
                            }
                            if ui
                                .add_enabled(
                                    i + 1 < n,
                                    icon_only(Icon::Down, "Down").quiet().small(),
                                )
                                .clicked()
                            {
                                up = Some(i + 1);
                            }
                            if ui
                                .add(look::remove(Icon::Trash, "Remove channel"))
                                .clicked()
                            {
                                gone = Some(i);
                            }
                        });
                        ui.end_row();
                    }
                });
            if let Some(i) = gone {
                e.channels.remove(i);
            }
            if let Some(i) = up {
                e.channels.swap(i - 1, i);
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        e.channels.len() < 64,
                        button(Icon::Plus, "Add channel").small(),
                    )
                    .clicked()
                {
                    e.channels.push(Channel::default());
                }
                ComboBox::from_id_salt("preset")
                    .selected_text("Start from a layout…")
                    .width(220.0)
                    .show_ui(ui, |ui| {
                        for p in Preset::ALL {
                            if ui.selectable_label(false, p.label()).clicked() {
                                e.channels = p.channels();
                            }
                        }
                    });
            });

            look::section(ui, "Files");
            ui.horizontal(|ui| {
                look::choice(ui, &mut e.format, Format::Wav, Icon::Sound, "WAV");
                look::choice(ui, &mut e.format, Format::Mp3, Icon::Music, "MP3");
                ui.add_space(12.0);
                ComboBox::from_id_salt("rate")
                    .selected_text(format!("{:.1} kHz", f64::from(e.rate) / 1000.0))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut e.rate, 48_000, "48.0 kHz");
                        ui.selectable_value(&mut e.rate, 44_100, "44.1 kHz");
                    });
                match e.format {
                    Format::Wav => {
                        ui.selectable_value(&mut e.bits, 24, "24 bit");
                        ui.selectable_value(&mut e.bits, 16, "16 bit");
                    }
                    Format::Mp3 => {
                        ComboBox::from_id_salt("kbps")
                            .selected_text(format!("{} kbit/s", e.kbps))
                            .show_ui(ui, |ui| {
                                for k in mae_audio::mp3::KBPS {
                                    ui.selectable_value(&mut e.kbps, k, format!("{k} kbit/s"));
                                }
                            });
                    }
                }
            });
            ui.checkbox(&mut e.split, "Each channel a file of its own (mono)");
            ui.horizontal(|ui| {
                look::choice(
                    ui,
                    &mut e.cut,
                    Cut::Songs,
                    Icon::List,
                    "A file for each song",
                );
                look::choice(
                    ui,
                    &mut e.cut,
                    Cut::Setlist,
                    Icon::File,
                    "The whole setlist in one file",
                );
            });
            if e.cut == Cut::Setlist {
                ui.horizontal(|ui| {
                    ui.label("Between songs");
                    ui.add(
                        DragValue::new(&mut e.gap_secs)
                            .range(0.0..=600.0)
                            .speed(0.1)
                            .suffix(" s"),
                    );
                    ui.add_space(12.0);
                    ui.checkbox(
                        &mut e.set_tc,
                        "Set the songs' timecode starts; file starts at",
                    );
                    let r = ui.add(
                        TextEdit::singleline(&mut w.start_text)
                            .desired_width(110.0)
                            .font(egui::TextStyle::Monospace),
                    );
                    w.start_typing = r.has_focus();
                    match w.start_text.trim().parse::<Timecode>() {
                        Ok(t) if r.changed() => e.start_tc = Some(t),
                        Ok(_) => {}
                        Err(_) => {
                            ui.colored_label(theme::ERROR, "hh:mm:ss:ff");
                        }
                    }
                });
            }

            look::section_with(ui, "Songs", |ui| {
                let b = |i, t| button(i, t).quiet().small();
                if ui.add(b(Icon::Close, "None")).clicked() {
                    w.left_out = show.songs.iter().map(|s| s.id).collect();
                }
                if ui.add(b(Icon::Check, "All")).clicked() {
                    w.left_out.clear();
                }
            });
            ui.horizontal_wrapped(|ui| {
                for (i, s) in show.songs.iter().enumerate().filter(|(_, s)| !s.is_text()) {
                    let mut on = !w.left_out.contains(&s.id);
                    let name = format!("{} {}", show.number(i), s.title);
                    if ui.checkbox(&mut on, name).changed() {
                        match on {
                            true => w.left_out.retain(|x| *x != s.id),
                            false => w.left_out.push(s.id),
                        }
                    }
                }
            });

            look::section(ui, "Folder");
            let to = folder(&dir, &show.export);
            ui.horizontal(|ui| {
                if ui.add(button(Icon::Folder, "Choose…").small()).clicked() {
                    todo = Some(Do::Choose);
                }
                if ui
                    .add(button(Icon::Eye, "Open folder").quiet().small())
                    .clicked()
                {
                    todo = Some(Do::OpenFolder);
                }
                let to = to.to_string_lossy();
                ui.add(egui::Label::new(meta(to.as_ref())).truncate())
                    .on_hover_text(to.as_ref());
            });
            ui.add_space(sp::M);
            match job {
                Some(j) => {
                    let (d, a) = (
                        j.done.load(Ordering::Relaxed),
                        j.all.load(Ordering::Relaxed),
                    );
                    let f = if a > 0 { d as f32 / a as f32 } else { 0.0 };
                    ui.horizontal(|ui| {
                        if ui
                            .add(button(Icon::Stop, "Stop").danger().height(38.0))
                            .clicked()
                        {
                            todo = Some(Do::Stop);
                        }
                        look::progress(ui, f, ui.available_width());
                    });
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
                None => {
                    let problem = show.export.problem();
                    let none = show
                        .songs
                        .iter()
                        .all(|s| s.is_text() || w.left_out.contains(&s.id));
                    let ok = problem.is_none() && !none;
                    ui.horizontal(|ui| {
                        let b = button(Icon::Export, "Export files").primary();
                        if ui
                            .add_enabled(ok, b.height(38.0).min_width(170.0))
                            .clicked()
                        {
                            todo = Some(Do::Run);
                        }
                        if let Some(p) = &problem {
                            look::state(ui, theme::WARN, p);
                        } else if none {
                            look::state(ui, theme::WARN, "No song is chosen.");
                        }
                    });
                }
            }
        });
        self.edited(before);
        if !open {
            self.export = None;
        }
        match todo {
            Some(Do::Run) => self.start_export(),
            Some(Do::Stop) => {
                if let Some(j) = &self.export_job {
                    j.cancel.store(true, Ordering::Relaxed);
                }
            }
            Some(Do::Choose) => {
                if self.dialogs {
                    if let Some(p) = rfd::FileDialog::new().set_directory(&dir).pick_folder() {
                        let Some(doc) = &mut self.doc else { return };
                        let before = doc.show.clone();
                        doc.show.export.folder = crate::app_stems::refer(&dir, &p);
                        self.edited(before);
                    }
                }
            }
            Some(Do::OpenFolder) => {
                if let Some(doc) = &self.doc {
                    let f = folder(&dir, &doc.show.export);
                    let _ = std::fs::create_dir_all(&f);
                    crate::app_files::open(&f);
                }
            }
            None => {}
        }
    }

    /// Start the export as the window has it.
    pub fn start_export(&mut self) {
        if self.export_job.is_some() {
            return;
        }
        let Some(doc) = &self.doc else { return };
        let Some(dir) = doc.path.parent().map(Path::to_path_buf) else {
            return;
        };
        let (show, path) = (doc.show.clone(), doc.path.clone());
        let left_out = self
            .export
            .as_ref()
            .map(|w| w.left_out.clone())
            .unwrap_or_default();
        let pick: Vec<Id> = show
            .songs
            .iter()
            .map(|s| s.id)
            .filter(|id| !left_out.contains(id))
            .collect();
        let to = folder(&dir, &show.export);
        let done = Arc::new(AtomicU64::new(0));
        let all = Arc::new(AtomicU64::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let set_tc = (show.export.cut == Cut::Setlist && show.export.set_tc)
            .then(|| (start_tc(&show), show.rate));
        let (d, a, c, ctx, folder) = (
            done.clone(),
            all.clone(),
            cancel.clone(),
            self.ctx.clone(),
            to.clone(),
        );
        let started = std::thread::Builder::new()
            .name("export".into())
            .spawn(move || {
                let (planned, mut problems) =
                    mae_audio::export::plan(&show, &dir, &pick, show.rate);
                let r = mae_audio::export::run(&show.export, planned, &folder, &c, |x, y| {
                    d.store(x, Ordering::Relaxed);
                    a.store(y, Ordering::Relaxed);
                })
                .map(|mut r| {
                    problems.append(&mut r.problems);
                    r.problems = problems;
                    if !r.files.is_empty() {
                        let _ = std::fs::write(
                            folder.join("Export summary.txt"),
                            summary(&show, &r, set_tc),
                        );
                    }
                    r
                });
                let _ = tx.send(r);
                ctx.request_repaint();
            });
        match started {
            Ok(_) => {
                self.export_job = Some(ExportJob {
                    done,
                    all,
                    cancel,
                    rx,
                    set_tc,
                    folder: to,
                    show: path,
                })
            }
            Err(e) => self.say(format!("Could not export: {e}"), theme::ERROR),
        }
    }

    /// The end of an export.
    pub(crate) fn poll_export(&mut self) {
        let Some(j) = &self.export_job else { return };
        let r = match j.rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("the export stopped".into()),
        };
        let set_tc = j.set_tc;
        let folder = j.folder.clone();
        let doc = self.doc.as_mut().filter(|d| d.path == j.show);
        self.export_job = None;
        match r {
            Err(e) => self.say(format!("Export: {e}"), theme::ERROR),
            Ok(r) => {
                if let (Some((start, rate)), Some(doc)) = (set_tc, doc) {
                    let before = doc.show.clone();
                    for (_, p) in &r.songs {
                        if let Some(s) = doc.show.songs.iter_mut().find(|s| s.id == p.song) {
                            s.tc_start = Some(Timecode::from_frame_number(
                                start.to_frame_number(rate) + p.frames,
                                rate,
                            ));
                        }
                    }
                    self.edited(before);
                }
                let mut text =
                    format!("Exported {} file(s) to {}", r.files.len(), folder.display());
                if r.clipped > 0 {
                    text.push_str(&format!(
                        "; {} samples were too loud and cut off (lower a gain)",
                        r.clipped
                    ));
                }
                let color = match r.problems.is_empty() && r.clipped == 0 {
                    true => theme::OK,
                    false => theme::WARN,
                };
                if !r.problems.is_empty() {
                    text.push_str(&format!(". Problems: {}", r.problems.join("; ")));
                }
                self.say(text, color);
            }
        }
    }

    /// An export is running (tests).
    pub fn exporting(&self) -> bool {
        self.export_job.is_some()
    }
}

/// Where the setlist file starts: as set, or the first song's start now.
fn start_tc(show: &Show) -> Timecode {
    show.export.start_tc.unwrap_or_else(|| {
        show.songs
            .iter()
            .find_map(|s| s.tc_start)
            .unwrap_or_default()
    })
}

/// "Export summary.txt": the files, the songs in them, their timecode starts.
fn summary(show: &Show, r: &Report, set_tc: Option<(Timecode, FrameRate)>) -> String {
    let mut s = format!("{}\n\n", show.name);
    let mut last: Option<&PathBuf> = None;
    for (file, p) in &r.songs {
        if last != Some(file) {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            s.push_str(&format!("{name}\n"));
            last = Some(file);
        }
        s.push_str(&song_line(p, set_tc));
    }
    if r.files.len() > r.songs.len() {
        s.push_str("\nAll files:\n");
        for f in &r.files {
            s.push_str(&format!(
                "  {}\n",
                f.file_name().unwrap_or_default().to_string_lossy()
            ));
        }
    }
    if !r.problems.is_empty() {
        s.push_str("\nProblems:\n");
        for p in &r.problems {
            s.push_str(&format!("  {p}\n"));
        }
    }
    s
}

fn song_line(p: &Placed, set_tc: Option<(Timecode, FrameRate)>) -> String {
    let tc = set_tc.map_or(String::new(), |(start, rate)| {
        format!(
            "  TC {}",
            Timecode::from_frame_number(start.to_frame_number(rate) + p.frames, rate).format(rate)
        )
    });
    format!(
        "  {:>8}  {} {}  ({}){tc}\n",
        crate::app_edit::mmss(p.at),
        p.number,
        p.title,
        crate::app_edit::mmss(p.secs)
    )
}
