//! The song at a glance: count-in, tempo sections, bars, cues with their
//! streamers and announcements, on one strip over time. Also the short line
//! the setlist shows for each song.

use crate::app_stems::{StemWave, PER_SEC};
use crate::theme;
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use mae_core::show::{Song, TempoMode, MAX_BARS};
use mae_core::tempo::{normalized, Timeline};

/// A song without a length is drawn this far.
const OPEN_BARS: i32 = 64;
const HEIGHT: f32 = 178.0;

use crate::app_edit::mmss;

/// "120 BPM  4/4", or "120-132.5 BPM  4/4, 6/8" when it changes.
pub(crate) fn tempo_line(song: &Song) -> String {
    let t = normalized(song);
    let bpm = |b: f64| format!("{}", (b * 10.0).round() / 10.0);
    let lo = t.iter().map(|t| t.bpm).fold(f64::INFINITY, f64::min);
    let hi = t.iter().map(|t| t.bpm).fold(0.0, f64::max);
    let mut sigs: Vec<String> = Vec::new();
    for s in t.iter().map(|t| format!("{}/{}", t.beats, t.unit)) {
        if !sigs.contains(&s) {
            sigs.push(s);
        }
    }
    let tempo = match (hi - lo).abs() < 0.05 {
        true => format!("{} BPM", bpm(lo)),
        false => format!("{}-{} BPM", bpm(lo), bpm(hi)),
    };
    format!("{tempo}  {}", sigs.join(", "))
}

/// What the setlist shows under a song's title.
pub(crate) fn setlist_line(song: &Song, length: f64, rate: mae_core::show::FrameRate) -> String {
    if song.is_text() {
        return "Text on the conductor screen".into();
    }
    let len = match song.bars {
        0 => "open end".to_string(),
        _ => mmss(length),
    };
    let start = song
        .tc_start
        .map_or("no TC".to_string(), |t| format!("TC {}", t.format(rate)));
    format!("{}  ·  {len}  ·  {start}", tempo_line(song))
}

fn tint(c: Color32, a: f32) -> Color32 {
    let k = |x: u8| (f32::from(x) * a) as u8;
    Color32::from_rgb(k(c.r()), k(c.g()), k(c.b()))
}

/// A label that stays inside `r` (cut off at its right edge).
fn label_in(ui: &Ui, r: Rect, text: &str, color: Color32) {
    if r.width() < 18.0 {
        return;
    }
    let p = ui.painter().with_clip_rect(r.shrink2(Vec2::new(4.0, 0.0)));
    p.text(
        Pos2::new(r.left() + 6.0, r.center().y),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(12.0),
        color,
    );
}

/// Bars between two numbered ticks, so labels stay apart.
fn label_step(px_per_bar: f32) -> i32 {
    [1, 2, 4, 8, 16, 32, 64, 128, 256, 512, 1024]
        .into_iter()
        .find(|n| px_per_bar * *n as f32 >= 34.0)
        .unwrap_or(2048)
}

/// Seconds between two time labels.
fn time_step(px_per_sec: f32) -> f64 {
    [1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0]
        .into_iter()
        .find(|s| px_per_sec * *s as f32 >= 56.0)
        .unwrap_or(1200.0)
}

/// What was done on the strip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum StripAct {
    Nothing,
    /// The cue clicked.
    Cue(usize),
    /// The click dragged against the audio, by seconds.
    Shift(f64),
    /// Clicked where no cue is: listen from here.
    Seek(f64),
    /// A beat of a Free song dragged, by seconds.
    Beat(usize, f64),
}

/// Draw the strip. `now`: where the song is if it is playing; `waves`: the
/// song's audio.
pub(crate) fn strip(
    ui: &mut Ui,
    song: &Song,
    time: &Timeline,
    now: Option<f64>,
    cursor: Option<f64>,
    waves: &[StemWave],
) -> StripAct {
    let width = ui.available_width().max(200.0);
    let sense = match waves.is_empty() {
        true => Sense::click(),
        false => Sense::click_and_drag(),
    };
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(width, HEIGHT), sense);
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(crate::ui_kit::r::M), theme::BG);
    let inner = rect.shrink2(Vec2::new(10.0, 8.0));
    let audio_end = waves
        .iter()
        .map(|w| w.start + w.peaks.len() as f64 / f64::from(PER_SEC))
        .fold(0.0, f64::max);
    let open = song.bars == 0 && audio_end <= 0.0;
    let end = match open {
        true => time
            .beats
            .iter()
            .find(|b| b.bar > OPEN_BARS)
            .map_or(time.end, |b| b.t),
        false if song.bars == 0 => audio_end,
        false => time.end.max(audio_end),
    }
    .max(0.001);
    let x = |t: f64| inner.left() + (t / end).clamp(0.0, 1.0) as f32 * inner.width();
    let first_bar = |bar: i32| time.beats.iter().find(|b| b.bar == bar).map(|b| b.t);
    let song_start = first_bar(1).unwrap_or(0.0);

    // Under everything: the audio.
    if !waves.is_empty() {
        let top = inner.top() + 34.0;
        let bottom = inner.bottom() - 26.0;
        let mid = (top + bottom) / 2.0;
        let half = (bottom - top) / 2.0;
        let cols = inner.width().max(1.0) as usize;
        let ink = tint(theme::ACCENT, 0.32);
        for c in 0..cols {
            let (t0, t1) = (
                end * c as f64 / cols as f64,
                end * (c + 1) as f64 / cols as f64,
            );
            let mut peak = 0f32;
            for w in waves {
                let a = ((t0 - w.start) * f64::from(PER_SEC)).floor().max(0.0) as usize;
                let b = (((t1 - w.start) * f64::from(PER_SEC)).ceil().max(0.0) as usize)
                    .min(w.peaks.len());
                for (lo, hi) in w.peaks.get(a..b).unwrap_or(&[]) {
                    peak = peak.max(hi.abs()).max(lo.abs());
                }
            }
            if peak > 0.0 {
                let h = peak.min(1.0).sqrt() * half;
                let cx = inner.left() + c as f32 + 0.5;
                p.line_segment(
                    [Pos2::new(cx, mid - h), Pos2::new(cx, mid + h)],
                    Stroke::new(1.0, ink),
                );
            }
        }
    }

    // Lane 1: count-in and tempo sections.
    let lane = Rect::from_min_max(inner.min, Pos2::new(inner.right(), inner.top() + 26.0));
    if song_start > 0.0 {
        let r = Rect::from_min_max(
            Pos2::new(x(0.0), lane.top()),
            Pos2::new(x(song_start).max(x(0.0) + 8.0), lane.bottom()),
        );
        p.rect_filled(r, CornerRadius::same(4), theme::LINE);
        let what = match song.spoken_count {
            true => format!("Count-in {} (spoken)", song.count_in),
            false => format!("Count-in {}", song.count_in),
        };
        label_in(ui, r, &what, theme::TEXT);
    }
    let tempo = normalized(song);
    for (i, t) in tempo.iter().enumerate() {
        let Some(a) = first_bar(t.bar as i32) else {
            continue;
        };
        let b = tempo
            .get(i + 1)
            .and_then(|n| first_bar(n.bar as i32))
            .unwrap_or(end)
            .min(end);
        if a >= end {
            continue;
        }
        let r = Rect::from_min_max(
            Pos2::new(x(a) + 1.0, lane.top()),
            Pos2::new(x(b), lane.bottom()),
        );
        let fill = tint(theme::ACCENT, if i % 2 == 0 { 0.42 } else { 0.3 });
        p.rect_filled(r, CornerRadius::same(4), fill);
        let glide = match (t.ramp, tempo.get(i + 1)) {
            (true, Some(n)) => format!(" to {}", (n.bpm * 10.0).round() / 10.0),
            _ => String::new(),
        };
        let bpm = (t.bpm * 10.0).round() / 10.0;
        label_in(
            ui,
            r,
            &format!("{bpm} BPM{glide}  {}/{}", t.beats, t.unit),
            theme::TEXT,
        );
    }

    // Lane 2: the bars.
    let ruler = inner.top() + 34.0;
    let last_bar = match open {
        true => OPEN_BARS,
        false => song.bars.min(MAX_BARS) as i32,
    };
    let px_per_bar = inner.width() / (last_bar.max(1) as f32);
    let step = label_step(px_per_bar);
    for b in time.beats.iter().filter(|b| b.beat == 1 && b.t <= end) {
        let bx = x(b.t);
        let numbered = b.bar >= 1 && (b.bar == 1 || (b.bar - 1) % step == 0);
        let h = if numbered { 10.0 } else { 5.0 };
        let c = if b.bar < 1 { theme::MUTED } else { theme::LINE };
        p.line_segment(
            [Pos2::new(bx, ruler), Pos2::new(bx, ruler + h)],
            Stroke::new(1.0, c),
        );
        if numbered && px_per_bar * step as f32 >= 20.0 {
            p.text(
                Pos2::new(bx + 3.0, ruler + 1.0),
                Align2::LEFT_TOP,
                b.bar.to_string(),
                FontId::proportional(12.0),
                theme::MUTED,
            );
        }
    }
    if open {
        p.text(
            Pos2::new(inner.right(), ruler + 14.0),
            Align2::RIGHT_TOP,
            "until stopped",
            FontId::proportional(12.0),
            theme::MUTED,
        );
    }

    // Lanes 3 and 4: cues with their streamers, and announcements.
    let cue_top = ruler + 30.0;
    let say_row = inner.bottom() - 40.0;
    let streamer_row = say_row - 14.0;
    let beat_before = |t: f64, n: u32| {
        let i = time.beats.iter().position(|b| b.t >= t - 1e-9);
        i.and_then(|i| i.checked_sub(n as usize))
            .and_then(|i| time.beats.get(i))
            .map_or(0.0, |b| b.t)
    };
    let mut rows_end = [f32::MIN; 2];
    let mut hit: Vec<(f32, usize)> = Vec::new();
    for c in time.cues.iter().filter(|c| c.t <= end) {
        let Some(cue) = song.cues.get(c.index) else {
            continue;
        };
        let cx = x(c.t);
        let ink = crate::app_edit::color(&cue.color);
        let ink = if cue.color.is_empty() {
            theme::TEXT
        } else {
            ink
        };
        if cue.streamer {
            let from = x(beat_before(c.t, cue.streamer_beats));
            let sc = mae_view::color(&cue.streamer_color);
            let r = Rect::from_min_max(
                Pos2::new(from, streamer_row),
                Pos2::new(cx, streamer_row + 8.0),
            );
            p.rect_filled(r, CornerRadius::same(3), sc.gamma_multiply(0.8));
        }
        if !cue.audio.is_empty() {
            let r = Rect::from_min_max(
                Pos2::new(x(c.say), say_row),
                Pos2::new(cx.max(x(c.say) + 3.0), say_row + 16.0),
            );
            p.rect_filled(r, CornerRadius::same(3), tint(theme::WARN, 0.45));
            label_in(ui, r, "say", theme::TEXT);
        }
        p.line_segment(
            [Pos2::new(cx, cue_top - 4.0), Pos2::new(cx, say_row + 16.0)],
            Stroke::new(2.0, ink),
        );
        let name = match (cue.number.trim(), cue.text.trim()) {
            ("", "") => format!("Bar {}", cue.bar),
            ("", t) => t.to_string(),
            (n, "") => n.to_string(),
            (n, t) => format!("{n} {t}"),
        };
        let font = FontId::proportional(12.0);
        let w = ui.fonts_mut(|f| f.layout_no_wrap(name.clone(), font.clone(), ink).size().x) + 10.0;
        let row = usize::from(rows_end[0] > cx);
        let row = if row == 1 && rows_end[1] > cx { 0 } else { row };
        rows_end[row] = cx + w;
        let y = cue_top + row as f32 * 18.0;
        let flag = Rect::from_min_size(Pos2::new(cx, y), Vec2::new(w, 16.0));
        p.rect_filled(flag, CornerRadius::same(3), tint(ink, 0.35));
        p.text(
            Pos2::new(cx + 5.0, y + 8.0),
            Align2::LEFT_CENTER,
            name,
            font,
            theme::TEXT,
        );
        hit.push((cx, c.index));
    }

    // Lane 5: the time.
    let axis = inner.bottom() - 12.0;
    let px_per_sec = inner.width() / end as f32;
    let ts = time_step(px_per_sec);
    let mut t = 0.0;
    while t <= end + 1e-6 {
        p.text(
            Pos2::new(x(t), axis),
            if t == 0.0 {
                Align2::LEFT_CENTER
            } else {
                Align2::CENTER_CENTER
            },
            mmss(t),
            FontId::proportional(12.0),
            theme::MUTED,
        );
        t += ts;
    }
    if !open {
        p.text(
            Pos2::new(inner.right(), axis),
            Align2::RIGHT_CENTER,
            mmss(end),
            FontId::proportional(12.0),
            theme::TEXT,
        );
    }

    if let Some(c) = cursor.filter(|c| *c >= 0.0 && *c <= end) {
        let cx = x(c);
        p.line_segment(
            [Pos2::new(cx, inner.top()), Pos2::new(cx, inner.bottom())],
            Stroke::new(1.0, theme::MUTED),
        );
    }
    if let Some(n) = now.filter(|n| *n >= 0.0 && *n <= end) {
        let nx = x(n);
        p.line_segment(
            [Pos2::new(nx, inner.top()), Pos2::new(nx, inner.bottom())],
            Stroke::new(2.0, theme::OK),
        );
    }

    let near = |pos: Pos2| {
        hit.iter()
            .filter(|(hx, _)| {
                (pos.x - hx).abs() <= 6.0
                    || (pos.x >= *hx
                        && pos.x <= hx + 40.0
                        && pos.y >= cue_top - 4.0
                        && pos.y <= cue_top + 34.0)
            })
            .min_by(|a, b| (pos.x - a.0).abs().total_cmp(&(pos.x - b.0).abs()))
            .map(|(_, i)| *i)
    };
    let hovered = resp.hover_pos().and_then(near);
    let clicked = match resp.clicked() {
        true => resp.interact_pointer_pos().and_then(near),
        false => None,
    };
    if clicked.is_none() && resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = f64::from((pos.x - inner.left()) / inner.width().max(1.0)) * end;
            return StripAct::Seek(t.clamp(0.0, end));
        }
    }
    // In Free, a drag that starts on a beat moves that beat.
    let grab = resp.id.with("beat");
    if resp.drag_started() {
        let near = match song.mode {
            TempoMode::Free => resp.interact_pointer_pos().and_then(|pos| {
                song.beats
                    .iter()
                    .enumerate()
                    .map(|(i, b)| (i, (x(time.audio + b) - pos.x).abs()))
                    .filter(|(_, d)| *d < 4.0)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(i, _)| i)
            }),
            TempoMode::Grid => None,
        };
        ui.data_mut(|d| d.insert_temp(grab, near));
    }
    let held = ui.data(|d| d.get_temp::<Option<usize>>(grab)).flatten();
    let dragged = resp.drag_delta().x;
    if dragged != 0.0 && resp.dragged() {
        let secs = f64::from(dragged) * end / f64::from(inner.width().max(1.0));
        return match held {
            Some(i) => StripAct::Beat(i, secs),
            None => StripAct::Shift(secs),
        };
    }
    if hovered.is_none() && !waves.is_empty() {
        resp = resp.on_hover_text(match song.mode {
            TempoMode::Grid => "Click: listen from here. Drag: move the click against the audio",
            TempoMode::Free => {
                "Click: listen from here. Drag a beat line: move that beat. \
                                Drag elsewhere: move all beats"
            }
        });
    }
    if let Some(cue) = hovered.and_then(|i| song.cues.get(i)) {
        resp.on_hover_ui_at_pointer(|ui| {
            ui.label(egui::RichText::new(format!("Bar {} beat {}", cue.bar, cue.beat)).strong());
            if !cue.text.is_empty() {
                ui.label(&cue.text);
            }
            if cue.streamer {
                ui.label(format!("Streamer {} beats before", cue.streamer_beats));
            }
            if !cue.audio.is_empty() {
                ui.label(format!("Announcement {} beats before", cue.lead_beats));
            }
            ui.label(
                egui::RichText::new("Click to edit")
                    .small()
                    .color(theme::MUTED),
            );
        });
    }
    clicked.map_or(StripAct::Nothing, StripAct::Cue)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mae_core::show::Tempo;

    #[test]
    fn lines_say_tempo_length_and_start() {
        let mut s = Song {
            bars: 16,
            ..Song::default()
        };
        assert_eq!(tempo_line(&s), "120 BPM  4/4");
        s.tempo.push(Tempo {
            bar: 9,
            bpm: 132.5,
            beats: 6,
            unit: 8,
            ramp: false,
        });
        assert_eq!(tempo_line(&s), "120-132.5 BPM  4/4, 6/8");
        let rate = mae_core::show::FrameRate::default();
        assert!(setlist_line(&s, 33.0, rate).ends_with("·  0:33  ·  no TC"));
        s.bars = 0;
        assert!(setlist_line(&s, 33.0, rate).contains("open end"));
        assert_eq!(label_step(40.0), 1);
        assert_eq!(label_step(5.0), 8);
        assert_eq!(time_step(1.0), 60.0);
    }
}
