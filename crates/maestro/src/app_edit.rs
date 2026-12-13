//! EDIT: the setlist, the song editor, the click sound and the audio outputs.

use crate::app::App;
use crate::app_files::voice_choice;
use crate::app_timeline::StripAct;
use crate::say::{self, Voice};
use crate::theme;
use egui::{ComboBox, DragValue, Grid, RichText, ScrollArea, Slider, TextEdit, Ui};
use mae_core::ipc::{AudioSettings, ToEngine};
use mae_core::show::{ClickSound, Cue, Show, Song, Tempo, TempoMode, BPM, COLORS, MAX_BARS};
use mae_core::tempo::Timeline;
use std::time::{Duration, Instant};

/// What the pages want done after drawing.
enum Act {
    Import(usize),
    Speak(usize),
    Files,
}

/// Move the click against the audio by `d` seconds.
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

fn title(s: &Song) -> &str {
    match (s.title.is_empty(), s.is_text()) {
        (false, _) => &s.title,
        (true, false) => "Untitled song",
        (true, true) => s
            .text
            .lines()
            .next()
            .filter(|l| !l.trim().is_empty())
            .unwrap_or("Text"),
    }
}

fn section(ui: &mut Ui, text: &str) {
    ui.add_space(14.0);
    ui.label(RichText::new(text).strong().color(theme::BRAND));
}

/// A titled card: one thing of the song.
fn card<R>(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.add_space(10.0);
    egui::Frame::new()
        .fill(theme::CARD)
        .corner_radius(8)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).strong().color(theme::BRAND));
            ui.add_space(6.0);
            add(ui)
        })
        .inner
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

/// A song in the setlist: number and title, and below what it is.
fn setlist_row(
    ui: &mut Ui,
    i: usize,
    s: &Song,
    line: &str,
    on: bool,
    playing: bool,
) -> egui::Response {
    let size = egui::vec2(ui.available_width(), 42.0);
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
    let label = format!("{}  {}", s.number_at(i), title(s));
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &label));
    let fill = match (on, r.hovered()) {
        (true, _) => ui.visuals().selection.bg_fill,
        (false, true) => theme::CARD,
        (false, false) => egui::Color32::TRANSPARENT,
    };
    let p = ui.painter_at(rect);
    p.rect_filled(rect.shrink2(egui::vec2(0.0, 1.0)), 5, fill);
    let ink = match (playing, s.is_text()) {
        (true, _) => theme::OK,
        (false, true) => theme::MUTED,
        (false, false) => theme::TEXT,
    };
    let font = match s.is_text() {
        true => egui::FontId::proportional(14.0),
        false => egui::FontId::proportional(15.0),
    };
    let x = rect.left() + 10.0;
    p.text(
        egui::pos2(x, rect.top() + 13.0),
        egui::Align2::LEFT_CENTER,
        &label,
        font,
        ink,
    );
    let sub = if playing {
        format!("playing  ·  {line}")
    } else {
        line.to_string()
    };
    p.text(
        egui::pos2(x + 18.0, rect.top() + 30.0),
        egui::Align2::LEFT_CENTER,
        sub,
        egui::FontId::proportional(11.0),
        if on { theme::TEXT } else { theme::MUTED },
    );
    r
}

impl App {
    pub(crate) fn setlist_edit(&mut self, ui: &mut Ui) {
        let Some(doc) = &mut self.doc else { return };
        let before = doc.show.clone();
        let songs = &mut doc.show.songs;
        let mut edit = self.edit;
        if ui
            .selectable_label(edit.is_none(), "Show settings")
            .clicked()
        {
            edit = None;
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(RichText::new("SETLIST").small().color(theme::MUTED));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Add song").clicked() {
                    let id = before.next_id();
                    let at = songs.iter().position(|s| Some(s.id) == edit);
                    let at = at.map_or(songs.len(), |i| i + 1);
                    songs.insert(
                        at,
                        Song {
                            id,
                            title: format!("Song {id}"),
                            ..Song::default()
                        },
                    );
                    edit = Some(id);
                }
                if ui
                    .button("Add text")
                    .on_hover_text(
                        "Text for the conductor screen, e.g. for the host, between songs",
                    )
                    .clicked()
                {
                    let id = before.next_id();
                    let at = songs.iter().position(|s| Some(s.id) == edit);
                    let at = at.map_or(songs.len(), |i| i + 1);
                    songs.insert(
                        at,
                        Song {
                            id,
                            kind: mae_core::show::Kind::Text,
                            ..Song::default()
                        },
                    );
                    edit = Some(id);
                }
            });
        });
        let at = songs.iter().position(|s| Some(s.id) == edit);
        ui.horizontal(|ui| {
            let on = |ok: bool, ui: &mut Ui, t: &str| {
                ui.add_enabled(ok, egui::Button::new(t).small()).clicked()
            };
            let Some(i) = at else {
                ui.label(
                    RichText::new("No song selected")
                        .small()
                        .color(theme::MUTED),
                );
                return;
            };
            if on(i > 0, ui, "Up") {
                songs.swap(i, i - 1);
            }
            if on(i + 1 < songs.len(), ui, "Down") {
                songs.swap(i, i + 1);
            }
            if on(true, ui, "Duplicate") {
                let mut s = songs[i].clone();
                s.id = before.next_id();
                s.title.push_str(" copy");
                s.number.clear();
                edit = Some(s.id);
                songs.insert(i + 1, s);
            }
            if on(true, ui, "Delete") {
                songs.remove(i);
                edit = songs.get(i).or(songs.last()).map(|s| s.id);
            }
        });
        let playing = self.status.playing.as_ref().map(|p| p.song);
        let rate = before.rate;
        let lengths = &mut self.lengths;
        lengths.retain(|id, _| songs.iter().any(|s| s.id == *id));
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for (i, s) in songs.iter().enumerate() {
                let len = match lengths.get(&s.id) {
                    Some((was, len)) if was == s => *len,
                    _ => {
                        let len = Timeline::new(s).end;
                        lengths.insert(s.id, (s.clone(), len));
                        len
                    }
                };
                let line = crate::app_timeline::setlist_line(s, len, rate);
                let on = edit == Some(s.id);
                if setlist_row(ui, i, s, &line, on, playing == Some(s.id)).clicked() {
                    edit = Some(s.id);
                }
            }
        });
        if edit != self.edit {
            self.edit = edit;
            self.taps.clear();
        }
        self.edited(before);
    }

    pub(crate) fn edit_page(&mut self, ui: &mut Ui) {
        let id = self.edit;
        let editing = self
            .doc
            .as_ref()
            .and_then(|d| d.show.songs.iter().find(|s| Some(s.id) == id))
            .filter(|s| !s.is_text())
            .cloned();
        let (waves, states) = match editing {
            Some(song) => {
                let audio = self.edit_time.get(&song).audio;
                (self.stem_waves(&song, audio), self.stem_states(&song))
            }
            None => (Vec::new(), Vec::new()),
        };
        let mut stem_acts = Vec::new();
        // Listening: where it is now.
        let listening = self
            .preview_seen
            .filter(|(p, _)| Some(p.song) == id)
            .map(|(p, at)| p.secs + at.elapsed().as_secs_f64());
        let cursor = id.and_then(|i| self.cursor.get(&i).copied());
        let mut listen: Option<Option<f64>> = None;
        let mut levels = self.preview_db;
        let detecting = self
            .tempo_job
            .as_ref()
            .filter(|j| Some(j.song) == id)
            .map(|j| j.progress());
        let Some(doc) = &mut self.doc else { return };
        let before = doc.show.clone();
        let id = self.edit;
        let place = doc
            .show
            .songs
            .iter()
            .position(|s| Some(s.id) == id)
            .unwrap_or(0);
        let twice = doc.show.twice();
        let mut acts = Vec::new();
        let busy: Vec<String> = self
            .speaking
            .iter()
            .filter(|(s, _)| Some(*s) == id)
            .map(|(_, t)| t.clone())
            .collect();
        let mut voice = self.settings.voice;
        let tc_edit = &mut self.tc_edit;
        let rate = doc.show.rate;
        let shown = &mut self.edit_time;
        let now = self
            .status
            .playing
            .as_ref()
            .filter(|p| Some(p.song) == id)
            .and_then(|_| self.clock.secs(Instant::now()))
            .or(listening);
        if now.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(40));
        }
        // A cue clicked on the timeline: its row gets the focus.
        let mut focus = None;
        let mut seek = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            match doc.show.songs.iter_mut().find(|s| Some(s.id) == id) {
                Some(song) if song.is_text() => crate::app_screen::text_entry(ui, song),
                Some(song) => {
                    // Not under the fingers of someone typing a number.
                    let idle = ui.ctx().memory(|m| m.focused().is_none())
                        && !ui.input(|i| i.pointer.any_down());
                    if idle {
                        song.tempo.sort_by_key(|t| t.bar);
                        song.cues.sort_by_key(|c| (c.bar, c.beat));
                    }
                    let time = shown.get(song).clone();
                    let shared = twice
                        .iter()
                        .any(|n| n.eq_ignore_ascii_case(&song.number_at(place)));
                    song_head(ui, song, &time, place, shared);
                    card(ui, "What happens", |ui| {
                        ui.horizontal(|ui| {
                            match listening.is_some() {
                                true => {
                                    if ui.button("Stop").clicked() {
                                        listen = Some(None);
                                    }
                                }
                                false => {
                                    if ui
                                        .button("Listen")
                                        .on_hover_text(
                                            "The song's audio with click and cues, \
                                             on outputs 1 and 2, from the marker",
                                        )
                                        .clicked()
                                    {
                                        listen = Some(Some(cursor.unwrap_or(0.0)));
                                    }
                                }
                            }
                            ui.add_space(10.0);
                            ui.label("Click");
                            ui.add(Slider::new(&mut levels.0, -40.0..=6.0).suffix(" dB"));
                            ui.label("Audio");
                            ui.add(Slider::new(&mut levels.1, -40.0..=6.0).suffix(" dB"));
                            ui.add_space(10.0);
                            let at = cursor.map(|c| c - time.audio);
                            if ui
                                .add_enabled(
                                    at.is_some() && !song.stems.is_empty(),
                                    egui::Button::new("Bar 1 here"),
                                )
                                .on_hover_text("Bar 1 on the beat nearest the marker")
                                .on_disabled_hover_text("Click the timeline where bar 1 is")
                                .clicked()
                            {
                                if let Some(at) = at {
                                    crate::app_tempo::bar_one_here(song, at);
                                }
                            }
                        });
                        match crate::app_timeline::strip(ui, song, &time, now, cursor, &waves) {
                            StripAct::Cue(i) => focus = Some(i),
                            StripAct::Shift(d) => shift_click(song, d),
                            StripAct::Beat(i, d) => move_beat(song, i, d),
                            StripAct::Seek(t) => {
                                listen = match listening.is_some() {
                                    true => Some(Some(t)),
                                    false => listen,
                                };
                                seek = Some(t);
                            }
                            StripAct::Nothing => {}
                        }
                        legend(ui);
                    });
                    card(ui, "Audio", |ui| {
                        crate::app_stems::stems_card(ui, song, &states, detecting, &mut stem_acts)
                    });
                    ui.columns(2, |c| {
                        card(&mut c[0], "Click", |ui| click_settings(ui, song, &time));
                        card(&mut c[1], "Start", |ui| {
                            crate::app_sync::song_timecode(ui, song, rate, tc_edit);
                            ui.checkbox(&mut song.lead, "Wait 0.5 s after GO")
                                .on_hover_text(
                                    "Gives wireless receivers time, so the first click is not lost",
                                );
                        });
                    });
                    card(ui, "Tempo", |ui| tempo_table(ui, song, &mut self.taps));
                    card(ui, "Cues and announcements", |ui| {
                        cue_table(ui, song, &busy, &mut voice, &mut acts, focus)
                    });
                }
                None => show_settings(ui, &mut doc.show),
            }
        });
        if voice != self.settings.voice {
            self.settings.voice = voice;
            self.settings.save();
        }
        let count_changed = self
            .doc
            .as_ref()
            .is_some_and(|d| d.show.spoken_count_up_to() != before.spoken_count_up_to());
        self.edited(before);
        if count_changed {
            self.complete_count();
        }
        for a in acts {
            self.announcement(a);
        }
        for a in stem_acts {
            self.stem_act(a);
        }
        if let (Some(t), Some(i)) = (seek, id) {
            self.cursor.insert(i, t);
        }
        let changed_levels = levels != self.preview_db;
        self.preview_db = levels;
        if changed_levels && listening.is_some() && listen.is_none() {
            listen = Some(now);
        }
        match (listen, id) {
            (Some(Some(from)), Some(song)) => {
                // `send` brings the latest edits first: they are heard too.
                self.send(ToEngine::Preview {
                    song,
                    from,
                    click_db: levels.0,
                    audio_db: levels.1,
                });
            }
            (Some(None), _) => self.send(ToEngine::PreviewStop),
            _ => {}
        }
    }

    fn announcement(&mut self, act: Act) {
        if matches!(act, Act::Files) {
            if self.files.is_none() {
                self.toggle_files();
            }
            return;
        }
        let (Some(doc), Some(id)) = (&mut self.doc, self.edit) else {
            return;
        };
        let Some(dir) = doc.path.parent().map(|p| p.to_path_buf()) else {
            return;
        };
        let before = doc.show.clone();
        let Some(song) = doc.show.songs.iter_mut().find(|s| s.id == id) else {
            return;
        };
        match act {
            Act::Files => {}
            Act::Import(i) => {
                if !self.dialogs {
                    return;
                }
                let d = rfd::FileDialog::new().add_filter("WAV", &["wav", "WAV"]);
                let (Some(p), Some(cue)) = (d.pick_file(), song.cues.get_mut(i)) else {
                    return;
                };
                match say::import(&dir, &p) {
                    Ok(f) => {
                        if cue.text.is_empty() {
                            cue.text = p.file_stem().unwrap_or_default().to_string_lossy().into();
                        }
                        cue.audio = f;
                        self.edited(before);
                    }
                    Err(e) => self.say(format!("Could not copy the file: {e}"), theme::ERROR),
                }
            }
            Act::Speak(i) => {
                let Some(text) = song.cues.get(i).map(|c| c.text.clone()) else {
                    return;
                };
                let (tx, voice) = (self.spoken.0.clone(), self.settings.voice);
                let (path, ctx) = (doc.path.clone(), self.ctx.clone());
                let job = (id, text.clone());
                let made = std::thread::Builder::new().spawn(move || {
                    let file = say::speak(&dir, &text, voice);
                    let _ = tx.send((path, id, text, file));
                    ctx.request_repaint();
                });
                match made {
                    Ok(_) => self.speaking.push(job),
                    Err(e) => self.say(format!("Could not speak: {e}"), theme::ERROR),
                }
            }
        }
    }

    /// Announcements that were made meanwhile.
    pub(crate) fn take_spoken(&mut self) {
        while let Ok((path, id, text, file)) = self.spoken.1.try_recv() {
            self.speaking.retain(|j| *j != (id, text.clone()));
            let file = match file {
                Ok(f) => f,
                Err(e) => {
                    self.say(format!("Could not speak \"{text}\": {e}"), theme::ERROR);
                    continue;
                }
            };
            let Some(doc) = self.doc.as_mut().filter(|d| d.path == path) else {
                continue;
            };
            let before = doc.show.clone();
            for s in doc.show.songs.iter_mut().filter(|s| s.id == id) {
                for c in &mut s.cues {
                    if c.text == text && c.audio.is_empty() {
                        c.audio.clone_from(&file);
                    }
                }
            }
            self.edited(before);
            self.refresh_files();
        }
    }

    pub(crate) fn audio_window(&mut self, ctx: &egui::Context) {
        if self.audio.is_none() {
            return;
        }
        let mut open = true;
        egui::Window::new("Audio outputs")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(460.0)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .show(ctx, |ui| {
                ui.label("These settings belong to this computer, not to the show.");
                ui.add_space(6.0);
                self.audio_settings(ui);
            });
        if !open {
            self.audio = None;
        }
    }

    /// Device and outputs of `self.audio`; changes go to the engine.
    pub(crate) fn audio_settings(&mut self, ui: &mut Ui) {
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
        match &a.error {
            Some(e) => ui.colored_label(theme::ERROR, format!("No sound: {e}")),
            None => ui.label(
                RichText::new(format!("{} Hz, {} outputs", a.rate, a.channels)).color(theme::MUTED),
            ),
        };
        let known = match &s.device {
            Some(n) => self.status.devices.iter().find(|d| d.name == *n),
            None => None,
        };
        let most = known
            .map_or(a.channels, |d| d.channels)
            .max(highest(&s))
            .clamp(2, 64) as u16;
        outputs(ui, "Click", &mut s.click_out, &mut s.click_db, most);
        outputs(ui, "Announcements", &mut s.say_out, &mut s.say_db, most);
        if s != before {
            self.send(ToEngine::Audio {
                settings: s.clone(),
            });
        }
        self.audio = Some(s);
    }
}

fn highest(s: &AudioSettings) -> usize {
    let all = s.click_out.iter().chain(&s.say_out);
    all.map(|c| usize::from(*c) + 1).max().unwrap_or(2)
}

fn outputs(ui: &mut Ui, what: &str, outs: &mut Vec<u16>, db: &mut f32, most: u16) {
    section(ui, what);
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(440.0);
        ui.spacing_mut().item_spacing = egui::vec2(3.0, 3.0);
        for c in 0..most {
            let on = outs.contains(&c);
            if ui.selectable_label(on, format!("{}", c + 1)).clicked() {
                if on {
                    outs.retain(|o| *o != c);
                } else {
                    outs.push(c);
                    outs.sort_unstable();
                }
            }
        }
    });
    if outs.is_empty() {
        ui.colored_label(theme::WARN, "No output chosen: not audible");
    }
    ui.add(Slider::new(db, -40.0..=6.0).suffix(" dB").text("Level"));
}

fn show_settings(ui: &mut Ui, show: &mut Show) {
    card(ui, "Show", |ui| {
        let l = ui.label(RichText::new("Show name").small().color(theme::MUTED));
        ui.add(TextEdit::singleline(&mut show.name).desired_width(f32::INFINITY))
            .labelled_by(l.id);
        ui.add_space(6.0);
        let l = ui.label(RichText::new("Notes").small().color(theme::MUTED));
        ui.add(
            TextEdit::multiline(&mut show.notes)
                .desired_width(f32::INFINITY)
                .desired_rows(4),
        )
        .labelled_by(l.id);
        ui.add_space(6.0);
        crate::app_sync::show_rate(ui, &mut show.rate);
    });
    card(ui, "Click sound", |ui| {
        let c = &mut show.click;
        ui.horizontal(|ui| {
            for s in ClickSound::ALL {
                ui.selectable_value(&mut c.sound, s, s.label());
            }
        });
        for (db, text) in [
            (&mut c.accent_db, "First beat"),
            (&mut c.beat_db, "Other beats"),
            (&mut c.sub_db, "Between the beats"),
        ] {
            ui.add(Slider::new(db, -40.0..=0.0).suffix(" dB").text(text));
        }
        ui.label(
            RichText::new("Changes are heard at the next start of a song.")
                .small()
                .color(theme::MUTED),
        );
    });
    card(ui, "Conductor screen", |ui| {
        crate::app_screen::show_screen(ui, show)
    });
}

/// `place`: where it is in the setlist (from 0); `shared`: another entry
/// has its number.
fn song_head(ui: &mut Ui, song: &mut Song, time: &Timeline, place: usize, shared: bool) {
    Grid::new("song_head")
        .num_columns(2)
        .spacing([10.0, 2.0])
        .show(ui, |ui| {
            let n = ui.label(RichText::new("No.").small().color(theme::MUTED));
            let t = ui.label(RichText::new("Title").small().color(theme::MUTED));
            ui.end_row();
            ui.add(
                TextEdit::singleline(&mut song.number)
                    .hint_text((place + 1).to_string())
                    .desired_width(56.0)
                    .font(egui::TextStyle::Heading),
            )
            .labelled_by(n.id)
            .on_hover_text(
                "Any number, e.g. 12 or 3a: shown in the setlist and used by remote control \
             (start?song=12). Empty: its place in the setlist.",
            );
            ui.add(
                TextEdit::singleline(&mut song.title)
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Heading),
            )
            .labelled_by(t.id);
            ui.end_row();
        });
    if shared {
        ui.colored_label(
            theme::WARN,
            format!(
                "No. {} is used twice: remote control can start only one of them.",
                song.number_at(place)
            ),
        );
    }
    let mut facts = vec![crate::app_timeline::tempo_line(song)];
    facts.push(match song.bars {
        0 => "until stopped".into(),
        n => format!("{n} bars, {}", mmss(time.end)),
    });
    if song.count_in > 0 {
        let spoken = if song.spoken_count { ", spoken" } else { "" };
        facts.push(format!("count-in {} bar(s){spoken}", song.count_in));
    }
    facts.push(format!("{} cue(s)", song.cues.len()));
    facts.push(match song.tc_start {
        Some(_) => "starts with the timecode".into(),
        None => "starts with GO".into(),
    });
    ui.label(RichText::new(facts.join("  ·  ")).color(theme::MUTED));
    ui.add_space(4.0);
    let l = ui.label(
        RichText::new("Notes (shown in show mode)")
            .small()
            .color(theme::MUTED),
    );
    ui.add(
        TextEdit::multiline(&mut song.notes)
            .desired_width(f32::INFINITY)
            .desired_rows(2),
    )
    .labelled_by(l.id);
}

/// What the colours of the timeline mean.
fn legend(ui: &mut Ui) {
    ui.horizontal_wrapped(|ui| {
        for (c, t) in [
            (theme::LINE, "count-in"),
            (theme::ACCENT, "tempo"),
            (theme::TEXT, "cue"),
            (theme::MUTED, "streamer"),
            (theme::WARN, "announcement"),
        ] {
            let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
            ui.painter().rect_filled(r, 2, c);
            ui.label(RichText::new(t).small().color(theme::MUTED));
            ui.add_space(6.0);
        }
    });
}

fn click_settings(ui: &mut Ui, song: &mut Song, time: &Timeline) {
    Grid::new("click")
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            ui.label("Length");
            ui.horizontal(|ui| {
                ui.add(
                    DragValue::new(&mut song.bars)
                        .range(0..=MAX_BARS)
                        .custom_formatter(|n, _| match n as u32 {
                            0 => "until stopped".into(),
                            n => n.to_string(),
                        })
                        .custom_parser(|s| match s.trim() {
                            "until stopped" => Some(0.0),
                            s => s.parse().ok(),
                        }),
                )
                .on_hover_text("0: the click runs until it is stopped");
                ui.label("bars");
                if song.bars > 0 {
                    ui.label(RichText::new(mmss(time.end)).color(theme::MUTED))
                        .on_hover_text("Length, with the count-in");
                }
            });
            ui.end_row();
            ui.label("Count-in");
            ui.horizontal(|ui| {
                ui.add(DragValue::new(&mut song.count_in).range(0..=8).speed(0.05));
                ui.label("bars");
                ui.add_enabled(
                    song.count_in > 0,
                    egui::Checkbox::new(&mut song.spoken_count, "Spoken"),
                )
                .on_hover_text(
                    "The computer's voice counts the count-in instead of the click \
                 (see Announcements)",
                );
            });
            ui.end_row();
            ui.label("Clicks per beat");
            ui.add(
                DragValue::new(&mut song.subdivision)
                    .range(1..=4)
                    .speed(0.03),
            );
            ui.end_row();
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
                t.bar = 1;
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
                if ui.button("Tap").on_hover_text("Tap the beat").clicked() {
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
            if ui.add_enabled(i > 0, egui::Button::new("Remove")).clicked() {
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
    if ui.button("Add tempo change").clicked() {
        let last = song.tempo.last().copied().unwrap_or_default();
        song.tempo.push(Tempo {
            bar: (last.bar + 8).min(MAX_BARS),
            ramp: false,
            ..last
        });
    }
}

/// The cue's streamer: on or off, how long, its colour.
fn streamer(ui: &mut Ui, c: &mut Cue, i: usize) {
    let label = match c.streamer {
        true => RichText::new(format!("{} beats", c.streamer_beats))
            .color(mae_view::color(&c.streamer_color)),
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
                    ui.selectable_value(
                        &mut c.streamer_color,
                        String::new(),
                        RichText::new("white").color(egui::Color32::WHITE),
                    );
                    for n in COLORS {
                        ui.selectable_value(
                            &mut c.streamer_color,
                            n.to_string(),
                            RichText::new(n).color(color(n)),
                        );
                    }
                });
            });
        });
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
    Grid::new("cues").spacing([12.0, 6.0]).show(ui, |ui| {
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
                .on_hover_text("Cue number, shown with the song title");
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
                    let b = egui::Button::new("Speak");
                    let r = ui.add_enabled(ok, b);
                    if r.on_hover_text("Let the computer speak the cue's text")
                        .clicked()
                    {
                        acts.push(Act::Speak(i));
                    }
                    if ui.button("WAV…").on_hover_text("Use a recording").clicked() {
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
                    if ui.small_button("Clear").clicked() {
                        c.audio.clear();
                    }
                }
            });
            if ui.button("Remove").clicked() {
                remove = Some(i);
            }
            ui.end_row();
        }
    });
    if let Some(i) = remove {
        song.cues.remove(i);
    }
    ui.horizontal(|ui| {
        if ui.button("Add cue").clicked() {
            let bar = song.cues.last().map_or(1, |c| (c.bar + 8).min(MAX_BARS));
            song.cues.push(Cue {
                bar,
                ..Cue::default()
            });
        }
        ui.add_space(12.0);
        voice_choice(ui, voice);
        if ui
            .button("Files…")
            .on_hover_text("All announcement files of this show")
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
