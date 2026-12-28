# Maestro – notes for Claude Code

Click tracks with cues and announcements, one project per song, exported as audio files for Show Master or
a playback rig – part of the Showtime Suite. Rust workspace, built like the other suite apps (Pulse, Show
Master). **A crash, a click file off the grid or a lost song is a showstopper:** fewer features, but
reliable ones. Since 1.0 Maestro plays no click live; since 2.0 it has no live conductor screens, no NDI and no
timecode input either, and is one process; since 2.1 the conductor screen is exported as a video. `docs/PLAN-1.0.md` and `docs/PLAN.md` are history.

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

- `crates/mae-core` – pure: the model and its file (`show.rs`; `file.rs`: JSON, `schema_version`, atomic
  save), tempo map to times (`tempo.rs`), timecode (`tc.rs`), what an export contains (`export.rs`),
  messages between window and listener (`ipc.rs`), `MAESTRO_CONFIG_DIR` (`paths.rs`), what the list of songs
  shows of a file and splitting old shows into songs (`library.rs`), import from Blueprint's exchange file
  (`blueprint.rs`).
- `crates/mae-tempo` – tempo detection (pure: samples and tapped beats in, beats/sections/meter/bar 1 out):
  `onset.rs` (what begins when), `track.rs` (tempo and beats searched together), `grid.rs` (tempo sections,
  whether the tempo floats, meter and bar 1). The window's side is `maestro/src/app_tempo.rs`.
- `crates/mae-audio` – sound: `score.rs` (a song's click and cues as sample positions), `decode.rs`
  (reading audio files), `bounce.rs` (a song with its stems to channels, offline), `export.rs` and
  `mp3.rs` (the files), `listen.rs` (listening in the editor: a thread of the program that owns the device),
  `sound.rs` (the clicks, announcements from WAV files), `word.rs` (spoken numbers on the beat), `preview.rs`
  (what is heard, mixed ahead), `render.rs` (the audio thread: no allocation, no locks),
  `output.rs` (the device, or silence).
- `crates/sm-timecode` – a copy from Show Master, left as it is. A fix there belongs in the other apps too.
- `crates/maestro` – the program: one process, one window, opened once (`window.lock` in the settings folder).
  `app.rs`: the window and the open song; `app_start.rs`: the start window with the list of songs;
  `app_edit.rs`: the page of a song; `app_timeline.rs`: its timeline; `app_tempo.rs`: tempo detection and
  tapping along; `app_stems.rs`: its audio files; `app_lengths.rs`: how long these are; `app_export.rs`: the
  export window, for the open song or several from the list; `app_import.rs`: import from Blueprint;
  `video/`: the conductor video: `scene.rs` (what is seen at a moment), `paint.rs` (drawing it, preview too),
  `render.rs` (frames from the graphics card), `encode.rs` (FFmpeg as a program of its own), `make.rs` (the file);
  `app_files.rs`: the announcement files window; `say.rs`: announcements (German, English, French voices) and
  the spoken count-in numbers; `song_time.rs`: a song's timeline, worked out once; `settings.rs`: list order,
  recent songs, defaults of a new song; `app_about.rs`, `log.rs`. `theme.rs` has the suite colours; `ui_kit.rs`
  and `ui_buttons.rs` are the same file in every suite app (change them everywhere), `look.rs` is Maestro's own
  part of the look; `suite_status.rs` (the state for Pulse) is the same in several apps; `open_files*.rs` are
  copies from Pulse.
- A `.maestro` file is still `mae_core::Show`, but with **exactly one song**. Texts for the
  conductor screen stay in the model so that old files load and nothing in them is lost; they have no UI. Old shows with
  several songs are split into new files beside them; the old file is never changed.
- One program: launcher and installers handle one program per app.
- `scripts/setup.sh` and `scripts/ui.sh` are identical copies of the files in the other suite
  apps – change all of them together.

## Build and test

See README. No `unwrap()` / `expect()` / `panic!` outside tests. UI texts are English, only glyphs of
egui's default fonts. Tests never touch the real settings or the real Documents folder.
