//! Plays the songs. Lives on a thread of its own in the engine; the sound
//! itself is made on the audio thread and does not wait for this one.

use crate::clock::ClockMap;
use crate::player_tc::Follow;
use crate::timecode::{Heard, Input};
use mae_audio::output::Output;
use mae_audio::score::Score;
use mae_audio::{gain, sound};
use mae_core::file::atomic_write;
use mae_core::ipc::{
    AudioSettings, AudioStatus, Device, Phones, Playing, Status, SyncSettings, ToEngine,
};
use mae_core::show::{Click, Id, Show, Song};
use mae_core::tempo::Timeline;
use mae_net::Net;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const TICK: Duration = Duration::from_millis(10);
/// From GO to the first click.
const LEAD: f64 = 0.5;
/// The same without the lead: what the output needs.
const SHORT_LEAD: f64 = 0.06;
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
    click: Click,
    dir: PathBuf,
    time: Timeline,
    pub(crate) score: Arc<Score>,
    rate: u32,
    /// For the phones and the screen: new at every start and move.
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
    pub(crate) net: Option<Net>,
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
    /// A song listened to in the editor: it, where it started, the feed.
    preview: Option<(Id, f64, mae_audio::preview::Feed)>,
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
        net: Option<Net>,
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
            net,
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
        self.allow();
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
            ToEngine::Go => self.go(),
            ToEngine::Stop => {
                if let Some(p) = &self.playing {
                    tracing::info!("STOP {}", p.song.title);
                }
                self.stopped_by_hand();
                self.stop();
            }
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
            ToEngine::Panic => self.panic(),
            ToEngine::Resume => self.resume_tc(),
            ToEngine::Start { number } => {
                if let Some(s) = self.show.by_number(&number) {
                    self.selected = Some(s.id);
                    self.go();
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------ preview

    fn preview(&mut self, id: Id, from: f64, click_db: f32, audio_db: f32) {
        self.end_preview();
        let Some(song) = self.show.song(id).cloned() else {
            return;
        };
        if self.playing.is_some() {
            self.stopped_by_hand();
            self.stop();
        }
        let Some(rate) = self.out.as_ref().map(|o| o.rate) else {
            return;
        };
        let mut sounds = mae_audio::export::Sounds::new(&self.dir, rate);
        let part = match mae_audio::export::part(&self.show, &song, &mut sounds) {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!("preview {}: {e}", song.title);
                return;
            }
        };
        let at = (from.max(0.0) * f64::from(rate)) as u64;
        match mae_audio::preview::start(part, rate, at, gain(click_db), gain(audio_db)) {
            Ok((rx, feed)) => {
                if let Some(out) = &mut self.out {
                    out.controller.stream(rx);
                }
                self.preview = Some((id, from.max(0.0), feed));
            }
            Err(e) => tracing::error!("preview: {e}"),
        }
    }

    fn end_preview(&mut self) {
        if let Some((_, _, feed)) = self.preview.take() {
            feed.stop();
            if let Some(out) = &mut self.out {
                out.controller.end_stream();
            }
        }
    }

    /// Where the preview is; it ends when all of it is heard.
    fn preview_at(&mut self) -> Option<mae_core::ipc::PreviewAt> {
        let (id, from, feed) = self.preview.as_ref()?;
        let out = self.out.as_ref()?;
        let played = out.controller.streamed();
        if played >= feed.frames {
            self.end_preview();
            return None;
        }
        Some(mae_core::ipc::PreviewAt {
            song: *id,
            secs: from + played as f64 / f64::from(out.rate),
        })
    }

    // --------------------------------------------------------------- show

    fn load(&mut self, show: Show, dir: PathBuf) {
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
            }
        }
    }

    /// Read all sound files now, so that GO finds them in memory; find
    /// what does not work.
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
        let score = self.score(&song, &time, self.show.click, &self.dir.clone(), rate);
        self.starts += 1;
        Some(Play {
            key: self.starts,
            click: self.show.click,
            dir: self.dir.clone(),
            song,
            time,
            score,
            rate,
            start: 0,
            start_at: Instant::now(),
            start_ms: now_ms(),
        })
    }

    fn score(
        &mut self,
        song: &Song,
        time: &Timeline,
        click: Click,
        dir: &Path,
        rate: u32,
    ) -> Arc<Score> {
        let sounds = &mut self.sounds;
        Arc::new(Score::new(song, time, &click, rate, |file| {
            load_sound(sounds, &key(dir, file, rate)).ok()
        }))
    }

    fn go(&mut self) {
        let Some(song) = self.selected.and_then(|id| self.show.song(id)).cloned() else {
            return;
        };
        // A text has no click: GO moves on to what comes after it.
        if song.is_text() {
            self.step(1);
            return;
        }
        // A second press must not start the song over.
        if self.playing.as_ref().is_some_and(|p| p.song.id == song.id) {
            return;
        }
        let lead = if song.lead { LEAD } else { SHORT_LEAD };
        let Some(mut p) = self.prepare(song) else {
            return;
        };
        let Some(out) = &mut self.out else { return };
        p.start = out.controller.clock() as i64 + (lead * f64::from(out.rate)) as i64;
        p.start_at = self.map.instant_of(p.start);
        p.start_ms = now_ms() + (lead * 1000.0) as u64;
        tracing::info!("GO {}", p.song.title);
        if !out.controller.play(p.score.clone(), p.start) {
            tracing::error!("the audio output takes no commands");
        }
        self.rejoin = None;
        self.playing = Some(p);
        self.follow.by_tc = false;
        self.save_resume();
    }

    /// Start a song whose first click is at `start` (may be past).
    pub(crate) fn start_at(&mut self, song: Song, start: i64) {
        let id = song.id;
        let Some(mut p) = self.prepare(song) else {
            return;
        };
        let Some(out) = &mut self.out else { return };
        p.start = start;
        p.start_at = self.map.instant_of(start);
        let ago = Instant::now()
            .saturating_duration_since(p.start_at)
            .as_millis() as u64;
        p.start_ms = now_ms().saturating_sub(ago);
        out.controller.play(p.score.clone(), start);
        self.rejoin = None;
        self.playing = Some(p);
        self.selected = Some(id);
        self.save_resume();
    }

    pub(crate) fn stop(&mut self) {
        self.follow.by_tc = false;
        if let Some(out) = &mut self.out {
            out.controller.stop();
        }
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
            if let (Some(p), Some(out)) = (&mut self.playing, &mut self.out) {
                p.start = self.map.sample_at(p.start_at);
                out.controller.play(p.score.clone(), p.start);
            }
        }
        if let (Some(p), None) = (&mut self.playing, self.rejoin) {
            // The output's clock counts, not the computer's.
            p.start_at = self.map.instant_of(p.start);
        }
        let over = self.playing.as_ref().is_some_and(|p| {
            self.rejoin.is_none()
                && Self::secs(p, &self.map) > p.score.end as f64 / f64::from(p.rate) + 0.1
        });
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
            if p.rate != rate {
                p.score = self.score(&p.song, &p.time, p.click, &p.dir.clone(), rate);
                p.rate = rate;
            }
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
        let mut phones = Phones::default();
        if let Some(net) = &self.net {
            phones = net.phones();
            phones.urls = lock(&self.status).phones.urls.clone();
            match &self.playing {
                // After a crash: the phones go on until it is clear how.
                None if self.resume.is_some() => {}
                None => net.silence(),
                Some(p) => net.play(p.key, p.start_at, || (&p.song.title, &p.time, &p.click)),
            }
        }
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
            phones,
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
