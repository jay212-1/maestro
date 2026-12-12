//! SHOW: where the music is, large, and the buttons to run it.

use crate::app::{App, Mode};
use crate::app_edit::mmss;
use crate::theme;
use egui::{Align, Color32, Layout, RichText, ScrollArea, Ui};
use mae_core::ipc::ToEngine;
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

impl App {
    fn song(&self, id: Option<u64>) -> Option<&Song> {
        self.doc.as_ref()?.show.song(id?)
    }

    pub(crate) fn go(&mut self) {
        if self.mode == Mode::Edit {
            if let Some(song) = self.edit {
                self.send(ToEngine::Select { song });
            }
        }
        self.send(ToEngine::Go);
    }

    /// Space, Esc and the arrows.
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
                Key::Space => self.go(),
                Key::Escape => self.send(ToEngine::Stop),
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
        ui.label(RichText::new("SETLIST").small().color(theme::MUTED));
        let playing = self.status.playing.as_ref().map(|p| p.song);
        let selected = self.status.selected;
        let mut pick = None;
        let Some(doc) = &self.doc else { return };
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for (i, s) in doc.show.songs.iter().enumerate() {
                let on = selected == Some(s.id);
                let mut t =
                    RichText::new(format!("{}  {}", s.number_at(i), title(Some(s)))).size(16.0);
                if s.is_text() {
                    t = t.italics().color(theme::MUTED);
                }
                if playing == Some(s.id) {
                    t = t.color(theme::OK).strong();
                }
                let b = egui::Button::selectable(on, t).truncate();
                let size = egui::vec2(ui.available_width(), 34.0);
                let left = Layout::left_to_right(Align::Center).with_main_justify(true);
                let left = left.with_main_align(Align::Min);
                let r = ui.allocate_ui_with_layout(size, left, |ui| ui.add(b)).inner;
                if r.clicked() {
                    pick = Some(s.id);
                }
                if on && self.seen_selected != selected {
                    r.scroll_to_me(Some(Align::Center));
                }
            }
        });
        self.seen_selected = selected;
        if let Some(song) = pick {
            self.send(ToEngine::Select { song });
        }
    }

    pub(crate) fn transport(&mut self, ui: &mut Ui) {
        let big = self.mode == Mode::Show;
        let h = if big { 76.0 } else { 34.0 };
        let size = if big { 26.0 } else { 15.0 };
        let songs = self.doc.as_ref().is_some_and(|d| !d.show.songs.is_empty());
        let ready = songs && self.connected();
        let playing = self.status.playing.is_some();
        ui.horizontal(|ui| {
            let w = |part: f32| if big { part } else { 90.0 };
            let held = self.status.tc.held;
            let panic = held || self.status.sync.source != mae_core::ipc::TcSource::Off;
            let gaps = if panic { 4.0 } else { 3.0 };
            let full = ui.available_width() - gaps * ui.spacing().item_spacing.x;
            // Without PANIC, STOP and GO share its room.
            let spare = if panic { 0.0 } else { 0.07 };
            let button =
                |ui: &mut Ui, on: bool, width: f32, t: &str, ink: Color32, fill: Color32| {
                    let b = egui::Button::new(RichText::new(t).size(size).strong().color(ink))
                        .fill(fill);
                    ui.add_enabled_ui(on, |ui| ui.add_sized([width, h], b).clicked())
                        .inner
                };
            if big {
                let c = theme::CARD;
                if button(ui, ready, full * 0.13, "Previous", theme::TEXT, c) {
                    self.send(ToEngine::Previous);
                }
                if button(ui, ready, full * 0.13, "Next", theme::TEXT, c) {
                    self.send(ToEngine::Next);
                }
            }
            // PANIC: silence, and the timecode is ignored until RESUME.
            let (t, ink, fill) = match held {
                true => ("RESUME", theme::ON_BRAND, theme::WARN),
                false => ("PANIC", Color32::WHITE, Color32::from_rgb(127, 29, 29)),
            };
            if panic && button(ui, self.connected(), w(full * 0.14), t, ink, fill) {
                self.send(if held {
                    ToEngine::Resume
                } else {
                    ToEngine::Panic
                });
            }
            // Stop is never locked.
            let fill = if playing { theme::ERROR } else { theme::CARD };
            if button(
                ui,
                true,
                w(full * (0.22 + spare)),
                "STOP",
                Color32::WHITE,
                fill,
            ) {
                self.send(ToEngine::Stop);
            }
            let dark = Color32::from_rgb(3, 30, 13);
            let hit = button(ui, ready, w(full * (0.38 + spare)), "GO", dark, theme::OK);
            if hit {
                self.go();
            }
            if !big {
                let text = match &self.status.playing {
                    Some(p) if p.beat == 0 => format!("{}  …", p.title),
                    Some(p) => format!(
                        "{}   bar {}  beat {}   {:.1} BPM   {}",
                        p.title,
                        p.bar,
                        p.beat,
                        p.bpm,
                        mmss(p.secs)
                    ),
                    None => "Space: GO   Esc: STOP".into(),
                };
                ui.label(RichText::new(text).color(theme::MUTED));
            }
        });
    }

    pub(crate) fn show_page(&mut self, ui: &mut Ui) {
        if let Some(why) = self.silent() {
            egui::Frame::NONE
                .fill(theme::ERROR)
                .corner_radius(6)
                .inner_margin(10)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(format!("NO SOUND: {why}"))
                            .size(18.0)
                            .strong()
                            .color(Color32::WHITE),
                    );
                });
            ui.add_space(6.0);
        }
        let unit = (ui.available_height() / 100.0).clamp(3.0, 12.0);
        let big = |t: String, size: f32, c: Color32| {
            egui::Label::new(RichText::new(t).size(size * unit).strong().color(c)).truncate()
        };
        let next = self.song(self.status.selected);
        if let (None, Some(s)) = (&self.status.playing, next.filter(|s| s.is_text())) {
            ui.add_space(12.0 * unit);
            ui.vertical_centered(|ui| {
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
                    RichText::new("GO moves on to the next entry")
                        .size(16.0)
                        .color(theme::MUTED),
                );
            });
            return;
        }
        let Some(p) = &self.status.playing else {
            ui.add_space(18.0 * unit);
            ui.vertical_centered(|ui| {
                ui.add(big("READY".into(), 4.0, theme::MUTED));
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
                let open = self.song(Some(p.song)).is_some_and(|s| s.bars == 0);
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
            let step = (6.0 * unit).min(ui.available_width() / n as f32);
            let (r, _) = ui.allocate_exact_size(
                egui::vec2(step * n as f32, 5.0 * unit),
                egui::Sense::hover(),
            );
            for b in 1..=n {
                let x = r.left() + step * (b as f32 - 0.5);
                let c = match b == p.beat {
                    true if b == 1 => theme::BRAND,
                    true => theme::TEXT,
                    false => theme::LINE,
                };
                ui.painter()
                    .circle_filled(egui::pos2(x, r.center().y), step * 0.32, c);
            }
            let what = if count { "Count-in   " } else { "" };
            ui.add(big(format!("{what}{:.1} BPM", p.bpm), 4.0, theme::MUTED));
            ui.add_space(2.0 * unit);
            ui.add(big(p.cue.clone(), 9.0, theme::ACCENT));
            if !p.next_cue.is_empty() {
                let t = format!("{} in {:.0} s", p.next_cue, p.next_in.max(0.0).ceil());
                ui.add(big(t, 6.0, theme::WARN));
            }
        });
        if next.is_some_and(|s| s.id != p.song) {
            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                let t = format!("GO starts: {}", title(next));
                ui.label(RichText::new(t).size(16.0).color(theme::WARN));
            });
        }
    }
}
