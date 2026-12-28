# b2 – Handys messen

> **Überholt.** Der Click auf Handys und *Sync Check* sind mit 1.0.0 entfallen. Diese Seite bleibt nur als
> Geschichte stehen; im heutigen Maestro geht nichts davon.

Ziel: wissen, ob Bluetooth über die Webseite gut genug ist (Ziel: 95 % innerhalb ±20 ms, Kabel ±5 ms).

## Aufbau (UMC1820)

1. Click-Ausgang per Kabel in einen Eingang (z. B. Ausgang 1 in Eingang 1). Pegel leise beginnen.
2. Mikrofon in Eingang 2, direkt an die Kopfhörermuschel.
3. In Maestro unter *Audio outputs* das UMC1820 wählen.
4. Song anlegen: 80 BPM, 4/4, *Clicks per beat* 1, *Bars* 0 (läuft bis STOP).
5. *Phones* öffnen, QR-Code mit dem Handy scannen, Start tippen. GO drücken.
6. *Sync Check*: Click auf Eingang 1, Mikrofon auf Eingang 2, Start.

## Messen

Für jedes Handy einmal mit Kabel und einmal mit Bluetooth, je 10 Minuten. „Play earlier“ so einstellen, dass
*Headphone is late by* etwa 0 zeigt; danach neu starten und *Copy result* schicken.

| Handy | Kopfhörer | Play earlier | Versatz | 95 % | Drift | nicht gehört |
|---|---|---|---|---|---|---|
| | | | | | | |

Danach ausprobieren:

- Kopfhörer aus- und wieder einschalten: Stimmt der Versatz noch?
- 10 Minuten Pause ohne Song, dann GO: Kommt der erste Click?
- iPhone: Stummschalter an. Bildschirm sperren und entsperren.
- WLAN am Handy aus und wieder an, während der Song läuft.
