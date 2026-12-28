//! Maestro's window. One process: listening runs in threads of it
//! (`mae_audio::listen`), and nothing the window does waits for them.

pub mod app;
pub mod app_about;
mod app_edit;
mod app_export;
mod app_files;
pub mod app_import;
mod app_lengths;
pub mod app_start;
mod app_stems;
mod app_tempo;
mod app_timeline;
pub mod log;
mod look;
mod open_files;
mod say;
pub mod settings;
mod song_time;
pub mod suite_status;
pub mod theme;
pub mod ui_buttons;
pub mod ui_kit;
pub mod video;

pub use app::App;

use mae_audio::listen::Listener;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};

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

/// The smallest the main window gets.
pub const MIN_SIZE: [f32; 2] = [900.0, 600.0];

struct Window(App, ui_kit::window::Keeper);

impl eframe::App for Window {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.0.logic(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.0.ui_root(ui);
        self.1.track(ui.ctx());
        ui_kit::focus_ring(ui.ctx());
    }

    fn on_exit(&mut self) {
        self.0.on_exit();
        self.1.write(true);
    }
}

/// The thread that plays songs. Without it everything but listening works.
fn listener(ctx: &egui::Context) -> Option<Listener> {
    let ctx = ctx.clone();
    Listener::start(mae_core::paths::config_dir(), move || ctx.request_repaint())
        .map_err(|e| tracing::error!("listening: {e}"))
        .ok()
}

/// Whether this is the only window; the lock holds as long as the file is
/// kept, however the program ends.
enum Single {
    Yes(Option<File>),
    No,
}

fn single(config: &Path) -> Single {
    let open = || {
        std::fs::create_dir_all(config)?;
        File::create(config.join("window.lock"))
    };
    // A folder that cannot be written to is no reason not to start.
    let file = match open() {
        Ok(f) => f,
        Err(e) => {
            tracing::warn!("window.lock: {e}");
            return Single::Yes(None);
        }
    };
    match file.try_lock() {
        Ok(()) => Single::Yes(Some(file)),
        Err(TryLockError::WouldBlock) => Single::No,
        Err(TryLockError::Error(e)) => {
            tracing::warn!("window.lock: {e}");
            Single::Yes(None)
        }
    }
}

/// Open the window and run until it is closed. Main thread only.
pub fn run(open: Option<PathBuf>) -> eframe::Result {
    // Two windows would write over each other's list and songs.
    let single = mae_core::paths::config_dir().map_or(Single::Yes(None), |d| single(&d));
    let Single::Yes(_lock) = single else {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Info)
            .set_title("Maestro")
            .set_description("Maestro is already open.")
            .show();
        return Ok(());
    };
    // Early, so a document that launched the app is caught (macOS).
    open_files::install();
    let viewport = egui::ViewportBuilder::default()
        .with_title("Maestro")
        .with_app_id("maestro")
        .with_inner_size([1280.0, 800.0])
        .with_min_inner_size(MIN_SIZE)
        .with_drag_and_drop(true);
    // Where the window was last time.
    let window = ui_kit::window::Keeper::load(
        mae_core::paths::config_dir().map(|d| d.join("window.txt")),
        MIN_SIZE,
    );
    let mut viewport = window.restore(viewport);
    if let Some(icon) = icon() {
        viewport = viewport.with_icon(icon);
    }
    suite_status::start("Maestro", env!("CARGO_PKG_VERSION"));
    eframe::run_native(
        "Maestro",
        eframe::NativeOptions {
            viewport,
            ..Default::default()
        },
        Box::new(move |cc| {
            open_files::install();
            open_files::set_repaint_context(&cc.egui_ctx);
            let mut app = App::new(&cc.egui_ctx, open);
            app.listener = listener(&cc.egui_ctx);
            Ok(Box::new(Window(app, window)))
        }),
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn only_one_window_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("new");
        let first = single(&config);
        assert!(matches!(first, Single::Yes(Some(_))));
        assert!(matches!(single(&config), Single::No));
        drop(first);
        assert!(matches!(single(&config), Single::Yes(Some(_))));
        // Where nothing can be written it starts all the same.
        let file = dir.path().join("file");
        std::fs::write(&file, "").unwrap();
        assert!(matches!(single(&file), Single::Yes(None)));
    }
}
