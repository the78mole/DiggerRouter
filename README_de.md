# DiggerRouter

<img src="docs/logo.png" alt="Logo von DiggerRouter" width="280" align="right">

[![Build](https://github.com/the78mole/DiggerRouter/actions/workflows/build.yml/badge.svg?branch=main)](https://github.com/the78mole/DiggerRouter/actions/workflows/build.yml)
[![Release](https://img.shields.io/github/v/release/the78mole/DiggerRouter?label=release&filter=v*)](https://github.com/the78mole/DiggerRouter/releases/latest)
[![GitHub Pages](https://img.shields.io/github/deployments/the78mole/DiggerRouter/github-pages?label=pages)](https://the78mole.github.io/DiggerRouter/)
[![KiCad PCM](https://img.shields.io/badge/KiCad%20PCM-repository.json-314CB0)](https://the78mole.github.io/KiCAD-Mole-Library/repository.json)
[![KiCad](https://img.shields.io/badge/KiCad-9%20%7C%2010-314CB0)](https://www.kicad.org/)
[![License: MIT](https://img.shields.io/github/license/the78mole/DiggerRouter)](LICENSE)
[![Renovate](https://img.shields.io/badge/renovate-enabled-brightgreen.svg)](https://renovatebot.com)
[![Sourcery](https://img.shields.io/badge/Sourcery-Reviews-FF7A00)](https://sourcery.ai)

[English](README.md) | **Deutsch**

Ein Plugin für KiCad, das PCB-Routing direkt in KiCad anbietet: für das im
Schaltplan ausgewählte Signal, für eine Auswahl von Signalen oder für alle
Signale.

Das Plugin besteht aus einem Python-Teil, der über die IPC-API von KiCad
(`kicad-python`) mit dem PCB-Editor spricht, und einem Routing-Kern in Rust.

Das Projekt steht am Anfang. Das Plugin zeigt für jedes Netz den
Routing-Stand, routet ausgewählte Netze und löst sie wieder auf. Vorhandenes
Kupfer anderer Netze bleibt liegen, weicht aus oder wird neu geroutet, je
nach gewählter Eingriffstiefe. Entwickelt und geprüft wird vor allem mit
KiCad 10, das Plugin läuft auch mit [KiCad 9](#kicad-9).

Das Plugin spricht Englisch und Deutsch. Ohne eigene Wahl folgt es der in
KiCad eingestellten Sprache und, wo KiCad dem System folgt, der Sprache des
Systems. Jede andere Sprache zeigt Englisch. Die Auswahl oben im Fenster der
Signalliste ("Sprache: automatisch", "English", "Deutsch") schaltet für alle
Aktionen des Plugins um. Die Namen der drei Knöpfe in der Werkzeugleiste von
KiCad sind immer englisch ("Route selected net", "Signal list"). Dieses
Dokument nennt die deutschen Namen der Knöpfe und Einstellungen.

## Installation in KiCad

DiggerRouter wird zusammen mit den anderen KiCad-Plugins von the78mole
(KopperDigger) im gemeinsamen Repository für den Plugin-Manager angeboten,
gepflegt in [KiCAD-Mole-Library](https://github.com/the78mole/KiCAD-Mole-Library):

```text
https://the78mole.github.io/KiCAD-Mole-Library/repository.json
```

Wer nur DiggerRouter möchte, kann weiterhin das eigene Repository eintragen.
Es enthält dieselben Pakete:

```text
https://the78mole.github.io/DiggerRouter/pcm/repository.json
```

1. In KiCad den **Plugin- und Inhaltsmanager** öffnen.
2. **Verwalten...** wählen und die Adresse oben als neues Repository
   eintragen.
3. Das Repository "the78mole KiCad Plugins" (bzw. beim eigenen Repository
   "DiggerRouter KiCad repository") in der Auswahlliste wählen.
4. **DiggerRouter** installieren und die Änderungen anwenden.

Der Plugin-Manager meldet danach neue Versionen von selbst. Das Plugin braucht
die IPC-API: In den Einstellungen von KiCad unter **Plugins** die Option
**KiCad-API aktivieren** einschalten. Beim ersten Start legt KiCad eine
Python-Umgebung für das Plugin an und installiert `kicad-python`. Der Knopf in
der Werkzeugleiste des PCB-Editors erscheint erst danach.

Das Paket enthält den Routing-Kern für Linux (x86_64, aarch64), Windows
(x86_64) und macOS (Intel und Apple Silicon). Das Plugin wählt beim Start das
passende Programm.

## KiCad 9

Geprüft mit KiCad 9.0.9 auf der Beispielplatine `pic_programmer`: Routen,
Schieben, Auflösen, die Signalliste und alle drei Knöpfe arbeiten wie mit
KiCad 10.

![Signalliste in KiCad 9](docs/kicad9-signalliste.png)

Drei Dinge sind anders:

- KiCad 9 zeigt nicht, was eine Aktion ausgibt. Die Aktion "DiggerRouter"
  und "Ausgewähltes Netz routen" zeigen ihr Ergebnis deshalb in einem Fenster.
  Dafür braucht es wxPython.
- Als nicht verbunden gelten Pads nur über ihr Netz (`unconnected-...`). Die
  Markierung am Pin des Symbols liefert die IPC-API erst ab KiCad 10.0.7.
- Die IPC-API von KiCad 9 weist die Kennung des Plugins bei der Frage nach
  dem Verzeichnis für Einstellungen ab. Das Plugin ermittelt es dann selbst.

## Aufbau

| Verzeichnis | Inhalt |
| --- | --- |
| [`plugin`](plugin) | Python-Plugin für die IPC-API, wird im Paket zu `plugins/` |
| [`core`](core) | Routing-Kern in Rust, das Programm `digger-core` |
| [`board`](board) | Platinenmodell in Rust, die Bibliothek `digger-board`: Datenmodell, Geometrie, Konnektivität, Routing-Stand. Der Kern baut darauf auf, andere Werkzeuge können sie für sich allein nutzen ([Anleitung](board/README_de.md)) |
| [`pcm`](pcm) | Metadaten und Icon für den Plugin-Manager |
| [`docs/logo.png`](docs/logo.png) | Logo, daraus sind `pcm/resources/icon.png` und `plugin/icons/icon-*.png` ausgeschnitten |
| [`tools/build_pcm.py`](tools/build_pcm.py) | Baut Paket, `packages.json` und `repository.json` |
| [`tools/compare_connectivity.py`](tools/compare_connectivity.py) | Vergleicht den Routing-Stand des Kerns mit einer laufenden KiCad-Instanz |
| [`tools/compare_cores.py`](tools/compare_cores.py) | Vergleicht zwei Fassungen des Routing-Kerns Byte für Byte, für Umbauten ohne geändertes Verhalten |
| [`tests`](tests) | Tests für Paketierung, Auslesen der Platine, Aufruf des Kerns und Signalliste |
| [`req`](req) | Anforderungen |

## Plugin und Routing-Kern

Das Plugin liest die Platine über die IPC-API
([`plugin/diggerrouter/kicad_board.py`](plugin/diggerrouter/kicad_board.py))
und übergibt sie als JSON an das Programm `digger-core`. Der Kern kennt KiCad
nicht. Er rechnet in Nanometern mit exakter Ganzzahl-Geometrie.

```sh
echo '{"schema": 1, "command": "status", "board": {...}}' | digger-core run
echo '{"schema": 1, "command": "route", "board": {...}, "nets": ["GND"]}' | digger-core run
```

| Datei | Inhalt |
| --- | --- |
| [`board/src/model.rs`](board/src/model.rs) | Datenmodell der Platine: Lagen, Netze, Bauteile, Pads, Leiterbahnen, Vias, Kupferflächen, Grafik auf Kupfer |
| [`core/src/protocol.rs`](core/src/protocol.rs) | Anfragen und Antworten |
| [`board/src/connectivity.rs`](board/src/connectivity.rs) | Welches Kupfer eines Netzes zusammenhängt, nach den Regeln des Ratsnests von KiCad |
| [`board/src/status.rs`](board/src/status.rs) | Routing-Stand je Netz |
| [`core/src/route/`](core/src/route/mod.rs) | Wegsuche ohne Raster für neue Leiterbahnen und Vias. Der Aufbau des Moduls steht am Anfang von `mod.rs` |
| [`core/src/zone_islands.rs`](core/src/zone_islands.rs) | Sagt voraus, ob neues Kupfer Pads von ihrer Kupferfläche abtrennt |
| [`board/src/geom.rs`](board/src/geom.rs) | Geometrie |
| [`board/src/violations.rs`](board/src/violations.rs) | Abstandsverletzungen, die die Platine schon enthält |

Die Dateien unter `board/` bilden die Bibliothek `digger-board`. Sie
beschreibt die Platine und beantwortet Fragen zu ihr, ohne Routing-Logik und
ohne Abhängigkeit vom Kern, damit andere Werkzeuge wie der Platzierungs-Kern
von DenTiler Platinen genauso lesen. [`board/README_de.md`](board/README_de.md)
zeigt, wie man sie einbindet und benutzt.

Ein Lauf des Kommandos `route` besteht aus Stufen in vier Abschnitten:
Vorbereitung, Wegsuche, Nachbearbeitung und Prüfung. Jede Stufe arbeitet nur
auf dem gemeinsamen Stand des Laufs (`StageContext`). Eine neue Stufe, zum Beispiel
Mäander für den Längenabgleich oder die Prüfung einer Schutzbeschaltung,
bekommt ihren Abschnitt (`Phase`) und kommt in die Liste `default_stages`.
Die anderen Stufen bleiben, wie sie sind. Die Kosten der Wegsuche setzen sich
aus Anteilen zusammen (`CostTerm`): Faktoren je Lage und Richtung, Faktoren
je Via-Typ und Flächen mit Aufschlag. Heute sind das die Nutzung der Lagen,
die Vorzugsrichtung und fremde Kupferflächen.

Das Kommando `status` liefert je Netz die Zahl der Endpunkte, die Zahl der
verbundenen Endpunkte, den Routing-Stand, die Länge des minimalen Spannbaums
und die geroutete Länge. Mit `"detail": true` nennt es für unfertige Netze die
Gruppen verbundener Pads.

Der Routing-Stand ist gegen KiCad 10.0.8 geprüft: Auf elf Beispielplatinen
von KiCad stimmen die Gruppen verbundener Pads mit der Antwort von KiCad
überein, auch nachdem zufällig gewählte Leiterbahnen und Vias gelöscht wurden.
Dazu kommt die größte Beispielplatine (10 Lagen, 22 000 Leiterbahnen) im
unveränderten Zustand. Der Vergleich lässt sich mit
`tools/compare_connectivity.py` wiederholen.

## Signalliste

Der Knopf "Signalliste" im PCB-Editor öffnet ein eigenes Fenster mit allen
Netzen der Platine. Es bleibt offen, während im PCB-Editor gearbeitet wird,
und fragt die Platine laufend neu ab.

![Signalliste](docs/signalliste.png)

- Je Netz: Häkchen, Name, Fortschrittsbalken mit verbundenen Endpunkten `x/y`,
  minimale Länge (minimaler Spannbaum) und geroutete Länge.
- Sortieren über die Spaltenköpfe nach Name oder Vollständigkeit, Suchfeld
  für den Namen. Netze mit nur einem Endpunkt sind ausgegraut.
- Steht der Mauszeiger über dem Namen eines Netzes, nennt ein Tooltip seine
  Bauteile mit den Nummern der Pads, zum Beispiel `U1 (3, 7)`, bei mehr als
  20 Bauteilen die ersten 20 und die Zahl der übrigen. Über der gerouteten
  Länge nennt er die Lagen mit Leiterbahnen des Netzes und die Länge je Lage,
  von oben nach unten. Die Bauteile liest das Plugin von der Platine.

  ![Tooltips der Signalliste](docs/signalliste-tooltips.png)
- "auflösen" löscht alle Leiterbahnen und Vias eines Netzes oder der
  markierten Netze. Vor gesperrten Elementen fragt das Fenster nach. Jedes
  Auflösen ist ein Undo-Schritt in KiCad.
- "routen" ergänzt die fehlenden Verbindungen eines Netzes oder der
  markierten Netze, siehe [Routen](#routen).

Das Fenster nutzt wxPython wie KiCad selbst. Unter Windows und macOS
installiert KiCad es mit dem Plugin. Für Linux gibt es auf PyPI kein fertiges
wxPython, dort nutzt das Plugin das wxPython der Distribution (unter Debian,
Ubuntu und Mint das Paket `python3-wxgtk4.0`, im Flatpak von KiCad ist es
enthalten). Das setzt voraus, dass KiCad das Python der Distribution
verwendet (Einstellungen, Plugins). Lässt sich wxPython nicht laden, öffnet
sich kein Fenster. Die Aktion nennt dann in den Meldungen rechts unten in der
Statusleiste von KiCad den Grund und die Schritte zur Abhilfe. Die Aktion
"DiggerRouter" zeigt, welches Python läuft und ob wxPython gefunden wurde.

| Datei | Inhalt |
| --- | --- |
| [`plugin/digger_route.py`](plugin/digger_route.py) | Knopf "Ausgewähltes Netz routen" |
| [`plugin/digger_signals.py`](plugin/digger_signals.py) | Start des Fensters, nur ein Fenster je KiCad |
| [`plugin/diggerrouter/signal_window.py`](plugin/diggerrouter/signal_window.py) | Fenster und Tabelle |
| [`plugin/diggerrouter/window_worker.py`](plugin/diggerrouter/window_worker.py) | Arbeits-Thread für Abfragen und Aktionen |
| [`plugin/diggerrouter/window_state.py`](plugin/diggerrouter/window_state.py) | Größe und Position des Fensters zwischen zwei Starts |
| [`plugin/diggerrouter/signal_list.py`](plugin/diggerrouter/signal_list.py) | Zeilen, Sortierung, Filter, Häkchen, Texte (ohne Oberfläche) |
| [`plugin/diggerrouter/wx_check.py`](plugin/diggerrouter/wx_check.py) | Prüfung und Hinweis, wenn wxPython fehlt |
| [`plugin/diggerrouter/kicad_backend.py`](plugin/diggerrouter/kicad_backend.py) | Zugriff auf die offene Platine |
| [`plugin/diggerrouter/actions.py`](plugin/diggerrouter/actions.py) | Routen und Auflösen, je ein Undo-Schritt |
| [`plugin/diggerrouter/route_messages.py`](plugin/diggerrouter/route_messages.py) | Texte zu einem Lauf: Fortschritt, Rückfragen, Zusammenfassung, Hinweise |
| [`plugin/diggerrouter/core_process.py`](plugin/diggerrouter/core_process.py) | Startet den Routing-Kern und spricht mit ihm |
| [`plugin/diggerrouter/project_file.py`](plugin/diggerrouter/project_file.py) | Regeln der Platine und Custom Rules aus den Dateien des Projekts |
| [`plugin/diggerrouter/kicad_theme.py`](plugin/diggerrouter/kicad_theme.py) | Farben aus dem Farbschema von KiCad |

## Routen

Der Knopf "Ausgewähltes Netz routen" im PCB-Editor routet die Netze der
Auswahl: Pads, Leiterbahnen, Vias, Kupferflächen oder Bauteile. Eine Auswahl
aus dem Schaltplan kommt über das Cross-Probing von KiCad im PCB-Editor an.
Ist nichts ausgewählt, fragt die Aktion, ob sie alle unfertigen Netze routen
soll. In der Signalliste routet "routen" ein Netz oder die markierten Netze.

- Stufe "kein Eingriff": Vorhandene Leiterbahnen und Vias bleiben unverändert
  und werden mitbenutzt. Der Kern ergänzt nur, was fehlt.
- Ohne Raster, in 45°-Schritten, auf Wunsch nur in 90°-Schritten oder in
  beliebigen Winkeln. Abstände, Leiterbahnbreite und Via-Größe
  kommen aus den Netzklassen und den Vorgaben der Platine.
- Eine andere Leiterbahnbreite auf einzelnen Lagen übernimmt das Plugin aus
  den eigenen Regeln von KiCad (Platineneinstellungen, Eigene Regeln, Datei
  `<Projekt>.kicad_dru`), zum Beispiel:

  ```
  (rule "Innenlagen schmal"
    (layer inner)
    (condition "A.NetClass == 'HS'")
    (constraint track_width (min 0.1mm) (opt 0.15mm) (max 0.2mm)))
  ```

  Verlegt wird die empfohlene Breite (`opt`), ohne sie die Breite der
  Netzklasse in den Grenzen `min` und `max`. Treffen mehrere Regeln zu, gilt
  wie in KiCad die letzte der Datei. Ausgewertet werden Regeln, die höchstens
  nach Lage (`outer`, `inner`, Name oder Muster) und Netzklasse
  (`A.NetClass == '…'`, `!=`, `A.hasNetclass('…')`, verbunden mit `&&`,
  `||`, `!` und Klammern) unterscheiden. Wie in KiCad vergleicht `==` ohne
  Groß- und Kleinschreibung und kennt `*` und `?`. Andere Regeln zur
  Leiterbahnbreite nennt das Plugin nach dem Routen und wendet sie nicht an.
  Die Datei liest es bei jedem Routen neu: Regeln müssen in KiCad gespeichert
  sein.
- Jedes Routen ist ein Undo-Schritt in KiCad.
- Findet der Kern für eine Verbindung keinen Weg, bleibt das Verlegte stehen,
  und die Aktion nennt die offenen Verbindungen mit Bauteil und Pin.
- Mehrere Netze routet der Kern in eigener Reihenfolge: Netze mit wenigen
  Ausweichmöglichkeiten zuerst. Das sind die mit kurzen Verbindungen und
  die, deren Anschlüsse zugestellt sind: Der Kern zählt je Anschluss, in
  wie viele Richtungen eine Leiterbahn frei austreten kann, und gewichtet
  damit die Länge. Die Reihenfolge der Auswahl ändert das Ergebnis nicht.
- Was offen bleibt, versucht ein weiterer Durchgang gründlicher, jede
  Verbindung höchstens dreimal. Der Lauf endet, wenn alles verbunden ist, ein
  Durchgang nichts verbessert hat, nach vier Durchgängen oder nach zehn
  Minuten. Diese Grenzen sind Vorgaben und lassen sich in den
  [Einstellungen](#einstellungen) ändern.
- Bleiben danach Verbindungen offen, routet der Kern noch einmal von vorn,
  mit einer Ausweichstrategie: zuerst mit den offen gebliebenen Netzen am
  Anfang der Reihenfolge, dann zusätzlich ohne Vorzugsrichtungen und mit
  halben Via-Kosten. Es gilt der Lauf, der am wenigsten offen lässt. Das
  Zeitlimit gilt für alle Läufe zusammen.
- Enthält die Platine schon vor dem Routen Stellen, an denen Kupfer den
  Abstand zu einem anderen Netz oder zum Platinenrand nicht einhält, nennt
  die Rückmeldung sie getrennt: Sie sind kein Fehler des Routens, und neues
  Kupfer hält auch zu diesen Stellen den Abstand. Der Kern rechnet dabei wie
  der DRC von KiCad (eigener Abstand von Pad und Bauteil, differentielle
  Paare, Toleranz von 0,5 µm). Eigene Regeln aus `.kicad_dru`, Kupferflächen,
  Kupfer ohne Netz, Bohrungen und Breiten prüft er nicht, dafür bleibt der
  DRC von KiCad zuständig.
- Während des Routens zeigen die Signalliste und der Dialog des Knopfes, an
  welchem Netz der Kern arbeitet. "Routen abbrechen" beendet den Lauf. Danach
  fragt das Plugin, was bleiben soll: alles Verlegte, alles außer dem Netz,
  das gerade in Arbeit war, oder nichts.

Der Kern beschreibt jedes Hindernis durch ein umschließendes Achteck, um den
nötigen Abstand vergrößert. Die Seiten dieser Achtecke und die Geraden durch
die Anschlusspunkte sind die Linien, auf denen eine Leiterbahn laufen kann,
ihre Schnittpunkte die Knoten einer A*-Suche. Eine Leiterbahn kann so genau im
kleinsten Abstand an einem Hindernis entlanglaufen.

Geprüft mit KiCad 10.0.8: Auf der Beispielplatine `pic_programmer` verlegt der
Kern alle 33 Netze in gut einer Sekunde. Der DRC von KiCad meldet für die neuen
Leiterbahnen keinen Abstandsfehler. Auf der vierlagigen Beispielplatine
`kit-dev-coldfire-xilinx_5213` bleiben im ersten Durchgang 37 von 209 Netzen
offen, und das Ratsnest von KiCad nennt nach dem Füllen genau diese Netze.

![pic_programmer, vollständig vom Kern verlegt](docs/pic_programmer-geroutet.png)

Sperrflächen und Kupferflächen:

- Sperrflächen der Platine und der Footprints gelten getrennt für
  Leiterbahnen und Vias, auf den Lagen, die sie nennen.
- Eine gefüllte Kupferfläche des eigenen Netzes ist ein Ziel: Ein Via oder
  eine kurze Leiterbahn in die Fläche schließt ein Pad an. Ist der direkte Weg
  zum nächsten Pad billiger, nimmt der Kern den.
- Trennte eine neue Leiterbahn nach dem nächsten Füllen Pads von einer
  fremden Kupferfläche ab, sucht der Kern einen Weg, der die Lage dieser
  Fläche meidet. Gibt es keinen, geht die Verbindung vor. Die abgetrennten
  Pads gelten dann wieder als offen, und der Kern schließt sie im nächsten
  Durchgang mit einer Leiterbahn an, auch wenn ihr Netz nicht gewählt war.
  Nur Pads, für die er keinen Weg findet, nennt die Aktion. Die Vorhersage
  rastert die Fläche mit 0,1 mm und rechnet mit Abstand und Mindestbreite der
  Fläche.
  Das gilt auch für Pads, die erst der Lauf selbst mit einem Via oder einer
  Leiterbahn an eine Fläche angeschlossen hat.
- Ein Anschluss an eine Fläche zählt nur, wenn die Stelle nach dem Füllen
  noch am Hauptteil der Fläche hängt. Hat anderes neues Kupfer sie
  abgeschnürt, sucht der Kern einen Weg ohne diese Fläche.
- Ob ein Pad an einer Fläche seines Netzes hängt, richtet sich nach seiner
  Anschlussart: Ein Pad mit der Anschlussart "keine" gilt als nicht
  angeschlossen, auch wenn eine veraltete Füllung es noch berührt. Die
  Angabe am Pad geht vor der an der Fläche. Mit Wärmefallen und vollflächig
  entscheidet die Füllung: Erreicht kein Steg das Pad, ist es offen. Die
  Angabe am Footprint liefert KiCad dem Plugin nicht, dort zählt allein die
  Füllung.

Pads:

- Aus einem länglichen rechteckigen SMD-Pad (Seitenverhältnis ab 3:2) führt
  die Leiterbahn über eine der schmalen Seiten heraus. Das gilt auch für
  gedrehte Pads: Liegt ihre Achse nicht auf einer der acht Richtungen,
  verlässt die Leiterbahn das Pad in einer der beiden Richtungen daneben.
- Ist die Leiterbahn breiter als das Pad, beginnt sie am Pad in dessen
  Breite, aber nicht schmaler als die kleinste erlaubte Leiterbahn. Sie wird
  breit, sobald die volle Breite Platz hat.
- Lässt die Umgebung an einem Pad nur einen einzigen Austritt zu, belegt der
  Kern ihn vor allen anderen Leiterbahnen. Bleibt das Netz offen, entfernt er
  solche Stummel wieder.
- Ein Via im SMD-Pad des eigenen Netzes ist verboten. Die Ausnahme sind
  großflächige Pads, deren kurze Seite mindestens drei Via-Durchmesser misst.
- Ragt ein Pad über den Platinenrand, endet die Leiterbahn in dem Teil des
  Pads, der weit genug vom Rand liegt.

Noch offen in dieser Ausbaustufe:

- Ein nur hervorgehobenes Netz erkennt der Knopf nicht. Die IPC-API von KiCad
  nennt nur die Auswahl.
- Neue Leiterbahnen dürfen durch fremde Kupferflächen laufen. Die Aktion
  weist darauf hin, die Flächen neu zu füllen. Das Plugin füllt sie nicht
  selbst, weil KiCad dafür einen zweiten Undo-Schritt anlegt.
- Text auf Kupferlagen zählt mit seinem umschließenden Rechteck als Hindernis.
- Diese Stufe entfernt nie etwas. Ein weiterer Durchgang hilft deshalb nur,
  wenn die Suche vorher an ihrer Grenze geendet hat. Verbindungen, die ein
  früher verlegtes Netz versperrt, löst erst die Stufe "auflösen".
- Sperrflächen wirken mit ihrem Umriss. Löcher in einer Sperrfläche zählen
  als gesperrt.
- Der Kostenfaktor für fremde Kupferflächen und das Verdrängen vorhandener
  Leiterbahnen folgen in späteren Schritten.
- Der Vorrang einer Netzklasse bestimmt bisher nur die Reihenfolge. Den
  Schutz vor dem Auflösen bringt die Stufe "auflösen".
- Eine Lage, die zu meiden ist, kostet Zeit: Der Kern sucht erst die ganze
  Platine ohne sie ab, bevor er sie zulässt.

### Einstellungen

Der Knopf "Einstellungen …" in der Signalliste öffnet die Einstellungen für
das Routen der offenen Platine. Sie gelten für die Signalliste und für den
Knopf "Ausgewähltes Netz routen". Das Plugin speichert sie als
`<Projekt>.diggerrouter.json` neben der Platine, damit sie mit dem Projekt
mitwandern.

![Einstellungen](docs/einstellungen.png)

- **Lagen.** Das Plugin kennt alle Kupferlagen der Platine, bis zu den 32,
  die KiCad verwaltet. "bevorzugen": Leiterbahnen auf den anderen Lagen zählen doppelt
  so lang. "meiden": Der Kern nutzt die Lage nur, wenn er ohne sie keine
  Verbindung findet, und dann so kurz wie möglich. "ausschließen": keine
  Leiterbahn auf dieser Lage. Vias durchqueren auch ausgeschlossene Lagen
  und schließen dort an Kupferflächen des eigenen Netzes an. Ein SMD-Pad auf
  einer ausgeschlossenen Lage bleibt offen, außer ein Via im Pad ist erlaubt.
- **Vorzugsrichtung.** Quer zur Vorzugsrichtung zählt eine Leiterbahn doppelt
  so lang, schräg dazu anderthalbfach.
- **Vias.** Vias lassen sich ganz verbieten. Die Kosten eines Vias stehen als
  Länge einer Leiterbahn in Millimetern da: Ein Via lohnt sich für den Kern,
  wenn es mehr Umweg spart, als es kostet. Das Fenster nennt zu jedem Wert
  die Wirkung und den sinnvollen Bereich. Pads derselben Lage versucht der
  Kern weiterhin zuerst ohne Via zu verbinden.
  Erlaubt die Platine in ihren Einstellungen Blind und Buried Vias oder
  Microvias, setzt der Kern auch sie. Ein Blind oder Buried Via belegt nur
  die Lagen zwischen Anfang und Ende und hat die Maße des durchgehenden
  Vias. Ein Microvia verbindet zwei benachbarte Lagen und hat die Maße aus
  der Netzklasse. Jeder Typ hat eigene Kosten. Je Lagenwechsel gewinnt der
  billigste Typ, der an der Stelle Platz hat, bei gleichen Kosten das
  durchgehende Via vor dem über einen Teil der Lagen und dieses vor dem
  Microvia. Die Vorgabe macht die anderen Typen teurer als das durchgehende
  Via: Der Kern nimmt sie dann nur, wo ein durchgehendes Via nicht passt.
- **Winkel der Leiterbahnen.** 45° (Vorgabe), nur 90° oder beliebig. Bei
  "beliebig" sucht der Kern in 45°-Schritten und zieht den Weg danach gerade,
  wo nichts im Weg ist. Längliche Pads verlässt die Leiterbahn weiter über
  eine schmale Seite, und auf einer Lage mit Vorzugsrichtung bleibt es bei
  45°. Die Wahl lässt sich je Netzklasse im Fenster und je Netz im
  Kontextmenü der Signalliste (Rechtsklick auf ein Netz oder die Auswahl)
  überschreiben. Das Netz geht vor der Netzklasse.
- **Netzklassen.** Netze einer Klasse mit "zuerst routen" kommen vor allen
  anderen an die Reihe. Netze einer Klasse mit "nicht routen" fasst der Kern
  nicht an, die Rückmeldung nennt sie.
  In der Stufe "auflösen" ist Kupfer von Netzen mit "zuerst routen"
  geschützt: Eine Leiterbahn oder ein Via davon zu entfernen kostet so viel
  wie die eingestellte Länge Leiterbahn (Vorgabe 100 mm, andere Netze 2 mm).
  Findet der Kern einen Weg, der diese Netze ganz in Ruhe lässt, nimmt er
  ihn, solange der Umweg kürzer ist.
  Mit "auch über Flächen" verbindet der Kern die Netze einer Klasse auch dort
  mit Leiterbahnen, wo eine Kupferfläche ihre Pads schon verbindet. Ohne den
  Haken genügt die Fläche, und "routen" verlegt für solche Pads nichts. Die
  Signalliste zählt in beiden Fällen, was verbunden ist.
- **Straffen.** Der Kern strafft, was er verlegt: Knicke und kleine Versätze,
  die der Weg nicht braucht, fallen weg. Für eine Netzklasse ohne den Haken
  "straffen" bleiben die Leiterbahnen, wie die Suche sie gefunden hat. Das
  Geradeziehen bei beliebigen Winkeln gehört zur Wahl der Winkel und bleibt
  davon unberührt.
- **Nachoptimierung.** Nach dem Routen legt der Kern jede Verbindung noch
  einmal, während alles andere liegen bleibt. Die neue bleibt nur, wenn sie
  kürzer ist, weniger Vias oder Knicke hat, nicht mehr Verbindungen offen
  sind und keine Kupferfläche mehr Pads verliert. Das lohnt sich bei Netzen
  mit mehr als zwei Pads: Eine frühe Verbindung schließt danach oft kürzer
  an einen Ast an, der erst später entstanden ist. Ein Durchgang dauert
  ein- bis zweimal so lange wie das Routen selbst, 0 Durchgänge schalten das
  ab.
  Netze mit eigener Kupferfläche lässt die Nachoptimierung aus.
- **Eingriffstiefe.** Sie legt fest, was DiggerRouter mit vorhandenen
  Leiterbahnen und Vias anderer Netze tun darf. Die Vorgabe ist "schieben":
  Findet eine Verbindung keinen Weg, dürfen Leiterbahnen und Vias anderer
  Netze ausweichen. Der Kern nimmt heraus, was im Weg ist, legt die neue
  Verbindung und verbindet die verdrängten Netze sofort wieder, mit allen
  Abständen. Gelingt das nicht, bleibt alles, wie es war. Verdrängtes Kupfer
  darf selbst weiteres verdrängen, bis die Kette die eingestellte Tiefe
  erreicht (Vorgabe 3). Netzklassen mit Haken bei "nicht verschieben" bleiben
  liegen, ebenso Bögen und alles, was vom Routen ausgeschlossen ist.
  Gesperrte Leiterbahnen und Vias weichen erst nach einer Rückfrage. Das
  Entfernen und das neue Verlegen stehen im selben Undo-Schritt. Mit "kein
  Eingriff" bleibt Vorhandenes unberührt.
  Vorgaben zu Leitungslänge und Längengleichheit bleiben dabei gewahrt.
  DiggerRouter liest sie aus den eigenen Regeln von KiCad
  (`<Projekt>.kicad_dru`):

  ```
  (rule "Takt"
    (condition "A.NetName == '/CLK*'")
    (constraint length (min 40mm) (max 45mm)))
  (rule "Bus gleich lang"
    (condition "A.NetClass == 'DDR'")
    (constraint skew (max 0.5mm)))
  ```

  Ein Netz mit einer Vorgabe `length` weicht nur, wenn es danach noch in
  seinen Grenzen liegt, und wird nicht aufgelöst. Gemessen wird wie im DRC
  von KiCad entlang der Leiterbahnen, dazu die Höhe der Vias aus dem
  Lagenaufbau. Ein Netz mit einer Vorgabe `skew` bleibt liegen, so bleibt es
  so lang wie seine Partner. Dasselbe gilt für Längen als Laufzeit und für
  Regeln, die nur auf einzelnen Lagen gelten. Bedingungen dürfen nach
  Netzklasse und Netzname (`A.NetName == '…'`) fragen. Regeln mit anderen
  Bedingungen nennt DiggerRouter nach einem Lauf, der Kupfer anderer Netze
  verschoben hat.
  Mit "auflösen" routet DiggerRouter zuerst wie mit "schieben". Bleibt dabei
  etwas offen, routet es noch einmal und darf nun Leiterbahnen und Vias
  anderer Netze auch entfernen, ohne sie sofort wieder zu verbinden. Die
  betroffenen Netze routet es in den folgenden Durchgängen selbst neu, auch
  wenn sie nicht gewählt waren. Ein Stück zu entfernen kostet von Durchgang
  zu Durchgang mehr, der letzte Durchgang löst nichts mehr auf, und lösen
  sich zwei Netze wiederholt gegenseitig auf, darf eines das andere nicht
  mehr auflösen. Das Ergebnis mit Auflösen gilt nur, wenn damit weniger
  Verbindungen offen bleiben, sonst bleibt es beim Ergebnis mit Schieben.
  Kann DiggerRouter ein aufgelöstes Netz nicht wieder ganz verbinden, nennt
  die Rückmeldung es. Auf engen Platinen dauert diese Stufe deutlich länger.
- **Aufräumen.** Zum Schluss entfernt der Kern Leiterbahnstücke, die er
  verlegt hat und die an einem Ende nirgends anschließen, und Vias, an denen
  nur auf einer Lage Kupfer des Netzes anschließt. Kupfer des Nutzers bleibt.
- **Leiterbahnen durch fremde Kupferflächen.** Mit einem Kostenfaktor über 1
  zählt die Länge einer Leiterbahn in der gefüllten Kupferfläche eines
  fremden Netzes entsprechend mehr. Der Kern nimmt dann Umwege und andere
  Lagen in Kauf, und die Fläche bleibt eher ganz. "Hindernis" sperrt die
  Fläche für fremde Leiterbahnen und Vias. Was nur durch sie erreichbar ist,
  bleibt offen. Die Angabe gibt es als Vorgabe, für alle Flächen eines Netzes
  und für die einzelne Fläche. Die Fläche geht vor ihrem Netz, das Netz vor
  der Vorgabe. Gezählt wird die Füllung, wie sie beim Start des Routens ist:
  Eine ungefüllte Fläche kostet nichts.
- **Ende des Routens.** Größte Zahl von Durchgängen, Durchgänge ohne
  Fortschritt, Wiederholungen mit Ausweichstrategie (0 bis 2, Vorgabe 2)
  und Zeitlimit. Jede Wiederholung dauert etwa so lange wie das Routen
  selbst.

Das Bild zeigt `pic_programmer` mit waagrechter Vorzugsrichtung oben und
senkrechter unten: alle 33 Netze, 246 Leiterbahnstücke, kein Via.

![pic_programmer mit Vorzugsrichtungen](docs/pic_programmer-vorzugsrichtung.png)

Dieselbe Platine mit beliebigen Winkeln: alle 33 Netze, 178 Leiterbahnstücke
statt 231, der DRC von KiCad meldet keinen Abstandsfehler.

![pic_programmer mit beliebigen Winkeln](docs/pic_programmer-beliebige-winkel.png)

Und mit dem Kostenfaktor 5 für fremde Kupferflächen: alle 33 Netze, auf der
Unterseite mit der Massefläche liegen 379 mm Leiterbahn statt 647 mm, und
die Fläche bleibt an einem Stück.

![pic_programmer mit Kostenfaktor für Kupferflächen](docs/pic_programmer-kupferflaechen.png)

## Versionen und Releases

Jeder Push auf `main` ergibt eine neue Version. Der Workflow
[`Build`](.github/workflows/build.yml) berechnet sie mit
[`paulhatch/semantic-version`](https://github.com/PaulHatch/semantic-version)
aus den Commit-Nachrichten seit dem letzten Tag:

| Commit-Nachricht | Wirkung | Beispiel |
| --- | --- | --- |
| enthält `!:` oder `BREAKING CHANGE:` | erste Stelle | 1.4.2 wird 2.0.0 |
| enthält `feat:` oder `feat(bereich):` | mittlere Stelle | 1.4.2 wird 1.5.0 |
| alles andere | letzte Stelle | 1.4.2 wird 1.4.3 |

Der Workflow setzt den Tag `v<version>`, legt ein Release an und veröffentlicht
GitHub Pages neu:

- **Release:** `DiggerRouter-<version>-pcm.zip` (Paket für den Plugin-Manager),
  `pcm-version.json` (Adresse, Größe und SHA-256 des Pakets) und
  `DiggerRouter-Anforderungen-v<version>.html`.
- **GitHub Pages:** die [Übersichtsseite](https://the78mole.github.io/DiggerRouter/)
  im Wurzelverzeichnis und das PCM-Repository unter `/pcm/` (`repository.json`,
  `packages.json`, `resources.zip`). `packages.json` listet die letzten 20
  Versionen. Die Liste entsteht aus den `pcm-version.json` der Releases.

Die Bibliothek [`digger-board`](board/README_de.md) hat eine eigene Version.
Sie ist die `version` in `board/Cargo.toml` und wird von Hand erhöht, wenn
sich die Bibliothek ändert; der Workflow prüft das. Auf `main` bekommt eine
neue Version das Tag `digger-board/v<Version>` und ein eigenes Release,
unabhängig von den Releases des Plugins.

Bei einem Pull Request baut der Workflow alles und prüft die Dateien gegen die
Schemas von KiCad, veröffentlicht aber nichts. Das Paket hängt als Artefakt
`pcm-paket` am Lauf, die Übersichtsseite als Artefakt `seite`.

### Übersichtsseite

Die Startseite von GitHub Pages zeigt Kennzahlen auf Kacheln. Jede Kachel führt
zu den Einzelheiten:

| Kachel | Kennzahl | Einzelheiten |
| --- | --- | --- |
| Stand der Umsetzung | Anteil der Anforderungen mit `MILESTONE` `Base` und Status `Implemented` oder `Verified` | `/anforderungen/choice_statistics.html` |
| Verknüpfung mit dem Code | Anteil der umgesetzten Anforderungen, auf die Code oder Tests mit `@relation` verweisen | `/anforderungen/traceability_matrix.html` |
| Tests | bestandene, fehlgeschlagene und übersprungene Tests aus Rust und Python | `/tests/` |
| Test-Coverage Rust | Zeilen des Routing-Kerns, gemessen mit `cargo-llvm-cov` | `/coverage/rust/` |
| Test-Coverage Python | Zeilen von Plugin und Werkzeugen, gemessen mit `coverage.py` | `/coverage/python/` |

[`tools/build_site.py`](tools/build_site.py) baut die Seite aus dem Export von
StrictDoc, den JUnit-Dateien der Testläufe und den Coverage-Berichten. Die
Kennzahlen stehen auch in `/metrics.json`. Die Dokumentation der
Schnittstelle der Bibliothek `digger-board` (rustdoc) liegt unter
`/api/digger_board/`. Schlagen Tests auf `main` fehl, gibt
es kein Release, die Seite erscheint trotzdem und zeigt die Fehlschläge.

Der Export von StrictDoc lag früher im Wurzelverzeichnis. Alte Adressen leiten
nach `/anforderungen/` weiter.

## Lokal bauen

```sh
pip install -r requirements-dev.txt
pytest tests
cargo test

# Wie im Workflow, mit Coverage
cargo install --locked cargo-llvm-cov cargo-nextest
rustup component add llvm-tools-preview
cargo llvm-cov nextest --profile ci --html
coverage run -m pytest tests && coverage combine && coverage html

# Kern für die eigene Plattform bauen und paketieren (hier Linux x86_64)
cargo build --release
mkdir -p dist/core/linux-x86_64
cp target/release/digger-core dist/core/linux-x86_64/
python tools/build_pcm.py package --version 0.0.0 --core-dir dist/core --allow-missing-platforms
```

Das ZIP in `dist` lässt sich im Plugin-Manager mit **Aus ZIP-Datei
installieren...** einspielen. Für die Entwicklung ohne Paket zeigt die
Umgebungsvariable `DIGGERROUTER_CORE` auf einen selbst gebauten Kern.

## Anforderungen

Die Anforderungen stehen als StrictDoc-Dokumente in [`req/sdoc`](req/sdoc). Sie
sind englisch geschrieben, der deutsche Text jeder Anforderung steht in einem
Kommentar.
[`req/README_de.md`](req/README_de.md) beschreibt den Export und das Ändern im
Browser. Der aktuelle Stand von `main` ist unter
<https://the78mole.github.io/DiggerRouter/anforderungen/> veröffentlicht.

## Mitmachen

Fehlerberichte, Wünsche und Pull Requests sind willkommen.
[CONTRIBUTING_de.md](CONTRIBUTING_de.md) beschreibt den Ablauf, die
Entwicklungsumgebung und die Checkliste für Pull Requests. Sicherheitslücken
bitte wie in [SECURITY_de.md](SECURITY_de.md) beschrieben melden.

## Lizenz

DiggerRouter steht unter der [MIT-Lizenz](LICENSE). Freerouting steht unter
der GPLv3. Die Anforderungen an den Routing-Kern sind aus dem Verhalten von
Freerouting abgeleitet, Code von Freerouting darf aber nicht in dieses
Repository übernommen werden.
