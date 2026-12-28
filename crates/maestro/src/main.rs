//! Maestro: click tracks with cues and announcements, one project per song,
//! of the Showtime Suite.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> eframe::Result {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("maestro {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    // Maestro 1.x still running after an update starts its other processes
    // like this: no windows for those.
    if args.iter().any(|a| a == "--engine" || a == "--ndi") {
        return Ok(());
    }
    if let Some(dir) = mae_core::paths::config_dir() {
        maestro::log::init(&dir, "window");
    }
    let open = args
        .iter()
        .find(|a| !a.to_string_lossy().starts_with('-'))
        .map(std::path::PathBuf::from);
    maestro::run(open)
}
