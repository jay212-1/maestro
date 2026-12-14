//! Colours and visual style, the same as the other Showtime Suite tools:
//! dark, with the same meaning colours everywhere (green = good, blue =
//! active/selected, yellow = attention, red = error).

use crate::ui_kit::{self, c};
use egui::Color32;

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
    ui_kit::apply(
        ctx,
        ui_kit::Brand {
            color: BRAND,
            on: ON_BRAND,
        },
    );
}
