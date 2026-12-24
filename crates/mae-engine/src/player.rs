//! Where the show is: the song the timecode is in and where in it, for the
//! conductor screens. Lives on a thread of its own in the engine. Its audio
//! output is the clock, and plays what is listened to in the editor.

use crate::clock::ClockMap;
use crate::player_tc::Follow;
use crate::timecode::{Heard, Input};
use mae_audio::output::Output;
use mae_audio::{gain, sound};
use mae_core::file::atomic_write;
use mae_core::ipc::{
    AudioSettings, AudioStatus, Device, Playing, Status, SyncSettings, TcSource, ToEngine,
};
use mae_core::show::{Id, Show, Song};
use mae_core::tempo::Timeline;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const TICK: Duration = Duration::from_millis(10);
/// An output whose clock stands still for this long is gone.
const STALLED: Duration = Duration::from_secs(1);
/// A lost device is tried again this often.
const RETRY: Duration = Duration::from_secs(2);
/// A new output's clock is watched this long before a song goes on there.
const SETTLE: Duration = Duration::from_millis(200);
/// An engine that crashed goes on if it is back within this time.
const RESUME: Duration = Duration::from_secs(15);

const AUDIO_FILE: &str = "audio.json";
const SYNC_FILE: &str = "sync.json";
const RESUME_FILE: &str = "resume.json";

#[derive(Serialize, Deserialize, Clone, Copy)]
struct Resume {
    song: Id,
    /// When its first click sounded, and when this was written (Unix, ms).
    start_ms: u64,
    saved_ms: u64,
}

pub(crate) struct Play {
    pub(crate) song: Song,
    time: Timeline,
    rate: u32,
    /// For the screen: new at every start and move.
    pub(crate) key: u64,
    /// The first click, on the output's clock and on the computer's.
    pub(crate) start: i64,
    pub(crate) start_at: Instant,
    start_ms: u64,
}

type Sounds = HashMap<(PathBuf, Option<SystemTime>, u32), Result<Arc<Vec<f32>>, String>>;

pub struct Player {
    config: PathBuf,
    /// False: never open a device (tests).
    audio: bool,
    pub(crate) starts: u64,
    pub(crate) sync: SyncSettings,
    pub(crate) input: Option<Input>,
    pub(crate) heard: Receiver<Heard>,
    pub(crate) follow: Follow,
    status: Arc<Mutex<Status>>,
    devices: Arc<Mutex<Vec<Device>>>,
    settings: AudioSettings,
    pub(crate) show: Show,
    dir: PathBuf,
    selected: Option<Id>,
    pub(crate) playing: Option<Play>,
    pub(crate) out: Option<Output>,
    /// A device that is being opened.
    opening: Option<Receiver<Result<Output, String>>>,
    /// It has to be opened again after that.
    again: bool,
    error: Option<String>,
    pub(crate) map: ClockMap,
    clock: u64,
    moved: Instant,
    tried: Instant,
    /// The song goes on at this time (the output is new).
    rejoin: Option<Instant>,
    sounds: Sounds,
    warnings: Vec<String>,
    resume: Option<Resume>,
    saved: Instant,
    preview: Option<Preview>,
}

type Fed = (rtrb::Consumer<f32>, mae_audio::preview::Feed);

/// A song listened to in the editor.
struct Preview {
    song: Id,
    /// Where it started.
    from: f64,
    /// Being made ready (long files take a moment).
    coming: Option<Receiver<Result<Fed, String>>>,
    feed: Option<mae_audio::preview::Feed>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

impl Player {
    pub fn new(
        config: &Path,
        audio: bool,
        status: Arc<Mutex<Status>>,
        devices: Arc<Mutex<Vec<Device>>>,
    ) -> Player {
        let now = Instant::now();
        let resume = config.join(RESUME_FILE);
        let found: Option<Resume> = read(&resume);
        let _ = std::fs::remove_file(resume);
        let (tx, heard) = channel();
        let sync: SyncSettings = read(&config.join(SYNC_FILE)).unwrap_or_default();
        let mut input = Input::new(tx, audio);
        input.apply(&sync);
        Player {
            sync,
            input: Some(input),
            heard,
            follow: Follow::default(),
            settings: read(&config.join(AUDIO_FILE)).unwrap_or_default(),
            config: config.to_path_buf(),
            audio,
            starts: 0,
            status,
            devices,
            show: Show::default(),
            dir: PathBuf::new(),
            selected: None,
            playing: None,
            out: None,
            opening: None,
            again: false,
            error: None,
            map: ClockMap::new(48_000, now),
            clock: 0,
            moved: now,
            tried: now,
            rejoin: None,
            sounds: Sounds::new(),
            warnings: Vec::new(),
            resume: found,
            saved: now,
            preview: None,
        }
    }

    /// Until Quit.
    pub fn run(mut self, commands: &Receiver<ToEngine>) {
        self.open();
        self.new_chaser();
        loop {
            self.tick();
            self.publish();
            match commands.recv_timeout(TICK) {
                Ok(ToEngine::Quit) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(c) => self.command(c),
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        self.stop();
    }

    fn command(&mut self, c: ToEngine) {
        match c {
            ToEngine::Load { show, dir } => self.load(*show, dir),
            ToEngine::Select { song } if self.show.song(song).is_some() => {
                self.selected = Some(song);
            }
            ToEngine::Next => self.step(1),
            ToEngine::Previous => self.step(-1),
            ToEngine::Audio { settings } => {
                let outs = |s: &AudioSettings| (s.device.clone(), channels(s));
                let reopen = outs(&settings) != outs(&self.settings);
                self.settings = settings;
                if let Ok(t) = serde_json::to_vec_pretty(&self.settings) {
                    if let Err(e) = atomic_write(&self.config.join(AUDIO_FILE), &t) {
                        tracing::error!("audio settings: {e}");
                    }
                }
                if reopen {
                    self.open();
                } else {
                    self.set_buses();
                }
            }
            ToEngine::Sync { settings } => {
                if let Ok(t) = serde_json::to_vec_pretty(&settings) {
                    if let Err(e) = atomic_write(&self.config.join(SYNC_FILE), &t) {
                        tracing::error!("timecode settings: {e}");
                    }
                }
                self.sync_settings(settings);
            }
            ToEngine::Preview {
                song,
                from,
                click_db,
                audio_db,
            } => self.preview(song, from, click_db, audio_db),
            ToEngine::PreviewStop => self.end_preview(),
            _ => {}
        }
    }

    // ------------------------------------------------------------ preview

    fn preview(&mut self, id: Id, from: f64, click_db: f32, audio_db: f32) {
        self.end_preview();
        let Some(song) = self.show.song(id).cloned() else {
            return;
        };
        let Some(rate) = self.out.as_ref().map(|o| o.rate) else {
            return;
        };
        let from = from.max(0.0);
        let (dir, click) = (self.dir.clone(), self.show.click.clone());
        let (tx, rx) = channel();
        // Files are opened, announcements read: the timecode must not wait.
        let made = std::thread::Builder::new()
            .name("mae-preview".into())
            .spawn(move || {
                let show = Show {
                    click,
                    ..Show::default()
                };
                let mut sounds = mae_audio::export::Sounds::new(&dir, rate);
                let at = (from * f64::from(rate)) as u64;
                let fed = mae_audio::export::part(&show, &song, &mut sounds).and_then(|part| {
                    mae_audio::preview::start(part, rate, at, gain(click_db), gain(audio_db))
                        .map_err(|e| e.to_string())
                });
                let _ = tx.send(fed);
            });
        match made {
            Ok(_) => {
                self.preview = Some(Preview {
                    song: id,
                    from,
                    coming: Some(rx),
                    feed: None,
                });
            }
            Err(e) => tracing::error!("preview: {e}"),
        }
    }

    fn end_preview(&mut self) {
        if let Some(p) = self.preview.take() {
            if let Some(feed) = p.feed {
                feed.stop();
            }
            if let Some(out) = &mut self.out {
                out.controller.end_stream();
            }
        }
    }

    /// Where the preview is; it ends when all of it is heard.
    fn preview_at(&mut self) -> Option<mae_core::ipc::PreviewAt> {
        let p = self.preview.as_mut()?;
        let out = self.out.as_mut()?;
        let ready = match p.coming.as_ref().map(Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => None,
            Some(Err(TryRecvError::Disconnected)) => Some(Err("it could not be read".into())),
            Some(Ok(r)) => Some(r),
        };
        match ready {
            Some(Ok((rx, feed))) => {
                out.controller.stream(rx);
                (p.coming, p.feed) = (None, Some(feed));
            }
            Some(Err(e)) => {
                tracing::warn!("preview: {e}");
                self.end_preview();
                return None;
            }
            None => {}
        }
        let (song, from) = (p.song, p.from);
        let Some(feed) = &p.feed else {
            return Some(mae_core::ipc::PreviewAt { song, secs: from });
        };
        let played = out.controller.streamed();
        if played >= feed.frames {
            self.end_preview();
            return None;
        }
        Some(mae_core::ipc::PreviewAt {
            song,
            secs: from + played as f64 / f64::from(out.rate),
        })
    }

    // --------------------------------------------------------------- show

    fn load(&mut self, show: Show, dir: PathBuf) {
        // Another show, or the song is gone: nobody could stop it there.
        if self
            .preview
            .as_ref()
            .is_some_and(|p| self.dir != dir || show.song(p.song).is_none())
        {
            self.end_preview();
        }
        self.show = show;
        self.dir = dir;
        if self.selected.is_none_or(|id| self.show.song(id).is_none()) {
            self.selected = self.show.songs.first().map(|s| s.id);
        }
        self.check();
        self.tc_loaded();
        let Some(r) = self.resume.take() else { return };
        let now = now_ms();
        let fresh = now.saturating_sub(r.saved_ms) < RESUME.as_millis() as u64;
        let ago = Duration::from_millis(now.saturating_sub(r.start_ms));
        if let (true, Some(song), Some(at)) = (
            fresh,
            self.show.song(r.song).cloned(),
            Instant::now().checked_sub(ago),
        ) {
            if let Some(mut p) = self.prepare(song) {
                tracing::warn!("going on with {} after a crash", p.song.title);
                p.start = self.map.sample_at(at);
                p.start_at = at;
                p.start_ms = r.start_ms;
                self.selected = Some(r.song);
                self.playing = Some(p);
                self.rejoin = Some(Instant::now() + SETTLE);
                // The timecode started it, and ends it.
                self.follow.by_tc = self.sync.source != TcSource::Off;
            }
        }
    }

    /// Find what does not work, e.g. a sound file that cannot be read.
    fn check(&mut self) {
        self.warnings.clear();
        let Some(rate) = self.out.as_ref().map(|o| o.rate) else {
            return;
        };
        let show = std::mem::take(&mut self.show);
        let dir = self.dir.clone();
        let mut used = Vec::new();
        for s in &show.songs {
            let time = Timeline::new(s);
            for (i, c) in s.cues.iter().enumerate() {
                let what = format!("{}, cue {} \"{}\"", s.title, i + 1, c.text);
                if !time.cues.iter().any(|t| t.index == i) {
                    self.warnings.push(format!(
                        "{what}: the song has no bar {} beat {}",
                        c.bar, c.beat
                    ));
                }
                if !c.audio.is_empty() {
                    let key = key(&dir, &c.audio, rate);
                    if let Err(e) = load_sound(&mut self.sounds, &key) {
                        self.warnings.push(format!("{what}: {}: {e}", c.audio));
                    }
                    used.push(key);
                }
            }
            if s.spoken_count && s.count_in > 0 {
                for n in 1..=s.count_in_beats() {
                    let file = mae_core::show::count_in_file(n);
                    let key = key(&dir, &file, rate);
                    if let Err(e) = load_sound(&mut self.sounds, &key) {
                        self.warnings
                            .push(format!("{}, spoken count-in: {file}: {e}", s.title));
                    }
                    used.push(key);
                }
            }
        }
        self.sounds.retain(|k, _| used.contains(k));
        for (a, b) in mae_core::tc::overlaps(&show) {
            let name = |id| show.song(id).map_or("?", |s| s.title.as_str());
            self.warnings
                .push(format!("{} runs into {} on the timecode", name(a), name(b)));
        }
        self.show = show;
    }

    fn step(&mut self, by: isize) {
        let songs = &self.show.songs;
        let at = songs.iter().position(|s| Some(s.id) == self.selected);
        let to = at.map_or(0, |i| i.saturating_add_signed(by));
        if let Some(s) = songs.get(to) {
            self.selected = Some(s.id);
        }
    }

    // ---------------------------------------------------------- transport

    fn prepare(&mut self, song: Song) -> Option<Play> {
        let rate = self.out.as_ref()?.rate;
        let time = Timeline::new(&song);
        self.starts += 1;
        Some(Play {
            key: self.starts,
            song,
            time,
            rate,
            start: 0,
            start_at: Instant::now(),
            start_ms: now_ms(),
        })
    }

    /// Start a song whose first click is at `start` (may be past).
    pub(crate) fn start_at(&mut self, song: Song, start: i64) {
        let id = song.id;
        let Some(mut p) = self.prepare(song) else {
            return;
        };
        p.start = start;
        p.start_at = self.map.instant_of(start);
        let ago = Instant::now()
            .saturating_duration_since(p.start_at)
            .as_millis() as u64;
        p.start_ms = now_ms().saturating_sub(ago);
        self.rejoin = None;
        self.playing = Some(p);
        self.selected = Some(id);
        self.save_resume();
    }

    pub(crate) fn stop(&mut self) {
        self.follow.by_tc = false;
        self.rejoin = None;
        self.playing = None;
        // Also a resume that was still waiting for its show.
        self.resume = None;
        let _ = std::fs::remove_file(self.config.join(RESUME_FILE));
    }

    fn save_resume(&mut self) {
        self.saved = Instant::now();
        let Some(p) = &self.playing else { return };
        let r = Resume {
            song: p.song.id,
            start_ms: p.start_ms,
            saved_ms: now_ms(),
        };
        // Not synced to disk: it has to survive this process, not a power cut.
        let path = self.config.join(RESUME_FILE);
        let tmp = path.with_extension("tmp");
        if let Ok(t) = serde_json::to_vec(&r) {
            let _ = std::fs::write(&tmp, t).and_then(|()| std::fs::rename(&tmp, &path));
        }
    }

    fn secs(p: &Play, map: &ClockMap) -> f64 {
        (map.sample_at(Instant::now()) - p.start) as f64 / f64::from(p.rate)
    }

    fn tick(&mut self) {
        self.opened();
        let now = Instant::now();
        let mut lost = self.out.is_none();
        if let Some(out) = &mut self.out {
            out.controller.clean();
            let clock = out.controller.clock();
            if clock != self.clock {
                self.clock = clock;
                self.moved = now;
                if let Some((sample, at)) = out.controller.heard() {
                    self.map.observe(sample, at);
                }
            }
            lost = out.failed();
        }
        lost |= self.stalled();
        let silent = self.out.as_ref().is_some_and(|o| o.device.is_empty());
        let back = silent
            && self.audio
            && self.opening.is_none()
            && now.duration_since(self.tried) > RETRY
            && {
                let d = lock(&self.devices);
                match &self.settings.device {
                    Some(n) => d.iter().any(|d| d.name == *n),
                    None => !d.is_empty(),
                }
            };
        if lost || back {
            if lost {
                tracing::error!("the audio output is gone");
            }
            self.open();
        }
        if self.rejoin.is_some_and(|t| now >= t) {
            self.rejoin = None;
            if let Some(p) = &mut self.playing {
                p.start = self.map.sample_at(p.start_at);
            }
        }
        if let (Some(p), None) = (&mut self.playing, self.rejoin) {
            // The output's clock counts, not the computer's.
            p.start_at = self.map.instant_of(p.start);
        }
        let over = self
            .playing
            .as_ref()
            .is_some_and(|p| self.rejoin.is_none() && Self::secs(p, &self.map) > p.time.end + 0.1);
        if over {
            let id = self.playing.as_ref().map(|p| p.song.id);
            self.stop();
            // Unless another one was prepared meanwhile.
            if self.selected == id {
                self.step(1);
            }
        } else if self.playing.is_some() && self.saved.elapsed() > Duration::from_secs(1) {
            self.save_resume();
        }
        self.chase();
    }

    // ------------------------------------------------------------- output

    /// Open the chosen device. Until it is there, and if it is not, play
    /// silently: another device might be the PA.
    fn open(&mut self) {
        if self
            .out
            .as_ref()
            .is_none_or(|o| !o.device.is_empty() || o.failed() || self.stalled())
        {
            let rate = self.out.as_ref().map_or(48_000, |o| o.rate);
            // Closed before it is opened again.
            self.out = None;
            match Output::silent(rate) {
                Ok(o) => self.take_output(o),
                Err(e) => tracing::error!("silent output: {e}"),
            }
        }
        if !self.audio {
            self.error = Some("no audio".into());
            return;
        }
        if self.opening.is_some() {
            // Not what is wanted any more.
            self.again = true;
            return;
        }
        // Can take seconds, and GO and STOP must not wait for it.
        let (device, channels) = (self.settings.device.clone(), channels(&self.settings));
        let (tx, rx) = channel();
        let made = std::thread::Builder::new()
            .name("mae-open".into())
            .spawn(move || {
                let _ = tx.send(Output::open(device, channels));
            });
        match made {
            Ok(_) => self.opening = Some(rx),
            Err(e) => {
                tracing::error!("audio: {e}");
                self.tried = Instant::now();
            }
        }
        self.error
            .get_or_insert_with(|| "opening the audio device".into());
    }

    fn opened(&mut self) {
        let Some(result) = self.opening.as_ref().map(Receiver::try_recv) else {
            return;
        };
        let result = match result {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("the audio device cannot be opened".into()),
            Ok(r) => r,
        };
        self.opening = None;
        self.tried = Instant::now();
        if std::mem::take(&mut self.again) {
            drop(result);
            self.open();
            return;
        }
        match result {
            Ok(o) => {
                tracing::info!(device = %o.device, rate = o.rate, channels = o.channels, "audio");
                self.error = None;
                self.take_output(o);
            }
            Err(e) => {
                if self.error.as_ref() != Some(&e) {
                    tracing::error!("audio: {e}");
                }
                self.error = Some(e);
            }
        }
    }

    fn stalled(&self) -> bool {
        // A device just opened may need a moment for its first sound.
        let most = if self.clock == 0 {
            STALLED * 5
        } else {
            STALLED
        };
        self.moved.elapsed() > most
    }

    /// Go on with this output.
    fn take_output(&mut self, out: Output) {
        let (rate, now) = (out.rate, Instant::now());
        let clock = out.controller.clock();
        // It went to the output that was there before.
        self.end_preview();
        self.out = Some(out);
        self.moved = now;
        self.clock = clock;
        self.map = ClockMap::new(rate, now);
        if let Some((sample, at)) = self.out.as_ref().and_then(|o| o.controller.heard()) {
            self.map.observe(sample, at);
        }
        self.set_buses();
        self.check();
        // Its samples count from 0 again.
        self.new_chaser();
        if let Some(mut p) = self.playing.take() {
            p.rate = rate;
            p.start = self.map.sample_at(p.start_at);
            self.playing = Some(p);
            self.rejoin = Some(now + SETTLE);
        }
    }

    fn set_buses(&self) {
        if let Some(o) = &self.out {
            let s = &self.settings;
            o.controller.set_bus(0, &s.click_out, gain(s.click_db));
            o.controller.set_bus(1, &s.say_out, gain(s.say_db));
        }
    }

    fn publish(&mut self) {
        let preview = self.preview_at();
        let playing = self.playing.as_ref().map(|p| {
            let secs = Self::secs(p, &self.map);
            let beat = p.time.beat_at(secs).or(p.time.beats.first());
            let (cue, next) = p.time.cues_at(secs);
            let text = |c: Option<&mae_core::tempo::CueAt>| {
                c.and_then(|c| p.song.cues.get(c.index))
                    .map(|c| c.text.clone())
                    .unwrap_or_default()
            };
            Playing {
                song: p.song.id,
                key: p.key,
                title: p.song.title.clone(),
                secs,
                length: p.time.end,
                bar: beat.map_or(1, |b| b.bar),
                beat: beat.filter(|_| secs >= 0.0).map_or(0, |b| b.beat),
                beats_in_bar: beat.map_or(4, |b| b.beats_in_bar),
                bpm: beat.map_or(0.0, |b| b.bpm),
                cue: text(cue),
                next_cue: text(next),
                next_in: next.map_or(0.0, |n| n.t - secs),
            }
        });
        let audio = self
            .out
            .as_ref()
            .map_or_else(AudioStatus::default, |o| AudioStatus {
                device: o.device.clone(),
                rate: o.rate,
                channels: o.channels,
                error: self.error.clone(),
            });
        let devices = lock(&self.devices).clone();
        let tc = self.tc_info();
        let mut status = lock(&self.status);
        let ndi = std::mem::take(&mut status.ndi);
        *status = Status {
            audio,
            settings: self.settings.clone(),
            devices,
            selected: self.selected,
            playing,
            warnings: self.warnings.clone(),
            sync: self.sync.clone(),
            tc,
            ndi,
            preview,
        };
    }
}

/// Outputs the device should have.
fn channels(s: &AudioSettings) -> usize {
    s.click_out
        .iter()
        .chain(&s.say_out)
        .map(|c| usize::from(*c) + 1)
        .max()
        .unwrap_or(2)
        .clamp(2, 64)
}

fn key(dir: &Path, file: &str, rate: u32) -> (PathBuf, Option<SystemTime>, u32) {
    let path = dir.join(file);
    let changed = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    (path, changed, rate)
}

fn load_sound(
    sounds: &mut Sounds,
    key: &(PathBuf, Option<SystemTime>, u32),
) -> Result<Arc<Vec<f32>>, String> {
    sounds
        .entry(key.clone())
        .or_insert_with(|| sound::read_wav(&key.0, key.2).map(Arc::new))
        .clone()
}
