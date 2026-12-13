//! Click and announcements.
//!
//! A song becomes a [`score::Score`]: every sound with the sample it starts
//! at, worked out before the song starts. The [`render::Renderer`] on the
//! audio thread only copies sounds to their places; it never allocates,
//! frees, locks or waits (`tests/rt_no_alloc.rs`).

pub mod bounce;
pub mod check;
pub mod decode;
pub mod export;
pub mod mp3;
pub mod output;
pub mod preview;
pub mod render;
pub mod score;
pub mod sound;
pub mod word;

/// dB to a factor; silent at -60 dB and below.
pub fn gain(db: f32) -> f32 {
    if db > -60.0 {
        10f32.powf(db.min(12.0) / 20.0)
    } else {
        0.0
    }
}

/// Ask macOS not to slow this process down (App Nap) or sleep while it runs.
pub fn keep_awake() {
    #[cfg(target_os = "macos")]
    {
        use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
        let token = NSProcessInfo::processInfo().beginActivityWithOptions_reason(
            NSActivityOptions::UserInitiated | NSActivityOptions::LatencyCritical,
            &NSString::from_str("Click and cues of a live show"),
        );
        // It ends when the token is released: keep it forever.
        std::mem::forget(token);
    }
}
