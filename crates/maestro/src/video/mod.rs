//! The conductor screen as a video file: [`scene`] works out what it shows at
//! a moment, [`paint`] draws it (into the preview or a frame), [`render`] gets
//! the frames from the graphics card and [`make`] hands them to FFmpeg.

mod encode;
pub mod make;
mod paint;
mod render;
mod scene;

pub use encode::ffmpeg;
pub use paint::paint;
pub use scene::{sample, scene, Scene};

use egui::Color32;

/// A cue's colour by its name (`mae_core::show::COLORS`); none: white.
pub fn color(name: &str) -> Color32 {
    match name {
        "red" => Color32::from_rgb(239, 68, 68),
        "orange" => Color32::from_rgb(249, 115, 22),
        "yellow" => Color32::from_rgb(250, 204, 21),
        "green" => Color32::from_rgb(34, 197, 94),
        "blue" => Color32::from_rgb(59, 130, 246),
        "purple" => Color32::from_rgb(168, 85, 247),
        _ => Color32::WHITE,
    }
}
