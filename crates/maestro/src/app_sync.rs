//! Timecode: the song's start on the timecode, the
//! settings of this computer, and what the timecode does now.

use crate::app::App;
use crate::look;
use crate::theme;
use crate::ui_buttons::{button, Icon};
use crate::ui_kit::{meta, sp};
use egui::{Color32, ComboBox, DragValue, RichText, TextEdit, Ui};
use mae_core::ipc::{Device, SyncSettings, TcSource, ToEngine};
use mae_core::show::{FrameRate, Song, Timecode};
use std::sync::mpsc::{channel, Receiver};

pub const RATES: [FrameRate; 6] = [
    FrameRate::F23976,
    FrameRate::F24,
    FrameRate::F25,
    FrameRate::F2997Df,
    FrameRate::F2997Ndf,
    FrameRate::F30,
];

/// The timecode start being typed, for one song.
#[derive(Default)]
pub struct TcEdit {
    song: u64,
    text: String,
    typing: bool,
}

/// The settings window.
pub struct SyncWindow {
    pub(crate) s: SyncSettings,
    inputs: Vec<Device>,
    finding: Option<Receiver<Vec<Device>>>,
}

/// The song's place on the timecode.
pub(crate) fn song_timecode(ui: &mut Ui, song: &mut Song, rate: FrameRate, edit: &mut TcEdit) {
    let shown = song.tc_start.map(|t| t.format(rate)).unwrap_or_default();
    // Not being typed in: it shows the song's start (which an export may set).
    if edit.song != song.id || (!edit.typing && edit.text != shown) {
        edit.song = song.id;
        edit.text = shown;
    }
    ui.horizontal(|ui| {
        let l = ui.label("Timecode start");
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
        match parsed {
            _ if !r.changed() => {}
            None => song.tc_start = None,
            Some(Ok(t)) => song.tc_start = Some(t),
            Some(Err(_)) => {}
        }
        if matches!(parsed, Some(Err(_))) {
            ui.colored_label(theme::ERROR, "hh:mm:ss:ff");
        }
        if r.lost_focus() {
            edit.text = song.tc_start.map(|t| t.format(rate)).unwrap_or_default();
        }
        r.on_hover_text(
            "Where the song's export file starts on Show Master's timecode (Export can set it)",
        );
    });
}

pub(crate) fn show_rate(ui: &mut Ui, rate: &mut FrameRate) {
    ui.horizontal(|ui| {
        ui.label("Timecode frame rate");
        ComboBox::from_id_salt("rate")
            .selected_text(rate.label())
            .show_ui(ui, |ui| {
                for r in RATES {
                    ui.selectable_value(rate, r, r.label());
                }
            });
    });
}

impl App {
    /// For the status bar.
    pub(crate) fn tc_line(&self) -> Option<(String, Color32)> {
        let t = &self.status.tc;
        if self.status.sync.source == TcSource::Off {
            return None;
        }
        let color = match t.state.as_str() {
            "locked" => theme::OK,
            "freewheel" | "locking" | "stopped" => theme::WARN,
            _ => theme::ERROR,
        };
        let color = if t.error.is_some() {
            theme::ERROR
        } else {
            color
        };
        Some((format!("TC {} {}", t.state, t.timecode), color))
    }

    pub(crate) fn toggle_sync(&mut self) {
        self.sync = match self.sync {
            Some(_) => None,
            None => Some(self.sync_state()),
        };
    }

    /// The settings as the engine has them; looks for audio inputs.
    pub(crate) fn sync_state(&self) -> SyncWindow {
        let s = self.status.sync.clone();
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        let made = std::thread::Builder::new().spawn(move || {
            let _ = tx.send(mae_audio::output::inputs());
            ctx.request_repaint();
        });
        SyncWindow {
            s,
            inputs: Vec::new(),
            finding: made.is_ok().then_some(rx),
        }
    }

    pub(crate) fn sync_window(&mut self, ctx: &egui::Context) {
        if self.sync.is_none() {
            return;
        }
        let open = look::dialog(
            ctx,
            Icon::Clock,
            "Where the timecode comes from",
            580.0,
            |ui| {
                ui.label(meta(
                    "These settings belong to this computer, not to the show.",
                ));
                ui.add_space(sp::S);
                self.sync_settings(ui);
            },
        );
        if !open {
            self.sync = None;
        }
    }

    /// Timecode settings of `self.sync`; changes go to the engine.
    pub(crate) fn sync_settings(&mut self, ui: &mut Ui) {
        let Some(w) = &mut self.sync else { return };
        if let Some(all) = w.finding.as_ref().and_then(|f| f.try_recv().ok()) {
            w.finding = None;
            w.inputs = all;
        }
        let before = w.s.clone();
        let tc = &self.status.tc;
        ui.horizontal(|ui| {
            for s in TcSource::ALL {
                let icon = match s {
                    TcSource::Off => Icon::Power,
                    TcSource::Mtc => Icon::Network,
                    TcSource::Ltc => Icon::Sound,
                };
                look::choice(ui, &mut w.s.source, s, icon, s.label());
            }
        });
        ui.add_space(sp::S);
        match w.s.source {
            TcSource::Off => look::empty(
                ui,
                Icon::Clock,
                "The conductor screens wait until a timecode is chosen here.",
            ),
            TcSource::Mtc => mtc(ui, &mut w.s, tc),
            TcSource::Ltc => ltc(ui, w),
        }
        if w.s.source != TcSource::Off {
            ui.add_space(sp::S);
            egui::Grid::new("tc timing")
                .num_columns(2)
                .spacing([12.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Screens go on by themselves for");
                    ui.add(
                        DragValue::new(&mut w.s.freewheel_ms)
                            .range(0..=10_000)
                            .speed(10)
                            .suffix(" ms"),
                    )
                    .on_hover_text("When the timecode is lost during a song");
                    ui.end_row();
                    ui.label("Timecode arrives late by");
                    ui.add(
                        DragValue::new(&mut w.s.latency_ms)
                            .range(-500..=500)
                            .suffix(" ms"),
                    );
                    ui.end_row();
                });
            if !tc.input.is_empty() {
                ui.label(RichText::new(&tc.input).color(theme::MUTED));
            }
            if let Some(e) = &tc.error {
                ui.horizontal(|ui| look::state(ui, theme::ERROR, e));
            }
        }
        let s = w.s.clone();
        if s != before {
            self.send(ToEngine::Sync { settings: s });
        }
    }
}

fn mtc(ui: &mut Ui, s: &mut SyncSettings, tc: &mae_core::ipc::TcInfo) {
    ui.horizontal(|ui| {
        ui.label("Session name");
        ui.add(TextEdit::singleline(&mut s.rtp_name).desired_width(160.0));
        ui.label("Port");
        ui.add(DragValue::new(&mut s.rtp_port).range(1024..=65_000));
    });
    ui.label(
        RichText::new(
            "In Show Master, connect its RTP-MIDI to this session, or connect from here:",
        )
        .color(theme::MUTED),
    );
    for (name, addr) in &tc.found {
        ui.horizontal(|ui| {
            ui.label(format!("{name}  ({addr})"));
            let on = s.connect_to.contains(addr);
            if ui
                .add_enabled(!on, button(Icon::Link, "Connect").small())
                .clicked()
            {
                s.connect_to.push(addr.clone());
            }
        });
    }
    let mut drop = None;
    for (i, a) in s.connect_to.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(format!("Connecting to {a}"));
            let b = look::remove(Icon::Close, "Remove connection");
            if ui.add(b).clicked() {
                drop = Some(i);
            }
        });
    }
    if let Some(i) = drop {
        s.connect_to.remove(i);
    }
    let peers = if tc.peers.is_empty() {
        "nobody".into()
    } else {
        tc.peers.join(", ")
    };
    let color = if tc.peers.is_empty() {
        theme::WARN
    } else {
        theme::OK
    };
    ui.horizontal(|ui| look::state(ui, color, &format!("Connected: {peers}")));
}

fn ltc(ui: &mut Ui, w: &mut SyncWindow) {
    let s = &mut w.s;
    let name = s.ltc_device.clone().unwrap_or("System default".into());
    ComboBox::from_label("Audio input")
        .selected_text(match w.finding {
            Some(_) => "Looking for inputs…".into(),
            None => name,
        })
        .width(280.0)
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut s.ltc_device, None, "System default");
            for d in &w.inputs {
                ui.selectable_value(&mut s.ltc_device, Some(d.name.clone()), &d.name);
            }
        });
    let most = w
        .inputs
        .iter()
        .find(|d| Some(&d.name) == s.ltc_device.as_ref())
        .map_or(64, |d| d.channels.max(1));
    ui.horizontal(|ui| {
        ui.label("Input");
        let mut n = s.ltc_channel.min(most as u16 - 1) + 1;
        ui.add(DragValue::new(&mut n).range(1..=most).speed(0.05));
        s.ltc_channel = n - 1;
    });
}
