//! MP3 files (LAME, constant bit rate), mono or stereo.

use mp3lame_encoder::{
    Bitrate, Builder, Encoder, FlushNoGap, InterleavedPcm, Mode, MonoPcm, Quality,
};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

/// Frames given to LAME at a time.
const CHUNK: usize = 4096;

pub struct Writer {
    enc: Encoder,
    file: BufWriter<File>,
    channels: usize,
    pcm: Vec<f32>,
    bytes: Vec<u8>,
}

fn bitrate(kbps: u32) -> Bitrate {
    match kbps {
        0..=96 => Bitrate::Kbps96,
        97..=128 => Bitrate::Kbps128,
        129..=160 => Bitrate::Kbps160,
        161..=192 => Bitrate::Kbps192,
        193..=224 => Bitrate::Kbps224,
        225..=256 => Bitrate::Kbps256,
        _ => Bitrate::Kbps320,
    }
}

/// The bit rates offered.
pub const KBPS: [u32; 7] = [96, 128, 160, 192, 224, 256, 320];

impl Writer {
    pub fn create(path: &Path, channels: usize, rate: u32, kbps: u32) -> Result<Writer, String> {
        if !(1..=2).contains(&channels) {
            return Err("MP3 holds one or two channels".into());
        }
        let err = |e: mp3lame_encoder::BuildError| format!("MP3: {e}");
        let mut b = Builder::new().ok_or("MP3: the encoder could not be made")?;
        b.set_num_channels(channels as u8).map_err(err)?;
        b.set_sample_rate(rate).map_err(err)?;
        b.set_brate(bitrate(kbps)).map_err(err)?;
        b.set_mode(match channels {
            1 => Mode::Mono,
            _ => Mode::JointStereo,
        })
        .map_err(err)?;
        b.set_quality(Quality::Best).map_err(err)?;
        let enc = b.build().map_err(err)?;
        let file = File::create(path).map_err(|e| e.to_string())?;
        Ok(Writer {
            enc,
            file: BufWriter::new(file),
            channels,
            pcm: Vec::with_capacity(CHUNK * channels),
            bytes: Vec::new(),
        })
    }

    /// One frame (a sample per channel).
    pub fn push(&mut self, frame: &[f32]) -> Result<(), String> {
        self.pcm.extend(frame.iter().take(self.channels));
        if self.pcm.len() >= CHUNK * self.channels {
            self.encode()?;
        }
        Ok(())
    }

    fn encode(&mut self) -> Result<(), String> {
        if self.pcm.is_empty() {
            return Ok(());
        }
        let frames = self.pcm.len() / self.channels;
        self.bytes.clear();
        self.bytes.reserve(frames * 5 / 4 + 7200);
        let made = match self.channels {
            1 => self
                .enc
                .encode_to_vec(MonoPcm(&self.pcm[..]), &mut self.bytes),
            _ => self
                .enc
                .encode_to_vec(InterleavedPcm(&self.pcm[..]), &mut self.bytes),
        };
        made.map_err(|e| format!("MP3: {e}"))?;
        self.file
            .write_all(&self.bytes)
            .map_err(|e| e.to_string())?;
        self.pcm.clear();
        Ok(())
    }

    pub fn finish(mut self) -> Result<(), String> {
        self.encode()?;
        self.bytes.clear();
        self.bytes.reserve(7200);
        self.enc
            .flush_to_vec::<FlushNoGap>(&mut self.bytes)
            .map_err(|e| format!("MP3: {e}"))?;
        self.file
            .write_all(&self.bytes)
            .map_err(|e| e.to_string())?;
        self.file.flush().map_err(|e| e.to_string())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn an_mp3_plays_back_as_long_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        for ch in [1usize, 2] {
            let path = dir.path().join(format!("t{ch}.mp3"));
            let mut w = Writer::create(&path, ch, 48_000, 192).unwrap();
            for i in 0..48_000 * 2 {
                let s = (std::f32::consts::TAU * 440.0 * i as f32 / 48_000.0).sin() * 0.5;
                w.push(&[s, -s][..ch]).unwrap();
            }
            w.finish().unwrap();
            let (got, x) = crate::decode::read_all(&path, 48_000, 60.0).unwrap();
            assert_eq!(got, ch);
            let frames = x.len() / ch;
            // LAME adds its delay and padding: about a frame of 1152 samples each side.
            assert!((96_000..96_000 + 4000).contains(&frames), "{frames}");
            let peak = x.iter().fold(0f32, |m, s| m.max(s.abs()));
            assert!((0.45..0.6).contains(&peak), "{peak}");
        }
        assert!(Writer::create(&dir.path().join("x.mp3"), 3, 48_000, 192).is_err());
    }
}
