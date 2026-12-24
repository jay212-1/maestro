//! Announcements: WAV files in "Announcements" next to the show. Copied
//! there, or spoken by the computer's own voice (offline, while editing).
//! The spoken numbers of the count-in are in its folder "Count-in".

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

pub use mae_core::show::{count_in_file, COUNT_IN_DIR};

pub const FOLDER: &str = "Announcements";

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Voice {
    #[default]
    German,
    English,
    French,
}

impl Voice {
    pub const ALL: [Voice; 3] = [Voice::German, Voice::English, Voice::French];

    pub fn label(self) -> &'static str {
        match self {
            Voice::German => "German",
            Voice::English => "English",
            Voice::French => "French",
        }
    }

    fn code(self) -> &'static str {
        match self {
            Voice::German => "de",
            Voice::English => "en",
            Voice::French => "fr",
        }
    }
}

/// A new, empty file in the folder for `wanted`. Made at once: two
/// announcements spoken at the same time must not get the same name.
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
    let mut n = 1;
    loop {
        let p = match n {
            1 => folder.join(format!("{clean}.wav")),
            n => folder.join(format!("{clean} {n}.wav")),
        };
        match std::fs::File::create_new(&p) {
            Ok(_) => return Ok(p),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e),
        }
    }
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
    if let Err(e) = std::fs::copy(file, &to) {
        let _ = std::fs::remove_file(&to);
        return Err(e.to_string());
    }
    Ok(relative(&to))
}

/// Let the computer speak `text` into a file next to the show. Takes a while.
pub fn speak(dir: &Path, text: &str, voice: Voice) -> Result<String, String> {
    let to = place(dir, text).map_err(|e| e.to_string())?;
    if let Err(e) = speak_into(&to, text, voice) {
        let _ = std::fs::remove_file(&to);
        return Err(e);
    }
    Ok(relative(&to))
}

/// Speak `text` into `to`, which is replaced only once the new file is whole.
fn speak_into(to: &Path, text: &str, voice: Voice) -> Result<(), String> {
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    let part = to.with_file_name(format!(".{name}.part.wav"));
    // The text goes through a file: it never becomes part of a command.
    let input = to.with_file_name(format!(".{name}.txt"));
    std::fs::write(&input, text).map_err(|e| e.to_string())?;
    let made = run(&input, &part, voice);
    let _ = std::fs::remove_file(&input);
    let made = match made {
        Ok(()) if part.is_file() => std::fs::rename(&part, to).map_err(|e| e.to_string()),
        Ok(()) => Err("no file was made".into()),
        Err(e) => Err(e),
    };
    if made.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    made
}

/// The path of `file` (as the show names it) if it is in the announcements folder.
fn inside(dir: &Path, file: &str) -> Option<PathBuf> {
    let p = Path::new(file);
    let plain = p
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)));
    (plain && p.starts_with(FOLDER) && p.components().count() > 1).then(|| dir.join(p))
}

/// Speak `text` again into the announcement `file`, in another voice perhaps.
pub fn speak_again(dir: &Path, file: &str, text: &str, voice: Voice) -> Result<(), String> {
    let to = inside(dir, file).ok_or("not an announcement file")?;
    speak_into(&to, text, voice)
}

/// Speak the count-in numbers 1 to `up_to`: the missing ones, or `again` all
/// of them (in a new voice perhaps).
pub fn speak_count(dir: &Path, up_to: u32, voice: Voice, again: bool) -> Result<(), String> {
    std::fs::create_dir_all(dir.join(COUNT_IN_DIR)).map_err(|e| e.to_string())?;
    for n in 1..=up_to {
        let to = dir.join(count_in_file(n));
        if again || !to.is_file() {
            speak_into(&to, &n.to_string(), voice)?;
        }
    }
    Ok(())
}

/// The count-in numbers 1 to `up_to` are all there.
pub fn count_is_complete(dir: &Path, up_to: u32) -> bool {
    (1..=up_to).all(|n| dir.join(count_in_file(n)).is_file())
}

/// An announcement file next to the show.
#[derive(Clone, Debug, PartialEq)]
pub struct File {
    /// As the show names it.
    pub name: String,
    pub bytes: u64,
    pub seconds: Option<f64>,
}

/// The WAV files of the announcements and the count-in, in order.
pub fn list(dir: &Path) -> Vec<File> {
    let mut all = Vec::new();
    for sub in [FOLDER, COUNT_IN_DIR] {
        let Ok(entries) = std::fs::read_dir(dir.join(sub)) else {
            continue;
        };
        let mut here: Vec<File> = entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                let wav = Path::new(&name)
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("wav"));
                (wav && !name.starts_with('.')).then(|| File {
                    name: format!("{sub}/{name}"),
                    bytes: e.metadata().map_or(0, |m| m.len()),
                    seconds: mae_audio::sound::wav_seconds(&e.path()),
                })
            })
            .collect();
        // Numbers in their order: 2 before 10.
        here.sort_by_key(|f| {
            let stem = f.name.rsplit('/').next().unwrap_or_default();
            let n = stem.trim_end_matches(".wav").parse::<u32>().ok();
            (n.is_none(), n, f.name.to_lowercase())
        });
        all.extend(here);
    }
    all
}

/// Delete an announcement file. Only files in the folder.
pub fn delete(dir: &Path, file: &str) -> Result<(), String> {
    let p = inside(dir, file).ok_or("not an announcement file")?;
    std::fs::remove_file(p).map_err(|e| e.to_string())
}

/// The announcements folder of the show in `dir`.
pub fn folder(dir: &Path) -> PathBuf {
    dir.join(FOLDER)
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
    let found: Vec<(&str, &str)> = list
        .lines()
        .filter_map(|l| {
            let l = l.split('#').next()?.trim();
            let (name, locale) = l.rsplit_once(char::is_whitespace)?;
            let lang = locale.split(['_', '-']).next()?;
            (lang == voice.code()).then_some((name.trim(), locale))
        })
        .collect();
    let home = match voice {
        Voice::German => "de_DE",
        Voice::English => "en_US",
        Voice::French => "fr_FR",
    };
    let named = ["Anna", "Samantha", "Daniel", "Thomas"]
        .iter()
        .find_map(|n| found.iter().find(|(f, _)| f == n));
    named
        .or_else(|| found.iter().find(|(_, l)| *l == home))
        .or(found.first())
        .map(|(n, _)| n.to_string())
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
            (Voice::French, "Refrain, tout le monde"),
        ] {
            let f = speak(d.path(), text, v).unwrap();
            let sound = mae_audio::sound::read_wav(&d.path().join(f), 48_000).unwrap();
            assert!(sound.len() > 10_000 && sound.iter().any(|s| s.abs() > 0.1));
        }
        // No text files stay behind.
        assert_eq!(std::fs::read_dir(d.path().join(FOLDER)).unwrap().count(), 3);
        speak_count(d.path(), 4, Voice::French, false).unwrap();
        assert!(count_is_complete(d.path(), 4));
        let f = "Announcements/-Chorus.wav";
        speak_again(d.path(), f, "Le refrain", Voice::French).unwrap();
        assert_eq!(list(d.path()).len(), 7, "no temporary files stay behind");
    }

    #[test]
    fn the_folder_lists_counts_in_order_and_deletes_only_its_own_files() {
        let d = tempfile::tempdir().unwrap();
        let count = d.path().join(COUNT_IN_DIR);
        std::fs::create_dir_all(&count).unwrap();
        for n in [10, 2, 1] {
            std::fs::write(count.join(format!("{n}.wav")), "x").unwrap();
        }
        std::fs::write(d.path().join(FOLDER).join("Intro.WAV"), "x").unwrap();
        std::fs::write(d.path().join(FOLDER).join(".Intro.wav.part.wav"), "x").unwrap();
        std::fs::write(d.path().join(FOLDER).join("notes.txt"), "x").unwrap();
        std::fs::write(d.path().join("Show.maestro"), "x").unwrap();
        let names: Vec<String> = list(d.path()).into_iter().map(|f| f.name).collect();
        assert_eq!(
            names,
            [
                "Announcements/Intro.WAV",
                "Announcements/Count-in/1.wav",
                "Announcements/Count-in/2.wav",
                "Announcements/Count-in/10.wav",
            ]
        );
        assert!(count_is_complete(d.path(), 2));
        assert!(!count_is_complete(d.path(), 3));
        for bad in [
            "Show.maestro",
            "Announcements/../Show.maestro",
            "/etc/hosts",
            "Announcements",
        ] {
            assert!(delete(d.path(), bad).is_err(), "{bad}");
        }
        assert!(d.path().join("Show.maestro").exists());
        delete(d.path(), "Announcements/Count-in/10.wav").unwrap();
        assert_eq!(list(d.path()).len(), 3);
    }

    #[test]
    fn voices_are_found_by_language() {
        let l = "Albert              en_US    # Hello\n\
                 Eddy (Deutsch (Deutschland)) de_DE    # Hallo\n\
                 Anna                de_DE    # Hallo\n";
        assert_eq!(pick_voice(l, Voice::German).unwrap(), "Anna");
        assert_eq!(pick_voice(l, Voice::English).unwrap(), "Albert");
        let fr = "Amélie              fr_CA    # Bonjour\n\
                  Thomas              fr_FR    # Bonjour\n";
        assert_eq!(pick_voice(fr, Voice::French).unwrap(), "Thomas");
        let fr = "Amélie              fr_CA    # Bonjour\n\
                  Flo (Französisch (Frankreich)) fr_FR    # Bonjour\n";
        assert_eq!(
            pick_voice(fr, Voice::French).unwrap(),
            "Flo (Französisch (Frankreich))"
        );
        assert_eq!(pick_voice(l, Voice::French), None);
        assert_eq!(pick_voice("", Voice::English), None);
    }
}
