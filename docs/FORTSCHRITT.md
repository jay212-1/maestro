# Fortschritt

| Meilenstein | Stand |
|---|---|
| a – Gerüst, Repos, Launcher | fertig (0.1.0, 2026-12-08) |
| b – Tempo-Map, Click-Engine, Audio-Out, Ansagen | fertig (0.2.0, 2026-12-08) |
| b2 – Bluetooth-Prototyp, Sync Check | gebaut (0.3.0, 2026-12-08), Messung mit echten Handys offen: `B2-TEST.md` |
| c – Timecode, Show Master | fertig (0.4.0, 2026-12-09), LTC nur mit künstlichem Signal geprüft |
| d – Conductor Screen | offen |
| e – Handys | offen |
| f – NDI, Blueprint | offen |
| g – Härtung, Release | offen |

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
