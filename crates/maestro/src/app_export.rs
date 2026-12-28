//! The Export window: audio files (which channels carry what, the format), the
//! conductor screen as a video, the folder. One
//! song (the open one) or several closed ones, each with its own settings; the
//! export runs beside the window.

use crate::app::App;
use crate::look;
use crate::theme;
use crate::ui_buttons::{button, icon_only, Icon};
use crate::ui_kit::{meta, sp, status_mark, strong, ts, Status};
use egui::{Color32, ComboBox, DragValue, Grid, Label, RichText, TextEdit, Ui};
use mae_audio::export::{Names, Report};
use mae_core::export::{Channel, Content, Export, Format, Preset, Side, Sound, Video};
use mae_core::show::{Item, Place, Show, MAX_ITEM, MIN_ITEM};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};

/// The window's own state (the settings are the song's).
#[derive(Default)]
pub struct ExportWindow {
    /// Songs of the list, exported without being opened, and what became of
    /// them (while they are exported the job knows it). None: the open song.
    several: Option<Vec<Row>>,
    page: Page,
    /// Whether there is an FFmpeg to make videos with; looked for once.
    ffmpeg: Option<bool>,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Page {
    #[default]
    Audio,
    Video,
}

/// Making a video takes this many times as long as an audio file (progress).
const VIDEO_WORK: u64 = 9;

/// An export that is running.
pub struct ExportJob {
    shared: Arc<Shared>,
    rx: mpsc::Receiver<News>,
    rows: Vec<Row>,
    /// Songs of the list, not the open one.
    several: bool,
}

/// What the window and the export both see.
#[derive(Default)]
struct Shared {
    /// Frames of the song being exported: made, and all of them.
    done: AtomicU64,
    all: AtomicU64,
    cancel: AtomicBool,
}

impl Shared {
    fn stopped(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// How far the song is, 0..1.
    fn part(&self) -> f32 {
        let all = self.all.load(Ordering::Relaxed);
        match all {
            0 => 0.0,
            _ => (self.done.load(Ordering::Relaxed) as f64 / all as f64) as f32,
        }
    }
}

/// A song to export.
struct Source {
    path: PathBuf,
    /// As it is in the window; none: it is read from its file.
    show: Option<Show>,
}

/// A song in the list of the window.
struct Row {
    name: String,
    state: State,
}

enum State {
    Waiting,
    Running,
    Made(Made),
    Failed(String),
}

/// What was made of a song.
struct Made {
    folder: PathBuf,
    files: usize,
    clipped: u64,
    problems: Vec<String>,
}

enum News {
    /// This song has begun; its name.
    Started(usize, String),
    Ended(usize, Result<Made, String>),
}

/// The folder exports go to.
pub(crate) fn folder(show_dir: &Path, e: &Export) -> PathBuf {
    match e.folder.trim() {
        "" => show_dir.join("Export"),
        f => crate::app_stems::resolve(show_dir, f),
    }
}

/// Roles the song's stems have, for the channel menus.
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

const NO_FFMPEG: &str = "FFmpeg is missing, it makes the video: install Maestro again";

/// What will be made, in words.
fn what(e: &Export) -> &'static str {
    match (e.audio, e.video.on) {
        (true, true) => "Audio files and the video",
        (true, false) => "Audio files",
        _ => "The video",
    }
}

fn audio_page(ui: &mut Ui, e: &mut Export, roles: &[String]) {
    ui.checkbox(&mut e.audio, "Make audio files");
    if !e.audio {
        return;
    }
    look::section(ui, "Channels");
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
                ui.horizontal(|ui| content_menu(ui, i, &mut c.content, roles));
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
                        .add_enabled(i + 1 < n, icon_only(Icon::Down, "Down").quiet().small())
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
}

/// A part of the screen: on or off, where, how tall.
fn item(ui: &mut Ui, name: &str, item: &mut Item) {
    ui.checkbox(&mut item.on, name);
    ui.add_enabled_ui(item.on, |ui| {
        ComboBox::from_id_salt(("place", name))
            .width(130.0)
            .selected_text(item.place.label())
            .show_ui(ui, |ui| {
                for p in Place::ALL {
                    ui.selectable_value(&mut item.place, p, p.label());
                }
            });
    });
    ui.add_enabled_ui(item.on, |ui| {
        let size = egui::Slider::new(&mut item.size, MIN_ITEM..=MAX_ITEM);
        ui.add(size.suffix(" %").step_by(1.0))
            .on_hover_text("Height of the text, part of the picture's height");
    });
    ui.end_row();
}

/// The conductor screen as a video. `heard`: where the song is being played.
fn video_page(ui: &mut Ui, show: &mut Show, heard: Option<f64>, has_ffmpeg: bool) {
    ui.checkbox(
        &mut show.export.video.on,
        "Make a video of the conductor screen (MP4)",
    );
    if !show.export.video.on {
        ui.label(meta(
            "Bar and beat, cues and streamers on black, as long as the audio file: start both together.",
        ));
        return;
    }
    if !has_ffmpeg {
        look::state(ui, theme::WARN, NO_FFMPEG);
    }
    let v = show.export.video;
    if let Some(song) = show.songs.iter().find(|s| !s.is_text()) {
        let time = mae_core::tempo::Timeline::new(song);
        let secs = heard.unwrap_or_else(|| crate::video::sample(song, &time));
        let scene = crate::video::scene(song, &time, show.screen, secs);
        let h = (ui.ctx().content_rect().height() * 0.27).clamp(150.0, 240.0);
        let w = h * v.width as f32 / v.height.max(1) as f32;
        ui.vertical_centered(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
            crate::video::paint(&ui.painter().with_clip_rect(r), r, &scene);
        });
    }
    look::section(ui, "Picture");
    let s = &mut show.screen;
    Grid::new("video items")
        .num_columns(3)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            item(ui, "Bar and beat", &mut s.bar_beat);
            item(ui, "Cue", &mut s.cue_text);
            item(ui, "Next cue", &mut s.next_cue);
            item(ui, "Song and cue number", &mut s.song_line);
            ui.checkbox(&mut s.beat_lights, "Beat lights");
            ui.label("Streamer width");
            ui.add(
                egui::Slider::new(&mut s.streamer_width, 0.5..=8.0)
                    .suffix(" %")
                    .step_by(0.5),
            )
            .on_hover_text("Each cue has its own streamer, set in the list of cues");
            ui.end_row();
        });
    look::section(ui, "File");
    let v = &mut show.export.video;
    ui.horizontal(|ui| {
        let size = |(w, h): (u32, u32)| format!("{w} × {h}");
        ComboBox::from_id_salt("video size")
            .width(120.0)
            .selected_text(size((v.width, v.height)))
            .show_ui(ui, |ui| {
                for s in Video::SIZES {
                    if ui
                        .selectable_label(s == (v.width, v.height), size(s))
                        .clicked()
                    {
                        (v.width, v.height) = s;
                    }
                }
            });
        ComboBox::from_id_salt("video fps")
            .width(80.0)
            .selected_text(format!("{} fps", v.fps))
            .show_ui(ui, |ui| {
                for f in Video::FPS {
                    ui.selectable_value(&mut v.fps, f, format!("{f} fps"));
                }
            });
        ComboBox::from_id_salt("video sound")
            .width(150.0)
            .selected_text(v.sound.label())
            .show_ui(ui, |ui| {
                for s in Sound::ALL {
                    ui.selectable_value(&mut v.sound, s, s.label());
                }
            });
    });
}

/// What the window wants done.
enum Do {
    Run,
    Stop,
    Choose,
    OpenFolder,
    Close,
}

impl App {
    pub fn toggle_export(&mut self) {
        self.export = match &self.export {
            Some(w) if w.several.is_none() => None,
            _ => Some(ExportWindow::default()),
        };
    }

    /// Whichever Export window is open; also takes what the export says.
    pub(crate) fn export_window(&mut self, ctx: &egui::Context) {
        self.poll_export();
        match self.export.as_ref().map(|w| w.several.is_some()) {
            Some(true) => self.several_window(ctx),
            Some(false) => self.song_window(ctx),
            None => {}
        }
    }

    /// The open song: its settings.
    fn song_window(&mut self, ctx: &egui::Context) {
        let dir = self.dir();
        let heard = self.heard();
        let Some(doc) = &mut self.doc else {
            self.export = None;
            return;
        };
        let before = doc.show.clone();
        let roles = roles(&doc.show);
        let Some(window) = &mut self.export else {
            return;
        };
        let has_ffmpeg = *window
            .ffmpeg
            .get_or_insert_with(|| crate::video::ffmpeg().is_some());
        let page = &mut window.page;
        let mut todo = None;
        let job = self.export_job.as_ref();
        let open = look::dialog(ctx, Icon::Export, "Export", 700.0, |ui| {
            let show = &mut doc.show;
            ui.horizontal(|ui| {
                look::choice(ui, page, Page::Audio, Icon::Sound, "Audio files");
                look::choice(ui, page, Page::Video, Icon::Screen, "Conductor video");
            });
            ui.add_space(sp::S);
            match page {
                Page::Audio => audio_page(ui, &mut show.export, &roles),
                Page::Video => video_page(ui, show, heard, has_ffmpeg),
            }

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
                    let f = j.shared.part();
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
                    let problem = show.export.problem().or_else(|| {
                        (show.export.video.on && !has_ffmpeg).then(|| NO_FFMPEG.to_string())
                    });
                    ui.horizontal(|ui| {
                        let b = button(Icon::Export, "Export files").primary();
                        if ui
                            .add_enabled(problem.is_none(), b.height(38.0).min_width(170.0))
                            .clicked()
                        {
                            todo = Some(Do::Run);
                        }
                        if let Some(p) = &problem {
                            look::state(ui, theme::WARN, p);
                        } else {
                            ui.label(meta(what(&show.export)));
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
            Some(Do::Stop) => self.stop_export(),
            Some(Do::Close) => self.export = None,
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

    /// Songs of the list: how far they are, then what became of them.
    fn several_window(&mut self, ctx: &egui::Context) {
        let job = self.export_job.as_ref().filter(|j| j.several);
        let kept = self.export.as_ref().and_then(|w| w.several.as_ref());
        let Some(rows) = job.map(|j| &j.rows).or(kept) else {
            return;
        };
        let count = |f: fn(&State) -> bool| rows.iter().filter(|r| f(&r.state)).count();
        let made = count(|s| matches!(s, State::Made(_)));
        let ended = count(|s| matches!(s, State::Made(_) | State::Failed(_)));
        let mut folders: Vec<&PathBuf> = Vec::new();
        for r in rows {
            if let State::Made(m) = &r.state {
                if !folders.contains(&&m.folder) {
                    folders.push(&m.folder);
                }
            }
        }
        let mut todo = None;
        let mut show_folder = None;
        let open = look::dialog(ctx, Icon::Export, "Export songs", 560.0, |ui| {
            match job {
                Some(j) => {
                    let now = (ended + 1).min(rows.len());
                    ui.label(format!("Song {now} of {}", rows.len()));
                    let f = (ended as f32 + j.shared.part()) / rows.len().max(1) as f32;
                    ui.horizontal(|ui| {
                        let stop = button(Icon::Stop, "Stop").danger().height(38.0);
                        if ui.add_enabled(!j.shared.stopped(), stop).clicked() {
                            todo = Some(Do::Stop);
                        }
                        look::progress(ui, f, ui.available_width());
                    });
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
                None => {
                    let color = match made == rows.len() {
                        true => theme::OK,
                        false => theme::WARN,
                    };
                    ui.horizontal(|ui| look::state(ui, color, &songs_text(made, rows.len())));
                }
            }
            look::section(ui, "Songs");
            for r in rows {
                row(ui, r, job.is_some());
            }
            if job.is_none() {
                for f in &folders {
                    let path = f.to_string_lossy();
                    ui.horizontal(|ui| {
                        if ui
                            .add(button(Icon::Eye, "Open folder").quiet().small())
                            .clicked()
                        {
                            show_folder = Some(f.to_path_buf());
                        }
                        ui.add(Label::new(meta(path.as_ref())).truncate())
                            .on_hover_text(path.as_ref());
                    });
                }
                ui.add_space(sp::M);
                let b = button(Icon::Check, "Done").primary().height(38.0);
                if ui.add(b.min_width(120.0)).clicked() {
                    todo = Some(Do::Close);
                }
            }
        });
        if let Some(f) = show_folder {
            crate::app_files::open(&f);
        }
        // Closed while it runs: it goes on, a message says how it ended.
        if !open || matches!(todo, Some(Do::Close)) {
            self.export = None;
        }
        if matches!(todo, Some(Do::Stop)) {
            self.stop_export();
        }
    }

    /// The program ends: the export stops and clears up what is half made.
    pub(crate) fn end_export(&mut self) {
        self.stop_export();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while self.export_job.is_some() && std::time::Instant::now() < until {
            self.poll_export();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    fn stop_export(&self) {
        if let Some(j) = &self.export_job {
            j.shared.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Export the open song as the window has it.
    pub fn start_export(&mut self) {
        if self.export_job.is_some() {
            return;
        }
        let Some(doc) = &self.doc else { return };
        let song = Source {
            path: doc.path.clone(),
            show: Some(doc.show.clone()),
        };
        self.start_job(vec![song], false);
    }

    /// Export closed songs one after the other, each with its own settings.
    /// One that fails does not stop the others.
    pub fn export_files(&mut self, files: Vec<PathBuf>) {
        if files.is_empty() {
            return;
        }
        if let Some(j) = &self.export_job {
            if j.several {
                self.export = Some(ExportWindow {
                    several: Some(Vec::new()),
                    ..ExportWindow::default()
                });
            }
            self.say("An export is running already".into(), theme::WARN);
            return;
        }
        let songs = files
            .into_iter()
            .map(|path| Source {
                // The open one may have edits that are not in its file yet.
                show: self
                    .doc
                    .as_ref()
                    .filter(|d| d.path == path)
                    .map(|d| d.show.clone()),
                path,
            })
            .collect();
        if self.start_job(songs, true) {
            self.export = Some(ExportWindow {
                several: Some(Vec::new()),
                ..ExportWindow::default()
            });
        }
    }

    fn start_job(&mut self, songs: Vec<Source>, several: bool) -> bool {
        let rows = songs
            .iter()
            .map(|s| Row {
                name: stem(&s.path),
                state: State::Waiting,
            })
            .collect();
        let shared = Arc::new(Shared::default());
        let (tx, rx) = mpsc::channel();
        let (theirs, ctx) = (shared.clone(), self.ctx.clone());
        let started = std::thread::Builder::new()
            .name("export".into())
            .spawn(move || {
                export_all(songs, &theirs, &tx, &ctx);
                // The end is when nothing more can come: before the window looks.
                drop(tx);
                ctx.request_repaint();
            });
        match started {
            Ok(_) => {
                self.export_job = Some(ExportJob {
                    shared,
                    rx,
                    rows,
                    several,
                });
                true
            }
            Err(e) => {
                self.say(format!("Could not export: {e}"), theme::ERROR);
                false
            }
        }
    }

    /// What the export says, and its end.
    pub(crate) fn poll_export(&mut self) {
        let Some(j) = &mut self.export_job else {
            return;
        };
        loop {
            let (i, state) = match j.rx.try_recv() {
                Ok(News::Started(i, name)) => {
                    if let Some(r) = j.rows.get_mut(i) {
                        r.name = name;
                    }
                    (i, State::Running)
                }
                Ok(News::Ended(i, Ok(m))) => (i, State::Made(m)),
                Ok(News::Ended(i, Err(e))) => (i, State::Failed(e)),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => break,
            };
            if let Some(r) = j.rows.get_mut(i) {
                r.state = state;
            }
        }
        let Some(mut j) = self.export_job.take() else {
            return;
        };
        if !j.shared.stopped() {
            for r in &mut j.rows {
                if matches!(r.state, State::Waiting | State::Running) {
                    r.state = State::Failed("the export broke off".into());
                }
            }
        }
        if j.several {
            if let Some(rows) = self.export.as_mut().and_then(|w| w.several.as_mut()) {
                *rows = j.rows;
                return;
            }
            // The window was closed.
            let made = |r: &&Row| matches!(r.state, State::Made(_));
            let n = j.rows.iter().filter(made).count();
            let color = match n == j.rows.len() {
                true => theme::OK,
                false => theme::WARN,
            };
            self.say(songs_text(n, j.rows.len()), color);
            return;
        }
        match j.rows.first().map(|r| &r.state) {
            Some(State::Made(m)) => {
                let (text, status) = made_text(m);
                self.say(text, status.color());
            }
            Some(State::Failed(e)) => self.say(format!("Export: {e}"), theme::ERROR),
            _ => self.say("Export stopped".into(), theme::WARN),
        }
    }

    /// An export is running (tests).
    pub fn exporting(&self) -> bool {
        self.export_job.is_some()
    }
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// "3 songs exported", "2 of 3 songs exported".
fn songs_text(made: usize, all: usize) -> String {
    match (made, all) {
        (1, 1) => "1 song exported".into(),
        (m, a) if m == a => format!("{a} songs exported"),
        (m, a) => format!("{m} of {a} songs exported"),
    }
}

fn made_text(m: &Made) -> (String, Status) {
    let files = match m.files {
        1 => "1 file".to_string(),
        n => format!("{n} files"),
    };
    let mut text = format!("Exported {files} to {}", m.folder.display());
    if m.clipped > 0 {
        text.push_str(&format!(
            "; {} samples were too loud and cut off (lower a gain)",
            m.clipped
        ));
    }
    if !m.problems.is_empty() {
        text.push_str(&format!(". Problems: {}", m.problems.join("; ")));
    }
    let status = match m.problems.is_empty() && m.clipped == 0 {
        true => Status::Ok,
        false => Status::Warn,
    };
    (text, status)
}

/// A song in the list, with what became of it below its name.
fn row(ui: &mut Ui, r: &Row, running: bool) {
    let (text, status) = match &r.state {
        State::Waiting if running => ("Waiting".into(), Status::Off),
        State::Running if running => ("Exporting…".into(), Status::Active),
        State::Waiting | State::Running => ("Stopped, not exported".into(), Status::Off),
        State::Made(m) => made_text(m),
        State::Failed(e) => (format!("Not exported: {e}"), Status::Error),
    };
    let color: Color32 = match status {
        Status::Warn | Status::Error => status.color(),
        _ => theme::MUTED,
    };
    ui.horizontal_top(|ui| {
        let (mark, _) = ui.allocate_exact_size(egui::vec2(12.0, 18.0), egui::Sense::hover());
        status_mark(ui.painter(), mark, status);
        ui.vertical(|ui| {
            ui.add(Label::new(strong(&r.name)).truncate());
            ui.add(Label::new(RichText::new(text).size(ts::META).color(color)).wrap());
        });
    });
}

/// The songs one after the other, in the export's thread.
fn export_all(songs: Vec<Source>, shared: &Shared, tx: &mpsc::Sender<News>, ctx: &egui::Context) {
    let mut names = Names::default();
    // What each folder's summary says.
    let mut summaries: Vec<(PathBuf, String)> = Vec::new();
    for (i, song) in songs.into_iter().enumerate() {
        if shared.stopped() {
            break;
        }
        shared.done.store(0, Ordering::Relaxed);
        shared.all.store(0, Ordering::Relaxed);
        let named = |name: String| {
            let _ = tx.send(News::Started(i, name));
            ctx.request_repaint();
        };
        named(stem(&song.path));
        // A damaged file that breaks its decoder costs this song only.
        let r = catch_unwind(AssertUnwindSafe(|| {
            export_one(song, shared, &mut names, named)
        }))
        .unwrap_or_else(|_| Err("one of its files could not be worked with".into()));
        let r = match r {
            Err(_) if shared.stopped() => break,
            Err(e) => Err(e),
            Ok((made, text)) => {
                let folder =
                    std::fs::canonicalize(&made.folder).unwrap_or_else(|_| made.folder.clone());
                match summaries.iter_mut().find(|(f, _)| *f == folder) {
                    Some((_, all)) => {
                        all.push('\n');
                        all.push_str(&text);
                    }
                    None => summaries.push((folder, text)),
                }
                Ok(made)
            }
        };
        let _ = tx.send(News::Ended(i, r));
        ctx.request_repaint();
    }
    for (folder, text) in summaries {
        let path = folder.join("Export summary.txt");
        if let Err(e) = mae_core::file::atomic_write(&path, text.as_bytes()) {
            tracing::warn!("export summary: {e}");
        }
    }
}

/// One song; also its part of the summary.
fn export_one(
    song: Source,
    shared: &Shared,
    names: &mut Names,
    named: impl Fn(String),
) -> Result<(Made, String), String> {
    let Source { path, show } = song;
    let show = match show {
        Some(s) => s,
        None => mae_core::file::load(&path).map_err(|e| e.to_string())?,
    };
    let mut songs = show.songs.iter().filter(|s| !s.is_text());
    if let (Some(s), None) = (songs.next(), songs.next()) {
        if !s.title.trim().is_empty() {
            named(s.title.clone());
        }
    }
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let to = folder(&dir, &show.export);
    let (planned, mut problems) = mae_audio::export::plan(&show, &dir);
    if planned.is_empty() {
        return Err(match problems.is_empty() {
            true => "there is no song in the file".into(),
            false => problems.join("; "),
        });
    }
    let e = &show.export;
    if let Some(p) = e.problem() {
        return Err(p);
    }
    let video = if e.video.on { VIDEO_WORK } else { 0 };
    let sound = u64::from(e.audio);
    let mut r = Report::default();
    if e.audio {
        let planned = planned.clone();
        r = mae_audio::export::run(e, planned, &to, names, &shared.cancel, |done, all| {
            shared.done.store(done, Ordering::Relaxed);
            shared.all.store(all * (1 + video), Ordering::Relaxed);
        })?;
    }
    if e.video.on {
        let all: u64 = planned.iter().map(|p| p.part.len).sum();
        shared.all.store(all * (sound + video), Ordering::Relaxed);
        let mut before = all * sound;
        for p in &planned {
            let Some(song) = show.songs.iter().find(|s| s.id == p.song.song) else {
                continue;
            };
            let path = names.unique(&to, &p.name, "mp4");
            let work = (p.part.len * video) as f64;
            let stop = &shared.cancel;
            let made = crate::video::make::make(e, show.screen, song, p, &path, stop, |f| {
                let done = before + (work * f) as u64;
                shared.done.store(done, Ordering::Relaxed);
            });
            before += p.part.len * video;
            match made {
                Ok(()) => {
                    if !e.audio {
                        r.songs.push((path.clone(), p.song.clone()));
                    }
                    r.files.push(path);
                }
                // The audio files are there: this is worth knowing, no more.
                Err(err) if e.audio && !shared.stopped() => {
                    problems.push(format!("no video: {err}"));
                }
                Err(err) => return Err(err),
            }
        }
    }
    problems.append(&mut r.problems);
    r.problems = problems;
    let text = summary(&r);
    let made = Made {
        folder: to,
        files: r.files.len(),
        clipped: r.clipped,
        problems: r.problems,
    };
    Ok((made, text))
}

/// A song in "Export summary.txt": its length, its time stamp, its files.
fn summary(r: &Report) -> String {
    let mut s = String::new();
    for (_, p) in &r.songs {
        let title = match p.title.trim() {
            "" => "Untitled",
            t => t,
        };
        let tc = p.tc.as_ref().map_or(String::new(), |t| format!("  TC {t}"));
        let name = format!("{} {title}", p.number.trim());
        s.push_str(&format!(
            "{}  ({}){tc}\n",
            name.trim_start(),
            crate::app_edit::mmss(p.secs)
        ));
    }
    for f in &r.files {
        s.push_str(&format!(
            "  {}\n",
            f.file_name().unwrap_or_default().to_string_lossy()
        ));
    }
    for p in &r.problems {
        s.push_str(&format!("  Problem: {p}\n"));
    }
    s
}
