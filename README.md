# Maestro

Click, cues and conductor screen for live shows, part of the Showtime Suite. Written in Rust (egui),
for macOS, Windows and Linux.

**Status: 0.3, in progress.** Songs with tempo maps, click, cues and announcements work, and the click on
phones as a prototype (TCP port 7480). Timecode and conductor screen are still to come. The plan and its milestones (German): [docs/PLAN.md](docs/PLAN.md).

## Install

There is no release yet. From the source:

```bash
bash install-mac.sh   # macOS
./install.sh          # Linux
```

## Develop

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check
MAESTRO_SHOTS=/some/folder cargo test -p maestro --test ui   # UI tests also write screenshots
```

Measure the click through a loopback device, while Maestro plays into it:

```bash
cargo run --release -p mae-audio --example listen -- "BlackHole 64ch" 60
```

Logs are in the `logs` folder of Maestro's settings (macOS: `~/Library/Application Support/maestro`).
