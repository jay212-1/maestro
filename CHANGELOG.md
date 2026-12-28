# Changelog

## 2.1.0

- **The conductor screen as a video.** Export has a second page, "Conductor video": an MP4 (H.264) as long as the
  song's audio file and starting with it, so both can be started together. It shows bar and beat, a light for each
  beat, the cue, the next cue and how far away it is, the title, and streamers that run into the cues. Each part can be
  switched off, moved and made larger, with a preview that follows the song while listening.
- Pictures from 1280 × 720 to 3840 × 2160 and 1024 × 768, 24 to 60 per second; without sound, or with the song, click and
  cues, or all of it.
- Audio files, the video or both can be made, for one song or several from the list. New songs take the settings of the
  song closed last.
- The streamer of a cue is set in the list of cues again: on or off, how many beats, its colour.
- The packages bring FFmpeg along, which writes the video (license in `FFMPEG.txt`), and are larger for it.
- Closing Maestro during an export stops it properly: no half-made files stay behind.

## 2.0.0

Maestro is rebuilt around the single song.

- **One project per song.** The start window is the list of your songs, with title, tempo, length, number of audio
  files and when it was changed. A click on a column sorts, a second one reverses, and "Own order" lets you drag
  the rows. There is a search field; several songs can be ticked and exported together.
- **New song:** a small form with the title and either the tempo or a recording to find it in. Or drop a recording on
  the list: that makes a song named after the file and detects its tempo. Several at once make a song each.
- **Old shows** still open. One with several songs is split, after a question, into a file per song in the same
  folder. The old file is never changed, and no file is overwritten.
- **New tempo detection** for music that is not played to a click: tempo and beats are searched together over the whole
  song, so the click goes along with a band that breathes, slows down or pushes. Quiet parts count as much as
  loud ones. Maestro says in plain words what it found and how sure it is, and suggests whether the click follows a
  steady grid or every beat.
- **Tap along:** where the music is unclear, tap the beat while listening, then detect again: your taps lead the way.
  "Half tempo" and "Double tempo" put right a tempo found at the wrong level.
- **Export** is for the open song, or for several in one go from the list, each with its own settings. WAV and MP3,
  freely assigned channels and separate files are as before. Files are named "Title.wav", with a number in front only
  if the song has one of its own (the field "Number"). The whole setlist in one file is gone; such settings in an old file are ignored.
- **Listening** runs in the program itself; there is no second process any more. An audio device that goes away is
  opened again when it is back.
- Blueprint import makes a song file for each song of the setlist; titles already in the songs folder are left out.
- A new song takes the click sound and the export settings of the song closed last.

Gone:

- The conductor screens (monitor and NDI), the Show mode and the setup of a new show.
- Following timecode (MIDI timecode and LTC). A song's timecode start stays as a note:
  it is listed in "Export summary.txt" beside the exported files, not written into them.

What old files hold about the screens stays in them, but has no buttons any more.

## 1.4.1

- **Linux:** runs on Ubuntu 22.04 and newer (and other distributions from glibc 2.31 on), not only on the newest
  ones like Arch.
- On desktops that leave the window frame to the program (Ubuntu's GNOME under Wayland) the window has a proper
  title bar with its name and the usual buttons.

## 1.4.0

- A song without a number of bars ends with its audio on the timecode too: the screens go on to the next
  song or black then, and not half an hour later. The setlist and SHOW show its length. Without audio it still
  runs until it is stopped.
- Export: "All audio, no click" leaves out the stems with the role Click, "All audio" still takes all of them.
  The layout "Song L/R, click, cues" uses the new one, so a click track is not in the song as well. Exports set
  up before stay as they were.
- Pulse is told which audio files are missing.
- The 20 backup copies of a show no longer push out those of a show with a similar name ("Gala" and "Gala~x").

## 1.3.0

New look:

- Buttons carry a block in Maestro's orange with a drawn symbol (`ui_buttons.rs`, the same file in every
  suite app). What is chosen, dragged or in focus is orange; green, yellow and red stay for states, each
  with its own shape and word.
- The timeline is new: tempo as a line with steps and glides, a ruler with bars and beats, the audio in
  orange with the played part brighter, cues as flags. It zooms (buttons, Cmd/Ctrl + wheel, pinch), pans,
  and follows what is heard. Its waveform is worked out once per view, so long songs stay fluent.
- Setlist: number block, title and length in one line, tempo and timecode start below; move, duplicate and
  delete are symbols above the list. SHOW uses the same rows, larger, and the beats of the bar are blocks.
- A song's notes are beside its timecode start; "What happens" is called "Timeline"; the zoom and Listen are above it.
- Windows have a head with their symbol and scroll when the main window is small. So do the wide tables of a
  song, sideways: until now their last buttons could not be reached in the smallest window. Messages appear at the
  bottom right, over nothing important; problems stay for 15 seconds.

New: Redo (Cmd/Ctrl+Shift+Z).

Fixed – export and audio:

- A damaged spot in an MP3 or FLAC file no longer moves everything after it; it is silent for exactly as
  long as it was.
- An MP3 without a length tag, or a WAV cut off by a full disk, is measured instead of guessed: no song is
  cut off at the end, none gets seconds of silence.
- Two songs with the same number and title no longer overwrite each other's file; channels with the same
  name neither. Names too long or not allowed on Windows are adjusted.
- A WAV larger than 4 GB is refused with a clear message before it is written, instead of being damaged.
- An export that fails or is stopped leaves no half files, also when channels are separate files.
- An announcement file that is missing is named in the export's problems instead of being silent.
- Listening from the middle of a long file starts at once; a new preview never ends right away.

Fixed – timecode and engine:

- Songs are found when the show runs past midnight.
- Timecode switched off stops the song on the screens; a song resumed after a crash ends when the timecode
  stays away; a change of frame rate without signal no longer leaves the screens running.
- LTC: an input that was unplugged is opened again when it is back.
- Settings made while the engine restarts are no longer lost.
- Starting to listen no longer holds up the engine.

Fixed – editing:

- Opening a damaged file keeps the open show open. Files saved with a byte order mark open.
- A duplicated song no longer sits at the same timecode start as its original (nor a song that is in a
  Blueprint setlist twice).
- Results of a tempo detection or export only go into the show they were started in.
- The Export window changes nothing by just being open.
- Audio files that come back or change on disk are read again.
- Two announcements with the same name made at the same time no longer overwrite each other.
- The start screen no longer hangs when a recent show is on a network drive that is off.
- NDI: one failed picture no longer leaves an error standing.

## 1.2.0

- Tells Pulse how it is doing: the open show, whether it runs live, and what does not work right now, such as
  a missing file. A small status file in the user's data folder is written every two seconds on a thread of
  its own; Pulse Agent on this computer reads it. Nothing goes out to the network from here.

## 1.1.0

- Calmer window on the Showtime Suite's shared design tokens (`ui_kit.rs`, the same file in every suite
  app): one set of surfaces, text greys and status colours with WCAG AA contrast, 4/8 px spacing, five
  text sizes, small radii. Nothing under 12 px any more.
- EDIT: a song's parts are sections with a neutral heading and a line instead of orange-titled cards.
- Modes read `Edit` and `Show`; "Setlist", "Recent shows" and "Setup" are written normally.
- The timecode line under EDIT has a status mark and normal text; only the timecode digits stay
  monospace. The engine state in the status bar has a mark and a word, not only a coloured dot.
- The SHOW view and the conductor screen (window and NDI) keep their layout.
- The window opens where it was closed, at its last size (not on a monitor that is gone).
- With the keyboard (Tab) the focused control gets a visible ring; animations follow the system's
  "reduce motion".
- New UI test: start page, setup, EDIT and SHOW at the minimum size, 1280×720, 1920×1080 and 2560×1440,
  each at 100, 150 and 200 % scaling – nothing cut off at the sides, no texts on each other.

## 1.0.0

Maestro makes click tracks now; it no longer plays the click live. Since 0.11.0 (the last release):
songs get their audio files (stems) with roles; tempo, tempo changes, time signature and bar 1 are
detected in them; click, cues and stems are exported as WAV or MP3 per song or as the whole setlist,
with free channel layouts; songs can be listened to in the editor; the conductor screens follow
Show Master's timecode. Details in 0.12.0 to 0.14.0 below. A guide (German): docs/ANLEITUNG.md.

- Long run: a soak test follows MTC through three songs for an hour (any length with
  `SOAK_MINUTES`): always the timecode's song, the screen's start estimate moves by less than half a
  frame, memory stays.
- Detect tempo reads the audio piece by piece and mixes it to one channel at once: a long file
  with many channels no longer sits in memory as a whole.
- SHOW is monitoring: the timecode's state and time, the song the timecode is in with bar, beat,
  tempo and cues, the next song. Previous and Next pick the entry the screens show while no song
  runs (texts). The conductor screens (monitor and NDI) follow the timecode as before.
- Removed: GO, STOP, PANIC and RESUME; the click on phones (web page, port 7480); remote control over
  HTTP and OSC; Sync Check; "Wait 0.5 s after GO" and "When the timecode stops coming" (the screens
  stop after the freewheel time).
- The audio settings are now "Preview output": the device listening in the editor plays on (outputs
  1 and 2). The setup's first step asks for it.
- Space in EDIT listens to the song from the marker, Esc stops listening.
- A song's timecode start is where its export file starts; Export can set it.

## 0.14.0

- Detect tempo (Audio card): finds the beats, tempo changes, time signature (3/4 or 4/4) and bar 1
  in the song's audio, in all files together or in the one chosen under "Tempo from". A file with
  the role Click gives an exact grid from its clicks. It fills the tempo map (steady sections that
  meet the beats to the end, glides), the song length, bar 1 and the beats for "Click follows:
  Free". Runs beside the window with progress and Stop; Undo takes it back. An unclear beat is
  reported.
- "Bar 1 here": bar 1 on the beat nearest the marker in the timeline.
- Free songs: drag a beat line in the timeline to move that one beat.
- New crate mae-tempo: spectral-flux onsets, tempo by autocorrelation over 8 s windows, beats by
  dynamic programming in two passes, each beat moved onto its attack to the millisecond.

## 0.13.0

- Export (button in the top bar): click, cues and stems as WAV (44.1/48 kHz, 16/24 bit, any number
  of channels) or MP3 (mono/stereo, 96-320 kbit/s). Each channel carries the click, the cues
  (announcements), both, the stems of a role (or all audio) left, right or both, or silence.
  Layouts to start from: stereo click/cues, mono, song L/R + click + cues, 8 channels for the
  playback rig. Optionally each channel a mono file of its own.
- A file for each song ("12 Title.wav") or the whole setlist in one file with a gap between songs.
  Songs in a setlist file start on a whole timecode frame, and the songs' timecode starts can be set
  from the file (start of the file on the timecode is chosen). An "Export summary.txt" lists files,
  songs, lengths and timecode starts. Files are written next to their final name and renamed when
  complete; Stop leaves nothing behind. Samples over full scale are counted and reported.
- Listen in the editor: the song's audio with click and cues on outputs 1 and 2, from the start or
  from where the timeline was clicked, with levels for click and audio. Unsaved edits are heard.
- Fixed: the timecode start field of a song overwrote a start set elsewhere with what it showed.

## 0.12.0

First step of Maestro 1.0: click tracks are exported instead of played live (plan in
`docs/PLAN-1.0.md`).

- Songs get their audio: the recording or its stems (WAV, AIFF, FLAC, MP3, M4A/AAC, ALAC), added
  with "Add audio files ..." or dropped on the window. Each stem has a role (Song, Click, Pads,
  BV ...), a gain, a start in the song's audio and a mute. The role is guessed from the file name.
- The timeline draws the audio under bars and cues. Dragging it moves the click against the
  audio; "Bar 1 at" sets the same to the millisecond.
- A song's click can follow the tempo map (Grid, as before) or every beat where the band played
  it (Free; the beats come with tempo detection in 0.14).
- Announcements may now be any of these audio formats, not only WAV.
- Show files are schema 2 (older Maestro versions do not open them); schema 1 files open as
  before.

## 0.11.0

- Spoken count-in in time: each number is placed by where its vowel comes in (where the voice gets
  half as loud as it gets), not by the first sound in the file. The French voices start some
  numbers with a little noise and "trois" only after 140 ms of near silence, so the count came
  unevenly. The consonant before the vowel stays; all numbers are brought to the same level and end
  before the next beat. Works with the number files already made.
- Songs can have numbers of their own ("No." next to the title, e.g. 12, 3a, E1). Empty: the place
  in the setlist, as before. The setlist, SHOW and the conductor screen show it, and remote control
  starts by it: `start?song=12`, OSC `/maestro/start 12` or `/maestro/start "3a"`. A number used
  twice is pointed out.
- `cargo run -p mae-audio --example count_in -- out.wav 120 1.wav 2.wav 3.wav 4.wav` renders a
  spoken count-in to listen to.

## 0.10.0

- EDIT shows the song at a glance: a timeline ("What happens") with the count-in, the tempo
  sections (BPM, time signature, glides), the bars, every cue with its streamer and announcement,
  the time, and while the song plays where it is. Hovering a cue tells its details; clicking it
  jumps to its row.
- A line under the title sums the song up: tempo, length, count-in, cues and how it starts.
- The song's settings are in cards instead of one long list: Click (length, count-in, spoken,
  clicks per beat), Start (timecode, wait after GO), Tempo, Cues and announcements. The show
  settings likewise: Show, Click sound, Conductor screen.
- The setlist shows under each song its tempo, time signature, length and whether GO or the
  timecode starts it; the song playing is marked.

## 0.9.0

- French announcements: "Speak" now has German, English and French voices. On a Mac a voice for
  France is preferred over a Canadian one.
- Spoken count-in: a song can have its count-in counted by the computer's voice ("1, 2, 3, 4")
  instead of clicked (song editor, "Spoken" next to "Count-in bars"). The numbers are spoken once,
  into "Announcements/Count-in" next to the show, when a song first needs them; each word starts on
  its beat (the voice file's leading silence is cut), on the click's outputs, at the level of the
  first beat. A missing number clicks as before, and the engine warns about it.
- Announcement files window (EDIT › Announcements, or "Files…" below the cues): every WAV next to
  the show with its length, size and the cues that use it; play a file, speak it again (in another
  voice perhaps), delete one or all unused files (cues that used a file lose it, one undo step),
  open the folder, and speak the count-in numbers again.
- A file spoken again replaces the old one only once it is complete.

## 0.8.6

- Robustness tests for the shared RTP-MIDI and timecode readers: 300,000 random, cut-off and corrupted packets without a crash (the same tests as in Show Master and Lantern).
- `chase.rs` formatted like Show Master's copy.

## 0.8.5

- Timecode: the click follows to well under a millisecond. The lock is timed by the least late of
  the lock frames, and while locked the position follows the earliest arrivals (network delay is
  only ever late); it is corrected beyond 2 ms instead of a quarter frame (10 ms at 25 fps). A test
  sends MTC over RTP-MIDI and measures the click against it: before up to 4 ms off on this
  computer alone, now below 1 ms.
- With Show Master 1.2.0 the click also meets Show Master's sound: Show Master used to send its
  timecode about two audio buffers early (20–40 ms), so the click came that much too early.

## 0.8.4

- Tests: the check how far the song position estimate moves allows half a frame (8 ms) instead of
  4 ms. On a busy computer it measured 4.6 ms and stopped the release.

## 0.8.3

- A start screen like in the other suite apps: New show, Open show, From Blueprint and the recent
  shows (a show that is gone says so), over a banner.
- New show: name and place in a form (Documents/Maestro unless another is chosen). From Blueprint:
  the show is named after the setlist and gets its songs.
- A new show runs through a setup: Audio (device, click and announcement outputs), Screen (monitor
  and NDI), Timecode (source and remote control), Ready (what is set up). "Skip setup" goes to EDIT
  at once; everything stays changeable with the buttons Audio outputs, Screen and Timecode. Keys
  do not start songs during the setup.

## 0.8.2

- A test that measures how the NDI runtime counts receivers. The notes of 0.8.0 that the runtime
  counts them wrong and does not keep the frame rate were wrong: both came from Maestro's own test.

## 0.8.1

- File › About Maestro: version, licence and the NDI notice.
- The NDI settings link to ndi.video and name the NDI trademark, as the NDI licence asks.
- A NOTICE file with the terms for the NDI parts; it ships with every download.

## 0.8.0

- NDI: the conductor screen as an NDI source, in its own process (`maestro --ndi`) that the engine
  starts and restarts when it crashes or hangs; the click and the monitor never wait for it. Sizes
  from 640×480 to 1920×1200 or any other, 25/30/50/60 frames a second, a delay of its own. Set up in
  "Screen"; the status bar shows it. Needs the NDI runtime (NDI Tools).
- File › Import from Blueprint…: the songs of a Blueprint setlist (exchange file of Blueprint 1.0.1 or
  newer) with title, tempo, length and notes; breaks and announcements become text entries. Songs
  already in the show keep their tempo maps and cues; entries the setlist does not have are kept at
  the end or removed, as you choose.
- Conductor screen: a big text no longer breaks a word in two, and long texts no longer slow the
  screen down.

## 0.7.0

- Conductor screen: bar and beat, cue, and a line with song title and cue number each go to one of
  nine places, with their own size. By default: bar and beat top left, cue in the centre, title and
  cue number at the bottom.
- Cues have a number (free text, e.g. "12" or "3a").
- Each cue has its own streamer: on or off, its colour, how many beats before the cue it starts.
  The width of streamers is set per show.

## 0.6.0

- Conductor screen, simpler: black, with bar and beat, the cue, and a streamer as on a scoring stage
  (a line across the whole screen into the cue, a white punch at it). Each can be switched off per
  show. The layouts and sizes of 0.5.0 are gone.
- Text entries in the setlist (e.g. for the host): while one is selected and no song plays, its text
  fills the conductor screen. GO on a text entry moves on to the next entry.

## 0.5.0

- Conductor screen on a monitor of its own: song, tempo, time left, bar and beat, a field per beat,
  the cue, the next cue with its countdown, a streamer that runs into the next cue and flashes at it,
  the whole song with its cues, and 4-3-2-1 during the count-in.
- Three layouts (rows, side by side, big beat); every part off or S/M/L. Per show, or per song. A
  preview next to the settings, wide and 4:3.
- The monitor and how late it shows the picture are set per computer ("Screen"). The status bar shows
  how smoothly the screen is drawn.

## 0.4.0

- Timecode: songs can have a timecode start. With MIDI timecode from Show Master (RTP-MIDI, found
  by Bonjour) or LTC on an audio input, the timecode picks the song and where it is, also in the
  middle of a song. It locks after 4 frames, goes on by itself for 2 s when the timecode stops, and
  stops at once on a stop or when it runs backwards. Per song: stop or play on when it is lost.
- PANIC (SHOW mode, only with timecode): silence, and the timecode is ignored until RESUME.
- Remote control, off unless switched on: HTTP `/api/v1/start?song=N`, `go`, `stop`, `next`,
  `previous`, `panic`, `resume` on port 7480, and OSC (`/maestro/start 3`, ...) on UDP port 7481;
  optionally only from some addresses.
- Warnings for songs that overlap on the timecode.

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
