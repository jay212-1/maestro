//! Maestro: click, cues and conductor screen of the Showtime Suite. One
//! program, two processes: the window, and the engine (`--engine`).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use mae_engine::{spawn_detached, ENGINE_ARG, SHOW_ARG};

fn main() -> eframe::Result {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("maestro {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let config = mae_core::paths::config_dir();
    if args.iter().any(|a| a == maestro::ndi::NDI_ARG) {
        if let Some(dir) = config {
            mae_engine::log::init(&dir, "ndi");
            maestro::ndi::run(&dir);
        }
        return Ok(());
    }
    if args.iter().any(|a| a == ENGINE_ARG) {
        if let Some(dir) = config {
            engine(&dir);
        }
        return Ok(());
    }
    if let Some(dir) = &config {
        mae_engine::log::init(dir, "window");
    }
    let show_mode = args.iter().any(|a| a == SHOW_ARG);
    let open = args
        .iter()
        .find(|a| !a.to_string_lossy().starts_with('-'))
        .map(std::path::PathBuf::from);
    maestro::run(open, show_mode)
}

/// The NDI process, told where the engine is.
fn ndi_process(dir: &std::path::Path) -> std::io::Result<std::process::Child> {
    let mut c = std::process::Command::new(std::env::current_exe()?);
    c.arg(maestro::ndi::NDI_ARG)
        .env("MAESTRO_CONFIG_DIR", dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    c.spawn()
}

fn engine(dir: &std::path::Path) {
    mae_engine::log::init(dir, "engine");
    let mut windows = Vec::new();
    let result = mae_engine::server::run(
        dir,
        true,
        |args| {
            windows.retain_mut(|c: &mut std::process::Child| matches!(c.try_wait(), Ok(None)));
            windows.push(spawn_detached(&std::env::current_exe()?, args)?);
            Ok(())
        },
        || ndi_process(dir),
    );
    if let Err(e) = result {
        tracing::error!("engine: {e}");
    }
}
