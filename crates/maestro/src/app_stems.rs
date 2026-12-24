//! The song's audio: stems with a role each, their waveforms (worked out
//! beside the window), and where bar 1 is in them.

use crate::app::App;
use crate::look;
use crate::theme;
use crate::ui_buttons::{button, Icon};
use crate::ui_kit::meta;
use egui::{Checkbox, ComboBox, DragValue, Grid, TextEdit, Ui};
use mae_core::show::{Id, Song, Stem, TempoMode};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// Slices of a waveform per second.
pub(crate) const PER_SEC: u32 = 100;

/// File endings offered and taken when dropped.
pub(crate) const AUDIO: [&str; 9] = [
    "wav", "wave", "aif", "aiff", "flac", "mp3", "m4a", "aac", "caf",
];

/// Roles offered (any other can be typed).
const ROLES: [&str; 9] = [
    "Song", "Click", "Drums", "Bass", "Keys", "Pads", "BV", "FX", "Guide",
];

pub(crate) fn is_audio(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| AUDIO.contains(&e.to_ascii_lowercase().as_str()))
}

#[derive(Clone, Debug)]
pub(crate) enum Wave {
    Loading,
    Ready(Arc<Vec<(f32, f32)>>),
    Failed(String),
}

impl Wave {
    pub(crate) fn secs(&self) -> Option<f64> {
        match self {
            Wave::Ready(p) => Some(p.len() as f64 / f64::from(PER_SEC)),
            _ => None,
        }
    }
}

/// When a file was written and how long it is; none: it is not there.
type Stamp = Option<(SystemTime, u64)>;

fn stamp(path: &Path) -> Stamp {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// Files are looked at this often: a new mix, a disk that is back.
const LOOK: Duration = Duration::from_secs(3);

struct Entry {
    wave: Wave,
    /// The file it was read from.
    stamp: Stamp,
    /// Being read (again).
    reading: bool,
    asked: Instant,
}

enum News {
    Read(PathBuf, Wave, Stamp),
    /// These changed; the look is over.
    Changed(Vec<PathBuf>),
}

/// Waveforms by file.
pub(crate) struct Waves {
    map: HashMap<PathBuf, Entry>,
    looked: Option<Instant>,
    looking: bool,
    tx: mpsc::Sender<News>,
    rx: mpsc::Receiver<News>,
}

impl Default for Waves {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Waves {
            map: HashMap::new(),
            looked: None,
            looking: false,
            tx,
            rx,
        }
    }
}

impl Waves {
    /// The waveform of `path`; asks for it the first time.
    pub(crate) fn get(&mut self, path: &Path, ctx: &egui::Context) -> Wave {
        while let Ok(n) = self.rx.try_recv() {
            match n {
                News::Read(p, wave, stamp) => {
                    if let Some(e) = self.map.get_mut(&p) {
                        (e.wave, e.stamp, e.reading) = (wave, stamp, false);
                    }
                }
                News::Changed(all) => {
                    self.looking = false;
                    for p in all {
                        self.read(&p, ctx);
                    }
                }
            }
        }
        self.look(ctx);
        if let Some(e) = self.map.get_mut(path) {
            e.asked = Instant::now();
            return e.wave.clone();
        }
        self.map.insert(
            path.to_path_buf(),
            Entry {
                wave: Wave::Loading,
                stamp: None,
                reading: false,
                asked: Instant::now(),
            },
        );
        self.read(path, ctx);
        Wave::Loading
    }

    /// Now and then: did the files change? Beside the window, a network
    /// drive may take its time.
    fn look(&mut self, ctx: &egui::Context) {
        ctx.request_repaint_after(LOOK);
        if self.looking || self.looked.is_some_and(|t| t.elapsed() < LOOK) {
            return;
        }
        self.looked = Some(Instant::now());
        // Waveforms nobody looks at any more are read again when needed.
        self.map
            .retain(|_, e| e.reading || e.asked.elapsed() < Duration::from_secs(600));
        let files: Vec<(PathBuf, Stamp)> = self
            .map
            .iter()
            .filter(|(_, e)| !e.reading && e.asked.elapsed() < LOOK * 2)
            .map(|(p, e)| (p.clone(), e.stamp))
            .collect();
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        self.looking = std::thread::Builder::new()
            .name("files".into())
            .spawn(move || {
                let changed: Vec<PathBuf> = files
                    .into_iter()
                    .filter(|(p, was)| stamp(p) != *was)
                    .map(|(p, _)| p)
                    .collect();
                let any = !changed.is_empty();
                let _ = tx.send(News::Changed(changed));
                if any {
                    ctx.request_repaint();
                }
            })
            .is_ok();
    }

    /// Read a file; what is known of it stays until then.
    fn read(&mut self, path: &Path, ctx: &egui::Context) {
        let Some(e) = self.map.get_mut(path).filter(|e| !e.reading) else {
            return;
        };
        e.reading = true;
        let (tx, p, ctx) = (self.tx.clone(), path.to_path_buf(), ctx.clone());
        let started = std::thread::Builder::new()
            .name("waveform".into())
            .spawn(move || {
                let was = stamp(&p);
                let w = match mae_audio::decode::peaks(&p, PER_SEC) {
                    Ok(v) => Wave::Ready(Arc::new(v)),
                    Err(e) => Wave::Failed(e),
                };
                let _ = tx.send(News::Read(p, w, was));
                ctx.request_repaint();
            });
        if let Err(err) = started {
            (e.wave, e.reading) = (Wave::Failed(err.to_string()), false);
        }
    }
}

/// A stem's file on this computer.
pub(crate) fn resolve(dir: &Path, file: &str) -> PathBuf {
    let p = Path::new(file);
    if file == "." {
        return dir.to_path_buf();
    }
    match p.is_absolute() {
        true => p.to_path_buf(),
        false => dir.join(p),
    }
}

/// How a show refers to a file: relative when it is in the show's folder.
pub(crate) fn refer(dir: &Path, file: &Path) -> String {
    match file.strip_prefix(dir) {
        // The show's folder itself.
        Ok(rel) if rel.as_os_str().is_empty() => ".".into(),
        Ok(rel) => rel.to_string_lossy().replace('\\', "/"),
        Err(_) => file.to_string_lossy().into_owned(),
    }
}

/// A role from the file's name: "Click" for click tracks and so on, otherwise "Song".
fn guess_role(file: &Path) -> String {
    let name = file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let low = name.to_lowercase();
    let known = [
        ("click", "Click"),
        ("pad", "Pads"),
        ("bv", "BV"),
        ("backing", "BV"),
        ("drum", "Drums"),
        ("bass", "Bass"),
        ("key", "Keys"),
        ("guide", "Guide"),
    ];
    known
        .iter()
        .find(|(k, _)| low.contains(k))
        .map_or("Song", |(_, r)| *r)
        .to_string()
}

/// A stem's waveform where it sits in the song.
#[derive(Clone)]
pub(crate) struct StemWave {
    /// Song time of its first sample.
    pub start: f64,
    pub peaks: Arc<Vec<(f32, f32)>>,
}

/// What the Audio card wants done.
pub(crate) enum StemAct {
    Add,
    Remove(Id),
    Detect,
    StopDetect,
}

impl App {
    fn show_folder(&self) -> Option<PathBuf> {
        self.doc
            .as_ref()
            .and_then(|d| d.path.parent())
            .map(Path::to_path_buf)
    }

    /// Add audio files to the song being edited.
    pub fn add_stems(&mut self, files: Vec<PathBuf>) {
        let Some(dir) = self.show_folder() else {
            return;
        };
        let id = self.edit;
        let Some(doc) = &mut self.doc else { return };
        let before = doc.show.clone();
        let Some(song) = doc
            .show
            .songs
            .iter_mut()
            .find(|s| Some(s.id) == id && !s.is_text())
        else {
            self.say(
                "Select a song first, then add its audio".into(),
                theme::WARN,
            );
            return;
        };
        let mut added = 0;
        let mut bad = Vec::new();
        for f in files.iter().filter(|f| is_audio(f)) {
            if let Err(e) = mae_audio::decode::info(f) {
                let name = f.file_name().unwrap_or_default().to_string_lossy();
                bad.push(format!("{name}: {e}"));
                continue;
            }
            let stem = Stem {
                id: song.next_stem_id(),
                file: refer(&dir, f),
                role: guess_role(f),
                ..Stem::default()
            };
            song.stems.push(stem);
            added += 1;
        }
        if added > 0 {
            self.edited(before);
        }
        if !bad.is_empty() {
            self.say(bad.join("; "), theme::ERROR);
        }
    }

    pub(crate) fn stem_act(&mut self, act: StemAct) {
        match act {
            StemAct::Add => {
                if !self.dialogs {
                    return;
                }
                let mut d = rfd::FileDialog::new().add_filter("Audio", &AUDIO);
                if let Some(dir) = self.show_folder() {
                    d = d.set_directory(dir);
                }
                if let Some(files) = d.pick_files() {
                    self.add_stems(files);
                }
            }
            StemAct::Remove(stem) => {
                let id = self.edit;
                let Some(doc) = &mut self.doc else { return };
                let before = doc.show.clone();
                if let Some(song) = doc.show.songs.iter_mut().find(|s| Some(s.id) == id) {
                    song.stems.retain(|s| s.id != stem);
                    if song.analyze == Some(stem) {
                        song.analyze = None;
                    }
                }
                self.edited(before);
            }
            StemAct::Detect => self.detect_tempo(),
            StemAct::StopDetect => self.stop_detect(),
        }
    }

    /// The waveforms of a song's stems that are heard.
    pub(crate) fn stem_waves(&mut self, song: &Song, audio: f64) -> Vec<StemWave> {
        let Some(dir) = self.show_folder() else {
            return Vec::new();
        };
        let ctx = self.ctx.clone();
        song.stems
            .iter()
            .filter(|s| !s.mute)
            .filter_map(|s| match self.waves.get(&resolve(&dir, &s.file), &ctx) {
                Wave::Ready(peaks) => Some(StemWave {
                    start: audio + s.offset_secs,
                    peaks,
                }),
                _ => None,
            })
            .collect()
    }

    /// The states of a song's stems, in its order.
    pub(crate) fn stem_states(&mut self, song: &Song) -> Vec<Wave> {
        let Some(dir) = self.show_folder() else {
            return Vec::new();
        };
        let ctx = self.ctx.clone();
        song.stems
            .iter()
            .map(|s| self.waves.get(&resolve(&dir, &s.file), &ctx))
            .collect()
    }
}

/// The Audio card.
pub(crate) fn stems_card(
    ui: &mut Ui,
    song: &mut Song,
    states: &[Wave],
    detecting: Option<f32>,
    acts: &mut Vec<StemAct>,
) {
    if song.stems.is_empty() {
        look::empty(
            ui,
            Icon::Music,
            "No audio yet. Add the song's recording or its stems (or drop the files here) \
             to line the click up with it and to export it for the playback rig.",
        );
    } else {
        let analyze = song.analyze;
        let mut pick = None;
        Grid::new("stems")
            .num_columns(7)
            .spacing([12.0, 6.0])
            .striped(true)
            .show(ui, |ui| {
                for h in [
                    "File",
                    "Role",
                    "Gain",
                    "Starts at",
                    "Mute",
                    "Tempo from",
                    "",
                ] {
                    ui.label(meta(h));
                }
                ui.end_row();
                for (i, s) in song.stems.iter_mut().enumerate() {
                    let name = Path::new(&s.file)
                        .file_name()
                        .map_or(s.file.clone(), |n| n.to_string_lossy().into_owned());
                    let state = states.get(i).cloned().unwrap_or(Wave::Loading);
                    match &state {
                        Wave::Failed(e) => {
                            ui.colored_label(theme::ERROR, format!("{name}: {e}"))
                                .on_hover_text(&s.file);
                        }
                        Wave::Loading => {
                            ui.label(format!("{name} (reading ...)"))
                                .on_hover_text(&s.file);
                        }
                        Wave::Ready(_) => {
                            let len = state.secs().map(crate::app_edit::mmss).unwrap_or_default();
                            ui.label(format!("{name}  {len}")).on_hover_text(&s.file);
                        }
                    }
                    ui.horizontal(|ui| {
                        ui.add(TextEdit::singleline(&mut s.role).desired_width(80.0));
                        ComboBox::from_id_salt(("role", s.id))
                            .selected_text("")
                            .width(18.0)
                            .show_ui(ui, |ui| {
                                for r in ROLES {
                                    ui.selectable_value(&mut s.role, r.to_string(), r);
                                }
                            });
                    });
                    ui.add(
                        DragValue::new(&mut s.gain_db)
                            .range(-60.0..=12.0)
                            .speed(0.1)
                            .suffix(" dB"),
                    );
                    ui.add(
                        DragValue::new(&mut s.offset_secs)
                            .range(0.0..=3600.0)
                            .speed(0.001)
                            .max_decimals(3)
                            .suffix(" s"),
                    )
                    .on_hover_text("Where the file starts in the song's audio");
                    ui.add(Checkbox::without_text(&mut s.mute));
                    if ui
                        .radio(analyze == Some(s.id), "")
                        .on_hover_text("Find the tempo in this file only")
                        .clicked()
                    {
                        pick = Some(Some(s.id));
                    }
                    acts_remove(ui, s, acts);
                    ui.end_row();
                }
                ui.label("");
                ui.label("");
                ui.label("");
                ui.label("");
                ui.label("");
                if ui
                    .radio(analyze.is_none(), "All")
                    .on_hover_text("Find the tempo in all files together")
                    .clicked()
                {
                    pick = Some(None);
                }
                ui.end_row();
            });
        if let Some(a) = pick {
            song.analyze = a;
        }
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if ui
            .add(button(Icon::Plus, "Add audio files").small())
            .clicked()
        {
            acts.push(StemAct::Add);
        }
        ui.add_space(8.0);
        match detecting {
            Some(p) => {
                look::progress(ui, p, 150.0);
                if ui.add(button(Icon::Stop, "Stop").small()).clicked() {
                    acts.push(StemAct::StopDetect);
                }
            }
            None => {
                if ui
                    .add_enabled(
                        !song.stems.is_empty(),
                        button(Icon::Pulse, "Detect tempo").small(),
                    )
                    .on_hover_text(
                        "Finds the beats, tempo changes, time signature and bar 1 in the \
                         audio chosen under Tempo from. A file with the role Click gives an \
                         exact grid. Undo takes it back.",
                    )
                    .clicked()
                {
                    acts.push(StemAct::Detect);
                }
            }
        }
    });
    ui.horizontal(|ui| {
        ui.label("Bar 1 at");
        match song.mode {
            TempoMode::Grid => {
                ui.add(
                    DragValue::new(&mut song.start_secs)
                        .range(0.0..=3600.0)
                        .speed(0.001)
                        .max_decimals(3)
                        .suffix(" s"),
                )
                .on_hover_text("Where bar 1 is in the audio. Or drag the timeline above.");
            }
            TempoMode::Free => {
                let at = song.beats.first().copied().unwrap_or(0.0);
                ui.label(format!("{at:.3} s"));
            }
        }
        ui.add_space(16.0);
        ui.label("Click follows");
        ComboBox::from_id_salt("tempo mode")
            .selected_text(song.mode.label())
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut song.mode, TempoMode::Grid, "Grid (tempo map)");
                ui.add_enabled_ui(song.beats.len() >= 2, |ui| {
                    ui.selectable_value(&mut song.mode, TempoMode::Free, "Free (every beat)")
                        .on_disabled_hover_text("Detect the beats first");
                });
            });
    });
}

fn acts_remove(ui: &mut Ui, s: &Stem, acts: &mut Vec<StemAct>) {
    if ui
        .add(look::remove(Icon::Trash, "Remove"))
        .on_hover_text("Takes it out of the song; the file stays")
        .clicked()
    {
        acts.push(StemAct::Remove(s.id));
    }
}
