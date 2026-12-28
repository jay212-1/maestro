//! Drawing a [`Scene`]: black, clear type at the places chosen, a light for
//! each beat, streamers as on a scoring stage (a line over the whole height,
//! left to right, and a punch at the cue).

use super::Scene;
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{pos2, vec2, Align, Align2, Color32, FontFamily, FontId, Painter, Rect};
use mae_core::show::Item;
use std::sync::Arc;

const TEXT: Color32 = Color32::WHITE;
/// Beats that are not now, and what matters less.
const DIM: Color32 = Color32::from_gray(48);
const SOFT: Color32 = Color32::from_gray(190);
const ONE: Color32 = Color32::from_rgb(249, 115, 22);

fn galley(p: &Painter, t: &str, size: f32, mono: bool, color: Color32) -> Arc<egui::Galley> {
    let family = match mono {
        true => FontFamily::Monospace,
        false => FontFamily::Proportional,
    };
    p.layout_no_wrap(t.to_string(), FontId::new(size, family), color)
}

/// The width a line may take: all of it, half of it at a side.
fn room(r: Rect, item: Item) -> f32 {
    match item.place.grid().0 {
        1 => r.width(),
        _ => r.width() * 0.6,
    }
}

/// One line at its place: `size` percent of the height, smaller if too wide.
fn place(p: &Painter, r: Rect, item: Item, t: &str, color: Color32, mono: bool) {
    if t.is_empty() || !item.on {
        return;
    }
    let mut size = r.height() * item.size.clamp(1.0, 100.0) / 100.0;
    // Measured small: large type is only made in the size that is drawn.
    const REF: f32 = 32.0;
    let wide = galley(p, t, REF, mono, color).size().x * size / REF;
    if wide > room(r, item) {
        size *= room(r, item) / wide;
    }
    let g = galley(p, t, size.floor().max(1.0), mono, color);
    let (col, row) = item.place.grid();
    let align = |i: u8| [Align::Min, Align::Center, Align::Max][usize::from(i.min(2))];
    let anchor = Align2([align(col), align(row)]);
    let rect = anchor.anchor_size(anchor.pos_in_rect(&r), g.size());
    p.galley(rect.min, g, color);
}

/// From nothing at the left to `color` at the right.
fn fade(p: &Painter, r: Rect, color: Color32) {
    let mut m = Mesh::default();
    for (at, color) in [
        (r.left_top(), Color32::TRANSPARENT),
        (r.right_top(), color),
        (r.right_bottom(), color),
        (r.left_bottom(), Color32::TRANSPARENT),
    ] {
        m.vertices.push(Vertex {
            pos: at,
            uv: WHITE_UV,
            color,
        });
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(m);
}

pub fn paint(p: &Painter, r: Rect, s: &Scene) {
    p.rect_filled(r, 0.0, Color32::BLACK);
    let h = r.height();
    let sc = &s.screen;
    // Streamers behind the words, so these stay readable.
    let w = (r.width() * sc.streamer_width.clamp(0.2, 20.0) / 100.0).max(2.0);
    for (x, color) in &s.streamers {
        let left = r.left() + (r.width() - w) * x.clamp(0.0, 1.0);
        let line = Rect::from_min_size(pos2(left, r.top()), vec2(w, h));
        let tail = Rect::from_min_max(
            pos2((left - w * 6.0).max(r.left()), r.top()),
            line.left_bottom(),
        );
        fade(p, tail, color.gamma_multiply(0.35));
        p.rect_filled(line, 0.0, *color);
    }
    if let Some(a) = s.punch {
        let c = Color32::WHITE.gamma_multiply(a.clamp(0.0, 1.0));
        p.circle_filled(r.center(), h * 0.22, c);
    }
    if let Some((now, all)) = s.beat {
        let gap = h * 0.012;
        let n = all.max(1);
        let one = (r.width() - gap * (n - 1) as f32) / n as f32;
        for i in 0..n {
            let x = r.left() + (one + gap) * i as f32;
            let color = match (i + 1 == now, i) {
                (true, 0) => ONE,
                (true, _) => TEXT,
                _ => DIM,
            };
            let bar = Rect::from_min_size(pos2(x, r.top()), vec2(one, h * 0.022));
            p.rect_filled(bar, 0.0, color);
        }
    }
    let inner = r.shrink2(vec2(h * 0.045, h * 0.045));
    if let Some(t) = &s.bar_beat {
        place(p, inner, sc.bar_beat, t, TEXT, true);
    }
    if let Some((t, c)) = &s.cue {
        place(p, inner, sc.cue_text, t, *c, false);
    }
    if let Some((t, c)) = &s.next {
        let c = if *c == TEXT { SOFT } else { *c };
        place(p, inner, sc.next_cue, t, c, false);
    }
    if let Some(t) = &s.song_line {
        place(p, inner, sc.song_line, t, SOFT, false);
    }
}
