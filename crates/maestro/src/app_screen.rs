//! The conductor screen on a monitor of its own (as Lantern shows its
//! output), its settings, and the layout editor with a preview.
//!
//! The window follows the engine's clock: every status says where the song
//! was when it was sent; the earliest start that this implies is the true
//! one (a status can only arrive late, never early).

use crate::app::App;
use crate::look;
use crate::theme;
use crate::ui_buttons::Icon;
use crate::ui_kit::{meta, sp};
use egui::{ComboBox, DragValue, RichText, Ui};
use mae_core::ipc::{ToEngine, NDI_MAX, NDI_MIN, NDI_RATES, NDI_SIZES};
use mae_core::show::{Screen, Show, Song};
use mae_core::tempo::Timeline;
use std::time::{Duration, Instant};

pub const TITLE: &str = "Maestro Conductor";

/// A monitor, as winit reports it (points, relative to the main display).
#[derive(Clone, Debug, PartialEq)]
pub struct Disp {
    pub name: String,
    pub pos: [f32; 2],
    pub size: [f32; 2],
    pub px: [u32; 2],
    /// The main window is on it.
    pub here: bool,
    pub hz: Option<u32>,
}

impl Disp {
    pub fn label(&self) -> String {
        let hz = self.hz.map_or(String::new(), |h| format!(", {h} Hz"));
        let here = if self.here { ", this window" } else { "" };
        format!("{} ({}×{}{hz}{here})", self.name, self.px[0], self.px[1])
    }
}

/// How evenly the screen is drawn while a song plays.
#[derive(Default)]
pub struct FrameMeter {
    last: Option<Instant>,
    since: Option<Instant>,
    frames: u32,
    longest: f64,
    /// Frames a second and the longest frame (ms) of the last second.
    pub shown: Option<(f64, f64)>,
}

impl FrameMeter {
    fn frame(&mut self, playing: bool, now: Instant) {
        if !playing {
            *self = FrameMeter::default();
            return;
        }
        if let Some(l) = self.last {
            self.longest = self
                .longest
                .max(now.duration_since(l).as_secs_f64() * 1000.0);
            self.frames += 1;
        }
        self.last = Some(now);
        let since = *self.since.get_or_insert(now);
        let secs = now.duration_since(since).as_secs_f64();
        if secs >= 1.0 {
            let fps = f64::from(self.frames) / secs;
            if self.shown.is_none_or(|(_, l)| l < self.longest) && self.longest > 40.0 {
                tracing::warn!(
                    "conductor screen: a frame took {:.0} ms ({fps:.0} fps)",
                    self.longest
                );
            }
            self.shown = Some((fps, self.longest));
            (self.since, self.frames, self.longest) = (Some(now), 0, 0.0);
        }
    }
}

impl App {
    /// The monitors, now and then (only the real window knows them).
    pub fn displays(&mut self, frame: &eframe::Frame) {
        if self
            .displays_at
            .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
        {
            return;
        }
        self.displays_at = Some(Instant::now());
        let Some(w) = frame.winit_window() else {
            return;
        };
        let current = w.current_monitor();
        self.displays = w
            .available_monitors()
            .map(|m| {
                let (size, pos, scale) = (m.size(), m.position(), m.scale_factor().max(0.1) as f32);
                let best = m
                    .video_modes()
                    .filter(|v| v.size() == size)
                    .map(|v| v.refresh_rate_millihertz())
                    .chain(m.refresh_rate_millihertz())
                    .max()
                    .filter(|mhz| *mhz > 0);
                Disp {
                    name: m.name().unwrap_or_else(|| "Display".into()),
                    pos: [pos.x as f32 / scale, pos.y as f32 / scale],
                    size: [size.width as f32 / scale, size.height as f32 / scale],
                    px: [size.width, size.height],
                    here: current.as_ref() == Some(&m),
                    hz: best.map(|mhz| (mhz + 500) / 1000),
                }
            })
            .collect();
    }

    fn display(&self) -> Option<(usize, &Disp)> {
        let name = self.settings.screen.display.as_ref()?;
        self.displays
            .iter()
            .enumerate()
            .find(|(_, d)| d.name == *name)
    }

    /// What the screen shows at `at`.
    fn scene_now(&mut self, at: Instant) -> mae_view::Scene {
        let Some(doc) = self.doc.as_ref() else {
            return mae_view::Scene::default();
        };
        mae_view::clock::now(
            &doc.show,
            self.status.playing.as_ref(),
            self.status.selected,
            &self.clock,
            &mut self.shown,
            at,
        )
    }

    /// For the status bar.
    pub(crate) fn screen_line(&self) -> Option<(String, egui::Color32)> {
        let name = self.settings.screen.display.as_ref()?;
        // Tests know no monitors.
        if self.displays.is_empty() {
            return None;
        }
        Some(match self.display() {
            Some(_) => match self.frames.shown {
                Some((fps, longest)) => {
                    let color = if longest > 40.0 {
                        theme::WARN
                    } else {
                        theme::OK
                    };
                    (
                        format!("Screen: {name}, {fps:.0} fps, longest frame {longest:.0} ms"),
                        color,
                    )
                }
                None => (format!("Screen: {name}"), theme::OK),
            },
            None => (format!("Screen: {name} is not connected"), theme::ERROR),
        })
    }

    pub(crate) fn screen_window(&mut self, ctx: &egui::Context) {
        let Some((m, d)) = self.display().map(|(m, d)| (m, d.clone())) else {
            self.screen_started = None;
            self.frames = FrameMeter::default();
            return;
        };
        // Give the display a moment after switching on (fullscreen on macOS).
        let since = *self.screen_started.get_or_insert_with(Instant::now);
        if since.elapsed() < Duration::from_millis(300) {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }
        // Drawn for when it is seen: the next frame, plus the monitor's delay.
        let frame = 1.0 / f64::from(d.hz.unwrap_or(60).max(1));
        let ahead = frame + f64::from(self.settings.screen.latency_ms) / 1000.0;
        let scene = self.scene_now(mae_view::clock::shift(Instant::now(), ahead));
        let zoom = ctx.zoom_factor().max(0.1);
        let borderless =
            cfg!(target_os = "macos") || std::env::var_os("MAESTRO_BORDERLESS").is_some();
        let mut b = egui::ViewportBuilder::default().with_title(TITLE);
        if borderless {
            b = b
                .with_decorations(false)
                .with_resizable(false)
                .with_position([d.pos[0] / zoom, d.pos[1] / zoom])
                .with_inner_size([d.size[0] / zoom, d.size[1] / zoom])
                .with_window_level(egui::WindowLevel::AlwaysOnTop);
        } else {
            b = b.with_fullscreen(true).with_monitor(m);
        }
        let mut closed = false;
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of(("maestro-conductor", m)),
            b,
            |ui, _| {
                let rect = ui.ctx().content_rect();
                let painter = ui.ctx().layer_painter(egui::LayerId::background());
                mae_view::paint(&painter, rect, &scene);
                ui.ctx().set_cursor_icon(egui::CursorIcon::None);
                if ui.ctx().input(|i| i.viewport().close_requested()) {
                    closed = true;
                }
            },
        );
        if borderless {
            crate::platform::raise_output_windows(
                TITLE,
                [d.pos[0], d.pos[1], d.size[0], d.size[1]],
            );
        }
        if closed {
            self.settings.screen.display = None;
            self.settings.save();
        }
        self.frames
            .frame(self.status.playing.is_some(), Instant::now());
        if self.status.playing.is_some() {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    /// The same picture as an NDI source (its own process, run by the engine).
    fn ndi_settings(&mut self, ui: &mut Ui) {
        let before = self.status.ndi.settings.clone();
        let mut s = before.clone();
        ui.horizontal(|ui| {
            ui.checkbox(&mut s.on, RichText::new("NDI").strong());
            ui.label("Name");
            let name = self.ndi_name.get_or_insert_with(|| s.name.clone());
            let r = ui.add(egui::TextEdit::singleline(name).desired_width(160.0));
            if r.lost_focus() {
                s.name = name.trim().to_string();
            } else if !r.has_focus() {
                name.clone_from(&s.name);
            }
            crate::app_about::ndi_link(ui);
        });
        let label = |(w, h): (u32, u32)| {
            let g = gcd(w, h).max(1);
            let shape = match (w / g, h / g) {
                (683, 384) => "16:9".to_string(),
                (8, 5) => "16:10".to_string(),
                (a, b) => format!("{a}:{b}"),
            };
            format!("{w}×{h} ({shape})")
        };
        let size = (s.width, s.height);
        let custom = !NDI_SIZES.contains(&size);
        ui.horizontal(|ui| {
            ComboBox::from_label("Size")
                .selected_text(if custom {
                    "Other".to_string()
                } else {
                    label(size)
                })
                .width(170.0)
                .show_ui(ui, |ui| {
                    for z in NDI_SIZES {
                        if ui.selectable_label(size == z, label(z)).clicked() {
                            (s.width, s.height) = z;
                        }
                    }
                    if ui.selectable_label(custom, "Other").clicked() && !custom {
                        (s.width, s.height) = (1000, 600);
                    }
                });
            if custom {
                ui.add(
                    DragValue::new(&mut s.width)
                        .range(NDI_MIN..=NDI_MAX)
                        .suffix(" px"),
                );
                ui.label("×");
                ui.add(
                    DragValue::new(&mut s.height)
                        .range(NDI_MIN..=NDI_MAX)
                        .suffix(" px"),
                );
            }
        });
        ui.horizontal(|ui| {
            ComboBox::from_label("Frames a second")
                .selected_text(s.fps.to_string())
                .width(60.0)
                .show_ui(ui, |ui| {
                    for f in NDI_RATES {
                        ui.selectable_value(&mut s.fps, f, f.to_string());
                    }
                });
        });
        ui.horizontal(|ui| {
            ui.label("The receiver shows the picture late by");
            ui.add(
                DragValue::new(&mut s.latency_ms)
                    .range(-500..=2000)
                    .suffix(" ms"),
            );
        })
        .response
        .on_hover_text("NDI receivers and video mixers usually need 1–3 frames.");
        if let Some((text, color)) = self.ndi_line() {
            ui.horizontal(|ui| look::state(ui, color, &text));
        } else {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Needs the NDI runtime:")
                        .small()
                        .color(theme::MUTED),
                );
                ui.hyperlink_to(
                    RichText::new("NDI Tools").small(),
                    "https://ndi.video/tools/",
                );
            });
        }
        ui.label(
            RichText::new(crate::app_about::NDI_TRADEMARK)
                .small()
                .color(theme::MUTED),
        );
        let s = s.checked();
        if s != before {
            self.status.ndi.settings = s.clone();
            self.ndi_sent = Some((s.clone(), Instant::now()));
            self.ndi_name = Some(s.name.clone());
            self.send(ToEngine::Ndi { settings: s });
        }
    }

    /// For the status bar.
    pub(crate) fn ndi_line(&self) -> Option<(String, egui::Color32)> {
        let n = &self.status.ndi;
        let s = &n.settings;
        if !s.on {
            return None;
        }
        if !n.problem.is_empty() {
            return Some((format!("NDI: {}", n.problem), theme::ERROR));
        }
        if !n.report.error.is_empty() {
            return Some((format!("NDI: {}", n.report.error), theme::ERROR));
        }
        if !n.running {
            return Some(("NDI starting".into(), theme::WARN));
        }
        // Without the receivers: they are not needed to see that it sends.
        let r = &n.report;
        let slow = r.fps < f64::from(s.fps) * 0.9;
        let color = if slow { theme::WARN } else { theme::OK };
        Some((
            format!(
                "NDI: {}, {}×{}, {:.0} fps",
                s.name, r.size[0], r.size[1], r.fps
            ),
            color,
        ))
    }

    pub(crate) fn toggle_screen(&mut self) {
        self.screen_open = !self.screen_open;
    }

    /// Which monitor, and its delay.
    pub(crate) fn screen_settings(&mut self, ctx: &egui::Context) {
        if !self.screen_open {
            return;
        }
        let open = look::dialog(ctx, Icon::Screen, "Monitor and NDI", 500.0, |ui| {
            ui.label(meta(
                "These settings belong to this computer. What the screen shows is set in the \
                 show settings.",
            ));
            ui.add_space(sp::S);
            self.screen_and_ndi(ui);
        });
        if !open {
            self.screen_open = false;
        }
    }

    /// Monitor, its delay and NDI: saved at once.
    pub(crate) fn screen_and_ndi(&mut self, ui: &mut Ui) {
        let mut s = self.settings.screen.clone();
        let shown = match &s.display {
            None => "Off".to_string(),
            Some(n) => self
                .displays
                .iter()
                .find(|d| d.name == *n)
                .map_or(format!("{n} (not connected)"), Disp::label),
        };
        ComboBox::from_label("Monitor")
            .selected_text(shown)
            .width(320.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut s.display, None, "Off");
                for d in &self.displays {
                    ui.selectable_value(&mut s.display, Some(d.name.clone()), d.label());
                }
            });
        if self.displays.iter().filter(|d| !d.here).count() == 0 {
            ui.horizontal(|ui| {
                look::state(
                    ui,
                    theme::WARN,
                    "Only one monitor: the screen would cover this window.",
                )
            });
        }
        ui.horizontal(|ui| {
            ui.label("The monitor shows the picture late by");
            ui.add(
                DragValue::new(&mut s.latency_ms)
                    .range(-200..=500)
                    .suffix(" ms"),
            );
        })
        .response
        .on_hover_text(
            "The screen is drawn this much ahead. Projectors and TVs often need 20–100 ms.",
        );
        look::section(ui, "Over the network");
        self.ndi_settings(ui);
        if s != self.settings.screen {
            self.settings.screen = s;
            self.settings.save();
            self.screen_started = None;
        }
    }
}

/// A small screen showing `scene`.
pub(crate) fn preview(ui: &mut Ui, scene: &mae_view::Scene, width: f32) {
    let (r, _) =
        ui.allocate_exact_size(egui::vec2(width, width * 9.0 / 16.0), egui::Sense::hover());
    mae_view::paint(ui.painter(), r, scene);
}

/// `song` half way through its first streamer (or a bar in).
fn song_preview(song: &Song, screen: Screen) -> mae_view::Scene {
    let time = Timeline::new(song);
    let first = time
        .cues
        .iter()
        .find(|c| song.cues.get(c.index).is_some_and(|c| c.streamer));
    let secs = first
        .map(|c| {
            let n = song.cues.get(c.index).map_or(4, |c| c.streamer_beats) as usize;
            let k = time.beats.partition_point(|b| b.t < c.t - 1e-9);
            let from = time.beats.get(k.saturating_sub(n)).map_or(c.t, |b| b.t);
            from + (c.t - from) * 0.5
        })
        .or(time.beats.iter().find(|b| b.bar == 1).map(|b| b.t + 0.01))
        .unwrap_or(0.0);
    // Shown with the cue before it, so all parts can be seen.
    let mut scene = mae_view::scene(song, &time, screen, secs);
    if scene.cue.is_none() && screen.cue_text.on {
        if let Some(c) = first.and_then(|c| song.cues.get(c.index)) {
            scene.cue = Some((c.text.clone(), mae_view::color(&c.color)));
        }
    }
    scene
}

fn item(ui: &mut Ui, name: &str, item: &mut mae_core::show::Item) {
    ui.checkbox(&mut item.on, name);
    ui.add_enabled_ui(item.on, |ui| {
        ComboBox::from_id_salt(("place", name))
            .width(110.0)
            .selected_text(item.place.label())
            .show_ui(ui, |ui| {
                for p in mae_core::show::Place::ALL {
                    ui.selectable_value(&mut item.place, p, p.label());
                }
            });
        ui.add(
            egui::Slider::new(
                &mut item.size,
                mae_core::show::MIN_ITEM..=mae_core::show::MAX_ITEM,
            )
            .suffix(" %")
            .step_by(1.0),
        )
        .on_hover_text("Height of the text, part of the screen's height");
    });
    ui.end_row();
}

/// In the show settings.
pub(crate) fn show_screen(ui: &mut Ui, show: &mut Show) {
    ui.label(meta("During songs"));
    let s = &mut show.screen;
    egui::Grid::new("screen_items")
        .num_columns(3)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            item(ui, "Bar and beat", &mut s.bar_beat);
            item(ui, "Cue", &mut s.cue_text);
            item(ui, "Song and cue number", &mut s.song_line);
            ui.label("Streamer width");
            ui.add(
                egui::Slider::new(&mut s.streamer_width, 0.5..=8.0)
                    .suffix(" %")
                    .step_by(0.5),
            )
            .on_hover_text(
                "Part of the screen's width. Each cue has its own streamer, set in the song.",
            );
            ui.end_row();
        });
    ui.label(
        RichText::new("Text entries of the setlist fill the screen. Otherwise it stays black.")
            .small()
            .color(theme::MUTED),
    );
    ui.add_space(6.0);
    let song = show
        .songs
        .iter()
        .find(|s| !s.is_text() && !s.cues.is_empty());
    let scene = song
        .map(|s| song_preview(s, show.screen))
        .unwrap_or_default();
    ui.horizontal(|ui| {
        // 16:9 and 4:3 at the same height, as large as the page has room for.
        let h = ((ui.available_width() - 12.0) / (16.0 / 9.0 + 4.0 / 3.0)).clamp(90.0, 225.0);
        preview(ui, &scene, h * 16.0 / 9.0);
        let (r, _) = ui.allocate_exact_size(egui::vec2(h * 4.0 / 3.0, h), egui::Sense::hover());
        mae_view::paint(ui.painter(), r, &scene);
    });
}

/// The editor of a text entry.
pub(crate) fn text_entry(ui: &mut Ui, song: &mut Song) {
    look::section(ui, "Text entry");
    let l = ui.label(meta("Name in the setlist"));
    ui.add(egui::TextEdit::singleline(&mut song.title).desired_width(420.0))
        .labelled_by(l.id);
    ui.add_space(sp::S);
    let l = ui.label(meta("Text on the conductor screen"));
    ui.add(
        egui::TextEdit::multiline(&mut song.text)
            .desired_width(420.0)
            .desired_rows(4)
            .font(egui::TextStyle::Heading),
    )
    .labelled_by(l.id);
    ui.label(
        RichText::new(
            "Shown while this entry is selected and no song plays. Next (in SHOW) moves on.",
        )
        .small()
        .color(theme::MUTED),
    );
    ui.add_space(8.0);
    preview(ui, &mae_view::text(&song.text), 420.0);
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}
