//! EDIT: the setlist, the song editor, the click sound and the audio outputs.

use crate::app::App;
use crate::app_files::voice_choice;
use crate::app_timeline::StripAct;
use crate::look::{self, section, section_with};
use crate::say::{self, Voice};
use crate::theme;
use crate::ui_buttons::{button, icon_only, paint, Icon};
use crate::ui_kit::{c, meta, r as radius, sp, ts};
use egui::{ComboBox, DragValue, Grid, RichText, ScrollArea, Slider, TextEdit, Ui};
use mae_core::ipc::ToEngine;
use mae_core::show::{ClickSound, Cue, Show, Song, Tempo, TempoMode, BPM, COLORS, MAX_BARS};
use mae_core::tempo::Timeline;
use std::time::{Duration, Instant};

/// The width the widest table of a song needs.
const TABLES: f32 = 800.0;

/// What the pages want done after drawing.
enum Act {
    Import(usize),
    Speak(usize),
    Files,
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

/// A song's length, worked out again only when the song changed.
pub(crate) fn length_of(
    known: &mut std::collections::HashMap<mae_core::show::Id, (Song, f64)>,
    s: &Song,
    (audio, dir): (&crate::app_lengths::Lengths, &std::path::Path),
) -> f64 {
    match known.get(&s.id) {
        Some((was, len)) if was == s => *len,
        _ => {
            let len = Timeline::new(&audio.measured(s, dir)).end;
            known.insert(s.id, (s.clone(), len));
            len
        }
    }
}

/// How an entry stands in the setlist.
#[derive(Clone, Copy, Default)]
pub(crate) struct RowState {
    pub on: bool,
    pub playing: bool,
    /// In SHOW: larger.
    pub large: bool,
}

/// An entry of the setlist: its number in a block, the title with the
/// length, and below what it is.
pub(crate) fn setlist_row(
    ui: &mut Ui,
    i: usize,
    s: &Song,
    (line, len): (&str, &str),
    st: RowState,
) -> egui::Response {
    let h = if st.large { 50.0 } else { 44.0 };
    let size = egui::vec2(ui.available_width(), h);
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
    let number = s.number_at(i);
    let label = format!("{number}  {}", title(s));
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, st.on, &label));
    if !ui.is_rect_visible(rect) {
        return r;
    }
    let body = rect.shrink2(egui::vec2(0.0, 1.0));
    let p = ui.painter_at(rect);
    let fill = match (st.on, r.hovered()) {
        (true, _) => look::tint(0.2),
        (false, true) => c::BG3,
        (false, false) => c::BG2,
    };
    p.rect_filled(body, radius::S, fill);
    let block = egui::Rect::from_min_size(body.min, egui::vec2(40.0, body.height()));
    let block_fill = match (st.on, st.playing) {
        (true, _) => theme::BRAND,
        (false, true) => c::dim(theme::OK),
        (false, false) => c::BG3,
    };
    p.rect_filled(block, radius::S, block_fill);
    let ink = match (st.on, st.playing) {
        (true, _) => theme::ON_BRAND,
        (false, true) => theme::OK,
        (false, false) => theme::TEXT,
    };
    if s.is_text() {
        let at = egui::Rect::from_center_size(block.center(), egui::Vec2::splat(15.0));
        paint(&p, at, Icon::Text, ink);
    } else if st.playing {
        let at = egui::Rect::from_center_size(block.center(), egui::Vec2::splat(15.0));
        paint(&p, at, Icon::Play, ink);
    } else {
        let size = match number.chars().count() {
            0..=3 => 15.0,
            _ => 12.0,
        };
        p.with_clip_rect(block.shrink(2.0)).text(
            block.center(),
            egui::Align2::CENTER_CENTER,
            &number,
            egui::FontId::proportional(size),
            ink,
        );
    }
    let left = block.right() + 9.0;
    let (y1, y2) = (body.top() + h * 0.31, body.top() + h * 0.7);
    let end = p
        .text(
            egui::pos2(body.right() - 8.0, y1),
            egui::Align2::RIGHT_CENTER,
            len,
            egui::FontId::proportional(ts::META),
            theme::MUTED,
        )
        .left();
    let one = |text: &str, size: f32, ink, right: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(
            text.to_string(),
            egui::FontId::proportional(size),
            ink,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width((right - left).max(10.0));
        ui.painter().layout_job(job)
    };
    let ink = match (st.playing, s.is_text()) {
        (true, _) => theme::OK,
        (false, true) => theme::TEXT,
        (false, false) => c::TEXT_STRONG,
    };
    let g = one(title(s), if st.large { 17.0 } else { 15.0 }, ink, end - 8.0);
    p.galley(egui::pos2(left, y1 - g.size().y / 2.0), g, ink);
    let sub = match st.playing {
        true => format!("playing  ·  {line}"),
        false => line.to_string(),
    };
    let ink = if st.on { theme::TEXT } else { theme::MUTED };
    let g = one(&sub, ts::META, ink, body.right() - 8.0);
    p.galley(egui::pos2(left, y2 - g.size().y / 2.0), g, ink);
    r
}

/// The show itself, above its setlist.
fn show_row(ui: &mut Ui, name: &str, on: bool) -> egui::Response {
    let size = egui::vec2(ui.available_width(), 40.0);
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, "Show settings"));
    let p = ui.painter_at(rect);
    let fill = match (on, r.hovered()) {
        (true, _) => look::tint(0.2),
        (false, true) => c::BG3,
        (false, false) => c::BG2,
    };
    p.rect_filled(rect, radius::S, fill);
    let block = egui::Rect::from_min_size(rect.min, egui::vec2(40.0, rect.height()));
    let (back, ink) = match on {
        true => (theme::BRAND, theme::ON_BRAND),
        false => (look::tint(0.22), theme::BRAND),
    };
    p.rect_filled(block, radius::S, back);
    paint(
        &p,
        egui::Rect::from_center_size(block.center(), egui::Vec2::splat(16.0)),
        Icon::Settings,
        ink,
    );
    let x = block.right() + 9.0;
    p.text(
        egui::pos2(x, rect.top() + 13.0),
        egui::Align2::LEFT_CENTER,
        "Show settings",
        egui::FontId::proportional(15.0),
        c::TEXT_STRONG,
    );
    p.text(
        egui::pos2(x, rect.top() + 29.0),
        egui::Align2::LEFT_CENTER,
        name,
        egui::FontId::proportional(ts::META),
        theme::MUTED,
    );
    r.on_hover_text(name)
}

impl App {
    pub(crate) fn setlist_edit(&mut self, ui: &mut Ui) {
        let dir = self.dir();
        let Some(doc) = &mut self.doc else { return };
        let before = doc.show.clone();
        let songs = &mut doc.show.songs;
        let mut edit = self.edit;
        if show_row(ui, &doc.show.name, edit.is_none()).clicked() {
            edit = None;
        }
        ui.add_space(sp::S);
        let mut add = None;
        ui.horizontal(|ui| {
            if ui.add(button(Icon::Plus, "Add song").small()).clicked() {
                add = Some(Song {
                    title: format!("Song {}", before.next_id()),
                    ..Song::default()
                });
            }
            if ui
                .add(button(Icon::Text, "Add text").small())
                .on_hover_text("Text for the conductor screen, e.g. for the host, between songs")
                .clicked()
            {
                add = Some(Song {
                    kind: mae_core::show::Kind::Text,
                    ..Song::default()
                });
            }
        });
        if let Some(mut s) = add {
            // After the chosen one.
            s.id = before.next_id();
            let at = songs.iter().position(|s| Some(s.id) == edit);
            let at = at.map_or(songs.len(), |i| i + 1);
            edit = Some(s.id);
            songs.insert(at, s);
        }
        let at = songs.iter().position(|s| Some(s.id) == edit);
        ui.horizontal(|ui| {
            ui.set_min_height(26.0);
            let on = |ok: bool, ui: &mut Ui, icon: Icon, t: &str| {
                let b = match icon {
                    Icon::Trash => look::remove(icon, t),
                    _ => icon_only(icon, t).quiet().small(),
                };
                ui.add_enabled(ok, b).clicked()
            };
            let Some(i) = at else {
                ui.label(meta(match songs.len() {
                    0 => "No songs yet".to_string(),
                    1 => "1 entry".to_string(),
                    n => format!("{n} entries"),
                }));
                return;
            };
            ui.label(meta(format!("{} of {}", i + 1, songs.len())));
            ui.add_space(sp::XS);
            if on(i > 0, ui, Icon::Up, "Up") {
                songs.swap(i, i - 1);
            }
            if on(i + 1 < songs.len(), ui, Icon::Down, "Down") {
                songs.swap(i, i + 1);
            }
            if on(true, ui, Icon::Duplicate, "Duplicate") {
                let mut s = songs[i].clone();
                s.id = before.next_id();
                s.title.push_str(" copy");
                s.number.clear();
                // Two songs at one place: the timecode could only mean one.
                s.tc_start = None;
                edit = Some(s.id);
                songs.insert(i + 1, s);
            }
            if on(true, ui, Icon::Trash, "Delete") {
                songs.remove(i);
                edit = songs.get(i).or(songs.last()).map(|s| s.id);
            }
        });
        let playing = self.status.playing.as_ref().map(|p| p.song);
        let rate = before.rate;
        let lengths = &mut self.lengths;
        lengths.retain(|id, _| songs.iter().any(|s| s.id == *id));
        ui.add_space(sp::XS);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (i, s) in songs.iter().enumerate() {
                let len = length_of(lengths, s, (&self.audio_lengths, &dir));
                let (line, len) = crate::app_timeline::setlist_line(s, len, rate);
                let st = RowState {
                    on: edit == Some(s.id),
                    playing: playing == Some(s.id),
                    large: false,
                };
                if setlist_row(ui, i, s, (&line, &len), st).clicked() {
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
        let mut view = id
            .and_then(|i| self.views.get(&i).copied())
            .unwrap_or_default();
        let mut listen: Option<Option<f64>> = None;
        let mut levels = self.preview_db;
        let mut levels_set = false;
        let detecting = self
            .tempo_job
            .as_ref()
            .filter(|j| Some(j.song) == id)
            .map(|j| j.progress());
        let Some(doc) = &mut self.doc else { return };
        // Not under the fingers of someone typing a number. No edit: it would
        // be done again after every Undo, and Undo would get no further.
        let idle =
            ui.ctx().memory(|m| m.focused().is_none()) && !ui.input(|i| i.pointer.any_down());
        if let Some(song) = doc.show.songs.iter_mut().find(|s| Some(s.id) == id && idle) {
            put_in_order(song);
        }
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
        // The tables are wider than a small window: it scrolls sideways too.
        let room = ui.available_width();
        let page = ScrollArea::new([room < TABLES, true]);
        page.auto_shrink(false).show(ui, |ui| {
            ui.set_max_width(room);
            match doc.show.songs.iter_mut().find(|s| Some(s.id) == id) {
                Some(song) if song.is_text() => crate::app_screen::text_entry(ui, song),
                Some(song) => {
                    let time = shown.get(song).clone();
                    let shared = twice
                        .iter()
                        .any(|n| n.eq_ignore_ascii_case(&song.number_at(place)));
                    song_head(ui, song, &time, place, shared);
                    ui.add_space(sp::S);
                    section_with(ui, "Timeline", |ui| {
                        crate::app_timeline::zoom_buttons(
                            ui,
                            &mut view,
                            song,
                            &time,
                            &waves,
                            now.or(cursor),
                        );
                    });
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            match listening.is_some() {
                                true => {
                                    if ui.add(button(Icon::Stop, "Stop").primary()).clicked() {
                                        listen = Some(None);
                                    }
                                }
                                false => {
                                    if ui
                                        .add(button(Icon::Play, "Listen").primary())
                                        .on_hover_text(
                                            "The song's audio with click and cues, \
                                             on outputs 1 and 2, from the marker (Space)",
                                        )
                                        .clicked()
                                    {
                                        listen = Some(Some(cursor.unwrap_or(0.0)));
                                    }
                                }
                            }
                            let at = cursor.map(|c| c - time.audio);
                            if ui
                                .add_enabled(
                                    at.is_some() && !song.stems.is_empty(),
                                    button(Icon::Flag, "Bar 1 here"),
                                )
                                .on_hover_text("Bar 1 on the beat nearest the marker")
                                .on_disabled_hover_text("Click the timeline where bar 1 is")
                                .clicked()
                            {
                                if let Some(at) = at {
                                    crate::app_tempo::bar_one_here(song, at);
                                }
                            }
                            ui.add_space(sp::S);
                            // Narrow windows: shorter sliders, nothing falls off the edge.
                            ui.spacing_mut().slider_width =
                                ((ui.available_width() - 250.0) / 2.0).clamp(50.0, 110.0);
                            for (t, db) in [("Click", &mut levels.0), ("Audio", &mut levels.1)] {
                                ui.label(RichText::new(t).color(theme::MUTED));
                                let r = ui.add(Slider::new(db, -40.0..=6.0).suffix(" dB"));
                                // Heard once it is let go: each change starts the
                                // song again from where it is.
                                levels_set |= r.drag_stopped() || (r.changed() && !r.dragged());
                            }
                        });
                        ui.add_space(sp::XS);
                        match crate::app_timeline::strip(
                            ui, song, &time, now, cursor, &waves, &mut view,
                        ) {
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
                        card(&mut c[1], "In the show", |ui| {
                            crate::app_sync::song_timecode(ui, song, rate, tc_edit);
                            song_notes(ui, song);
                        });
                    });
                    card(ui, "Tempo", |ui| {
                        tempo_table(ui, song, &mut self.taps);
                    });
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
        if let Some(i) = id {
            self.views.insert(i, view);
        }
        if let (Some(t), Some(i)) = (seek, id) {
            self.cursor.insert(i, t);
        }
        self.preview_db = levels;
        if levels_set && listening.is_some() && listen.is_none() {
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
        let open = look::dialog(
            ctx,
            Icon::Settings,
            "Listening in the editor",
            480.0,
            |ui| {
                ui.label(meta(
                    "These settings belong to this computer, not to the show.",
                ));
                ui.add_space(sp::S);
                self.audio_settings(ui);
            },
        );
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
        ui.horizontal(|ui| match &a.error {
            Some(e) => look::state(ui, theme::ERROR, &format!("No sound: {e}")),
            None if a.channels == 0 => look::state(ui, theme::MUTED, "No audio device yet"),
            None => look::state(
                ui,
                theme::OK,
                &format!("{} Hz, {} outputs", a.rate, a.channels),
            ),
        });
        ui.label(RichText::new("Song, click and cues on outputs 1 and 2").color(theme::MUTED));
        if s != before {
            self.send(ToEngine::Audio {
                settings: s.clone(),
            });
        }
        self.audio = Some(s);
    }
}

fn show_settings(ui: &mut Ui, show: &mut Show) {
    card(ui, "Show", |ui| {
        ui.set_max_width(ui.available_width().min(640.0));
        let l = ui.label(meta("Show name"));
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
        ui.horizontal_wrapped(|ui| {
            for s in ClickSound::ALL {
                look::choice(ui, &mut c.sound, s, Icon::Metronome, s.label());
            }
        });
        ui.add_space(sp::XS);
        for (db, text) in [
            (&mut c.accent_db, "First beat"),
            (&mut c.beat_db, "Other beats"),
            (&mut c.sub_db, "Between the beats"),
        ] {
            ui.add(Slider::new(db, -40.0..=0.0).suffix(" dB").text(text))
                .on_hover_text("Heard at the next start of a song");
        }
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
                "Any number, e.g. 12 or 3a: shown in the setlist and in the names of exported \
             files. Empty: its place in the setlist.",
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
                "No. {} is used twice: exported files of the two songs get the same number.",
                song.number_at(place)
            ),
        );
    }
    let mut facts = vec![crate::app_timeline::tempo_line(song)];
    facts.push(match song.bars {
        0 if song.stems.iter().any(|s| !s.mute) => "as long as its audio".into(),
        0 => "until stopped".into(),
        n => format!("{n} bars, {}", mmss(time.end)),
    });
    if song.count_in > 0 {
        let spoken = if song.spoken_count { ", spoken" } else { "" };
        facts.push(format!("count-in {} bar(s){spoken}", song.count_in));
    }
    facts.push(format!("{} cue(s)", song.cues.len()));
    facts.push(match song.tc_start {
        Some(_) => "on the timecode".into(),
        None => "not on the timecode".into(),
    });
    ui.label(RichText::new(facts.join("  ·  ")).color(theme::MUTED));
}

fn song_notes(ui: &mut Ui, song: &mut Song) {
    ui.add_space(sp::XS);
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

/// What the shapes on the timeline mean.
fn legend(ui: &mut Ui) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        for t in ["count-in", "tempo", "cue", "streamer", "announcement"] {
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
                "streamer" => {
                    p.add(egui::Shape::convex_polygon(
                        vec![r.left_bottom(), r.right_top(), r.right_bottom()],
                        c::TEXT_STRONG,
                        egui::Stroke::NONE,
                    ));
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

fn click_settings(ui: &mut Ui, song: &mut Song, time: &Timeline) {
    let audio = song.stems.iter().any(|s| !s.mute);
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
                            0 if audio => "as the audio".into(),
                            0 => "until stopped".into(),
                            n => n.to_string(),
                        })
                        .custom_parser(|s| match s.trim() {
                            "until stopped" | "as the audio" => Some(0.0),
                            s => s.parse().ok(),
                        }),
                )
                .on_hover_text(
                    "0: the song ends with its audio; without audio the click runs until it is \
                     stopped",
                );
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
    if song.cues.is_empty() {
        look::empty(
            ui,
            Icon::Flag,
            "No cues yet. A cue stands on a bar: its name shows on the conductor screen, a \
             streamer runs into it, an announcement speaks it.",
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
