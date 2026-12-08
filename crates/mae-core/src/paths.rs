//! Where Maestro keeps its own files. `MAESTRO_CONFIG_DIR` points somewhere
//! else (tests never touch the real ones).

use std::path::PathBuf;

pub fn config_dir() -> Option<PathBuf> {
    match std::env::var_os("MAESTRO_CONFIG_DIR") {
        Some(d) => Some(d.into()),
        None => Some(dirs::config_dir()?.join("maestro")),
    }
}
