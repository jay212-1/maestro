//! The conductor video, made for real: needs a graphics card and FFmpeg.
//! Without FFmpeg (a bare build machine) the tests say so and pass.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use mae_audio::export::plan;
use mae_core::export::{Sound, Video};
use mae_core::show::{Cue, Show, Song};
use maestro::video::{ffmpeg, make::make};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

fn show(sound: Sound) -> Show {
    let cue = |bar, text: &str, color: &str| Cue {
        bar,
        text: text.into(),
        color: color.into(),
        streamer_color: color.into(),
        ..Cue::default()
    };
    let mut show = Show {
        songs: vec![Song {
            id: 1,
            title: "Midnight Train".into(),
            bars: 4,
            count_in: 1,
            cues: vec![cue(1, "Verse", "blue"), cue(3, "Chorus", "orange")],
            ..Song::default()
        }],
        ..Show::default()
    };
    show.export.video = Video {
        on: true,
        width: 1280,
        height: 720,
        fps: 25,
        sound,
    };
    show
}

fn film(show: &Show, dir: &Path, cancel: &AtomicBool) -> (PathBuf, Result<(), String>, f64) {
    let (planned, problems) = plan(show, dir);
    assert!(problems.is_empty(), "{problems:?}");
    let to = dir.join("out").join("Midnight Train.mp4");
    let mut last = 0.0;
    let r = make(
        &show.export,
        show.screen,
        &show.songs[0],
        &planned[0],
        &to,
        cancel,
        |f| {
            assert!(f >= last);
            last = f;
        },
    );
    (to, r, last)
}

/// The frame shown at `secs`, RGB.
fn frame(ffmpeg: &Path, file: &Path, n: u32) -> Vec<u8> {
    let o = Command::new(ffmpeg)
        .args(["-loglevel", "error", "-i"])
        .arg(file)
        .args(["-vf", &format!("select=eq(n\\,{n})"), "-frames:v", "1"])
        .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .output()
        .unwrap();
    assert_eq!(o.stdout.len(), 1280 * 720 * 3, "frame {n}");
    if let Some(dir) = std::env::var_os("MAESTRO_SHOTS") {
        image::RgbImage::from_raw(1280, 720, o.stdout.clone())
            .unwrap()
            .save(Path::new(&dir).join(format!("video-{n}.png")))
            .unwrap();
    }
    o.stdout
}

fn count(ffmpeg: &Path, file: &Path) -> (usize, String) {
    let o = Command::new(ffmpeg)
        .args(["-hide_banner", "-i"])
        .arg(file)
        .args(["-map", "0:v", "-f", "framecrc", "-"])
        .output()
        .unwrap();
    let frames = String::from_utf8_lossy(&o.stdout);
    let n = frames.lines().filter(|l| !l.starts_with('#')).count();
    (n, String::from_utf8_lossy(&o.stderr).into_owned())
}

/// The light of beat `i` (of four) in a frame: how bright, 0..255.
fn light(px: &[u8], i: usize) -> u8 {
    let (x, y) = (160 + i * 320, 7);
    px[(y * 1280 + x) * 3]
}

#[test]
fn the_video_is_as_long_as_the_song_and_on_the_beat() {
    let Some(ff) = ffmpeg() else {
        eprintln!("no FFmpeg here: not tested");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    for sound in [Sound::None, Sound::All, Sound::ClickCues, Sound::Song] {
        let (to, r, done) = film(&show(sound), dir.path(), &AtomicBool::new(false));
        r.unwrap();
        assert!((done - 1.0).abs() < 1e-9);
        // Five bars of 120 BPM: 10 s.
        let (n, about) = count(&ff, &to);
        assert_eq!(n, 250, "{about}");
        assert!(
            about.contains("h264") && about.contains("yuv420p"),
            "{about}"
        );
        assert_eq!(about.contains("Audio:"), sound != Sound::None, "{about}");
        // Nothing but the video is left.
        let left = std::fs::read_dir(to.parent().unwrap()).unwrap().count();
        assert_eq!(left, 1);
    }
    let to = dir.path().join("out").join("Midnight Train.mp4");
    // Beat 2 is at 0.5 s: 12.5 frames; frame 12 has it in its middle.
    let before = frame(&ff, &to, 11);
    let after = frame(&ff, &to, 13);
    assert!(light(&before, 0) > 180 && light(&before, 1) < 90);
    assert!(light(&after, 0) < 90 && light(&after, 1) > 180);
    // Half way through the streamer to bar 3 (6 s), from 4 s on.
    let px = frame(&ff, &to, 125);
    let at = |x: usize| {
        let i = (600 * 1280 + x) * 3;
        (px[i], px[i + 1], px[i + 2])
    };
    let line = at(645);
    assert!(line.0 > 200 && line.1 < 160 && line.2 < 80, "{line:?}");
    assert_eq!(at(1200).0 / 32, 0);
}

#[test]
fn stopped_it_leaves_nothing_behind() {
    if ffmpeg().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (to, r, _) = film(&show(Sound::None), dir.path(), &AtomicBool::new(true));
    assert!(r.is_err());
    assert_eq!(std::fs::read_dir(to.parent().unwrap()).unwrap().count(), 0);
}

/// How long a real one takes: `cargo test --release -- --ignored speed --nocapture`.
#[test]
#[ignore = "takes a while, says only how long"]
fn speed() {
    let dir = tempfile::tempdir().unwrap();
    for (width, height, fps) in [(1920, 1080, 50), (3840, 2160, 60)] {
        let mut s = show(Sound::None);
        s.songs[0].bars = 60;
        s.export.video = Video {
            width,
            height,
            fps,
            ..s.export.video
        };
        let begun = std::time::Instant::now();
        let (to, r, _) = film(&s, dir.path(), &AtomicBool::new(false));
        r.unwrap();
        let size = std::fs::metadata(to).unwrap().len() / 1024;
        println!(
            "{width}x{height} {fps} fps, 122 s: {:.1?}, {size} KB",
            begun.elapsed()
        );
    }
}
