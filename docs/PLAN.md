# Maestro – Spezifikation, Architektur und Meilensteine

Stand: 2026-12-08. **Von Jan freigegeben.** Stand der Umsetzung: `FORTSCHRITT.md`.

## 1. Was Maestro macht

Click, Ansagen und Cues für Musiker, dazu ein Conductor Screen. Der Click kommt über ein
Audio-Interface und über Handys im Show-WLAN. Maestro läuft auf macOS, Windows und Linux. Jan testet
macOS, Cheter testet Linux und Windows auf dem Arch-PC.

Wenn sich Ziele widersprechen, gilt: erst der Click, dann Audio-Out, dann Handys, dann Bild.

### Nicht in Version 1

- Native Apps für iOS (kostenpflichtiges Entwicklerkonto) und Android (erst, wenn der Prototyp es verlangt)
- Audio-Zuspieler (macht Show Master)
- Sprachsynthese während der Show

## 2. Spezifikation

### 2.1 Songs und Click

- Eine Show ist eine `.maestro`-Datei: JSON mit `schema_version`, atomares Speichern, Backups, Autosave.
- Ein Song hat eine Tempo-Map: BPM, Taktarten, Tempowechsel (sprunghaft oder linear) und Vorzähler.
- Cues sitzen auf Takt und Beat: Text, Farbe, Ansage, Vorlauf für den Conductor Screen.
- Click-Klänge für Akzent, Beat und Unterteilung, jeweils mit eigener Lautstärke.
- Ansagen sind WAV-Dateien: eigene Aufnahmen oder beim Bearbeiten offline erzeugtes TTS (Deutsch,
  Englisch und Französisch). Vor der Show liegen alle Ansagen im Speicher.
- Nach GO vergehen 500 ms bis zum ersten Schlag, pro Song abschaltbar.

### 2.2 Anbindung an Show Master

Der Weg ist gleich, ob Show Master auf demselben Rechner läuft oder im LAN:

1. **Mit Timecode (empfohlen):** Jeder Song hat eine Startzeit im Timecode. Er bestimmt Song und
   Position, ein eigener Startbefehl ist nicht nötig. Ein verlorenes Paket kann also keinen Start kosten.
   - Standard: MTC über RTP-MIDI
   - Alternative: LTC über einen Audio-Eingang, wenn ein Kabel möglich ist
2. **Ohne Timecode:** HTTP-Cue aus Show Master (TCP). Befehle nennen immer den Song, z. B.
   `/api/v1/start?song=12`; doppelt empfangen schadet nicht. OSC gibt es zusätzlich für andere Programme.

Der Backup-Rechner von Show Master sendet im Standby weder MIDI, OSC, HTTP noch Timecode. Doppelte
Trigger gibt es dadurch nicht.

| Ereignis | Verhalten |
|---|---|
| Signal fehlt kurz | Click läuft weiter (Freewheel, 2 s) |
| Signal bleibt weg | pro Song: stoppen (Standard) oder frei weiterlaufen |
| Sprung | neu einrasten; Handys mit Bluetooth setzen dabei kurz aus |
| Stop / Locate | Click stoppt sofort, Position folgt |
| Rückwärts | Click stumm, Position folgt |
| Panic | alles still, Timecode wird ignoriert, bis der Operator fortsetzt |

### 2.3 Handys

Kostenlos heißt auf dem iPhone: eine Webseite. Gratis installierte iOS-Apps laufen nach 7 Tagen ab und
gehen auf höchstens 3 Testgeräten. Android bekommt dieselbe Seite.

- **Verbinden:** QR-Code scannen, Seite öffnen, einmal tippen, hören.
- **Der Bildschirm muss anbleiben.** iOS hält Web-Audio im Hintergrund oder gesperrt an. Die Seite wird
  dafür fast schwarz und ignoriert Berührungen, bis man gedrückt hält. Über HTTP gibt es die
  Wake-Lock-Funktion der Browser nicht; deshalb „Automatische Sperre: Nie“. Die Seite erklärt das.
- **Anrufe** unterbrechen den Ton. Die Seite rät zum Flugmodus mit eingeschaltetem WLAN und Bluetooth.
- **Latenz:** Der Click wird um die Verzögerung des Kopfhörers vorgezogen. Kalibriert wird nach Gehör
  gegen einen Lautsprecher-Click, danach Feinkorrektur in 5-ms-Schritten. Profile pro Kopfhörer.
- **Gegen Schwankungen:** Die Audioverbindung bleibt auch zwischen den Songs offen.
- **Pro Handy:** Lautstärke, Klang, Ansagen an/aus.
- **WLAN weg:** Der Song läuft lokal zu Ende, die Seite warnt und verbindet sich neu. Ein Stop kommt in
  dieser Zeit nicht an.
- **Server:** Liste aller Handys mit Status, Offset und Sync-Qualität. Ausgelegt auf 20 Handys.

### 2.4 Conductor Screen und NDI

- Bausteine: Text, Takt und Beat, durchlaufende Balken, Countdown. Layouts pro Show oder Song.
- HDMI läuft in der nativen Auflösung des Monitors.
- NDI-Auflösungen: 640×480, 800×600, 1024×768, 1280×720, 1280×800, 1280×1024, 1366×768, 1440×900,
  1600×900, 1600×1200, 1680×1050, 1920×1080, 1920×1200 und frei einstellbar.
- NDI-Bildraten: 25, 30, 50, 60. Layouts passen sich an 4:3, 5:4, 16:10 und 16:9 an.
- Jeder Ausgang hat einen eigenen Latenzausgleich.
- NDI nutzt die installierte Laufzeit wie Lantern, mit Lizenzhinweis im README.

### 2.5 Bedienung

- Modi **EDIT** und **SHOW**. SHOW sperrt jede Bearbeitung; Beenden fragt nach.
- Große Tasten: GO, Stop, Next, Previous, Panic. Alles auch per Tastatur.
- Statusleiste: Timecode, Audio, Handys, NDI, aktueller und nächster Cue.
- Oberfläche englisch, Theme wie Blueprint, Kachelfarbe `#f97316`.

### 2.6 Blueprint

Die Austauschdatei bekommt `songs` und `setlists`. Nach den Regeln des Formats bleibt es Version 1. Maestro
übernimmt Titel, BPM, Dauer, Notizen und Reihenfolge. Ein erneuter Import ändert keine Tempo-Maps.

## 3. Zielwerte

| Messung | Ziel |
|---|---|
| Click am Audio-Out gegen die interne Uhr | 0 Samples |
| Click gegen LTC | höchstens 2 ms |
| Click gegen MTC | höchstens 1 Frame |
| Uhren-Sync Handy gegen Server (95 %) | höchstens 5 ms |
| Handy mit Kabel, hörbar (95 %) | ±5 ms |
| Handy mit Bluetooth, hörbar (95 %) | ±20 ms |
| Conductor Screen gegen Click | höchstens 1 Bild |
| Dauertest | 8 Stunden ohne Aussetzer, Speicher stabil |

Das sind Ziele, keine Messwerte. Das eingebaute Werkzeug **Sync Check** nimmt den Click vom Audio-Out und ein
Mikrofon am Kopfhörer über dasselbe Interface auf und zeigt Versatz, Streuung und Drift.

## 4. Architektur

### 4.1 Prozesse

| Prozess | Aufgabe | Wenn er abstürzt |
|---|---|---|
| `maestro-engine` | Audio, Timecode, Trigger, Webserver | wird neu gestartet, setzt an der richtigen Stelle fort; Handys spielen weiter |
| `maestro` | Fenster und Conductor Screen | Click läuft weiter, Fenster kommt wieder |
| `maestro-ndi` | rendert und sendet NDI | Click und HDMI laufen weiter |

Engine und Fenster überwachen sich gegenseitig, die Engine überwacht NDI. Sie reden über TCP auf 127.0.0.1
mit einem Schlüssel pro Start. Die Engine wartet nie auf die anderen.

Zum Fortsetzen schreibt die Engine bei jedem Start, Stop und Sprung einen kleinen Zustand (Song und
Startzeitpunkt) auf die Platte, außerhalb des Audio-Threads.

### 4.2 Crates

| Crate | Inhalt |
|---|---|
| `mae-core` | rein, ohne I/O: Modell, Tempo-Map, Cues, Datei, Chase-Logik, Blueprint-Import |
| `mae-audio` | Click- und Ansagen-Mixer, nach dem Vorbild von `sm-audio` |
| `mae-net` | Webserver, Uhren-Sync, Handy-Seite, HTTP- und OSC-Trigger |
| `mae-view` | zeichnet den Conductor Screen (für HDMI und NDI) |
| `mae-engine`, `maestro` | Engine und Fenster; ein Programm, das je nach Aufruf Engine, Fenster oder NDI ist |
| `sm-timecode`, `sm-rtpmidi`, `sm-mdns` | Kopien aus Show Master, wie in Lantern |

Ports: Web und Trigger TCP 7480, OSC UDP 7481.

### 4.3 Zeit

- Die einzige Uhr ist der Sample-Zähler des Audio-Ausgangs. Fällt das Gerät aus, übernimmt ein stummer
  Ausgang den Takt, damit Handys und Bild weiterlaufen.
- Audio-Callback: keine Allokation, keine Locks, kein I/O. Ein Test mit zählendem Allokator belegt das.
- Der Server rechnet die Tempo-Map in eine Liste fertiger Schläge um. Die Handys bekommen die Liste vor dem
  Start und brauchen keine eigene Tempo-Rechnung.
- Uhren-Sync: Zeitstempel hin und zurück über WebSocket. Nur Messungen mit kurzer Laufzeit zählen, eine
  Ausgleichsgerade gleicht die Drift aus.
- Die Handys planen Klicks 10 s im Voraus, nach Abzug der Kopfhörer-Latenz. Stop löscht geplante Klicks.

## 5. Meilensteine

| | Inhalt | Fertig, wenn |
|---|---|---|
| **a** | Gerüst, beide GitHub-Repos, Skripte, Icon, Launcher | Maestro startet aus dem Launcher-Checkout; Tests und Clippy grün |
| **b** | Tempo-Map, Click-Engine, Audio-Out, Ansagen | Click samplegenau, 0 Allokationen im Callback |
| **b2** | **Bluetooth-Prototyp** und Sync Check | gemessen mit echten iPhones und Android-Handys; Jan entscheidet, wie es weitergeht |
| **c** | Timecode und Show-Master-Trigger | Verhalten aus 2.2 getestet, gegen echtes Show Master |
| **d** | Conductor Screen (HDMI) | Layouts, höchstens 1 Bild Versatz |
| **e** | Handys fertig: Liste, Profile, Reconnect | 20 simulierte Handys, WLAN-Ausfall getestet |
| **f** | NDI, Blueprint-Import | alle Auflösungen; Absturz von NDI stört den Click nicht |
| **g** | Härtung, 8-Stunden-Test, Anleitung, Release | Zielwerte gemessen; Release nur nach Freigabe |

Die Kachel wird erst mit dem ersten Release für alle sichtbar, sonst zeigt der Launcher ein Programm ohne Download.

## 6. Risiken

| Risiko | Umgang |
|---|---|
| Bluetooth-Latenz schwankt während der Show | b2 misst es früh; timingkritische Plätze per Kabel |
| iPhone sperrt sich, Ton ist weg | Anleitung auf der Seite, Warnung am Server; b2 prüft auch Stummschalter und Bildschirmsperre |
| Webseite genügt nicht | Entscheidung nach b2: Android-App (kostenlos, bis 20 Geräte) oder Apple-Konto (99 $/Jahr) |
| Windows und Linux ungetestet auf Jans Mac | Cheter testet ab Meilenstein b |
