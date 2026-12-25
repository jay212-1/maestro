# Maestro – Anleitung (Stand 1.3)

Maestro baut Click-Tracks: Click, Cues, Ansagen und gesprochenen Count-In, passend zur Aufnahme eines
Songs. Exportiert wird als WAV oder MP3, entweder für Show Master oder für ein Playback-Rig. In der Show
spielt Maestro selbst nichts. Show Master spielt die Dateien ab, und Maestros Conductor-Screens
(Monitor und NDI) folgen dem Timecode von Show Master.

Die Oberfläche ist englisch. Die Namen der Knöpfe stehen hier so, wie sie im Programm heißen. Jeder Knopf
hat links einen Block mit einem Symbol; Knöpfe nur mit Symbol nennen ihren Namen, wenn der Mauszeiger
darauf steht. Orange ist immer das Gewählte oder das Wichtigste. Grün, Gelb und Rot sind Zustände, immer mit
Form und Wort: Punkt = in Ordnung, Dreieck = Achtung, Quadrat = Fehler.

## 1. Show anlegen und einrichten

1. Lege mit **New show** eine Show an: Name und Ort eingeben. Die Show ist eine `.maestro`-Datei. Lege
   die Audiodateien am besten in einen Ordner neben der Show, dann bleibt der Ordner verschiebbar.
2. Die Einrichtung führt durch vier Schritte:
   - **Preview:** das Audio-Interface zum Vorhören im Editor (Ausgänge 1 und 2).
   - **Screen:** der Monitor für den Conductor-Screen und/oder NDI.
   - **Timecode:** MTC über das Netzwerk (RTP-MIDI) oder LTC an einem Audio-Eingang.
   - **Ready:** Zusammenfassung.

   Alles lässt sich später über die Knöpfe **Preview output**, **Screen** und **Timecode** ändern. Diese
   Einstellungen gehören zum Rechner, nicht zur Show.
3. Songs kommen mit **Add song** in die Show oder aus Blueprint (**File › Import from Blueprint…**).

## 2. Ein Song

### Audio importieren

Lege die Dateien eines Songs per Drag & Drop auf das Fenster oder wähle sie im Abschnitt **Audio** mit
**Add audio files** aus. Maestro liest WAV, AIFF, FLAC, MP3, M4A/AAC und CAF.

- **Role:** Jede Datei bekommt eine Rolle, z. B. Song, Click, Drums, Bass, Keys, Pads, BV, Guide.
  Maestro schlägt sie aus dem Dateinamen vor; eigene Rollen kannst du eintippen. Über die Rolle wählt der
  Export später die Stems für einen Kanal aus.
- **Gain**, **Starts at** (Versatz in Sekunden) und **Mute** gelten für Vorhören und Export.

### Die Zeitleiste

Der Abschnitt **Timeline** zeigt den Song von oben nach unten: das Tempo als Linie (eine Stufe ist ein
Wechsel, eine Schräge ein Übergang), die Takte, die Wellenform mit den Cues als Fähnchen, darunter Streamer
und Ansagen, ganz unten die Zeit.

- **Klick** setzt die Marke: Von dort beginnt das Vorhören. Ein Klick auf ein Fähnchen springt zu diesem Cue.
- **Zoom:** mit den Knöpfen rechts über der Zeitleiste oder mit Cmd/Ctrl + Mausrad (Trackpad: zwei Finger
  spreizen). Quer scrollen verschiebt den Ausschnitt, ebenso der orange Balken unter der Zeitleiste. **Show
  the whole song** zeigt wieder alles. Beim Vorhören läuft der Ausschnitt mit.

### Tempo erkennen

1. Unter **Tempo from** wählst du die Datei, in der das Tempo gesucht wird, oder **All** für alle
   zusammen. Ist der Song zu einem Click aufgenommen und die Click-Spur dabei, wähle sie aus und gib ihr
   die Rolle **Click**. Das ergibt ein exaktes Raster.
2. Klicke **Detect tempo**. Das dauert Sekunden; **Stop** bricht ab.
3. Maestro trägt ein:
   - die Tempo-Map mit Abschnitten und Rampen; jeder Abschnitt ist so lang, wie seine Schläge in der
     Aufnahme wirklich dauern, deshalb läuft das Raster nicht weg
   - Taktart (3/4 oder 4/4), Takt 1, Songlänge
   - alle Schläge für den Modus „Free“

   Eine Meldung unten rechts sagt, was gefunden wurde. Ist der Beat unklar, warnt sie.
   **Undo** (Cmd+Z) nimmt alles zurück, **Redo** (Cmd+Shift+Z) holt es wieder.

Die Erkennung ist ein Vorschlag. Prüfe sie immer mit Vorhören (Abschnitt 3).

- **Takt 1 woanders:** In die Zeitleiste klicken, wo Takt 1 ist, dann **Bar 1 here**. Oder **Bar 1 at**
  direkt eintragen, oder in der Zeitleiste ziehen: Das verschiebt das ganze Raster gegen das Audio.
- **Andere Taktart** (z. B. 6/8): Im Abschnitt **Tempo** einstellen. Maestro erkennt nur 3/4 und 4/4.
- **Click follows:**
  - **Grid (tempo map)** für Songs, die zum Click aufgenommen sind.
  - **Free (every beat)** für frei gespielte Songs: Der Click folgt jedem einzelnen Schlag. In Free
    ziehst du einen einzelnen Schlagstrich in der Zeitleiste, um nur diesen Schlag zu verschieben.

### Cues, Ansagen, Count-In

Wie bisher: Cues mit Text und Ansage (Deutsch, Englisch, Französisch), Streamer, Count-In in Takten,
optional gesprochen (**Spoken**). Die Ansage-Dateien verwaltest du unter **Announcements**.

## 3. Vorhören

- **Listen** über der Zeitleiste, oder die **Leertaste**. **Esc** oder **Stop** beendet.
- Vorhören beginnt dort, wo du zuletzt in die Zeitleiste geklickt hast.
- Click und Audio haben getrennte Regler. Eine Änderung ist zu hören, sobald du den Regler loslässt.
- Zu hören sind alle nicht stummen Stems mit Click und Cues auf den Ausgängen 1 und 2 des
  **Preview output**.
- Auch Änderungen, die noch nicht gespeichert sind, sind schon zu hören.

## 4. Export

Klicke **Export** in der oberen Leiste.

- **Channels:** Jeder Kanal hat einen Namen, einen Inhalt und einen Gain. Mögliche Inhalte:
  - **Click** (mit gesprochenem Count-In)
  - **Cues** (Ansagen und Cue-Sounds)
  - **Click + cues**
  - Stems einer Rolle, **All audio** (alle Stems) oder **All audio, no click** (alle außer der Rolle Click),
    jeweils L, R oder L+R (mono)
  - **Silence**

  **Start from a layout…** bietet Vorlagen: Stereo (Click links, Cues rechts), Mono, Song L/R + Click + Cues
  und ein Playback-Rig mit 8 Kanälen.
- **Files:**
  - **WAV** mit 44,1 oder 48 kHz, 16 oder 24 Bit und beliebig vielen Kanälen.
  - **MP3** nur mono oder stereo, 96–320 kbit/s. MP3 ist nicht sampelgenau: für Probenkopien gut, für
    Show Master nimm WAV.
  - **Each channel a file of its own (mono)** schreibt jeden Kanal als eigene Mono-Datei („Name - Kanal.wav“).
- **A file for each song:** Die Dateien heißen „Nr Titel.wav“. Jede Datei beginnt mit dem Count-In
  (oder mit dem Audio, wenn das früher anfängt).
- **The whole setlist in one file:**
  - Alle Songs in einer Datei, mit einer Lücke (**Between songs**) dazwischen. Jeder Song beginnt auf
    einem ganzen Timecode-Frame.
  - **Set the songs' timecode starts; file starts at:** Maestro trägt bei jedem Song ein, wo er in der
    Datei liegt, gerechnet ab dem Start-Timecode der Datei.
- **Songs:** Auswahl, welche Songs exportiert werden.
- **Folder:** Zielordner. Mit **Export files** geht es los, **Stop** bricht ab und lässt keine halben
  Dateien zurück.
- Neben den Dateien liegt eine **Export summary.txt** mit Dateien, Längen und Timecode-Starts. Werte
  über Vollaussteuerung werden gezählt und gemeldet, ebenso fehlende Ansagen und Stems. Eine WAV-Datei kann
  höchstens 4 GB groß sein; was größer würde, lehnt Maestro vorher ab (dann einzelne Songs oder
  **Each channel a file of its own**).

## 5. In Show Master

- Die WAV-Datei als Audio-Cue in Show Master laden. Bei mehreren Kanälen ordnest du sie dort den
  Ausgängen zu (Click und Cues auf den In-Ear-Mix, Stems auf die PA).
- Show Master sendet Timecode an Maestro: MTC über RTP-MIDI oder LTC.
- Der **Timecode start** eines Songs (Abschnitt **In the show**) muss dort liegen, wo Show Master die Datei
  startet. Beim Setlist-Export setzt Maestro das selbst. Bei Einzeldateien trägst du ein, auf welchem
  Timecode Show Master die Datei startet.

## 6. Show-Modus

**Show** speichert und sperrt die Show. Der Modus zeigt:

- Timecode-Zustand und -Zeit (unten)
- den Song, in dem der Timecode gerade steht, mit Takt, Schlag, Tempo und Cues
- den nächsten Song

Die Conductor-Screens (Monitor und NDI) zeigen dasselbe. **Previous** und **Next** (oder die Pfeiltasten)
wählen den Eintrag, den die Screens zeigen, solange kein Song läuft, z. B. einen Text.

Bleibt der Timecode aus, laufen die Screens noch die eingestellte Zeit weiter (**Screens go on by
themselves for**) und stoppen dann.

## 7. Grenzen

- Die Tempo-Erkennung ist mit erzeugten Testsignalen geprüft, noch nicht mit vielen echten Aufnahmen.
  Sehr freie oder rhythmisch unklare Stellen brauchen Handarbeit.
- MP3 hat eine Encoder-Verzögerung und ist deshalb nicht sampelgenau.
- Das Release enthält das Mac-DMG. Windows und Linux baut der Linux-PC und reicht sie nach; dort ist
  Maestro noch kaum getestet.
