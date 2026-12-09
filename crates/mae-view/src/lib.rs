//! The conductor screen: [`scene`] works out what it shows at a moment,
//! [`paint`] draws it into any rectangle (a monitor, a preview, NDI).

mod paint;
mod scene;

pub use paint::paint;
pub use scene::{scene, Next, Scene, Streamer};

use egui::Color32;

pub const BG: Color32 = Color32::from_rgb(0, 0, 0);
pub const TEXT: Color32 = Color32::from_rgb(232, 235, 239);
pub const MUTED: Color32 = Color32::from_rgb(140, 146, 160);
pub const DIM: Color32 = Color32::from_rgb(38, 42, 52);
pub const ACCENT_BEAT: Color32 = Color32::from_rgb(249, 115, 22);
pub const BEAT: Color32 = Color32::from_rgb(34, 197, 94);

/// A cue's colour by its name (`mae_core::show::COLORS`).
pub fn color(name: &str) -> Color32 {
    match name {
        "red" => Color32::from_rgb(239, 68, 68),
        "orange" => Color32::from_rgb(249, 115, 22),
        "yellow" => Color32::from_rgb(250, 204, 21),
        "green" => Color32::from_rgb(34, 197, 94),
        "blue" => Color32::from_rgb(59, 130, 246),
        "purple" => Color32::from_rgb(168, 85, 247),
        _ => MUTED,
    }
}
