# Maestro

Click tracks with cues and announcements, made to fit a song's recording – part of the Showtime Suite.
Written in Rust (egui), for macOS, Windows and Linux.

**2.0: one project per song.** The start window is a list of your songs. A song has its recordings (stems),
a tempo map or the beats of the recording, cues, announcements (German, English, French voices) and a spoken
count-in. Maestro detects the tempo, also of a band that plays freely; where the music is unclear, tap along
and detect again: your beats lead the way. A song can be listened to with its click.

Export writes WAV (up to 64 channels) or MP3, one song or several, each channel carrying the click, the
cues, both, stems of a role (pads, backing vocals …) or silence – for Show Master or a playback rig. The
conductor screen (bar and beat, cues, streamers) can be exported as an MP4 of the same length. Maestro plays
nothing during the show.

Shows made with Maestro 1.x open too: one with several songs is split into a file per song beside the old
file, which stays as it is. The live conductor screens, NDI and following timecode are gone with 2.0; who needs
them stays on 1.4. Songs can be imported from Blueprint. The guide (German):
[docs/ANLEITUNG.md](docs/ANLEITUNG.md).

MP3 files are written with LAME (LGPL); see [NOTICE](NOTICE). Videos are written by FFmpeg, which the packages
bring along (see `packaging/FFMPEG.txt`); when built from source Maestro uses an installed `ffmpeg`.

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

Logs are in the `logs` folder of Maestro's settings (macOS: `~/Library/Application Support/maestro`).
