# Mitmachen bei DiggerRouter

[English](CONTRIBUTING.md) | **Deutsch**

Danke für dein Interesse! Fehlerberichte, Wünsche und Pull Requests sind
willkommen.

## Bevor du anfängst

- Lies die [Anforderungen](https://the78mole.github.io/DiggerRouter/anforderungen/). Sie
  beschreiben, was DiggerRouter können soll. Das Feld `MILESTONE` zeigt, was
  zum ersten Umfang gehört (`Base`), was bewusst später kommt (`Later`) und
  was erst mit KiCad 11 möglich wird (`KiCad 11`).
  Vielleicht ist deine Idee dort schon geplant.
- Eröffne für alles, was über eine Kleinigkeit hinausgeht, zuerst ein
  [Issue](https://github.com/the78mole/DiggerRouter/issues) oder eine
  [Diskussion](https://github.com/the78mole/DiggerRouter/discussions). So
  einigen wir uns auf den Weg, bevor du Zeit investierst.
- Halte jeden Pull Request bei einem Ergebnis, das sich in einem Stück prüfen
  lässt. Trenne Routing-Kern, Oberfläche, Anforderungen und Infrastruktur in
  eine kurze Folge von Pull Requests, wenn sie nicht zusammengehören.
- Die Hauptsprache des Projekts ist Englisch: Anforderungen, Dokumentation,
  Commit-Nachrichten, Pull Requests und neue Kommentare im Code. Bezeichner
  im Code sind englisch. Die Dokumente gibt es auch auf Deutsch (`*_de.md`),
  siehe [Sprachen](#sprachen). Issues und Pull Requests auf Deutsch sind in
  Ordnung.

## Sprachen

- **Dokumente.** Maßgeblich ist die englische Datei (`README.md`,
  `CONTRIBUTING.md`, `SECURITY.md`, `req/README.md`). Die deutsche Fassung
  liegt mit der Endung `_de` daneben. Beide verweisen in ihren ersten Zeilen
  aufeinander. Änderst du eine, dann ändere die andere im selben Pull
  Request.
- **Anforderungen.** Titel, Aussage, Begründung und Kommentare sind englisch.
  Jede Anforderung hat einen Kommentar, der mit `[DE]` beginnt und die
  deutsche Fassung enthält: in der ersten Zeile den Titel, danach die
  Aussage, danach `Begründung:`, `Herkunft:` und `Kommentar:`, wo es sie
  gibt. Änderst du den englischen Text, dann zieh den `[DE]`-Kommentar nach.
- **Code.** Kommentare, Docstrings, Fehlermeldungen des Routing-Kerns und der
  Werkzeuge sowie Namen und Meldungen in den Workflows sind englisch. Die
  Namen der vorhandenen Python-Tests und einige Testdaten (Namen von Netzen
  und Regeln) sind deutsch. Lass sie, wie sie sind, solange du den Code nicht
  ohnehin anfasst, und schreibe neue auf Englisch.
- **Texte der Bedienoberfläche.** Schreibe den Text im Code auf Englisch und
  gib ihn durch `tr` aus `plugin/diggerrouter/i18n.py`, Werte als benannte
  Platzhalter: `tr("Routing {count} nets …", count=3)`. Nimm `N_` für Texte in
  Konstanten und `tr` dort, wo sie angezeigt werden. Trag den deutschen Text
  in `plugin/diggerrouter/locale_de.py` ein, der englische Text ist der
  Schlüssel. `tests/test_i18n.py` schlägt fehl, wenn eine Übersetzung fehlt,
  übrig ist oder andere Platzhalter hat. Die meisten älteren Tests vergleichen
  deutsche Texte, deshalb schaltet `tests/conftest.py` die Tests auf Deutsch.

## Branches und Pull Requests

- Zweige von aktuellem `main` ab, nicht von einem Release-Tag.
- Baut ein Pull Request auf einem anderen auf, nenne die Reihenfolge und öffne
  den zweiten erst, wenn der erste gemergt ist. Mehrere Pull Requests, die
  dieselben ungemergten Commits enthalten, lassen sich nicht einzeln prüfen.
- Pull Requests werden per Squash gemergt. Der Titel des Pull Requests wird
  damit zur Commit-Nachricht auf `main`, und aus ihr berechnet der Workflow
  die nächste Version (siehe
  [Versionen und Releases](README_de.md#versionen-und-releases)). Der Titel folgt
  deshalb den Conventional Commits, zum Beispiel
  `feat: exclude layers from routing` oder
  `fix(core): prevent a via in a pad of the same net`. `feat:` erhöht die
  mittlere Stelle, `!:` die erste, alles andere die letzte.
- Jeder Merge auf `main` geht ohne weiteren Schritt in ein Release, das der
  Plugin-Manager von KiCad den Nutzern anbietet. Folgen mehrere Merges dicht
  aufeinander, können sie in einem gemeinsamen Release landen. `main` muss
  deshalb immer benutzbar sein.
- Lass bei einem Pull Request aus einem Fork **Allow edits by maintainers**
  eingeschaltet.

## Entwicklungsumgebung

Du brauchst Rust (stable) und Python 3.

```sh
pip install -r requirements-dev.txt
cargo test
cargo build
pytest tests
```

Die Python-Tests des Protokolls starten den gebauten Kern, deshalb steht
`cargo build` vor `pytest`. Die Tests des Fensters brauchen wxPython. Unter
Linux kommt es aus der Distribution und läuft mit deren Python, hier für
Debian, Ubuntu und Mint:

```sh
sudo apt-get install --no-install-recommends python3-wxgtk4.0 python3-pytest xvfb
xvfb-run -a /usr/bin/python3 -m pytest tests/test_signal_window.py
```

Die Tests in `tests/test_kicad_python.py` prüfen, was das Plugin an die
IPC-API übergibt. Sie brauchen kicad-python und werden ohne es übersprungen:

```sh
pip install "$(grep '^kicad-python==' plugin/requirements.txt)"
pytest tests/test_kicad_python.py
```

Für die Arbeit an den Anforderungen:

```sh
pip install -r req/requirements.txt
strictdoc export . --output-dir output
```

Das [README](README_de.md) beschreibt den Aufbau des Repositorys, das Protokoll
zwischen Plugin und Kern und wie du ein Paket für den Plugin-Manager baust.
Für die Entwicklung ohne Paket zeigt die Umgebungsvariable
`DIGGERROUTER_CORE` auf einen selbst gebauten Kern.

## Aufbau, an den sich Änderungen halten

- **Der Routing-Kern kennt KiCad nicht.** Er liest eine JSON-Anfrage von der
  Standardeingabe und antwortet mit JSON. Alles, was mit der IPC-API spricht,
  gehört in das Python-Plugin.
- **Der Kern rechnet in Nanometern mit exakter Ganzzahl-Geometrie.** Keine
  Gleitkommazahlen für Entscheidungen über Abstände oder Verbindungen.
- **Das Platinenmodell ist eine eigene Bibliothek.** [`board`](board)
  beschreibt die Platine und beantwortet Fragen zu ihr: Datenmodell,
  Geometrie, Konnektivität, Routing-Stand. Sie darf nicht vom Kern abhängen
  und enthält keine Routing- und keine Platzierungslogik. Andere Werkzeuge
  bauen darauf auf, deshalb braucht jeder öffentliche Teil eine Beschreibung
  (ohne sie scheitert der Build), und eine Änderung an ihrer Schnittstelle
  ist auch für sie eine Änderung. Sie hat eine eigene Version: Ein Pull
  Request, der `board/src` ändert, erhöht `version` in `board/Cargo.toml`
  (sonst scheitert der Workflow). Siehe
  [`board/README_de.md`](board/README_de.md).
- **Das Protokoll ist eine Schnittstelle.** Eine Änderung an
  [`core/src/protocol.rs`](core/src/protocol.rs) oder
  [`board/src/model.rs`](board/src/model.rs) braucht die passende Änderung im
  Plugin und in den Tests im selben Pull Request.
- **Logik ohne Oberfläche bleibt ohne Oberfläche.** Sortierung, Filter und
  Texte der Signalliste stehen in `signal_list.py` und sind ohne wxPython
  testbar. Das Fenster selbst nutzt wxPython wie KiCad.
- **Jede Aktion ist ein Undo-Schritt in KiCad.**

## Anforderungen

Die Anforderungen stehen als StrictDoc-Dokumente in [`req/sdoc`](req/sdoc),
[`req/README_de.md`](req/README_de.md) beschreibt Aufbau, Export und das Ändern im
Browser.

- Nenne im Pull Request die UIDs der Anforderungen, die er umsetzt oder
  berührt (zum Beispiel `RK-030`, `SIG-004`).
- **Pflege den `STATUS` der betroffenen Anforderungen im selben Pull
  Request.** Die
  [Statistik](https://the78mole.github.io/DiggerRouter/anforderungen/choice_statistics.html)
  zeigt sonst einen Stand, der nicht zum Code passt.
  - `Implemented`: Der Code auf `main` erfüllt nach dem Merge die ganze Aussage.
    Ist nur ein Teil erfüllt, bleibt die Anforderung `Agreed`, und der
    Pull Request nennt, was fehlt.
  - `Verified`: Ein automatischer Test im Repository weist die Aussage
    nach. Nenne den Test im Pull Request.
  - Erfüllt eine Änderung eine Anforderung nicht mehr, geht der Status
    zurück auf `Agreed`.
- **Verknüpfe Code und Tests mit den Anforderungen**, und zwar mit einem
  `@relation`-Marker von StrictDoc im Kommentar. Eine UID nur im Fließtext
  eines Kommentars reicht nicht: Erst der Marker lässt die Stelle im Export
  bei der Anforderung erscheinen (Zeile `RELATIONS (File)`) und umgekehrt.
  - Funktion, Methode, Test, in Rust auch Struktur, Feld und Variante: im
    Doc-Kommentar (`///`) oder Docstring
    `@relation(RK-030, SIG-004, scope=function)`.
  - Python-Klasse: im Docstring `@relation(SIG-015, scope=class)`.
  - Ganze Datei: im Kopfkommentar (`//!`) oder im Docstring des Moduls
    `@relation(RTE-040, scope=file)`.
  - Einzelne Konstante oder einzelnes Attribut in Python: als letzte
    Kommentarzeile davor `# @relation(RK-002, scope=line)`. Die Zeile
    beginnt mit `# `, nicht mit `#:`, sonst erkennt StrictDoc den Marker
    nicht.
  - `scope=line` gilt nur für die eine Zeile nach dem Marker. Gehören mehrere
    Zeilen dazu (mehrzeiliger Wert, mehrere Konstanten oder Methoden), dann
    klammere sie mit `# @relation(RK-091, scope=range_start)` davor und
    `# @relation(RK-091, scope=range_end)` danach.
  - Mehrere UIDs stehen durch Komma und Leerzeichen getrennt in einem Marker.
    Bereiche wie "RTE-020 bis RTE-023" schreibst du aus.
  - Ein Test verweist auf die Anforderung, die er nachweist.
- Verhalten, das keine Anforderung deckt, braucht zuerst eine Anforderung.
  Neue Anforderungen beginnen mit dem Status `Proposed`. Bist du unsicher, in
  welches Dokument sie gehört, nimm `06_proposals.sdoc`.
- Ändere die Aussage einer abgestimmten Anforderung nicht nebenbei. Schlage
  die neue Formulierung im Pull Request vor und begründe sie.
- Führe nach Änderungen an den Anforderungen oder an den Markern
  `strictdoc format .` und `strictdoc export . --output-dir output` aus. Der
  Export bricht bei unbekannten UIDs ab, auch bei solchen in einem
  `@relation`-Marker.

## Prüfen mit KiCad

Geprüft wird vorwiegend mit KiCad 10. KiCad 9 soll weiter funktionieren,
solange das wenig zusätzlichen Code kostet.

- Schalte in den Einstellungen von KiCad unter **Plugins** die Option
  **KiCad-API aktivieren** ein.
- Die Beispielplatinen von KiCad sind die Messlatte, allen voran
  `pic_programmer`. Nach dem Routen darf der DRC von KiCad für die neuen
  Leiterbahnen keinen Abstandsfehler melden.
- [`tools/compare_connectivity.py`](tools/compare_connectivity.py) vergleicht
  den Routing-Stand des Kerns mit einer laufenden KiCad-Instanz. Lass es
  laufen, wenn du etwas an der Verbindungsprüfung änderst.
- [`tools/compare_cores.py`](tools/compare_cores.py) vergleicht die Antworten
  zweier Fassungen des Kerns Byte für Byte, ohne KiCad:
  `python tools/compare_cores.py --base origin/main`. Lass es laufen, wenn du
  den Kern umbaust und sich das Routing-Ergebnis nicht ändern soll.
- **Ein Pull Request, der das Routing-Ergebnis verändert, zeigt in der
  Beschreibung einen Screenshot des neu gerouteten `pic_programmer`.** Räume
  die Platine leer, route sie neu und lege das Bild nach `docs/`.
- Testdaten für alles, was eine Platine liest, sollen aus echter Ausgabe von
  KiCad stammen. Von Hand geschriebene Testdaten übersehen, was KiCad
  tatsächlich liefert.

Du brauchst nicht jedes Betriebssystem und jede KiCad-Version. Nenne im Pull
Request, womit du geprüft hast und was du nicht prüfen konntest.

## Checkliste für den Pull Request

Das sind die Befehle, die auch der Workflow ausführt. Laufen sie lokal durch,
sollte der Workflow grün sein:

- `cargo test --locked` läuft durch, samt dem Beispiel in der Dokumentation
  von `digger-board`
- `cargo build --locked` und danach `pytest tests` laufen durch
- bei Änderungen am Fenster:
  `xvfb-run -a /usr/bin/python3 -m pytest tests/test_signal_window.py`
- bei Änderungen an den Anforderungen oder an `@relation`-Markern:
  `strictdoc export . --output-dir output`

Der Workflow prüft sie noch nicht, erwartet werden sie trotzdem:

- `cargo fmt --all -- --check` ist sauber
- `cargo clippy --workspace --locked --all-targets -- -D warnings` ist sauber

Außerdem:

- Neues Verhalten und neue Fehlerfälle haben Tests.
- Das README ist angepasst, wenn sich das Verhalten für Nutzer ändert, in
  beiden Sprachen.
- Der Diff enthält nur die Arbeit dieses Pull Requests: keine Build-Ausgaben
  (`target/`, `dist/`, `output/`), keine persönlichen Einstellungen, kein
  Aufräumen nebenbei.
- Die Versionsnummer änderst du nicht von Hand. Sie entsteht beim Bauen.

Erster Pull Request aus einem Fork? Der Workflow wartet dann unter Umständen
auf eine Freigabe. Das ist eine Einstellung von GitHub für neue Mitwirkende
und kein Fehler von dir.

## Lizenz der Beiträge

DiggerRouter steht unter der [MIT-Lizenz](LICENSE), und Beiträge stehen
ebenfalls unter ihr ("inbound = outbound"). Es gibt keine
Beitragsvereinbarung (CLA). Das Urheberrecht an deinem Beitrag bleibt bei dir.

Mit einem Beitrag bestätigst du, dass du ihn unter der MIT-Lizenz einreichen
darfst. **Übernimm keinen Code aus Freerouting** (GPLv3) oder aus einer
anderen Quelle, deren Lizenz nicht zur MIT-Lizenz passt. Die Anforderungen an
den Routing-Kern sind aus dem Verhalten von Freerouting abgeleitet. Das
Verhalten nachzubauen ist in Ordnung, den Code zu übersetzen oder
abzuschreiben nicht.

## Sicherheitslücken

Melde Sicherheitslücken nicht als öffentliches Issue, sondern wie in
[SECURITY_de.md](SECURITY_de.md) beschrieben.
