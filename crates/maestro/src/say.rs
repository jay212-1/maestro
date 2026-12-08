//! Announcements: WAV files in "Announcements" next to the show. Copied
//! there, or spoken by the computer's own voice (offline, while editing).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const FOLDER: &str = "Announcements";

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Voice {
    #[default]
    German,
    English,
}

impl Voice {
    pub fn label(self) -> &'static str {
        match self {
            Voice::German => "German",
            Voice::English => "English",
        }
    }

    fn code(self) -> &'static str {
        match self {
            Voice::German => "de",
            Voice::English => "en",
        }
    }
}

/// A new file name in the folder for `wanted`.
fn place(dir: &Path, wanted: &str) -> std::io::Result<PathBuf> {
    let folder = dir.join(FOLDER);
    std::fs::create_dir_all(&folder)?;
    let clean: String = wanted
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || "-_ ".contains(c) {
                c
            } else {
                '_'
            }
        })
        .take(40)
        .collect();
    let clean = match clean.trim() {
        "" => "Announcement",
        c => c,
    };
    Ok((1..)
        .map(|n| match n {
            1 => folder.join(format!("{clean}.wav")),
            n => folder.join(format!("{clean} {n}.wav")),
        })
        .find(|p| !p.exists())
        .unwrap_or_default())
}

/// As the show file names it.
fn relative(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    format!("{FOLDER}/{name}")
}

/// Copy `file` next to the show in `dir`.
pub fn import(dir: &Path, file: &Path) -> Result<String, String> {
    if file.parent() == Some(&dir.join(FOLDER)) {
        return Ok(relative(file));
    }
    let name = file.file_stem().unwrap_or_default().to_string_lossy();
    let to = place(dir, &name).map_err(|e| e.to_string())?;
    std::fs::copy(file, &to).map_err(|e| e.to_string())?;
    Ok(relative(&to))
}

/// Let the computer speak `text` into a file next to the show. Takes a while.
pub fn speak(dir: &Path, text: &str, voice: Voice) -> Result<String, String> {
    let to = place(dir, text).map_err(|e| e.to_string())?;
    // The text goes through a file: it never becomes part of a command.
    let input = to.with_extension("txt");
    std::fs::write(&input, text).map_err(|e| e.to_string())?;
    let made = run(&input, &to, voice);
    let _ = std::fs::remove_file(&input);
    match made {
        Ok(()) if to.is_file() => Ok(relative(&to)),
        Ok(()) => Err("no file was made".into()),
        Err(e) => {
            let _ = std::fs::remove_file(&to);
            Err(e)
        }
    }
}

fn finish(c: &mut Command) -> Result<Vec<u8>, String> {
    let name = c.get_program().to_string_lossy().to_string();
    let o = c.output().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("{name} is not installed"),
        _ => format!("{name}: {e}"),
    })?;
    if o.status.success() {
        Ok(o.stdout)
    } else {
        Err(format!(
            "{name}: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        ))
    }
}

/// The best voice in the list of `say -v ?` for a language.
#[cfg(any(target_os = "macos", test))]
fn pick_voice(list: &str, voice: Voice) -> Option<String> {
    let found: Vec<&str> = list
        .lines()
        .filter_map(|l| {
            let l = l.split('#').next()?.trim();
            let (name, locale) = l.rsplit_once(char::is_whitespace)?;
            let lang = locale.split(['_', '-']).next()?;
            (lang == voice.code()).then_some(name.trim())
        })
        .collect();
    ["Anna", "Samantha", "Daniel"]
        .iter()
        .find(|n| found.contains(n))
        .or(found.first())
        .map(|n| n.to_string())
}

#[cfg(target_os = "macos")]
fn run(input: &Path, to: &Path, voice: Voice) -> Result<(), String> {
    let list = finish(Command::new("say").args(["-v", "?"]))?;
    let name = pick_voice(&String::from_utf8_lossy(&list), voice)
        .ok_or_else(|| format!("this Mac has no {} voice", voice.label()))?;
    let args: [&OsStr; 8] = [
        "-v".as_ref(),
        name.as_ref(),
        "-f".as_ref(),
        input.as_ref(),
        "-o".as_ref(),
        to.as_ref(),
        "--file-format=WAVE".as_ref(),
        "--data-format=LEI16@22050".as_ref(),
    ];
    finish(Command::new("say").args(args)).map(drop)
}

#[cfg(target_os = "windows")]
fn run(input: &Path, to: &Path, voice: Voice) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    const SCRIPT: &str = "$ErrorActionPreference = 'Stop'; \
        Add-Type -AssemblyName System.Speech; \
        $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
        $v = $s.GetInstalledVoices() | Where-Object { $_.Enabled -and \
            $_.VoiceInfo.Culture.TwoLetterISOLanguageName -eq $env:MAE_LANG } | \
            Select-Object -First 1; \
        if (-not $v) { throw 'no voice for this language is installed' }; \
        $s.SelectVoice($v.VoiceInfo.Name); \
        $s.SetOutputToWaveFile($env:MAE_OUT); \
        $s.Speak([IO.File]::ReadAllText($env:MAE_IN)); \
        $s.Dispose()";
    finish(
        Command::new("powershell")
            .args([
                OsStr::new("-NoProfile"),
                "-Command".as_ref(),
                SCRIPT.as_ref(),
            ])
            .env("MAE_IN", input)
            .env("MAE_OUT", to)
            .env("MAE_LANG", voice.code())
            .creation_flags(NO_WINDOW),
    )
    .map(drop)
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn run(input: &Path, to: &Path, voice: Voice) -> Result<(), String> {
    let args: [&OsStr; 6] = [
        "-v".as_ref(),
        voice.code().as_ref(),
        "-w".as_ref(),
        to.as_ref(),
        "-f".as_ref(),
        input.as_ref(),
    ];
    finish(Command::new("espeak-ng").args(args)).map(drop)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn files_land_next_to_the_show_and_replace_nothing() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("Refrain: los!.wav");
        std::fs::write(&src, "x").unwrap();
        let a = import(d.path(), &src).unwrap();
        let b = import(d.path(), &src).unwrap();
        assert_eq!(a, "Announcements/Refrain_ los_.wav");
        assert_eq!(b, "Announcements/Refrain_ los_ 2.wav");
        assert_eq!(import(d.path(), &d.path().join(&a)).unwrap(), a);
    }

    /// `cargo test -p maestro -- --ignored`: needs the voices.
    #[test]
    #[ignore]
    fn the_computer_speaks() {
        let d = tempfile::tempdir().unwrap();
        for (v, text) in [
            (Voice::German, "Refrain; $(x) -v"),
            (Voice::English, "-Chorus"),
        ] {
            let f = speak(d.path(), text, v).unwrap();
            let sound = mae_audio::sound::read_wav(&d.path().join(f), 48_000).unwrap();
            assert!(sound.len() > 10_000 && sound.iter().any(|s| s.abs() > 0.1));
        }
        // No text files stay behind.
        assert_eq!(std::fs::read_dir(d.path().join(FOLDER)).unwrap().count(), 2);
    }

    #[test]
    fn voices_are_found_by_language() {
        let l = "Albert              en_US    # Hello\n\
                 Eddy (Deutsch (Deutschland)) de_DE    # Hallo\n\
                 Anna                de_DE    # Hallo\n";
        assert_eq!(pick_voice(l, Voice::German).unwrap(), "Anna");
        assert_eq!(pick_voice(l, Voice::English).unwrap(), "Albert");
        assert_eq!(pick_voice("", Voice::English), None);
    }
}
