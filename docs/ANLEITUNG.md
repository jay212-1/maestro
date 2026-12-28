# Maestro – Anleitung (Stand 2.0)

Maestro baut Click-Tracks: Click, Cues, Ansagen und gesprochenen Count-In, passend zur Aufnahme eines
Songs. Exportiert wird als WAV oder MP3, für Show Master oder für ein Playback-Rig. In der Show spielt
Maestro selbst nichts.

Ein Projekt ist **ein Song**: eine `.maestro`-Datei. Alle Songs stehen in der Liste auf dem Startfenster.

Die Oberfläche ist englisch. Die Namen der Knöpfe stehen hier so, wie sie im Programm heißen. Knöpfe nur mit
Symbol nennen ihren Namen, wenn der Mauszeiger darauf steht.

**Der kürzeste Weg:** Aufnahme auf das Startfenster ziehen, das gefundene Tempo mit der **Leertaste**
anhören, Cues eintragen, **Export**.

## 1. Die Songliste

Die Liste zeigt pro Song **Title**, **Tempo** mit Taktart, **Length**, **Audio** (Zahl der Dateien) und
**Changed**. Unter dem Titel steht die erste Zeile der Notizen. Ein „~“ vor dem Tempo heißt: Der Click folgt
jedem Schlag der Aufnahme. Ein Strich bei der Länge heißt: Der Song endet mit seinem Audio oder läuft, bis er
gestoppt wird.

- **Öffnen:** Doppelklick oder Enter. Die Pfeiltasten wählen einen Song.
- **Sortieren:** Klick auf den Spaltenkopf, noch ein Klick dreht die Richtung um.
- **Eigene Reihenfolge:** **Own order** anklicken, dann die Songs mit der Maus ziehen oder mit Alt+Pfeil hoch
  und Alt+Pfeil runter verschieben. Das geht nur, solange das Suchfeld leer ist.
- **Suchen:** Cmd/Ctrl+F. Gesucht wird in Titel und Notizen, Esc leert das Feld.
- **Mehrere exportieren:** Songs anhaken (auch mit der Leertaste), dann **Export … songs**.
- **Menü eines Songs:** **Open**, **Duplicate**, **Export**, **Show in folder**, **Remove from list**.
  **Remove from list** nimmt den Song nur aus der Liste. Die Datei bleibt.

Neue Songs landen im Ordner `Dokumente/Maestro`. Mit **Songs folder…** wählst du einen anderen. Songdateien,
die in diesem Ordner oder in einem Unterordner direkt darin liegen, erscheinen von selbst in der Liste. Eine
Datei von anderswo holst du mit **Open file…** dazu.

Fehlt eine Datei oder lässt sie sich nicht lesen, steht der Grund unter dem Namen. **Remove** nimmt sie aus
der Liste.

Reihenfolge und Sortierung gehören zum Rechner, nicht zu den Songs.

## 2. Ein neuer Song

**Mit einer Aufnahme:** Zieh die Datei auf das Startfenster. Maestro legt einen Song mit ihrem Namen an, öffnet
ihn und sucht gleich das Tempo. Ziehst du mehrere Dateien auf einmal hinein, wird jede ein eigener Song in der
Liste. Dabei wird noch kein Tempo gesucht, das machst du im Song. Gehören mehrere Dateien zu *einem* Song, öffne
erst den Song und zieh sie dann hinein.

**Mit dem Formular:** **New song** (Cmd/Ctrl+N), Titel eingeben und wählen:

- **I know the tempo:** BPM und Taktart eintragen.
- **Find it in a recording:** Aufnahme mit **Choose recording…** wählen oder auf das Fenster ziehen. Sie kann
  auch später dazukommen.

**Create song** oder Enter legt den Song an. Click-Klang und Export-Einstellungen übernimmt er vom zuletzt
geschlossenen Song.

**Aus Blueprint:** **From Blueprint** öffnet eine Austauschdatei. Wähle die Setlist, und jeder Song darin wird
eine eigene Datei. Titel, die es im Songordner schon gibt, werden übersprungen.

**Speichern:** Maestro speichert Änderungen von selbst, kurz nachdem du sie gemacht hast. Unten steht **Saved** oder
**Not saved yet**. **Undo** ist Cmd/Ctrl+Z, **Redo** Cmd/Ctrl+Shift+Z. **Songs** oben links führt zurück zur Liste.

## 3. Aufnahmen

Zieh die Audiodateien in den offenen Song oder nimm **Add audio files** im Abschnitt **Audio**. Maestro liest
WAV, AIFF, FLAC, MP3, M4A/AAC und CAF. Die Dateien werden nicht kopiert: Lass sie liegen, am besten in einem
Ordner neben dem Song.

- **Role:** wofür die Datei steht, z. B. Song, Click, Drums, Bass, Keys, Pads, BV, FX, Guide. Maestro schlägt
  die Rolle aus dem Dateinamen vor; eigene kannst du eintippen. Über die Rolle wählt der Export, was auf
  welchen Kanal kommt.
- **Gain**, **Starts at** (Versatz in Sekunden) und **Mute** gelten für Vorhören und Export.
- **Tempo from:** die Datei, in der das Tempo gesucht wird, oder **All** für alle zusammen.

### Die Zeitleiste

**Timeline** zeigt Tempo, Takte, Wellenform und Cues über die Zeit.

- **Klick** setzt die Marke, von dort beginnt das Vorhören. Klick auf einen Cue springt zu seiner Zeile.
- **Ziehen** verschiebt den Click gegen das Audio. Folgt der Click jedem Schlag, verschiebt Ziehen an einem
  Schlagstrich nur diesen Schlag.
- **Zoom:** die Knöpfe über der Zeitleiste oder Cmd/Ctrl + Mausrad. **Show the whole song** zeigt wieder alles.

## 4. Tempo

### Erkennen

Klicke im Abschnitt **Tempo** auf **Detect tempo**. **Stop detecting** bricht ab. Maestro trägt Tempo und
Tempowechsel, Taktart, Takt 1, Songlänge und alle Schläge ein. **Undo** nimmt alles zurück.

Gibt es eine Click-Spur zur Aufnahme, gib ihr die Rolle **Click** und wähle sie bei **Tempo from**: Dann sind
ihre Klicks die Schläge.

In der Zeile unter der Überschrift steht das Ergebnis:

- **the tempo is steady** oder **the tempo floats** (freies Tempo)
- **the beat is clear**, **fairly clear** oder **unclear**. Bei „unclear“ besonders genau hinhören.

Die Erkennung ist ein Vorschlag. Hör sie dir immer an, am Anfang, in der Mitte und am Ende.

### Festes oder freies Tempo

**Click follows** stellt Maestro nach der Erkennung passend ein. Du kannst es ändern:

- **Steady grid:** für Songs, die zum Click gespielt sind.
- **Every beat:** für frei gespielte Songs. Der Click geht mit jedem Schlag der Band mit.

### Mittippen

Stimmt die Erkennung an einer Stelle nicht, zeig ihr den Schlag:

1. **Tap along** öffnen.
2. In der Zeitleiste kurz vor die Stelle klicken, dann **Listen and tap**.
3. Auf jeden Schlag **T** drücken (oder den Knopf **Tap (T)**), mindestens zwei Takte lang.
4. **Stop listening**, dann noch einmal **Detect tempo**. Die Erkennung folgt jetzt deinen Schlägen.

Tippst du über eine Stelle noch einmal, ersetzt das die alten Schläge dort. **Clear taps** löscht alle. Die
getippten Schläge gelten nur, solange der Song offen ist.

### Nachbessern

- **Click doppelt so schnell wie der Song:** **Half tempo**. **Halb so schnell:** **Double tempo**. Cues bleiben an
  ihrer Stelle in der Musik.
- **Takt 1 falsch:** In die Zeitleiste klicken, wo Takt 1 ist, dann **Bar 1 here**. Bei **Steady grid** kannst du
  die Sekunde auch bei **Bar 1 at** eintragen.
- **Andere Taktart:** Maestro erkennt nur 3/4 und 4/4. Andere stellst du unter **Tempo changes** ein.
- **Tempowechsel von Hand:** **Tempo changes › Add tempo change**, mit Takt, BPM und Taktart. **Glide to the
  next** macht einen gleitenden Übergang. **Tap** ermittelt die BPM aus deinem Tippen. Die BPM zählen Viertel. Bei
  **Every beat** gelten hier nur Takte und Taktarten, die BPM nicht.

## 5. Cues, Ansagen, Count-In

Oben im Song stehen **Title**, **Length** in Takten (0: Der Song endet mit seinem Audio), **Count-in** in Takten,
**Clicks per beat** und **Notes**. Mit **Spoken** zählt eine Computerstimme den Count-In statt des Clicks.

Unter **Cues and announcements** legt **Add cue** einen Cue an: Takt, Schlag, Nummer, Text und Farbe. **Streamer**
ist die Linie, die im Conductor-Video bis zum Cue über das Bild läuft: an oder aus, wie viele Schläge vorher, Farbe.
Für die Ansage dazu:

- **Speak** lässt den Computer den Text sprechen. Die Stimme (Deutsch, Englisch, Französisch) wählst du bei
  **Voice**.
- **WAV…** nimmt eine eigene Aufnahme.
- **beats before** sagt, wie viele Schläge vor dem Cue die Ansage kommt.

**Announcements** in der oberen Leiste zeigt alle Ansage-Dateien im Ordner des Songs: anhören, neu sprechen
(**Speak again**), löschen, und die gesprochenen Zahlen des Count-Ins neu erzeugen (**Speak the numbers again**).

Unter **Click sound** wählst du den Klang und die Pegel für ersten Schlag, übrige Schläge und Unterteilungen.

## 6. Vorhören

- **Listen** unten oder die **Leertaste** spielt ab der Marke, noch einmal stoppt. Auch **Esc** stoppt.
- Pfeil links und rechts springen taktweise, **Pos1** an den Anfang.
- **Click** und **Audio** unten rechts sind nur fürs Vorhören. Der Export hat eigene Pegel. Eine Änderung hörst
  du, sobald du den Regler loslässt.
- **Preview output** in der oberen Leiste wählt das Audiogerät. Zu hören ist alles auf den Ausgängen 1 und 2.
  Die Einstellung gehört zum Rechner, nicht zum Song.
- Verschwindet das Gerät, versucht Maestro alle paar Sekunden, es wieder zu öffnen.

## 7. Export

**Export** in der oberen Leiste öffnet das Fenster für den offenen Song.

- **Channels:** Jeder Kanal hat Namen, Inhalt (**Carries**) und **Gain**. Möglich sind:
  - **Click** (mit gesprochenem Count-In), **Cues** (Ansagen) oder **Click + cues**
  - **All audio, no click**, **All audio** oder die Dateien einer Rolle, jeweils L, R oder L+R (mono)
  - **Silence**

  **Start from a layout…** bietet Vorlagen: Stereo (Click links, Cues rechts), Mono, Song L/R mit Click und Cues
  und ein Playback-Rig mit 8 Kanälen.
- **Files:** **WAV** mit 44,1 oder 48 kHz, 16 oder 24 Bit und bis zu 64 Kanälen, oder **MP3** mit höchstens zwei
  Kanälen pro Datei. **Each channel a file of its own (mono)** schreibt jeden Kanal als eigene Datei. Für Show Master nimm
  WAV: MP3 ist nicht sampelgenau.
- **Conductor video** (zweite Seite des Fensters): das Bild für den Dirigenten als MP4, siehe unten.
- **Folder:** ohne eigene Wahl der Ordner `Export` neben dem Song.

**Export files** startet, **Stop** bricht ab. Die Datei heißt wie der Song, z. B. `Opening.wav`. Nur wenn ein Song
eine Nummer hat (Feld **Number** neben **Clicks per beat**), steht sie davor. Die Datei beginnt mit dem Count-In oder mit dem
Audio, wenn das früher anfängt.

**Conductor-Video:** Auf der Seite **Conductor video** den Haken bei **Make a video of the conductor screen (MP4)**
setzen. Das Video ist so lang wie die Audiodatei und beginnt mit ihr: beide zusammen starten, dann passt es.

- **Picture:** **Bar and beat**, **Cue**, **Next cue** (mit Takten oder Schlägen bis dahin) und **Song and cue number**
  kannst du abschalten, an neun Stellen setzen und in der Größe ändern. **Beat lights** sind die Felder am oberen Rand,
  eins pro Schlag. **Streamer width** ist die Breite der Streamer. Die Vorschau läuft beim Anhören mit.
- **File:** Bildgröße, Bilder pro Sekunde (50 lässt Streamer ruhig laufen) und Ton: **No sound**, **Song**,
  **Click + cues** oder **Song, click + cues**.
- Nur das Video? Auf der Seite **Audio files** den Haken bei **Make audio files** wegnehmen.
- Ein Song von vier Minuten braucht in 1920 × 1080 ein bis zwei Minuten, in 3840 × 2160 deutlich länger.

**Mehrere Songs:** In der Liste anhaken und **Export … songs** klicken. Jeder Song wird mit seinen eigenen
Einstellungen exportiert, einer nach dem anderen. Das Fenster zeigt, was fertig ist und was nicht geklappt hat.

Neben den Dateien liegt **Export summary.txt** mit Längen, Dateien und Problemen, z. B. fehlenden Ansagen. Der
**Timecode start** eines Songs (ganz unten auf seiner Seite) steht ebenfalls nur dort, als Notiz für den Aufbau
der Show. In die Audiodateien wird er nicht geschrieben.

## 8. Alte Shows übernehmen

Dateien aus Maestro 1.x öffnen weiter. Enthält eine Show mehrere Songs, steht in der Liste z. B. **12 songs –
open to split**. Beim Öffnen fragt Maestro nach, dann:

- **Split** legt für jeden Song eine eigene Datei an, im selben Ordner wie die Show. So werden Audio und Ansagen
  weiter gefunden. Die neuen Songs stehen danach in der Liste.
- **Die alte Datei bleibt unverändert liegen** und verschwindet nur aus der Liste. Vorhandene Dateien werden nicht
  überschrieben.
- Texte für den Conductor-Screen werden nicht übernommen. Sie stehen weiter in der alten Datei.

Das gibt es in 2.0 nicht mehr: Conductor-Screens live (Monitor und NDI; als Video siehe Export), den Show-Modus, das Folgen auf Timecode und den
Export der ganzen Setlist in einer Datei.

## 9. Grenzen

- Sehr freie oder rhythmisch unklare Stellen brauchen Mittippen oder Handarbeit.
- Das Tempo wird in höchstens 30 Minuten Audio pro Datei gesucht.
- Eine WAV-Datei kann höchstens 4 GB groß sein. Was größer würde, lehnt Maestro vorher ab; dann hilft **Each
  channel a file of its own (mono)**.
- Maestro läuft nur einmal gleichzeitig. Ein zweiter Start meldet **Maestro is already open.**
