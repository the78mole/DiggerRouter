# digger-board

**English** | [Deutsch](README_de.md)

The board model of DiggerRouter as a Rust library of its own: the description
of a PCB and the questions one can ask it. It holds no routing and no
placement logic, does not know KiCad and does not depend on the routing core
(`digger-core`). The routing core builds on it, and other tools can do the
same, for example the placement core of DenTiler. Both then read the same
board in the same way and compute the same clearances and connections
(requirement ARCH-021).

## What is inside

| Module | Content |
| --- | --- |
| [`model`](src/model.rs) | The board as plain data, read from and written to JSON: stackup, design rules, net classes, nets, components, pads, tracks, vias, copper zones, graphics on copper, keepout areas, board edge |
| [`geom`](src/geom.rs) | Exact geometry on integers in nanometres: points, bounding boxes, polygons with holes, distance predicates, arcs as polylines |
| [`connectivity`](src/connectivity.rs) | The copper of every net and which of it is electrically connected, following the ratsnest of KiCad |
| [`status`](src/status.rs) | Per net: endpoints, connected endpoints, length and edges of the minimum spanning tree (the lines of the ratsnest), routed length in total and per layer |
| [`violations`](src/violations.rs) | Places where the copper of the board already violates a clearance, computed like the DRC of KiCad |
| [`error`](src/error.rs) | What the library rejects in a board |

What stays outside: path search, costs, shoving, ripping up, the order of the
nets, the options of a routing run, the prediction of split copper zones and
the protocol between plugin and core. They are in [`core`](../core). The rule
of thumb: a function belongs here if it answers a question about the board as
it is, and not if it decides what to change.

## Including it

The library is not published on crates.io. Take it as a Git dependency pinned
to one of its own release tags, `digger-board/v<version>`:

```toml
[dependencies]
digger-board = { git = "https://github.com/the78mole/DiggerRouter", tag = "digger-board/v0.1.1" }
```

Cargo finds the package by its name in the repository. The
[releases](https://github.com/the78mole/DiggerRouter/releases) named
"digger-board" list the versions, each with this line ready to copy. Within
this repository, a crate of the workspace names the path instead:

```toml
digger-board = { path = "../board" }
```

The only dependencies are `serde` and `serde_json` (ARCH-023).

## Using it

```rust
use digger_board::connectivity;
use digger_board::model::Board;
use digger_board::status::board_status;
use digger_board::violations;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // The same JSON that the plugin passes to the routing core as "board".
    let text = std::fs::read_to_string("board.json")?;
    let board = Board::from_json(&text)?;

    // How far is every net routed, and how long would it be at least?
    for net in board_status(&board, false)?.nets {
        println!(
            "{}: {}/{} endpoints, at least {:.2} mm, routed {:.2} mm",
            net.name,
            net.connected,
            net.endpoints,
            net.min_length as f64 / 1e6,
            net.routed_length as f64 / 1e6
        );
    }

    // Where does the copper of the board already violate a clearance?
    // The closure names the clearance of the net class of a net.
    let copper = connectivity::collect(&board)?;
    for v in violations::existing(&board, &copper, |_net| 200_000) {
        println!("{} on {}: {} too close", v.kind, v.layer, v.a.id);
    }

    // Change the board and write it again.
    let mut moved = board.clone();
    moved.tracks.clear();
    std::fs::write("unrouted.json", moved.to_json())?;
    Ok(())
}
```

A board in JSON needs only `layers`, every list may be missing:

```json
{"layers": [{"name": "F.Cu"}, {"name": "B.Cu"}],
 "pads": [{"id": "p1", "net": "GND", "component": "R1", "number": "2", "position": [0, 0],
           "shapes": [{"layer": "F.Cu", "polygons": [{"outline":
             [[-500000, -500000], [500000, -500000], [500000, 500000], [-500000, 500000]]}]}]}],
 "tracks": [{"id": "t1", "net": "GND", "layer": "F.Cu",
             "start": [0, 0], "end": [10000000, 0], "width": 250000}]}
```

The plugin writes exactly this format from a board that is open in KiCad:
`read_board` in
[`plugin/diggerrouter/kicad_board.py`](../plugin/diggerrouter/kicad_board.py).
`python tools/compare_cores.py --save-board board.json` stores it as a request
whose field `board` is the board, without its tracks and vias.

## Conventions

- Lengths and coordinates are nanometres as `i64`, as in KiCad. `y` grows
  downwards. Points are pairs `[x, y]` in JSON.
- Decisions about clearances and connections are computed exactly on integers.
  No predicate rounds.
- Layers are named as in KiCad (`F.Cu`, `In1.Cu`, ..., `B.Cu`). Where a
  function returns a layer as a number, it is the index into `Board::layers`,
  top first. A board has at most 32 copper layers.
- The same board gives the same answer: nothing is random, nothing depends on
  the clock or on the machine.

## Compatibility

Reading skips fields it does not know and takes the default for optional
fields that are missing. A newer writer therefore does not break an older
reader. `model::SCHEMA` is the version of the format. It rises only if a board
written for the previous version would no longer be read with the same meaning
(ARCH-022).

## Versions and releases

The library has a version of its own, independent of the plugin (ARCH-025).
It is the `version` in [`Cargo.toml`](Cargo.toml) and is raised by hand, in
the pull request that changes the library:

| Change | While at 0.x | From 1.0 on |
| --- | --- | --- |
| The interface or the format breaks: something public is removed, renamed or means something else, `SCHEMA` rises | middle digit | first digit |
| Something is added | last digit | middle digit |
| Fix or internal change without an effect on the interface | last digit | last digit |

After changing the version, run `cargo build` so that `Cargo.lock` follows.

The workflow [`Build`](../.github/workflows/build.yml) does the rest:

- In every run it checks with
  [`tools/board_version.py`](../tools/board_version.py) that the version was
  raised if `board/src` or `board/Cargo.toml` differ from the newest release.
  A tag therefore never stands for two different states. The guide and the
  tests may change without a new version.
- On `main` it sets the tag `digger-board/v<version>` for a version that has
  no tag yet and creates a release named "digger-board <version>" with the
  packed source (`digger-board-<version>.crate`). A merge that does not touch
  the library creates no release of it.

The plugin keeps its own tags `v<version>`, which rise with every push to
`main`. They say nothing about the library.

## Documentation of the interface

Every public part carries a description, the build fails without one
(ARCH-024). The generated documentation is on the
[project page](https://the78mole.github.io/DiggerRouter/api/digger_board/index.html).
Locally:

```sh
cargo doc --no-deps -p digger-board --open
```

## Tests

```sh
cargo test -p digger-board
```

[`tests/standalone.rs`](tests/standalone.rs) uses the library the way a second
tool would, without the routing core. The many tests of connectivity and
routing state that go through the protocol are in [`core/tests`](../core/tests).
