//! The NDI runtime (from ndi.video, e.g. with NDI Tools), loaded at run time,
//! and a video sender. Copied from Lantern's `ndi.rs`, video only.
#![allow(unsafe_code)]

use libloading::Library;
use std::ffi::{c_char, c_void, CString};
use std::path::PathBuf;

pub const WEBSITE: &str = "https://ndi.video/tools/";

#[repr(C)]
struct SendCreate {
    name: *const c_char,
    groups: *const c_char,
    clock_video: bool,
    clock_audio: bool,
}

#[repr(C)]
struct VideoFrame {
    xres: i32,
    yres: i32,
    fourcc: u32,
    rate_n: i32,
    rate_d: i32,
    aspect: f32,
    format: i32,
    timecode: i64,
    data: *const u8,
    stride: i32,
    metadata: *const c_char,
    timestamp: i64,
}

const FOURCC_RGBX: u32 = u32::from_le_bytes(*b"RGBX");
/// NDIlib_send_timecode_synthesize
const SYNTHESIZE: i64 = i64::MAX;

type Handle = *mut c_void;

struct Api {
    _lib: Library,
    send_create: unsafe extern "C" fn(*const SendCreate) -> Handle,
    send_video: unsafe extern "C" fn(Handle, *const VideoFrame),
    send_destroy: unsafe extern "C" fn(Handle),
    /// Receivers connected (older runtimes may not have it).
    send_connections: Option<unsafe extern "C" fn(Handle, u32) -> i32>,
}

const LIB_NAME: &str = if cfg!(windows) {
    "Processing.NDI.Lib.x64.dll"
} else if cfg!(target_os = "macos") {
    "libndi.dylib"
} else {
    "libndi.so"
};

fn candidates() -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(PathBuf::from))
    {
        if cfg!(target_os = "macos") {
            v.push(
                dir.join("../Frameworks")
                    .join(LIB_NAME)
                    .display()
                    .to_string(),
            );
        }
        v.push(dir.join(LIB_NAME).display().to_string());
    }
    for var in ["NDI_RUNTIME_DIR_V6", "NDI_RUNTIME_DIR_V5"] {
        if let Ok(dir) = std::env::var(var) {
            v.push(format!("{dir}/{LIB_NAME}"));
        }
    }
    if cfg!(windows) {
        if let Some(pf) = std::env::var_os("ProgramFiles") {
            v.push(
                PathBuf::from(pf)
                    .join("NDI")
                    .join("NDI 6 Runtime")
                    .join("v6")
                    .join(LIB_NAME)
                    .display()
                    .to_string(),
            );
        }
    }
    if cfg!(target_os = "macos") {
        v.push("/usr/local/lib/libndi.dylib".into());
        v.push("/Library/NDI SDK for Apple/lib/macOS/libndi.dylib".into());
        v.push(
            "/Applications/NDI Video Monitor.app/Contents/Frameworks/libndi_advanced.dylib".into(),
        );
    }
    if cfg!(target_os = "linux") {
        v.push("libndi.so.6".into());
        v.push("libndi.so.5".into());
    }
    v.push(LIB_NAME.into());
    v
}

fn load() -> Result<Api, String> {
    for path in candidates() {
        // SAFETY: loading the NDI runtime and looking up its documented C functions.
        unsafe {
            let Ok(lib) = Library::new(&path) else {
                continue;
            };
            macro_rules! sym {
                ($n:literal) => {
                    match lib.get($n) {
                        Ok(s) => *s,
                        Err(e) => return Err(format!("NDI library incomplete: {e}")),
                    }
                };
            }
            let init: unsafe extern "C" fn() -> bool = sym!(b"NDIlib_initialize\0");
            if !init() {
                return Err("NDI does not run on this processor".into());
            }
            return Ok(Api {
                send_create: sym!(b"NDIlib_send_create\0"),
                send_video: sym!(b"NDIlib_send_send_video_v2\0"),
                send_destroy: sym!(b"NDIlib_send_destroy\0"),
                send_connections: lib
                    .get(b"NDIlib_send_get_no_connections\0")
                    .ok()
                    .map(|s| *s),
                _lib: lib,
            });
        }
    }
    Err(format!(
        "NDI runtime not found: install NDI Tools from {WEBSITE} and switch NDI on again."
    ))
}

/// One NDI source.
pub struct Sender {
    api: Api,
    handle: Handle,
    _name: CString,
    pub name: String,
    pub size: (u32, u32),
    pub fps: u32,
}

impl Drop for Sender {
    fn drop(&mut self) {
        // SAFETY: created in `start`, no longer used.
        unsafe { (self.api.send_destroy)(self.handle) };
    }
}

impl Sender {
    pub fn start(name: &str, size: (u32, u32), fps: u32) -> Result<Sender, String> {
        let api = load()?;
        let cname = CString::new(name).map_err(|_| "Invalid NDI name")?;
        let cfg = SendCreate {
            name: cname.as_ptr(),
            groups: std::ptr::null(),
            // Maestro keeps the rate itself (fixed times, see `Pace`).
            clock_video: false,
            clock_audio: false,
        };
        // SAFETY: valid settings; the sender is destroyed on drop.
        let handle = unsafe { (api.send_create)(&cfg) };
        if handle.is_null() {
            return Err("NDI could not create the source".into());
        }
        Ok(Sender {
            api,
            handle,
            _name: cname,
            name: name.into(),
            size,
            fps,
        })
    }

    /// Receivers watching, if the runtime says.
    pub fn receivers(&self) -> Option<u32> {
        let f = self.api.send_connections?;
        // SAFETY: the sender is alive; timeout 0 does not wait.
        u32::try_from(unsafe { f(self.handle, 0) }).ok()
    }

    /// RGBA pixels of `size`.
    pub fn send(&self, rgba: &[u8]) {
        let (w, h) = self.size;
        if rgba.len() != (w * h * 4) as usize {
            return;
        }
        let f = VideoFrame {
            xres: w as i32,
            yres: h as i32,
            fourcc: FOURCC_RGBX,
            rate_n: (self.fps * 1000) as i32,
            rate_d: 1000,
            aspect: w as f32 / h as f32,
            format: 1, // progressive
            timecode: SYNTHESIZE,
            data: rgba.as_ptr(),
            stride: (w * 4) as i32,
            metadata: std::ptr::null(),
            timestamp: 0,
        };
        // SAFETY: the frame points into `rgba`, alive during the (synchronous, clocked) call.
        unsafe { (self.api.send_video)(self.handle, &f) };
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs the NDI runtime"]
    fn a_frame_goes_out() {
        let s = Sender::start("Maestro unit test", (640, 480), 30).unwrap();
        let px = vec![255u8; 640 * 480 * 4];
        for _ in 0..10 {
            s.send(&px);
        }
        assert!(s.receivers().is_some());
    }
}
