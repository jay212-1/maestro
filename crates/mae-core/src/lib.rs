//! Maestro's core: a song's project and its file, the list of songs, and the
//! messages between the window and the listener. No devices, no threads, no
//! window.

pub mod blueprint;
pub mod export;
pub mod file;
pub mod ipc;
pub mod library;
pub mod paths;
pub mod show;
pub mod tc;
pub mod tempo;

pub use show::Show;
