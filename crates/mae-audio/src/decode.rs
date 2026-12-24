//! Audio files of any common kind (WAV, AIFF, FLAC, MP3, AAC/M4A, ALAC),
//! read piece by piece and brought to the rate Maestro works at.

use std::fs::File;
use std::path::Path;
use symphonia::core::codecs::audio::well_known::{CODEC_ID_FLAC, CODEC_ID_MP3};
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// What a file holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Info {
    pub rate: u32,
    pub channels: usize,
    /// Frames, when the file says.
    pub frames: Option<u64>,
}

impl Info {
    pub fn seconds(&self) -> Option<f64> {
        self.frames
            .filter(|_| self.rate > 0)
            .map(|f| f as f64 / f64::from(self.rate))
    }
}

/// Reads a file at its own rate, interleaved.
pub struct Reader {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track: u32,
    pub info: Info,
    /// Frames of one unit of the packets' time stamps: (num, den).
    unit: (u64, u64),
    /// FLAC: which frame the next packet should start with. Damaged ones are
    /// dropped before they get here.
    expect: Option<u64>,
    /// Decoded, not yet handed out.
    pending: Vec<f32>,
    used: usize,
    done: bool,
}

/// A gap longer than this is no damage but a wrong time stamp.
const MAX_GAP_SECS: u64 = 600;

impl Reader {
    pub fn open(path: &Path) -> Result<Reader, String> {
        let file = File::open(path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => "the file is not there".to_string(),
            _ => e.to_string(),
        })?;
        let bytes = file.metadata().map_or(u64::MAX, |m| m.len());
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let format = symphonia::default::get_probe()
            .probe(
                &hint,
                mss,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(|e| {
                tracing::debug!("{}: {e}", path.display());
                "not an audio file Maestro can read".to_string()
            })?;
        let track = format
            .default_track(TrackType::Audio)
            .ok_or("no audio in the file")?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or("no audio in the file")?;
        let rate = params.sample_rate.ok_or("the file has no sample rate")?;
        if !(4000..=384_000).contains(&rate) {
            return Err(format!("unusual sample rate {rate}"));
        }
        let channels = params.channels.as_ref().map_or(0, |c| c.count());
        // An MP3 without a proper tag only guesses its length, and a WAV that
        // was cut off says the length it should have had.
        let bits = u64::from(params.bits_per_coded_sample.unwrap_or(0));
        let sure = params.codec != CODEC_ID_MP3
            && track.num_frames.is_none_or(|f| {
                let pcm = f.saturating_mul(channels as u64).saturating_mul(bits) / 8;
                !is_pcm(path) || pcm <= bytes
            });
        let info = Info {
            rate,
            channels,
            frames: track.num_frames.filter(|_| sure),
        };
        let unit = track.time_base.map_or((1, 1), |t| {
            (
                u64::from(t.numer.get()) * u64::from(rate),
                u64::from(t.denom.get()),
            )
        });
        let expect = (params.codec == CODEC_ID_FLAC).then_some(0);
        let id = track.id;
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default())
            .map_err(|e| format!("cannot decode the file ({e})"))?;
        Ok(Reader {
            format,
            decoder,
            track: id,
            info,
            unit,
            expect,
            pending: Vec::new(),
            used: 0,
            done: false,
        })
    }

    /// Up to `frames` frames into `out` (appended); 0 at the end.
    pub fn read(&mut self, frames: usize, out: &mut Vec<f32>) -> Result<usize, String> {
        let mut got = 0;
        while got < frames {
            if self.used >= self.pending.len() {
                if !self.next()? {
                    break;
                }
                continue;
            }
            let ch = self.info.channels.max(1);
            let have = (self.pending.len() - self.used) / ch;
            let n = have.min(frames - got);
            out.extend_from_slice(&self.pending[self.used..self.used + n * ch]);
            self.used += n * ch;
            got += n;
        }
        Ok(got)
    }

    /// How many frames there are, without decoding them.
    fn count(mut self) -> Result<u64, String> {
        let mut n = 0;
        loop {
            match self.format.next_packet() {
                Ok(Some(p)) if p.track_id == self.track => n += self.frames(p.dur.get()),
                Ok(Some(_)) => {}
                Ok(None) => return Ok(n),
                Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Ok(n)
                }
                Err(e) => return Err(e.to_string()),
            }
        }
    }

    /// Time stamp units as frames.
    fn frames(&self, units: u64) -> u64 {
        let (num, den) = self.unit;
        (u128::from(units) * u128::from(num) / u128::from(den.max(1))) as u64
    }

    /// Decode the next packet; false at the end.
    fn next(&mut self) -> Result<bool, String> {
        while !self.done {
            let packet = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => {
                    self.done = true;
                    break;
                }
                Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    self.done = true;
                    break;
                }
                Err(e) => return Err(e.to_string()),
            };
            if packet.track_id != self.track {
                continue;
            }
            let dur = self.frames(packet.dur.get());
            // Frames that are missing before this packet: silence, so that
            // the rest stays where it is.
            let mut gap = 0;
            if let Some(want) = self.expect {
                let at = self.frames(u64::try_from(packet.pts.get()).unwrap_or(0));
                gap = at.saturating_sub(want);
                if gap > MAX_GAP_SECS * u64::from(self.info.rate) {
                    gap = 0;
                }
                self.expect = Some(at + dur);
            }
            match self.decoder.decode(&packet) {
                Ok(buf) => {
                    let ch = buf.spec().channels().count();
                    if self.info.channels == 0 {
                        self.info.channels = ch;
                    }
                    if ch != self.info.channels || ch == 0 {
                        return Err("the number of channels changes in the file".into());
                    }
                    let gap = gap as usize * ch;
                    self.pending.clear();
                    self.pending.resize(gap + buf.samples_interleaved(), 0.0);
                    buf.copy_to_slice_interleaved(&mut self.pending[gap..]);
                    for s in &mut self.pending {
                        if !s.is_finite() {
                            *s = 0.0;
                        }
                    }
                    self.used = 0;
                    if !self.pending.is_empty() {
                        return Ok(true);
                    }
                }
                // A damaged packet (the decoder may also run out of its
                // data): silence for as long as it would have lasted.
                Err(Error::DecodeError(_) | Error::IoError(_)) => {
                    self.pending.clear();
                    let n = (gap + dur) as usize * self.info.channels;
                    self.pending.resize(n, 0.0);
                    self.used = 0;
                    if n > 0 {
                        return Ok(true);
                    }
                }
                Err(e) => return Err(e.to_string()),
            }
        }
        Ok(false)
    }
}

/// Files whose length follows from their size.
fn is_pcm(path: &Path) -> bool {
    path.extension().is_some_and(|e| {
        ["wav", "wave", "aif", "aiff"]
            .iter()
            .any(|x| e.eq_ignore_ascii_case(x))
    })
}

/// Frames in the file, at its own rate.
pub fn frames(path: &Path) -> Result<(u64, u32), String> {
    let r = Reader::open(path)?;
    let rate = r.info.rate;
    match r.info.frames {
        Some(n) => Ok((n, rate)),
        None => r.count().map(|n| (n, rate)),
    }
}

/// What a file holds, without decoding it.
pub fn info(path: &Path) -> Result<Info, String> {
    Reader::open(path).map(|r| r.info)
}

/// A file at another rate, piece by piece.
pub struct Stream {
    reader: Reader,
    resample: Option<Resample>,
    buf: Vec<f32>,
    pub channels: usize,
    /// Frames of the file and of the output that last exactly as long.
    even: (usize, usize),
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

impl Stream {
    pub fn open(path: &Path, rate: u32) -> Result<Stream, String> {
        let mut reader = Reader::open(path)?;
        // Some files only say how many channels they have once decoded.
        if reader.info.channels == 0 {
            reader.read(1, &mut Vec::new())?;
            // Not taken yet: the first frame is still in `pending`.
            reader.used = 0;
        }
        let channels = reader.info.channels.max(1);
        let resample =
            (reader.info.rate != rate).then(|| Resample::new(reader.info.rate, rate, channels));
        let (from, to) = (reader.info.rate as usize, rate.max(1) as usize);
        let g = gcd(from, to).max(1);
        Ok(Stream {
            even: (from / g, to / g),
            reader,
            resample,
            buf: Vec::new(),
            channels,
        })
    }

    /// Up to `frames` frames, interleaved, appended to `out`; 0 at the end.
    pub fn read(&mut self, frames: usize, out: &mut Vec<f32>) -> Result<usize, String> {
        let Some(r) = &mut self.resample else {
            return self.reader.read(frames, out);
        };
        let mut got = 0;
        while got < frames {
            let n = r.pull(frames - got, out);
            got += n;
            if got >= frames {
                break;
            }
            if r.finished() {
                break;
            }
            self.buf.clear();
            let read = self.reader.read(4096, &mut self.buf)?;
            match read {
                0 => r.finish(),
                _ => r.push(&self.buf),
            }
        }
        Ok(got)
    }

    /// Skip `frames` frames.
    pub fn skip(&mut self, mut frames: usize) -> Result<(), String> {
        let mut scratch = Vec::new();
        if let Some(r) = self.resample.as_ref().filter(|r| r.taken == 0) {
            // Most of it without working out the other rate: whole blocks
            // that last equally long at both, but not the last ones, whose
            // sound reaches into what comes after.
            let near = (3.0 * r.reach / r.step).ceil() as usize + 16;
            let blocks = frames.saturating_sub(near) / self.even.1;
            let mut left = blocks * self.even.0;
            while left > 0 {
                scratch.clear();
                let n = self.reader.read(left.min(65_536), &mut scratch)?;
                if n == 0 {
                    return Ok(());
                }
                left -= n;
            }
            frames -= blocks * self.even.1;
        }
        while frames > 0 {
            scratch.clear();
            let n = self.read(frames.min(65_536), &mut scratch)?;
            if n == 0 {
                break;
            }
            frames -= n;
        }
        Ok(())
    }
}

/// A whole file at `rate`: (channels, interleaved samples). At most `max_secs`.
pub fn read_all(path: &Path, rate: u32, max_secs: f64) -> Result<(usize, Vec<f32>), String> {
    let mut s = Stream::open(path, rate)?;
    let most = (max_secs * f64::from(rate)) as usize;
    let mut out = Vec::new();
    while out.len() / s.channels < most {
        let want = (most - out.len() / s.channels).min(65_536);
        if s.read(want, &mut out)? == 0 {
            break;
        }
    }
    Ok((s.channels, out))
}

/// The loudest point of each slice of a file, for drawing it: (min, max) of
/// all channels, `per_sec` slices a second.
pub fn peaks(path: &Path, per_sec: u32) -> Result<Vec<(f32, f32)>, String> {
    let mut r = Reader::open(path)?;
    let mut out = Vec::new();
    let mut buf = Vec::new();
    let mut cur = (0f32, 0f32);
    let mut n = 0u64;
    let mut slice_end = 0u64;
    let mut frame = 0u64;
    let rate = u64::from(r.info.rate);
    let per = u64::from(per_sec.max(1));
    loop {
        buf.clear();
        if r.read(16_384, &mut buf)? == 0 {
            break;
        }
        let ch = r.info.channels.max(1);
        for f in buf.chunks(ch) {
            if frame >= slice_end {
                if n > 0 {
                    out.push(cur);
                }
                cur = (0.0, 0.0);
                n = 0;
                slice_end = (out.len() as u64 + 1) * rate / per;
            }
            for s in f {
                cur.0 = cur.0.min(*s);
                cur.1 = cur.1.max(*s);
            }
            n += 1;
            frame += 1;
        }
    }
    if n > 0 {
        out.push(cur);
    }
    Ok(out)
}

/// Windowed sinc from a table, one block after the other.
pub struct Resample {
    /// Input frames per output frame.
    step: f64,
    channels: usize,
    reach: f64,
    table: Vec<f32>,
    /// Input frames still needed, interleaved, from `first`.
    buf: Vec<f32>,
    /// Position of the next output in `buf`, in frames.
    at: f64,
    ended: bool,
    /// Outputs that are owed, counted from the start.
    made: u64,
    taken: u64,
}

const HALF: f64 = 24.0;
const OVER: f64 = 128.0;

impl Resample {
    pub fn new(from: u32, to: u32, channels: usize) -> Resample {
        let step = f64::from(from) / f64::from(to.max(1));
        let cut = (1.0 / step).min(1.0) * 0.97;
        let reach = HALF / cut;
        let n = (2.0 * reach * OVER).ceil() as usize + 2;
        let table = (0..n)
            .map(|i| {
                let d = i as f64 / OVER - reach;
                let sinc = if d.abs() < 1e-9 {
                    1.0
                } else {
                    let p = std::f64::consts::PI * d * cut;
                    p.sin() / p
                };
                let window = if d.abs() >= reach {
                    0.0
                } else {
                    0.5 + 0.5 * (std::f64::consts::PI * d / reach).cos()
                };
                (sinc * window * cut) as f32
            })
            .collect();
        let pad = reach.ceil() as usize + 1;
        Resample {
            step,
            channels: channels.max(1),
            reach,
            table,
            buf: vec![0.0; pad * channels.max(1)],
            at: pad as f64,
            ended: false,
            made: 0,
            taken: 0,
        }
    }

    pub fn push(&mut self, input: &[f32]) {
        self.taken += (input.len() / self.channels) as u64;
        self.buf.extend_from_slice(input);
    }

    /// No more input: what is left is played out with silence after it.
    pub fn finish(&mut self) {
        if !self.ended {
            self.ended = true;
            let pad = self.reach.ceil() as usize + 1;
            self.buf
                .extend(std::iter::repeat_n(0.0, pad * self.channels));
        }
    }

    pub fn finished(&self) -> bool {
        self.ended && self.made >= self.total()
    }

    /// Outputs the whole input makes.
    fn total(&self) -> u64 {
        (self.taken as f64 / self.step).ceil() as u64
    }

    /// Up to `frames` output frames into `out`.
    pub fn pull(&mut self, frames: usize, out: &mut Vec<f32>) -> usize {
        let ch = self.channels;
        let have = self.buf.len() / ch;
        let mut n = 0;
        while n < frames {
            if self.ended && self.made >= self.total() {
                break;
            }
            let hi = (self.at + self.reach).floor() as usize;
            if hi + 1 >= have {
                break;
            }
            let lo = (self.at - self.reach).ceil().max(0.0) as usize;
            let start = out.len();
            out.resize(start + ch, 0.0);
            for j in lo..=hi {
                let x = (j as f64 - self.at + self.reach) * OVER;
                let i = x.floor() as usize;
                let f = (x - i as f64) as f32;
                let (a, b) = (
                    self.table.get(i).copied().unwrap_or(0.0),
                    self.table.get(i + 1).copied().unwrap_or(0.0),
                );
                let w = a + (b - a) * f;
                let frame = &self.buf[j * ch..j * ch + ch];
                for (o, s) in out[start..].iter_mut().zip(frame) {
                    *o += w * s;
                }
            }
            self.made += 1;
            self.at += self.step;
            n += 1;
        }
        // Forget what no output needs any more.
        let drop = ((self.at - self.reach).floor().max(0.0) as usize).saturating_sub(1);
        if drop > 4096 {
            self.buf.drain(..drop * ch);
            self.at -= drop as f64;
        }
        n
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn tone(rate: u32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (std::f32::consts::TAU * 440.0 * i as f32 / rate as f32).sin())
            .collect()
    }

    #[test]
    fn skipping_lands_on_the_same_sample() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 44_100,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut w = hound::WavWriter::create(&path, spec).unwrap();
        for i in 0..44_100 {
            // Nothing that repeats.
            w.write_sample((i as f32 * i as f32 * 1e-5).sin() * 0.5)
                .unwrap();
        }
        w.finalize().unwrap();
        let all = read_all(&path, 48_000, 9.0).unwrap().1;
        for n in [1, 777, 12_345, 47_000, 60_000] {
            let mut s = Stream::open(&path, 48_000).unwrap();
            s.skip(n).unwrap();
            let mut rest = Vec::new();
            while s.read(4096, &mut rest).unwrap() > 0 {}
            let want = all.get(n..).unwrap_or(&[]);
            assert_eq!(rest.len(), want.len(), "after {n}");
            let off = rest.iter().zip(want).map(|(a, b)| (a - b).abs());
            assert!(off.fold(0.0, f32::max) < 1e-5, "after {n}");
        }
    }

    #[test]
    fn resampling_in_pieces_keeps_the_tone_and_the_length() {
        for (from, to) in [(44_100u32, 48_000u32), (48_000, 44_100), (96_000, 48_000)] {
            let x = tone(from, from as usize);
            let mut r = Resample::new(from, to, 1);
            let mut y = Vec::new();
            for piece in x.chunks(1000) {
                r.push(piece);
                r.pull(usize::MAX, &mut y);
            }
            r.finish();
            r.pull(usize::MAX, &mut y);
            assert_eq!(y.len(), to as usize, "{from} -> {to}");
            let want = tone(to, y.len());
            for i in 2000..y.len() - 2000 {
                assert!((y[i] - want[i]).abs() < 0.01, "{from} {to} {i}");
            }
        }
    }

    #[test]
    fn files_are_read_and_resampled() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.wav");
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 44_100,
            bits_per_sample: 24,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(&path, spec).unwrap();
        for s in tone(44_100, 44_100) {
            let v = (s * 0.5 * 8_388_607.0) as i32;
            w.write_sample(v).unwrap();
            w.write_sample(-v).unwrap();
        }
        w.finalize().unwrap();
        let i = info(&path).unwrap();
        assert_eq!((i.rate, i.channels, i.frames), (44_100, 2, Some(44_100)));
        let (ch, x) = read_all(&path, 48_000, 60.0).unwrap();
        assert_eq!(ch, 2);
        assert_eq!(x.len(), 2 * 48_000);
        let want = tone(48_000, 48_000);
        for i in 2000..46_000 {
            assert!((x[2 * i] - 0.5 * want[i]).abs() < 0.01);
            assert!((x[2 * i + 1] + 0.5 * want[i]).abs() < 0.01);
        }
        let p = peaks(&path, 100).unwrap();
        assert_eq!(p.len(), 100);
        assert!(p.iter().all(|(lo, hi)| *hi > 0.49 && *lo < -0.49));
        assert!(Reader::open(&dir.path().join("none.wav")).is_err());
        std::fs::write(dir.path().join("x.wav"), b"not audio").unwrap();
        assert!(Reader::open(&dir.path().join("x.wav")).is_err());
    }
}
