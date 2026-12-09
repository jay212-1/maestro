//! File › About Maestro: version, licence, and the NDI notice the NDI
//! licence asks for (see NOTICE).

use crate::app::App;
use crate::theme;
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
        let mut open = true;
        egui::Window::new("About Maestro")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .show(ctx, |ui| {
                ui.label(RichText::new(format!("Maestro {}", env!("CARGO_PKG_VERSION"))).strong());
                ui.label("Click, cues and conductor screen of the Showtime Suite.");
                ui.label(RichText::new("Licence: MIT or Apache-2.0.").color(theme::MUTED));
                ui.add_space(8.0);
                ui.separator();
                ui.label(RichText::new("NDI").strong());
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
