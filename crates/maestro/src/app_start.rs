//! The start screen: new show, open, a new show from Blueprint and the
//! recent shows, over a banner. Same layout as the start screens of Show
//! Master, Lantern and Pulse, in Maestro's orange.

use crate::app::App;
use crate::theme;
use egui::{
    pos2, Align, Color32, CornerRadius, Frame, Layout, Margin, Rect, RichText, Sense, Stroke,
    TextureHandle, Vec2,
};
use mae_core::file;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant, SystemTime};

/// Which of the recent shows are there, and when they were saved. Looked up beside the window: a
/// network drive that is off answers after many seconds.
#[derive(Default)]
struct There {
    found: Vec<Found>,
    looking: Option<Receiver<Vec<Found>>>,
    at: Option<Instant>,
}

/// A recent show, and when it was saved; none: it is not there.
type Found = (PathBuf, Option<SystemTime>);

const LOOK: Duration = Duration::from_secs(3);

impl There {
    fn look(&mut self, all: &[PathBuf], ctx: &egui::Context) {
        if let Some(rx) = &self.looking {
            match rx.try_recv() {
                Ok(m) => self.found = m,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {}
            }
            self.looking = None;
        }
        if self.at.is_some_and(|t| t.elapsed() < LOOK) {
            ctx.request_repaint_after(LOOK);
            return;
        }
        self.at = Some(Instant::now());
        let (tx, rx) = channel();
        let (all, ctx) = (all.to_vec(), ctx.clone());
        let started = std::thread::Builder::new()
            .name("recent".into())
            .spawn(move || {
                let saved = |p: &PathBuf| {
                    let m = std::fs::metadata(p).ok().filter(|m| m.is_file())?;
                    Some(m.modified().unwrap_or(std::time::UNIX_EPOCH))
                };
                let _ = tx.send(
                    all.into_iter()
                        .map(|p| {
                            let t = saved(&p);
                            (p, t)
                        })
                        .collect(),
                );
                ctx.request_repaint();
            });
        self.looking = started.is_ok().then_some(rx);
    }
}

/// The new-show form of the start screen.
#[derive(Default)]
pub struct StartState {
    /// The "New show" form is open.
    pub form: bool,
    pub name: String,
    /// The folder the show file goes into.
    pub location: PathBuf,
    /// The new show takes its songs from this Blueprint exchange file.
    pub blueprint: Option<PathBuf>,
    pub error: Option<String>,
    there: There,
    banner: Option<TextureHandle>,
}

const BRAND: Color32 = theme::BRAND;
const TEXT: Color32 = theme::TEXT;
const MUTED: Color32 = theme::MUTED;
const LINE: Color32 = theme::LINE;
/// A card on the start screen: dark glass, a stroke that lights up on hover.
const GLASS: Color32 = Color32::from_rgba_premultiplied(15, 16, 20, 228);
/// Most shows listed under "Recent".
const RECENT: usize = 8;

/// A show name usable as a file name.
pub fn clean_name(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect::<String>()
        .trim()
        .trim_matches('.')
        .trim()
        .to_string()
}

impl StartState {
    /// The file a new show gets: `<location>/<name>.maestro`.
    pub fn show_file(&self) -> PathBuf {
        let n = clean_name(&self.name);
        self.location.join(format!("{n}.{}", file::EXTENSION))
    }

    /// Why the form cannot be sent yet.
    pub fn problem(&self) -> Option<String> {
        if clean_name(&self.name).is_empty() {
            return Some("Give the show a name.".into());
        }
        if self.location.as_os_str().is_empty() {
            return Some("Choose where the show goes.".into());
        }
        let f = self.show_file();
        if f.exists() {
            return Some(format!("{} exists already.", f.display()));
        }
        None
    }
}

impl App {
    /// Open the new-show form; with `blueprint` its songs come from there.
    pub fn open_new_form(&mut self, blueprint: Option<PathBuf>) {
        let st = &mut self.start;
        st.form = true;
        st.error = None;
        st.name = blueprint.as_deref().map(blueprint_name).unwrap_or_default();
        st.blueprint = blueprint;
        if st.location.as_os_str().is_empty() {
            st.location = crate::settings::default_show_dir();
        }
    }

    /// Make the show of the form, take the Blueprint setlist if there is
    /// one, and start the setup.
    pub fn create_from_form(&mut self) {
        if let Some(p) = self.start.problem() {
            self.start.error = Some(p);
            return;
        }
        let path = self.start.show_file();
        if let Err(e) = std::fs::create_dir_all(&self.start.location) {
            self.start.error = Some(format!(
                "Could not make {}: {e}",
                self.start.location.display()
            ));
            return;
        }
        if !self.create(&path) {
            // It said why.
            return;
        }
        self.start.form = false;
        self.start.error = None;
        if let Some(bp) = self.start.blueprint.take() {
            self.import_file(&bp);
        }
        self.start_setup();
    }

    fn ask_blueprint(&mut self) {
        if !self.dialogs {
            return;
        }
        let d = rfd::FileDialog::new().add_filter("Showtime exchange file", &["json"]);
        if let Some(p) = d.pick_file() {
            self.open_new_form(Some(p));
        }
    }

    fn backdrop(&mut self, ui: &mut egui::Ui, dim: f32) -> Rect {
        let rect = ui.max_rect();
        let tex = self.start.banner.get_or_insert_with(|| {
            ui.ctx().load_texture(
                "maestro_banner",
                banner_image(1280, 720),
                egui::TextureOptions::LINEAR,
            )
        });
        // Cover: fill the window, crop what is too much; keep the right side.
        let [tw, th] = tex.size().map(|v| v as f32);
        let scale = (rect.width() / tw).max(rect.height() / th);
        let size = Vec2::new(tw * scale, th * scale);
        let min = pos2(rect.right() - size.x, rect.center().y - size.y / 2.0);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let p = ui.painter();
        p.rect_filled(rect, 0.0, theme::BG);
        p.image(tex.id(), Rect::from_min_size(min, size), uv, Color32::WHITE);
        if dim > 0.0 {
            p.rect_filled(rect, 0.0, Color32::from_black_alpha((dim * 255.0) as u8));
        }
        rect
    }

    /// The setup's background: the banner, darker.
    pub(crate) fn setup_backdrop(&mut self, ui: &mut egui::Ui) -> Rect {
        self.backdrop(ui, 0.55)
    }

    pub(crate) fn start_page(&mut self, ui: &mut egui::Ui) {
        let rect = self.backdrop(ui, 0.0);
        let pad = (rect.width() * 0.06).clamp(28.0, 96.0);
        let inner = rect.shrink2(Vec2::new(pad, pad * 0.8));
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(inner)
                .layout(Layout::top_down(Align::Min)),
        );
        let ui = &mut child;

        ui.add_space((inner.height() * 0.05).min(36.0));
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(46.0), Sense::hover());
            maestro_mark(ui.painter(), r);
            ui.add_space(8.0);
            ui.label(RichText::new("Maestro").size(46.0).strong().color(TEXT));
        });
        ui.add_space(2.0);
        ui.label(
            RichText::new("Click, cues and the conductor screen for the band")
                .size(18.0)
                .color(Color32::from_rgb(200, 202, 210)),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new(format!(
                "Version {}  ·  Click and announcements  ·  Conductor screen and NDI  ·  Timecode",
                env!("CARGO_PKG_VERSION")
            ))
            .size(12.5)
            .color(MUTED),
        );
        ui.add_space((inner.height() * 0.06).clamp(16.0, 48.0));

        if self.start.form {
            self.new_form(ui);
        } else {
            let error = self
                .start
                .error
                .clone()
                .map(|e| (e, theme::ERROR))
                .or(self.notice().map(|(t, c)| (t.to_string(), c)));
            if let Some((e, c)) = error {
                notice(ui, c, &e);
                ui.add_space(10.0);
            }
            self.start_home(ui);
        }

        let y = rect.bottom() - pad * 0.45;
        ui.painter().text(
            pos2(inner.left(), y),
            egui::Align2::LEFT_CENTER,
            "Drop a .maestro file anywhere to open it",
            egui::FontId::proportional(12.5),
            MUTED,
        );
    }

    fn start_home(&mut self, ui: &mut egui::Ui) {
        let gap = 16.0;
        let w = ((ui.available_width() - 2.0 * gap) / 3.0).clamp(190.0, 300.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            if action_card(
                ui,
                w,
                Icon::New,
                "New show",
                "A setlist with click, cues and announcements.",
                true,
            )
            .clicked()
            {
                self.open_new_form(None);
            }
            if action_card(
                ui,
                w,
                Icon::Open,
                "Open show",
                "A .maestro file from this computer, a USB stick or a shared folder.",
                false,
            )
            .clicked()
            {
                self.start.error = None;
                self.ask_open();
            }
            if action_card(
                ui,
                w,
                Icon::Blueprint,
                "From Blueprint",
                "A new show from a Blueprint setlist: songs, tempos and their order.",
                false,
            )
            .clicked()
            {
                self.start.error = None;
                self.ask_blueprint();
            }
        });

        let recent: Vec<PathBuf> = self.settings.recent.iter().take(RECENT).cloned().collect();
        if recent.is_empty() {
            return;
        }
        self.start.there.look(&recent, ui.ctx());
        let found = &self.start.there.found;
        ui.add_space(28.0);
        let width = 3.0 * w + 2.0 * gap;
        ui.horizontal(|ui| {
            ui.set_width(width);
            ui.label(
                RichText::new("Recent shows")
                    .size(12.0)
                    .strong()
                    .color(MUTED),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(RichText::new("Clear list").size(12.0).color(MUTED))
                            .frame(false),
                    )
                    .clicked()
                {
                    self.settings.recent.clear();
                    self.settings.save();
                }
            });
        });
        ui.add_space(6.0);
        let mut open = None;
        Frame::new()
            .fill(GLASS)
            .stroke(Stroke::new(1.0, LINE))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::same(6))
            .show(ui, |ui| {
                ui.set_width(width - 12.0);
                let rows = ((ui.available_height() - 40.0) / 44.0).floor().max(1.0) as usize;
                for p in recent.iter().take(rows) {
                    // Until it is known: there.
                    let known = found.iter().find(|(f, _)| f == p).map(|(_, t)| *t);
                    if recent_row(ui, p, known).clicked() {
                        open = Some(p.clone());
                    }
                }
            });
        if let Some(p) = open {
            if p.is_file() {
                self.start.error = None;
                self.open(&p);
            } else {
                self.start.error = Some(format!("Not there any more: {}", p.display()));
            }
        }
    }

    fn new_form(&mut self, ui: &mut egui::Ui) {
        let dialogs = self.dialogs;
        let mut go = false;
        form_card(ui, |ui| {
            let st = &mut self.start;
            let title = match st.blueprint {
                Some(_) => "New show from Blueprint",
                None => "New show",
            };
            ui.label(RichText::new(title).size(24.0).strong().color(TEXT));
            ui.label(
                RichText::new(
                    "A show holds the setlist: songs with their tempos, cues, announcements and \
                     what the conductor screen shows. Copy the file and its folder to take it to \
                     another computer.",
                )
                .color(MUTED),
            );
            ui.add_space(16.0);
            egui::Grid::new("maestro_new_show")
                .num_columns(2)
                .spacing([16.0, 12.0])
                .min_col_width(110.0)
                .show(ui, |ui| {
                    let l = ui.label(RichText::new("Show name").color(MUTED));
                    let r = ui
                        .add(
                            egui::TextEdit::singleline(&mut st.name)
                                .hint_text("e.g. Summer tour 2027")
                                .desired_width(360.0),
                        )
                        .labelled_by(l.id);
                    if st.name.is_empty() && !r.has_focus() && !r.lost_focus() {
                        r.request_focus();
                    }
                    ui.end_row();
                    ui.label(RichText::new("Location").color(MUTED));
                    ui.horizontal(|ui| {
                        path_field(ui, &st.location, "No place chosen");
                        if ui.button("Choose…").clicked() && dialogs {
                            let mut d = rfd::FileDialog::new();
                            if st.location.is_dir() {
                                d = d.set_directory(&st.location);
                            }
                            if let Some(p) = d.pick_folder() {
                                st.location = p;
                            }
                        }
                    });
                    ui.end_row();
                    if let Some(bp) = st.blueprint.clone() {
                        ui.label(RichText::new("Songs from").color(MUTED));
                        ui.horizontal(|ui| {
                            let name = bp.file_name().map(Path::new).unwrap_or(&bp);
                            path_field(ui, name, "").on_hover_text(bp.display().to_string());
                            if ui.button("Leave out").clicked() {
                                st.blueprint = None;
                            }
                        });
                        ui.end_row();
                    }
                });
            ui.add_space(10.0);
            if !clean_name(&st.name).is_empty() && !st.location.as_os_str().is_empty() {
                ui.label(
                    RichText::new(format!("Creates  {}", st.show_file().display()))
                        .size(12.5)
                        .color(MUTED),
                );
            }
            let problem = st.problem();
            ui.add_space(14.0);
            if let Some(e) = &st.error {
                ui.label(RichText::new(e).color(theme::ERROR));
                ui.add_space(6.0);
            }
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(RichText::new("Cancel").size(15.0))
                            .corner_radius(8)
                            .min_size(Vec2::new(110.0, 38.0)),
                    )
                    .clicked()
                {
                    st.form = false;
                    st.error = None;
                }
                ui.add_space(6.0);
                go = ui
                    .add_enabled(
                        problem.is_none(),
                        egui::Button::new(
                            RichText::new("Create show")
                                .size(15.0)
                                .strong()
                                .color(theme::ON_BRAND),
                        )
                        .fill(BRAND)
                        .corner_radius(8)
                        .min_size(Vec2::new(180.0, 38.0)),
                    )
                    .clicked();
                if let Some(p) = &problem {
                    ui.add_space(8.0);
                    ui.label(RichText::new(p).color(MUTED));
                }
            });
            go |= problem.is_none() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                st.form = false;
                st.error = None;
            }
        });
        if go {
            self.create_from_form();
        }
    }
}

/// A name for the show from the exchange file: its only setlist, or the file.
fn blueprint_name(path: &Path) -> String {
    let one = std::fs::read_to_string(path)
        .ok()
        .and_then(|t| mae_core::blueprint::read(&t).ok())
        .filter(|x| x.setlists.len() == 1)
        .and_then(|x| x.setlists.into_iter().next())
        .map(|s| s.name.trim().to_string())
        .filter(|n| !n.is_empty());
    one.unwrap_or_else(|| {
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        stem.trim_end_matches(".showtime").to_string()
    })
}

// ------------------------------------------------------------ widgets

fn notice(ui: &mut egui::Ui, color: Color32, text: &str) {
    Frame::new()
        .fill(color.gamma_multiply(0.12))
        .stroke(Stroke::new(1.0, color))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.label(RichText::new(text).color(TEXT));
        });
}

#[derive(Clone, Copy)]
enum Icon {
    New,
    Open,
    Blueprint,
}

fn action_card(
    ui: &mut egui::Ui,
    w: f32,
    icon: Icon,
    title: &str,
    about: &str,
    primary: bool,
) -> egui::Response {
    let h = 168.0;
    let (rect, r) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    let hot = r.hovered();
    let p = ui.painter();
    let stroke = if primary {
        BRAND.gamma_multiply(if hot { 1.0 } else { 0.7 })
    } else if hot {
        Color32::from_rgb(92, 98, 112)
    } else {
        LINE
    };
    p.rect(
        rect,
        CornerRadius::same(14),
        if hot {
            Color32::from_rgba_premultiplied(26, 27, 33, 236)
        } else {
            GLASS
        },
        Stroke::new(if primary { 1.5 } else { 1.0 }, stroke),
        egui::StrokeKind::Inside,
    );
    let tile = Rect::from_min_size(rect.min + Vec2::new(20.0, 20.0), Vec2::splat(40.0));
    p.rect_filled(
        tile,
        CornerRadius::same(10),
        if primary {
            BRAND
        } else {
            Color32::from_rgb(40, 43, 52)
        },
    );
    let ink = if primary { theme::ON_BRAND } else { TEXT };
    draw_icon(p, tile.shrink(11.0), icon, ink);
    p.text(
        rect.min + Vec2::new(20.0, 78.0),
        egui::Align2::LEFT_TOP,
        title,
        egui::FontId::proportional(18.0),
        TEXT,
    );
    let galley = p.layout(
        about.to_string(),
        egui::FontId::proportional(13.0),
        MUTED,
        w - 40.0,
    );
    p.galley(rect.min + Vec2::new(20.0, 106.0), galley, MUTED);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn draw_icon(p: &egui::Painter, r: Rect, icon: Icon, ink: Color32) {
    let s = Stroke::new(2.2, ink);
    match icon {
        Icon::New => {
            p.line_segment([r.center_top(), r.center_bottom()], s);
            p.line_segment([r.left_center(), r.right_center()], s);
        }
        Icon::Open => {
            let body = Rect::from_min_max(r.min + Vec2::new(0.0, 4.0), r.max);
            p.rect_stroke(body, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            p.line_segment(
                [r.min + Vec2::new(0.0, 4.0), r.min + Vec2::new(6.0, 0.0)],
                s,
            );
            p.line_segment(
                [r.min + Vec2::new(6.0, 0.0), r.min + Vec2::new(10.0, 4.0)],
                s,
            );
        }
        Icon::Blueprint => {
            // A list: three lines with a dot each.
            for i in 0..3 {
                let y = r.top() + 2.0 + i as f32 * (r.height() - 4.0) / 2.0;
                p.circle_filled(pos2(r.left() + 1.5, y), 1.8, ink);
                p.line_segment([pos2(r.left() + 6.0, y), pos2(r.right(), y)], s);
            }
        }
    }
}

/// The app icon: an orange metronome on a dark tile (as `assets/icon.svg`).
pub fn maestro_mark(p: &egui::Painter, r: Rect) {
    p.rect(
        r,
        CornerRadius::same(10),
        Color32::from_rgb(20, 23, 28),
        Stroke::new(1.0, Color32::from_rgb(42, 47, 56)),
        egui::StrokeKind::Inside,
    );
    let u = r.width() / 1024.0;
    let at = |x: f32, y: f32| pos2(r.left() + x * u, r.top() + y * u);
    let body = vec![
        at(420.0, 236.0),
        at(604.0, 236.0),
        at(748.0, 788.0),
        at(276.0, 788.0),
    ];
    p.add(egui::Shape::convex_polygon(
        body.clone(),
        BRAND.gamma_multiply(0.14),
        Stroke::NONE,
    ));
    p.add(egui::Shape::closed_line(body, Stroke::new(34.0 * u, BRAND)));
    p.line_segment(
        [at(316.0, 640.0), at(708.0, 640.0)],
        Stroke::new(34.0 * u, BRAND),
    );
    let arm = [at(512.0, 640.0), at(730.0, 270.0)];
    p.line_segment(arm, Stroke::new(66.0 * u, Color32::from_rgb(20, 23, 28)));
    let ink = Color32::from_rgb(255, 243, 232);
    p.line_segment(arm, Stroke::new(30.0 * u, ink));
    p.circle_filled(at(654.0, 399.0), 46.0 * u, ink);
}

fn recent_row(ui: &mut egui::Ui, p: &Path, known: Option<Option<SystemTime>>) -> egui::Response {
    let there = known != Some(None);
    let w = ui.available_width();
    let (rect, r) = ui.allocate_exact_size(Vec2::new(w, 44.0), Sense::click());
    let name = p
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
    let painter = ui.painter();
    if r.hovered() {
        painter.rect_filled(rect, CornerRadius::same(8), Color32::from_rgb(32, 34, 42));
    }
    let dot = pos2(rect.left() + 18.0, rect.center().y);
    painter.circle_filled(dot, 4.0, if there { BRAND } else { LINE });
    painter.text(
        pos2(rect.left() + 34.0, rect.center().y - 8.0),
        egui::Align2::LEFT_CENTER,
        &name,
        egui::FontId::proportional(15.0),
        if there { TEXT } else { MUTED },
    );
    let place = p
        .parent()
        .map(|d| d.display().to_string())
        .unwrap_or_default();
    let place = if there {
        place
    } else {
        format!("Missing - {place}")
    };
    painter.text(
        pos2(rect.left() + 34.0, rect.center().y + 9.0),
        egui::Align2::LEFT_CENTER,
        place,
        egui::FontId::proportional(12.0),
        MUTED,
    );
    let when = known
        .flatten()
        .and_then(|t| t.elapsed().ok())
        .map(|d| ago(d.as_secs()))
        .unwrap_or_default();
    painter.text(
        pos2(rect.right() - 14.0, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        when,
        egui::FontId::proportional(12.0),
        MUTED,
    );
    r.on_hover_text(p.display().to_string())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// "just now", "5 min ago", "3 days ago".
fn ago(secs: u64) -> String {
    let plural = |n: u64, what: &str| match n {
        1 => format!("1 {what} ago"),
        n => format!("{n} {what}s ago"),
    };
    match secs {
        0..60 => "just now".into(),
        60..3_600 => format!("{} min ago", secs / 60),
        3_600..86_400 => plural(secs / 3_600, "hour"),
        86_400..2_592_000 => plural(secs / 86_400, "day"),
        _ => plural(secs / 2_592_000, "month"),
    }
}

fn path_field(ui: &mut egui::Ui, p: &Path, empty: &str) -> egui::Response {
    let (text, color) = if p.as_os_str().is_empty() {
        (empty.to_string(), MUTED)
    } else {
        (p.display().to_string(), TEXT)
    };
    Frame::new()
        .fill(theme::BG)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.set_width(300.0);
            ui.add(egui::Label::new(RichText::new(text).color(color)).truncate());
        })
        .response
        .on_hover_text(p.display().to_string())
}

fn form_card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    Frame::new()
        .fill(Color32::from_rgba_premultiplied(17, 18, 23, 242))
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin::symmetric(28, 24))
        .show(ui, |ui| {
            ui.set_max_width(640.0);
            add(ui);
        });
}

/// The backdrop: a dark stage, warm light from the right, and a row of
/// clicks – a tall one on each first beat – that grows brighter towards the
/// beat that is playing now.
pub fn banner_image(w: usize, h: usize) -> egui::ColorImage {
    fn lin(c: [f32; 3]) -> [f32; 3] {
        c.map(|v| (v / 255.0).powf(2.2))
    }
    fn smooth(a: f32, b: f32, x: f32) -> f32 {
        let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }
    let top = lin([20.0, 15.0, 13.0]);
    let bottom = lin([6.0, 6.0, 8.0]);
    let warm = lin([60.0, 26.0, 8.0]);
    let orange = lin([249.0, 115.0, 22.0]);
    let ink = lin([255.0, 236.0, 214.0]);
    let a = w as f32 / h as f32;
    // A beat, in heights; the line of clicks; the beat playing now.
    let beat = 0.055;
    let line = 0.8;
    let now_u = 0.8;
    let now_k = (now_u * a / beat).round();
    let mut pixels = Vec::with_capacity(w * h);
    for py in 0..h {
        let v = py as f32 / h as f32;
        for px in 0..w {
            let u = px as f32 / w as f32;
            let x = u * a;
            let mut c = [0.0f32; 3];
            let base = smooth(0.0, 1.0, v);
            for k in 0..3 {
                c[k] = top[k] + (bottom[k] - top[k]) * base;
            }
            // Warm light from the right.
            let dx = u - 0.85;
            let dy = v - 0.55;
            let light = (-(dx * dx * 3.0 + dy * dy * 5.0)).exp();
            for k in 0..3 {
                c[k] += warm[k] * light * 0.9;
            }
            // The click nearest to this pixel.
            let n = (x / beat).round();
            let first = (n as i64).rem_euclid(4) == 0;
            let tall = if first { 0.17 } else { 0.075 };
            let ex = x - n * beat;
            let ey = ((v - line).abs() - tall / 2.0).max(0.0);
            let d = (ex * ex + ey * ey).sqrt();
            let core = smooth(0.0042, 0.0018, d);
            let glow = (-(d / 0.012).powi(2)).exp() * 0.35 + (-d / 0.06).exp() * 0.07;
            // Fades in from the left; the beat now is brightest; the beats to
            // come are dim.
            let reach = smooth(0.3, 0.62, u);
            let here = (-((n - now_k) / 1.2).powi(2)).exp();
            let past = if n <= now_k { 1.0 } else { 0.25 };
            let s = reach * past * (0.55 + 1.6 * here);
            for k in 0..3 {
                c[k] += (ink[k] * core * 0.7 + orange[k] * (glow + core * 0.4)) * s;
            }
            let shade = 0.35 + 0.65 * smooth(0.0, 0.55, u);
            let rgb = c.map(|v| ((v * shade).max(0.0).powf(1.0 / 2.2) * 255.0).min(255.0) as u8);
            pixels.push(Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
        }
    }
    egui::ColorImage::new([w, h], pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_files() {
        assert_eq!(clean_name("  Tour: 2027/28 "), "Tour- 2027-28");
        let st = StartState {
            name: "Summer tour".into(),
            location: PathBuf::from("/tmp/x"),
            ..Default::default()
        };
        assert_eq!(st.show_file(), PathBuf::from("/tmp/x/Summer tour.maestro"));
        assert!(StartState::default().problem().is_some());
        assert_eq!(
            blueprint_name(Path::new("/nowhere/Tour.showtime.json")),
            "Tour"
        );
        assert_eq!(ago(30), "just now");
        assert_eq!(ago(3_700), "1 hour ago");
        assert_eq!(ago(3 * 86_400), "3 days ago");
    }
}
