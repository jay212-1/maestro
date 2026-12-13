# Maestro 1.0 – Click-Tracks exportieren statt live klicken

## Context

Den Click live per Timecode oder OSC auszulösen, ist im Alltag mühsam. Er lässt sich schlecht an die Tracks angleichen, Tempowechsel laufen nicht sauber mit, und über WLAN kam er bis zu einem Schlag zu spät. Künftig erzeugt Maestro Click und Cues als **Audiodateien**, und Show Master spielt sie zusammen mit den Tracks ab. Die Conductor- und Confidence-Screens (Fenster und NDI) bleiben und folgen dem Timecode.

Mit Jan geklärt (2026-12-13):
- **Screens:** Sie folgen nur dem Timecode (MTC/LTC) von Show Master. Maestro gibt in der Show keinen Ton aus.
- **Tempo-Erkennung:** Beide Fälle, pro Song wählbar:
  - *Raster*: Der Song wurde zum Click aufgenommen. Maestro findet das Raster mit Tempowechseln in Stufen.
  - *Frei*: Der Click folgt jedem einzelnen Schlag.
- **Export:**
  - Zuschnitt: pro Song eine Datei oder die ganze Setlist in einer Datei, beim Export wählbar.
  - Kanäle: pro Kanal Click, Cues oder Click + Cues; wahlweise getrennte Dateien; die Song-Aufnahme als Kanal; Mehrkanal fürs Playback-Rig (Pads, Backing Vocals, Click, Cues …).
- **Stems:** Beliebig viele Audiodateien pro Song, jede mit einer Rolle (z. B. „Pads“). Die Kanäle des Exports wählen Rollen aus.
- **Formate:** WAV (48 / 44,1 kHz, 16 / 24 Bit, beliebig viele Kanäle). MP3 nur in Mono oder Stereo.
- **Wegfallen:** Click auf Handys, Fernsteuerung per HTTP/OSC, Live-Click per GO und per Timecode.
- **Wiedergabe:** Nur als Vorhören im Editor, also Song-Audio plus Click. Einen Probenmodus gibt es nicht.

Der Editor bleibt im Kern gleich: Zeitleiste, Tempo-Abschnitte, Cues, Ansagen und gesprochener Count-In.

## Modell (mae-core, `SCHEMA_VERSION` 2 mit Migration)

- `Song` bekommt neue Felder:
  - `stems: Vec<Stem>` mit `Stem { id, file (relativ zur Show), role: String, gain_db, offset_secs, mute }`.
  - `analyze: Option<Id>`: welcher Stem analysiert wird. Leer heißt: die Mischung aller Stems.
  - `mode: Grid | Free`.
  - `beats: Vec<f64>`: nur für *Frei*. Das sind die Schlagzeiten in Sekunden ab Songbeginn, Takt und Taktart kommen aus der Tempo-Map.
  - `start_secs`: wo Takt 1 in der Aufnahme liegt.
- **Zeitachse eines Songs:** 0 ist der Dateibeginn des Exports, also das Frühere von Count-In-Beginn und Audiobeginn. `tc_start` bezeichnet diesen Punkt.
- `tempo.rs`, `Timeline::new` hat zwei Fälle:
  - *Raster*: wie heute, nur zusätzlich um `start_secs` verschoben.
  - *Frei*: Die `Beat`s kommen direkt aus `beats`.

  Alles, was `Timeline` liest (Score, Screens, Zeitleiste), bleibt dadurch unverändert.
- Neu in `Show`: `export: ExportSettings`.
  - `channels: Vec<Channel { name, content: Click | Cues | ClickCues | Role(String) | SongMix }>`.
  - Dazu `format` (Wav/Mp3), `rate`, `bits`, `split` (eine Datei / getrennte Dateien pro Kanal) und `gap_secs` zwischen den Songs der Setlist.
  - Vorlagen: „Stereo: L Click, R Cues“, „Mono Click+Cues“ und „Rig 8 ch“.
- Entfällt im Modell: `lead`, `on_loss` (die Screens werden bei Timecode-Verlust nach Freewheel schwarz) sowie `ToEngine::Go/Start/Stop/Panic/Resume`.
- Alte Shows lesen sich ohne Verlust: `mode = Grid`, `start_secs = 0`, keine Stems.

## Audio (mae-audio)

- **Einlesen:** `decode.rs` mit `symphonia` (WAV, AIFF, FLAC, MP3, M4A/AAC) und `rubato` zum Resampling. Das ersetzt das reine WAV-Lesen in `sound.rs::read_wav` (`resample` dort fällt weg).
- **Wellenform:** `peaks.rs` legt eine Wellenform-Übersicht (Min/Max je Block) als Cache-Datei neben der Show ab.
- **Offline-Bounce:** `bounce.rs` rendert blockweise, sampelgenau und ohne Echtzeit-Thread.
  - `Score` (`score.rs`) bleibt die Quelle für Click und Cues. Die Busse `Bus::Click` und `Bus::Say` gehen auf die gewählten Kanäle.
  - Stems werden blockweise gestreamt statt ganz in den Speicher geladen, mit Gain, Offset und Rolle je Kanal.
  - Ergebnis: N Kanäle als f32-Blöcke an einen Writer.
- **Dateien schreiben:** `export.rs`.
  - WAV über `hound`: 16/24 Bit, die Startzeit als BWF-`bext`-Zeitreferenz, atomar über eine temporäre Datei mit Umbenennen.
  - MP3 über `mp3lame-encoder` (LAME, LGPL; die Quellen sind offen, eine Lizenzzeile kommt in den NOTICE).
  - Zuschnitt pro Song oder für die Setlist. Beim Setlist-Export setzt Maestro auf Wunsch die `tc_start` jedes Songs passend zu seiner Lage in der Datei. Dann stimmen die Screens, sobald Show Master die Datei mit Timecode abspielt.
- **Vorhören:** Die Engine spielt eine Stereo-Abhörmischung (Song plus Click plus Cues) ab einer Position. Ein Streamer-Thread bounct sie vorab in einen `rtrb`-Ringpuffer, und `render.rs` liest nur noch daraus. Damit gilt weiter: kein Allokieren und keine Locks im Audio-Thread. `output.rs` bleibt.
- **Entfällt:** Echtzeit-Click aus Score-Hits in `render.rs`. Der Messweg `check.rs` (Click-Prüfung über den Eingang) fällt ebenfalls weg, weil es keinen Live-Click mehr gibt.

## Tempo-Erkennung (neues Crate `mae-tempo`, rein und ohne Geräte)

- **Onset-Hüllkurve:** spektraler Fluss aus einer STFT (`rustfft`), Fenster 2048, Schritt 512 (ca. 10,7 ms bei 48 kHz), mit Log-Kompression.
- **Tempo:** Autokorrelation beziehungsweise Tempogramm über gleitende Fenster von 8 s, mit einer Vorliebe für 70–180 bpm. Das Ergebnis ist ein Tempoverlauf.
- **Schläge:** dynamische Programmierung nach Ellis, die Onset-Stärke gegen gleichmäßige Abstände abwägt. Ergebnis sind die Schlagzeiten.
- ***Raster*:** Die Schlagzeiten werden in stückweise konstante Tempo-Abschnitte zerlegt (Wechsel ab 0,5 bpm, mindestens 2 Takte, mit Ausgleichsgerade je Abschnitt). Daraus entstehen Einträge für `Song::tempo` mit Taktanfängen. Eine Rampe wird erkannt, wenn das Tempo linear läuft.
- ***Frei*:** Die Schlagzeiten werden direkt `Song::beats`.
- **Taktart und Takt 1:** Maestro schlägt sie vor (Betonung im Tiefbass, Periodizität 3/4/6). Man bestätigt sie im Editor mit „Bar 1 here“ und der Taktart. Die Erkennung ist ein Vorschlag, man kann ihn immer bearbeiten.
- **Song mit Click-Spur:** Hat ein Stem die Rolle „Click“ oder wird er als Analyse-Quelle gewählt, findet die Erkennung die Klicks direkt über die Transienten. Das ergibt ein exaktes Raster.
- Läuft im Hintergrund-Thread des Fensters mit Fortschritt und Abbrechen. Jedes Ergebnis lässt sich rückgängig machen.
- **Tests:**
  - synthetische Signale: Click mit Tempowechsel und Rampe, Drum-Loop mit Rauschen, freies Tempo mit Schwankung
  - Toleranz: Schläge ±10 ms, Tempo ±0,2 bpm im Raster-Modus

## Editor (crates/maestro)

- `app_timeline.rs`:
  - Die Wellenform der Stems liegt unter Takten und Cues, Schläge sind als Striche markiert.
  - Klicken setzt die Abspielposition fürs Vorhören.
  - Ziehen verschiebt das ganze Raster (`start_secs`) oder, im Modus *Frei*, einen einzelnen Schlag.
  - Zoom und Scroll.
- **Neue Karte „Audio“ im Song** (`app_stems.rs`): Stems hinzufügen per Dateidialog und Drag & Drop, dazu Rolle, Gain, Offset und Mute. Außerdem die Wahl der Analyse-Quelle und die Knöpfe „Detect tempo“ (Raster/Frei) und „Bar 1 here“.
- **Vorhören:** Play/Stop, Leertaste, Lautstärke von Click und Song getrennt.
- **Neues Fenster „Export“** (`app_export.rs`):
  - Kanäle als Liste mit Name und Inhalt aus Click, Cues, Click+Cues, Rolle oder Song-Mischung; Vorlagen; Format, Rate, Bit und getrennte Dateien.
  - „Each song“ oder „Whole setlist“ mit Lücke und dem Haken „set timecode starts“.
  - Zielordner, Fortschritt und eine Zusammenfassung (Dateien, Längen, TC-Starts) als Textdatei neben den Exporten.
- **Setlist-Zeilen:** zeigen zusätzlich die Zahl der Stems und die Analyse-Art.

## Show-Modus, Engine, Netz

- **SHOW-Modus** (`app_show.rs`) wird zur Überwachung:
  - Timecode-Zustand und welcher Song gerade laufen müsste, Takt.Beat und nächster Cue.
  - Screens und NDI wie bisher. Kein GO, kein STOP, kein PANIC.
- **Engine** (`player.rs`, `player_tc.rs`):
  - Sie spielt keinen Click mehr, sondern berechnet aus dem Timecode, welcher Song gerade läuft und an welcher Stelle. Das ist die bisherige Chase-Logik in `mae-core/src/chase.rs` und `player_tc.rs::follow_to`, nur ohne `controller.play`.
  - Der Status (`Playing`) geht wie heute an Fenster und NDI. `mae-view` (Scene, Paint, Clock) bleibt unverändert.
  - Ihr Audio-Ausgang ist nur fürs Vorhören da.
- **Entfernen:**
  - `mae-net` ganz (phone.html, remote.rs), `app_phones.rs` und die Fernsteuerung in `app_sync.rs`
  - im Assistenten der Click-Ausgang; aus Audio wird „Preview output“
  - `ToEngine::Go/Start/Stop/Panic/Resume`
  - Tests: `mae-net/tests/phones.rs` und die Teile von `mae-audio/tests/click.rs` für den Live-Weg
- **Bleiben:** `sm-timecode`, `sm-rtpmidi`, `sm-mdns` sowie MTC/LTC-Eingang, NDI und die Neustart-Logik zwischen Fenster und Engine.

## Meilensteine (jeweils Version, CHANGELOG, `docs/decisions.md`, `FORTSCHRITT.md`, Commit und Push auf main)

1. **0.12.0 Stems und Modell:** Schema 2 mit Migration, Decoder, Wellenform, Karte „Audio“, Wellenform in der Zeitleiste, Raster verschieben.
2. **0.13.0 Export und Vorhören:** Bounce, WAV und MP3, Kanalbelegung mit Vorlagen, Song- und Setlist-Export, TC-Starts setzen, Vorhören in der Engine.
3. **0.14.0 Tempo-Erkennung:** `mae-tempo` mit Raster und Frei, „Bar 1 here“, Einzelschläge ziehen, Click-Spur als Quelle.
4. **1.0.0 Live-Click raus:** Show-Modus als Überwachung, `mae-net` und Fernsteuerung entfernen, Einrichtung anpassen, README, ANLEITUNG und CLAUDE.md überarbeiten. Danach mit `install-mac.sh` installieren.

Jeder Meilenstein lässt sich für sich benutzen. Bis Meilenstein 4 funktioniert der alte Live-Click noch.

## Wiederverwenden

- `mae-audio/src/score.rs` (`Score::new` mit Count-In-Zahlen und Ansagen) als Quelle für den Bounce
- `mae-core/src/tempo.rs` (`Timeline`)
- `maestro/src/say.rs` (Ansagen-Dateien)
- `mae-audio/src/word.rs` (Wortanfang ausrichten)
- `mae-core/src/file.rs` (atomares Speichern)
- `mae-core/src/chase.rs` und `player_tc.rs` (Timecode folgen)
- `mae-view` komplett
- `open_files*.rs` (Dateidialoge)

## Verifikation

- `cargo clippy --workspace --all-targets -- -D warnings` und `cargo test --workspace` nach jedem Meilenstein (`RUST_MIN_STACK=33554432`, `-j 4`).
- **Bounce-Tests:**
  - Click-Transienten liegen sampelgenau auf `Timeline`-Zeiten
  - Kanalbelegung stimmt
  - Stem-Offset und Gain stimmen
  - Setlist-Lücken und TC-Starts stimmen
  - Datei zurücklesen mit hound, MP3 mit symphonia: Länge ±1 Frame
- **Tempo-Tests:** synthetische Fixtures in `mae-tempo/tests`.
- **UI-Tests mit egui_kittest:** Stem hinzufügen, Tempo erkennen, Exportfenster, Export einer Test-Show in den Scratchpad. Screenshots (`MAESTRO_SHOTS`) sehe ich mir an.
- **Ende zu Ende:**
  - einen echten Song (Testdatei, die ich erzeuge: Drum-Loop mit Tempowechsel) erkennen, exportieren und die WAV in Show Master laden
  - Show Master sendet MTC, die Screens in Maestro zeigen den richtigen Takt
  - zum Schluss `bash install-mac.sh`
