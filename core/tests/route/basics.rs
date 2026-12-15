//! Routing one connection: clearances, vias, existing copper, widths and
//! messages.

use super::common::{
    assert_clear, board, connected_after, crossed_headers, length, pad, pad_ring, point,
    point_segment, record, rect, route, segment_ring, tht, track, walled, CLEARANCE, MM, VIA,
    WIDTH,
};
use digger_core::protocol::handle;
use serde_json::{json, Value};

/// @relation(RTE-001, scope=function)
#[test]
fn straight_connection_is_one_track() {
    let b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "F.Cu"),
        ],
        vec![],
    );
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(result["nets"][0]["tracks"], 1);
    let tracks = result["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0]["width"], WIDTH);
    assert_eq!(tracks[0]["layer"], "F.Cu");
    assert_eq!(tracks[0]["net"], "A");
    assert_eq!(length(&result), (10 * MM) as f64);
    assert_eq!(result["vias"].as_array().unwrap().len(), 0);
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
}

/// @relation(RK-001, scope=function)
#[test]
fn free_position_needs_no_grid() {
    // RK-001: odd coordinates, diagonal to each other.
    let b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 123_457, 77, "F.Cu"),
            pad("R2.1", "A", 7_654_321, 3_210_987, "F.Cu"),
        ],
        vec![],
    );
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
    // Only 45° steps.
    for t in result["tracks"].as_array().unwrap() {
        let (a, e) = (point(&t["start"]), point(&t["end"]));
        let (dx, dy) = ((a.0 - e.0).abs(), (a.1 - e.1).abs());
        assert!(dx == 0.0 || dy == 0.0 || dx == dy, "{t}");
    }
    // Shortest path in 45° steps, at most one bend.
    assert!(result["tracks"].as_array().unwrap().len() <= 2);
}

/// @relation(RK-012, scope=function)
#[test]
fn detour_keeps_clearance() {
    let b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "F.Cu"),
            pad("R3.1", "B", 5 * MM, 0, "F.Cu"),
        ],
        vec![track("t1", "B", "F.Cu", (5 * MM, -3 * MM), (5 * MM, 0))],
    );
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    assert!(result["tracks"].as_array().unwrap().len() > 1);
    assert_eq!(result["vias"].as_array().unwrap().len(), 0, "RK-012");
    assert_clear(&b, &result);
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
    // The path leads closely around the pad, not far outside.
    assert!(length(&result) < (11 * MM) as f64, "{}", length(&result));
}

/// @relation(RK-016, scope=function)
#[test]
fn layer_change_uses_a_via_outside_the_pads() {
    let b = board(
        &["F.Cu", "B.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "B.Cu"),
        ],
        vec![],
    );
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    let vias = result["vias"].as_array().unwrap();
    assert_eq!(vias.len(), 1);
    assert_eq!(result["nets"][0]["vias"], 1);
    assert_eq!(vias[0]["diameter"], VIA);
    assert_eq!(vias[0]["drill"], 300_000);
    assert_eq!(vias[0]["layers"], json!(["F.Cu", "B.Cu"]));
    // RK-016: no via in the SMD pad of the own net.
    let at = point(&vias[0]["position"]);
    for pad in b["pads"].as_array().unwrap() {
        let layer = pad["shapes"][0]["layer"].as_str().unwrap();
        let gap = segment_ring(at, at, &pad_ring(pad, layer).unwrap());
        assert!(gap >= (VIA / 2) as f64, "Via im Pad {}", pad["id"]);
    }
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
}

/// @relation(RK-012, scope=function)
#[test]
fn via_crosses_a_foreign_track() {
    // A foreign track divides the board. Only a layer change helps.
    let b = walled(
        &["F.Cu", "B.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "F.Cu"),
        ],
    );
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true, "{result}");
    assert_eq!(result["vias"].as_array().unwrap().len(), 2);
    assert_clear(&b, &result);
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
}

/// @relation(RK-072, scope=function)
#[test]
fn blocked_net_reports_the_open_connection() {
    // As above, but with only one layer: no path.
    let b = walled(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.2", "A", 10 * MM, 0, "F.Cu"),
        ],
    );
    let result = route(&b, &["A"]);
    let report = &result["nets"][0];
    assert_eq!(report["complete"], false);
    assert_eq!(result["tracks"].as_array().unwrap().len(), 0);
    // RK-072: component and pin of the two endpoints.
    assert_eq!(
        report["open"],
        json!([{"from": {"pad": "R1.1", "component": "R1", "pin": "1"},
                "to": {"pad": "R2.2", "component": "R2", "pin": "2"}}])
    );
}

/// @relation(RTE-006, scope=function)
#[test]
fn partial_net_keeps_the_routed_part() {
    // RTE-006: three pads, the third is cut off.
    let b = walled(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 3 * MM, 0, "F.Cu"),
            pad("R3.1", "A", 10 * MM, 0, "F.Cu"),
        ],
    );
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], false);
    assert_eq!(result["tracks"].as_array().unwrap().len(), 1);
    assert_eq!(result["nets"][0]["open"].as_array().unwrap().len(), 1);
    assert_eq!(result["nets"][0]["open"][0]["to"]["pad"], "R3.1");
    assert_eq!(connected_after(&b, &result, "A"), (2, 3));
}

/// @relation(RTE-001, RTE-002, scope=function)
#[test]
fn existing_tracks_are_used_and_kept() {
    // RTE-001, RTE-002: half the stretch is already laid.
    let b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "F.Cu"),
        ],
        vec![track("t1", "A", "F.Cu", (0, 0), (6 * MM, 0))],
    );
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    let tracks = result["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(length(&result), (4 * MM) as f64);
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
}

/// @relation(RK-004, scope=function)
#[test]
fn branch_joins_an_existing_track_on_the_way() {
    // RK-004: the third pad lies below the middle of the existing track.
    let b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 20 * MM, 0, "F.Cu"),
            pad("R3.1", "A", 10 * MM, 4 * MM, "F.Cu"),
        ],
        vec![track("t1", "A", "F.Cu", (0, 0), (20 * MM, 0))],
    );
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(connected_after(&b, &result, "A"), (3, 3));
    assert!(length(&result) < (5 * MM) as f64, "{}", length(&result));
}

/// @relation(RK-017, scope=function)
#[test]
fn through_hole_pad_changes_the_layer() {
    // RK-017: the plated through-hole pad connects top and bottom, without a
    // via.
    let b = board(
        &["F.Cu", "B.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            tht("J1.1", "A", 5 * MM, 0),
            pad("R2.1", "A", 10 * MM, 0, "B.Cu"),
        ],
        vec![],
    );
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(result["vias"].as_array().unwrap().len(), 0);
    assert_eq!(connected_after(&b, &result, "A"), (3, 3));
    let layers: Vec<&str> = result["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["layer"].as_str().unwrap())
        .collect();
    assert!(
        layers.contains(&"F.Cu") && layers.contains(&"B.Cu"),
        "{layers:?}"
    );
}

/// @relation(RK-040, scope=function)
#[test]
fn net_class_sets_the_width() {
    let b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "P", 0, 0, "F.Cu"),
            pad("R2.1", "P", 10 * MM, 0, "F.Cu"),
        ],
        vec![],
    );
    let result = route(&b, &["P"]);
    assert_eq!(result["tracks"][0]["width"], 800_000);
}

/// @relation(RK-031, scope=function)
#[test]
fn track_keeps_away_from_the_board_edge() {
    // The foreign pad pushes the path to the edge.
    let mut b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "F.Cu"),
            pad("R3.1", "B", 5 * MM, 0, "F.Cu"),
        ],
        vec![track(
            "t1",
            "B",
            "F.Cu",
            (5 * MM, 0),
            (5 * MM, 65 * MM / 10),
        )],
    );
    b["outline"] = json!([{"points": [[-2 * MM, -MM], [12 * MM, -MM], [12 * MM, 7 * MM],
                                      [-2 * MM, 7 * MM], [-2 * MM, -MM]], "width": 0}]);
    let result = route(&b, &["A"]);
    assert_eq!(
        result["nets"][0]["complete"], false,
        "there is no room between pad and edge"
    );

    b["outline"] = json!([{"points": [[-2 * MM, -2 * MM], [12 * MM, -2 * MM], [12 * MM, 7 * MM],
                                      [-2 * MM, 7 * MM], [-2 * MM, -2 * MM]], "width": 0}]);
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_clear(&b, &result);
}

/// @relation(RTE-005, scope=function)
#[test]
fn later_net_respects_the_tracks_of_the_first() {
    // Two nets cross. The second has to go around the first.
    let b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "F.Cu"),
            pad("R3.1", "B", 5 * MM, -4 * MM, "F.Cu"),
            pad("R4.1", "B", 5 * MM, 4 * MM, "F.Cu"),
        ],
        vec![],
    );
    let result = route(&b, &["A", "B"]);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(result["nets"][1]["complete"], true);
    assert_clear(&b, &result);
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
    assert_eq!(connected_after(&b, &result, "B"), (2, 2));
}

/// @relation(RTE-002, scope=function)
#[test]
fn nothing_to_do_is_complete() {
    let b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "F.Cu"),
            pad("R3.1", "B", 0, 5 * MM, "F.Cu"),
        ],
        vec![track("t1", "A", "F.Cu", (0, 0), (10 * MM, 0))],
    );
    let result = route(&b, &["A", "B", "gibt es nicht"]);
    assert_eq!(result["tracks"].as_array().unwrap().len(), 0);
    for report in &result["nets"].as_array().unwrap()[..2] {
        assert_eq!(report["found"], true);
        assert_eq!(report["complete"], true);
        assert_eq!(report["open"].as_array().unwrap().len(), 0);
    }
    // A name that the board does not know does not count as routed.
    let unknown = &result["nets"][2];
    assert_eq!(unknown["found"], false);
    assert_eq!(unknown["complete"], false);
    // The run thus does not count as complete.
    assert_eq!(result["end"], "passes");
}

/// @relation(RK-041, scope=function)
#[test]
fn clearance_and_width_may_come_from_different_classes() {
    // The large clearance belongs to the obstacle, the large width to the
    // net.
    let mut b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "W", 0, 0, "F.Cu"),
            pad("R2.1", "W", 20 * MM, 0, "F.Cu"),
            pad("R3.1", "F", 10 * MM, 0, "F.Cu"),
        ],
        vec![],
    );
    b["classes"] = json!([
        {"name": "Default", "clearance": CLEARANCE, "track_width": WIDTH},
        {"name": "Wide", "clearance": CLEARANCE, "track_width": 3 * MM},
        {"name": "Far", "clearance": 2 * MM, "track_width": WIDTH}
    ]);
    b["nets"] = json!([{"name": "W", "class": "Wide"}, {"name": "F", "class": "Far"}]);
    let result = route(&b, &["W"]);
    assert_eq!(result["nets"][0]["complete"], true);
    let ring = pad_ring(&b["pads"][2], "F.Cu").unwrap();
    for t in result["tracks"].as_array().unwrap() {
        let gap = segment_ring(point(&t["start"]), point(&t["end"]), &ring) - 1.5e6;
        assert!(gap >= 2e6, "clearance {gap}");
    }
}

#[test]
fn via_drill_must_be_smaller_than_the_via() {
    let mut b = board(
        &["F.Cu", "B.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "B.Cu"),
        ],
        vec![],
    );
    b["classes"][0]["via_drill"] = json!(VIA);
    let request = json!({"schema": 1, "command": "route", "board": b, "nets": ["A"]});
    record(&request);
    let response = serde_json::to_value(handle(&request.to_string())).unwrap();
    assert_eq!(response["ok"], false);
    assert_eq!(response["error"]["code"], "invalid_board");
    assert!(response["error"]["message"]
        .as_str()
        .unwrap()
        .contains("drill hole"));
}

/// @relation(RK-004, scope=function)
#[test]
fn pad_with_copper_beside_its_origin_is_reached_in_the_copper() {
    let mut offset = pad("R2.1", "A", 10 * MM, 0, "F.Cu");
    offset["shapes"][0]["polygons"] = json!([rect(10 * MM, 3 * MM, MM, MM)]);
    let b = board(
        &["F.Cu"],
        vec![pad("R1.1", "A", 0, 0, "F.Cu"), offset],
        vec![],
    );
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
}

/// @relation(RK-072, scope=function)
#[test]
fn blocked_search_is_not_a_search_limit() {
    let b = walled(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.2", "A", 10 * MM, 0, "F.Cu"),
        ],
    );
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], false);
    assert_eq!(result["nets"][0]["search_limit"], false);
}

/// @relation(RK-075, scope=function)
#[test]
fn result_is_reproducible() {
    let b = board(&["F.Cu", "B.Cu"], crossed_headers(), vec![]);
    let first = route(&b, &["A", "B"]);
    let second = route(&b, &["A", "B"]);
    assert_eq!(first, second);
    assert_clear(&b, &first);
    assert_eq!(first["nets"][0]["complete"], true);
}

/// @relation(RK-005, scope=function)
#[test]
fn round_pad_counts_with_its_true_outline() {
    // KiCad delivers a round pad as a polygon with corners on the circle. The
    // clearance has to be right to the circle, not only to the polygon
    // (RK-005).
    let radius = 1_200_000.0_f64;
    let center = (5 * MM, 0);
    let ring: Vec<Value> = (0..24)
        .map(|i| {
            let angle = std::f64::consts::TAU * (i as f64 + 0.5) / 24.0;
            json!([
                center.0 + (radius * angle.cos()).round() as i64,
                center.1 + (radius * angle.sin()).round() as i64
            ])
        })
        .collect();
    let round = json!({
        "id": "J1.1", "net": "B", "component": "J1", "number": "1", "position": [center.0, center.1],
        "shapes": [{"layer": "F.Cu", "polygons": [{"outline": ring}]}]
    });
    let b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "F.Cu"),
            round,
        ],
        vec![],
    );
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    let center = (center.0 as f64, center.1 as f64);
    let mut closest = f64::INFINITY;
    for t in result["tracks"].as_array().unwrap() {
        let gap = point_segment(center, point(&t["start"]), point(&t["end"]))
            - radius
            - t["width"].as_f64().unwrap() / 2.0;
        closest = closest.min(gap);
    }
    assert!(
        closest >= CLEARANCE as f64,
        "distance {closest} to the circle"
    );
    // And not unnecessarily far away: the octagon around the circle suffices.
    assert!(closest < (CLEARANCE + 150_000) as f64, "distance {closest}");
}

/// @relation(RK-033, scope=function)
#[test]
fn track_through_a_foreign_zone_is_reported() {
    let mut b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "F.Cu"),
        ],
        vec![],
    );
    b["zones"] = json!([
        {"id": "z1", "net": "B", "fills": [{"layer": "F.Cu", "polygons": [rect(5 * MM, 0, 2 * MM, 20 * MM)]}]},
        {"id": "z2", "net": "P", "fills": [{"layer": "F.Cu", "polygons": [rect(5 * MM, 30 * MM, 2 * MM, 2 * MM)]}]},
        {"id": "z3", "net": "A", "fills": [{"layer": "F.Cu", "polygons": [rect(8 * MM, 0, MM, 20 * MM)]}]}
    ]);
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(result["crossed_zones"], json!(["B"]));
}

/// @relation(RK-040, scope=function)
#[test]
fn track_width_follows_the_layer() {
    // RK-040: the net class sets another width for B.Cu. A foreign track
    // forces the path onto the other layer.
    let mut b = walled(
        &["F.Cu", "B.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "F.Cu"),
        ],
    );
    b["classes"][0]["layer_widths"] = json!({"B.Cu": 600_000});
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true, "{result}");
    let tracks = result["tracks"].as_array().unwrap();
    let on = |layer: &str| -> Vec<i64> {
        tracks
            .iter()
            .filter(|t| t["layer"] == layer)
            .map(|t| t["width"].as_i64().unwrap())
            .collect()
    };
    assert!(!on("F.Cu").is_empty() && on("F.Cu").iter().all(|&w| w == WIDTH));
    assert!(!on("B.Cu").is_empty() && on("B.Cu").iter().all(|&w| w == 600_000));
    // The clearance applies with the width of the respective layer.
    assert_clear(&b, &result);
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
    // Another class without a value of its own does not take over that of the
    // layer from `Default` if it names a width itself.
    b["nets"][0]["class"] = json!("Power");
    let power = route(&b, &["A"]);
    assert!(power["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .all(|t| t["width"] == 800_000));
}

/// @relation(RK-040, scope=function)
#[test]
fn narrow_layer_width_fits_where_the_class_width_does_not() {
    // RK-040: between two foreign tracks on B.Cu there is room for 0.15 mm
    // but not for 0.25 mm. The pads lie on B.Cu, on F.Cu a foreign track does
    // not block the path: there is only one layer.
    let gap = 150_000 + 2 * CLEARANCE + 20_000;
    let lane = |id: &str, y: i64| {
        track(
            id,
            "B",
            "B.Cu",
            (5 * MM, y),
            (5 * MM, y + 8 * MM * y.signum()),
        )
    };
    let half = (gap + WIDTH) / 2;
    let mut b = board(
        &["B.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "B.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "B.Cu"),
        ],
        vec![lane("t1", half), lane("t2", -half)],
    );
    b["outline"] = json!([{"points": [[-5 * MM, -6 * MM], [15 * MM, -6 * MM], [15 * MM, 6 * MM],
                                      [-5 * MM, 6 * MM], [-5 * MM, -6 * MM]], "width": 0}]);
    let wide = route(&b, &["A"]);
    assert_eq!(wide["nets"][0]["complete"], false, "{wide}");
    b["classes"][0]["layer_widths"] = json!({"B.Cu": 150_000});
    let narrow = route(&b, &["A"]);
    assert_eq!(narrow["nets"][0]["complete"], true, "{narrow}");
    assert!(narrow["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .all(|t| t["width"] == 150_000));
    assert_clear(&b, &narrow);
}
