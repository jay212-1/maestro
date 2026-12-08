# Changelog

## 0.3.1

- Sync Check: a single click far off no longer shows up as drift.

## 0.3.0

- Phones (prototype): phones in the same network scan a QR code and play the click through their
  own headphones. The click is pulled forward by the delay of the headphones. No announcements yet.
- Sync Check: measures how late a headphone is, with a microphone.

## 0.2.0

- Songs: a setlist, tempo map with time signatures and glides, tap tempo, count-in, subdivisions,
  cues with colours. Undo.
- The click: exact to the sample, three sounds, level and outputs of click and announcements apart.
- Announcements: WAV files, or spoken by the computer's own voice while editing. They are kept in
  "Announcements" next to the show.
- SHOW mode: position, cues and the setlist, large. Space = GO, Esc = STOP, arrows = previous/next.
- If the audio device disappears, the song goes on silently and is heard again when the device is
  back. If the engine crashes, its song goes on where it would be.
- Opening a show keeps a copy of it in "Maestro backups" (the last 20).

## 0.1.0

- The frame of Maestro: start page, show files (`.maestro`), EDIT and SHOW mode, saving on its own.
- The engine runs in a process of its own. Window and engine start each other again after a crash;
  the window comes back with the show it had open.
- Icon, install scripts, packages and release script like the other Showtime Suite apps.
