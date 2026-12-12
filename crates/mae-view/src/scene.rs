//! What the conductor screen shows at one moment.

use crate::color;
use egui::Color32;
use mae_core::show::{Screen, Song};
use mae_core::tempo::Timeline;

/// How long the flash at a cue lasts (three frames at 25 fps).
pub const PUNCH: f64 = 0.12;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub screen: Screen,
    /// "17.3"; in the count-in only the beat.
    pub bar_beat: Option<String>,
    pub cue: Option<(String, Color32)>,
    /// "Midnight Train · Cue 12"
    pub song_line: Option<String>,
    /// Where each line is (0 = left edge, 1 = right edge: the cue), its colour.
    pub streamers: Vec<(f32, Color32)>,
    /// The flash at a cue: 1 → 0.
    pub punch: Option<f32>,
    /// A text alone, as large as fits.
    pub text: Option<String>,
}

/// A text entry of the setlist.
pub fn text(t: &str) -> Scene {
    Scene {
        text: Some(t.trim().to_string()).filter(|t| !t.is_empty()),
        ..Scene::default()
    }
}

/// A song at `secs` since its first click (negative before).
pub fn scene(song: &Song, time: &Timeline, screen: Screen, secs: f64) -> Scene {
    let i = time.beats.partition_point(|b| b.t <= secs);
    let now = i.checked_sub(1).and_then(|i| time.beats.get(i));
    let bar_beat = now.filter(|_| screen.bar_beat.on).map(|b| match b.bar {
        bar if bar <= 0 => b.beat.to_string(),
        bar => format!("{bar}.{}", b.beat),
    });
    let (last, _) = time.cues_at(secs);
    let last = last.and_then(|c| song.cues.get(c.index));
    let cue = last
        .filter(|c| screen.cue_text.on && !c.text.trim().is_empty())
        .map(|c| (c.text.trim().to_string(), color(&c.color)));
    let song_line = screen.song_line.on.then(|| {
        let title = if song.title.trim().is_empty() {
            "Untitled song"
        } else {
            song.title.trim()
        };
        let title = match song.number.trim() {
            "" => title.to_string(),
            n => format!("{n}  {title}"),
        };
        match last.map(|c| c.number.trim()).filter(|n| !n.is_empty()) {
            Some(n) => format!("{title} · Cue {n}"),
            None => title,
        }
    });
    let mut streamers = Vec::new();
    let mut punch = None;
    for at in &time.cues {
        let Some(c) = song
            .cues
            .get(at.index)
            .filter(|c| c.streamer && c.streamer_beats > 0)
        else {
            continue;
        };
        let k = time.beats.partition_point(|b| b.t < at.t - 1e-9);
        let from = time
            .beats
            .get(k.saturating_sub(c.streamer_beats as usize))
            .map_or(at.t, |b| b.t);
        if at.t <= from {
            continue;
        }
        if secs >= from && secs < at.t {
            streamers.push((
                ((secs - from) / (at.t - from)) as f32,
                color(&c.streamer_color),
            ));
        }
        if secs >= at.t && secs - at.t < PUNCH {
            punch = Some((1.0 - (secs - at.t) / PUNCH) as f32);
        }
    }
    Scene {
        screen,
        bar_beat,
        cue,
        song_line,
        streamers,
        punch,
        text: None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use mae_core::show::Cue;

    /// 120 BPM 4/4, a bar of count-in; cues at bar 3 (streamer of 4 beats)
    /// and bar 4 (no streamer).
    fn song() -> Song {
        Song {
            title: "Song".into(),
            bars: 8,
            count_in: 1,
            cues: vec![
                Cue {
                    bar: 3,
                    text: "Chorus".into(),
                    number: "12".into(),
                    streamer_color: "red".into(),
                    ..Cue::default()
                },
                Cue {
                    bar: 4,
                    text: "Solo".into(),
                    streamer: false,
                    ..Cue::default()
                },
            ],
            ..Song::default()
        }
    }

    fn at(secs: f64, screen: Screen) -> Scene {
        let s = song();
        scene(&s, &Timeline::new(&s), screen, secs)
    }

    #[test]
    fn bar_beat_cue_title_and_streamer() {
        let all = Screen::default();
        let s = at(-0.2, all);
        assert!(s.bar_beat.is_none() && s.cue.is_none() && s.streamers.is_empty());
        assert_eq!(s.song_line.as_deref(), Some("Song"));
        assert_eq!(at(0.6, all).bar_beat.as_deref(), Some("2"));
        assert_eq!(at(2.6, all).bar_beat.as_deref(), Some("1.2"));
        // The cue at 6.0 s, its streamer from 4.0 s.
        assert!(at(3.9, all).streamers.is_empty());
        let s = at(5.0, all);
        assert_eq!(s.streamers.len(), 1);
        assert!((s.streamers[0].0 - 0.5).abs() < 1e-6);
        assert_eq!(s.streamers[0].1, color("red"));
        let s = at(6.05, all);
        assert_eq!(s.cue.as_ref().unwrap().0, "Chorus");
        assert_eq!(s.song_line.as_deref(), Some("Song · Cue 12"));
        assert!(s.streamers.is_empty() && s.punch.unwrap() > 0.5);
        // The second cue has none.
        assert!(at(7.5, all).streamers.is_empty());
        assert!(at(8.05, all).punch.is_none());
        assert_eq!(at(8.05, all).song_line.as_deref(), Some("Song"));
    }

    #[test]
    fn parts_can_be_switched_off() {
        let mut none = Screen::default();
        none.bar_beat.on = false;
        none.cue_text.on = false;
        none.song_line.on = false;
        let s = at(6.05, none);
        assert!(s.bar_beat.is_none() && s.cue.is_none() && s.song_line.is_none());
        assert_eq!(text("  Thank you!\n").text.as_deref(), Some("Thank you!"));
        assert_eq!(text(" "), Scene::default());
    }
}
