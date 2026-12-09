//! Drawing a [`Scene`]: rows whose heights follow the sizes of the parts.

use crate::scene::Scene;
use crate::{ACCENT_BEAT, BEAT, BG, DIM, MUTED, TEXT};
use egui::{pos2, vec2, Align2, Color32, FontFamily, FontId, Painter, Rect, Stroke};
use mae_core::show::{Layout, Size};

/// Screens narrower than this (4:3, 5:4) get rows instead of two columns.
const WIDE: f32 = 1.5;

fn mmss(secs: f64) -> String {
    let s = secs.max(0.0).ceil() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// Text as large as fits into `r`.
fn text(p: &Painter, r: Rect, align: Align2, t: &str, color: Color32, mono: bool) {
    let r = r.shrink2(vec2(r.height() * 0.08, 0.0));
    if t.is_empty() || r.width() < 2.0 || r.height() < 2.0 {
        return;
    }
    let family = if mono {
        FontFamily::Monospace
    } else {
        FontFamily::Proportional
    };
    let mut size = r.height() * 0.78;
    let wide = p.layout_no_wrap(t.to_string(), FontId::new(size, family.clone()), color);
    if wide.size().x > r.width() {
        size *= r.width() / wide.size().x;
    }
    p.text(
        align.pos_in_rect(&r),
        align,
        t,
        FontId::new(size.max(1.0), family),
        color,
    );
}

/// Splits `r` into rows, heights by weight.
fn rows<const N: usize>(r: Rect, weights: [f32; N], gap: f32) -> [Rect; N] {
    let used = weights.iter().filter(|w| **w > 0.0).count().max(1) as f32;
    let total: f32 = weights.iter().sum::<f32>().max(0.001);
    let unit = (r.height() - gap * (used - 1.0)).max(0.0) / total;
    let mut y = r.top();
    weights.map(|w| {
        let h = w * unit;
        let row = Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), h));
        if w > 0.0 {
            y += h + gap;
        }
        row
    })
}

pub fn paint(p: &Painter, r: Rect, s: &Scene) {
    p.rect_filled(r, 0.0, BG);
    let sc = &s.screen;
    let gap = r.height() * 0.025;
    let inner = r.shrink(r.height() * 0.03);
    let header = sc
        .title
        .weight()
        .max(sc.tempo.weight())
        .max(sc.time_left.weight());
    let layout = match sc.layout {
        Layout::Split if r.width() / r.height().max(1.0) < WIDE => Layout::Stack,
        l => l,
    };
    let big = if layout == Layout::Beat { 2.0 } else { 1.0 };
    let position = sc.position.weight().max(sc.beats.weight() * 0.7) * big;
    let cues = match layout {
        Layout::Beat => sc.cue.weight().max(sc.next.weight()),
        _ => sc.cue.weight() + sc.next.weight(),
    };
    let [head, middle, streamer, song] = match layout {
        Layout::Split => rows(
            inner,
            [
                header,
                position.max(cues),
                sc.streamer.weight(),
                sc.song_bar.weight() * 0.4,
            ],
            gap,
        ),
        Layout::Stack | Layout::Beat => {
            let [h, pos, cue, st, so] = rows(
                inner,
                [
                    header,
                    position,
                    cues,
                    sc.streamer.weight(),
                    sc.song_bar.weight() * 0.4,
                ],
                gap,
            );
            paint_cues(p, cue, s, layout == Layout::Beat, gap);
            paint_position(p, pos, s, gap);
            [h, Rect::NOTHING, st, so]
        }
    };
    if layout == Layout::Split {
        let left = Rect::from_min_max(
            middle.min,
            pos2(middle.center().x - gap / 2.0, middle.max.y),
        );
        let right = Rect::from_min_max(
            pos2(middle.center().x + gap / 2.0, middle.min.y),
            middle.max,
        );
        paint_position(p, left, s, gap);
        paint_cues(p, right, s, false, gap);
    }
    paint_header(p, head, s);
    if sc.streamer != Size::Off {
        paint_streamer(p, streamer, s);
    }
    if sc.song_bar != Size::Off {
        paint_song_bar(p, song, s);
    }
    if let (Some(n), true) = (s.count_in, sc.count_in != Size::Off) {
        let area = Rect::from_min_max(pos2(inner.left(), head.bottom() + gap), inner.max);
        let h = area.height() * (0.3 + 0.15 * sc.count_in.weight());
        p.rect_filled(area, 0.0, Color32::from_black_alpha(215));
        let box_ = Rect::from_center_size(area.center(), vec2(area.width(), h.min(area.height())));
        text(
            p,
            box_,
            Align2::CENTER_CENTER,
            &n.to_string(),
            ACCENT_BEAT,
            true,
        );
    }
    if let Some((c, a)) = s.punch {
        p.rect_stroke(
            r.shrink(r.height() * 0.01),
            0.0,
            Stroke::new(r.height() * 0.02, c.gamma_multiply(a)),
            egui::StrokeKind::Inside,
        );
    }
}

fn paint_header(p: &Painter, r: Rect, s: &Scene) {
    let sc = &s.screen;
    if r.height() <= 0.0 {
        return;
    }
    let h = |size: Size| {
        r.height() * size.weight()
            / sc.title
                .weight()
                .max(sc.tempo.weight())
                .max(sc.time_left.weight())
                .max(0.001)
    };
    // Title, tempo and time left side by side, with room between them.
    let unit = r.width() / 3.0;
    let gap = unit * 0.08;
    if sc.title != Size::Off {
        let t = Rect::from_min_size(r.min, vec2(unit * 1.5 - gap, h(sc.title)));
        text(p, t, Align2::LEFT_CENTER, &s.title, TEXT, false);
    }
    if sc.tempo != Size::Off {
        let t = Rect::from_min_size(
            pos2(r.left() + unit * 1.5, r.top()),
            vec2(unit * 0.85 - gap, h(sc.tempo)),
        );
        let bpm = format!("{:.1} BPM  {}", s.bpm, s.meter).replace(".0 BPM", " BPM");
        text(p, t, Align2::CENTER_CENTER, &bpm, MUTED, false);
    }
    if sc.time_left != Size::Off {
        let t = Rect::from_min_size(
            pos2(r.right() - unit * 0.65, r.top()),
            vec2(unit * 0.65, h(sc.time_left)),
        );
        text(
            p,
            t,
            Align2::RIGHT_CENTER,
            &format!("-{}", mmss(s.time_left)),
            MUTED,
            true,
        );
    }
}

fn paint_position(p: &Painter, r: Rect, s: &Scene, gap: f32) {
    let sc = &s.screen;
    let (pw, bw) = (sc.position.weight(), sc.beats.weight() * 0.7);
    if r.height() <= 0.0 || pw + bw <= 0.0 {
        return;
    }
    let [num, fields] = rows(r, [pw, bw], gap);
    if sc.position != Size::Off {
        let t = match (s.ready, s.bar) {
            (true, _) => "READY".to_string(),
            (_, b) if s.beat == 0 => format!("{b}"),
            (_, b) => format!("{b}.{}", s.beat),
        };
        let color = if s.ready { MUTED } else { TEXT };
        text(p, num, Align2::CENTER_CENTER, &t, color, !s.ready);
    }
    if sc.beats != Size::Off {
        let n = s.beats_in_bar.clamp(1, 16) as f32;
        let g = fields.height() * 0.15;
        let w = ((fields.width() - g * (n - 1.0)) / n).min(fields.height() * 2.5);
        let total = w * n + g * (n - 1.0);
        let mut x = fields.center().x - total / 2.0;
        for k in 1..=s.beats_in_bar.clamp(1, 16) {
            let cell = Rect::from_min_size(pos2(x, fields.top()), vec2(w, fields.height()));
            let on = !s.ready && k == s.beat;
            let fill = match (on, k) {
                (true, 1) => ACCENT_BEAT,
                (true, _) => BEAT,
                _ => DIM,
            };
            p.rect_filled(cell, fields.height() * 0.12, fill);
            x += w + g;
        }
    }
}

fn paint_cues(p: &Painter, r: Rect, s: &Scene, one_row: bool, gap: f32) {
    let sc = &s.screen;
    if r.height() <= 0.0 {
        return;
    }
    let (cue, next) = match one_row {
        true => {
            let half = r.width() / 2.0;
            (
                Rect::from_min_size(
                    r.min,
                    vec2(
                        half - gap / 2.0,
                        r.height() * sc.cue.weight()
                            / sc.cue.weight().max(sc.next.weight()).max(0.001),
                    ),
                ),
                Rect::from_min_size(
                    pos2(r.left() + half + gap / 2.0, r.top()),
                    vec2(
                        half - gap / 2.0,
                        r.height() * sc.next.weight()
                            / sc.cue.weight().max(sc.next.weight()).max(0.001),
                    ),
                ),
            )
        }
        false => {
            let [a, b] = rows(r, [sc.cue.weight(), sc.next.weight()], gap);
            (a, b)
        }
    };
    if sc.cue != Size::Off {
        if let Some((t, c)) = &s.cue {
            let bar = Rect::from_min_size(cue.min, vec2(cue.height() * 0.12, cue.height()));
            p.rect_filled(bar, 0.0, *c);
            let rest =
                Rect::from_min_max(pos2(bar.right() + cue.height() * 0.1, cue.top()), cue.max);
            text(p, rest, Align2::LEFT_CENTER, t, TEXT, false);
        }
    }
    if sc.next != Size::Off {
        if let Some(n) = &s.next {
            let far = if n.close {
                format!("{}", n.beats)
            } else if n.bars > 1 {
                format!("in {} bars", n.bars)
            } else {
                format!("in {} beats", n.beats)
            };
            let w = next.width() * if n.close { 0.25 } else { 0.4 };
            let label = Rect::from_min_max(next.min, pos2(next.right() - w * 1.08, next.bottom()));
            let count = Rect::from_min_max(pos2(next.right() - w, next.top()), next.max);
            text(
                p,
                label.shrink2(vec2(0.0, label.height() * 0.15)),
                Align2::LEFT_CENTER,
                &format!("Next: {}", n.text),
                n.color,
                false,
            );
            let color = if n.close { n.color } else { MUTED };
            text(p, count, Align2::RIGHT_CENTER, &far, color, true);
        }
    }
}

fn paint_streamer(p: &Painter, r: Rect, s: &Scene) {
    if r.height() <= 0.0 {
        return;
    }
    p.rect_filled(r, r.height() * 0.1, Color32::from_gray(14));
    let Some(st) = &s.streamer else { return };
    for t in &st.ticks {
        let x = r.left() + r.width() * t;
        p.line_segment(
            [pos2(x, r.top()), pos2(x, r.bottom())],
            Stroke::new(r.height() * 0.03, DIM),
        );
    }
    let x = r.left() + r.width() * st.progress.clamp(0.0, 1.0);
    let trail = Rect::from_min_max(r.min, pos2(x, r.bottom()));
    p.rect_filled(trail, r.height() * 0.1, st.color.gamma_multiply(0.25));
    let w = (r.height() * 0.18).max(4.0);
    p.rect_filled(
        Rect::from_min_max(pos2(x - w, r.top()), pos2(x, r.bottom())),
        0.0,
        st.color,
    );
}

fn paint_song_bar(p: &Painter, r: Rect, s: &Scene) {
    if r.height() <= 0.0 {
        return;
    }
    p.rect_filled(r, 0.0, DIM);
    for (k, (start, c)) in s.song_bar.iter().enumerate() {
        let end = s.song_bar.get(k + 1).map_or(1.0, |n| n.0);
        let seg = Rect::from_min_max(
            pos2(r.left() + r.width() * start, r.top()),
            pos2(r.left() + r.width() * end, r.bottom()),
        );
        p.rect_filled(seg, 0.0, c.gamma_multiply(0.55));
        p.line_segment([seg.left_top(), seg.left_bottom()], Stroke::new(2.0, *c));
    }
    let x = r.left() + r.width() * s.at;
    p.line_segment(
        [
            pos2(x, r.top() - r.height() * 0.3),
            pos2(x, r.bottom() + r.height() * 0.3),
        ],
        Stroke::new((r.height() * 0.25).max(2.0), TEXT),
    );
}
