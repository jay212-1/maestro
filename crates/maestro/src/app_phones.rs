//! The phones, and Sync Check.

use crate::app::App;
use crate::theme;
use egui::{Color32, ComboBox, DragValue, Grid, RichText, Ui};
use mae_audio::check::{self, Check, Summary};
use mae_core::ipc::{Device, Phone};
use std::sync::mpsc::{channel, Receiver};

#[derive(Default)]
pub struct SyncCheck {
    inputs: Vec<Device>,
    finding: Option<Receiver<Vec<Device>>>,
    device: String,
    /// Reference and microphone, counted from 0.
    ins: [usize; 2],
    check: Option<Check>,
    /// What was measured last.
    state: check::State,
}

impl SyncCheck {
    fn new(ctx: &egui::Context) -> SyncCheck {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        let made = std::thread::Builder::new().spawn(move || {
            let _ = tx.send(check::inputs());
            ctx.request_repaint();
        });
        SyncCheck {
            finding: made.is_ok().then_some(rx),
            ins: [0, 1],
            ..SyncCheck::default()
        }
    }
}

fn good(p: &Phone) -> bool {
    p.connections > 0 && p.audio == "running" && p.sync_ms.is_some()
}

impl App {
    /// Text and colour for the status bar.
    pub(crate) fn phones_line(&self) -> Option<(String, Color32)> {
        let p = &self.status.phones;
        if p.error.is_some() {
            return Some(("Phones: not running".into(), theme::ERROR));
        }
        let n = p.list.iter().filter(|p| good(p)).count();
        (!p.list.is_empty()).then(|| {
            let color = if n == p.list.len() {
                theme::OK
            } else {
                theme::WARN
            };
            (format!("Phones {n}/{}", p.list.len()), color)
        })
    }

    pub(crate) fn phones_window(&mut self, ctx: &egui::Context) {
        if !self.phones_open {
            return;
        }
        let mut open = true;
        let p = &self.status.phones;
        egui::Window::new("Phones")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(620.0)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .show(ctx, |ui| {
                if let Some(e) = &p.error {
                    ui.colored_label(theme::ERROR, format!("Phones cannot connect: {e}"));
                }
                ui.horizontal_top(|ui| {
                    let at = self.url.min(p.urls.len().saturating_sub(1));
                    if let Some(u) = p.urls.get(at) {
                        qr(ui, u);
                    }
                    ui.vertical(|ui| {
                        ui.label("Phones in the same network scan this, or open:");
                        for (i, u) in p.urls.iter().enumerate() {
                            if ui.selectable_label(i == at, u).clicked() {
                                self.url = i;
                            }
                        }
                        if p.urls.is_empty() {
                            ui.colored_label(theme::WARN, "This computer is in no network.");
                        }
                    });
                });
                ui.separator();
                if p.list.is_empty() {
                    ui.label(RichText::new("No phone yet").color(theme::MUTED));
                }
                Grid::new("phones")
                    .spacing([18.0, 6.0])
                    .striped(true)
                    .show(ui, |ui| {
                        if !p.list.is_empty() {
                            for h in ["Name", "State", "Time", "Headphones", "Missed clicks"] {
                                ui.label(RichText::new(h).small().color(theme::MUTED));
                            }
                            ui.end_row();
                        }
                        for x in &p.list {
                            ui.label(if x.name.is_empty() {
                                "No name"
                            } else {
                                &x.name
                            });
                            let (t, c) = match x.audio.as_str() {
                                _ if x.connections == 0 => ("gone", theme::ERROR),
                                "running" if x.sync_ms.is_none() => ("connecting", theme::WARN),
                                "running" => ("ready", theme::OK),
                                "hidden" => ("page not in front", theme::ERROR),
                                _ => ("no sound", theme::ERROR),
                            };
                            ui.colored_label(c, t);
                            let sync = x.sync_ms.filter(|_| x.connections > 0);
                            ui.label(sync.map_or("-".into(), |s| format!("±{s:.1} ms")));
                            ui.label(format!("{}, {:.0} ms", x.headphones, x.delay_ms));
                            ui.label(x.missed.to_string());
                            ui.end_row();
                        }
                    });
            });
        self.phones_open = open;
    }

    pub(crate) fn toggle_check(&mut self) {
        self.check = match self.check {
            Some(_) => None,
            None => Some(SyncCheck::new(&self.ctx)),
        };
    }

    pub(crate) fn check_window(&mut self, ctx: &egui::Context) {
        let Some(c) = &mut self.check else { return };
        if let Some(all) = c.finding.as_ref().and_then(|f| f.try_recv().ok()) {
            c.finding = None;
            c.device = all.first().map(|d| d.name.clone()).unwrap_or_default();
            c.inputs = all;
        }
        if let Some(k) = &c.check {
            c.state = k.state();
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let mut open = true;
        egui::Window::new("Sync Check")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(560.0)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .show(ctx, |ui| c.ui(ui));
        if !open {
            self.check = None;
        }
    }
}

impl SyncCheck {
    fn ui(&mut self, ui: &mut Ui) {
        ui.label(
            "Measures how late a headphone is. Connect the click output to one input, hold a \
             microphone to the headphone, and play a song at 90 BPM or less, with one click per \
             beat.",
        );
        ui.add_space(6.0);
        let running = self.check.is_some();
        ui.add_enabled_ui(!running, |ui| {
            ComboBox::from_label("Input device")
                .selected_text(match self.finding {
                    Some(_) => "Looking for inputs…",
                    None => &self.device,
                })
                .width(300.0)
                .show_ui(ui, |ui| {
                    for d in &self.inputs {
                        ui.selectable_value(&mut self.device, d.name.clone(), &d.name);
                    }
                });
            let most = self
                .inputs
                .iter()
                .find(|d| d.name == self.device)
                .map_or(1, |d| d.channels.max(1));
            ui.horizontal(|ui| {
                for (i, t) in ["Click on input", "Microphone on input"].iter().enumerate() {
                    ui.label(*t);
                    let mut n = self.ins[i].min(most - 1) + 1;
                    ui.add(DragValue::new(&mut n).range(1..=most).speed(0.05));
                    self.ins[i] = n - 1;
                    ui.add_space(12.0);
                }
            });
        });
        ui.horizontal(|ui| {
            if running {
                if ui.button("Stop").clicked() {
                    self.check = None;
                }
            } else if ui
                .add_enabled(!self.device.is_empty(), egui::Button::new("Start"))
                .clicked()
            {
                self.state = check::State::default();
                match Check::start(self.device.clone(), self.ins) {
                    Ok(k) => self.check = Some(k),
                    Err(e) => self.state.error = Some(e.to_string()),
                }
            }
            if running && !self.state.running {
                ui.spinner();
                ui.label("Opening the input. If this takes long, the system's audio hangs.");
            } else if running {
                for (l, t) in self.state.levels.iter().zip(["Click", "Microphone"]) {
                    ui.add_space(8.0);
                    ui.label(t);
                    let bar = egui::ProgressBar::new(l.sqrt()).desired_width(90.0);
                    ui.add(bar.fill(if *l > 0.95 { theme::ERROR } else { theme::OK }));
                }
            }
        });
        if let Some(e) = &self.state.error {
            ui.colored_label(theme::ERROR, e);
            self.check = None;
        }
        let s = check::summary(&self.state.hits);
        if s.heard + s.missed == 0 {
            return;
        }
        ui.separator();
        Grid::new("result").spacing([18.0, 4.0]).show(ui, |ui| {
            for (t, v) in lines(&s) {
                ui.label(RichText::new(t).color(theme::MUTED));
                ui.label(RichText::new(v).strong().size(16.0));
                ui.end_row();
            }
        });
        plot(ui, &self.state.hits, &s);
        if ui.button("Copy result").clicked() {
            let all: Vec<_> = lines(&s).iter().map(|(t, v)| format!("{t}: {v}")).collect();
            ui.ctx().copy_text(all.join("\n"));
        }
    }
}

fn lines(s: &Summary) -> [(&'static str, String); 4] {
    [
        ("Headphone is late by", format!("{:.1} ms", s.median)),
        ("95 % are within", format!("±{:.1} ms", s.spread)),
        ("Drift", format!("{:+.2} ms per minute", s.drift_per_min)),
        (
            "Clicks",
            format!("{} heard, {} not heard", s.heard, s.missed),
        ),
    ]
}

/// Every click: how far from the median, over time.
fn plot(ui: &mut Ui, hits: &[check::Hit], s: &Summary) {
    const RANGE: f64 = 40.0;
    let size = egui::vec2(ui.available_width(), 140.0);
    let (r, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, 4.0, theme::BG);
    let y = |ms: f64| r.center().y - (ms / RANGE) as f32 * r.height() / 2.0;
    for ms in [-20.0, 0.0, 20.0] {
        p.hline(r.x_range(), y(ms), (1.0, theme::LINE));
        let at = egui::pos2(r.left() + 4.0, y(ms));
        let font = egui::FontId::proportional(10.0);
        let text = format!("{ms:+} ms");
        p.text(at, egui::Align2::LEFT_BOTTOM, text, font, theme::MUTED);
    }
    let end = hits.last().map_or(1.0, |h| h.secs).max(1.0);
    for h in hits {
        let x = r.left() + (h.secs / end) as f32 * r.width();
        match h.ms {
            Some(ms) => {
                let y = y((ms - s.median).clamp(-RANGE, RANGE));
                p.circle_filled(egui::pos2(x, y), 2.0, theme::ACCENT);
            }
            None => {
                p.vline(x, r.bottom() - 6.0..=r.bottom(), (1.0, theme::ERROR));
            }
        }
    }
}

/// Dark on white, whatever the theme: phones read that best.
fn qr(ui: &mut Ui, text: &str) {
    let Ok(q) = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium) else {
        return;
    };
    const DOT: f32 = 5.0;
    const EDGE: i32 = 3;
    let n = q.size() + 2 * EDGE;
    let (r, _) = ui.allocate_exact_size(egui::Vec2::splat(n as f32 * DOT), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 4.0, Color32::WHITE);
    for y in 0..q.size() {
        for x in 0..q.size() {
            if q.get_module(x, y) {
                let at = r.min + egui::vec2((x + EDGE) as f32, (y + EDGE) as f32) * DOT;
                let dot = egui::Rect::from_min_size(at, egui::Vec2::splat(DOT));
                p.rect_filled(dot, 0.0, Color32::BLACK);
            }
        }
    }
}
