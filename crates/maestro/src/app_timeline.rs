//! The song at a glance: tempo, bars, the audio, cues with their streamers
//! and announcements, on one strip over time, to be zoomed into. Also the
//! short line the setlist shows for each song.

use crate::app_edit::mmss;
use crate::app_stems::{StemWave, PER_SEC};
use crate::look::tint;
use crate::theme::{self, BRAND};
use crate::ui_buttons::{icon_only, paint, Icon};
use crate::ui_kit::{c, mix};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontId, Mesh, Painter, Rect, Sense, Shape, Stroke,
    Ui,
};
use mae_core::show::{Song, TempoMode};
use mae_core::tempo::{normalized, Beat, Timeline};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// A song without a length is drawn this far.
const OPEN_BARS: i32 = 64;
const HEIGHT: f32 = 214.0;
/// Below it: which part of the song is shown.
const OVERVIEW: f32 = 12.0;
/// The shortest part shown.
const MIN_SPAN: f64 = 2.0;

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

/// What the setlist shows under a song's title, and its length.
pub(crate) fn setlist_line(
    song: &Song,
    length: f64,
    rate: mae_core::show::FrameRate,
) -> (String, String) {
    if song.is_text() {
        return ("Text on the conductor screen".into(), String::new());
    }
    let len = match song.bars {
        0 if length >= mae_core::tempo::OPEN_END => "open end".to_string(),
        _ => mmss(length),
    };
    let start = song
        .tc_start
        .map_or("no TC".to_string(), |t| format!("TC {}", t.format(rate)));
    // The start first: it must never be cut off.
    (format!("{start}  ·  {}", tempo_line(song)), len)
}

/// Which part of the song the strip shows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct View {
    /// Seconds.
    pub start: f64,
    /// 0: all of it.
    pub span: f64,
}

impl View {
    /// What is shown of a song that lasts `end`.
    fn of(self, end: f64) -> (f64, f64) {
        let span = match self.span > 0.0 {
            true => self.span.clamp(MIN_SPAN.min(end), end),
            false => end,
        };
        let start = self.start.clamp(0.0, end - span);
        (start, start + span)
    }

    fn zoomed(self, end: f64) -> bool {
        self.span > 0.0 && self.span < end - 1e-6
    }

    /// `by` times as close; what is at `at` stays where it is.
    fn zoom(&mut self, by: f64, at: f64, end: f64) {
        let (a, b) = self.of(end);
        let span = ((b - a) / by).max(MIN_SPAN.min(end));
        if span >= end {
            *self = View::default();
            return;
        }
        let part = ((at - a) / (b - a)).clamp(0.0, 1.0);
        self.span = span;
        self.start = (at - part * span).clamp(0.0, end - span);
    }

    fn pan(&mut self, by: f64, end: f64) {
        let (a, b) = self.of(end);
        if self.zoomed(end) {
            self.start = (a + by).clamp(0.0, end - (b - a));
        }
    }
}

/// Closer, wider, all of it.
pub(crate) fn zoom_buttons(
    ui: &mut Ui,
    view: &mut View,
    song: &Song,
    time: &Timeline,
    waves: &[StemWave],
    at: Option<f64>,
) {
    let (end, _) = length(song, time, waves);
    let (a, b) = view.of(end);
    let at = at.filter(|t| (a..=b).contains(t)).unwrap_or((a + b) / 2.0);
    let zoomed = view.zoomed(end);
    let small = |i, t| icon_only(i, t).quiet().small();
    // Right to left.
    if ui
        .add_enabled(zoomed, small(Icon::Move, "Show the whole song"))
        .clicked()
    {
        *view = View::default();
    }
    if ui.add(small(Icon::Plus, "Zoom in")).clicked() {
        view.zoom(2.0, at, end);
    }
    if ui
        .add_enabled(zoomed, small(Icon::Minus, "Zoom out"))
        .clicked()
    {
        view.zoom(0.5, at, end);
    }
}

/// Where the strip ends, and whether the song is open.
fn length(song: &Song, time: &Timeline, waves: &[StemWave]) -> (f64, bool) {
    let audio_end = waves
        .iter()
        .map(|w| w.start + w.peaks.len() as f64 / f64::from(PER_SEC))
        .fold(0.0, f64::max);
    let open = song.bars == 0 && audio_end <= 0.0;
    let end = match open {
        true => time.beats[..]
            .get(time.beats.partition_point(|b| b.bar <= OPEN_BARS))
            .map_or(time.end, |b| b.t),
        false if song.bars == 0 => audio_end,
        false => time.end.max(audio_end),
    };
    (end.max(0.001), open)
}

/// A label that stays inside `r` (cut off at its right edge).
fn label_in(p: &Painter, r: Rect, text: &str, color: Color32) {
    if r.width() < 18.0 {
        return;
    }
    p.with_clip_rect(r.shrink2(vec2(2.0, 0.0)).intersect(p.clip_rect()))
        .text(
            pos2(r.left() + 6.0, r.center().y),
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

/// A bar of the waveform and the gap after it, in points.
const COL: f32 = 3.0;

/// The loudest point in each of `n` columns from `v0` to `v1`. Worked out
/// again only when something of it changed: a long song has many of them.
fn columns(ui: &Ui, waves: &[StemWave], v0: f64, v1: f64, n: usize) -> Arc<Vec<f32>> {
    let mut h = std::hash::DefaultHasher::new();
    (v0.to_bits(), v1.to_bits(), n).hash(&mut h);
    for w in waves {
        (
            Arc::as_ptr(&w.peaks) as usize,
            w.peaks.len(),
            w.start.to_bits(),
        )
            .hash(&mut h);
    }
    let key = h.finish();
    let id = ui.scope_id().with("wave columns");
    if let Some((k, v)) = ui.data(|d| d.get_temp::<(u64, Arc<Vec<f32>>)>(id)) {
        if k == key {
            return v;
        }
    }
    let per = f64::from(PER_SEC);
    let at = |i: usize| v0 + (v1 - v0) * i as f64 / n as f64;
    let v: Vec<f32> = (0..n)
        .map(|i| {
            let mut peak = 0f32;
            for w in waves {
                let a = ((at(i) - w.start) * per).floor().max(0.0) as usize;
                let b = (((at(i + 1) - w.start) * per).ceil().max(0.0) as usize).min(w.peaks.len());
                for (lo, hi) in w.peaks.get(a..b).unwrap_or(&[]) {
                    peak = peak.max(hi.abs()).max(lo.abs());
                }
            }
            peak.min(1.0)
        })
        .collect();
    let v = Arc::new(v);
    ui.data_mut(|d| d.insert_temp(id, (key, v.clone())));
    v
}

/// The lanes of the strip, from top to bottom.
struct Lanes {
    tempo: Rect,
    ruler: Rect,
    /// Audio, with the cues on it.
    body: Rect,
    say: Rect,
    time: Rect,
}

impl Lanes {
    fn new(r: Rect) -> Lanes {
        let lane = |top: f32, h: f32| {
            Rect::from_min_max(
                pos2(r.left(), r.top() + top),
                pos2(r.right(), r.top() + top + h),
            )
        };
        Lanes {
            tempo: lane(0.0, 34.0),
            ruler: lane(36.0, 18.0),
            body: lane(54.0, 118.0),
            say: lane(154.0, 18.0),
            time: lane(174.0, 20.0),
        }
    }
}

/// Seconds to points: `v0..v1` over the width of `r`.
#[derive(Clone, Copy)]
struct Scale {
    left: f32,
    width: f32,
    v0: f64,
    v1: f64,
}

impl Scale {
    fn x(&self, t: f64) -> f32 {
        let k = (t - self.v0) / (self.v1 - self.v0);
        // Far outside is far enough.
        self.left + k.clamp(-1.0, 2.0) as f32 * self.width
    }
    fn t(&self, x: f32) -> f64 {
        self.v0 + f64::from((x - self.left) / self.width.max(1.0)) * (self.v1 - self.v0)
    }
    fn secs(&self, px: f32) -> f64 {
        f64::from(px / self.width.max(1.0)) * (self.v1 - self.v0)
    }
    fn px_per_sec(&self) -> f32 {
        self.width / (self.v1 - self.v0) as f32
    }
}

fn quad(m: &mut Mesh, r: Rect, color: Color32) {
    m.add_colored_rect(r, color);
}

/// The tempo as a line: flat, a step at a change, a slope while it glides.
fn tempo_lane(p: &Painter, r: Rect, s: Scale, song: &Song, time: &Timeline, end: f64) {
    let tempo = normalized(song);
    let bar_at = |bar: u32| {
        time.beats
            .get(time.beats.partition_point(|b| b.bar < bar as i32))
            .map(|b| b.t)
    };
    let (mut lo, mut hi) = (f64::INFINITY, 0f64);
    for b in time.beats.iter().filter(|b| b.t <= end) {
        (lo, hi) = (lo.min(b.bpm), hi.max(b.bpm));
    }
    let level = |bpm: f64| {
        let k = match hi - lo > 0.05 {
            true => ((bpm - lo) / (hi - lo)) as f32,
            // Above its words.
            false => 0.95,
        };
        r.bottom() - 4.0 - k * (r.height() - 8.0)
    };
    let mut fill = Mesh::default();
    let under = tint(0.17);
    for (i, t) in tempo.iter().enumerate() {
        let Some(a) = bar_at(t.bar).filter(|a| *a < end) else {
            continue;
        };
        let next = tempo.get(i + 1);
        let b = next.and_then(|n| bar_at(n.bar)).unwrap_or(end).min(end);
        if b < s.v0 || a > s.v1 {
            continue;
        }
        let from = time.beats.partition_point(|x| x.t < a.max(s.v0) - 1e-9);
        let to = time.beats.partition_point(|x| x.t < b.min(s.v1) - 1e-9);
        let beats: &[Beat] = time.beats.get(from..to).unwrap_or(&[]);
        let every = (beats.len() / (s.width as usize / 2).max(1)).max(1);
        let first = beats.first().map_or(t.bpm, |b| b.bpm);
        let mut line = vec![pos2(s.x(a.max(s.v0)), level(first))];
        line.extend(
            beats
                .iter()
                .step_by(every)
                .map(|b| pos2(s.x(b.t), level(b.bpm))),
        );
        let last = match (t.ramp, next, song.mode) {
            (true, Some(n), TempoMode::Grid) if b <= s.v1 => n.bpm,
            _ => beats.last().map_or(t.bpm, |b| b.bpm),
        };
        line.push(pos2(s.x(b.min(s.v1)), level(last)));
        for w in line.windows(2) {
            let n = fill.vertices.len() as u32;
            for q in [
                w[0],
                w[1],
                pos2(w[1].x, r.bottom()),
                pos2(w[0].x, r.bottom()),
            ] {
                fill.colored_vertex(q, under);
            }
            fill.add_triangle(n, n + 1, n + 2);
            fill.add_triangle(n, n + 2, n + 3);
        }
        p.add(Shape::mesh(std::mem::take(&mut fill)));
        p.add(Shape::line(line, Stroke::new(1.5, BRAND)));
        if i > 0 && a >= s.v0 {
            p.vline(
                s.x(a),
                r.y_range(),
                Stroke::new(1.0, mix(c::BG0, BRAND, 0.5)),
            );
        }
        let glide = match (t.ramp, next) {
            (true, Some(n)) => format!(" to {}", (n.bpm * 10.0).round() / 10.0),
            _ => String::new(),
        };
        let bpm = (t.bpm * 10.0).round() / 10.0;
        // The words stay in sight while their section is.
        let place = Rect::from_min_max(
            pos2(s.x(a.max(s.v0)), r.top()),
            pos2(s.x(b.min(s.v1)), r.bottom()),
        );
        label_in(
            p,
            place,
            &format!("{bpm} BPM{glide}  {}/{}", t.beats, t.unit),
            c::TEXT_STRONG,
        );
    }
}

/// Bars and beats: a tall stroke on each first beat, short ones between.
fn ruler(p: &Painter, l: &Lanes, s: Scale, time: &Timeline, open: bool, end: f64) {
    let from = time.beats.partition_point(|b| b.t < s.v0 - 1e-6);
    let to = time.beats.partition_point(|b| b.t <= s.v1.min(end) + 1e-6);
    let beats = time.beats.get(from..to).unwrap_or(&[]);
    let (Some(a), Some(z)) = (beats.first(), beats.last()) else {
        return;
    };
    let secs = (z.t - a.t).max(0.001) as f32;
    let px_beat = secs * s.px_per_sec() / beats.len().max(1) as f32;
    let px_bar = secs * s.px_per_sec() / (z.bar - a.bar + 1).max(1) as f32;
    let step = label_step(px_bar);
    let r = l.ruler;
    let mut m = Mesh::default();
    let mut last = f32::MIN;
    for b in beats {
        let x = s.x(b.t);
        if b.beat != 1 {
            if px_beat >= 6.0 {
                quad(
                    &mut m,
                    Rect::from_min_max(pos2(x - 0.5, r.bottom() - 4.0), pos2(x + 0.5, r.bottom())),
                    c::LINE_STRONG,
                );
            }
            if px_beat >= 14.0 {
                quad(
                    &mut m,
                    Rect::from_min_max(pos2(x - 0.5, l.body.top()), pos2(x + 0.5, l.body.bottom())),
                    c::BG2,
                );
            }
            continue;
        }
        let numbered = b.bar >= 1 && (b.bar == 1 || (b.bar - 1) % step == 0);
        if !numbered && x - last < 3.0 {
            continue;
        }
        last = x;
        let h = if numbered { r.height() } else { 7.0 };
        let ink = if numbered { c::OFF } else { c::LINE_STRONG };
        quad(
            &mut m,
            Rect::from_min_max(pos2(x - 0.5, r.bottom() - h), pos2(x + 0.5, r.bottom())),
            ink,
        );
        if px_bar >= 12.0 || numbered {
            quad(
                &mut m,
                Rect::from_min_max(pos2(x - 0.5, l.body.top()), pos2(x + 0.5, l.body.bottom())),
                c::LINE,
            );
        }
        if numbered {
            p.text(
                pos2(x + 4.0, r.top()),
                Align2::LEFT_TOP,
                b.bar.to_string(),
                FontId::proportional(12.0),
                c::TEXT2,
            );
        }
    }
    p.add(Shape::mesh(m));
    if open && s.v1 >= end - 1e-6 {
        p.text(
            pos2(r.right() - 4.0, l.body.center().y),
            Align2::RIGHT_CENTER,
            "until stopped",
            FontId::proportional(12.0),
            c::TEXT2,
        );
    }
}

/// The audio as a row of strokes; what was played already is brighter.
fn waveform(ui: &Ui, p: &Painter, r: Rect, s: Scale, waves: &[StemWave], now: Option<f64>) {
    let n = (r.width() / COL).max(1.0) as usize;
    let cols = columns(ui, waves, s.v0, s.v1, n);
    let played = now.map_or(f32::MIN, |t| s.x(t));
    let (dim, bright) = (tint(0.42), tint(0.85));
    let (mid, half) = (r.center().y, r.height() / 2.0 - 2.0);
    let mut m = Mesh::default();
    m.reserve_triangles(n * 2);
    m.reserve_vertices(n * 4);
    for (i, peak) in cols.iter().enumerate() {
        let x = r.left() + i as f32 * COL;
        let h = (peak.sqrt() * half).max(0.5);
        quad(
            &mut m,
            Rect::from_min_max(pos2(x, mid - h), pos2(x + COL - 1.0, mid + h)),
            if x < played { bright } else { dim },
        );
    }
    p.add(Shape::mesh(m));
}

/// A line over the whole height with a small flag on top.
fn needle(p: &Painter, x: f32, r: Rect, width: f32, color: Color32) {
    p.vline(x, r.y_range(), Stroke::new(width, color));
    p.add(Shape::convex_polygon(
        vec![
            pos2(x - 5.0, r.top()),
            pos2(x + 5.0, r.top()),
            pos2(x, r.top() + 7.0),
        ],
        color,
        Stroke::NONE,
    ));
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
    view: &mut View,
) -> StripAct {
    let width = ui.available_width().max(200.0);
    let sense = match waves.is_empty() {
        true => Sense::click(),
        false => Sense::click_and_drag(),
    };
    let (rect, mut resp) = ui.allocate_exact_size(vec2(width, HEIGHT), sense);
    ui.painter()
        .rect_filled(rect, CornerRadius::same(crate::ui_kit::r::M), c::BG0);
    let inner = rect.shrink2(vec2(10.0, 8.0));
    let p = ui.painter_at(rect.shrink2(vec2(4.0, 2.0)));
    let (end, open) = length(song, time, waves);

    // Zoom at the pointer, pan; follow what plays.
    if resp.hovered() {
        let (zoom, pan) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta().x));
        let (v0, v1) = view.of(end);
        let s = Scale {
            left: inner.left(),
            width: inner.width(),
            v0,
            v1,
        };
        if zoom != 1.0 {
            let at = resp.hover_pos().map_or((v0 + v1) / 2.0, |q| s.t(q.x));
            view.zoom(f64::from(zoom), at.clamp(0.0, end), end);
        } else if pan != 0.0 {
            view.pan(-s.secs(pan), end);
        }
    }
    if let Some(n) = now.filter(|_| view.zoomed(end) && !resp.dragged()) {
        let (v0, v1) = view.of(end);
        if n < v0 || n > v0 + (v1 - v0) * 0.92 {
            view.start = (n - (v1 - v0) * 0.08).clamp(0.0, end - (v1 - v0));
        }
    }
    let (v0, v1) = view.of(end);
    let s = Scale {
        left: inner.left(),
        width: inner.width(),
        v0,
        v1,
    };
    let l = Lanes::new(inner);
    let first = time.beats.partition_point(|b| b.bar < 1);
    let song_start = time.beats.get(first).map_or(0.0, |b| b.t);

    p.rect_filled(l.body, CornerRadius::ZERO, c::BG1);
    ruler(&p, &l, s, time, open, end);
    if !waves.is_empty() {
        waveform(ui, &p, l.body, s, waves, now);
    }

    // Before bar 1: the count-in, and the audio that comes before.
    if song_start > v0 {
        let r = Rect::from_min_max(
            pos2(s.x(0.0).max(inner.left()), l.tempo.top()),
            pos2(s.x(song_start), l.tempo.bottom()),
        );
        p.rect_filled(r, CornerRadius::ZERO, c::BG3);
        let what = match (song.count_in, song.spoken_count) {
            (0, _) => "Before bar 1".to_string(),
            (n, true) => format!("Count-in {n} (spoken)"),
            (n, false) => format!("Count-in {n}"),
        };
        label_in(&p, r, &what, c::TEXT);
    }
    tempo_lane(&p, l.tempo, s, song, time, end);

    // Cues with their streamers, and announcements.
    let streamer_y = l.say.top() - 14.0;
    let beat_before = |t: f64, n: u32| {
        let i = time.beats.partition_point(|b| b.t < t - 1e-9);
        i.checked_sub(n as usize)
            .and_then(|i| time.beats.get(i))
            .map_or(0.0, |b| b.t)
    };
    let mut rows_end = [f32::MIN; 2];
    let mut hit: Vec<(f32, usize)> = Vec::new();
    for cue_at in time.cues.iter().filter(|q| q.t <= end) {
        let Some(cue) = song.cues.get(cue_at.index) else {
            continue;
        };
        let cx = s.x(cue_at.t);
        let ink = match cue.color.is_empty() {
            true => c::TEXT_STRONG,
            false => crate::app_edit::color(&cue.color),
        };
        if cue.streamer {
            // It grows into the cue, as on the screen.
            let from = s.x(beat_before(cue_at.t, cue.streamer_beats));
            let sc = mix(c::BG0, mae_view::color(&cue.streamer_color), 0.8);
            p.add(Shape::convex_polygon(
                vec![
                    pos2(from, streamer_y + 10.0),
                    pos2(cx, streamer_y),
                    pos2(cx, streamer_y + 10.0),
                ],
                sc,
                Stroke::NONE,
            ));
        }
        if !cue.audio.is_empty() {
            let a = s.x(cue_at.say);
            let r = Rect::from_min_max(pos2(a, l.say.top()), pos2(cx.max(a + 3.0), l.say.bottom()));
            p.rect_filled(r, CornerRadius::ZERO, SAY);
            if r.width() >= 18.0 {
                let icon = Rect::from_center_size(pos2(a + 9.0, r.center().y), vec2(10.0, 10.0));
                paint(&p, icon, Icon::Sound, c::INK);
            }
        }
        p.line_segment(
            [pos2(cx, l.body.top()), pos2(cx, l.say.bottom())],
            Stroke::new(2.0, ink),
        );
        let name = match (cue.number.trim(), cue.text.trim()) {
            ("", "") => format!("Bar {}", cue.bar),
            ("", t) => t.to_string(),
            (n, "") => n.to_string(),
            (n, t) => format!("{n} {t}"),
        };
        let galley = p.layout_no_wrap(name, FontId::proportional(12.0), c::TEXT_STRONG);
        let w = galley.size().x + 14.0;
        let row = usize::from(rows_end[0] > cx);
        let row = if row == 1 && rows_end[1] > cx { 0 } else { row };
        rows_end[row] = cx + w;
        let flag = Rect::from_min_size(
            pos2(cx, l.body.top() + 2.0 + row as f32 * 20.0),
            vec2(w, 18.0),
        );
        if flag.right() < rect.left() || cx > rect.right() {
            continue;
        }
        p.rect_filled(flag, CornerRadius::ZERO, mix(c::BG3, ink, 0.22));
        p.rect_filled(
            Rect::from_min_size(flag.min, vec2(4.0, 18.0)),
            CornerRadius::ZERO,
            ink,
        );
        p.galley(
            pos2(cx + 9.0, flag.center().y - galley.size().y / 2.0),
            galley,
            c::TEXT_STRONG,
        );
        hit.push((cx, cue_at.index));
    }

    // The time.
    let axis = l.time.center().y;
    let ts = time_step(s.px_per_sec());
    let last = match v1 >= end - 1e-6 && !open {
        true => {
            let r = p.text(
                pos2(inner.right(), axis),
                Align2::RIGHT_CENTER,
                mmss(end),
                FontId::proportional(12.0),
                c::TEXT_STRONG,
            );
            r.left() - 8.0
        }
        false => inner.right() + 4.0,
    };
    let mut t = (v0 / ts).ceil() * ts;
    while t <= v1 + 1e-6 {
        let at = if s.x(t) - inner.left() < 14.0 {
            Align2::LEFT_CENTER
        } else {
            Align2::CENTER_CENTER
        };
        if s.x(t) + 16.0 < last {
            p.text(
                pos2(s.x(t), axis),
                at,
                mmss(t),
                FontId::proportional(12.0),
                c::TEXT2,
            );
        }
        t += ts;
    }

    let tall = Rect::from_min_max(inner.min, pos2(inner.right(), l.say.bottom()));
    if let Some(q) = cursor.filter(|q| (v0..=v1).contains(q)) {
        needle(&p, s.x(q), tall, 1.0, BRAND);
    }
    if let Some(n) = now.filter(|n| (v0..=v1).contains(n)) {
        needle(&p, s.x(n), tall, 2.0, c::TEXT_STRONG);
    }
    overview(ui, view, end, now);

    let flags = l.body.top()..=l.body.top() + 42.0;
    let near = |pos: egui::Pos2| {
        hit.iter()
            .filter(|(hx, _)| {
                (pos.x - hx).abs() <= 6.0
                    || (pos.x >= *hx && pos.x <= hx + 40.0 && flags.contains(&pos.y))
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
            return StripAct::Seek(s.t(pos.x).clamp(0.0, end));
        }
    }
    // In Free, a drag that starts on a beat moves that beat.
    let grab = resp.id.with("beat");
    if resp.drag_started() {
        // Where the button went down, not where the drag was noticed.
        let from = ui.input(|i| i.pointer.press_origin());
        let near = match song.mode {
            TempoMode::Free => from.and_then(|pos| {
                song.beats
                    .iter()
                    .enumerate()
                    .map(|(i, b)| (i, (s.x(time.audio + b) - pos.x).abs()))
                    .filter(|(_, d)| *d < 5.0)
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
        return match held {
            Some(i) => StripAct::Beat(i, s.secs(dragged)),
            None => StripAct::Shift(s.secs(dragged)),
        };
    }
    if hovered.is_none() && !waves.is_empty() {
        resp = resp.on_hover_text(match song.mode {
            TempoMode::Grid => {
                "Click: listen from here. Drag: move the click against the audio. \
                 Cmd/Ctrl + wheel: zoom"
            }
            TempoMode::Free => {
                "Click: listen from here. Drag a beat line: move that beat. \
                 Drag elsewhere: move all beats. Cmd/Ctrl + wheel: zoom"
            }
        });
    }
    if let Some(cue) = hovered.and_then(|i| song.cues.get(i)) {
        resp.on_hover_ui_at_pointer(|ui| {
            ui.label(crate::ui_kit::strong(format!(
                "Bar {} beat {}",
                cue.bar, cue.beat
            )));
            if !cue.text.is_empty() {
                ui.label(&cue.text);
            }
            if cue.streamer {
                ui.label(format!("Streamer {} beats before", cue.streamer_beats));
            }
            if !cue.audio.is_empty() {
                ui.label(format!("Announcement {} beats before", cue.lead_beats));
            }
            ui.label(crate::ui_kit::meta("Click to edit"));
        });
    }
    clicked.map_or(StripAct::Nothing, StripAct::Cue)
}

/// Announcements on the strip.
pub(crate) const SAY: Color32 = c::TEXT2;

/// Which part is shown, to be dragged; empty while all of it is.
fn overview(ui: &mut Ui, view: &mut View, end: f64, now: Option<f64>) {
    let w = ui.available_width().max(200.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, OVERVIEW), Sense::click_and_drag());
    if !view.zoomed(end) {
        return;
    }
    let r = Rect::from_center_size(rect.center(), vec2(rect.width() - 20.0, 6.0));
    let x = |t: f64| r.left() + (t / end).clamp(0.0, 1.0) as f32 * r.width();
    if resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let at = f64::from((pos.x - r.left()) / r.width().max(1.0)) * end;
            let (a, b) = view.of(end);
            view.start = (at - (b - a) / 2.0).clamp(0.0, end - (b - a));
        }
    }
    let (a, b) = view.of(end);
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::ZERO, c::BG3);
    let part = Rect::from_min_max(pos2(x(a), r.top()), pos2(x(b).max(x(a) + 6.0), r.bottom()));
    p.rect_filled(part, CornerRadius::ZERO, BRAND);
    if let Some(n) = now {
        p.vline(x(n), rect.y_range(), Stroke::new(1.0, theme::TEXT));
    }
    resp.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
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
        let (line, len) = setlist_line(&s, 33.0, rate);
        assert!(line.starts_with("no TC  ·  120") && len == "0:33");
        s.bars = 0;
        assert!(setlist_line(&s, 1800.5, rate).1.contains("open end"));
        assert_eq!(
            setlist_line(&s, 33.0, rate).1,
            "0:33",
            "ends with its audio"
        );
        assert_eq!(label_step(40.0), 1);
        assert_eq!(label_step(5.0), 8);
        assert_eq!(time_step(1.0), 60.0);
    }

    #[test]
    fn zooming_keeps_the_place_under_the_pointer() {
        let mut v = View::default();
        assert_eq!(v.of(100.0), (0.0, 100.0));
        v.zoom(4.0, 40.0, 100.0);
        assert_eq!(v.of(100.0), (30.0, 55.0));
        v.pan(1000.0, 100.0);
        assert_eq!(v.of(100.0), (75.0, 100.0));
        // The song got shorter meanwhile.
        assert_eq!(v.of(10.0), (0.0, 10.0));
        v.zoom(0.1, 80.0, 100.0);
        assert_eq!(v, View::default());
        // Never closer than two seconds, and no trouble with a short song.
        v.zoom(1e9, 0.0, 100.0);
        assert_eq!(v.of(100.0), (0.0, 2.0));
        assert_eq!(v.of(0.001), (0.0, 0.001));
    }
}
