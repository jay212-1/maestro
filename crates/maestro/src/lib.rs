//! Maestro's window. Everything that must not stop runs in the engine
//! (`mae-engine`), a process of its own.

pub mod app;
pub mod app_about;
mod app_edit;
mod app_export;
mod app_files;
pub mod app_import;
mod app_phones;
pub mod app_screen;
pub mod app_setup;
mod app_show;
pub mod app_start;
mod app_stems;
mod app_sync;
mod app_tempo;
mod app_timeline;
pub mod ndi;
mod open_files;
mod platform;
mod say;
pub mod settings;
pub mod theme;

pub use app::{App, Mode};

use mae_engine::link::Link;
use std::path::PathBuf;

fn icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(include_bytes!("../../../assets/icon.png"))
        .ok()?
        .to_rgba8();
    Some(egui::IconData {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    })
}

struct Window(App);

impl eframe::App for Window {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.0.logic(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.0.displays(frame);
        self.0.ui_root(ui);
    }

    fn on_exit(&mut self) {
        self.0.on_exit();
    }
}

fn link(ctx: &egui::Context) -> Option<Link> {
    let ctx = ctx.clone();
    let program = std::env::current_exe().ok()?;
    Link::start(mae_core::paths::config_dir()?, program, move || {
        ctx.request_repaint();
    })
    .map_err(|e| tracing::error!("engine link: {e}"))
    .ok()
}

/// Open the window and run until it is closed. Main thread only.
pub fn run(open: Option<PathBuf>, show_mode: bool) -> eframe::Result {
    // Early, so a document that launched the app is caught (macOS).
    open_files::install();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Maestro")
        .with_app_id("maestro")
        .with_inner_size([1280.0, 800.0])
        .with_min_inner_size([900.0, 600.0])
        .with_drag_and_drop(true);
    if let Some(icon) = icon() {
        viewport = viewport.with_icon(icon);
    }
    eframe::run_native(
        "Maestro",
        eframe::NativeOptions {
            viewport,
            ..Default::default()
        },
        Box::new(move |cc| {
            open_files::install();
            open_files::set_repaint_context(&cc.egui_ctx);
            let mut app = App::new(&cc.egui_ctx, open, show_mode);
            app.link = link(&cc.egui_ctx);
            Ok(Box::new(Window(app)))
        }),
    )
}
