# Entscheidungen

- 2026-12-08: Auslöser ist Show Master aus der Suite, auf demselben Rechner oder im LAN. Timecode wählt Song und Position; ohne Timecode HTTP-Cues.
- 2026-12-08: Keine kostenpflichtigen Entwicklerkonten. Handys nutzen deshalb eine Webseite mit eingeschaltetem Bildschirm.
- 2026-12-08: Feste Kopfhörer-Latenz wird durch Vorziehen des Clicks ausgeglichen. Der Prototyp misst die Schwankung.
- 2026-12-08: Timecode-Regeln und Frameraten wie Show Master; Freewheel 2 s, danach pro Song stoppen (Standard) oder weiterlaufen.
- 2026-12-08: 500 ms Vorlauf nach GO, pro Song abschaltbar.
- 2026-12-08: Ansagen sind fertige Audiodateien, in der Show wird nichts erzeugt.
- 2026-12-08: Drei Prozesse (Engine, Fenster, NDI) statt einem wie in der Suite, damit ein Absturz den Click nicht mitreißt.
- 2026-12-08: NDI mit vielen Auflösungen für alte Monitore; Laufzeit installiert wie bei Lantern.
- 2026-12-08: Blueprint-Import über eine erweiterte Austauschdatei.
- 2026-12-08: Repos `jay212-1/maestro` und `jay212-1/maestro-releases`, öffentlich.
- 2026-12-08: macOS testet Jan, Linux und Windows testet Cheter.
- 2026-12-08: Ein Programm `maestro`, das sich mit `--engine` (später auch für NDI) selbst als eigenen Prozess startet, statt drei Programmdateien. Launcher und Installer der Suite gehen von einem Programm pro App aus.
- 2026-12-08: MSRV 1.89 (Suite: 1.85) wegen `File::try_lock`: Die Sperre sorgt für genau eine Engine und verschwindet auch nach einem Absturz.
- 2026-12-08: Ein verschwundenes Fenster startet die Engine höchstens 3-mal pro Minute neu. Eine stumme Engine wird nur gemeldet, nicht beendet: Ihr Click läuft womöglich noch.
