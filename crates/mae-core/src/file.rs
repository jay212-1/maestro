//! The song file (`.maestro`): JSON with a schema version, migrated step by
//! step on load and written atomically (a crash never leaves half a file).

use crate::show::{Show, SCHEMA_VERSION};
use serde_json::Value;
use std::fs;
use std::io::Write;
use std::path::Path;

pub const EXTENSION: &str = "maestro";

#[derive(Debug, thiserror::Error)]
pub enum FileError {
    #[error("{path}: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
    #[error("not a Maestro song file: {0}")]
    Parse(String),
    #[error("this song file was made by a newer Maestro (schema {0}); please update Maestro")]
    TooNew(u64),
}

pub(crate) fn io_err(path: &Path) -> impl FnOnce(std::io::Error) -> FileError + '_ {
    move |source| FileError::Io {
        path: path.display().to_string(),
        source,
    }
}

pub fn parse(text: &str) -> Result<Show, FileError> {
    // Text editors on Windows put a byte order mark first.
    let text = text.trim_start_matches('\u{feff}');
    let mut doc: Value = serde_json::from_str(text).map_err(|e| FileError::Parse(e.to_string()))?;
    let Some(obj) = doc.as_object_mut() else {
        return Err(FileError::Parse("expected a JSON object".into()));
    };
    let Some(version) = obj.get("schema_version").and_then(Value::as_u64) else {
        return Err(FileError::Parse("no schema_version".into()));
    };
    if version > u64::from(SCHEMA_VERSION) {
        return Err(FileError::TooNew(version));
    }
    // Migration steps go here: `if version < 2 { ... }` and so on.
    obj.insert("schema_version".into(), SCHEMA_VERSION.into());
    let mut show: Show =
        serde_json::from_value(doc).map_err(|e| FileError::Parse(e.to_string()))?;
    show.repair();
    Ok(show)
}

/// Next to the song file.
pub(crate) const BACKUP_DIR: &str = "Maestro backups";
/// Copies kept there.
const BACKUPS: usize = 20;

/// Keep a copy of the file as it is now (when a song is opened).
pub fn backup(path: &Path) -> std::io::Result<()> {
    let (Some(dir), Some(stem)) = (path.parent(), path.file_stem()) else {
        return Ok(());
    };
    let dir = dir.join(BACKUP_DIR);
    fs::create_dir_all(&dir)?;
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let prefix = format!("{}~", stem.to_string_lossy());
    fs::copy(path, dir.join(format!("{prefix}{secs:012}.{EXTENSION}")))?;
    let mut old: Vec<_> = fs::read_dir(&dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            // "Gala~x" is another song: only the time may follow.
            p.extension().is_some_and(|e| e == EXTENSION)
                && p.file_stem().is_some_and(|n| {
                    n.to_string_lossy()
                        .strip_prefix(&prefix)
                        .is_some_and(|t| t.len() == 12 && t.bytes().all(|b| b.is_ascii_digit()))
                })
        })
        .collect();
    old.sort();
    let extra = old.len().saturating_sub(BACKUPS);
    for p in old.drain(..extra) {
        fs::remove_file(p)?;
    }
    Ok(())
}

pub fn load(path: &Path) -> Result<Show, FileError> {
    parse(&fs::read_to_string(path).map_err(io_err(path))?)
}

pub fn save(show: &Show, path: &Path) -> Result<(), FileError> {
    let text = serde_json::to_string_pretty(show).map_err(|e| FileError::Parse(e.to_string()))?;
    atomic_write(path, text.as_bytes())
}

/// Write to a temporary file next to `path`, sync, then rename over it.
pub fn atomic_write(path: &Path, data: &[u8]) -> Result<(), FileError> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(dir).map_err(io_err(dir))?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("song");
    let tmp = dir.join(format!(".{name}.tmp-{}", std::process::id()));
    let written = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(io_err(path)(e));
    }
    if let Ok(d) = fs::File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn save_and_load_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Gala.maestro");
        let show = Show {
            name: "Gala".into(),
            ..Show::default()
        };
        save(&show, &path).unwrap();
        save(&show, &path).unwrap();
        assert_eq!(load(&path).unwrap(), show);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn backups_of_shows_with_similar_names_stay_apart() {
        let dir = tempfile::tempdir().unwrap();
        let backups = dir.path().join("Maestro backups");
        fs::create_dir_all(&backups).unwrap();
        let count = |start: &str| {
            fs::read_dir(&backups)
                .unwrap()
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with(start))
                .count()
        };
        for i in 0..25 {
            fs::write(backups.join(format!("Gala~{i:012}.maestro")), "x").unwrap();
            fs::write(backups.join(format!("Gala~x~{i:012}.maestro")), "x").unwrap();
        }
        let path = dir.path().join("Gala.maestro");
        save(&Show::default(), &path).unwrap();
        backup(&path).unwrap();
        assert_eq!(count("Gala~x~"), 25, "the other show keeps its copies");
        assert_eq!(count("Gala~"), 25 + BACKUPS);
        let new = fs::read_dir(&backups).unwrap().flatten().any(|e| {
            *e.file_name().to_string_lossy() > *"Gala~000000001000"
                && e.metadata().unwrap().len() > 1
        });
        assert!(new, "the newest copy is there");
    }

    #[test]
    fn song_ids_are_repaired() {
        let s = parse(
            r#"{"schema_version":1,"songs":[{"id":3},{"id":3},{},{"id":18446744073709551615}]}"#,
        )
        .unwrap();
        let ids: std::collections::HashSet<_> = s.songs.iter().map(|s| s.id).collect();
        assert_eq!(ids.len(), 4);
        assert_eq!(s.songs[0].id, 3);
        assert!(!ids.contains(&0));
    }

    #[test]
    fn refuses_newer_and_foreign_files() {
        assert!(matches!(
            parse(r#"{"schema_version": 99}"#),
            Err(FileError::TooNew(99))
        ));
        // Must not wrap around to a small number.
        assert!(matches!(
            parse(r#"{"schema_version": 4294967297}"#),
            Err(FileError::TooNew(_))
        ));
        for bad in ["", "[]", "{}", r#"{"name": 3, "schema_version": 1}"#] {
            assert!(matches!(parse(bad), Err(FileError::Parse(_))), "{bad}");
        }
    }
}
