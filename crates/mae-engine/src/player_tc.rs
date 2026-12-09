//! The player following timecode: the timecode picks the song and where it
//! is. The rules are Show Master's (`mae_core::chase`): lock after a few
//! frames, freewheel for a while, stop on a Full Frame, silent backwards.

use crate::player::Player;
use crate::timecode::Heard;
use mae_core::chase::{ChaseStep, Chaser, TcObservation};
use mae_core::ipc::{SyncSettings, TcInfo, TcSource};
use mae_core::show::{Id, OnLoss};
use mae_core::tc::{frame_secs, song_at, spans, Span};
use sm_timecode::{convert_frame, FrameRate, TcTransport, Timecode};
use std::time::{Duration, Instant};

/// The next song is sent to the output this long before its first click.
const AHEAD: f64 = 0.08;
/// A song is moved only when it is this much off (seconds).
const MOVE: f64 = 0.001;

/// MTC's rate code to the rate it stands for.
fn mtc_rate(code: u8) -> FrameRate {
    match code & 3 {
        0 => FrameRate::F24,
        1 => FrameRate::F25,
        2 => FrameRate::F2997Df,
        _ => FrameRate::F30,
    }
}

#[derive(Default)]
pub struct Follow {
    pub chaser: Option<Chaser>,
    pub spans: Vec<Span>,
    /// The song playing was started by the timecode.
    pub by_tc: bool,
    /// STOP was pressed in this song: the timecode does not start it again.
    pub stopped: Option<Id>,
    /// The last timecode heard.
    pub last: Option<(Timecode, FrameRate)>,
    /// Where it is while stopped (frame at the show's rate).
    pub at: Option<u64>,
    pub warning: Option<String>,
}

impl Player {
    pub(crate) fn sync_settings(&mut self, s: SyncSettings) {
        let restart = self.sync.source != s.source || self.follow.chaser.is_none();
        self.sync = s;
        self.allow();
        if let Some(i) = &mut self.input {
            i.apply(&self.sync);
        }
        if restart {
            self.new_chaser();
        }
    }

    pub(crate) fn allow(&self) {
        if let Some(n) = &self.net {
            n.set_allow(mae_net::remote::Allow {
                on: self.sync.remote,
                from: self.sync.allow.clone(),
            });
        }
    }

    /// Anew when the output's clock starts over, or the rate changed.
    pub(crate) fn new_chaser(&mut self) {
        let rate = self.out.as_ref().map_or(48_000, |o| o.rate);
        let held = self.follow.chaser.as_ref().is_some_and(Chaser::held);
        self.follow.chaser = (self.sync.source != TcSource::Off).then(|| {
            let s = &self.sync;
            let mut c = Chaser::new(self.show.rate, rate, s.lock_frames, s.freewheel_ms);
            if held {
                c.hold();
            }
            c
        });
    }

    pub(crate) fn tc_loaded(&mut self) {
        self.follow.spans = spans(&self.show);
        let rate = self.follow.chaser.as_ref().map(Chaser::rate);
        if rate.is_some_and(|r| r != self.show.rate) {
            self.new_chaser();
        }
    }

    pub(crate) fn panic(&mut self) {
        tracing::warn!("PANIC");
        self.stop();
        if let Some(c) = &mut self.follow.chaser {
            c.hold();
        }
    }

    pub(crate) fn resume_tc(&mut self) {
        if let Some(c) = &mut self.follow.chaser {
            c.release();
        }
    }

    /// The person pressed STOP.
    pub(crate) fn stopped_by_hand(&mut self) {
        if self.follow.by_tc {
            self.follow.stopped = self.playing.as_ref().map(|p| p.song.id);
        }
    }

    fn now_sample(&self) -> u64 {
        self.map.sample_at(Instant::now()).max(0) as u64
    }

    /// Every tick.
    pub(crate) fn chase(&mut self) {
        let heard: Vec<Heard> = self.heard.try_iter().collect();
        if let Some(i) = &mut self.input {
            i.poll(self.net.as_ref().map(mae_net::Net::port).filter(|p| *p > 0));
        }
        if self.follow.chaser.is_none() {
            return;
        }
        let rate = self.show.rate;
        let late = Duration::from_millis(u64::from(self.sync.latency_ms.unsigned_abs()));
        let mut steps = Vec::new();
        for h in heard {
            let theirs = h.mtc_rate.map_or(rate, mtc_rate);
            self.follow.warning = (theirs.nominal() != rate.nominal()).then(|| {
                format!(
                    "The timecode is {} fps, the show expects {} fps",
                    theirs.label(),
                    rate.label()
                )
            });
            let frame = convert_frame(h.tc.to_frame_number(theirs), theirs, rate).0 + h.after;
            let at = match self.sync.latency_ms >= 0 {
                true => h.at.checked_sub(late).unwrap_or(h.at),
                false => h.at + late,
            };
            let at = self.map.sample_at(at).max(0) as u64;
            self.follow.last = Some((h.tc, theirs));
            let Some(c) = &mut self.follow.chaser else {
                return;
            };
            steps.push(match h.full {
                true => c.full_frame(frame),
                false => c.observe(TcObservation { frame, at }),
            });
        }
        let now = self.now_sample();
        if let Some(c) = &mut self.follow.chaser {
            steps.push(c.tick(now));
        }
        for s in steps {
            match s {
                ChaseStep::Lock(t) | ChaseStep::Jump(t) => {
                    self.follow.stopped = None;
                    self.follow_to(t, true);
                }
                ChaseStep::Reanchor(t, _) => self.follow_to(t, false),
                ChaseStep::Stop(f) | ChaseStep::Reverse(f) => {
                    self.follow.at = Some(f);
                    if self.follow.by_tc {
                        self.stop();
                    }
                }
                ChaseStep::Lost => {
                    let keep = self
                        .playing
                        .as_ref()
                        .is_some_and(|p| p.song.on_loss == OnLoss::Run);
                    if self.follow.by_tc && !keep {
                        tracing::warn!("timecode lost");
                        self.stop();
                    }
                }
                ChaseStep::Nothing | ChaseStep::Relocked | ChaseStep::Freewheel => {}
            }
        }
        // Into the next song, out of a song that is over.
        let running = self
            .follow
            .chaser
            .as_ref()
            .and_then(Chaser::running_transport);
        if let Some(t) = running {
            self.follow_to(t, false);
        }
    }

    /// Seconds on the timecode at an output sample.
    fn tc_secs_at(&self, t: &TcTransport, sample: u64) -> f64 {
        let (num, den) = t.rate.rational();
        let rate = f64::from(self.out.as_ref().map_or(48_000, |o| o.rate));
        let frames = (sample as f64 - t.anchor_sample as f64) * num as f64 / (den as f64 * rate);
        frame_secs(t.anchor_frame as f64 + frames, t.rate)
    }

    /// Play what is at the timecode. `jump`: anything else stops.
    fn follow_to(&mut self, t: TcTransport, jump: bool) {
        let now = self.now_sample();
        let secs = self.tc_secs_at(&t, now);
        let Some((id, offset)) = song_at(&self.follow.spans, secs, AHEAD) else {
            if jump && self.follow.by_tc {
                self.stop();
            }
            return;
        };
        if self.follow.stopped.is_some_and(|s| s != id) {
            self.follow.stopped = None;
        }
        let Some(rate) = self.out.as_ref().map(|o| f64::from(o.rate)) else {
            return;
        };
        let start = now as i64 - (offset * rate).round() as i64;
        if let Some(p) = &mut self.playing {
            if p.song.id == id {
                self.follow.by_tc = true;
                if ((p.start - start) as f64 / rate).abs() > MOVE {
                    self.starts += 1;
                    p.key = self.starts;
                    p.start = start;
                    p.start_at = self.map.instant_of(start);
                    if let Some(out) = &mut self.out {
                        out.controller.play(p.score.clone(), start);
                    }
                }
                return;
            }
        }
        if self.follow.stopped == Some(id) {
            return;
        }
        let Some(song) = self.show.song(id).cloned() else {
            return;
        };
        tracing::info!("timecode starts {}", song.title);
        self.start_at(song, start);
        self.follow.by_tc = true;
    }

    pub(crate) fn tc_info(&self) -> TcInfo {
        let (input, error) = self
            .input
            .as_ref()
            .map(crate::timecode::Input::input)
            .unwrap_or_default();
        let (found, _) = self
            .input
            .as_ref()
            .map(crate::timecode::Input::bonjour)
            .unwrap_or_default();
        let c = self.follow.chaser.as_ref();
        let rate = self.show.rate;
        let secs = match c.and_then(Chaser::running_transport) {
            Some(t) => Some(self.tc_secs_at(&t, self.now_sample())),
            None => self.follow.at.map(|f| frame_secs(f as f64, rate)),
        };
        TcInfo {
            input,
            error: error.or(self.follow.warning.clone()),
            state: c.map_or("off", |c| c.status().label()).to_string(),
            timecode: self
                .follow
                .last
                .map(|(tc, r)| tc.format(r))
                .unwrap_or_default(),
            song: secs
                .and_then(|s| song_at(&self.follow.spans, s, 0.0))
                .map(|x| x.0),
            held: c.is_some_and(Chaser::held),
            peers: self
                .input
                .as_ref()
                .map(crate::timecode::Input::peers)
                .unwrap_or_default(),
            found,
            remote_error: self.net.as_ref().and_then(mae_net::Net::remote_error),
        }
    }
}
