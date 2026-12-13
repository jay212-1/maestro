# Maestro

Click tracks with cues and announcements for live shows, and the conductor screen – part of the
Showtime Suite. Written in Rust (egui), for macOS, Windows and Linux.

**Status: 1.0.** Per song: tempo map or the beats of a recording, cues, announcements (German, English,
French voices) and a spoken count-in. The song's audio files (stems) are imported, their tempo, tempo
changes, time signature and bar 1 are detected, and the click fits the recording. Export writes WAV
(any number of channels) or MP3: per song or the whole setlist, each channel carrying the click, the
cues, both, stems of a role (pads, backing vocals …) or silence – for Show Master or a playback rig.
Maestro plays nothing during the show: Show Master plays the files, and Maestro's conductor screens
(a monitor of its own, and NDI) follow its timecode (MIDI timecode over RTP-MIDI, port 5010, or LTC).
In the editor a song can be listened to with its click. Songs can be imported from Blueprint. The plan
of 1.0 (German): [docs/PLAN-1.0.md](docs/PLAN-1.0.md); the guide (German): [docs/ANLEITUNG.md](docs/ANLEITUNG.md).

MP3 files are written with LAME (LGPL); see [NOTICE](NOTICE).

## NDI

NDI output uses the NDI runtime installed on the computer (NDI Tools from
[ndi.video](https://ndi.video/tools/)); Maestro does not ship it. NDI® is a registered trademark of
Vizrt NDI AB. Maestro is not a product of Vizrt NDI AB. The NDI runtime has its own licence
([NDI SDK licence](https://ndi.link/ndisdk_license)); the terms that apply to the NDI parts are in
[NOTICE](NOTICE).

## Install

Downloads: [maestro-releases](https://github.com/jay212-1/maestro-releases/releases). From the source:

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

Against a real Show Master (started with `showmaster --headless --local-only --port 7499`):

```bash
SHOWMASTER_PORT=7499 cargo test -p mae-engine --test processes follows_a_real -- --ignored --nocapture
```

Logs are in the `logs` folder of Maestro's settings (macOS: `~/Library/Application Support/maestro`).
