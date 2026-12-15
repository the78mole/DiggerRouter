# Anforderungen

[English](README.md) | **Deutsch**

Die Anforderungen an DiggerRouter stehen als [StrictDoc](https://github.com/the78mole/strictdoc)-Dokumente
in `req/sdoc`.

| Datei | Inhalt | UIDs |
| --- | --- | --- |
| `01_user_requirements.sdoc` | Was der Nutzer erreichen will | `UR-` |
| `02_architecture.sdoc` | Aufbau des Plugins, unterstützte KiCad-Versionen | `ARCH-` |
| `03_pcb_editor.sdoc` | Knöpfe im PCB-Editor | `PCB-` |
| `04_signal_list.sdoc` | Signallisten-Fenster | `SIG-` |
| `05_routing.sdoc` | Routen, Auflösen, Verbindungsstand, Lagen, Eingriffstiefe, Rückgängig und Abbruch | `RTE-` |
| `06_proposals.sdoc` | Vorschläge ohne Themendokument, noch nicht bestätigt (derzeit leer) | `VOR-` |
| `07_routing_core.sdoc` | Verhalten des Routing-Kerns im Detail, abgeleitet aus Freerouting | `RK-` |
| `09_deployment.sdoc` | Paket und Repository für den Plugin-Manager, Projektseite auf GitHub Pages | `BER-` |
| `grammar.sgra` | Gemeinsame Grammatik aller Dokumente | |

Jede Systemanforderung verweist mit einer `Parent`-Relation auf die
Nutzeranforderung, aus der sie folgt.

Das Feld `STATUS` zeigt den Stand einer Anforderung: `Proposed`, `Agreed`,
`Implemented` oder `Verified`. `Implemented` heißt, dass der Code auf `main` die ganze Aussage
erfüllt, `Verified`, dass ein automatischer Test sie nachweist. Jeder Pull Request zieht den
Status der Anforderungen nach, die er betrifft (siehe [CONTRIBUTING_de.md](../CONTRIBUTING_de.md#anforderungen)). Das Feld `MILESTONE` hat den Wert `Base`, wenn eine Anforderung
zum ersten Umfang gehört, und `Later`, wenn sie bewusst später kommt. `KiCad 11` kennzeichnet
Anforderungen, die eine Schnittstelle brauchen, die es erst ab KiCad 11 gibt. Jede Anforderung trägt den Wert ausdrücklich, damit die
Auswahl-Statistik sie zählt. Das Feld `ORIGIN` nennt die Quelle, aus der eine
Anforderung abgeleitet ist. Ein bestätigter Vorschlag aus
`06_proposals.sdoc` wandert mit neuer UID in das Dokument seines
Themengebiets.

## Sprachen

Die Hauptsprache der Anforderungen ist Englisch. Jede Anforderung behält ihre
deutsche Fassung in einem `COMMENT`, der mit `[DE]` beginnt: in der ersten
Zeile der Titel, danach die Aussage, danach `Begründung:`, `Herkunft:` und
`Kommentar:`, wo es sie gibt. Textknoten behalten ihre deutsche Fassung auf
dieselbe Weise. Andere Kommentare, zum Beispiel Anmerkungen mit `[Claude]`
oder aus einem Review, sind eigene `COMMENT`-Felder auf Englisch.

Wer den englischen Text einer Anforderung ändert, zieht den `[DE]`-Kommentar
im selben Pull Request nach.

## HTML erzeugen

StrictDoc kommt aus dem Fork `the78mole/strictdoc`. `req/requirements.txt`
legt den Commit des Branch `integration/all-features` fest. Der Branch vereint
`STATIC_EDITING`, den Single-File-Export und `CHOICE_STATISTICS_SCREEN`. Die Befehle laufen im Wurzelverzeichnis des Repos. Dort
liegt die Konfiguration `strictdoc_config.py`.

```sh
pip install -r req/requirements.txt
strictdoc export . --output-dir output
```

Der Export liegt danach in `output/html/index.html`.

## Veröffentlichung

Der Workflow `Build` veröffentlicht den Export an zwei Stellen:

- **GitHub Pages:** Jeder Push auf `main` veröffentlicht den HTML-Export unter
  <https://the78mole.github.io/DiggerRouter/anforderungen/>. Die
  [Übersichtsseite](https://the78mole.github.io/DiggerRouter/) davor zeigt den
  Stand der Umsetzung und den Anteil der Anforderungen mit Verweis im Code.
- **Release:** Jeder Push auf `main` ergibt ein Release. Es erhält die Datei
  `DiggerRouter-Anforderungen-<tag>.html`. Sie enthält den gesamten Export in
  einer Datei. Mermaid, MathJax und PlantUML lädt sie vom CDN.

Bei einem Pull Request hängt der Export als Artefakt `anforderungen-html` am
Lauf.

Die Datei für ein Release entsteht lokal so:

```sh
strictdoc export . --output-dir output --formats html-single --html-single-libraries cdn
```

Sie liegt danach in `output/html-single/DiggerRouter.html`.

## Anforderungen im Browser ändern

Das Feature `STATIC_EDITING` ist eingeschaltet. Leser des HTML-Exports ändern
Anforderungen direkt im Browser, ohne Server:

1. Im Dokument auf den Bearbeiten-Knopf eines Knotens klicken, Felder ändern
   und speichern.
2. Unten rechts den Namen eintragen und "Export changes as JSON" wählen.
3. Die JSON-Datei auf GitHub im Ordner `changes/` hochladen ("Add file",
   "Upload files") und dabei einen neuen Branch `changes/<name>` anlegen.

Der Workflow `StrictDoc` wendet die Datei auf die SDoc-Dateien an, löscht sie
aus dem Branch und öffnet einen Pull Request. Der Pull Request nennt das
Ergebnis je Knoten. Bei einem Konflikt bleibt der betroffene Knoten
unverändert. Der Workflow `Build` startet für diesen Pull Request nicht von
selbst. Er lässt sich unter "Actions", "Build", "Run workflow" für den Branch
starten.

Der Workflow braucht die Einstellung "Allow GitHub Actions to create and
approve pull requests" unter "Settings", "Actions", "General".

Lokal geht es so:

```sh
strictdoc apply-changes . strictdoc-changes-<name>-<zeit>.json --dry-run
strictdoc apply-changes . strictdoc-changes-<name>-<zeit>.json
```

Alle Knoten haben eine MID in der Quelldatei und sind damit änderbar. Neue
Knoten erhalten ihre MID mit `strictdoc format .`.

Die Dokumente nutzen kein `[DOCUMENT_FROM_FILE]`. Der statische Editor kann
Knoten aus eingebundenen Dokumenten nicht ändern.

## Neue Anforderung anlegen

1. Die Anforderung mit der nächsten freien UID auf Englisch in das passende
   Dokument schreiben, mit einem `[DE]`-Kommentar für die deutsche Fassung.
2. `strictdoc format .` ausführen. Der Befehl ergänzt die MID.
3. `strictdoc export . --output-dir output` ausführen. Der Befehl bricht bei
   unbekannten UIDs in Relationen und Links ab.
