//! FFmpeg, a program of its own (shipped next to Maestro, else the one on the
//! system), turns frames and a WAV file into an MP4.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

pub const STOPPED: &str = "Export stopped";

/// FFmpeg: next to Maestro (the packages ship it), else on the system.
pub fn ffmpeg() -> Option<PathBuf> {
    let name = match cfg!(windows) {
        true => "ffmpeg.exe",
        false => "ffmpeg",
    };
    let mut c: Vec<PathBuf> = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .as_deref()
        .and_then(Path::parent)
    {
        c.push(dir.join(name));
        c.push(dir.join("../lib/maestro").join(name));
    }
    if let Some(paths) = std::env::var_os("PATH") {
        c.extend(std::env::split_paths(&paths).map(|d| d.join(name)));
    }
    // A program started from the Finder does not get the shell's PATH.
    for d in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"] {
        c.push(Path::new(d).join(name));
    }
    c.into_iter().find(|p| p.is_file())
}

fn command(ffmpeg: &Path) -> Command {
    let mut c = Command::new(ffmpeg);
    c.args(["-hide_banner", "-loglevel", "error"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // no console window
    }
    c
}

/// How this FFmpeg writes H.264: not every build has every encoder. Those that
/// need no graphics card come first; they work everywhere.
fn encoder(ffmpeg: &Path, pixels_per_sec: f64) -> Result<Vec<String>, String> {
    let out = command(ffmpeg)
        .arg("-encoders")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("FFmpeg could not be started: {e}"))?;
    let list = String::from_utf8_lossy(&out.stdout).into_owned();
    let has = |name: &str| list.split_whitespace().any(|w| w == name);
    // Flat type on black needs little; 12 Mbit/s for 1080p50.
    let rate = format!(
        "{}k",
        (pixels_per_sec * 0.000_12).clamp(4_000.0, 60_000.0) as u64
    );
    let args: Vec<&str> = if has("libx264") {
        vec!["libx264", "-preset", "veryfast", "-crf", "16"]
    } else if has("libopenh264") {
        vec!["libopenh264", "-b:v", &rate]
    } else if has("h264_videotoolbox") {
        vec!["h264_videotoolbox", "-b:v", &rate]
    } else if has("h264_mf") {
        vec!["h264_mf", "-b:v", &rate]
    } else {
        return Err("this FFmpeg cannot write H.264 videos".into());
    };
    Ok(args.into_iter().map(String::from).collect())
}

pub struct Format {
    pub size: (u32, u32),
    pub fps: u32,
}

/// The sound: a WAV file, and FFmpeg's filter that makes it stereo.
pub struct Sound {
    pub file: PathBuf,
    pub filter: &'static str,
}

/// A video being written. Dropped before [`Writer::finish`], FFmpeg is stopped.
pub struct Writer {
    child: Child,
    stdin: Option<ChildStdin>,
    /// What FFmpeg complains about.
    said: Option<JoinHandle<String>>,
}

impl Writer {
    pub fn start(f: &Format, sound: Option<&Sound>, to: &Path) -> Result<Writer, String> {
        let ffmpeg = ffmpeg().ok_or("FFmpeg is missing: install Maestro again")?;
        let (w, h) = f.size;
        let speed = f64::from(w) * f64::from(h) * f64::from(f.fps);
        let encoder = encoder(&ffmpeg, speed)?;
        let mut c = command(&ffmpeg);
        c.args(["-y", "-f", "rawvideo", "-pix_fmt", "rgba"])
            .args(["-s", &format!("{w}x{h}"), "-r", &f.fps.to_string()])
            .args(["-i", "pipe:0"]);
        if let Some(s) = sound {
            c.arg("-i").arg(&s.file);
            c.args(["-map", "0:v", "-map", "1:a", "-af", s.filter]);
            c.args(["-c:a", "aac", "-b:a", "256k", "-ar", "48000"]);
        }
        c.args([
            "-vf",
            "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p",
        ])
        .arg("-c:v")
        .args(encoder)
        // A whole picture every second: players jump to it quickly.
        .args(["-g", &f.fps.to_string()])
        .args(["-colorspace", "bt709", "-color_primaries", "bt709"])
        .args(["-color_trc", "bt709", "-color_range", "tv"])
        .args(["-movflags", "+faststart", "-f", "mp4"])
        .arg(to)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
        let mut child = c
            .spawn()
            .map_err(|e| format!("FFmpeg could not be started: {e}"))?;
        let stdin = child.stdin.take();
        // Read all the time: a full pipe would hold FFmpeg up.
        let said = child.stderr.take().and_then(|mut e| {
            std::thread::Builder::new()
                .name("ffmpeg".into())
                .spawn(move || {
                    let mut all = Vec::new();
                    let _ = e.read_to_end(&mut all);
                    String::from_utf8_lossy(&all).into_owned()
                })
                .ok()
        });
        Ok(Writer { child, stdin, said })
    }

    /// Why FFmpeg stopped, in its words.
    fn reason(&mut self) -> String {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let said = self.said.take().and_then(|t| t.join().ok());
        let said = said.unwrap_or_default();
        tracing::warn!("ffmpeg: {}", said.trim());
        match said.lines().map(str::trim).rfind(|l| !l.is_empty()) {
            Some(l) => format!("the video could not be written: {l}"),
            None => "the video could not be written".into(),
        }
    }

    pub fn frame(&mut self, rgba: &[u8]) -> Result<(), String> {
        let written = match &mut self.stdin {
            Some(s) => s.write_all(rgba).is_ok(),
            None => false,
        };
        match written {
            true => Ok(()),
            false => Err(self.reason()),
        }
    }

    /// No more frames: wait until the file is complete.
    pub fn finish(mut self, cancel: &AtomicBool) -> Result<(), String> {
        drop(self.stdin.take());
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(STOPPED.into());
            }
            match self.child.try_wait() {
                Ok(Some(s)) if s.success() => return Ok(()),
                Ok(Some(_)) => return Err(self.reason()),
                Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                Err(e) => return Err(format!("FFmpeg: {e}")),
            }
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        drop(self.stdin.take());
        // Nothing happens if it has ended.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
