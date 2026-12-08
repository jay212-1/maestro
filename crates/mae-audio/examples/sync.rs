//! Sync Check without a window:
//! `cargo run --release -p mae-audio --example sync -- "UMC1820" 1 2 60` (device, click, mic, seconds)
#![allow(clippy::unwrap_used)]

use mae_audio::check::{summary, Check};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let n = |i: usize| a[i].parse::<usize>().unwrap();
    let c = Check::start(a[1].clone(), [n(2) - 1, n(3) - 1]).unwrap();
    for _ in 0..n(4) / 5 {
        std::thread::sleep(std::time::Duration::from_secs(5));
        let s = c.state();
        println!("{:?} {:?} {:?}", s.error, s.levels, summary(&s.hits));
    }
    let all: Vec<_> = c
        .state()
        .hits
        .iter()
        .map(|h| h.ms.map(|m| (m * 10.0).round() / 10.0))
        .collect();
    println!("{all:?}");
}
