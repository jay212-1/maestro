# Maestro

Click, cues and conductor screen for live shows, part of the Showtime Suite. Written in Rust (egui),
for macOS, Windows and Linux.

**Status: 0.7, in progress.** Songs with tempo maps, click, cues and announcements work, the click on
phones as a prototype (TCP port 7480), and following timecode from Show Master (MIDI timecode over
RTP-MIDI, port 5010, or LTC). Remote control over HTTP (port 7480) and OSC (UDP 7481) is off unless
switched on. The conductor screen runs on a monitor of its own; NDI is still to come. The plan and its milestones (German): [docs/PLAN.md](docs/PLAN.md).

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

Against a real Show Master (started with `showmaster --headless --local-only --port 7499`):

```bash
SHOWMASTER_PORT=7499 cargo test -p mae-engine --test processes follows_a_real -- --ignored --nocapture
```

Logs are in the `logs` folder of Maestro's settings (macOS: `~/Library/Application Support/maestro`).
