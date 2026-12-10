//! The setup a new show runs through before EDIT opens: audio, conductor
//! screen, timecode. The same steps as the windows (Audio outputs, Screen,
//! Timecode) – they belong to this computer, not to the show.

use crate::app::App;
use crate::theme;
use egui::{
    pos2, Align, Color32, CornerRadius, Frame, Layout, Margin, Rect, RichText, Stroke, Vec2,
};
use mae_core::ipc::TcSource;

/// The steps of the setup, in order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    Audio,
    Screen,
    Timecode,
    Ready,
}

const STEPS: [(Step, &str); 4] = [
    (Step::Audio, "Audio"),
    (Step::Screen, "Screen"),
    (Step::Timecode, "Timecode"),
    (Step::Ready, "Ready"),
];

impl Step {
    fn index(self) -> usize {
        STEPS.iter().position(|(s, _)| *s == self).unwrap_or(0)
    }
    fn next(self) -> Option<Step> {
        STEPS.get(self.index() + 1).map(|(s, _)| *s)
    }
    fn back(self) -> Option<Step> {
        self.index().checked_sub(1).map(|i| STEPS[i].0)
    }
}

impl App {
    /// Run the open show through the setup.
    pub fn start_setup(&mut self) {
        self.setup_step(Step::Audio);
    }

    fn setup_step(&mut self, step: Step) {
        // The settings as the engine has them, once: the steps change them.
        if self.audio.is_none() {
            self.audio = Some(self.status.settings.clone());
        }
        if step == Step::Timecode && self.sync.is_none() {
            self.sync = Some(self.sync_state());
        }
        self.setup = Some(step);
    }

    /// To EDIT; everything set so far is kept.
    pub fn finish_setup(&mut self) {
        self.setup = None;
        self.audio = None;
        self.sync = None;
    }

    pub(crate) fn setup_page(&mut self, ui: &mut egui::Ui, step: Step) {
        let rect = self.setup_backdrop(ui);
        let size = Vec2::new(
            (rect.width() - 80.0).clamp(560.0, 860.0),
            (rect.height() - 60.0).clamp(420.0, 680.0),
        );
        let card = Rect::from_center_size(rect.center(), size);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(card)
                .layout(Layout::top_down(Align::Min)),
        );
        let ui = &mut child;
        Frame::new()
            .fill(Color32::from_rgba_premultiplied(18, 20, 25, 246))
            .stroke(Stroke::new(1.0, theme::LINE))
            .corner_radius(CornerRadius::same(16))
            .inner_margin(Margin::symmetric(32, 26))
            .show(ui, |ui| {
                ui.set_min_size(card.size() - Vec2::new(64.0, 52.0));
                let name = self
                    .doc
                    .as_ref()
                    .map(|d| d.show.name.clone())
                    .unwrap_or_default();
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("SETUP")
                            .size(11.5)
                            .strong()
                            .color(theme::BRAND),
                    );
                    ui.label(RichText::new(&name).size(11.5).strong().color(theme::MUTED));
                });
                ui.add_space(10.0);
                steps_bar(ui, step);
                ui.add_space(18.0);
                let (title, about) = match step {
                    Step::Audio => (
                        "Where do click and announcements go?",
                        "Choose the audio interface and its outputs: the click usually to the \
                         in-ear mix, the announcements too or to another output. These settings \
                         belong to this computer and are used for every show.",
                    ),
                    Step::Screen => (
                        "Is there a conductor screen?",
                        "Choose the monitor that shows bars, cues and the next song to the band, \
                         and/or send it over the network with NDI. Leave it Off when there is \
                         no screen.",
                    ),
                    Step::Timecode => (
                        "Does the show follow timecode?",
                        "Songs can start on timecode from Show Master or the desk: MTC over the \
                         network or LTC on an audio input. Leave it Off to start the songs with \
                         GO. Here Show Master can also start songs by remote control.",
                    ),
                    Step::Ready => (
                        "Ready",
                        "This is how Maestro is set up on this computer. Everything can be \
                         changed later with the buttons Audio outputs, Screen and Timecode.",
                    ),
                };
                ui.label(RichText::new(title).size(24.0).strong().color(theme::TEXT));
                ui.add_space(4.0);
                ui.label(RichText::new(about).color(theme::MUTED));
                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);
                let footer = 56.0;
                egui::ScrollArea::vertical()
                    .max_height((ui.available_height() - footer).max(80.0))
                    .auto_shrink([false, false])
                    .show(ui, |ui| match step {
                        Step::Audio => self.audio_settings(ui),
                        Step::Screen => self.screen_and_ndi(ui),
                        Step::Timecode => self.sync_settings(ui),
                        Step::Ready => self.setup_summary(ui),
                    });
                ui.add_space(10.0);
                self.setup_footer(ui, step);
            });
    }

    fn setup_summary(&mut self, ui: &mut egui::Ui) {
        let Some(doc) = &self.doc else { return };
        let outs = |o: &[u16]| match o {
            [] => "none – not audible".to_string(),
            o => o
                .iter()
                .map(|c| (c + 1).to_string())
                .collect::<Vec<_>>()
                .join(", "),
        };
        let a = self.audio.as_ref().unwrap_or(&self.status.settings);
        let device = match (&a.device, self.silent()) {
            (_, Some(e)) => format!("No sound: {e}"),
            (Some(d), None) => d.clone(),
            (None, None) => format!("System default ({})", self.status.audio.device),
        };
        let screen = match &self.settings.screen.display {
            None => "Off".to_string(),
            Some(n) => match self.displays.iter().find(|d| d.name == *n) {
                Some(d) => d.label(),
                None => format!("{n} (not connected)"),
            },
        };
        let ndi = self.ndi_line().map_or("Off".to_string(), |(t, _)| {
            t.trim_start_matches("NDI: ").to_string()
        });
        let s = self.sync.as_ref().map_or(&self.status.sync, |w| &w.s);
        let tc = match s.source {
            TcSource::Off => "Off – songs start with GO".to_string(),
            TcSource::Mtc => format!("MTC over the network, session \"{}\"", s.rtp_name),
            TcSource::Ltc => format!(
                "LTC on {} input {}",
                s.ltc_device.as_deref().unwrap_or("the default audio"),
                s.ltc_channel + 1
            ),
        };
        let remote = if s.remote { "On (HTTP and OSC)" } else { "Off" };
        let songs = doc.show.songs.len();
        let setlist = match songs {
            0 => "Empty – add songs in EDIT".to_string(),
            1 => "1 entry".to_string(),
            n => format!("{n} entries"),
        };
        let file = doc.path.display().to_string();
        egui::Grid::new("setup_summary")
            .num_columns(2)
            .spacing([22.0, 10.0])
            .show(ui, |ui| {
                for (k, v) in [
                    ("Show file", file),
                    ("Setlist", setlist),
                    ("Audio interface", device),
                    ("Click on outputs", outs(&a.click_out)),
                    ("Announcements on", outs(&a.say_out)),
                    ("Conductor screen", screen),
                    ("NDI", ndi),
                    ("Timecode", tc),
                    ("Remote control", remote.to_string()),
                ] {
                    ui.label(RichText::new(k).color(theme::MUTED));
                    ui.label(RichText::new(v).strong());
                    ui.end_row();
                }
            });
    }

    fn setup_footer(&mut self, ui: &mut egui::Ui, step: Step) {
        let big = |text: &str, primary: bool| {
            let b = egui::Button::new(RichText::new(text.to_string()).size(15.0).strong().color(
                if primary {
                    theme::ON_BRAND
                } else {
                    theme::TEXT
                },
            ))
            .corner_radius(8)
            .min_size(Vec2::new(130.0, 38.0));
            if primary {
                b.fill(theme::BRAND)
            } else {
                b
            }
        };
        let w = ui.available_width();
        ui.allocate_ui_with_layout(
            Vec2::new(w, 38.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                if step != Step::Ready
                    && ui
                        .add(
                            egui::Button::new(RichText::new("Skip setup").color(theme::MUTED))
                                .frame(false),
                        )
                        .on_hover_text("Go to the show now; set it up later with the buttons above the setlist")
                        .clicked()
                {
                    self.finish_setup();
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    match step.next() {
                        Some(n) => {
                            if ui.add(big("Next", true)).clicked() {
                                self.setup_step(n);
                            }
                        }
                        None => {
                            if ui.add(big("Go to the show", true)).clicked() {
                                self.finish_setup();
                            }
                        }
                    }
                    if let Some(b) = step.back() {
                        if ui.add(big("Back", false)).clicked() {
                            self.setup_step(b);
                        }
                    }
                });
            },
        );
    }
}

fn steps_bar(ui: &mut egui::Ui, now: Step) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 34.0), egui::Sense::hover());
    let p = ui.painter();
    let n = STEPS.len();
    let seg = w / n as f32;
    let y = rect.top() + 12.0;
    for (i, (s, label)) in STEPS.iter().enumerate() {
        let x = rect.left() + seg * i as f32 + 12.0;
        let c = pos2(x, y);
        let done = i < now.index();
        let here = *s == now;
        if done {
            p.circle_filled(c, 11.0, theme::BRAND.gamma_multiply(0.85));
            let s = Stroke::new(2.0, theme::ON_BRAND);
            p.line_segment([c + Vec2::new(-5.0, 0.0), c + Vec2::new(-1.5, 4.0)], s);
            p.line_segment([c + Vec2::new(-1.5, 4.0), c + Vec2::new(5.0, -4.0)], s);
        } else if here {
            p.circle_filled(c, 11.0, theme::BRAND);
            p.text(
                c,
                egui::Align2::CENTER_CENTER,
                (i + 1).to_string(),
                egui::FontId::proportional(13.0),
                theme::ON_BRAND,
            );
        } else {
            p.circle_stroke(c, 10.0, Stroke::new(1.5, theme::LINE));
            p.text(
                c,
                egui::Align2::CENTER_CENTER,
                (i + 1).to_string(),
                egui::FontId::proportional(13.0),
                theme::MUTED,
            );
        }
        let text = p.text(
            pos2(x + 18.0, y),
            egui::Align2::LEFT_CENTER,
            *label,
            egui::FontId::proportional(14.0),
            if here || done {
                theme::TEXT
            } else {
                theme::MUTED
            },
        );
        // The line to the next step, from after the label.
        if i + 1 < n {
            let (a, b) = (text.right() + 12.0, x + seg - 16.0);
            if b > a {
                let color = if done {
                    theme::BRAND.gamma_multiply(0.7)
                } else {
                    theme::LINE
                };
                p.line_segment([pos2(a, y), pos2(b, y)], Stroke::new(2.0, color));
            }
        }
    }
}
