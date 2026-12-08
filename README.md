# Maestro

Click, cues and conductor screen for live shows, part of the Showtime Suite. Written in Rust (egui),
for macOS, Windows and Linux.

**Status: 0.1, in progress.** The frame works: show files, EDIT and SHOW mode, and an engine process
that is watched over. There is no click yet. The plan and its milestones (German): [docs/PLAN.md](docs/PLAN.md).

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

Logs are in the `logs` folder of Maestro's settings (macOS: `~/Library/Application Support/maestro`).
