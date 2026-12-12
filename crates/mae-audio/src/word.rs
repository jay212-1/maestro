//! A spoken word made ready to count with: what is heard as its beat is
//! where the vowel comes in, not where the file or its first noise starts.

/// The level the words are brought to (RMS of their loudest 10 ms).
const LEVEL: f32 = 0.25;

#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub sound: Vec<f32>,
    /// Samples from the start of `sound` to the word's beat point.
    pub lead: usize,
    /// Where `sound` starts in the file.
    pub start: usize,
}

/// The RMS over 10 ms windows, every `hop` samples.
fn envelope(x: &[f32], win: usize, hop: usize) -> Vec<f32> {
    let mut sq: Vec<f64> = Vec::with_capacity(x.len() + 1);
    sq.push(0.0);
    for v in x {
        let last = sq.last().copied().unwrap_or(0.0);
        sq.push(last + f64::from(*v) * f64::from(*v));
    }
    (0..x.len().saturating_sub(win).max(1))
        .step_by(hop)
        .map(|i| {
            let hi = (i + win).min(x.len());
            let sum = sq.get(hi).copied().unwrap_or(0.0) - sq.get(i).copied().unwrap_or(0.0);
            (sum / win as f64).sqrt() as f32
        })
        .collect()
}

/// `x` cut and levelled: it starts shortly before the beat point (the
/// consonant stays), is at most `room` samples long after it, and fades out.
pub fn shape(x: &[f32], rate: u32, room: usize) -> Option<Word> {
    let ms = |m: usize| rate as usize * m / 1000;
    let (win, hop) = (ms(10).max(1), ms(2).max(1) / 2 + 1);
    let env = envelope(x, win, hop);
    let peak = env.iter().copied().fold(0.0, f32::max);
    if !peak.is_finite() || peak < 1e-4 {
        return None;
    }
    // The beat point: the envelope reaches half its peak the first time.
    let beat = env.iter().position(|e| *e >= 0.5 * peak)?;
    // The word starts where the envelope last was quiet before that: a click
    // or breath at the start of the file is no part of it.
    let quiet = env
        .get(..beat)
        .and_then(|e| e.iter().rposition(|e| *e < 0.03 * peak))
        .map_or(0, |i| i + 1);
    let to_sample = |i: usize| (i * hop + win / 2).min(x.len());
    let point = to_sample(beat);
    let start = to_sample(quiet)
        .saturating_sub(ms(10))
        .max(point.saturating_sub(ms(120)));
    let last = env.iter().rposition(|e| *e > 0.03 * peak).unwrap_or(beat);
    let end = (to_sample(last) + ms(30))
        .min(x.len())
        .min(point + room.max(ms(60)));
    let gain = (LEVEL / peak).min(0.95 / x.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-6));
    let mut sound: Vec<f32> = x.get(start..end)?.iter().map(|v| v * gain).collect();
    let (fade_in, fade_out) = (ms(3).max(1), ms(20).max(1));
    let n = sound.len();
    for (i, v) in sound.iter_mut().enumerate() {
        let a = (i as f32 / fade_in as f32).min(1.0);
        let b = ((n - i) as f32 / fade_out as f32).min(1.0);
        *v *= a.min(b);
    }
    Some(Word {
        sound,
        lead: point - start,
        start,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Silence, a click, more silence, a soft consonant, then the vowel.
    fn word(click: bool, consonant_ms: usize, vowel_at_ms: usize, loud: f32) -> Vec<f32> {
        let r = 48;
        let mut x = vec![0.0f32; 400 * r];
        if click {
            for v in x.iter_mut().take(r) {
                *v = 0.3;
            }
        }
        let c0 = (vowel_at_ms - consonant_ms) * r;
        for (i, v) in x.iter_mut().enumerate().skip(c0).take(consonant_ms * r) {
            *v = 0.05 * if i % 7 < 3 { 1.0 } else { -1.0 };
        }
        for (i, v) in x.iter_mut().enumerate().skip(vowel_at_ms * r).take(150 * r) {
            *v = loud * (i as f32 * 0.06).sin();
        }
        x
    }

    #[test]
    fn the_beat_point_is_where_the_vowel_comes_in() {
        for (click, cons, vowel, loud) in [
            (false, 0, 5, 0.6),
            (true, 40, 140, 0.3),
            (false, 60, 200, 0.9),
        ] {
            let w = shape(&word(click, cons, vowel, loud), 48_000, 48_000).unwrap();
            let point = (w.start + w.lead) as i64;
            assert!((point - (vowel * 48) as i64).abs() < 8 * 48, "{point}");
            // The consonant stays, the click does not.
            assert!(w.start <= (vowel - cons) * 48, "{click}: {}", w.start);
            if click {
                assert!(w.start > 48 * 2, "{}", w.start);
            }
            // All equally loud.
            let rms = (w
                .sound
                .iter()
                .skip(w.lead + 480)
                .take(4800)
                .map(|v| v * v)
                .sum::<f32>()
                / 4800.0)
                .sqrt();
            assert!((rms - LEVEL).abs() < 0.03, "{rms}");
        }
    }

    #[test]
    fn a_word_ends_before_the_next_beat() {
        let w = shape(&word(false, 0, 5, 0.6), 48_000, 4800).unwrap();
        assert!(w.sound.len() <= w.lead + 4800);
        assert!(w.sound.last().unwrap().abs() < 0.01, "faded out");
        assert_eq!(shape(&[0.0; 1000], 48_000, 4800), None);
        assert_eq!(shape(&[], 48_000, 4800), None);
    }
}
