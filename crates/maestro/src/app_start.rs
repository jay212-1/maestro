//! The start page: new show, open, recent shows.

use crate::app::App;
use crate::theme;
use egui::RichText;

impl App {
    pub(crate) fn start_page(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.16);
            ui.label(
                RichText::new("Maestro")
                    .size(44.0)
                    .strong()
                    .color(theme::BRAND),
            );
            ui.label(
                RichText::new("Click, cues and conductor screen")
                    .size(15.0)
                    .color(theme::MUTED),
            );
            ui.add_space(24.0);
            let size = egui::vec2(260.0, 44.0);
            let new = egui::Button::new(
                RichText::new("New show")
                    .size(16.0)
                    .strong()
                    .color(theme::ON_BRAND),
            )
            .fill(theme::BRAND);
            if ui.add_sized(size, new).clicked() {
                self.ask_create();
            }
            let open = egui::Button::new(RichText::new("Open show").size(16.0));
            if ui.add_sized(size, open).clicked() {
                self.ask_open();
            }
            if let Some((text, color)) = self.notice() {
                ui.add_space(10.0);
                ui.colored_label(color, text);
            }
            let recent = self.settings.recent.clone();
            if !recent.is_empty() {
                ui.add_space(24.0);
                ui.label(RichText::new("RECENT").small().color(theme::MUTED));
            }
            for p in recent {
                let name = p
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let b = egui::Button::new(name).frame(false);
                if ui
                    .add_enabled(p.is_file(), b)
                    .on_hover_text(p.display().to_string())
                    .clicked()
                {
                    self.open(&p);
                }
            }
        });
    }
}
