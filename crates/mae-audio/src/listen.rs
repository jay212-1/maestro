//! Listening to a song in the editor: a thread of the program that owns the
//! sound device and plays a song from where the window says. Whatever takes
//! time (opening a device, reading files) runs beside it, and nothing here
//! makes the window wait.

use crate::output::{no_audio_devices, Devices, Output};
use crate::{gain, sound, Awake};
use mae_core::file::atomic_write;
use mae_core::ipc::{AudioSettings, AudioStatus, Device, PreviewAt, Status, ToEngine};
use mae_core::show::{Id, Show};
use mae_core::tempo::Timeline;
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

/// How often the thread looks: while a song plays or a device opens, and else.
const TICK: Duration = Duration::from_millis(10);
const IDLE: Duration = Duration::from_millis(50);
/// The position goes to the window this often.
const STATUS_EVERY: Duration = Duration::from_millis(50);
/// An output whose clock stands still for this long is gone.
const STALLED: Duration = Duration::from_secs(1);
/// A lost device is tried again this often.
const RETRY: Duration = Duration::from_secs(2);
/// The list of devices is made anew this often, while nothing plays.
const DEVICES_EVERY: Duration = Duration::from_secs(3);
/// A song whose audio ended early is over after this time.
const RUN_OUT: Duration = Duration::from_secs(2);
/// A song is heard on outputs 1 and 2.
const CHANNELS: usize = 2;
/// Announcements are only tried out at this rate, not played.
const CHECK_RATE: u32 = 48_000;

const AUDIO_FILE: &str = "audio.json";

/// What the threads share with the window.
struct Shared {
    /// And when it was made.
    status: Mutex<(Status, Instant)>,
    devices: Mutex<Vec<Device>>,
    /// The listener was dropped.
    over: AtomicBool,
    repaint: Box<dyn Fn() + Send + Sync>,
}

/// Plays songs for the editor. Dropped: the sound ends.
pub struct Listener {
    tx: Sender<ToEngine>,
    shared: Arc<Shared>,
}

impl Listener {
    /// `config`: the folder of `audio.json` (`None`: the settings are not
    /// kept). `repaint` is called when the status changed (about 20 times a
    /// second while a song plays).
    pub fn start(
        config: Option<PathBuf>,
        repaint: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<Listener> {
        let shared = Arc::new(Shared {
            status: Mutex::new((Status::default(), Instant::now())),
            devices: Mutex::new(Vec::new()),
            over: AtomicBool::new(false),
            repaint: Box::new(repaint),
        });
        let (tx, commands) = channel();
        let s = shared.clone();
        std::thread::Builder::new()
            .name("mae-listen".into())
            .spawn(move || {
                let run = || Player::new(config, s.clone()).run(&commands);
                if catch_unwind(AssertUnwindSafe(run)).is_err() {
                    broke_down(&s);
                }
            })?;
        let listener = Listener { tx, shared };
        if !no_audio_devices() {
            let s = listener.shared.clone();
            // Without it a listener still plays on the system's default.
            if let Err(e) = std::thread::Builder::new()
                .name("mae-devices".into())
                .spawn(move || list_devices(&s))
            {
                tracing::error!("list of audio devices: {e}");
            }
        }
        Ok(listener)
    }

    /// Never waits.
    pub fn send(&self, m: ToEngine) {
        // Fails only when the thread broke down, and the status says so.
        let _ = self.tx.send(m);
    }

    /// The latest status, and when it was made.
    pub fn status_at(&self) -> (Status, Instant) {
        lock(&self.shared.status).clone()
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // Not joined: the window must not wait. The thread sees it at once,
        // as its commands end with this.
        self.shared.over.store(true, Relaxed);
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The thread panicked (the log has it): the window goes on without sound.
fn broke_down(shared: &Shared) {
    {
        let mut s = lock(&shared.status);
        s.0.preview = None;
        s.0.audio = AudioStatus {
            error: Some("listening broke down, please start Maestro again".into()),
            ..AudioStatus::default()
        };
        s.1 = Instant::now();
    }
    (shared.repaint)();
}

fn list_devices(shared: &Shared) {
    let mut all = Devices::default();
    while !shared.over.load(Relaxed) {
        // Asking the system can disturb the sound.
        let playing = {
            let s = lock(&shared.status);
            s.0.preview.is_some() && !s.0.audio.device.is_empty()
        };
        if !playing {
            let found = all.list();
            *lock(&shared.devices) = found;
        }
        std::thread::sleep(DEVICES_EVERY);
    }
}

type Fed = (rtrb::Consumer<f32>, crate::preview::Feed);

/// A song being listened to.
struct Preview {
    song: Id,
    click_db: f32,
    audio_db: f32,
    /// Where it started, and what is heard now (seconds).
    from: f64,
    at: f64,
    /// Being made ready (long files take a moment). Neither this nor `feed`:
    /// it waits for the device.
    coming: Option<Receiver<Result<Fed, String>>>,
    feed: Option<crate::preview::Feed>,
    /// Since when nothing more comes from the feed.
    ended: Option<Instant>,
    _awake: Awake,
}

/// An announcement's file and when it was changed.
type FileKey = (PathBuf, Option<SystemTime>);
/// Files that were tried, and what is wrong with them.
type Known = HashMap<FileKey, Option<String>>;

struct Player {
    config: Option<PathBuf>,
    /// False: never open a device.
    audio: bool,
    shared: Arc<Shared>,
    settings: AudioSettings,
    show: Show,
    dir: PathBuf,
    out: Option<Output>,
    /// A device that is being opened.
    opening: Option<Receiver<Result<Output, String>>>,
    /// It has to be opened again after that.
    again: bool,
    error: Option<String>,
    /// The output's clock, and when it last moved.
    clock: u64,
    moved: Instant,
    /// When a device was tried last.
    tried: Instant,
    preview: Option<Preview>,
    /// Why the last song could not be played.
    problem: Option<String>,
    /// The announcements being tried out, and to be tried again after that.
    checking: Option<Receiver<(Known, Vec<String>)>>,
    check_again: bool,
    known: Known,
    warnings: Vec<String>,
}

impl Player {
    fn new(config: Option<PathBuf>, shared: Arc<Shared>) -> Player {
        let now = Instant::now();
        let settings = config
            .as_ref()
            .and_then(|c| std::fs::read_to_string(c.join(AUDIO_FILE)).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Player {
            config,
            audio: !no_audio_devices(),
            shared,
            settings,
            show: Show::default(),
            dir: PathBuf::new(),
            out: None,
            opening: None,
            again: false,
            error: None,
            clock: 0,
            moved: now,
            tried: now,
            preview: None,
            problem: None,
            checking: None,
            check_again: false,
            known: Known::new(),
            warnings: Vec::new(),
        }
    }

    /// Until the listener is dropped.
    fn run(mut self, commands: &Receiver<ToEngine>) {
        self.open();
        while !self.shared.over.load(Relaxed) {
            let now = Instant::now();
            self.tick(now);
            self.publish(now);
            let busy = self.preview.is_some() || self.opening.is_some();
            match commands.recv_timeout(if busy { TICK } else { IDLE }) {
                Ok(c) => self.command(c),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        self.end_preview();
    }

    fn command(&mut self, c: ToEngine) {
        match c {
            ToEngine::Load { show, dir } => self.load(*show, dir),
            ToEngine::Audio { settings } => self.set_audio(settings),
            ToEngine::Preview {
                song,
                from,
                click_db,
                audio_db,
            } => self.listen(song, from, click_db, audio_db),
            ToEngine::PreviewStop => self.end_preview(),
        }
    }

    fn set_audio(&mut self, settings: AudioSettings) {
        let reopen = settings.device != self.settings.device;
        self.settings = settings;
        if let Some(c) = &self.config {
            let saved = serde_json::to_vec_pretty(&self.settings)
                .map_err(|e| e.to_string())
                .and_then(|t| atomic_write(&c.join(AUDIO_FILE), &t).map_err(|e| e.to_string()));
            if let Err(e) = saved {
                tracing::error!("audio settings: {e}");
            }
        }
        if reopen {
            self.open();
        }
    }

    fn load(&mut self, show: Show, dir: PathBuf) {
        // Another file, or the song is gone: it could not be stopped there.
        if self
            .preview
            .as_ref()
            .is_some_and(|p| self.dir != dir || show.song(p.song).is_none())
        {
            self.end_preview();
        }
        self.show = show;
        self.dir = dir;
        self.check();
    }

    fn tick(&mut self, now: Instant) {
        self.opened();
        self.checked();
        self.watch(now);
        self.make_ready();
        self.follow(now);
    }

    // ---------------------------------------------------------- the song

    fn listen(&mut self, song: Id, from: f64, click_db: f32, audio_db: f32) {
        self.end_preview();
        self.problem = None;
        if self.show.song(song).is_none() {
            return;
        }
        let from = from.max(0.0);
        self.preview = Some(Preview {
            song,
            click_db,
            audio_db,
            from,
            at: from,
            coming: None,
            feed: None,
            ended: None,
            _awake: crate::keep_awake(),
        });
    }

    /// Mix a song that waits, on a thread of its own: files are opened,
    /// announcements read.
    fn make_ready(&mut self) {
        // A device that is being opened would cut off its beginning.
        if self.opening.is_some() {
            return;
        }
        let Some(rate) = self.out.as_ref().map(|o| o.rate) else {
            return;
        };
        let Some(p) = &mut self.preview else { return };
        if p.coming.is_some() || p.feed.is_some() {
            return;
        }
        let Some(song) = self.show.song(p.song).cloned() else {
            self.preview = None;
            return;
        };
        let show = Show {
            click: self.show.click,
            ..Show::default()
        };
        let dir = self.dir.clone();
        let (click, audio) = (gain(p.click_db), gain(p.audio_db));
        let at = (p.from * f64::from(rate)) as u64;
        let (tx, rx) = channel();
        let made = std::thread::Builder::new()
            .name("mae-preview".into())
            .spawn(move || {
                let mut sounds = crate::export::Sounds::new(&dir, rate);
                let fed = crate::export::part(&show, &song, &mut sounds).and_then(|part| {
                    crate::preview::start(part, rate, at, click, audio).map_err(|e| e.to_string())
                });
                // Not wanted any more: the feed ends when it is dropped.
                let _ = tx.send(fed);
            });
        match made {
            Ok(_) => p.coming = Some(rx),
            Err(e) => self.cannot_play(&e.to_string()),
        }
    }

    fn cannot_play(&mut self, why: &str) {
        tracing::warn!("listening: {why}");
        self.end_preview();
        self.problem = Some(format!("This song cannot be played: {why}"));
    }

    fn end_preview(&mut self) {
        // Dropping it stops the feed.
        if self.preview.take().is_some() {
            if let Some(out) = &mut self.out {
                out.controller.end_stream();
            }
        }
    }

    /// Where the song is; it ends when all of it was heard.
    fn follow(&mut self, now: Instant) {
        let (Some(p), Some(out)) = (&mut self.preview, &mut self.out) else {
            return;
        };
        let ready = match p.coming.as_ref().map(Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => None,
            Some(Err(TryRecvError::Disconnected)) => Some(Err("it could not be read".into())),
            Some(Ok(r)) => Some(r),
        };
        match ready {
            Some(Ok((rx, feed))) => {
                if !out.controller.stream(rx) {
                    self.cannot_play("the audio device does not answer");
                    return;
                }
                (p.coming, p.feed) = (None, Some(feed));
            }
            Some(Err(e)) => {
                self.cannot_play(&e);
                return;
            }
            None => {}
        }
        let Some(feed) = &p.feed else { return };
        let heard = out.controller.heard(now);
        p.at = p.from + heard / f64::from(out.rate.max(1));
        if feed.over() {
            p.ended.get_or_insert(now);
        }
        let ran_out = p.ended.is_some_and(|t| now.duration_since(t) > RUN_OUT);
        if heard + 0.5 >= feed.frames as f64 || ran_out {
            self.end_preview();
        }
    }

    // --------------------------------------------------- the announcements

    /// Find what does not work, e.g. a sound file that cannot be read.
    fn check(&mut self) {
        if self.checking.is_some() {
            self.check_again = true;
            return;
        }
        let (show, dir) = (self.show.clone(), self.dir.clone());
        let known = std::mem::take(&mut self.known);
        let (tx, rx) = channel();
        let made = std::thread::Builder::new()
            .name("mae-check".into())
            .spawn(move || {
                let _ = tx.send(check(&show, &dir, known));
            });
        match made {
            Ok(_) => self.checking = Some(rx),
            Err(e) => tracing::error!("announcements: {e}"),
        }
    }

    fn checked(&mut self) {
        let Some(found) = self.checking.as_ref().map(Receiver::try_recv) else {
            return;
        };
        match found {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {}
            Ok((known, warnings)) => (self.known, self.warnings) = (known, warnings),
        }
        self.checking = None;
        if std::mem::take(&mut self.check_again) {
            self.check();
        }
    }

    // --------------------------------------------------------- the device

    /// Open the chosen device. Until it is there, and if it is not, the song
    /// runs silently: another device might be a PA.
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
        self.tried = Instant::now();
        if !self.audio {
            self.error = Some("no audio".into());
            return;
        }
        if self.opening.is_some() {
            // Not what is wanted any more.
            self.again = true;
            return;
        }
        // Can take seconds.
        let device = self.settings.device.clone();
        let (tx, rx) = channel();
        let made = std::thread::Builder::new()
            .name("mae-open".into())
            .spawn(move || {
                let _ = tx.send(Output::open(device, CHANNELS));
            });
        match made {
            Ok(_) => self.opening = Some(rx),
            Err(e) => tracing::error!("audio: {e}"),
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

    /// Is the device still there, or there again?
    fn watch(&mut self, now: Instant) {
        if let Some(out) = &mut self.out {
            out.controller.clean();
            let clock = out.controller.clock();
            if clock != self.clock {
                self.clock = clock;
                self.moved = now;
            }
        }
        let waited = now.saturating_duration_since(self.tried) > RETRY;
        let Some(out) = &self.out else {
            // Not even the silent one could be started.
            if waited {
                self.open();
            }
            return;
        };
        if out.failed() || self.stalled() {
            tracing::error!("the audio output is gone");
            // Not to go on by surprise on the computer's own speakers.
            self.end_preview();
            self.open();
            return;
        }
        let silent = out.device.is_empty();
        if silent && self.audio && self.opening.is_none() && waited {
            let there = {
                let d = lock(&self.shared.devices);
                match &self.settings.device {
                    Some(n) => d.iter().any(|d| d.name == *n),
                    None => !d.is_empty(),
                }
            };
            if there {
                self.open();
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

    /// Go on with this output, with the song from where it was.
    fn take_output(&mut self, out: Output) {
        self.moved = Instant::now();
        self.clock = out.controller.clock();
        self.out = Some(out);
        if let Some(p) = &mut self.preview {
            p.from = p.at;
            (p.coming, p.feed, p.ended) = (None, None, None);
        }
    }

    // --------------------------------------------------------- the window

    fn publish(&self, now: Instant) {
        let audio = AudioStatus {
            error: self.error.clone(),
            ..self
                .out
                .as_ref()
                .map_or_else(AudioStatus::default, |o| AudioStatus {
                    device: o.device.clone(),
                    rate: o.rate,
                    channels: o.channels,
                    error: None,
                })
        };
        let status = Status {
            audio,
            settings: self.settings.clone(),
            devices: lock(&self.shared.devices).clone(),
            warnings: self.problem.iter().chain(&self.warnings).cloned().collect(),
            preview: self.preview.as_ref().map(|p| PreviewAt {
                song: p.song,
                secs: p.at,
            }),
        };
        {
            let mut s = lock(&self.shared.status);
            let playing = |s: &Status| s.preview.as_ref().map(|p| p.song);
            // While one plays, also a position that stands still is told
            // again: the window reckons on from the time it was made.
            let wait = match playing(&status) {
                None => s.0 == status,
                song => song == playing(&s.0) && now.saturating_duration_since(s.1) < STATUS_EVERY,
            };
            if wait {
                return;
            }
            *s = (status, now);
        }
        (self.shared.repaint)();
    }
}

/// Try all announcements and count-in numbers; files tried before are not
/// read again unless they changed.
fn check(show: &Show, dir: &Path, mut known: Known) -> (Known, Vec<String>) {
    let mut warnings = Vec::new();
    let mut used = Vec::new();
    let mut try_out = |file: &str| -> Option<String> {
        let path = dir.join(file);
        let changed = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        let key = (path, changed);
        let wrong = known
            .entry(key.clone())
            .or_insert_with(|| sound::read_wav(&key.0, CHECK_RATE).err())
            .clone();
        used.push(key);
        wrong
    };
    for s in &show.songs {
        let time = Timeline::new(s);
        for (i, c) in s.cues.iter().enumerate() {
            let what = format!("{}, cue {} \"{}\"", s.title, i + 1, c.text);
            if !time.cues.iter().any(|t| t.index == i) {
                warnings.push(format!(
                    "{what}: the song has no bar {} beat {}",
                    c.bar, c.beat
                ));
            }
            if !c.audio.is_empty() {
                if let Some(e) = try_out(&c.audio) {
                    warnings.push(format!("{what}: {}: {e}", c.audio));
                }
            }
        }
        if s.spoken_count && s.count_in > 0 {
            for n in 1..=s.count_in_beats() {
                let file = mae_core::show::count_in_file(n);
                if let Some(e) = try_out(&file) {
                    warnings.push(format!("{}, spoken count-in: {file}: {e}", s.title));
                }
            }
        }
    }
    known.retain(|k, _| used.contains(k));
    (known, warnings)
}
