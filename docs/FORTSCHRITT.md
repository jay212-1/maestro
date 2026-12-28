# Fortschritt

| Meilenstein | Stand |
|---|---|
| a – Gerüst, Repos, Launcher | fertig (0.1.0, 2026-12-08) |
| b – Tempo-Map, Click-Engine, Audio-Out, Ansagen | fertig (0.2.0, 2026-12-08) |
| b2 – Bluetooth-Prototyp, Sync Check | gebaut (0.3.0, 2026-12-08), Messung mit echten Handys offen: `B2-TEST.md` |
| c – Timecode, Show Master | fertig (0.4.0, 2026-12-09), LTC nur mit künstlichem Signal geprüft |
| d – Conductor Screen | gebaut (0.7.0, 2026-12-09), mit echtem zweitem Monitor noch nicht geprüft |
| e – Handys | entfallen (1.0.0: kein Live-Click mehr) |
| f – NDI, Blueprint | fertig (0.8.0, 2026-12-09), NDI mit einem echten Mischer/Monitor-Empfänger noch nicht geprüft |
| g – Härtung, Release | 1.0.0 veröffentlicht (2026-12-13, Mac); 8-h-Dauertest offen |
| 1.0-1 – Stems, Modell v2 | fertig (0.12.0, 2026-12-13) |
| 1.0-2 – Export, Vorhören | fertig (0.13.0, 2026-12-13) |
| 1.0-3 – Tempo-Erkennung | fertig (0.14.0, 2026-12-13) |
| 1.0-4 – Live-Click raus | fertig (1.0.0, 2026-12-13) |
| 2.0 – ein Projekt pro Song, neue Tempo-Erkennung | fertig (2.0.0, 2026-12-28), nicht veröffentlicht |
| 2.1 – Conductor-Screen als Video | fertig (2.1.0, 2026-12-28), nicht veröffentlicht |

## a – geprüft auf macOS (Intel)

- Engine abgeschossen: Das Fenster startet sie neu.
- Fenster abgeschossen: Die Engine startet es neu, mit derselben Show im SHOW-Modus.
- Ein zweites Fenster schließt sich wieder.
- Beenden im EDIT-Modus beendet beide Prozesse.
- DMG gebaut, Signatur geprüft.

Offen:

- Cmd+Q im SHOW-Modus schließt das Fenster ohne Rückfrage; die Engine holt es nach etwa 3 s zurück.
- Linux und Windows sind nicht gebaut und nicht getestet (Cheter).

## b – geprüft auf macOS (Intel)

Gemessen über BlackHole 64ch (48 kHz, 125 BPM), mit `examples/listen`:

- 32 s: alle 67 Abstände exakt 23040 Samples.
- Engine mitten im Song abgeschossen und sofort neu gestartet: nach 4,3 s geht der Click auf dem alten
  Raster weiter, 51 Samples (1 ms) daneben. Die Lücke ist fast nur das Öffnen des Geräts (3–4 s auf diesem Mac).
- Automatisch getestet: keine Speicheranforderung im Audio-Thread, Einstieg mitten im Song, 5 ms Ausblenden bei STOP.

Offen:

- Gerät während der Wiedergabe abziehen: gebaut, mit echter Hardware noch nicht getestet.
- Click-Klang und Lautstärken hat noch niemand mit Kopfhörern beurteilt.
- Linux und Windows sind nicht gebaut und nicht getestet (Cheter), auch die Sprachausgabe dort nicht.

## b2 – geprüft auf macOS (Intel)

- 20 simulierte Handys bekommen Song, Start und Stop.
- Seite im Browser auf demselben Rechner: Uhr auf ±0,3 ms (eigene Schätzung der Seite, kein WLAN).
- Browser-Click gegen Engine-Click über BlackHole 2ch, 90 s: 118 Clicks, 95 % innerhalb ±0,8 ms, Grundversatz 69 ms.
- Sync Check findet Versatz, Streuung und Drift in künstlichen Aufnahmen.
- macOS-Audiodienst hing: Song lief in der Engine stumm weiter, die Seite blieb verbunden und meldete „Sound was stopped“.

Offen:

- **Noch kein echtes Handy gemessen.**
- Ein Ausreißer (134 ms) in der Browser-Messung, Ursache unklar. Über BlackHole 2ch läuft auch jeder andere Ton des Macs.
- Der macOS-Audiodienst (coreaudiod) hing beim Testen einige Minuten systemweit, auch ohne Maestro; Ursache unklar.
- Hängt der Audiodienst länger, bleibt bei jedem neuen Versuch (alle 22 s) ein wartender Thread zurück.
- Der 10-Minuten-Lauf aus b wurde abgebrochen und ist nachzuholen.

## c – geprüft auf macOS (Intel)

- Gegen einen echten Show Master 1.1.1 (headless, RTP-MIDI auf demselben Rechner): verbunden, bei
  00:59:58:00 gestartet, Maestro rastet ein und startet den Song bei 01:00:00:00. Über 11 s meist
  10–30 ms Abstand zu Show Masters angezeigtem Timecode (grob gemessen: Abfrage über HTTP, in Frames).
  `tc_stop` stoppt sofort.
- Automatisch: MTC per RTP-MIDI → Einrasten, Position im Song, 2 s Weiterlaufen, dann Stopp; Sprung in
  den zweiten Song mitten hinein; Full Frame stoppt; PANIC ignoriert Timecode bis RESUME.
- HTTP-Befehle: aus = 403, an = ausgeführt, Adressliste, unbekannte Befehle 404. OSC-Nachrichten werden gelesen.
- Oberfläche: Timecode-Start, Verhalten bei Verlust, Timecode-Fenster, PANIC/RESUME.

Offen:

- LTC ist nur durch Show Masters Decoder-Tests abgedeckt, nicht mit einem echten LTC-Signal am Eingang.
- Show Master über ein echtes Netzwerk (zwei Rechner, WLAN) nicht getestet, nur auf demselben Rechner.
- Startet Maestros Engine neu, verbindet sich Show Master erst nach einigen Sekunden wieder (im Test bis
  etwa 30 s, wenn die alte Verbindung kein BYE bekam). Abhilfe in Maestro: unter „Connect“ selbst verbinden.
- Clickgenauigkeit gegen Show Masters Audio nicht in Samples gemessen (nur Positionsanzeige).

## d – geprüft auf macOS (Intel)

- 0.6.0: schlichtes Design nach Jans Rückmeldung. Als Bilder geprüft, 16:9 und 4:3: Vorzähler, Streamer im Vorlauf,
  Punch, nur Cue, nur Takt, ein langer Text.
- 0.7.0: Plätze und Größen, Cue-Nummer, Streamer pro Cue. Als Bilder geprüft: Standard-Anordnung, verschobene Teile,
  breiter Streamer, gelber Streamer, „Midnight Train · Cue 12“.
- GO auf einem Text-Eintrag spielt nichts und wählt den nächsten Eintrag (Test gegen die echte Engine).
- Uhr des Fensters gegen die echte Engine (TCP): Statusmeldungen kommen bis zu 12 ms verspätet an (Median 6 ms);
  der Songstart, den das Fenster daraus nimmt, schwankt um höchstens 1,5 ms. Ein Bild sind 16,7 ms.
- Automatisch: Vorzähler, Streamer, Punch, Schalter, Text-Eintrag anlegen und im SHOW-Modus anzeigen, Monitorwahl.

Offen:

- **Mit einem echten zweiten Monitor noch nicht geprüft**: ob das Fenster dort sauber erscheint und die volle Bildrate
  schafft. Die Statusleiste zeigt die Bildrate und das längste Bild, sobald ein Song läuft.
- „Höchstens 1 Bild Versatz“ ist für die Uhr belegt, nicht fürs Licht aus dem Monitor. Prüfen: Handy-Zeitlupe auf
  Lautsprecher und Monitor, dann „The monitor shows the picture late by“ einstellen.
- Ändert man einen Song in EDIT, während er läuft, zeigt der Screen schon die Änderung, der Click erst beim nächsten Start.

## f – geprüft auf macOS (Intel)

- Blueprint 1.0.1 exportiert Songbibliothek und Setlisten (Commit 9aa429b, kein Release).
- Import (Test im Fenster): Setlist wählen, neue Songs mit BPM/Länge/Notizen, Ansage als Text-Eintrag, vorhandene
  Songs behalten Tempo-Map und Cues, Rückfrage „Keep them at the end“ / „Remove them“, Undo, fremde Datei abgelehnt.
- NDI mit der echten Laufzeit (`/usr/local/lib/libndi.dylib`) und einem NDI-Empfänger im Test, Release-Build: alle 13
  Größen und 1000×562 kommen an, mit Text in der Mitte. 1920×1080 bei 25/30/50/60 fps: gesendet und empfangen
  25,0/30,0/50,0/60,0 fps. Längstes Bild beim Umschalten bis ~25 ms, sonst unter 10 ms.
  (`cargo test --release -p maestro --test ndi -- --ignored`)
- Absturz (Test gegen die echte Engine, echter `maestro --ndi`, zweimal `kill -9` während ein Song läuft): der Click
  weicht höchstens 11 ms von der Wanduhr ab (so viel schwanken die Statusmeldungen auch sonst), NDI ist nach ~1 s
  wieder da. NDI aus: der Prozess endet.
- Gefunden und behoben: großer Text trennte Wörter („Welcom/e“) und machte jedes Bild sekundenlang langsam – betraf
  auch den HDMI-Screen.
- Empfängerzahl der NDI-Laufzeit nachgemessen (fester Sender, Empfänger kommt und geht): nach ~0,1 s richtig, nie 0
  während Bilder ankommen. `clock_video` bremst richtig auf die Bildrate. Lanterns Stage-NDI, das nur bei Empfängern
  zeichnet, ist damit in Ordnung. (`cargo test --release -p maestro --test ndi -- --ignored receivers --nocapture`)

Offen:

- Nicht mit einem echten Videomischer oder NDI Studio Monitor geprüft, nur mit dem eigenen Testempfänger.
- Linux und Windows nicht geprüft (NDI-Pfade wie in Lantern).
- NDI-Lizenz geprüft (0.8.1): Markenhinweis, Link auf ndi.video, Info-Box, NOTICE in allen Downloads. Vor dem
  Release bei NDI klären: genügt MIT/Apache plus NOTICE, und dürfen die aus den NDI-Headern nachgebauten Strukturen
  im öffentlichen Repo stehen?

## Startbildschirm und Einrichtung (0.8.3) – UI-Tests mit Bildern

- Startbildschirm wie Lantern/Pulse: New show, Open show, From Blueprint, zuletzt geöffnete Shows (eine fehlende
  meldet „Not there any more“), Banner in Maestros Orange. Geprüft in 1280×800 und 1024×640.
- New show: Formular mit Name und Ort; die Datei wird angelegt und gemerkt. From Blueprint: Name aus der Setlist,
  Songs übernommen.
- Einrichtung Audio → Screen → Timecode → Ready, Back/Next behalten die Wahl, „Skip setup“; Leertaste startet
  währenddessen keinen Song; danach EDIT ohne offene Fenster. Nach Close show wieder der Startbildschirm.

Offen:

- Nur im Test-Fenster geprüft, nicht im echten Programm mit Engine (Geräteliste, Monitore, MTC-Partner).

## 1.0 – Click-Tracks statt Live-Click, geprüft auf macOS (Intel)

- Tempo-Erkennung an erzeugten Signalen: Click mit Wechsel 120→96 (zwei Abschnitte, ±0,2 BPM, Schläge ±5 ms),
  Drum-Loop in Rauschen mit Auftakt (128 BPM, Takt 1 auf der ersten Kick), freie Band ±3 % pro Schlag (93 % der
  Schläge auf ±10 ms), Walzer (3/4), Rampe 100→140. 5 Minuten Audio in 0,5 s (Release).
- Export: Click-Transienten sampelgenau, Kanalbelegung, Stem-Versatz und -Gain, Setlist auf ganzen Frames mit
  Timecode-Starts, WAV zurückgelesen, MP3 dekodiert. Vorhören über die echte Engine.
- Gegen einen echten Show Master (headless, eigenes HOME, RTP-MIDI auf demselben Rechner): eingerastet, 20 Proben
  über 11 s höchstens 50 ms Unterschied (Show Masters Zustand nur in Frames ablesbar), `tc_stop` stoppt.
  Song gegen MTC exakt: +0,58 ms.
- Dauertest (64 min, Release-Build, MTC in Schleife durch drei Songs mit Sprüngen zurück, während DMG-Build und
  Testsuite liefen): 68 829 Statusmeldungen, nie im falschen Song, der geschätzte Songstart bewegte sich höchstens
  5,6 ms (Ziel: unter einem halben Bild), Speicher nach 10 min 4120 kB, danach höchstens 4144 kB. Einzelne
  Statusmeldungen kamen bis 173 ms verspätet; das Fenster rechnet die Zeit selbst weiter und sieht das nicht.
- NDI-Absturz zweimal während ein Song läuft: Songzeit höchstens 14,6 ms neben der Wanduhr, NDI wieder da.

Offen:

- **8-Stunden-Dauertest** (`SOAK_MINUTES=480 cargo test --release -p mae-engine --test processes soak -- --ignored --nocapture`).
- Tempo-Erkennung mit echten Aufnahmen; exportierte WAV von Hand in Show Master abgespielt, mit Screens daneben.
- Windows- und Linux-Pakete von 1.0.0 baut der Linux-PC (`./release.sh` dort).
- NDI-Lizenzfrage von f weiterhin offen.


## 1.3.0 – Komplettprüfung und neue Oberfläche

- Alle Funktionen geprüft (Code gelesen und mit Tests ausgeführt), bestätigte Fehler mit Regressionstest behoben:
  `mae-audio/tests/exports.rs`, `mae-core/tests/files.rs`, `mae-engine/tests/following.rs`, `maestro/tests/fixes.rs`.
- Neue Oberfläche mit Symbolknöpfen und Orange als Akzent; Zeitleiste neu, mit Zoom.

Offen:

- Nur in Tests geprüft (UI-Tests, Engine und Netz über Loopback), nicht am echten Audio-Interface, an echtem LTC oder
  mit echten Aufnahmen. Die offenen Punkte von 1.0 gelten weiter.

## 2.0.0 – ein Projekt pro Song

Der Code wurde am 2026-12-27 geschrieben, ohne ihn zu kompilieren, und am 2026-12-28 kompiliert und geprüft.

Stand der Tests am 2026-12-28: alle Tests des Arbeitsbereichs laufen auf Linux durch (auch die des Fensters), clippy
ohne Warnung auf Linux und Mac. Tempo-Erkennung an 36 künstlichen Songs mit freiem Tempo: 96 % der Schläge getroffen, die
alte 78 %; an elf echten Aufnahmen nur nach Plausibilität geprüft (kein Vergleich mit gesetzten Schlägen). Schwach: leise Streicher ohne klare Einsätze
und ein starkes Ritardando mit sofortigem A tempo. Vorhören an einem echten Ausgang des Macs geprüft (Start, Sprung, Stopp).
Offen: Mitklopfen von Hand, Windows.

Geschrieben:

- Startfenster mit sortierbarer Songliste, neuer Song per Formular oder durch Ablegen einer Aufnahme.
- Alte Shows mit mehreren Songs werden in eine Datei pro Song geteilt, das Original bleibt.
- Neue Tempo-Erkennung für freies Tempo, mit Mittippen als Hilfe.
- Vorhören im Programm selbst statt über einen Engine-Prozess.
- Export pro Song, auch mehrere aus der Liste nacheinander.
- Entfernt: Conductor-Screens, NDI, Show-Modus, Timecode-Eingang, Engine-Prozess, Einrichtung in vier Schritten.

Offen:

- Oberfläche ansehen (`MAESTRO_SHOTS`), auch im kleinsten Fenster.
- Echte alte Shows teilen (an Kopien) und prüfen, ob Audio, Ansagen und Tempo stimmen.
- Tempo-Erkennung mit echten Aufnahmen: zum Click gespielt, frei gespielt, leise Anfänge, mit und ohne Mittippen.
- Vorhören am echten Interface, auch Abziehen und Wiederanstecken.
- Exportierte WAV- und MP3-Dateien in Show Master und einem Playback-Rig abspielen.
- Windows und Linux bauen und ansehen.
- Die offenen Punkte früherer Versionen zu Screens, NDI, LTC/MTC und Engine (samt 8-Stunden-Dauertest) sind mit diesen
  Teilen entfallen.

## 2.1.0 – Conductor-Screen als Video

- Test mit echtem FFmpeg (`crates/maestro/tests/video.rs`): Bildzahl genau wie die Länge des Songs, der Schlag wechselt im
  richtigen Bild, Streamer an der richtigen Stelle, Ton in allen vier Arten; nach einem Abbruch bleibt nichts liegen.
- Geschwindigkeit auf einem PC mit 12 Kernen, Song von 122 s: 1920 × 1080 mit 50 Bildern 37 s, 3840 × 2160 mit 60 Bildern 190 s.
- Offen: Windows (H.264 über OpenH264, wie unter Linux geprüft).
