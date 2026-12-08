//! The log file of a process: `<config>/logs/<name>.log`, the previous one
//! kept as `<name>.old.log`. `MAESTRO_LOG` sets the detail (as in Show Master).

use std::fs::OpenOptions;
use std::path::Path;
use std::sync::Mutex;

const MAX_BYTES: u64 = 5_000_000;

pub fn init(config: &Path, name: &str) {
    let dir = config.join("logs");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!("{name}.log"));
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_BYTES) {
        let _ = std::fs::rename(&path, dir.join(format!("{name}.old.log")));
    }
    if let Ok(file) = OpenOptions::new().create(true).append(true).open(&path) {
        let filter =
            tracing_subscriber::EnvFilter::try_from_env("MAESTRO_LOG").unwrap_or_else(|_| {
                tracing_subscriber::EnvFilter::new(
                    "warn,maestro=info,mae_engine=info,mae_audio=info",
                )
            });
        let _ = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_ansi(false)
            .with_writer(Mutex::new(file))
            .try_init();
    }
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current().name().unwrap_or("?").to_string();
        tracing::error!(%thread, "PANIC: {info}");
        usual(info);
    }));
}
