//! Where the songs are on the timecode.

use crate::show::{Id, Show};
use crate::tempo::Timeline;
use sm_timecode::{FrameRate, Timecode};

/// Seconds of a frame number at `rate`.
pub fn frame_secs(frame: f64, rate: FrameRate) -> f64 {
    let (num, den) = rate.rational();
    frame * den as f64 / num as f64
}

pub fn tc_secs(tc: Timecode, rate: FrameRate) -> f64 {
    frame_secs(tc.to_frame_number(rate) as f64, rate)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub song: Id,
    /// Its first click, and its end, on the timecode (seconds).
    pub start: f64,
    pub end: f64,
}

/// Seconds after which the timecode starts at 00:00:00:00 again.
pub fn day_secs(rate: FrameRate) -> f64 {
    frame_secs(rate.frames_per_day() as f64, rate)
}

/// The songs with a timecode start, in time order. A song that runs until it
/// is stopped ends where the next one begins (the last one: where the first
/// one of the next day does).
pub fn spans(show: &Show) -> Vec<Span> {
    let mut all: Vec<Span> = show
        .songs
        .iter()
        .filter(|s| !s.is_text())
        .filter_map(|s| {
            let start = tc_secs(s.tc_start?, show.rate);
            Some(Span {
                song: s.id,
                start,
                end: start + Timeline::new(s).end,
            })
        })
        .collect();
    all.sort_by(|a, b| a.start.total_cmp(&b.start));
    for i in 1..all.len() {
        let next = all[i].start;
        if let Some(prev) = all.get_mut(i - 1) {
            prev.end = prev.end.min(next);
        }
    }
    if let Some(first) = all.first().map(|s| s.start) {
        if let Some(last) = all.last_mut() {
            last.end = last.end.min(first + day_secs(show.rate));
        }
    }
    all
}

/// [`song_at`] on a timecode that goes over midnight: a song may start just
/// after it, or have started before it.
pub fn song_at_day(spans: &[Span], secs: f64, ahead: f64, rate: FrameRate) -> Option<(Id, f64)> {
    let day = day_secs(rate);
    let secs = secs.rem_euclid(day);
    [secs - day, secs, secs + day]
        .into_iter()
        .find_map(|s| song_at(spans, s, ahead))
}

/// The song at `secs` on the timecode, or the next one if it begins within
/// `ahead` seconds. With the second of a song.
pub fn song_at(spans: &[Span], secs: f64, ahead: f64) -> Option<(Id, f64)> {
    let i = spans.partition_point(|s| s.start <= secs + ahead);
    let s = spans.get(i.checked_sub(1)?)?;
    (secs < s.end).then_some((s.song, secs - s.start))
}

/// Songs that would cut into the next one.
pub fn overlaps(show: &Show) -> Vec<(Id, Id)> {
    let mut all: Vec<_> = show
        .songs
        .iter()
        .filter(|s| s.bars > 0 || s.stems.iter().any(|t| !t.mute && t.secs.is_some()))
        .filter(|s| !s.is_text())
        .filter_map(|s| {
            let start = tc_secs(s.tc_start?, show.rate);
            Some((start, start + Timeline::new(s).end, s.id))
        })
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all.windows(2)
        .filter(|w| w[0].1 > w[1].0 + 1e-6)
        .map(|w| (w[0].2, w[1].2))
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::show::Song;

    fn show() -> Show {
        let song = |id, tc: &str, bars| Song {
            id,
            bars,
            count_in: 0,
            tc_start: tc.parse().ok(),
            ..Song::default()
        };
        // 120 BPM 4/4: two seconds a bar.
        Show {
            songs: vec![
                song(1, "01:00:10:00", 10),
                song(2, "", 4),
                song(3, "01:00:00:00", 0),
                song(4, "01:01:00:00", 4),
            ],
            ..Show::default()
        }
    }

    #[test]
    fn songs_are_found_on_the_timecode() {
        let s = spans(&show());
        let ids: Vec<_> = s.iter().map(|s| s.song).collect();
        assert_eq!(ids, [3, 1, 4]);
        // The open one ends where the next begins.
        assert_eq!((s[0].end, s[1].end), (3610.0, 3630.0));
        assert_eq!(song_at(&s, 3599.0, 0.0), None);
        assert_eq!(song_at(&s, 3599.95, 0.1).unwrap().0, 3);
        assert_eq!(song_at(&s, 3605.0, 0.0), Some((3, 5.0)));
        assert_eq!(song_at(&s, 3615.5, 0.0), Some((1, 5.5)));
        // Between songs: none.
        assert_eq!(song_at(&s, 3640.0, 0.0), None);
        assert!(overlaps(&show()).is_empty());
    }

    #[test]
    fn songs_go_over_midnight() {
        let song = |id, tc: &str| Song {
            id,
            count_in: 0,
            tc_start: tc.parse().ok(),
            ..Song::default()
        };
        let s = spans(&Show {
            songs: vec![song(1, "23:59:50:00"), song(2, "00:00:05:00")],
            ..Show::default()
        });
        let at = |secs| song_at_day(&s, secs, 0.1, FrameRate::F25);
        assert_eq!(at(86_395.0), Some((1, 5.0)));
        assert_eq!(at(86_401.0), Some((1, 11.0)), "a clock that counts on");
        assert_eq!(at(1.0), Some((1, 11.0)));
        assert_eq!(at(6.0), Some((2, 1.0)));
        // Open until the next one begins, not again after it.
        assert_eq!(at(3000.0), None);
        // Just before a song at 00:00:00:00.
        let s = spans(&Show {
            songs: vec![song(1, "23:59:50:00"), song(2, "00:00:00:00")],
            ..Show::default()
        });
        let (id, secs) = song_at_day(&s, 86_399.95, 0.1, FrameRate::F25).unwrap();
        assert!(id == 2 && (secs + 0.05).abs() < 1e-6);
    }

    #[test]
    fn drop_frame_and_overlaps() {
        // Drop-frame labels follow the clock on the wall; non-drop ones fall behind.
        let tc: Timecode = "00:10:00;00".parse().unwrap();
        assert!((tc_secs(tc, FrameRate::F2997Df) - 600.0).abs() < 0.04);
        assert!((tc_secs(tc, FrameRate::F2997Ndf) - 600.6).abs() < 0.04);
        let mut s = show();
        s.songs[3].tc_start = "01:00:20:00".parse().ok();
        assert_eq!(overlaps(&s), [(1, 4)]);
    }
}
