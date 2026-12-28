//! A song's video: as long as its audio file and starting with it, so both
//! can be started together.

use super::encode::{Format, Sound as Track, Writer, STOPPED};
use super::render::{gpu, Render};
use super::Scene;
use mae_audio::export::{Names, Planned};
use mae_core::export::{Channel, Content, Export, Side, Sound};
use mae_core::show::{Screen, Song};
use mae_core::tempo::Timeline;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Removed when it is not needed any more, however the export ends.
struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = match self.0.is_dir() {
            true => std::fs::remove_dir_all(&self.0),
            false => std::fs::remove_file(&self.0),
        };
    }
}

/// The channels a sound is made of, and how they become left and right.
fn mix(sound: Sound) -> Option<(Vec<Channel>, &'static str)> {
    let ch = |content| Channel {
        content,
        ..Channel::default()
    };
    let song = |side| {
        ch(Content::Stems {
            role: String::new(),
            side,
            no_click: true,
        })
    };
    Some(match sound {
        Sound::None => return None,
        Sound::Song => (vec![song(Side::Left), song(Side::Right)], "anull"),
        Sound::ClickCues => (vec![ch(Content::ClickCues)], "pan=stereo|c0=c0|c1=c0"),
        // Both at once are louder than one.
        Sound::All => (
            vec![song(Side::Left), song(Side::Right), ch(Content::ClickCues)],
            "pan=stereo|c0=0.7*c0+0.5*c2|c1=0.7*c1+0.5*c2",
        ),
    })
}

/// The sound as a WAV file in `dir`.
fn track(
    e: &Export,
    planned: &Planned,
    dir: &Path,
    cancel: &AtomicBool,
) -> Result<Option<Track>, String> {
    let Some((channels, filter)) = mix(e.video.sound) else {
        return Ok(None);
    };
    let wav = Export {
        channels,
        rate: e.rate,
        bits: 24,
        ..Export::default()
    };
    let planned = vec![planned.clone()];
    let mut names = Names::default();
    let made = mae_audio::export::run(&wav, planned, dir, &mut names, cancel, |_, _| {})?;
    let file = made.files.into_iter().next().ok_or("no sound was made")?;
    Ok(Some(Track { file, filter }))
}

/// Write the video of `song` to `to`; `progress` from 0 to 1.
pub fn make(
    e: &Export,
    screen: Screen,
    song: &Song,
    planned: &Planned,
    to: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(f64),
) -> Result<(), String> {
    let with = |end: &str| {
        let mut p = to.to_path_buf().into_os_string();
        p.push(end);
        Temp(PathBuf::from(p))
    };
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let sounds = with(".sound");
    let track = track(e, planned, &sounds.0, cancel)?;
    let v = &e.video;
    let format = Format {
        size: (v.width, v.height),
        fps: v.fps,
    };
    let part = with(".part");
    let time = Timeline::new(song);
    let fps = f64::from(v.fps.max(1));
    let secs = planned.part.len as f64 / f64::from(e.rate.max(1));
    let frames = (secs * fps).ceil().max(1.0) as u64;
    let mut render = Render::new(&gpu()?, format.size);
    let mut out = Writer::start(&format, track.as_ref(), &part.0)?;
    let mut shown: Option<Scene> = None;
    let mut pixels = Vec::new();
    for n in 0..frames {
        if cancel.load(Ordering::Relaxed) {
            return Err(STOPPED.into());
        }
        // The middle of the frame: at most half a frame early or late.
        let scene = super::scene(song, &time, screen, (n as f64 + 0.5) / fps);
        // Most frames are like the one before: drawn once.
        if shown.as_ref() != Some(&scene) {
            render.draw(&scene, &mut pixels)?;
            shown = Some(scene);
        }
        out.frame(&pixels)?;
        progress((n + 1) as f64 / frames as f64);
    }
    out.finish(cancel)?;
    std::fs::rename(&part.0, to).map_err(|e| format!("{}: {e}", to.display()))
}
