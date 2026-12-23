# digger-board

[English](README.md) | **Deutsch**

Das Platinenmodell von DiggerRouter als eigene Rust-Bibliothek: die
Beschreibung einer Platine und die Fragen, die man ihr stellen kann. Sie
enthält keine Routing- und keine Platzierungslogik, kennt KiCad nicht und
hängt nicht vom Routing-Kern (`digger-core`) ab. Der Routing-Kern baut auf ihr
auf, und andere Werkzeuge können das ebenso, zum Beispiel der
Platzierungs-Kern von DenTiler. Beide lesen dieselbe Platine dann auf dieselbe
Weise und rechnen dieselben Abstände und Verbindungen (Anforderung ARCH-021).

## Was drin ist

| Modul | Inhalt |
| --- | --- |
| [`model`](src/model.rs) | Die Platine als reine Daten, aus JSON gelesen und nach JSON geschrieben: Lagenaufbau, Design Rules, Netzklassen, Netze, Bauteile, Pads, Leiterbahnen, Vias, Kupferflächen, Grafik auf Kupfer, Sperrflächen, Platinenrand |
| [`geom`](src/geom.rs) | Exakte Geometrie auf Ganzzahlen in Nanometern: Punkte, umschließende Rechtecke, Polygone mit Löchern, Abstandsprädikate, Bögen als Linienzüge |
| [`connectivity`](src/connectivity.rs) | Das Kupfer jedes Netzes und was davon elektrisch zusammenhängt, nach dem Ratsnest von KiCad |
| [`status`](src/status.rs) | Je Netz: Endpunkte, verbundene Endpunkte, Länge und Kanten des minimalen Spannbaums (die Linien des Ratsnests), geroutete Länge gesamt und je Lage |
| [`violations`](src/violations.rs) | Stellen, an denen das Kupfer der Platine schon einen Abstand verletzt, gerechnet wie der DRC von KiCad |
| [`error`](src/error.rs) | Was die Bibliothek an einer Platine zurückweist |

Was draußen bleibt: Wegsuche, Kosten, Schieben, Auflösen, Reihenfolge der
Netze, Einstellungen eines Routing-Laufs, die Vorhersage zerteilter
Kupferflächen und das Protokoll zwischen Plugin und Kern. Das liegt in
[`core`](../core). Die Faustregel: Eine Funktion gehört hierher, wenn sie eine
Frage zur Platine beantwortet, wie sie ist, und nicht, wenn sie entscheidet,
was geändert wird.

## Einbinden

Die Bibliothek ist nicht auf crates.io veröffentlicht. Binde sie als
Git-Abhängigkeit auf eines ihrer eigenen Release-Tags ein,
`digger-board/v<Version>`:

```toml
[dependencies]
digger-board = { git = "https://github.com/the78mole/DiggerRouter", tag = "digger-board/v0.1.1" }
```

Cargo findet das Paket über seinen Namen im Repository. Die
[Releases](https://github.com/the78mole/DiggerRouter/releases) mit dem Namen
"digger-board" listen die Versionen, jeweils mit dieser Zeile zum Kopieren.
Innerhalb dieses Repositorys nennt ein Crate des Workspace stattdessen den
Pfad:

```toml
digger-board = { path = "../board" }
```

Die einzigen Abhängigkeiten sind `serde` und `serde_json` (ARCH-023).

## Benutzen

```rust
use digger_board::connectivity;
use digger_board::model::Board;
use digger_board::status::board_status;
use digger_board::violations;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Dasselbe JSON, das das Plugin dem Routing-Kern als "board" übergibt.
    let text = std::fs::read_to_string("board.json")?;
    let board = Board::from_json(&text)?;

    // Wie weit ist jedes Netz geroutet, und wie lang wäre es mindestens?
    for net in board_status(&board, false)?.nets {
        println!(
            "{}: {}/{} Endpunkte, mindestens {:.2} mm, geroutet {:.2} mm",
            net.name,
            net.connected,
            net.endpoints,
            net.min_length as f64 / 1e6,
            net.routed_length as f64 / 1e6
        );
    }

    // Wo verletzt das Kupfer der Platine schon einen Abstand?
    // Die Closure nennt den Abstand der Netzklasse eines Netzes.
    let copper = connectivity::collect(&board)?;
    for v in violations::existing(&board, &copper, |_net| 200_000) {
        println!("{} auf {}: {} zu nah", v.kind, v.layer, v.a.id);
    }

    // Platine ändern und wieder schreiben.
    let mut moved = board.clone();
    moved.tracks.clear();
    std::fs::write("unrouted.json", moved.to_json())?;
    Ok(())
}
```

Eine Platine in JSON braucht nur `layers`, jede Liste darf fehlen:

```json
{"layers": [{"name": "F.Cu"}, {"name": "B.Cu"}],
 "pads": [{"id": "p1", "net": "GND", "component": "R1", "number": "2", "position": [0, 0],
           "shapes": [{"layer": "F.Cu", "polygons": [{"outline":
             [[-500000, -500000], [500000, -500000], [500000, 500000], [-500000, 500000]]}]}]}],
 "tracks": [{"id": "t1", "net": "GND", "layer": "F.Cu",
             "start": [0, 0], "end": [10000000, 0], "width": 250000}]}
```

Das Plugin schreibt genau dieses Format aus einer in KiCad geöffneten Platine:
`read_board` in
[`plugin/diggerrouter/kicad_board.py`](../plugin/diggerrouter/kicad_board.py).
`python tools/compare_cores.py --save-board board.json` speichert es als
Anfrage, deren Feld `board` die Platine ist, ohne ihre Leiterbahnen und Vias.

## Konventionen

- Längen und Koordinaten sind Nanometer als `i64`, wie in KiCad. `y` wächst
  nach unten. Punkte sind in JSON Paare `[x, y]`.
- Entscheidungen über Abstände und Verbindungen werden exakt auf Ganzzahlen
  gerechnet. Kein Prädikat rundet.
- Lagen heißen wie in KiCad (`F.Cu`, `In1.Cu`, ..., `B.Cu`). Wo eine Funktion
  eine Lage als Zahl liefert, ist es der Index in `Board::layers`, oben
  zuerst. Eine Platine hat höchstens 32 Kupferlagen.
- Dieselbe Platine gibt dieselbe Antwort: Nichts ist zufällig, nichts hängt
  von der Uhr oder vom Rechner ab.

## Verträglichkeit

Das Lesen überspringt Felder, die es nicht kennt, und nimmt für fehlende
optionale Felder die Vorgabe. Ein neuerer Schreiber bringt einen älteren Leser
deshalb nicht zum Scheitern. `model::SCHEMA` ist die Version des Formats. Sie
steigt nur, wenn eine für die vorige Version geschriebene Platine nicht mehr
mit derselben Bedeutung gelesen würde (ARCH-022).

## Versionen und Releases

Die Bibliothek hat eine eigene Version, unabhängig vom Plugin (ARCH-025). Sie
ist die `version` in [`Cargo.toml`](Cargo.toml) und wird von Hand erhöht, im
Pull Request, der die Bibliothek ändert:

| Änderung | Solange 0.x | Ab 1.0 |
| --- | --- | --- |
| Schnittstelle oder Format bricht: etwas Öffentliches fällt weg, heißt anders oder bedeutet etwas anderes, `SCHEMA` steigt | mittlere Stelle | erste Stelle |
| Etwas kommt hinzu | letzte Stelle | mittlere Stelle |
| Korrektur oder interne Änderung ohne Wirkung auf die Schnittstelle | letzte Stelle | letzte Stelle |

Nach dem Ändern der Version `cargo build` ausführen, damit `Cargo.lock`
nachzieht.

Der Workflow [`Build`](../.github/workflows/build.yml) erledigt den Rest:

- In jedem Lauf prüft er mit
  [`tools/board_version.py`](../tools/board_version.py), dass die Version
  erhöht wurde, wenn `board/src` oder `board/Cargo.toml` vom neuesten Release
  abweichen. Ein Tag steht deshalb nie für zwei verschiedene Stände. Die
  Anleitung und die Tests dürfen sich ohne neue Version ändern.
- Auf `main` setzt er für eine Version, die noch kein Tag hat, das Tag
  `digger-board/v<Version>` und legt ein Release mit dem Namen
  "digger-board <Version>" und dem gepackten Quelltext an
  (`digger-board-<Version>.crate`). Ein Merge, der die Bibliothek nicht
  berührt, erzeugt kein Release von ihr.

Das Plugin behält seine eigenen Tags `v<Version>`, die mit jedem Push auf
`main` steigen. Sie sagen nichts über die Bibliothek.

## Dokumentation der Schnittstelle

Jeder öffentliche Teil trägt eine Beschreibung, ohne sie scheitert der Build
(ARCH-024). Die erzeugte Dokumentation steht auf der
[Projektseite](https://the78mole.github.io/DiggerRouter/api/digger_board/index.html).
Lokal:

```sh
cargo doc --no-deps -p digger-board --open
```

## Tests

```sh
cargo test -p digger-board
```

[`tests/standalone.rs`](tests/standalone.rs) benutzt die Bibliothek so, wie es
ein zweites Werkzeug täte, ohne den Routing-Kern. Die vielen Tests zu
Konnektivität und Routing-Stand, die über das Protokoll gehen, liegen in
[`core/tests`](../core/tests).
