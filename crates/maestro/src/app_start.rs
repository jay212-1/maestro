//! The start window: the list of songs over a banner. Sorted by a column or
//! in the person's own order, searched, opened, exported; new songs from a
//! small form, from recordings dropped here or from Blueprint. The files are
//! read beside the window.

use crate::app::App;
use crate::app_import::{file_title, Made, NewSongs};
use crate::app_stems::{is_audio, AUDIO};
use crate::look;
use crate::settings::{Settings, Sort};
use crate::theme;
use crate::ui_buttons::{button, icon_only, paint, Icon};
use crate::ui_kit::{c, hint, meta, r as radius, row_edge, sp, ts};
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Frame, Id, Key, Layout, Margin,
    Modifiers, Painter, Rect, Response, RichText, Role, Sense, Stroke, StrokeKind, TextureHandle,
    Ui, UiBuilder, Vec2, WidgetInfo,
};
use mae_core::library::{self, Entry};
use mae_core::show::{Song, Tempo, BPM};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant, SystemTime};

const BRAND: Color32 = theme::BRAND;
const TEXT: Color32 = theme::TEXT;
const MUTED: Color32 = theme::MUTED;
const LINE: Color32 = theme::LINE;

/// The files are looked at this often while the list is shown.
const LOOK: Duration = Duration::from_secs(5);
/// A file changed within this time is read again: some disks keep times only
/// to two seconds.
const SETTLED: Duration = Duration::from_secs(10);
/// Height of a song in the list, and of the line with the columns' names.
const ROW: f32 = 44.0;
const HEAD: f32 = 30.0;

// ---------------------------------------------------------- the songs' files

/// What the look at the files says, bit by bit: a network drive that is off
/// answers after many seconds.
enum News {
    /// Song files in the songs folder.
    Found(Vec<PathBuf>),
    Read(Vec<Entry>),
}

/// A line of the list.
#[derive(Clone, Debug, Default)]
struct Row {
    e: Entry,
    /// The file was read; until then only its name is known.
    read: bool,
    /// The title in small letters, to sort by.
    name: String,
    /// What the search looks in, in small letters.
    find: String,
    tick: bool,
}

impl Row {
    fn new(path: &Path, e: Option<&Entry>, tick: bool) -> Row {
        let read = e.is_some();
        let e = e.cloned().unwrap_or_else(|| Entry {
            path: path.to_path_buf(),
            title: file_title(path),
            ..Entry::default()
        });
        let file = file_title(path);
        Row {
            read,
            name: e.title.to_lowercase(),
            find: format!("{}\n{}\n{file}", e.title, e.notes).to_lowercase(),
            tick,
            e,
        }
    }

    /// It can be exported and copied: a song file that can be read.
    fn whole(&self) -> bool {
        self.read && self.e.problem.is_none() && self.e.songs == 1
    }
}

/// The list of songs: what is known of the files, and the lines as shown.
#[derive(Default)]
struct Songs {
    known: HashMap<PathBuf, Entry>,
    /// In the order of [`Settings::library`].
    rows: Vec<Row>,
    /// `rows` do not show what is known.
    stale: bool,
    /// The lines shown: places in `rows`, sorted and searched.
    order: Vec<usize>,
    /// What `order` was made for.
    order_for: Option<(Sort, bool, String)>,
    looking: Option<Receiver<News>>,
    looked: Option<Instant>,
    /// All files were read once.
    complete: bool,
}

impl Songs {
    /// What was found out since the last frame.
    fn take(&mut self, settings: &mut Settings) {
        let Some(rx) = self.looking.take() else {
            return;
        };
        loop {
            match rx.try_recv() {
                Ok(News::Found(files)) => {
                    if settings.take_in(&files) {
                        settings.save();
                    }
                }
                Ok(News::Read(entries)) => {
                    for e in entries {
                        self.learn(e);
                    }
                }
                Err(TryRecvError::Empty) => {
                    self.looking = Some(rx);
                    return;
                }
                Err(TryRecvError::Disconnected) => {
                    self.complete = true;
                    return;
                }
            }
        }
    }

    fn learn(&mut self, e: Entry) {
        if self.known.get(&e.path) != Some(&e) {
            self.known.insert(e.path.clone(), e);
            self.stale = true;
        }
    }

    /// Look at the files again if it is time. `now`: at once, also when a
    /// look is still waiting for a disk (it ends by itself).
    fn look(&mut self, settings: &Settings, now: bool, ctx: &egui::Context) {
        let ago = |t: Duration| self.looked.is_none_or(|l| l.elapsed() >= t);
        let unread = self.rows.iter().any(|r| !r.read) && ago(Duration::from_secs(1));
        let due = self.looking.is_none() && (ago(LOOK) || unread);
        ctx.request_repaint_after(LOOK);
        if !now && !due {
            return;
        }
        self.looked = Some(Instant::now());
        let (tx, rx) = channel();
        let dir = settings.songs_dir();
        let library = settings.library.clone();
        let hidden: HashSet<PathBuf> = settings.hidden.iter().cloned().collect();
        let (known, ctx) = (self.known.clone(), ctx.clone());
        let started = std::thread::Builder::new()
            .name("songs".into())
            .spawn(move || {
                look_at(&dir, library, &hidden, &known, |news| {
                    let heard = tx.send(news).is_ok();
                    ctx.request_repaint();
                    heard
                });
                // The end is news too: "no songs" instead of "looking".
                drop(tx);
                ctx.request_repaint();
            });
        self.looking = started.is_ok().then_some(rx);
    }

    /// The lines as the settings and the search want them. Costs next to
    /// nothing while nothing changed.
    fn arrange(&mut self, settings: &Settings, search: &str) {
        let same = self.rows.len() == settings.library.len()
            && self
                .rows
                .iter()
                .zip(&settings.library)
                .all(|(r, p)| r.e.path.as_os_str() == p.as_os_str());
        if self.stale || !same {
            let ticked: HashSet<PathBuf> = self
                .rows
                .iter()
                .filter(|r| r.tick)
                .map(|r| r.e.path.clone())
                .collect();
            self.rows = settings
                .library
                .iter()
                .map(|p| {
                    let mut row = Row::new(p, self.known.get(p), ticked.contains(p));
                    row.tick &= row.whole();
                    row
                })
                .collect();
            self.stale = false;
            self.order_for = None;
        }
        let want = (
            settings.sort,
            settings.descending,
            search.trim().to_lowercase(),
        );
        if self.order_for.as_ref() != Some(&want) {
            self.order = sorted(&self.rows, want.0, want.1, &want.2);
            self.order_for = Some(want);
        }
    }

    fn path_at(&self, place: usize) -> Option<&PathBuf> {
        let row = self.rows.get(*self.order.get(place)?)?;
        Some(&row.e.path)
    }

    /// Where in the list as shown `path` is.
    fn place_of(&self, path: &Path) -> Option<usize> {
        self.order
            .iter()
            .position(|k| self.rows.get(*k).is_some_and(|r| r.e.path == path))
    }

    /// The ticked songs in the order of the list, also those the search
    /// leaves out.
    fn ticked(&self, sort: Sort, descending: bool) -> Vec<PathBuf> {
        sorted(&self.rows, sort, descending, "")
            .into_iter()
            .filter_map(|k| self.rows.get(k))
            .filter(|r| r.tick)
            .map(|r| r.e.path.clone())
            .collect()
    }
}

/// Look at the song files, those in the songs folder first: they are on this
/// computer. `tell` is false when nobody listens any more.
fn look_at(
    dir: &Path,
    library: Vec<PathBuf>,
    hidden: &HashSet<PathBuf>,
    known: &HashMap<PathBuf, Entry>,
    tell: impl Fn(News) -> bool,
) {
    let mut files = match dir.as_os_str().is_empty() {
        true => Vec::new(),
        false => library::files_in(dir),
    };
    files.retain(|p| !hidden.contains(p));
    if !tell(News::Found(files.clone())) {
        return;
    }
    let near: HashSet<PathBuf> = files.iter().cloned().collect();
    files.extend(library.into_iter().filter(|p| !near.contains(p)));
    let mut read = Vec::new();
    let mut told = Instant::now();
    for path in files {
        read.push(read_entry(&path, known));
        if told.elapsed() > Duration::from_millis(100) {
            if !tell(News::Read(std::mem::take(&mut read))) {
                return;
            }
            told = Instant::now();
        }
    }
    tell(News::Read(read));
}

/// What the list shows of a file; read again only if it changed.
fn read_entry(path: &Path, known: &HashMap<PathBuf, Entry>) -> Entry {
    if let Some(e) = known.get(path).filter(|e| e.problem.is_none()) {
        let now = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        let settled = now
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|d| d > SETTLED);
        if settled && now == e.modified {
            return e.clone();
        }
    }
    // One file must not keep all others off the list.
    std::panic::catch_unwind(|| library::entry(path)).unwrap_or_else(|_| Entry {
        path: path.to_path_buf(),
        title: file_title(path),
        problem: Some("cannot be read".into()),
        ..Entry::default()
    })
}

/// The places in `rows` of the songs that have all words of `search`, sorted.
/// Equal ones stay in the person's own order.
fn sorted(rows: &[Row], sort: Sort, descending: bool, search: &str) -> Vec<usize> {
    let words: Vec<&str> = search.split_whitespace().collect();
    let mut out: Vec<(usize, &Row)> = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| words.iter().all(|w| r.find.contains(*w)))
        .collect();
    out.sort_by(|(_, a), (_, b)| compare(a, b, sort, descending));
    out.into_iter().map(|(i, _)| i).collect()
}

fn compare(a: &Row, b: &Row, sort: Sort, descending: bool) -> Ordering {
    let turn = |o: Ordering| if descending { o.reverse() } else { o };
    match sort {
        Sort::Own => Ordering::Equal,
        Sort::Title => turn(a.name.cmp(&b.name)),
        Sort::Tempo => known_first(a.e.bpm, b.e.bpm, |x, y| {
            turn(x.0.total_cmp(&y.0).then(x.1.total_cmp(&y.1)))
        }),
        Sort::Length => known_first(a.e.secs, b.e.secs, |x, y| turn(x.total_cmp(&y))),
        Sort::Changed => known_first(a.e.modified, b.e.modified, |x, y| turn(x.cmp(&y))),
    }
}

/// What is not known goes last, whichever way the list is sorted.
fn known_first<T>(a: Option<T>, b: Option<T>, compare: impl Fn(T, T) -> Ordering) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => compare(a, b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

// ------------------------------------------------------ the window's own state

/// The "New song" form.
#[derive(Clone, Debug)]
pub struct NewSong {
    pub title: String,
    /// The tempo is known; else it is found in the recording.
    pub known: bool,
    pub bpm: f64,
    pub beats: u32,
    pub unit: u32,
    pub recording: Option<PathBuf>,
    pub error: Option<String>,
    /// Just opened: the title gets the keyboard.
    fresh: bool,
}

impl Default for NewSong {
    fn default() -> Self {
        let t = Tempo::default();
        NewSong {
            title: String::new(),
            known: true,
            bpm: t.bpm,
            beats: t.beats,
            unit: t.unit,
            recording: None,
            error: None,
            fresh: true,
        }
    }
}

impl NewSong {
    fn song(&self) -> Song {
        let mut tempo = Tempo::default();
        if self.known {
            (tempo.bpm, tempo.beats, tempo.unit) = (self.bpm, self.beats, self.unit);
        }
        Song {
            id: 1,
            title: self.title.trim().to_string(),
            tempo: vec![tempo],
            ..Song::default()
        }
    }

    /// The recording to find the tempo in; without a title yet the song is
    /// called like it.
    fn take_recording(&mut self, file: PathBuf) {
        if self.title.trim().is_empty() {
            self.title = file_title(&file);
        }
        self.recording = Some(file);
        self.known = false;
        self.error = None;
    }
}

#[derive(Default)]
pub struct StartState {
    /// The "New song" form is open.
    pub form: Option<NewSong>,
    pub search: String,
    /// The song the keyboard is on.
    pub selected: Option<PathBuf>,
    /// Look at the files at once: a song was closed, made or split.
    pub refresh: bool,
    /// Song files being made beside the window.
    pub(crate) making: Option<Receiver<Made>>,
    songs: Songs,
    /// Scroll to the selected song.
    reveal: bool,
    /// The song being dragged to another place.
    drag: Option<PathBuf>,
    banner: Option<TextureHandle>,
}

impl StartState {
    /// Put the keyboard on a song and show it.
    pub(crate) fn select(&mut self, path: Option<PathBuf>) {
        if path.is_some() {
            self.selected = path;
            self.reveal = true;
        }
    }
}

/// What a click or a key in the list asks for.
enum Act {
    Open(PathBuf),
    Select(PathBuf),
    Copy(PathBuf),
    Export(Vec<PathBuf>),
    Show(PathBuf),
    Remove(PathBuf),
    Sort(Sort),
    Drag(PathBuf),
    /// Own order: into the gap before this place.
    Drop(PathBuf, usize),
}

/// A song title usable as a file name.
pub fn clean_name(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect::<String>()
        .trim()
        .trim_matches('.')
        .trim()
        .to_string()
}

impl App {
    /// Per frame, on every page: what was read of the files goes into the
    /// list. Never waits.
    pub fn poll_library(&mut self) {
        self.take_made_songs();
        self.start.songs.take(&mut self.settings);
        if self.doc.is_some() {
            return;
        }
        let now = std::mem::take(&mut self.start.refresh);
        self.start.songs.look(&self.settings, now, &self.ctx);
    }

    /// Open the "New song" form.
    pub fn open_new_form(&mut self) {
        self.start.form = Some(NewSong::default());
    }

    /// Make the song of the form and open it. With a recording its tempo is
    /// looked for at once.
    pub fn create_from_form(&mut self) {
        let Some(form) = self.start.form.clone() else {
            return;
        };
        let recording = form.recording.clone().filter(|_| !form.known);
        let done = match form.title.trim().is_empty() {
            true => Err("Give the song a title.".to_string()),
            false => self.create_song(form.song(), recording),
        };
        match done {
            Ok(()) => self.start.form = None,
            Err(e) => {
                if let Some(f) = &mut self.start.form {
                    f.error = Some(e);
                }
            }
        }
    }

    /// A new file for `song` in the songs folder, opened; with `recording` as
    /// its audio and the tempo found in there.
    fn create_song(&mut self, song: Song, recording: Option<PathBuf>) -> Result<(), String> {
        // Before there is a file: a song without its recording helps nobody.
        if let Some(f) = &recording {
            mae_audio::decode::info(f).map_err(|e| format!("{}: {e}", file_title(f)))?;
        }
        let dir = self.settings.songs_dir();
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("Could not make {}: {e}", dir.display()))?;
        let path = library::free_path(&dir, &song.title);
        if !self.create(&path, song) {
            let why = self.notice_text().map(str::to_string);
            return Err(why.unwrap_or_else(|| "The song could not be made.".into()));
        }
        self.start.select(Some(path));
        if let Some(f) = recording {
            self.add_stems(vec![f]);
            self.detect_tempo();
        }
        Ok(())
    }

    /// Recordings dropped on the start window. One: a new song, opened (or
    /// the recording of the form); several: a new song each.
    pub fn songs_from_audio(&mut self, files: Vec<PathBuf>) {
        let mut files: Vec<PathBuf> = files.into_iter().filter(|p| is_audio(p)).collect();
        if files.len() > 1 {
            self.start.form = None;
            return self.make_songs(NewSongs::Recordings(files));
        }
        let Some(file) = files.pop() else { return };
        if let Some(form) = &mut self.start.form {
            return form.take_recording(file);
        }
        let mut form = NewSong::default();
        form.take_recording(file.clone());
        if let Err(e) = self.create_song(form.song(), Some(file)) {
            self.say(e, theme::ERROR);
        }
    }

    fn choose_folder(&mut self) {
        if !self.dialogs {
            return;
        }
        let mut d = rfd::FileDialog::new();
        let now = self.settings.songs_dir();
        if now.is_dir() {
            d = d.set_directory(now);
        }
        if let Some(p) = d.pick_folder() {
            self.settings.folder = Some(p);
            self.settings.save();
            self.start.refresh = true;
        }
    }

    fn act(&mut self, act: Act) {
        match act {
            Act::Open(p) => {
                self.start.selected = Some(p.clone());
                self.open(&p);
            }
            Act::Select(p) => self.start.selected = Some(p),
            Act::Copy(p) => self.make_songs(NewSongs::Copy(p)),
            Act::Export(files) => self.export_files(files),
            Act::Show(p) => show_in_folder(&p),
            Act::Remove(p) => {
                // The keyboard goes on to the next song.
                let songs = &self.start.songs;
                let at = songs.place_of(&p);
                let next = at.and_then(|i| {
                    songs
                        .path_at(i + 1)
                        .or_else(|| songs.path_at(i.checked_sub(1)?))
                });
                self.start.selected = next.cloned();
                self.settings.remove(&p);
                self.say(
                    format!(
                        "\"{}\" is off the list. Its file was not deleted.",
                        file_title(&p)
                    ),
                    theme::OK,
                );
            }
            Act::Sort(sort) => {
                let s = &mut self.settings;
                (s.sort, s.descending) = next_sort(s.sort, s.descending, sort);
                s.save();
                self.start.reveal = true;
            }
            Act::Drag(p) => {
                self.start.selected = Some(p.clone());
                self.start.drag = Some(p);
            }
            Act::Drop(p, gap) => {
                if self.settings.move_to(&p, gap) {
                    self.settings.save();
                }
                self.start.select(Some(p));
            }
        }
    }

    // ----------------------------------------------------------- the page

    fn backdrop(&mut self, ui: &mut egui::Ui) -> Rect {
        let rect = ui.max_rect();
        let tex = self.start.banner.get_or_insert_with(|| {
            ui.ctx().load_texture(
                "maestro_banner",
                banner_image(1280, 720),
                egui::TextureOptions::LINEAR,
            )
        });
        // Cover: fill the window, crop what is too much; keep the right side.
        let [tw, th] = tex.size().map(|v| v as f32);
        let scale = (rect.width() / tw).max(rect.height() / th);
        let size = Vec2::new(tw * scale, th * scale);
        let min = pos2(rect.right() - size.x, rect.center().y - size.y / 2.0);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let p = ui.painter();
        p.rect_filled(rect, 0.0, theme::BG);
        p.image(tex.id(), Rect::from_min_size(min, size), uv, Color32::WHITE);
        rect
    }

    pub(crate) fn start_page(&mut self, ui: &mut Ui) {
        let rect = self.backdrop(ui);
        let act = self.start_keys(ui.ctx());
        if let Some(act) = act {
            self.act(act);
            if self.doc.is_some() {
                // The song's page comes with the next frame.
                ui.ctx().request_repaint();
                return;
            }
        }
        self.start.songs.arrange(&self.settings, &self.start.search);
        let pad = (rect.width() * 0.03).clamp(16.0, 64.0);
        let inner = Rect::from_min_max(
            pos2(rect.left() + pad, rect.top() + 16.0),
            pos2(rect.right() - pad, rect.bottom() - 8.0),
        );
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(inner)
                .layout(Layout::top_down(Align::Min)),
        );
        let mut act = None;
        {
            let ui = &mut child;
            self.start_head(ui);
            ui.add_space(sp::M);
            if let Some((text, color)) = self.notice().map(|(t, c)| (t.to_string(), c)) {
                notice(ui, color, &text);
                ui.add_space(sp::S);
            }
            act = self.list_tools(ui).or(act);
            ui.add_space(sp::S);
            let foot = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 28.0), inner.max);
            let card = Rect::from_min_max(
                pos2(inner.left(), ui.cursor().top()),
                pos2(inner.right(), foot.top() - 6.0),
            );
            let drop = ui.input(|i| {
                i.raw
                    .hovered_files
                    .iter()
                    .any(|f| f.path.as_deref().is_some_and(is_audio))
            });
            ui.painter().rect(
                card,
                CornerRadius::same(radius::L),
                c::BG1.gamma_multiply(0.94),
                Stroke::new(1.0, if drop { BRAND } else { LINE }),
                StrokeKind::Inside,
            );
            let mut list = ui.new_child(
                UiBuilder::new()
                    .id_salt("song list")
                    .max_rect(card.shrink(6.0))
                    .layout(Layout::top_down(Align::Min)),
            );
            act = self.song_list(&mut list).or(act);
            let mut foot = ui.new_child(
                UiBuilder::new()
                    .id_salt("song foot")
                    .max_rect(foot)
                    .layout(Layout::right_to_left(Align::Center)),
            );
            self.start_foot(&mut foot, drop);
        }
        let ctx = ui.ctx().clone();
        if let Some(act) = act {
            self.act(act);
        }
        self.new_song_window(&ctx);
    }

    /// Maestro, and what to do here.
    fn start_head(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
            maestro_mark(ui.painter(), r);
            ui.add_space(4.0);
            ui.label(RichText::new("Maestro").size(30.0).color(c::TEXT_STRONG));
            ui.label(meta(format!("Version {}", env!("CARGO_PKG_VERSION"))));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let b = button(Icon::Plus, "New song").primary().height(36.0);
                if ui
                    .add(b)
                    .on_hover_text("A click track for a song (Cmd/Ctrl+N)")
                    .clicked()
                {
                    self.open_new_form();
                }
                let b = button(Icon::Folder, "Open file…").height(36.0);
                if ui
                    .add(b)
                    .on_hover_text("A .maestro file from another folder; it joins the list")
                    .clicked()
                {
                    self.ask_open();
                }
                let b = button(Icon::Import, "From Blueprint").height(36.0);
                if ui
                    .add(b)
                    .on_hover_text("The songs of a Blueprint setlist, with their tempos")
                    .clicked()
                {
                    self.ask_import();
                }
                if ui
                    .add(icon_only(Icon::Info, "About Maestro").quiet().height(36.0))
                    .clicked()
                {
                    self.about_open = true;
                }
            });
        });
    }

    /// Over the list: the search, how many songs, what to do with the ticked
    /// ones.
    fn list_tools(&mut self, ui: &mut Ui) -> Option<Act> {
        let mut act = None;
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
            paint(ui.painter(), r, Icon::Search, MUTED);
            ui.add(
                egui::TextEdit::singleline(&mut self.start.search)
                    .id(search_id())
                    .hint_text("Search")
                    .desired_width(220.0),
            )
            .accessible_name("Search songs")
            .on_hover_text("Title or notes (Cmd/Ctrl+F)");
            if !self.start.search.is_empty()
                && ui
                    .add(icon_only(Icon::Close, "Clear search").quiet().small())
                    .clicked()
            {
                self.start.search.clear();
            }
            let (all, shown) = (self.start.songs.rows.len(), self.start.songs.order.len());
            let count = match (all, shown) {
                (0, _) => String::new(),
                (1, 1) => "1 song".into(),
                (a, s) if a == s => format!("{a} songs"),
                (a, s) => format!("{s} of {a} songs"),
            };
            ui.label(meta(count));
            if self.making_songs() {
                ui.spinner();
                ui.label(meta("Making songs…"));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let own = self.settings.sort == Sort::Own;
                let b = button(Icon::Move, "Own order").selected(own);
                if ui
                    .add(b)
                    .on_hover_text("Drag songs to where you want them (Alt+Up and Alt+Down too)")
                    .clicked()
                    && !own
                {
                    act = Some(Act::Sort(Sort::Own));
                }
                let n = self.start.songs.rows.iter().filter(|r| r.tick).count();
                if n == 0 {
                    return;
                }
                ui.add_space(sp::S);
                let words = match n {
                    1 => "Export 1 song".to_string(),
                    n => format!("Export {n} songs"),
                };
                if ui
                    .add_enabled(!self.exporting(), button(Icon::Export, words))
                    .on_hover_text("Each with its own export settings, one after the other")
                    .clicked()
                {
                    let s = &self.settings;
                    act = Some(Act::Export(self.start.songs.ticked(s.sort, s.descending)));
                }
                if ui
                    .add(icon_only(Icon::Close, "Untick all").quiet())
                    .clicked()
                {
                    for r in &mut self.start.songs.rows {
                        r.tick = false;
                    }
                }
            });
        });
        act
    }

    fn start_foot(&mut self, ui: &mut Ui, drop: bool) {
        let dir = self.settings.songs_dir();
        let b = button(Icon::Folder, "Songs folder…").quiet().small();
        if ui
            .add(b)
            .on_hover_text(format!("New songs go into {}", dir.display()))
            .clicked()
        {
            self.choose_folder();
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            let text = match drop {
                true => meta("Let go: a new song with this recording").color(BRAND),
                false => meta("Drop a recording here: Maestro makes a song and finds its tempo"),
            };
            ui.add(egui::Label::new(text).truncate());
        });
    }

    /// The columns' names and the songs.
    fn song_list(&mut self, ui: &mut Ui) -> Option<Act> {
        ui.spacing_mut().item_spacing.y = 0.0;
        // The scroll bar has its own place on the right.
        let width = (ui.available_width() - 12.0).max(0.0);
        let mut act = None;
        let (sort, descending) = (self.settings.sort, self.settings.descending);
        let st = &mut self.start;
        let songs = &mut st.songs;
        if songs.rows.is_empty() {
            ui.add_space(sp::XL);
            let text = match songs.complete {
                true => {
                    "No songs yet. Make one with \"New song\", or drop a recording here: \
                     Maestro finds its tempo."
                }
                false => "Looking for songs…",
            };
            look::empty(ui, Icon::Music, text);
            return None;
        }

        let (head, _) = ui.allocate_exact_size(vec2(width, HEAD), Sense::hover());
        let cols = Cols::new(head);
        // The tick over all others: for the songs shown.
        let can: Vec<usize> = songs
            .order
            .iter()
            .copied()
            .filter(|k| songs.rows.get(*k).is_some_and(Row::whole))
            .collect();
        let all = !can.is_empty() && can.iter().all(|k| songs.rows[*k].tick);
        let id = Id::unique("songs tick all");
        if tick_box(ui, cols.tick, id, all, !can.is_empty(), "Select all").clicked() {
            for k in can {
                songs.rows[k].tick = !all;
            }
        }
        let on = |s: Sort| (s == sort).then_some(descending);
        for (rect, name, by) in [
            (cols.title, "Title", Sort::Title),
            (cols.tempo, "Tempo", Sort::Tempo),
            (cols.length, "Length", Sort::Length),
            (cols.changed, "Changed", Sort::Changed),
        ] {
            if head_cell(ui, rect, name, on(by)).clicked() {
                act = Some(Act::Sort(by));
            }
        }
        ui.painter().text(
            cols.audio.left_center(),
            Align2::LEFT_CENTER,
            "Audio",
            FontId::proportional(ts::META),
            MUTED,
        );
        ui.painter()
            .hline(head.x_range(), head.bottom(), Stroke::new(1.0, LINE));

        if songs.order.is_empty() {
            ui.add_space(sp::L);
            look::empty(ui, Icon::Search, "No song has these words.");
            return act;
        }
        // Dragging makes sense only where all songs are, in this order.
        let own = sort == Sort::Own && st.search.trim().is_empty();
        if !own {
            st.drag = None;
        }
        let selected = st.selected.clone();
        let place = selected
            .as_deref()
            .filter(|_| st.reveal)
            .and_then(|p| songs.place_of(p));
        // A new song moves to its place once its file is read: follow it.
        st.reveal = place
            .and_then(|i| songs.rows.get(*songs.order.get(i)?))
            .is_some_and(|r| !r.read);
        let drag = &mut st.drag;
        let n = songs.order.len();
        egui::ScrollArea::vertical()
            .id_salt("songs")
            .auto_shrink([false, false])
            .show_rows(ui, ROW, n, |ui, range| {
                let (top, first) = (ui.max_rect().top(), range.start);
                let y = |i: usize| top + (i as f32 - first as f32) * ROW;
                if let Some(i) = place {
                    let x = ui.max_rect().x_range();
                    ui.scroll_to_rect(Rect::from_x_y_ranges(x, y(i)..=y(i + 1)), None);
                }
                for i in range {
                    let Some(k) = songs.order.get(i).copied() else {
                        continue;
                    };
                    let Some(row) = songs.rows.get_mut(k) else {
                        continue;
                    };
                    let how = How {
                        selected: selected.as_ref() == Some(&row.e.path),
                        own,
                        dragged: drag.as_ref() == Some(&row.e.path),
                    };
                    act = song_row(ui, width, row, how).or(act.take());
                }
                let Some(path) = drag.clone() else { return };
                let (at, down) = ui.input(|i| (i.pointer.interact_pos(), i.pointer.primary_down()));
                if let Some(at) = at {
                    let gap = gap_at(at.y - y(0), n);
                    let line = y(gap);
                    let p = ui.painter();
                    p.hline(line_range(ui, width), line, Stroke::new(2.0, BRAND));
                    // Near an edge the list moves on.
                    let clip = ui.clip_rect();
                    let step = if at.y < clip.top() + ROW * 0.5 {
                        10.0
                    } else if at.y > clip.bottom() - ROW * 0.5 {
                        -10.0
                    } else {
                        0.0
                    };
                    if step != 0.0 {
                        ui.scroll_with_delta_animation(
                            vec2(0.0, step),
                            egui::style::ScrollAnimation::none(),
                        );
                    }
                    if !down {
                        act = Some(Act::Drop(path, gap));
                    }
                }
                ui.ctx().request_repaint();
                if !down {
                    *drag = None;
                }
            });
        act
    }

    /// The keyboard in the list. Not while something else has it.
    fn start_keys(&mut self, ctx: &egui::Context) -> Option<Act> {
        if self.start.form.is_some()
            || self.importing.is_some()
            || egui::Popup::is_any_open(ctx)
            || ctx.memory(|m| m.top_modal_layer().is_some())
        {
            return None;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            ctx.memory_mut(|m| m.request_focus(search_id()));
        }
        let focus = ctx.memory(|m| m.focused());
        let typing = focus == Some(search_id());
        if focus.is_some() && !typing {
            return None;
        }
        let none = Modifiers::NONE;
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.start.drag = None;
            self.start.search.clear();
        }
        // With Alt first: the plain key takes it too.
        let (lift, sink, up, down, page_up, page_down, enter) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::ALT, Key::ArrowUp),
                i.consume_key(Modifiers::ALT, Key::ArrowDown),
                i.count_and_consume_key(none, Key::ArrowUp),
                i.count_and_consume_key(none, Key::ArrowDown),
                i.count_and_consume_key(none, Key::PageUp),
                i.count_and_consume_key(none, Key::PageDown),
                i.consume_key(none, Key::Enter),
            )
        });
        // In the search field these belong to the text.
        let (home, end, space) = match typing {
            true => (false, false, false),
            false => ctx.input_mut(|i| {
                (
                    i.consume_key(none, Key::Home),
                    i.consume_key(none, Key::End),
                    i.consume_key(none, Key::Space),
                )
            }),
        };
        let moved = up + down + page_up + page_down > 0 || home || end;
        if !(moved || lift || sink || enter || space) {
            return None;
        }
        // As the list is now: the search may have changed since.
        let st = &mut self.start;
        st.songs.arrange(&self.settings, &st.search);
        let n = st.songs.order.len();
        let at = st.selected.as_deref().and_then(|p| st.songs.place_of(p));
        if enter {
            return st.songs.path_at(at.unwrap_or(0)).cloned().map(Act::Open);
        }
        if space {
            let k = st.songs.order.get(at?).copied()?;
            if let Some(row) = st.songs.rows.get_mut(k) {
                row.tick = !row.tick && row.whole();
            }
            return None;
        }
        if lift || sink {
            if self.settings.sort != Sort::Own || !st.search.trim().is_empty() {
                return None;
            }
            let i = at?;
            let gap = if lift { i.checked_sub(1)? } else { i + 2 };
            return st.songs.path_at(i).cloned().map(|p| Act::Drop(p, gap));
        }
        let step = down as isize - up as isize + 10 * (page_down as isize - page_up as isize);
        let to = match (home, end) {
            (true, _) => 0,
            (_, true) => n.saturating_sub(1),
            _ => step_to(at, step, n),
        };
        let path = st.songs.path_at(to).cloned();
        st.select(path);
        None
    }

    fn new_song_window(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.start.form.take() else {
            return;
        };
        let dialogs = self.dialogs;
        let dir = self.settings.songs_dir();
        let (mut go, mut cancel, mut pressed) = (false, false, false);
        let r = look::modal(ctx, "new song").show(ctx, |ui| {
            ui.set_width(440.0);
            look::modal_head(ui, Icon::Plus, "New song");
            let l = ui.label(RichText::new("Title").color(MUTED));
            let edit = egui::TextEdit::singleline(&mut form.title)
                .hint_text("e.g. Opening")
                .desired_width(f32::INFINITY);
            let title = ui.add(edit).labelled_by(l.id);
            if form.fresh {
                title.request_focus();
            }
            if title.changed() {
                form.error = None;
            }
            ui.add_space(sp::M);
            ui.horizontal(|ui| {
                let known = &mut form.known;
                pressed |= look::choice(ui, known, true, Icon::Metronome, "I know the tempo");
                pressed |= look::choice(ui, known, false, Icon::Music, "Find it in a recording");
            });
            ui.add_space(sp::S);
            // As high with either choice: the buttons below stay in place.
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), 56.0),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_min_height(56.0);
                    match form.known {
                        true => pressed |= tempo_fields(ui, &mut form),
                        false => pressed |= recording_field(ui, &mut form, dialogs),
                    }
                },
            );
            ui.add_space(sp::S);
            let line = hint(format!("Goes into {}", dir.display()));
            ui.add(egui::Label::new(line).truncate());
            if let Some(e) = &form.error {
                ui.add_space(sp::XS);
                ui.label(RichText::new(e).color(theme::ERROR));
            }
            ui.add_space(sp::M);
            let ready = !form.title.trim().is_empty();
            ui.horizontal(|ui| {
                let b = button(Icon::Check, "Create song").primary().height(36.0);
                go = ui
                    .add_enabled(ready, b)
                    .on_disabled_hover_text("Give the song a title first")
                    .clicked();
                cancel = ui
                    .add(button(Icon::Close, "Cancel").quiet().height(36.0))
                    .clicked();
            });
            // Enter on a button presses only that.
            let enter = ui.input(|i| i.key_pressed(Key::Enter));
            go |= enter && ready && !cancel && !pressed && !form.fresh;
        });
        form.fresh = false;
        if go {
            self.start.form = Some(form);
            self.create_from_form();
        } else if !cancel && !r.should_close() {
            self.start.form = Some(form);
        }
    }
}

/// A click on a column's name: sorted by it, again: the other way round.
/// Changed starts with the latest.
fn next_sort(sort: Sort, descending: bool, wanted: Sort) -> (Sort, bool) {
    match sort == wanted {
        true => (sort, !descending),
        false => (wanted, wanted == Sort::Changed),
    }
}

/// The place `step` lines from `at`, on the list of `n`; from nowhere: an end.
fn step_to(at: Option<usize>, step: isize, n: usize) -> usize {
    let last = n.saturating_sub(1);
    match at {
        Some(i) => i.saturating_add_signed(step).min(last),
        None if step < 0 => last,
        None => 0,
    }
}

/// The gap between songs nearest to `y` from the top of a list of `n`.
fn gap_at(y: f32, n: usize) -> usize {
    ((y / ROW).round().max(0.0) as usize).min(n)
}

fn search_id() -> Id {
    Id::unique("songs search")
}

/// Show a file in Finder, Explorer or the file manager.
fn show_in_folder(path: &Path) {
    #[cfg(target_os = "macos")]
    let command = {
        let mut c = std::process::Command::new("open");
        c.arg("-R").arg(path);
        Some(c)
    };
    #[cfg(windows)]
    let command = {
        use std::os::windows::process::CommandExt;
        let mut c = std::process::Command::new("explorer");
        // Explorer wants the quotes around the path only.
        c.raw_arg(format!("/select,\"{}\"", path.display()));
        Some(c)
    };
    #[cfg(not(any(target_os = "macos", windows)))]
    let command: Option<std::process::Command> = None;
    match command {
        Some(mut c) if path.exists() => {
            if let Err(e) = c.spawn() {
                tracing::warn!("show in folder: {e}");
            }
        }
        _ => {
            if let Some(dir) = path.parent() {
                crate::app_files::open(dir);
            }
        }
    }
}

// ------------------------------------------------------------ the form's parts

/// True when a button of it was pressed.
fn tempo_fields(ui: &mut Ui, form: &mut NewSong) -> bool {
    let mut pressed = false;
    ui.horizontal(|ui| {
        let bpm = egui::DragValue::new(&mut form.bpm)
            .range(BPM)
            .speed(0.5)
            .max_decimals(2);
        ui.add(bpm).accessible_name("BPM");
        ui.label("BPM");
        ui.add_space(sp::L);
        ui.add(egui::DragValue::new(&mut form.beats).range(1..=32))
            .accessible_name("Beats in a bar");
        ui.label("/");
        let list = egui::ComboBox::from_id_salt("new song unit")
            .width(56.0)
            .selected_text(form.unit.to_string())
            .show_ui(ui, |ui| {
                for u in [1, 2, 4, 8, 16] {
                    let hit = ui.selectable_value(&mut form.unit, u, u.to_string());
                    pressed |= hit.clicked();
                }
            });
        pressed |= list.response.clicked();
    });
    ui.label(hint(
        "Quarter notes per minute. Changes of tempo are added in the song.",
    ));
    pressed
}

/// True when its button was pressed.
fn recording_field(ui: &mut Ui, form: &mut NewSong, dialogs: bool) -> bool {
    let mut pressed = false;
    ui.horizontal(|ui| {
        let b = button(Icon::Music, "Choose recording…");
        if ui.add(b).clicked() {
            pressed = true;
            if dialogs {
                let d = rfd::FileDialog::new().add_filter("Audio", &AUDIO);
                if let Some(f) = d.pick_file() {
                    form.take_recording(f);
                }
            }
        }
        let name = form.recording.as_deref().and_then(Path::file_name);
        let text = match name {
            Some(n) => RichText::new(n.to_string_lossy()).color(c::TEXT_STRONG),
            None => meta("or drop it on this window"),
        };
        ui.add(egui::Label::new(text).truncate());
    });
    ui.label(hint(match form.recording {
        Some(_) => "Maestro looks for the tempo as soon as the song is there.",
        None => "The recording can be added later, too.",
    }));
    pressed
}

// ------------------------------------------------------------ the list's parts

/// Where the columns are, in a line of the list.
struct Cols {
    tick: Rect,
    title: Rect,
    tempo: Rect,
    length: Rect,
    audio: Rect,
    changed: Rect,
    more: Rect,
}

impl Cols {
    fn new(line: Rect) -> Cols {
        let mut right = line.right();
        let mut from_right = |w: f32| {
            let r = Rect::from_min_max(pos2(right - w, line.top()), pos2(right, line.bottom()));
            right -= w;
            r
        };
        let more = from_right(34.0);
        let changed = from_right(108.0);
        let audio = from_right(72.0);
        let length = from_right(76.0);
        let tempo = from_right(150.0);
        let tick = Rect::from_min_max(line.min, pos2(line.left() + 34.0, line.bottom()));
        // Some air before the tempo: long titles end there.
        let end = (tempo.left() - 12.0).max(tick.right());
        let title = Rect::from_min_max(pos2(tick.right(), line.top()), pos2(end, line.bottom()));
        Cols {
            tick,
            title,
            tempo,
            length,
            audio,
            changed,
            more,
        }
    }
}

fn line_range(ui: &Ui, width: f32) -> egui::Rangef {
    let left = ui.max_rect().left();
    egui::Rangef::new(left, left + width)
}

/// The name of a column. `on`: the list is sorted by it, descending or not.
fn head_cell(ui: &mut Ui, rect: Rect, name: &str, on: Option<bool>) -> Response {
    let id = Id::unique(("songs column", name));
    let r = ui.interact(rect, id, Sense::click());
    r.widget_info(|| {
        WidgetInfo::selected(
            Role::Button,
            true,
            on.is_some(),
            format!("Sort by {}", name.to_lowercase()),
        )
    });
    let hot = r.hovered() || r.has_focus();
    let color = match (on.is_some(), hot) {
        (true, _) => c::TEXT_STRONG,
        (false, true) => TEXT,
        (false, false) => MUTED,
    };
    let p = ui.painter();
    let at = p.text(
        rect.left_center(),
        Align2::LEFT_CENTER,
        name,
        FontId::proportional(ts::META),
        color,
    );
    if let Some(descending) = on {
        let mark = Rect::from_center_size(pos2(at.right() + 11.0, at.center().y), Vec2::splat(9.0));
        let icon = if descending { Icon::Down } else { Icon::Up };
        paint(p, mark, icon, BRAND);
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A box to tick, in the middle of `place`.
fn tick_box(ui: &mut Ui, place: Rect, id: Id, on: bool, enabled: bool, name: &str) -> Response {
    let sense = match enabled {
        true => Sense::click(),
        false => Sense::hover(),
    };
    let r = ui.interact(place, id, sense);
    r.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, on, name));
    let square = Rect::from_center_size(place.center(), Vec2::splat(16.0));
    let p = ui.painter();
    let corner = CornerRadius::same(radius::S);
    let hot = enabled && (r.hovered() || r.has_focus());
    let edge = match (enabled, on || hot) {
        (false, _) => c::BG3,
        (true, true) => BRAND,
        (true, false) => c::LINE_STRONG,
    };
    let fill = if on { BRAND } else { c::BG0 };
    p.rect(
        square,
        corner,
        fill,
        Stroke::new(1.0, edge),
        StrokeKind::Inside,
    );
    if on {
        paint(p, square.shrink(3.5), Icon::Check, theme::ON_BRAND);
    }
    r
}

/// One line of text, cut with "…" where its place ends.
fn cut(p: &Painter, left: egui::Pos2, width: f32, text: &str, size: f32, color: Color32) {
    let font = FontId::proportional(size);
    let mut job = LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = TextWrapping::truncate_at_width(width.max(0.0));
    let g = p.layout_job(job);
    p.galley(pos2(left.x, left.y - g.size().y / 2.0), g, color);
}

/// How a song is drawn.
struct How {
    selected: bool,
    /// Its place can be changed by dragging.
    own: bool,
    dragged: bool,
}

fn song_row(ui: &mut Ui, width: f32, row: &mut Row, how: How) -> Option<Act> {
    let path = row.e.path.clone();
    // One id for all that is in the line: scrolling does not mix them up.
    ui.push_id(&path, |ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(width, ROW), Sense::hover());
        row_in(ui, rect, row, &how)
    })
    .inner
}

fn row_in(ui: &mut Ui, rect: Rect, row: &mut Row, how: &How) -> Option<Act> {
    let cols = Cols::new(rect);
    let sense = match how.own {
        true => Sense::click_and_drag(),
        false => Sense::click(),
    };
    let id = Id::unique(("song", &row.e.path));
    let r = ui.interact(rect, id, sense);
    r.widget_info(|| WidgetInfo::selected(Role::Button, true, how.selected, &row.e.title));

    let p = ui.painter();
    let corner = CornerRadius::same(radius::S);
    if how.selected || how.dragged {
        p.rect_filled(rect, corner, look::tint(0.18));
        row_edge(p, rect, BRAND);
    } else if ui.rect_contains_pointer(rect) {
        p.rect_filled(rect, corner, c::BG3);
    }
    row_words(p, &cols, row, how.own);

    let mut act = None;
    if r.double_clicked() || (r.has_focus() && ui.input(|i| i.key_pressed(Key::Enter))) {
        act = Some(Act::Open(row.e.path.clone()));
    } else if r.clicked() {
        if ui.input(|i| i.modifiers.command) {
            row.tick = !row.tick && row.whole();
        }
        act = Some(Act::Select(row.e.path.clone()));
    } else if r.secondary_clicked() {
        act = Some(Act::Select(row.e.path.clone()));
    } else if how.own && r.drag_started() {
        act = Some(Act::Drag(row.e.path.clone()));
    }
    let r = r.on_hover_text(row.e.path.display().to_string());
    r.context_menu(|ui| row_menu(ui, row, &mut act));

    let name = format!("Select {}", row.e.title);
    let tick = tick_box(ui, cols.tick, id.with("tick"), row.tick, row.whole(), &name);
    if tick.clicked() {
        row.tick = !row.tick;
    }
    if row.e.problem.is_some() {
        let place = Rect::from_min_max(cols.audio.min, cols.more.max);
        let mut side = ui.new_child(
            UiBuilder::new()
                .max_rect(place)
                .layout(Layout::right_to_left(Align::Center)),
        );
        let b = button(Icon::Close, "Remove").quiet().small();
        if side
            .add(b)
            .on_hover_text("Take it off the list; nothing is deleted")
            .clicked()
        {
            act = Some(Act::Remove(row.e.path.clone()));
        }
    } else {
        let place = Rect::from_center_size(cols.more.center(), Vec2::splat(26.0));
        let name = format!("More for {}", row.e.title);
        let more = ui.place(place, icon_only(Icon::More, name).quiet().small());
        egui::Popup::menu(&more).show(|ui| row_menu(ui, row, &mut act));
    }
    act
}

/// What is written in a line.
fn row_words(p: &Painter, cols: &Cols, row: &Row, own: bool) {
    let e = &row.e;
    let gone = e.problem.is_some();
    let quiet = gone || !row.read;
    let mut title = cols.title;
    if gone {
        let mark = pos2(title.left() + 7.0, title.center().y);
        let mark = Rect::from_center_size(mark, Vec2::splat(14.0));
        paint(p, mark, Icon::Warning, theme::WARN);
        title.min.x += 22.0;
        // Up to the button: the other columns have nothing to say.
        title.max.x = cols.audio.left() - 12.0;
    } else if own {
        let mark = pos2(title.left() + 5.0, title.center().y);
        let mark = Rect::from_center_size(mark, Vec2::splat(12.0));
        paint(p, mark, Icon::Move, c::OFF);
        title.min.x += 20.0;
    }
    let notes = e.notes.lines().map(str::trim).find(|l| !l.is_empty());
    let (below, color) = match &e.problem {
        Some(why) => (Some(why.clone()), theme::WARN),
        None if e.songs > 1 => (Some(format!("{} songs – open to split", e.songs)), BRAND),
        None => (notes.map(str::to_string), MUTED),
    };
    let mid = title.center().y;
    let y = if below.is_some() { mid - 8.0 } else { mid };
    let ink = if quiet { MUTED } else { c::TEXT_STRONG };
    cut(p, pos2(title.left(), y), title.width(), &e.title, 15.0, ink);
    if let Some(text) = below {
        let at = pos2(title.left(), mid + 10.0);
        cut(p, at, title.width(), &text, ts::META, color);
    }
    if gone {
        return;
    }
    let cell = |place: Rect, text: &str, color: Color32| {
        let at = place.left_center();
        cut(p, at, place.width() - 8.0, text, ts::BODY, color);
    };
    if !row.read {
        return cell(cols.tempo, "Reading…", MUTED);
    }
    if e.songs <= 1 {
        let tempo = tempo_text(e);
        let font = FontId::proportional(ts::BODY);
        let g = p.layout_no_wrap(tempo, font, TEXT);
        let used = g.size().x;
        let place = cols.tempo;
        p.galley(place.left_center() - vec2(0.0, g.size().y / 2.0), g, TEXT);
        let at = pos2(place.left() + used + 8.0, place.center().y);
        let room = place.width() - used - 16.0;
        if room > 20.0 {
            cut(p, at, room, &e.meter, ts::META, MUTED);
        }
        let secs = e.secs.map_or_else(|| "–".to_string(), length_text);
        cell(cols.length, &secs, TEXT);
        let audio = match e.stems {
            0 => "–".to_string(),
            1 => "1 file".to_string(),
            n => format!("{n} files"),
        };
        cell(cols.audio, &audio, if e.stems > 0 { TEXT } else { MUTED });
    }
    cell(cols.changed, &changed_text(e.modified), MUTED);
}

fn row_menu(ui: &mut Ui, row: &Row, act: &mut Option<Act>) {
    ui.set_min_width(180.0);
    let path = || row.e.path.clone();
    let mut item = |ui: &mut Ui, on: bool, text: &str, this: Act| {
        if ui.add_enabled(on, egui::Button::new(text)).clicked() {
            *act = Some(this);
            ui.close();
        }
    };
    item(ui, true, "Open", Act::Open(path()));
    item(ui, row.whole(), "Duplicate", Act::Copy(path()));
    item(ui, row.whole(), "Export", Act::Export(vec![path()]));
    item(ui, true, "Show in folder", Act::Show(path()));
    ui.separator();
    item(ui, true, "Remove from list", Act::Remove(path()));
}

/// "120", "118.5", "96–128"; "~" where the click follows the band.
fn tempo_text(e: &Entry) -> String {
    let one = |b: f64| {
        let text = format!("{b:.1}");
        text.strip_suffix(".0").map(str::to_string).unwrap_or(text)
    };
    let free = if e.free { "~" } else { "" };
    match e.bpm {
        None => "–".into(),
        Some((a, b)) if one(a) == one(b) => format!("{free}{}", one(a)),
        // Of the band's own beats nobody needs the tenths.
        Some((a, b)) if e.free => format!("~{a:.0}–{b:.0}"),
        Some((a, b)) => format!("{}–{}", one(a), one(b)),
    }
}

/// "3:07", "1:02:03".
fn length_text(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    match s / 3_600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

fn changed_text(at: Option<SystemTime>) -> String {
    let Some(at) = at else {
        return "–".into();
    };
    // A clock that is a little ahead: just now.
    ago(at.elapsed().map_or(0, |d| d.as_secs()))
}

/// "just now", "5 min ago", "3 days ago".
fn ago(secs: u64) -> String {
    let plural = |n: u64, what: &str| match n {
        1 => format!("1 {what} ago"),
        n => format!("{n} {what}s ago"),
    };
    match secs {
        0..60 => "just now".into(),
        60..3_600 => format!("{} min ago", secs / 60),
        3_600..86_400 => plural(secs / 3_600, "hour"),
        86_400..2_592_000 => plural(secs / 86_400, "day"),
        _ => plural(secs / 2_592_000, "month"),
    }
}

/// A message over the list.
fn notice(ui: &mut Ui, color: Color32, text: &str) {
    Frame::new()
        .fill(c::dim(color))
        .stroke(Stroke::new(1.0, color))
        .corner_radius(CornerRadius::same(radius::M))
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(text).color(TEXT)).wrap());
        });
}

/// The app icon: an orange metronome on a dark tile (as `assets/icon.svg`).
pub fn maestro_mark(p: &egui::Painter, r: Rect) {
    p.rect(
        r,
        CornerRadius::same(10),
        Color32::from_rgb(20, 23, 28),
        Stroke::new(1.0, Color32::from_rgb(42, 47, 56)),
        egui::StrokeKind::Inside,
    );
    let u = r.width() / 1024.0;
    let at = |x: f32, y: f32| pos2(r.left() + x * u, r.top() + y * u);
    let body = vec![
        at(420.0, 236.0),
        at(604.0, 236.0),
        at(748.0, 788.0),
        at(276.0, 788.0),
    ];
    p.add(egui::Shape::convex_polygon(
        body.clone(),
        BRAND.gamma_multiply(0.14),
        Stroke::NONE,
    ));
    p.add(egui::Shape::closed_line(body, Stroke::new(34.0 * u, BRAND)));
    p.line_segment(
        [at(316.0, 640.0), at(708.0, 640.0)],
        Stroke::new(34.0 * u, BRAND),
    );
    let arm = [at(512.0, 640.0), at(730.0, 270.0)];
    p.line_segment(arm, Stroke::new(66.0 * u, Color32::from_rgb(20, 23, 28)));
    let ink = Color32::from_rgb(255, 243, 232);
    p.line_segment(arm, Stroke::new(30.0 * u, ink));
    p.circle_filled(at(654.0, 399.0), 46.0 * u, ink);
}

/// The backdrop: a dark stage, warm light from the right, and a row of
/// clicks – a tall one on each first beat – that grows brighter towards the
/// beat that is playing now.
pub fn banner_image(w: usize, h: usize) -> egui::ColorImage {
    fn lin(c: [f32; 3]) -> [f32; 3] {
        c.map(|v| (v / 255.0).powf(2.2))
    }
    fn smooth(a: f32, b: f32, x: f32) -> f32 {
        let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }
    let top = lin([20.0, 15.0, 13.0]);
    let bottom = lin([6.0, 6.0, 8.0]);
    let warm = lin([60.0, 26.0, 8.0]);
    let orange = lin([249.0, 115.0, 22.0]);
    let ink = lin([255.0, 236.0, 214.0]);
    let a = w as f32 / h as f32;
    // A beat, in heights; the line of clicks; the beat playing now.
    let beat = 0.055;
    let line = 0.8;
    let now_u = 0.8;
    let now_k = (now_u * a / beat).round();
    let mut pixels = Vec::with_capacity(w * h);
    for py in 0..h {
        let v = py as f32 / h as f32;
        for px in 0..w {
            let u = px as f32 / w as f32;
            let x = u * a;
            let mut c = [0.0f32; 3];
            let base = smooth(0.0, 1.0, v);
            for k in 0..3 {
                c[k] = top[k] + (bottom[k] - top[k]) * base;
            }
            // Warm light from the right.
            let dx = u - 0.85;
            let dy = v - 0.55;
            let light = (-(dx * dx * 3.0 + dy * dy * 5.0)).exp();
            for k in 0..3 {
                c[k] += warm[k] * light * 0.9;
            }
            // The click nearest to this pixel.
            let n = (x / beat).round();
            let first = (n as i64).rem_euclid(4) == 0;
            let tall = if first { 0.17 } else { 0.075 };
            let ex = x - n * beat;
            let ey = ((v - line).abs() - tall / 2.0).max(0.0);
            let d = (ex * ex + ey * ey).sqrt();
            let core = smooth(0.0042, 0.0018, d);
            let glow = (-(d / 0.012).powi(2)).exp() * 0.35 + (-d / 0.06).exp() * 0.07;
            // Fades in from the left; the beat now is brightest; the beats to
            // come are dim.
            let reach = smooth(0.3, 0.62, u);
            let here = (-((n - now_k) / 1.2).powi(2)).exp();
            let past = if n <= now_k { 1.0 } else { 0.25 };
            let s = reach * past * (0.55 + 1.6 * here);
            for k in 0..3 {
                c[k] += (ink[k] * core * 0.7 + orange[k] * (glow + core * 0.4)) * s;
            }
            let shade = 0.35 + 0.65 * smooth(0.0, 0.55, u);
            let rgb = c.map(|v| ((v * shade).max(0.0).powf(1.0 / 2.2) * 255.0).min(255.0) as u8);
            pixels.push(Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
        }
    }
    egui::ColorImage::new([w, h], pixels)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// A row that was read; its path is its title.
    fn row(title: &str, bpm: Option<(f64, f64)>, secs: Option<f64>, at: Option<u64>) -> Row {
        let e = Entry {
            path: PathBuf::from(title),
            title: title.into(),
            bpm,
            secs,
            modified: at.map(|s| SystemTime::UNIX_EPOCH + Duration::from_secs(s)),
            songs: 1,
            ..Entry::default()
        };
        Row::new(&e.path.clone(), Some(&e), false)
    }

    fn list() -> Vec<Row> {
        vec![
            row("bridge", Some((120.0, 120.0)), Some(200.0), Some(3)),
            row("Alpha", None, None, None),
            row("coda", Some((90.0, 140.0)), Some(100.0), Some(1)),
            row("Delta", Some((120.0, 120.0)), None, Some(2)),
            row("alpha", Some((90.0, 95.0)), Some(200.0), Some(3)),
        ]
    }

    #[test]
    fn songs_are_sorted_and_the_unknown_goes_last() {
        let rows = list();
        let by = |sort, descending| sorted(&rows, sort, descending, "");
        assert_eq!(by(Sort::Own, false), [0, 1, 2, 3, 4]);
        assert_eq!(by(Sort::Own, true), [0, 1, 2, 3, 4]);
        // Large and small letters are the same; equal ones keep their order.
        assert_eq!(by(Sort::Title, false), [1, 4, 0, 2, 3]);
        assert_eq!(by(Sort::Title, true), [3, 2, 0, 1, 4]);
        assert_eq!(by(Sort::Tempo, false), [4, 2, 0, 3, 1]);
        assert_eq!(by(Sort::Tempo, true), [0, 3, 2, 4, 1]);
        assert_eq!(by(Sort::Length, false), [2, 0, 4, 1, 3]);
        assert_eq!(by(Sort::Length, true), [0, 4, 2, 1, 3]);
        assert_eq!(by(Sort::Changed, false), [2, 3, 0, 4, 1]);
        assert_eq!(by(Sort::Changed, true), [0, 4, 3, 2, 1]);
    }

    #[test]
    fn the_search_wants_all_words() {
        let mut rows = list();
        let mut e = rows[2].e.clone();
        e.notes = "Capo 2, from the Ballad".into();
        rows[2] = Row::new(&e.path.clone(), Some(&e), false);
        let find = |s: &str| sorted(&rows, Sort::Own, false, s);
        assert_eq!(find("alpha"), [1, 4]);
        assert_eq!(find("ballad  coda"), [2]);
        assert!(find("ballad alpha").is_empty());
        assert_eq!(find("").len(), 5);
    }

    #[test]
    fn a_column_turns_the_order_round() {
        assert_eq!(
            next_sort(Sort::Changed, true, Sort::Title),
            (Sort::Title, false)
        );
        assert_eq!(
            next_sort(Sort::Title, false, Sort::Title),
            (Sort::Title, true)
        );
        assert_eq!(
            next_sort(Sort::Title, false, Sort::Changed),
            (Sort::Changed, true)
        );
    }

    #[test]
    fn what_is_read_goes_into_the_list() {
        let mut settings = Settings {
            library: vec!["/b.maestro".into(), "/a.maestro".into()],
            sort: Sort::Title,
            descending: false,
            ..Settings::default()
        };
        let mut songs = Songs::default();
        songs.arrange(&settings, "");
        // Until the files are read: their names, nothing to tick.
        assert_eq!(songs.order, [1, 0]);
        assert_eq!(songs.rows[0].e.title, "b");
        assert!(!songs.rows[0].read && !songs.rows[0].whole());
        let entry = |path: &str, title: &str| Entry {
            path: path.into(),
            title: title.into(),
            songs: 1,
            ..Entry::default()
        };
        songs.learn(entry("/b.maestro", "Aria"));
        songs.learn(entry("/a.maestro", "Zebra"));
        songs.arrange(&settings, "");
        assert_eq!(songs.order, [0, 1]);
        songs.rows[1].tick = true;
        // The same again changes nothing.
        songs.learn(entry("/a.maestro", "Zebra"));
        assert!(!songs.stale);
        // A new file: the ticks stay with their songs.
        assert!(settings.take_in(&["/a.maestro".into(), "/c.maestro".into()]));
        songs.learn(entry("/c.maestro", "Middle"));
        songs.arrange(&settings, "");
        assert_eq!(songs.order, [0, 2, 1]);
        let zebra = [PathBuf::from("/a.maestro")];
        assert_eq!(songs.ticked(Sort::Title, false), zebra);
        assert_eq!(songs.place_of(Path::new("/a.maestro")), Some(2));
        assert_eq!(songs.path_at(1), Some(&PathBuf::from("/c.maestro")));
        // Gone: not exported any more.
        songs.learn(Entry {
            problem: Some("file not found".into()),
            ..entry("/a.maestro", "Zebra")
        });
        songs.arrange(&settings, "");
        assert!(songs.ticked(Sort::Title, false).is_empty());
    }

    #[test]
    fn a_look_reads_the_folder_and_the_list() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str| {
            let path = dir.path().join(name);
            let song = Song {
                title: name.into(),
                ..Song::default()
            };
            let show = library::single(&mae_core::Show::default(), &song);
            mae_core::file::save(&show, &path).unwrap();
            path
        };
        let (a, b, hidden) = (
            write("A.maestro"),
            write("B.maestro"),
            write("Hidden.maestro"),
        );
        let gone = dir.path().join("elsewhere/Gone.maestro");
        let found = std::cell::RefCell::new(Vec::new());
        let read = std::cell::RefCell::new(Vec::new());
        look_at(
            dir.path(),
            vec![gone.clone(), a.clone()],
            &HashSet::from([hidden]),
            &HashMap::new(),
            |news| {
                match news {
                    News::Found(f) => found.borrow_mut().extend(f),
                    News::Read(e) => read.borrow_mut().extend(e),
                }
                true
            },
        );
        assert_eq!(*found.borrow(), [a.clone(), b.clone()]);
        let read = read.into_inner();
        let paths: Vec<_> = read.iter().map(|e| e.path.clone()).collect();
        assert_eq!(paths, [a, b, gone], "each once, the folder first");
        assert!(read[0].problem.is_none() && read[2].problem.is_some());
    }

    #[test]
    fn dragging_and_keys_stay_on_the_list() {
        assert_eq!(gap_at(-30.0, 3), 0);
        assert_eq!(gap_at(ROW * 0.4, 3), 0);
        assert_eq!(gap_at(ROW * 0.6, 3), 1);
        assert_eq!(gap_at(ROW * 40.0, 3), 3);
        assert_eq!(step_to(None, 1, 5), 0);
        assert_eq!(step_to(None, -1, 5), 4);
        assert_eq!(step_to(Some(2), -10, 5), 0);
        assert_eq!(step_to(Some(2), 10, 5), 4);
        assert_eq!(step_to(None, 1, 0), 0);
    }

    /// In the smallest window (900 x 600) the columns do not lie on each other
    /// and the title has room.
    #[test]
    fn the_columns_fit_the_smallest_window() {
        let line = Rect::from_min_size(pos2(33.0, 200.0), vec2(822.0, ROW));
        let c = Cols::new(line);
        let all = [
            c.tick, c.title, c.tempo, c.length, c.audio, c.changed, c.more,
        ];
        for pair in all.windows(2) {
            assert!(pair[0].right() <= pair[1].left() + 0.01);
        }
        assert!(all.iter().all(|r| line.expand(0.01).contains_rect(*r)));
        assert!(c.title.width() > 300.0);
        // Far too narrow: nothing turns inside out.
        let c = Cols::new(Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, ROW)));
        assert!(c.title.width() >= 0.0);
    }

    #[test]
    fn names_and_numbers() {
        assert_eq!(clean_name("  Tour: 2027/28 "), "Tour- 2027-28");
        assert_eq!(ago(30), "just now");
        assert_eq!(ago(3_700), "1 hour ago");
        assert_eq!(ago(3 * 86_400), "3 days ago");
        assert_eq!(length_text(187.4), "3:07");
        assert_eq!(length_text(3_723.0), "1:02:03");
        let e = |bpm, free| Entry {
            bpm,
            free,
            ..Entry::default()
        };
        assert_eq!(tempo_text(&e(None, false)), "–");
        assert_eq!(tempo_text(&e(Some((120.0, 120.0)), false)), "120");
        assert_eq!(tempo_text(&e(Some((96.0, 118.5)), false)), "96–118.5");
        assert_eq!(tempo_text(&e(Some((96.2, 99.8)), true)), "~96–100");
    }

    #[test]
    fn a_recording_names_the_new_song() {
        let mut form = NewSong {
            bpm: 90.0,
            ..NewSong::default()
        };
        assert_eq!(form.song().tempo[0].bpm, 90.0);
        form.take_recording("/music/Opening.wav".into());
        assert_eq!((form.title.as_str(), form.known), ("Opening", false));
        // The tempo is not known: not the number typed before.
        assert_eq!(form.song().tempo[0], Tempo::default());
        form.title = "Mine".into();
        form.take_recording("/music/Other.wav".into());
        assert_eq!(form.title, "Mine");
    }
}
