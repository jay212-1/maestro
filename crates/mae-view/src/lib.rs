//! The conductor screen: [`scene`] works out what it shows at a moment,
//! [`paint`] draws it into any rectangle (a monitor, a preview, NDI).
//! Black, with as little on it as possible.

pub mod clock;
mod paint;
mod scene;

pub use paint::paint;
pub use scene::{scene, text, Scene, PUNCH};

use egui::Color32;

pub const BG: Color32 = Color32::BLACK;
pub const TEXT: Color32 = Color32::WHITE;

/// A cue's colour by its name (`mae_core::show::COLORS`); none: white.
pub fn color(name: &str) -> Color32 {
    match name {
        "red" => Color32::from_rgb(239, 68, 68),
        "orange" => Color32::from_rgb(249, 115, 22),
        "yellow" => Color32::from_rgb(250, 204, 21),
        "green" => Color32::from_rgb(34, 197, 94),
        "blue" => Color32::from_rgb(59, 130, 246),
        "purple" => Color32::from_rgb(168, 85, 247),
        _ => TEXT,
    }
}
