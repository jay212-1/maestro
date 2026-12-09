//! Drawing a [`Scene`]: black, big white type, a streamer like on a
//! scoring stage (a line over the whole height, left to right, and a punch
//! at the cue).

use crate::scene::Scene;
use crate::{BG, TEXT};
use egui::{pos2, vec2, Align, Color32, FontFamily, FontId, Painter, Rect, Stroke};
use std::sync::Arc;

/// Text as large as fits into `r`, centred; wrapped if `wrap`.
fn fit(p: &Painter, r: Rect, t: &str, color: Color32, family: FontFamily, wrap: bool) {
    if t.is_empty() || r.width() < 2.0 || r.height() < 2.0 {
        return;
    }
    let make = |size: f32| -> Arc<egui::Galley> {
        let mut job = egui::text::LayoutJob::simple(
            t.to_string(),
            FontId::new(size, family.clone()),
            color,
            if wrap { r.width() } else { f32::INFINITY },
        );
        job.halign = Align::Center;
        p.layout_job(job)
    };
    let mut size = r.height() * 0.8;
    let mut g = make(size);
    for _ in 0..40 {
        let s = g.size();
        if s.x <= r.width() + 0.5 && s.y <= r.height() + 0.5 {
            break;
        }
        size *= 0.92;
        g = make(size);
    }
    let pos = pos2(r.center().x, r.center().y - g.size().y / 2.0);
    p.galley(pos, g, color);
}

pub fn paint(p: &Painter, r: Rect, s: &Scene) {
    p.rect_filled(r, 0.0, BG);
    let inner = r.shrink(r.height() * 0.05);
    if let Some(t) = &s.text {
        fit(p, inner, t, TEXT, FontFamily::Proportional, true);
    }
    let pos = s.position.as_deref();
    let cue = s.cue.as_ref();
    match (pos, cue) {
        (Some(n), Some((c, color))) => {
            let top = Rect::from_min_size(inner.min, vec2(inner.width(), inner.height() * 0.55));
            let bottom = Rect::from_min_max(
                pos2(inner.left(), top.bottom() + inner.height() * 0.08),
                inner.max,
            );
            fit(p, top, n, TEXT, FontFamily::Monospace, false);
            fit(p, bottom, c, *color, FontFamily::Proportional, true);
        }
        (Some(n), None) => {
            let mid =
                Rect::from_center_size(inner.center(), vec2(inner.width(), inner.height() * 0.6));
            fit(p, mid, n, TEXT, FontFamily::Monospace, false);
        }
        (None, Some((c, color))) => fit(p, inner, c, *color, FontFamily::Proportional, true),
        (None, None) => {}
    }
    if let Some((x, color)) = s.streamer {
        let w = (r.width() * 0.012).max(3.0);
        let x = r.left() + (r.width() - w) * x.clamp(0.0, 1.0) + w / 2.0;
        p.line_segment(
            [pos2(x, r.top()), pos2(x, r.bottom())],
            Stroke::new(w, color),
        );
    }
    if let Some(a) = s.punch {
        let c = Color32::WHITE.gamma_multiply(a.clamp(0.0, 1.0));
        p.circle_filled(r.center(), r.height() * 0.22, c);
    }
}
