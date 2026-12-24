//! File › About Maestro: version, licence, and the NDI notice the NDI
//! licence asks for (see NOTICE).

use crate::app::App;
use crate::look;
use crate::theme;
use crate::ui_buttons::Icon;
use egui::RichText;

pub const NDI_TRADEMARK: &str = "NDI® is a registered trademark of Vizrt NDI AB.";
pub const NDI_SITE: &str = "https://ndi.video";

/// A link to ndi.video, as the NDI licence asks for wherever NDI is chosen.
pub fn ndi_link(ui: &mut egui::Ui) {
    ui.hyperlink_to(RichText::new("ndi.video").small(), NDI_SITE);
}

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
            ui.label("Click, cues and conductor screen of the Showtime Suite.");
            ui.label(RichText::new("Licence: MIT or Apache-2.0.").color(theme::MUTED));
            look::section(ui, "NDI");
            ui.label(NDI_TRADEMARK);
            ui.label(
                "Maestro uses the NDI runtime installed on this computer and does not include it. \
                     The NDI runtime is licensed under its own terms; Maestro is not a product of \
                     Vizrt NDI AB. The terms for the NDI parts are in the NOTICE file.",
            );
            ui.horizontal(|ui| {
                ui.hyperlink_to("ndi.video", NDI_SITE);
                ui.hyperlink_to("NDI Tools", "https://ndi.video/tools/");
                ui.hyperlink_to("NDI SDK licence", "https://ndi.link/ndisdk_license");
            });
        });
        if !open {
            self.about_open = false;
        }
    }
}
