//! What the conductor screen shows at one moment.

use crate::color;
use egui::Color32;
use mae_core::show::{Screen, Song};
use mae_core::tempo::Timeline;

/// How long the flash at a cue lasts (three frames at 25 fps).
pub const PUNCH: f64 = 0.12;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    /// "17.3"; in the count-in only the beat.
    pub position: Option<String>,
    pub cue: Option<(String, Color32)>,
    /// Where the line is (0 = left edge, 1 = right edge: the cue), its colour.
    pub streamer: Option<(f32, Color32)>,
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
    let position = now.filter(|_| screen.position).map(|b| match b.bar {
        bar if bar <= 0 => b.beat.to_string(),
        bar => format!("{bar}.{}", b.beat),
    });
    let (last, next) = time.cues_at(secs);
    let cue_of = |index: usize| song.cues.get(index);
    let cue = last
        .filter(|_| screen.cue)
        .and_then(|c| cue_of(c.index))
        .filter(|c| !c.text.trim().is_empty())
        .map(|c| (c.text.trim().to_string(), color(&c.color)));
    let streamer = next
        .filter(|n| screen.streamer && secs >= n.say && n.t > n.say)
        .map(|n| {
            let colour = cue_of(n.index).map_or(crate::TEXT, |c| color(&c.color));
            (((secs - n.say) / (n.t - n.say)) as f32, colour)
        });
    let punch = last
        .filter(|c| screen.streamer && c.t > c.say && secs - c.t < PUNCH)
        .map(|c| (1.0 - (secs - c.t) / PUNCH) as f32);
    Scene {
        position,
        cue,
        streamer,
        punch,
        text: None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use mae_core::show::Cue;

    /// 120 BPM 4/4, a bar of count-in, cue at bar 3 with 4 beats lead.
    fn song() -> Song {
        Song {
            bars: 8,
            count_in: 1,
            cues: vec![Cue {
                bar: 3,
                text: "Chorus".into(),
                color: "blue".into(),
                lead_beats: 4,
                ..Cue::default()
            }],
            ..Song::default()
        }
    }

    fn at(secs: f64, screen: Screen) -> Scene {
        let s = song();
        scene(&s, &Timeline::new(&s), screen, secs)
    }

    #[test]
    fn position_cue_and_streamer() {
        let all = Screen::default();
        assert_eq!(at(-0.2, all), Scene::default());
        assert_eq!(at(0.6, all).position.as_deref(), Some("2"));
        assert_eq!(at(2.6, all).position.as_deref(), Some("1.2"));
        // The cue at 6.0 s, its lead from 4.0 s.
        assert!(at(3.9, all).streamer.is_none());
        let (x, _) = at(5.0, all).streamer.unwrap();
        assert!((x - 0.5).abs() < 1e-6);
        let s = at(6.05, all);
        assert_eq!(s.cue.as_ref().unwrap().0, "Chorus");
        assert!(s.streamer.is_none() && s.punch.unwrap() > 0.5);
        assert!(at(6.2, all).punch.is_none());
    }

    #[test]
    fn everything_can_be_switched_off() {
        let none = Screen {
            position: false,
            cue: false,
            streamer: false,
        };
        assert_eq!(at(5.0, none), Scene::default());
        assert_eq!(at(6.05, none), Scene::default());
        assert_eq!(text("  Thank you!\n").text.as_deref(), Some("Thank you!"));
        assert_eq!(text(" "), Scene::default());
    }
}
