//! Colours and visual style, the same as the other Showtime Suite tools:
//! dark, with the same meaning colours everywhere (green = good, yellow =
//! attention, red = error); what is active or selected has Maestro's orange.

use crate::ui_buttons;
use crate::ui_kit::{self, c, mix};
use egui::{Color32, Stroke};

// The suite's tokens under the names Maestro uses (see `ui_kit`).
pub const BG: Color32 = c::BG0;
pub const PANEL: Color32 = c::BG1;
pub const CARD: Color32 = c::BG2;
pub const LINE: Color32 = c::LINE;
pub const TEXT: Color32 = c::TEXT;
pub const MUTED: Color32 = c::TEXT2;
pub const OK: Color32 = c::OK;
pub const ACCENT: Color32 = c::ACTIVE;
pub const WARN: Color32 = c::WARN;
pub const ERROR: Color32 = c::ERROR;
/// Maestro's own colour (launcher tile, icon, active mode).
pub const BRAND: Color32 = Color32::from_rgb(249, 115, 22);
/// Ink on the brand colour.
pub const ON_BRAND: Color32 = Color32::from_rgb(33, 14, 2);

pub fn apply(ctx: &egui::Context) {
    let brand = ui_kit::Brand {
        color: BRAND,
        on: ON_BRAND,
    };
    ui_kit::apply(ctx, brand);
    ui_buttons::install(ctx, brand);
    // What is chosen, dragged or typed in: in Maestro's colour.
    let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
    let v = &mut style.visuals;
    // Fields to type in look like the numbers to drag, on every surface.
    v.text_edit_bg_color = Some(c::BG3);
    v.selection.bg_fill = mix(c::BG1, BRAND, 0.42);
    v.selection.stroke = Stroke::new(1.0, c::TEXT_STRONG);
    v.widgets.active.bg_stroke = Stroke::new(1.0, BRAND);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, mix(c::BG3, BRAND, 0.55));
    v.widgets.open.bg_stroke = v.widgets.hovered.bg_stroke;
    ctx.set_style_of(egui::Theme::Dark, style);
}
