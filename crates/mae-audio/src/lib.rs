//! Sound: a song's click, announcements and audio, to files and to listen to.
//!
//! A song becomes a [`score::Score`]: every sound with the sample it starts
//! at. [`bounce`] mixes it with the song's audio, for the files ([`export`])
//! and for listening in the editor ([`preview`], [`listen`]). The
//! [`render::Renderer`] on the audio thread only copies what was mixed
//! ahead; it never allocates, frees, locks or waits (`tests/click.rs`).

pub mod bounce;
pub mod decode;
pub mod export;
pub mod listen;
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

/// While this lives, macOS does not slow Maestro down (App Nap) or sleep.
pub struct Awake {
    #[cfg(target_os = "macos")]
    _token: Box<dyn std::any::Any>,
}

pub fn keep_awake() -> Awake {
    #[cfg(target_os = "macos")]
    {
        use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
        // The pool: the activity ends as soon as the token is released.
        let token = objc2::rc::autoreleasepool(|_| {
            NSProcessInfo::processInfo().beginActivityWithOptions_reason(
                NSActivityOptions::UserInitiated | NSActivityOptions::LatencyCritical,
                &NSString::from_str("Playing a song"),
            )
        });
        Awake {
            _token: Box::new(token),
        }
    }
    #[cfg(not(target_os = "macos"))]
    Awake {}
}
