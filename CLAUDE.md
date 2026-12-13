# Maestro – notes for Claude Code

Click, cues, announcements and conductor screen of the Showtime Suite. Rust workspace, built like the
other suite apps (Pulse, Show Master). **A crash or a click out of sync is a showstopper:** fewer
features, but reliable ones. The approved plan is `docs/PLAN.md`.

## Git workflow

- **Work directly on `main`.** No feature branches, no pull requests.
- **Before you start and before every push:** `git pull --rebase`, then build and test, then push.
- Never force-push `main`, never rewrite pushed history, never delete or move tags.

## Version and changelog with every change

- Every change raises the version in the root `Cargo.toml` (`[workspace.package] version`), then
  `cargo update -w` so `Cargo.lock` follows. Small changes: patch step; a new milestone: minor step.
- Add a `## x.y.z` section at the top of `CHANGELOG.md` (English).
- New decisions go into `docs/decisions.md` (German, one line each).
- After each milestone: update `docs/FORTSCHRITT.md`.

## Releases

Released files go to **`jay212-1/maestro-releases`** (only downloads and a README, never develop
there). No release without Jan's go-ahead.

## Layout

- `crates/mae-core` – pure: the show and its file (`file.rs`: JSON, `schema_version`, atomic save),
  tempo map to times (`tempo.rs`), messages between window and engine (`ipc.rs`),
  `MAESTRO_CONFIG_DIR` (`paths.rs`), import from Blueprint's exchange file (`blueprint.rs`).
- `crates/mae-tempo` – tempo detection (pure: samples in, beats/sections/meter/bar 1 out); the editor side is
  `maestro/src/app_tempo.rs`.
- `crates/mae-audio` – the click: `score.rs` (a song as sample positions), `render.rs` (the audio
  thread: no allocation, no locks), `output.rs` (the device, or a silent clock).
- `crates/mae-view` – the conductor screen: `scene.rs` (what it shows at a moment), `paint.rs` (drawing it
  with egui, for the monitor and NDI), `clock.rs` (the engine's song time on this process's clock).
- `crates/mae-net` – the click on phones: web server, and the page (`phone.html`); `remote.rs`:
  commands over HTTP and OSC.
- `crates/sm-timecode`, `sm-rtpmidi`, `sm-mdns` – copies from Show Master / Lantern, left as they are.
  A fix there belongs in the other apps too. `mae-core/src/chase.rs` is a copy of Show Master's too.
- `crates/mae-engine` – `player.rs` (the transport, a thread of its own), `player_tc.rs` (following timecode), `timecode.rs` (MTC / LTC in), `server.rs` (the engine process, restarts a vanished window), `ndi.rs` (keeps the NDI process running), `link.rs` (the
  window's side, restarts a vanished engine), `log.rs`.
- `crates/maestro` – the one program: the egui window, with `--engine` the engine, with `--ndi` the NDI
  process (`ndi/`: `out.rs` the NDI runtime, a copy from Lantern; `render.rs` egui on the GPU without a window). `app_edit.rs`,
  `app_show.rs`: the two modes; `app_sync.rs`: timecode and remote control; `app_screen.rs`: the conductor screen
  window, its layout editor and the NDI settings; `app_import.rs`: import from Blueprint; `app_start.rs`: start screen, new-show form, banner; `app_setup.rs`: the setup a new show runs through (the same contents as the windows Audio outputs, Screen, Timecode); `platform.rs` is a copy from Lantern; `say.rs`: announcements (German, English, French voices) and the spoken count-in numbers; `app_files.rs`: the announcement files window; `app_timeline.rs`: the song timeline in EDIT and the setlist lines; `theme.rs` has the suite colours; `open_files*.rs` are copies from Pulse.
- One program for all processes: launcher and installers handle one program per app.
- `scripts/setup.sh` and `scripts/ui.sh` are identical copies of the files in the other suite
  apps – change all of them together.

## Build and test

See README. No `unwrap()` / `expect()` / `panic!` outside tests. UI texts are English, only glyphs of
egui's default fonts. Tests never touch the real settings or the real Documents folder.
