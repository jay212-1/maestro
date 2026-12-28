//! File › About Maestro: version, licence and what is built in (see NOTICE).

use crate::app::App;
use crate::look;
use crate::theme;
use crate::ui_buttons::Icon;
use egui::RichText;

impl App {
    pub(crate) fn about_window(&mut self, ctx: &egui::Context) {
        if !self.about_open {
            return;
        }
        let open = look::dialog(ctx, Icon::Info, "About Maestro", 460.0, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::Vec2::splat(44.0), egui::Sense::hover());
                crate::app_start::maestro_mark(ui.painter(), r);
                ui.label(
                    RichText::new(format!("Maestro {}", env!("CARGO_PKG_VERSION")))
                        .size(crate::ui_kit::ts::HEADING)
                        .color(crate::ui_kit::c::TEXT_STRONG),
                );
            });
            ui.label("Click tracks with cues and announcements, part of the Showtime Suite.");
            ui.label(RichText::new("Licence: MIT or Apache-2.0.").color(theme::MUTED));
            look::section(ui, "Built in");
            ui.label(
                "MP3 files are written with LAME (LGPL) and audio files are read with Symphonia \
                 (MPL-2.0). The details are in the NOTICE file.",
            );
            ui.horizontal(|ui| {
                ui.hyperlink_to("LAME", "https://lame.sourceforge.io");
                ui.hyperlink_to("Symphonia", "https://github.com/pdeljanov/Symphonia");
            });
        });
        if !open {
            self.about_open = false;
        }
    }
}
