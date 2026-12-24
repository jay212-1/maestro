//! Maestro's own touches on the suite look (`ui_kit`, `ui_buttons`): the
//! beat as its mark (one tall stroke, three short ones), dialogs with a
//! symbol block, choices as buttons.

use crate::theme::{BRAND, ON_BRAND};
use crate::ui_buttons::{button, icon_only, paint, Icon};
use crate::ui_kit::{c, mix, r, sp, status_mark, ts, Status};
use egui::{
    pos2, vec2, Align, Color32, CornerRadius, Frame, Layout, Margin, Painter, Rect, RichText,
    Sense, Stroke, Ui, Vec2,
};

/// The app's colour as a tint of the panel, 0..1.
pub fn tint(t: f32) -> Color32 {
    mix(c::BG1, BRAND, t)
}

/// One bar in 4/4: a tall stroke and three short ones, standing on a line.
pub fn beat_mark(p: &Painter, rect: Rect, color: Color32) {
    let step = rect.width() / 4.0;
    for i in 0..4 {
        let x = rect.left() + step * (i as f32 + 0.5);
        let h = rect.height() * if i == 0 { 1.0 } else { 0.5 };
        p.rect_filled(
            Rect::from_min_max(
                pos2(x - 1.0, rect.bottom() - h),
                pos2(x + 1.0, rect.bottom()),
            ),
            CornerRadius::ZERO,
            if i == 0 {
                color
            } else {
                mix(c::BG1, color, 0.55)
            },
        );
    }
}

/// A heading: the mark, the title, what belongs to it on the right.
pub fn section_with<R>(ui: &mut Ui, title: &str, right: impl FnOnce(&mut Ui) -> R) -> R {
    ui.add_space(sp::S);
    let w = ui.available_width();
    let out = ui
        .allocate_ui_with_layout(vec2(w, 30.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_height(30.0);
            let (m, _) = ui.allocate_exact_size(vec2(20.0, 14.0), Sense::hover());
            beat_mark(ui.painter(), m, BRAND);
            ui.label(RichText::new(title).size(ts::TITLE).color(c::TEXT_STRONG));
            ui.add_space(sp::S);
            ui.with_layout(Layout::right_to_left(Align::Center), right)
                .inner
        })
        .inner;
    let (l, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
    ui.painter()
        .hline(l.x_range(), l.center().y, Stroke::new(1.0, c::LINE));
    ui.add_space(sp::XS);
    out
}

pub fn section(ui: &mut Ui, title: &str) {
    section_with(ui, title, |_| ());
}

/// One of several choices side by side. True when it was chosen now.
pub fn choice<T: PartialEq>(ui: &mut Ui, value: &mut T, this: T, icon: Icon, text: &str) -> bool {
    let on = *value == this;
    let hit = ui.add(button(icon, text).selected(on)).clicked() && !on;
    if hit {
        *value = this;
    }
    hit
}

const HEAD: f32 = 42.0;

/// A window of the editor: a head with its symbol, the content (it scrolls
/// when the main window is too small). False when it was closed.
pub fn dialog(
    ctx: &egui::Context,
    icon: Icon,
    title: &str,
    width: f32,
    add: impl FnOnce(&mut Ui),
) -> bool {
    let mut open = true;
    let room = ctx.content_rect();
    let width = width.min(room.width() - 48.0);
    egui::Window::new(title)
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(room.center())
        .default_size(vec2(width, room.height() - 24.0))
        .frame(
            Frame::window(&ctx.global_style())
                .inner_margin(Margin::ZERO)
                .stroke(Stroke::new(1.0, c::LINE_STRONG)),
        )
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            open = head(ui, icon, title, width);
            ui.spacing_mut().item_spacing.y = 6.0;
            Frame::new()
                .inner_margin(Margin {
                    left: 18,
                    right: 18,
                    top: 12,
                    bottom: 18,
                })
                .show(ui, |ui| {
                    ui.set_width(width - 36.0);
                    egui::ScrollArea::vertical()
                        .max_height((room.height() - HEAD - 70.0).max(200.0))
                        .auto_shrink([false, true])
                        .show(ui, add);
                });
        });
    open
}

fn head(ui: &mut Ui, icon: Icon, title: &str, width: f32) -> bool {
    let mut open = true;
    let (rect, _) = ui.allocate_exact_size(vec2(width, HEAD), Sense::hover());
    let p = ui.painter();
    p.rect_filled(
        rect,
        CornerRadius {
            nw: r::L,
            ne: r::L,
            sw: 0,
            se: 0,
        },
        c::BG3,
    );
    let block = Rect::from_min_size(rect.min, Vec2::splat(HEAD));
    p.rect_filled(
        block,
        CornerRadius {
            nw: r::L,
            ..CornerRadius::ZERO
        },
        BRAND,
    );
    paint(p, block.shrink(HEAD * 0.28), icon, ON_BRAND);
    let mut inner = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(Rect::from_min_max(
                pos2(block.right() + 14.0, rect.top()),
                pos2(rect.right() - 8.0, rect.bottom()),
            ))
            .layout(Layout::left_to_right(Align::Center)),
    );
    inner.label(RichText::new(title).size(ts::TITLE).color(c::TEXT_STRONG));
    inner.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if ui
            .add(icon_only(Icon::Close, "Close window").quiet().small())
            .clicked()
        {
            open = false;
        }
    });
    open
}

/// A question that has to be answered first.
pub fn modal(ctx: &egui::Context, id: &str) -> egui::Modal {
    let frame = Frame::window(&ctx.global_style())
        .inner_margin(Margin::same(20))
        .stroke(Stroke::new(1.0, c::LINE_STRONG));
    egui::Modal::new(egui::Id::unique(id)).frame(frame)
}

/// The question of a modal dialog, with its symbol.
pub fn modal_head(ui: &mut Ui, icon: Icon, text: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::same(r::M), BRAND);
        paint(ui.painter(), rect.shrink(9.0), icon, ON_BRAND);
        ui.add_space(sp::XS);
        ui.label(RichText::new(text).size(ts::HEADING).color(c::TEXT_STRONG));
    });
    ui.add_space(sp::S);
}

/// "Nothing here yet", with what it would be and what to do.
pub fn empty(ui: &mut Ui, icon: Icon, text: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::same(r::M), tint(0.16));
        paint(ui.painter(), rect.shrink(8.0), icon, BRAND);
        ui.add_space(sp::XS);
        ui.add(egui::Label::new(RichText::new(text).color(c::TEXT2)).wrap());
    });
}

/// How far something is.
pub fn progress(ui: &mut Ui, part: f32, width: f32) {
    let part = part.clamp(0.0, 1.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 22.0), Sense::hover());
    let word = format!("{:.0} %", part * 100.0);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, &word));
    let p = ui.painter();
    // A row of beats that fills up.
    let n = ((rect.width() - 46.0) / 5.0).floor().max(1.0) as usize;
    for i in 0..n {
        let x = rect.left() + i as f32 * 5.0;
        let h = if i % 4 == 0 { 18.0 } else { 10.0 };
        let on = (i as f32) < part * n as f32;
        p.rect_filled(
            Rect::from_min_max(
                pos2(x, rect.bottom() - 2.0 - h),
                pos2(x + 2.0, rect.bottom() - 2.0),
            ),
            CornerRadius::ZERO,
            if on { BRAND } else { c::BG3_HOVER },
        );
    }
    p.text(
        pos2(rect.right(), rect.center().y),
        egui::Align2::RIGHT_CENTER,
        word,
        egui::FontId::proportional(ts::META),
        c::TEXT,
    );
}

/// A status as the bars show it: its shape and its words.
pub fn state(ui: &mut Ui, color: Color32, text: &str) -> egui::Response {
    let (r, _) = ui.allocate_exact_size(vec2(10.0, 12.0), Sense::hover());
    status_mark(ui.painter(), r, status_of(color));
    ui.label(RichText::new(text).size(ts::META).color(color))
}

pub fn status_of(color: Color32) -> Status {
    match color {
        c::OK => Status::Ok,
        c::WARN => Status::Warn,
        c::ERROR => Status::Error,
        _ => Status::Off,
    }
}

/// A message over the window: it moves nothing and takes no
/// clicks.
pub fn toast(ctx: &egui::Context, text: &str, color: Color32, place: (egui::Align2, f32)) {
    egui::Area::new(egui::Id::unique("maestro notice"))
        .order(egui::Order::Foreground)
        .interactable(false)
        .anchor(place.0, vec2(-16.0, place.1))
        .show(ctx, |ui| {
            Frame::new()
                .fill(c::BG3)
                .stroke(Stroke::new(1.0, color))
                .corner_radius(CornerRadius::same(r::M))
                .inner_margin(Margin::symmetric(12, 9))
                .show(ui, |ui| {
                    ui.set_max_width(460.0);
                    ui.horizontal_top(|ui| {
                        let (m, _) = ui.allocate_exact_size(vec2(12.0, 16.0), Sense::hover());
                        status_mark(ui.painter(), m, status_of(color));
                        ui.add_space(2.0);
                        ui.add(egui::Label::new(RichText::new(text).color(c::TEXT_STRONG)).wrap());
                    });
                });
        });
}

/// Where the keyboard is, after Tab was used. Call at the end of a frame.
pub fn focus_ring(ctx: &egui::Context) {
    let id = egui::Id::unique("maestro keyboard");
    let (tab, click) = ctx.input(|i| (i.key_pressed(egui::Key::Tab), i.pointer.any_pressed()));
    let on = tab || (!click && ctx.data(|d| d.get_temp(id)).unwrap_or(false));
    ctx.data_mut(|d| d.insert_temp(id, on));
    let focus = ctx.memory(|m| m.focused()).filter(|_| on);
    if let Some(resp) = focus.and_then(|f| ctx.read_response(f)) {
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("maestro focus"),
        ))
        .rect_stroke(
            resp.rect.expand(2.0),
            CornerRadius::same(r::M + 1),
            Stroke::new(2.0, BRAND),
            egui::StrokeKind::Outside,
        );
    }
}

/// Takes something away, in a row of its kind: only the symbol, quietly red.
pub fn remove(icon: Icon, name: &str) -> crate::ui_buttons::IconButton {
    icon_only(icon, name).quiet().small().color(c::ERROR)
}
