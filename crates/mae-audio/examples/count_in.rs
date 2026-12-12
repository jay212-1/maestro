//! Renders a spoken count-in to listen to and measure:
//! `cargo run -p mae-audio --example count_in -- out.wav 120 1.wav 2.wav 3.wav 4.wav`
//! Two bars: the words on the first, a quiet click on every beat of both.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mae_audio::{sound, word};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (out, bpm, files) = (&args[0], args[1].parse::<f64>().unwrap(), &args[2..]);
    let rate = 48_000u32;
    let beat = (60.0 / bpm * f64::from(rate)) as usize;
    let start = rate as usize / 2;
    let mut mix = vec![0.0f32; start + beat * files.len() * 2 + rate as usize];
    let click = sound::click(mae_core::show::ClickSound::Tick, 1.0, rate);
    for b in 0..files.len() * 2 {
        for (i, v) in click.iter().enumerate() {
            mix[start + b * beat + i] += v * 0.15;
        }
    }
    for (b, f) in files.iter().enumerate() {
        let x = sound::read_wav(std::path::Path::new(f), rate).unwrap();
        let w = word::shape(&x, rate, beat * 9 / 10).unwrap();
        println!(
            "{f}: beat point {} ms into the file",
            (w.start + w.lead) * 1000 / rate as usize
        );
        let at = start + b * beat - w.lead;
        for (i, v) in w.sound.iter().enumerate() {
            mix[at + i] += v;
        }
    }
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut wr = hound::WavWriter::create(out, spec).unwrap();
    for v in mix {
        wr.write_sample((v.clamp(-1.0, 1.0) * 32767.0) as i16)
            .unwrap();
    }
    wr.finalize().unwrap();
}
