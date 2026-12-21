//! The board library used on its own, as a second tool would use it: without
//! the routing core and without its protocol (ARCH-021).
//!
//! @relation(ARCH-021, scope=file)

use std::collections::BTreeSet;

use digger_board::connectivity;
use digger_board::geom::Pt;
use digger_board::model::Board;
use digger_board::status::{board_status, spanning_tree_length, RoutingState};
use digger_board::violations;

const MM: i64 = 1_000_000;

/// SMD pad of 1 mm x 1 mm on F.Cu.
fn pad(id: &str, net: &str, x: i64, y: i64) -> String {
    let h = MM / 2;
    format!(
        r#"{{"id": "{id}", "net": "{net}", "component": "U1", "number": "{id}",
            "position": [{x}, {y}], "shapes": [{{"layer": "F.Cu", "polygons": [{{"outline":
            [[{}, {}], [{}, {}], [{}, {}], [{}, {}]]}}]}}]}}"#,
        x - h,
        y - h,
        x + h,
        y - h,
        x + h,
        y + h,
        x - h,
        y + h
    )
}

/// Three pads of the net `A` in a row, 10 mm apart, the first two connected
/// by a track, and one pad of the net `B` at `b_x`.
fn sample(b_x: i64) -> String {
    format!(
        r#"{{"layers": [{{"name": "F.Cu"}}, {{"name": "B.Cu"}}],
            "pads": [{}, {}, {}, {}],
            "tracks": [{{"id": "t1", "net": "A", "layer": "F.Cu", "start": [0, 0],
                         "end": [{}, 0], "width": 250000}}]}}"#,
        pad("1", "A", 0, 0),
        pad("2", "A", 10 * MM, 0),
        pad("3", "A", 20 * MM, 0),
        pad("4", "B", b_x, 5 * MM),
        10 * MM
    )
}

/// @relation(ARCH-021, RTE-012, scope=function)
#[test]
fn routing_state_without_the_routing_core() {
    let board = Board::from_json(&sample(0)).unwrap();
    let status = board_status(&board, true).unwrap();
    let names: Vec<&str> = status.nets.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["A", "B"]);

    let a = &status.nets[0];
    assert_eq!((a.connected, a.endpoints, a.groups), (2, 3, 2));
    assert_eq!(a.state, RoutingState::Partial);
    assert_eq!(a.min_length, 20 * MM);
    assert_eq!(a.routed_length, 10 * MM);
    assert_eq!(a.tracks, 1);
    let islands = a.islands.as_ref().unwrap();
    assert_eq!(islands.len(), 2);

    let b = &status.nets[1];
    assert_eq!(b.state, RoutingState::Single);
}

/// @relation(ARCH-021, scope=function)
#[test]
fn a_board_survives_writing_and_reading() {
    let board = Board::from_json(&sample(0)).unwrap();
    let text = board.to_json();
    let again = Board::from_json(&text).unwrap();
    assert_eq!(again.to_json(), text);
    assert_eq!(again.pads.len(), 4);
    assert_eq!(again.tracks[0].end, Pt::new(10 * MM, 0));
    assert_eq!(again.layers[1].name, "B.Cu");
}

/// A newer writer may add fields. An older reader skips them and reads the
/// rest unchanged (ARCH-022).
///
/// @relation(ARCH-009, ARCH-022, scope=function)
#[test]
fn unknown_fields_are_skipped_and_missing_lists_are_empty() {
    let board = Board::from_json(
        r#"{"layers": [{"name": "F.Cu", "material": "copper"}], "from_the_future": {"x": 1},
            "tracks": [{"id": "t", "layer": "F.Cu", "start": [0, 0], "end": [1, 1], "width": 5,
                        "teardrop": true}]}"#,
    )
    .unwrap();
    assert_eq!(board.tracks.len(), 1);
    assert_eq!(board.tracks[0].net, "");
    assert!(board.pads.is_empty() && board.vias.is_empty() && board.zones.is_empty());
    // The defaults of KiCad for the rules of the board.
    assert_eq!(board.rules.min_copper_edge_clearance, 500_000);
    assert!(board_status(&board, false).unwrap().nets.is_empty());
}

/// @relation(ARCH-021, scope=function)
#[test]
fn a_board_that_is_no_json_is_an_error_with_its_place() {
    let error = Board::from_json(r#"{"layers": [{"name": 7}]}"#).unwrap_err();
    assert!(error.to_string().contains("line 1"), "{error}");
    assert!(Board::from_json("{}").is_err(), "layers are required");
}

/// @relation(ARCH-021, RK-074, scope=function)
#[test]
fn clearance_violations_without_the_routing_core() {
    // The pad of B lies 5 mm below the track of A: far enough for 0.2 mm.
    let clearance = |_: &str| 200_000;
    let far = Board::from_json(&sample(5 * MM)).unwrap();
    let copper = connectivity::collect(&far).unwrap();
    assert!(violations::existing(&far, &copper, clearance).is_empty());

    // With 4.4 mm clearance the pad (edge 4.5 mm below the centre line, the
    // track 0.125 mm wide to each side) is too close.
    let found = violations::existing(&far, &copper, |_| 4_400_000);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, "clearance");
    assert_eq!(found[0].layer, "F.Cu");
    let nets: BTreeSet<&str> = [
        found[0].a.net.as_str(),
        found[0].b.as_ref().unwrap().net.as_str(),
    ]
    .into();
    assert_eq!(nets, BTreeSet::from(["A", "B"]));
}

/// @relation(ARCH-021, scope=function)
#[test]
fn spanning_tree_is_the_shortest_connection_of_all_points() {
    let points = [
        Pt::new(0, 0),
        Pt::new(3 * MM, 4 * MM),
        Pt::new(3 * MM, 0),
        Pt::new(0, 0),
    ];
    // 3 mm along the bottom, 4 mm up, and nothing for the repeated point.
    assert_eq!(spanning_tree_length(&points), 7.0 * MM as f64);
    assert_eq!(spanning_tree_length(&points[..1]), 0.0);
}

/// The library must not depend on the routing core, and it gets by with
/// serde for reading and writing (ARCH-021, ARCH-023).
///
/// @relation(ARCH-021, ARCH-023, scope=function)
#[test]
fn the_library_depends_only_on_serde() {
    let manifest = include_str!("../Cargo.toml");
    // Both ways to write the table count: `[dependencies]` with one line per
    // library as in the repository, and `[dependencies.<name>]` as Cargo
    // rewrites the manifest when it packs the library.
    let mut names: BTreeSet<&str> = BTreeSet::new();
    let mut in_table = false;
    for line in manifest.lines().map(str::trim) {
        if let Some(header) = line.strip_prefix('[') {
            let header = header.trim_end_matches(']');
            in_table = header == "dependencies";
            if let Some(name) = header.strip_prefix("dependencies.") {
                names.insert(name);
            }
        } else if in_table && !line.is_empty() && !line.starts_with('#') {
            names.insert(line.split('=').next().unwrap().trim());
        }
    }
    assert_eq!(names, BTreeSet::from(["serde", "serde_json"]));
    assert!(!manifest.contains("digger-core"));

    for source in [
        include_str!("../src/lib.rs"),
        include_str!("../src/model.rs"),
        include_str!("../src/geom.rs"),
        include_str!("../src/error.rs"),
        include_str!("../src/connectivity.rs"),
        include_str!("../src/status.rs"),
        include_str!("../src/violations.rs"),
    ] {
        assert!(!source.contains("digger_core"));
    }
}
