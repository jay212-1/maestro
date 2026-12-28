//! The page of a song: its title and length, the timeline, the tempo, its
//! audio, the cues and how the click sounds.

use crate::app::App;
use crate::app_files::voice_choice;
use crate::app_stems::StemWave;
use crate::app_timeline::StripAct;
use crate::look::{self, section, section_with};
use crate::say::{self, Voice};
use crate::theme;
use crate::ui_buttons::{button, icon_only, paint, Icon};
use crate::ui_kit::{c, meta, sp};
use egui::{ComboBox, DragValue, Grid, RichText, ScrollArea, Slider, TextEdit, Ui};
use mae_core::ipc::ToEngine;
use mae_core::show::{
    Click, ClickSound, Cue, FrameRate, Song, Tempo, TempoMode, Timecode, BPM, COLORS, MAX_BARS,
};
use mae_core::tempo::{Timeline, OPEN_END};
use std::time::{Duration, Instant};

/// The width the widest table of a song needs.
const TABLES: f32 = 800.0;

/// What the page wants done after drawing.
enum Act {
    Import(usize),
    Speak(usize),
    Files,
}

const RATES: [FrameRate; 6] = [
    FrameRate::F23976,
    FrameRate::F24,
    FrameRate::F25,
    FrameRate::F2997Df,
    FrameRate::F2997Ndf,
    FrameRate::F30,
];

/// The timecode start being typed, for one song.
#[derive(Default)]
pub(crate) struct TcEdit {
    song: u64,
    text: String,
    typing: bool,
}

/// Tempo changes and cues in the order of the song.
fn put_in_order(song: &mut Song) {
    song.tempo.sort_by_key(|t| t.bar);
    if let Some(t) = song.tempo.first_mut() {
        t.bar = 1;
    }
    song.cues.sort_by_key(|c| (c.bar, c.beat));
}

/// One beat (in Free) dragged, never past its neighbours.
fn move_beat(song: &mut Song, i: usize, d: f64) {
    let lo = match i {
        0 => 0.0,
        _ => song.beats.get(i - 1).map_or(0.0, |b| b + 0.05),
    };
    let hi = song.beats.get(i + 1).map_or(f64::MAX, |b| b - 0.05);
    if let Some(b) = song.beats.get_mut(i) {
        *b = (*b + d).clamp(lo, hi.max(lo));
        if i == 0 {
            song.start_secs = *b;
        }
    }
}

/// Move the click against the audio by `d` seconds.
fn shift_click(song: &mut Song, d: f64) {
    match song.mode {
        TempoMode::Grid => song.start_secs = (song.start_secs + d).max(0.0),
        TempoMode::Free => {
            let d = d.max(-song.beats.first().copied().unwrap_or(0.0));
            song.beats.iter_mut().for_each(|b| *b += d);
        }
    }
}

pub(crate) fn mmss(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// A part of the page with its heading.
fn card<R>(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.add_space(sp::M);
    section(ui, title);
    add(ui)
}

pub(crate) fn color(name: &str) -> egui::Color32 {
    match name {
        "red" => theme::ERROR,
        "orange" => theme::BRAND,
        "yellow" => theme::WARN,
        "green" => theme::OK,
        "blue" => theme::ACCENT,
        "purple" => egui::Color32::from_rgb(168, 85, 247),
        _ => theme::MUTED,
    }
}

impl App {
    pub(crate) fn edit_page(&mut self, ui: &mut Ui) {
        // Not under the fingers of someone typing a number. No edit: it would
        // be done again after every Undo, and Undo would get no further.
        let idle =
            ui.ctx().memory(|m| m.focused().is_none()) && !ui.input(|i| i.pointer.any_down());
        let Some(doc) = &mut self.doc else { return };
        if let Some(song) = doc.show.songs.first_mut().filter(|_| idle) {
            put_in_order(song);
        }
        let numbers = doc.show.spoken_count_up_to();
        let path = doc.path.clone();
        // The tables are wider than a small window: it scrolls sideways too.
        let room = ui.available_width();
        // Of this file only: the next song's fields must not undo to this one's text.
        ui.push_id(&path, |ui| {
            let page = ScrollArea::new([room < TABLES, true]);
            page.auto_shrink(false).show(ui, |ui| {
                ui.set_max_width(room);
                self.song_card(ui);
                let focus = self.timeline_card(ui);
                self.tempo_card(ui);
                self.audio_card(ui);
                self.tempo_table_card(ui);
                self.cues_card(ui, focus);
                self.sound_card(ui);
                self.timecode_card(ui);
                ui.add_space(sp::L);
            });
        });
        let up_to = self.doc.as_ref().map_or(0, |d| d.show.spoken_count_up_to());
        if up_to != numbers {
            self.complete_count();
        }
    }

    /// Change the song; it can be undone.
    fn edit_song<R>(&mut self, f: impl FnOnce(&mut Song) -> R) -> Option<R> {
        self.change(|show| show.songs.first_mut().map(f)).flatten()
    }

    /// The song with the lengths of its files, and its beats.
    fn timed(&mut self) -> Option<(Song, Timeline)> {
        let dir = self.dir();
        let song = self.doc.as_ref()?.show.songs.first()?;
        let song = self.audio_lengths.measured(song, &dir);
        let time = self.edit_time.get(&song).clone();
        Some((song, time))
    }

    fn song_card(&mut self, ui: &mut Ui) {
        let Some((_, time)) = self.timed() else {
            return;
        };
        self.edit_song(|song| song_head(ui, song, &time));
    }

    /// The timeline. A cue clicked on it: its row gets the focus.
    fn timeline_card(&mut self, ui: &mut Ui) -> Option<usize> {
        let (song, time) = self.timed()?;
        let waves: Vec<StemWave> = self.stem_waves(&song, time.audio);
        let now = self.heard();
        if now.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(40));
        }
        let cursor = Some(self.cursor);
        let view = &mut self.view;
        ui.add_space(sp::S);
        section_with(ui, "Timeline", |ui| {
            crate::app_timeline::zoom_buttons(ui, view, &song, &time, &waves, now.or(cursor));
        });
        let act = crate::app_timeline::strip(ui, &song, &time, now, cursor, &waves, view);
        legend(ui);
        match act {
            StripAct::Cue(i) => return Some(i),
            StripAct::Shift(d) => {
                self.edit_song(|song| shift_click(song, d));
            }
            StripAct::Beat(i, d) => {
                self.edit_song(|song| move_beat(song, i, d));
            }
            StripAct::Seek(t) => self.seek(t),
            StripAct::Nothing => {}
        }
        None
    }

    fn audio_card(&mut self, ui: &mut Ui) {
        let Some(song) = self.song().cloned() else {
            return;
        };
        let states = self.stem_states(&song);
        let mut acts = Vec::new();
        card(ui, "Audio", |ui| {
            self.edit_song(|song| crate::app_stems::stems_card(ui, song, &states, &mut acts));
        });
        for a in acts {
            self.stem_act(a);
        }
    }

    fn tempo_table_card(&mut self, ui: &mut Ui) {
        let mut taps = std::mem::take(&mut self.row_taps);
        card(ui, "Tempo changes", |ui| {
            self.edit_song(|song| {
                if song.mode == TempoMode::Free {
                    ui.label(meta(
                        "The click follows every beat of the recording: only the bars and the \
                         time signatures here count.",
                    ));
                }
                tempo_table(ui, song, &mut taps);
            });
        });
        self.row_taps = taps;
    }

    fn cues_card(&mut self, ui: &mut Ui, focus: Option<usize>) {
        let Some(path) = self.doc.as_ref().map(|d| d.path.clone()) else {
            return;
        };
        let busy: Vec<String> = self
            .speaking
            .iter()
            .filter(|(p, _)| *p == path)
            .map(|(_, t)| t.clone())
            .collect();
        let mut voice = self.settings.voice;
        let mut acts = Vec::new();
        card(ui, "Cues and announcements", |ui| {
            self.edit_song(|song| cue_table(ui, song, &busy, &mut voice, &mut acts, focus));
        });
        if voice != self.settings.voice {
            self.settings.voice = voice;
            self.settings.save();
        }
        for a in acts {
            self.announcement(a);
        }
    }

    fn sound_card(&mut self, ui: &mut Ui) {
        card(ui, "Click sound", |ui| {
            self.change(|show| click_sound(ui, &mut show.click));
        });
    }

    fn timecode_card(&mut self, ui: &mut Ui) {
        let mut edit = std::mem::take(&mut self.tc_edit);
        card(ui, "Timecode start", |ui| {
            self.change(|show| {
                let mut rate = show.rate;
                if let Some(song) = show.songs.first_mut() {
                    song_timecode(ui, song, &mut rate, &mut edit);
                }
                show.rate = rate;
            });
        });
        self.tc_edit = edit;
    }

    fn announcement(&mut self, act: Act) {
        let i = match act {
            Act::Files => {
                if self.files.is_none() {
                    self.toggle_files();
                }
                return;
            }
            Act::Import(i) => return self.import_announcement(i),
            Act::Speak(i) => i,
        };
        let Some(path) = self.doc.as_ref().map(|d| d.path.clone()) else {
            return;
        };
        let Some(text) = self
            .song()
            .and_then(|s| s.cues.get(i))
            .map(|c| c.text.clone())
        else {
            return;
        };
        let (dir, tx) = (self.dir(), self.spoken.0.clone());
        let (voice, ctx) = (self.settings.voice, self.ctx.clone());
        let job = (path.clone(), text.clone());
        let made = std::thread::Builder::new()
            .name("speak".into())
            .spawn(move || {
                let file = say::speak(&dir, &text, voice);
                let _ = tx.send((path, text, file));
                ctx.request_repaint();
            });
        match made {
            Ok(_) => self.speaking.push(job),
            Err(e) => self.say(format!("Could not speak: {e}"), theme::ERROR),
        }
    }

    /// A recording for cue `i`.
    fn import_announcement(&mut self, i: usize) {
        if !self.dialogs {
            return;
        }
        let d = rfd::FileDialog::new().add_filter("WAV", &["wav", "WAV"]);
        let Some(p) = d.pick_file() else { return };
        match say::import(&self.dir(), &p) {
            Ok(f) => {
                self.edit_song(|song| {
                    if let Some(cue) = song.cues.get_mut(i) {
                        if cue.text.is_empty() {
                            cue.text = p.file_stem().unwrap_or_default().to_string_lossy().into();
                        }
                        cue.audio = f;
                    }
                });
                self.refresh_files();
            }
            Err(e) => self.say(format!("Could not copy the file: {e}"), theme::ERROR),
        }
    }

    /// Announcements that were made meanwhile.
    pub(crate) fn take_spoken(&mut self) {
        while let Ok((path, text, file)) = self.spoken.1.try_recv() {
            self.speaking.retain(|j| *j != (path.clone(), text.clone()));
            let file = match file {
                Ok(f) => f,
                Err(e) => {
                    self.say(format!("Could not speak \"{text}\": {e}"), theme::ERROR);
                    continue;
                }
            };
            if self.doc.as_ref().is_none_or(|d| d.path != path) {
                continue;
            }
            self.edit_song(|song| {
                for c in &mut song.cues {
                    if c.text == text && c.audio.is_empty() {
                        c.audio.clone_from(&file);
                    }
                }
            });
            self.refresh_files();
        }
    }

    pub(crate) fn audio_window(&mut self, ctx: &egui::Context) {
        if self.audio.is_none() {
            return;
        }
        let open = look::dialog(ctx, Icon::Settings, "Preview output", 480.0, |ui| {
            ui.label(meta(
                "These settings belong to this computer, not to the song.",
            ));
            ui.add_space(sp::S);
            self.audio_settings(ui);
        });
        if !open {
            self.audio = None;
        }
    }

    /// Device and outputs of `self.audio`; changes go to the listener.
    fn audio_settings(&mut self, ui: &mut Ui) {
        let Some(mut s) = self.audio.clone() else {
            return;
        };
        let before = s.clone();
        let name = s.device.clone().unwrap_or("System default".into());
        ComboBox::from_label("Device")
            .selected_text(name)
            .width(300.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut s.device, None, "System default");
                for d in &self.status.devices {
                    ui.selectable_value(&mut s.device, Some(d.name.clone()), &d.name);
                }
            });
        let a = &self.status.audio;
        ui.horizontal(|ui| match &a.error {
            Some(e) => look::state(ui, theme::ERROR, &format!("No sound: {e}")),
            None if a.channels == 0 => look::state(ui, theme::MUTED, "No audio device yet"),
            None => look::state(
                ui,
                theme::OK,
                &format!("{} Hz, {} outputs", a.rate, a.channels),
            ),
        });
        ui.label(meta("Song, click and cues are heard on outputs 1 and 2"));
        if s != before {
            self.send(ToEngine::Audio {
                settings: s.clone(),
            });
        }
        self.audio = Some(s);
    }
}

/// Title, notes, and what the click of the whole song needs.
fn song_head(ui: &mut Ui, song: &mut Song, time: &Timeline) {
    let l = ui.label(meta("Title"));
    ui.add(
        TextEdit::singleline(&mut song.title)
            .hint_text("Untitled song")
            .desired_width(f32::INFINITY)
            .font(egui::TextStyle::Heading),
    )
    .labelled_by(l.id);
    ui.add_space(sp::XS);
    let audio = song.stems.iter().any(|s| !s.mute);
    ui.horizontal_wrapped(|ui| {
        let l = ui.label("Length");
        ui.add(
            DragValue::new(&mut song.bars)
                .range(0..=MAX_BARS)
                .custom_formatter(|n, _| match n as u32 {
                    0 if audio => "as the audio".into(),
                    0 => "until stopped".into(),
                    n => n.to_string(),
                })
                .custom_parser(|s| match s.trim() {
                    "until stopped" | "as the audio" => Some(0.0),
                    s => s.parse().ok(),
                }),
        )
        .labelled_by(l.id)
        .on_hover_text(
            "0: the song ends with its audio; without audio the click runs until it is stopped",
        );
        if song.bars > 0 {
            ui.label("bars");
        }
        if time.end < OPEN_END {
            ui.label(RichText::new(mmss(time.end)).color(theme::MUTED))
                .on_hover_text("Length, with the count-in");
        }
        ui.add_space(sp::L);
        let l = ui.label("Count-in");
        ui.add(DragValue::new(&mut song.count_in).range(0..=8).speed(0.05))
            .labelled_by(l.id);
        ui.label("bars");
        ui.add_enabled(
            song.count_in > 0,
            egui::Checkbox::new(&mut song.spoken_count, "Spoken"),
        )
        .on_hover_text(
            "The computer's voice counts the count-in instead of the click (see Announcements)",
        );
        ui.add_space(sp::L);
        let l = ui.label("Clicks per beat");
        ui.add(
            DragValue::new(&mut song.subdivision)
                .range(1..=4)
                .speed(0.03),
        )
        .labelled_by(l.id);
        ui.add_space(sp::L);
        let l = ui.label("Number");
        ui.add(TextEdit::singleline(&mut song.number).desired_width(44.0))
            .labelled_by(l.id)
            .on_hover_text("Goes in front of the exported file's name, e.g. 7 or 3a; may be empty");
        ui.add_space(sp::L);
        ui.label(RichText::new(crate::app_timeline::tempo_line(song)).color(theme::MUTED));
    });
    ui.add_space(sp::XS);
    let l = ui.label(meta("Notes"));
    ui.add(
        TextEdit::multiline(&mut song.notes)
            .desired_width(f32::INFINITY)
            .desired_rows(2),
    )
    .labelled_by(l.id);
}

fn click_sound(ui: &mut Ui, click: &mut Click) {
    ui.horizontal_wrapped(|ui| {
        for s in ClickSound::ALL {
            look::choice(ui, &mut click.sound, s, Icon::Metronome, s.label());
        }
    });
    ui.add_space(sp::XS);
    for (db, text) in [
        (&mut click.accent_db, "First beat"),
        (&mut click.beat_db, "Other beats"),
        (&mut click.sub_db, "Between the beats"),
    ] {
        ui.add(Slider::new(db, -40.0..=0.0).suffix(" dB").text(text))
            .on_hover_text("Heard the next time you listen");
    }
}

/// Where the song starts on the timecode of a show.
fn song_timecode(ui: &mut Ui, song: &mut Song, rate: &mut FrameRate, edit: &mut TcEdit) {
    let shown = song.tc_start.map(|t| t.format(*rate)).unwrap_or_default();
    // Not being typed in: it shows the song's start.
    if edit.song != song.id || (!edit.typing && edit.text != shown) {
        edit.song = song.id;
        edit.text = shown;
    }
    ui.horizontal(|ui| {
        let l = ui.label("Starts at");
        let r = ui
            .add(
                TextEdit::singleline(&mut edit.text)
                    .hint_text("none")
                    .desired_width(130.0)
                    .font(egui::TextStyle::Monospace),
            )
            .labelled_by(l.id);
        edit.typing = r.has_focus();
        let text = edit.text.trim();
        let parsed: Option<Result<Timecode, _>> = (!text.is_empty()).then(|| text.parse());
        match &parsed {
            _ if !r.changed() => {}
            None => song.tc_start = None,
            Some(Ok(t)) => song.tc_start = Some(*t),
            Some(Err(_)) => {}
        }
        if matches!(parsed, Some(Err(_))) {
            ui.colored_label(theme::ERROR, "hh:mm:ss:ff");
        }
        if r.lost_focus() {
            edit.text = song.tc_start.map(|t| t.format(*rate)).unwrap_or_default();
        }
        ui.add_space(sp::M);
        ui.label("Frame rate");
        ComboBox::from_id_salt("rate")
            .selected_text(rate.label())
            .show_ui(ui, |ui| {
                for r in RATES {
                    ui.selectable_value(rate, r, r.label());
                }
            });
    });
    ui.label(meta(
        "Only a note for whoever sets up the show: it is written into \"Export summary.txt\" next \
         to the exported files, not into the audio files.",
    ));
}

/// What the shapes on the timeline mean.
fn legend(ui: &mut Ui) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        for t in ["count-in", "tempo", "cue", "announcement"] {
            let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 12.0), egui::Sense::hover());
            let p = ui.painter();
            let line = egui::Stroke::new(1.5, theme::BRAND);
            match t {
                "count-in" => {
                    p.rect_filled(r, 0, c::BG3_HOVER);
                }
                "tempo" => {
                    p.rect_filled(r, 0, look::tint(0.17));
                    p.hline(r.x_range(), r.top() + 1.0, line);
                }
                "cue" => {
                    p.rect_filled(r, 0, c::BG3_HOVER);
                    p.vline(r.left() + 1.5, r.y_range(), (3.0, c::TEXT_STRONG));
                }
                _ => {
                    p.rect_filled(r, 0, crate::app_timeline::SAY);
                    paint(p, r.shrink(1.5), Icon::Sound, c::INK);
                }
            }
            ui.label(meta(t));
            ui.add_space(9.0);
        }
    });
}

type Taps = Vec<(usize, Instant)>;

/// The tempo tapped, after a few taps.
fn tap(taps: &mut Taps, row: usize, now: Instant) -> Option<f64> {
    taps.retain(|(r, _)| *r == row);
    if taps
        .last()
        .is_some_and(|(_, t)| now.duration_since(*t) > Duration::from_secs(3))
    {
        taps.clear();
    }
    taps.push((row, now));
    if taps.len() > 9 {
        taps.remove(0);
    }
    let (first, n) = (taps.first()?.1, taps.len());
    let secs = now.duration_since(first).as_secs_f64();
    (n >= 4 && secs > 0.0).then(|| (60.0 * (n - 1) as f64 / secs).round())
}

fn tempo_table(ui: &mut Ui, song: &mut Song, taps: &mut Taps) {
    let (mut remove, n) = (None, song.tempo.len());
    Grid::new("tempo").spacing([12.0, 6.0]).show(ui, |ui| {
        for h in ["From bar", "BPM (quarters)", "Time", "", "", ""] {
            ui.label(RichText::new(h).small().color(theme::MUTED));
        }
        ui.end_row();
        for (i, t) in song.tempo.iter_mut().enumerate() {
            if i == 0 {
                ui.label("1");
            } else {
                ui.add(DragValue::new(&mut t.bar).range(2..=MAX_BARS).speed(0.1));
            }
            ui.horizontal(|ui| {
                ui.add(
                    DragValue::new(&mut t.bpm)
                        .range(BPM)
                        .speed(0.2)
                        .max_decimals(3),
                );
                let b = button(Icon::Pulse, "Tap").quiet().small();
                if ui.add(b).on_hover_text("Tap the beat").clicked() {
                    if let Some(b) = tap(taps, i, Instant::now()) {
                        // One tap per beat of the bar, the tempo in quarters.
                        let quarters = b * 4.0 / f64::from(t.unit.max(1));
                        t.bpm = quarters.clamp(*BPM.start(), *BPM.end());
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.add(DragValue::new(&mut t.beats).range(1..=32).speed(0.05));
                ui.label("/");
                ComboBox::from_id_salt(("unit", i))
                    .width(44.0)
                    .selected_text(t.unit.to_string())
                    .show_ui(ui, |ui| {
                        for u in [1, 2, 4, 8, 16] {
                            ui.selectable_value(&mut t.unit, u, u.to_string());
                        }
                    });
            });
            ui.add_enabled_ui(i + 1 < n, |ui| {
                ui.checkbox(&mut t.ramp, "Glide to the next");
            });
            let b = icon_only(Icon::Close, "Remove tempo change")
                .quiet()
                .small();
            if ui.add_enabled(i > 0, b).clicked() {
                remove = Some(i);
            }
            ui.end_row();
        }
    });
    if let Some(i) = remove {
        song.tempo.remove(i);
    }
    if song.tempo.is_empty() {
        song.tempo.push(Tempo::default());
    }
    ui.add_space(sp::XS);
    if ui
        .add(button(Icon::Plus, "Add tempo change").small())
        .clicked()
    {
        let last = song.tempo.last().copied().unwrap_or_default();
        song.tempo.push(Tempo {
            bar: (last.bar + 8).min(MAX_BARS),
            ramp: false,
            ..last
        });
    }
}

/// The cue's streamer in the conductor video: on or off, how long, its colour.
fn streamer(ui: &mut Ui, c: &mut Cue, i: usize) {
    let label = match c.streamer {
        true => RichText::new(format!("{} beats", c.streamer_beats))
            .color(crate::video::color(&c.streamer_color)),
        false => RichText::new("none").color(theme::MUTED),
    };
    ui.push_id(("streamer", i), |ui| {
        ui.menu_button(label, |ui| {
            ui.checkbox(&mut c.streamer, "Streamer into this cue");
            ui.add_enabled_ui(c.streamer, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Starts");
                    ui.add(
                        DragValue::new(&mut c.streamer_beats)
                            .range(1..=64)
                            .speed(0.05)
                            .suffix(" beats before"),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label("Colour");
                    for n in std::iter::once("").chain(COLORS) {
                        let word = if n.is_empty() { "white" } else { n };
                        let t = RichText::new(word).color(crate::video::color(n));
                        ui.selectable_value(&mut c.streamer_color, n.to_string(), t);
                    }
                });
            });
        })
        .response
        .on_hover_text("A line that runs across the conductor video until the cue");
    });
}

fn cue_table(
    ui: &mut Ui,
    song: &mut Song,
    busy: &[String],
    voice: &mut Voice,
    acts: &mut Vec<Act>,
    focus: Option<usize>,
) {
    let mut remove = None;
    if song.cues.is_empty() {
        look::empty(
            ui,
            Icon::Flag,
            "No cues yet. A cue marks a bar, and an announcement can speak it before it comes.",
        );
    }
    Grid::new("cues").spacing([10.0, 6.0]).show(ui, |ui| {
        if !song.cues.is_empty() {
            for h in [
                "Bar",
                "Beat",
                "No.",
                "Cue",
                "Colour",
                "Streamer",
                "Announcement",
                "",
            ] {
                ui.label(RichText::new(h).small().color(theme::MUTED));
            }
            ui.end_row();
        }
        for (i, c) in song.cues.iter_mut().enumerate() {
            ui.add(DragValue::new(&mut c.bar).range(1..=MAX_BARS).speed(0.1));
            ui.add(DragValue::new(&mut c.beat).range(1..=32).speed(0.05));
            ui.add_sized([44.0, 26.0], TextEdit::singleline(&mut c.number))
                .on_hover_text("Cue number, e.g. 12 or 3a");
            let name = ui.add_sized(
                [180.0, 26.0],
                TextEdit::singleline(&mut c.text)
                    .hint_text("Chorus")
                    .id_salt(("cue_text", i)),
            );
            if focus == Some(i) {
                name.request_focus();
                name.scroll_to_me(Some(egui::Align::Center));
            }
            let name = if c.color.is_empty() { "none" } else { &c.color };
            ComboBox::from_id_salt(("color", i))
                .width(80.0)
                .selected_text(RichText::new(name).color(color(&c.color)))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut c.color, String::new(), "none");
                    for n in COLORS {
                        let t = RichText::new(n).color(color(n));
                        ui.selectable_value(&mut c.color, n.to_string(), t);
                    }
                });
            streamer(ui, c, i);
            ui.horizontal(|ui| {
                if busy.contains(&c.text) {
                    ui.spinner();
                } else if c.audio.is_empty() {
                    let ok = !c.text.trim().is_empty();
                    let b = button(Icon::Sound, "Speak").quiet().small();
                    let r = ui.add_enabled(ok, b);
                    if r.on_hover_text("Let the computer speak the cue's text")
                        .clicked()
                    {
                        acts.push(Act::Speak(i));
                    }
                    let b = button(Icon::Folder, "WAV…").quiet().small();
                    if ui.add(b).on_hover_text("Use a recording").clicked() {
                        acts.push(Act::Import(i));
                    }
                } else {
                    ui.add(
                        DragValue::new(&mut c.lead_beats)
                            .range(0..=64)
                            .speed(0.05)
                            .suffix(" beats before"),
                    );
                    let file = c.audio.rsplit('/').next().unwrap_or_default();
                    let short: String = file.chars().take(18).collect();
                    ui.label(RichText::new(short).small().color(theme::MUTED))
                        .on_hover_text(&c.audio);
                    let b = icon_only(Icon::Close, "Leave this announcement out");
                    if ui.add(b.quiet().small()).clicked() {
                        c.audio.clear();
                    }
                }
            });
            if ui.add(look::remove(Icon::Trash, "Remove cue")).clicked() {
                remove = Some(i);
            }
            ui.end_row();
        }
    });
    if let Some(i) = remove {
        song.cues.remove(i);
    }
    ui.add_space(sp::XS);
    ui.horizontal(|ui| {
        if ui.add(button(Icon::Plus, "Add cue").small()).clicked() {
            let bar = song.cues.last().map_or(1, |c| (c.bar + 8).min(MAX_BARS));
            song.cues.push(Cue {
                bar,
                ..Cue::default()
            });
        }
        ui.add_space(12.0);
        voice_choice(ui, voice);
        if ui
            .add(button(Icon::List, "Files…").quiet().small())
            .on_hover_text("All announcement files in the song's folder")
            .clicked()
        {
            acts.push(Act::Files);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tapping_gives_a_tempo() {
        let (t0, mut taps) = (Instant::now(), Taps::new());
        let at = |ms| t0 + Duration::from_millis(ms);
        for (ms, want) in [(0, None), (500, None), (1010, None), (1500, Some(120.0))] {
            assert_eq!(tap(&mut taps, 0, at(ms)), want);
        }
        // Another row or a long pause starts over.
        assert_eq!(tap(&mut taps, 1, at(2000)), None);
        assert_eq!(tap(&mut taps, 1, at(9000)), None);
        assert_eq!(taps.len(), 1);
    }
}
