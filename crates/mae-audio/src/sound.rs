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

/// Read an announcement.
pub fn read_wav(path: &Path, rate: u32) -> Result<Vec<f32>, String> {
    let mut r = hound::WavReader::open(path).map_err(|e| e.to_string())?;
    let spec = r.spec();
    if spec.channels == 0 || !(4000..=384_000).contains(&spec.sample_rate) {
        return Err("unusual WAV format".into());
    }
    let most = (MAX_SECS * spec.sample_rate) as usize * usize::from(spec.channels);
    let all: Result<Vec<f32>, _> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().take(most).collect(),
        hound::SampleFormat::Int => {
            let full = (1u64 << (u32::from(spec.bits_per_sample).clamp(8, 32) - 1)) as f32;
            r.samples::<i32>()
                .take(most)
                .map(|s| s.map(|s| s as f32 / full))
                .collect()
        }
    };
    let all = all.map_err(|e| e.to_string())?;
    let mono: Vec<f32> = all
        .chunks(usize::from(spec.channels))
        .map(|f| {
            let m = f.iter().sum::<f32>() / f.len() as f32;
            if m.is_finite() {
                m
            } else {
                0.0
            }
        })
        .collect();
    Ok(resample(&mono, spec.sample_rate, rate))
}

/// Windowed sinc: slow, but this never runs during playback.
pub fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    const HALF: f64 = 24.0;
    if from == to || x.is_empty() {
        return x.to_vec();
    }
    let step = f64::from(from) / f64::from(to);
    // Going down, filter out what the lower rate cannot hold.
    let cut = (1.0 / step).min(1.0) * 0.97;
    let reach = HALF / cut;
    let n = (x.len() as f64 / step).ceil() as usize;
    (0..n)
        .map(|i| {
            let at = i as f64 * step;
            let a = (at - reach).ceil().max(0.0) as usize;
            let b = ((at + reach).floor() as usize).min(x.len() - 1);
            let mut sum = 0.0;
            for (j, s) in x.iter().enumerate().take(b + 1).skip(a) {
                let d = j as f64 - at;
                let sinc = if d.abs() < 1e-9 {
                    1.0
                } else {
                    let p = std::f64::consts::PI * d * cut;
                    p.sin() / p
                };
                let window = 0.5 + 0.5 * (std::f64::consts::PI * d / reach).cos();
                sum += f64::from(*s) * sinc * window * cut;
            }
            sum as f32
        })
        .collect()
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

    #[test]
    fn resampling_keeps_the_tone() {
        for (from, to) in [(22_050u32, 48_000u32), (48_000, 44_100), (96_000, 44_100)] {
            let tone = |rate: u32, n: usize| -> Vec<f32> {
                (0..n)
                    .map(|i| (std::f32::consts::TAU * 440.0 * i as f32 / rate as f32).sin())
                    .collect()
            };
            let y = resample(&tone(from, from as usize / 2), from, to);
            let want = tone(to, y.len());
            assert!(y.len().abs_diff(to as usize / 2) <= 1);
            for i in 2000..y.len() - 2000 {
                assert!((y[i] - want[i]).abs() < 0.01, "{from} {to} {i}");
            }
        }
    }
}
