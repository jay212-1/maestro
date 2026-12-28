//! What the conductor screen shows at one moment.

use super::color;
use egui::Color32;
use mae_core::show::{Screen, Song};
use mae_core::tempo::Timeline;

/// How long the flash at a cue lasts.
const PUNCH: f64 = 0.12;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub screen: Screen,
    /// "17.3"; in the count-in only the beat.
    pub bar_beat: Option<String>,
    /// The beat of the bar (from 1) and how many it has.
    pub beat: Option<(u32, u32)>,
    pub cue: Option<(String, Color32)>,
    /// "Next: Chorus · 3 bars"
    pub next: Option<(String, Color32)>,
    /// "Midnight Train · Cue 12"
    pub song_line: Option<String>,
    /// Where each line is (0 = left edge, 1 = right edge: the cue), its colour.
    pub streamers: Vec<(f32, Color32)>,
    /// The flash at a cue: 1 → 0.
    pub punch: Option<f32>,
}

fn many(n: usize, what: &str) -> String {
    match n {
        1 => format!("1 {what}"),
        n => format!("{n} {what}s"),
    }
}

/// Whole bars until beat `to`, or beats if it is less than a bar away.
fn until(time: &Timeline, now: usize, to: usize) -> String {
    let (Some(a), Some(b)) = (time.beats.get(now), time.beats.get(to)) else {
        return String::new();
    };
    let beats = to - now;
    let bars = b.bar - a.bar - i32::from(b.beat < a.beat);
    match bars {
        1.. => many(bars as usize, "bar"),
        _ => many(beats, "beat"),
    }
}

/// `song` at `secs` from the start of its file.
pub fn scene(song: &Song, time: &Timeline, screen: Screen, secs: f64) -> Scene {
    let i = time.beats.partition_point(|b| b.t <= secs);
    let at = i.checked_sub(1);
    let now = at.and_then(|i| time.beats.get(i));
    let bar_beat = now.filter(|_| screen.bar_beat.on).map(|b| match b.bar {
        bar if bar <= 0 => b.beat.to_string(),
        bar => format!("{bar}.{}", b.beat),
    });
    let beat = now
        .filter(|_| screen.beat_lights)
        .map(|b| (b.beat, b.beats_in_bar));
    let (last, _) = time.cues_at(secs);
    let last = last.and_then(|c| song.cues.get(c.index));
    let cue = last
        .filter(|c| screen.cue_text.on && !c.text.trim().is_empty())
        .map(|c| (c.text.trim().to_string(), color(&c.color)));
    let next = time
        .cues
        .iter()
        .filter(|_| screen.next_cue.on)
        .filter(|a| a.t > secs)
        .find_map(|a| {
            let c = song.cues.get(a.index)?;
            let text = Some(c.text.trim()).filter(|t| !t.is_empty())?;
            let to = time.beats.partition_point(|b| b.t < a.t - 1e-9);
            let left = at.map_or(String::new(), |at| format!(" · {}", until(time, at, to)));
            Some((format!("Next: {text}{left}"), color(&c.color)))
        });
    let song_line = screen.song_line.on.then(|| {
        let title = match song.title.trim() {
            "" => "Untitled song",
            t => t,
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
            let x = (secs - from) / (at.t - from);
            streamers.push((x as f32, color(&c.streamer_color)));
        }
        if secs >= at.t && secs - at.t < PUNCH {
            punch = Some((1.0 - (secs - at.t) / PUNCH) as f32);
        }
    }
    Scene {
        screen,
        bar_beat,
        beat,
        cue,
        next,
        song_line,
        streamers,
        punch,
    }
}

/// A moment that shows as much as possible: half way through the first
/// streamer that has a cue before it, else the first one, else bar 1.
pub fn sample(song: &Song, time: &Timeline) -> f64 {
    let half = |c: &mae_core::tempo::CueAt| {
        let cue = song.cues.get(c.index).filter(|c| c.streamer)?;
        let k = time.beats.partition_point(|b| b.t < c.t - 1e-9);
        let from = k.checked_sub(cue.streamer_beats as usize)?;
        let from = time.beats.get(from)?.t;
        Some(from + (c.t - from) * 0.55)
    };
    let mut all = time.cues.iter().filter_map(half);
    let first = all.next();
    all.next()
        .or(first)
        .or(time.beats.iter().find(|b| b.bar == 1).map(|b| b.t + 0.01))
        .unwrap_or(0.0)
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
    fn bar_beat_cues_title_and_streamer() {
        let all = Screen::default();
        let next = |s: &Scene| s.next.as_ref().map(|n| n.0.clone());
        let s = at(-0.2, all);
        assert!(s.bar_beat.is_none() && s.cue.is_none() && s.streamers.is_empty());
        assert_eq!(s.song_line.as_deref(), Some("Song"));
        assert_eq!(at(0.6, all).bar_beat.as_deref(), Some("2"));
        let s = at(2.6, all);
        assert_eq!(s.bar_beat.as_deref(), Some("1.2"));
        assert_eq!(s.beat, Some((2, 4)));
        // From 1.2 it is a bar and three beats: the bar in full counts.
        assert_eq!(next(&s).as_deref(), Some("Next: Chorus · 1 bar"));
        // The cue at 6.0 s, its streamer from 4.0 s.
        assert!(at(3.9, all).streamers.is_empty());
        let s = at(5.0, all);
        assert_eq!(s.streamers.len(), 1);
        assert!((s.streamers[0].0 - 0.5).abs() < 1e-6);
        assert_eq!(s.streamers[0].1, color("red"));
        assert_eq!(next(&s).as_deref(), Some("Next: Chorus · 2 beats"));
        assert_eq!(
            next(&at(5.6, all)).as_deref(),
            Some("Next: Chorus · 1 beat")
        );
        let s = at(6.05, all);
        assert_eq!(s.cue.as_ref().unwrap().0, "Chorus");
        assert_eq!(s.song_line.as_deref(), Some("Song · Cue 12"));
        assert_eq!(next(&s).as_deref(), Some("Next: Solo · 1 bar"));
        assert!(s.streamers.is_empty() && s.punch.unwrap() > 0.5);
        // The second cue has none, and nothing comes after it.
        assert!(at(7.5, all).streamers.is_empty());
        let s = at(8.05, all);
        assert!(s.punch.is_none() && s.next.is_none());
        assert_eq!(s.song_line.as_deref(), Some("Song"));
    }

    #[test]
    fn parts_can_be_switched_off() {
        let mut none = Screen::default();
        none.bar_beat.on = false;
        none.cue_text.on = false;
        none.song_line.on = false;
        none.next_cue.on = false;
        none.beat_lights = false;
        let s = at(6.05, none);
        assert!(s.bar_beat.is_none() && s.cue.is_none() && s.song_line.is_none());
        assert!(s.next.is_none() && s.beat.is_none());
    }

    #[test]
    fn a_sample_shows_a_streamer() {
        let s = song();
        let t = Timeline::new(&s);
        assert!(!at(sample(&s, &t), Screen::default()).streamers.is_empty());
        let empty = Song {
            bars: 4,
            ..Song::default()
        };
        assert!(sample(&empty, &Timeline::new(&empty)).is_finite());
    }
}
