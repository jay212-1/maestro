//! The sounds: clicks made here, announcements read from WAV files. All are
//! mono, at the rate of the output.

use mae_core::show::ClickSound;
use std::path::Path;

/// The longest announcement (seconds).
const MAX_SECS: u32 = 60;

/// A click. `pitch` 1.0 is the plain beat.
pub fn click(sound: ClickSound, pitch: f32, rate: u32) -> Vec<f32> {
    // (Hz, length, how fast it dies away)
    let (hz, secs, decay) = match sound {
        ClickSound::Beep => (1000.0, 0.040, 70.0),
        ClickSound::Wood => (1800.0, 0.050, 160.0),
        ClickSound::Tick => (3200.0, 0.012, 420.0),
    };
    let rate = rate as f32;
    let n = (secs * rate) as usize;
    (0..n)
        .map(|i| {
            let t = i as f32 / rate;
            let w = std::f32::consts::TAU * hz * pitch * t;
            let body = match sound {
                ClickSound::Wood => 0.7 * w.sin() + 0.3 * (w * 2.76).sin(),
                _ => w.sin(),
            };
            // Short ramps at both ends: no crackle.
            let edge = (i as f32 / (0.0005 * rate))
                .min((n - 1 - i) as f32 / (0.002 * rate))
                .min(1.0);
            body * (-decay * t).exp() * edge
        })
        .collect()
}

/// How long a WAV file plays, from its header.
pub fn wav_seconds(path: &Path) -> Option<f64> {
    let r = hound::WavReader::open(path).ok()?;
    let rate = r.spec().sample_rate;
    (rate > 0).then(|| f64::from(r.duration()) / f64::from(rate))
}

/// Read an announcement (any audio file), as one channel at `rate`.
pub fn read_wav(path: &Path, rate: u32) -> Result<Vec<f32>, String> {
    let (ch, all) = crate::decode::read_all(path, rate, f64::from(MAX_SECS))?;
    Ok(all
        .chunks(ch.max(1))
        .map(|f| f.iter().sum::<f32>() / f.len() as f32)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_start_at_once_and_end_silent() {
        for s in ClickSound::ALL {
            let c = click(s, 1.5, 48_000);
            let peak = c.iter().fold(0f32, |m, x| m.max(x.abs()));
            assert!(peak > 0.3 && peak <= 1.0, "{s:?} {peak}");
            let first = c.iter().position(|x| x.abs() > peak * 0.2);
            assert!(first.is_some_and(|i| i < 48), "{s:?} is heard within 1 ms");
            assert!(c.last().is_some_and(|x| x.abs() < 0.001));
        }
    }
}
