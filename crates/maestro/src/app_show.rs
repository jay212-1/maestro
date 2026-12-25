//! SHOW: where the music is on the timecode, large. Maestro plays nothing
//! here: Show Master plays the click with the tracks, the timecode tells
//! Maestro where the show is, and the conductor screens follow.

use crate::app::{App, Mode};
use crate::app_edit::mmss;
use crate::app_edit::{setlist_row, RowState};
use crate::look;
use crate::theme;
use crate::ui_buttons::{button, paint, Icon};
use crate::ui_kit::{c, sp};
use egui::{Align, Color32, Layout, RichText, ScrollArea, Ui};
use mae_core::ipc::{TcSource, ToEngine};
use mae_core::show::Song;

fn title(s: Option<&Song>) -> String {
    match s {
        Some(s) if s.title.is_empty() && s.is_text() => s
            .text
            .lines()
            .next()
            .filter(|l| !l.trim().is_empty())
            .unwrap_or("Text")
            .into(),
        Some(s) if s.title.is_empty() => "Untitled song".into(),
        Some(s) => s.title.clone(),
        None => String::new(),
    }
}

/// A large symbol over the words of a waiting page.
fn sign(ui: &mut Ui, icon: Icon, size: f32, color: Color32) {
    let (r, _) = ui.allocate_exact_size(egui::Vec2::splat(size), egui::Sense::hover());
    paint(ui.painter(), r, icon, color);
}

impl App {
    fn song(&self, id: Option<u64>) -> Option<&Song> {
        self.doc.as_ref()?.show.song(id?)
    }

    /// Listen to the song being edited, or stop listening.
    fn listen_key(&mut self) {
        if self.preview_seen.is_some() {
            self.send(ToEngine::PreviewStop);
            return;
        }
        let Some(song) = self
            .edit
            .filter(|id| self.song(Some(*id)).is_some_and(|s| !s.is_text()))
        else {
            return;
        };
        let from = self.cursor.get(&song).copied().unwrap_or(0.0);
        let (click_db, audio_db) = self.preview_db;
        self.send(ToEngine::Preview {
            song,
            from,
            click_db,
            audio_db,
        });
    }

    /// Space (listen, in EDIT) and the arrows (the entry on the screens, in SHOW).
    pub(crate) fn keys(&mut self, ctx: &egui::Context) {
        use egui::Key;
        if self.mode == Mode::Show {
            // No button may catch the keys.
            ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
        } else if ctx.memory(|m| m.focused().is_some()) {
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
                Key::Space if self.mode == Mode::Edit => self.listen_key(),
                Key::Escape if self.mode == Mode::Edit && self.preview_seen.is_some() => {
                    self.send(ToEngine::PreviewStop);
                }
                Key::ArrowLeft | Key::ArrowUp if self.mode == Mode::Show => {
                    self.send(ToEngine::Previous);
                }
                Key::ArrowRight | Key::ArrowDown if self.mode == Mode::Show => {
                    self.send(ToEngine::Next);
                }
                _ => {}
            }
        }
    }

    pub(crate) fn setlist_show(&mut self, ui: &mut Ui) {
        let playing = self.status.playing.as_ref().map(|p| p.song);
        let selected = self.status.selected;
        let mut pick = None;
        let Some(doc) = &self.doc else { return };
        let rate = doc.show.rate;
        let dir = self.dir();
        let lengths = &mut self.lengths;
        look::section(ui, "Setlist");
        if doc.show.songs.is_empty() {
            look::empty(ui, Icon::List, "Empty. Songs are added in EDIT.");
        }
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (i, s) in doc.show.songs.iter().enumerate() {
                let len = crate::app_edit::length_of(lengths, s, (&self.audio_lengths, &dir));
                let (line, len) = crate::app_timeline::setlist_line(s, len, rate);
                let st = RowState {
                    on: selected == Some(s.id),
                    playing: playing == Some(s.id),
                    large: true,
                };
                let r = setlist_row(ui, i, s, (&line, &len), st);
                if r.clicked() {
                    pick = Some(s.id);
                }
                if st.on && self.seen_selected != selected {
                    r.scroll_to_me(Some(Align::Center));
                }
            }
        });
        self.seen_selected = selected;
        if let Some(song) = pick {
            self.send(ToEngine::Select { song });
        }
    }

    /// What the timecode says, in a line.
    fn tc_text(&self) -> (String, Color32) {
        let t = &self.status.tc;
        if self.status.sync.source == TcSource::Off {
            return ("Timecode off: the screens wait".into(), theme::WARN);
        }
        let color = match t.state.as_str() {
            "locked" => theme::OK,
            "freewheel" | "locking" | "stopped" => theme::WARN,
            _ if t.error.is_some() => theme::ERROR,
            _ => theme::MUTED,
        };
        let tc = match t.timecode.is_empty() {
            true => "--:--:--:--".to_string(),
            false => t.timecode.clone(),
        };
        (format!("TC {tc}   {}", t.state), color)
    }

    pub(crate) fn transport(&mut self, ui: &mut Ui) {
        let big = self.mode == Mode::Show;
        let ready = self.doc.as_ref().is_some_and(|d| !d.show.songs.is_empty()) && self.connected();
        ui.horizontal(|ui| {
            if big {
                let full = ui.available_width();
                for (icon, t, step) in [
                    (Icon::Previous, "Previous", ToEngine::Previous),
                    (Icon::Next, "Next", ToEngine::Next),
                ] {
                    let b = button(icon, t).large().height(56.0).min_width(full * 0.13);
                    let hit = ui
                        .add_enabled(ready, b)
                        .on_hover_text("The entry the screens show while no song runs (texts)")
                        .clicked();
                    if hit {
                        self.send(step);
                    }
                }
                ui.add_space(16.0);
            }
            let (text, color) = self.tc_text();
            if big {
                let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                crate::ui_kit::status_mark(ui.painter(), r, look::status_of(color));
                ui.add_space(sp::XS);
                ui.label(
                    RichText::new(text)
                        .size(22.0)
                        .strong()
                        .color(color)
                        .monospace(),
                );
            } else {
                // EDIT: a status mark, the words as text, only the timecode digits monospace.
                let s = look::status_of(color);
                let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                crate::ui_kit::status_mark(ui.painter(), r, s);
                match text.strip_prefix("TC ") {
                    Some(rest) => {
                        let (tc, state) = rest.split_once("   ").unwrap_or((rest, ""));
                        ui.label(RichText::new(tc).monospace().color(color));
                        ui.label(RichText::new(state).color(color));
                    }
                    None => {
                        ui.label(RichText::new(text).color(color));
                    }
                }
            }
            let playing = match &self.status.playing {
                Some(p) if p.beat == 0 => format!("{}  …", p.title),
                Some(p) => format!(
                    "{}   bar {}  beat {}   {:.1} BPM   {}",
                    p.title,
                    p.bar,
                    p.beat,
                    p.bpm,
                    mmss(p.secs)
                ),
                None if !big => "Space: listen to the song   ·   Esc: stop".into(),
                None => String::new(),
            };
            ui.add_space(16.0);
            ui.add(
                egui::Label::new(
                    RichText::new(playing)
                        .size(if big { 22.0 } else { 14.0 })
                        .color(theme::MUTED),
                )
                .truncate(),
            );
        });
    }

    pub(crate) fn show_page(&mut self, ui: &mut Ui) {
        let unit = (ui.available_height() / 100.0).clamp(3.0, 12.0);
        let big = |t: String, size: f32, c: Color32| {
            egui::Label::new(RichText::new(t).size(size * unit).strong().color(c)).truncate()
        };
        let next = self.song(self.status.selected);
        if let (None, Some(s)) = (&self.status.playing, next.filter(|s| s.is_text())) {
            ui.add_space(12.0 * unit);
            ui.vertical_centered(|ui| {
                sign(ui, Icon::Screen, 7.0 * unit, theme::BRAND);
                ui.add(big("ON THE SCREEN".into(), 4.0, theme::MUTED));
                ui.add_space(2.0 * unit);
                let t = if s.text.trim().is_empty() {
                    "(no text)"
                } else {
                    s.text.trim()
                };
                ui.label(
                    RichText::new(t)
                        .size(7.0 * unit)
                        .strong()
                        .color(theme::TEXT),
                );
                ui.add_space(3.0 * unit);
                ui.label(
                    RichText::new("Next moves on to the next entry")
                        .size(16.0)
                        .color(theme::MUTED),
                );
            });
            return;
        }
        let Some(p) = &self.status.playing else {
            ui.add_space(18.0 * unit);
            ui.vertical_centered(|ui| {
                let wait = match self.status.sync.source {
                    TcSource::Off => "TIMECODE IS OFF",
                    _ => "WAITING FOR TIMECODE",
                };
                let off = self.status.sync.source == TcSource::Off;
                let ink = if off { theme::WARN } else { theme::MUTED };
                sign(ui, Icon::Clock, 7.0 * unit, ink);
                ui.add(big(wait.into(), 4.0, ink));
                // Where the timecode stands, else what was picked.
                let next = self.song(self.status.tc.song).or(next);
                ui.add(big(title(next), 12.0, theme::TEXT));
                if let Some(s) = next {
                    let t = s.tempo.first().copied().unwrap_or_default();
                    let line = format!("{} BPM   {}/{}", t.bpm, t.beats, t.unit);
                    ui.add(big(line, 4.5, theme::MUTED));
                    ui.add_space(2.0 * unit);
                    ui.label(RichText::new(&s.notes).size(16.0));
                }
            });
            return;
        };
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let open = self.song(Some(p.song)).is_some_and(|s| s.bars == 0)
                    && p.length >= mae_core::tempo::OPEN_END;
                let time = match open {
                    true => mmss(p.secs),
                    false => format!("-{}", mmss((p.length - p.secs).ceil())),
                };
                ui.add(big(time, 6.0, theme::MUTED));
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(big(p.title.clone(), 7.0, theme::OK));
                });
            });
        });
        ui.vertical_centered(|ui| {
            let count = p.bar < 1;
            let ink = if count { theme::WARN } else { theme::TEXT };
            let where_ = match (p.beat, count) {
                (0, _) => "…".into(),
                (b, true) => format!("{b}"),
                (b, false) => format!("{} | {b}", p.bar),
            };
            ui.add(big(where_, 26.0, ink));
            let n = p.beats_in_bar.max(1);
            // The bar as blocks, the first one taller: read from afar.
            let step = (11.0 * unit).min(ui.available_width() / n as f32);
            let (r, _) = ui.allocate_exact_size(
                egui::vec2(step * n as f32, 6.0 * unit),
                egui::Sense::hover(),
            );
            for b in 1..=n {
                let x = r.left() + step * (b as f32 - 1.0);
                let color = match b == p.beat {
                    true if b == 1 => theme::BRAND,
                    true => c::TEXT_STRONG,
                    false => c::BG3,
                };
                let top = if b == 1 {
                    r.top()
                } else {
                    r.top() + 1.6 * unit
                };
                ui.painter().rect_filled(
                    egui::Rect::from_min_max(
                        egui::pos2(x + step * 0.05, top),
                        egui::pos2(x + step * 0.95, r.bottom()),
                    ),
                    crate::ui_kit::r::S,
                    color,
                );
            }
            let what = if count { "Count-in   " } else { "" };
            ui.add(big(format!("{what}{:.1} BPM", p.bpm), 4.0, theme::MUTED));
            ui.add_space(2.0 * unit);
            ui.add(big(p.cue.clone(), 9.0, theme::BRAND));
            if !p.next_cue.is_empty() {
                let t = format!("{} in {:.0} s", p.next_cue, p.next_in.max(0.0).ceil());
                ui.add(big(t, 6.0, theme::WARN));
            }
        });
        if next.is_some_and(|s| s.id != p.song) {
            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                let t = format!("Next: {}", title(next));
                ui.label(RichText::new(t).size(18.0).color(theme::TEXT));
            });
        }
    }
}
