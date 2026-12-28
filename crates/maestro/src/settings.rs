//! Per-computer settings, in `<config dir>/maestro/settings.json`: the list
//! of songs and its order, the voice, what new songs start with.

use mae_core::export::Export;
use mae_core::paths::config_dir;
use mae_core::show::Click;
use mae_core::Show;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Songs opened last that are remembered.
const MAX_RECENT: usize = 10;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Opened last, the latest first.
    pub recent: Vec<PathBuf>,
    /// Who speaks announcements.
    pub voice: crate::say::Voice,
    /// The files in the list of songs, in the person's own order.
    pub library: Vec<PathBuf>,
    /// Taken off the list. The files are still there.
    pub hidden: Vec<PathBuf>,
    /// How the list is sorted.
    pub sort: Sort,
    pub descending: bool,
    /// Where songs are kept; none: [`default_dir`].
    pub folder: Option<PathBuf>,
    pub defaults: Defaults,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            recent: Vec::new(),
            voice: Default::default(),
            library: Vec::new(),
            hidden: Vec::new(),
            sort: Sort::Changed,
            // The latest first.
            descending: true,
            folder: None,
            defaults: Defaults::default(),
        }
    }
}

/// What the list of songs is sorted by.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    /// As the person dragged the songs.
    Own,
    Title,
    Tempo,
    Length,
    #[default]
    Changed,
}

/// What new songs start with: as in the song closed last.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Defaults {
    pub click: Option<Click>,
    pub export: Option<Export>,
    pub screen: Option<mae_core::show::Screen>,
}

/// Where songs go unless another folder is chosen: Documents/Maestro. With
/// `MAESTRO_CONFIG_DIR` (tests) a folder in there, never the real one.
pub fn default_dir() -> PathBuf {
    if std::env::var_os("MAESTRO_CONFIG_DIR").is_some() {
        return config_dir().map(|d| d.join("Songs")).unwrap_or_default();
    }
    dirs::document_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Documents")))
        .map(|d| d.join("Maestro"))
        .unwrap_or_default()
}

/// The settings in `text`; none if it is no settings file at all.
fn read(text: &str) -> Option<Settings> {
    let doc: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let all = doc.as_object()?;
    let mut s: Settings =
        serde_json::from_value(doc.clone()).unwrap_or_else(|_| readable_parts(all));
    // Up to 1.4 there were only recent shows: they start the list, once.
    if !all.contains_key("library") {
        s.library = s.recent.clone();
    }
    let mut seen = HashSet::new();
    s.library.retain(|p| seen.insert(p.clone()));
    Some(s)
}

/// One value that cannot be read must not cost the whole list of songs.
fn readable_parts(all: &Map<String, Value>) -> Settings {
    fn reads(key: &str, value: &Value) -> bool {
        let one: Map<String, Value> = std::iter::once((key.to_string(), value.clone())).collect();
        serde_json::from_value::<Settings>(Value::Object(one)).is_ok()
    }
    let good: Map<String, Value> = all
        .iter()
        .filter(|(k, v)| reads(k, v))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    serde_json::from_value(Value::Object(good)).unwrap_or_default()
}

impl Settings {
    pub fn load() -> Settings {
        let Some(path) = config_dir().map(|d| d.join("settings.json")) else {
            return Settings::default();
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Settings::default();
        };
        read(&text).unwrap_or_else(|| {
            tracing::error!("settings.json cannot be read; a copy is kept");
            let _ = std::fs::copy(&path, path.with_file_name("settings-unreadable.json"));
            Settings::default()
        })
    }

    pub fn save(&self) {
        let Some(dir) = config_dir() else { return };
        let done = serde_json::to_string_pretty(self)
            .map_err(|e| e.to_string())
            .and_then(|text| {
                mae_core::file::atomic_write(&dir.join("settings.json"), text.as_bytes())
                    .map_err(|e| e.to_string())
            });
        if let Err(e) = done {
            tracing::error!("settings: {e}");
        }
    }

    /// Where new songs go, and where songs are looked for.
    pub fn songs_dir(&self) -> PathBuf {
        self.folder.clone().unwrap_or_else(default_dir)
    }

    /// An empty project with the click, the export and the video's look of the song closed last.
    pub(crate) fn blank(&self) -> Show {
        let mut show = Show::default();
        if let Some(click) = self.defaults.click {
            show.click = click;
        }
        if let Some(export) = &self.defaults.export {
            show.export = export.clone();
        }
        if let Some(screen) = self.defaults.screen {
            show.screen = screen;
        }
        show
    }

    /// Put `path` first in the recent list, and into the list of songs.
    pub fn remember(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_path_buf());
        self.recent.truncate(MAX_RECENT);
        self.put(path);
        self.save();
    }

    /// Put `path` into the list of songs, at the end if it is new.
    pub fn add(&mut self, path: &Path) {
        self.add_all(std::slice::from_ref(&path.to_path_buf()));
    }

    pub fn add_all(&mut self, paths: &[PathBuf]) {
        for p in paths {
            self.put(p);
        }
        self.save();
    }

    /// Take `path` off the list. The file stays where it is.
    pub fn remove(&mut self, path: &Path) {
        self.take_off(path);
        self.save();
    }

    fn put(&mut self, path: &Path) {
        self.hidden.retain(|p| p != path);
        if !self.library.iter().any(|p| p == path) {
            self.library.push(path.to_path_buf());
        }
    }

    fn take_off(&mut self, path: &Path) {
        self.library.retain(|p| p != path);
        self.recent.retain(|p| p != path);
        if !self.hidden.iter().any(|p| p == path) {
            self.hidden.push(path.to_path_buf());
        }
    }

    /// Files found in the songs folder join the end of the list, unless they
    /// were taken off it. True if there was a new one. Not saved yet.
    pub(crate) fn take_in(&mut self, found: &[PathBuf]) -> bool {
        let known: HashSet<&PathBuf> = self.library.iter().chain(&self.hidden).collect();
        let new: Vec<PathBuf> = found
            .iter()
            .filter(|p| !known.contains(p))
            .cloned()
            .collect();
        let news = !new.is_empty();
        self.library.extend(new);
        news
    }

    /// Own order: `path` goes into the gap before the song at `gap` (after the
    /// last one: the number of songs). True if anything moved. Not saved yet.
    pub(crate) fn move_to(&mut self, path: &Path, gap: usize) -> bool {
        let Some(from) = self.library.iter().position(|p| p == path) else {
            return false;
        };
        let gap = gap.min(self.library.len());
        // The gaps on both sides of it are where it is now.
        if gap == from || gap == from + 1 {
            return false;
        }
        let p = self.library.remove(from);
        self.library
            .insert(if gap > from { gap - 1 } else { gap }, p);
        true
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use mae_core::show::ClickSound;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn old_settings_start_the_list_once() {
        let old = r#"{"recent": ["/a.maestro", "/b.maestro"],
            "screen": {"display": "Monitor", "latency_ms": 20}}"#;
        let mut s = read(old).unwrap();
        assert_eq!(s.library, paths(&["/a.maestro", "/b.maestro"]));
        assert_eq!((s.sort, s.descending), (Sort::Changed, true));
        // Taken off the list: it does not come back with the next start.
        s.take_off(Path::new("/a.maestro"));
        s.recent = paths(&["/a.maestro"]);
        let again = read(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(again, s);
        assert_eq!(again.library, paths(&["/b.maestro"]));
        // Also with nothing left on it.
        s.library.clear();
        let again = read(&serde_json::to_string(&s).unwrap()).unwrap();
        assert!(again.library.is_empty());
    }

    #[test]
    fn one_bad_value_does_not_cost_the_list() {
        let s = read(
            r#"{"library": ["/a.maestro", "/b.maestro", "/a.maestro"],
                "sort": "colour", "descending": false, "folder": "/songs"}"#,
        )
        .unwrap();
        assert_eq!(s.library, paths(&["/a.maestro", "/b.maestro"]));
        assert_eq!((s.sort, s.descending), (Sort::Changed, false));
        assert_eq!(s.songs_dir(), PathBuf::from("/songs"));
        assert!(read("not json").is_none());
        assert!(read("[]").is_none());
        assert_eq!(
            serde_json::to_string(&Sort::Own).unwrap(),
            "\"own\"",
            "the words in the file"
        );
    }

    #[test]
    fn found_files_join_the_end_of_the_list() {
        let mut s = Settings {
            library: paths(&["/c", "/a"]),
            hidden: paths(&["/h"]),
            ..Settings::default()
        };
        assert!(s.take_in(&paths(&["/a", "/b", "/c", "/h"])));
        assert_eq!(s.library, paths(&["/c", "/a", "/b"]), "own order stays");
        assert!(!s.take_in(&paths(&["/a", "/b", "/c", "/h"])));
        // Opened again by hand: it is back.
        s.put(Path::new("/h"));
        s.put(Path::new("/h"));
        assert_eq!(s.library, paths(&["/c", "/a", "/b", "/h"]));
        assert!(s.hidden.is_empty());
    }

    #[test]
    fn songs_move_in_their_own_order() {
        let order = |gap: usize, name: &str| {
            let mut s = Settings {
                library: paths(&["/a", "/b", "/c", "/d"]),
                ..Settings::default()
            };
            let moved = s.move_to(Path::new(name), gap);
            (moved, s.library)
        };
        assert_eq!(order(0, "/c"), (true, paths(&["/c", "/a", "/b", "/d"])));
        assert_eq!(order(4, "/a"), (true, paths(&["/b", "/c", "/d", "/a"])));
        assert_eq!(order(99, "/a"), (true, paths(&["/b", "/c", "/d", "/a"])));
        assert_eq!(order(3, "/a"), (true, paths(&["/b", "/c", "/a", "/d"])));
        let as_before = paths(&["/a", "/b", "/c", "/d"]);
        for (gap, name) in [(1, "/b"), (2, "/b"), (0, "/x")] {
            assert_eq!(order(gap, name), (false, as_before.clone()));
        }
    }

    #[test]
    fn new_songs_start_like_the_last_one() {
        let mut s = Settings::default();
        assert_eq!(s.blank(), Show::default());
        s.defaults.click = Some(Click {
            sound: ClickSound::Wood,
            ..Click::default()
        });
        assert_eq!(s.blank().click.sound, ClickSound::Wood);
    }
}
