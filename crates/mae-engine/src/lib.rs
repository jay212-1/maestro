//! The engine runs in a process of its own, so a crash of the window (or of a
//! graphics driver) never stops the click. The same program is started again
//! with [`ENGINE_ARG`].
//!
//! * The window starts the engine and starts it again when it is gone ([`link`]).
//! * The engine starts the window again when it vanished without quitting
//!   ([`server`]).

pub mod clock;
pub mod link;
pub mod log;
pub mod ndi;
pub mod player;
mod player_tc;
pub mod server;
pub mod timecode;

use std::path::Path;
use std::process::{Child, Command, Stdio};

/// `maestro --engine` is the engine.
pub const ENGINE_ARG: &str = "--engine";
/// `maestro --show file.maestro` opens the file in SHOW mode.
pub const SHOW_ARG: &str = "--show";

/// Start a program that keeps running when this one ends or crashes.
pub fn spawn_detached(program: &Path, args: &[std::ffi::OsString]) -> std::io::Result<Child> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Its own group: Ctrl+C in a terminal does not reach it.
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    cmd.spawn()
}
