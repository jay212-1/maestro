//! Measures the clicks that come in at a device, e.g. a loopback:
//! `cargo run --release -p mae-audio --example listen -- "BlackHole 64ch" 60 [channel]`
#![allow(clippy::unwrap_used, clippy::expect_used)]

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::{Arc, Mutex};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let secs: u64 = a[2].parse().unwrap();
    let ch: usize = a.get(3).map_or(0, |c| c.parse().unwrap());
    let d = cpal::default_host()
        .input_devices()
        .unwrap()
        .find(|d| d.name().is_ok_and(|n| n == a[1]))
        .expect("no such device");
    let c = d.default_input_config().unwrap();
    let (n, rate) = (usize::from(c.channels()), f64::from(c.sample_rate().0));
    let got = Arc::new(Mutex::new(Vec::<f32>::new()));
    let g = got.clone();
    let s = d
        .build_input_stream(
            &c.config(),
            move |x: &[f32], _: &cpal::InputCallbackInfo| {
                g.lock().unwrap().extend(x.chunks(n).map(|f| f[ch]));
            },
            |e| eprintln!("{e}"),
            None,
        )
        .unwrap();
    s.play().unwrap();
    std::thread::sleep(std::time::Duration::from_secs(secs));
    drop(s);
    let x = got.lock().unwrap();
    let peak = x.iter().fold(0f32, |m, v| m.max(v.abs()));
    let mut hits = Vec::new();
    let mut quiet = 10_000;
    for (i, v) in x.iter().enumerate() {
        if v.abs() > 0.001 {
            if quiet > (rate * 0.05) as usize {
                hits.push(i);
            }
            quiet = 0;
        } else {
            quiet += 1;
        }
    }
    let gaps: Vec<usize> = hits.windows(2).map(|w| w[1] - w[0]).collect();
    let mut kinds = std::collections::BTreeMap::new();
    for g in &gaps {
        *kinds.entry(*g).or_insert(0) += 1;
    }
    println!(
        "{n} channels, {rate} Hz, {} frames, peak {peak:.3}",
        x.len()
    );
    println!("{} clicks; gaps in samples (count): {kinds:?}", hits.len());
    if let (Some(a), Some(b)) = (hits.first(), hits.last()) {
        println!("first to last: {:.6} s", (b - a) as f64 / rate);
    }
}
