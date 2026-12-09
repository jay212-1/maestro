//! Drawing a [`Scene`]: black, white type at the places chosen, streamers
//! as on a scoring stage (a line over the whole height, left to right, and
//! a punch at the cue).

use crate::scene::Scene;
use crate::{BG, TEXT};
use egui::{pos2, Align, Align2, Color32, FontFamily, FontId, Painter, Rect, Stroke};
use mae_core::show::Item;
use std::sync::Arc;

fn galley(
    p: &Painter,
    t: &str,
    size: f32,
    family: &FontFamily,
    color: Color32,
    wrap: f32,
) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(
        t.to_string(),
        FontId::new(size, family.clone()),
        color,
        wrap,
    );
    job.halign = Align::Center;
    p.layout_job(job)
}

/// Text as large as fits into `r`, wrapped, centred. Sizes are tried at one
/// small size (with the wrap width scaled to match), so only the size finally
/// drawn is rasterized: trying many large sizes fills egui's glyph atlas anew
/// in every frame.
fn fill(p: &Painter, r: Rect, t: &str, color: Color32) {
    if t.is_empty() || r.width() < 2.0 || r.height() < 2.0 {
        return;
    }
    const REF: f32 = 32.0;
    let family = FontFamily::Proportional;
    // No word is broken: the widest one fits on a line.
    let widest = t
        .split_whitespace()
        .map(|w| galley(p, w, REF, &family, color, f32::INFINITY).size().x)
        .fold(0.0, f32::max);
    let mut size = r.height() * 0.8;
    if widest > 0.0 {
        size = size.min(r.width() / widest * REF * 0.98);
    }
    for _ in 0..60 {
        let k = size / REF;
        let g = galley(p, t, REF, &family, color, r.width() / k);
        if (g.size().x * k <= r.width() + 0.5 && g.size().y * k <= r.height() + 0.5) || size < 4.0 {
            break;
        }
        size *= 0.95;
    }
    // Whole points: the same size in every frame.
    let size = size.floor().max(1.0);
    let g = galley(p, t, size, &family, color, r.width());
    p.galley(
        pos2(r.center().x, r.center().y - g.size().y / 2.0),
        g,
        color,
    );
}

/// One line at its place: `size` percent of the height, smaller if too wide.
fn place(p: &Painter, r: Rect, item: Item, t: &str, color: Color32, mono: bool) {
    if t.is_empty() || !item.on {
        return;
    }
    let family = if mono {
        FontFamily::Monospace
    } else {
        FontFamily::Proportional
    };
    let mut size = r.height() * item.size.clamp(1.0, 100.0) / 100.0;
    let g = galley(p, t, size, &family, color, f32::INFINITY);
    if g.size().x > r.width() {
        size *= r.width() / g.size().x;
    }
    let g = galley(p, t, size, &family, color, f32::INFINITY);
    let (col, row) = item.place.grid();
    let x = [Align::Min, Align::Center, Align::Max][usize::from(col)];
    let y = [Align::Min, Align::Center, Align::Max][usize::from(row)];
    let anchor = Align2([x, y]);
    let at = anchor.pos_in_rect(&r);
    let rect = anchor.anchor_size(at, g.size());
    // Galleys are laid out centred on x.
    p.galley(pos2(rect.center().x, rect.top()), g, color);
}

pub fn paint(p: &Painter, r: Rect, s: &Scene) {
    p.rect_filled(r, 0.0, BG);
    let inner = r.shrink(r.height() * 0.04);
    if let Some(t) = &s.text {
        fill(p, inner, t, TEXT);
    }
    let sc = &s.screen;
    if let Some(t) = &s.bar_beat {
        place(p, inner, sc.bar_beat, t, TEXT, true);
    }
    if let Some((t, c)) = &s.cue {
        place(p, inner, sc.cue_text, t, *c, false);
    }
    if let Some(t) = &s.song_line {
        place(p, inner, sc.song_line, t, TEXT, false);
    }
    let w = (r.width() * sc.streamer_width.clamp(0.2, 20.0) / 100.0).max(2.0);
    for (x, color) in &s.streamers {
        let x = r.left() + (r.width() - w) * x.clamp(0.0, 1.0) + w / 2.0;
        p.line_segment(
            [pos2(x, r.top()), pos2(x, r.bottom())],
            Stroke::new(w, *color),
        );
    }
    if let Some(a) = s.punch {
        let c = Color32::WHITE.gamma_multiply(a.clamp(0.0, 1.0));
        p.circle_filled(r.center(), r.height() * 0.22, c);
    }
}
