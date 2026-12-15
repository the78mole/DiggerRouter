//! Pads: exits, taper and rotated pads.

use super::common::{
    assert_clear, board, connected_after, crosses, keepout, pad, pad_of, point, rect, route, track,
    MM, P,
};
use serde_json::{json, Value};

/// A pad of 0.6 mm x 2 mm around the origin, rotated by `degrees`: the pad
/// and its two long sides, shortened by 1 % at the ends.
fn turned_pad(id: &str, net: &str, degrees: f64) -> (Value, [(P, P); 2]) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (w, h) = (0.3 * MM as f64, MM as f64);
    let turn = |x: f64, y: f64| (x * cos - y * sin, x * sin + y * cos);
    let corners: Vec<Value> = [(-w, -h), (w, -h), (w, h), (-w, h)]
        .iter()
        .map(|&(x, y)| {
            let (x, y) = turn(x, y);
            json!([x.round() as i64, y.round() as i64])
        })
        .collect();
    let (component, number) = id.split_once('.').unwrap();
    let pad = json!({
        "id": id, "net": net, "component": component, "number": number, "position": [0, 0],
        "shapes": [{"layer": "F.Cu", "polygons": [{"outline": corners}]}]
    });
    let sides = [
        (turn(w, -0.99 * h), turn(w, 0.99 * h)),
        (turn(-w, -0.99 * h), turn(-w, 0.99 * h)),
    ];
    (pad, sides)
}

/// @relation(RK-010, scope=function)
#[test]
fn track_leaves_a_turned_long_pad_through_a_short_side() {
    // RK-010: the pad is rotated by 45°, 30° and 110°. The target lies across
    // its axis each time, the shortest path would go over a long side.
    for degrees in [45.0_f64, 30.0, 110.0, -20.0] {
        let (turned, sides) = turned_pad("U1.1", "A", degrees);
        let (sin, cos) = degrees.to_radians().sin_cos();
        for sign in [1.0, -1.0] {
            let target = (
                (sign * 8.0 * MM as f64 * cos).round() as i64,
                (sign * 8.0 * MM as f64 * sin).round() as i64,
            );
            let b = board(
                &["F.Cu"],
                vec![turned.clone(), pad("R2.1", "A", target.0, target.1, "F.Cu")],
                vec![],
            );
            let result = route(&b, &["A"]);
            assert_eq!(result["nets"][0]["complete"], true, "{degrees}°");
            for (c, d) in sides {
                assert!(!crosses(&result, c, d), "{degrees}° {}", result["tracks"]);
            }
            assert_eq!(connected_after(&b, &result, "A"), (2, 2), "{degrees}°");
            assert_clear(&b, &result);
        }
    }
}

/// @relation(RK-010, scope=function)
#[test]
fn track_leaves_a_long_pad_through_a_short_side() {
    // RK-010: the pad is 0.6 mm wide and 2 mm high, the target lies next to
    // it on the right. The shortest path would go over the long side.
    let b = board(
        &["F.Cu"],
        vec![
            pad_of("U1.1", "A", 0, 0, 6 * MM / 10, 2 * MM, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "F.Cu"),
        ],
        vec![],
    );
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    let (x, y) = (0.3 * MM as f64, 0.99 * MM as f64);
    assert!(!crosses(&result, (x, -y), (x, y)), "{}", result["tracks"]);
    assert!(!crosses(&result, (-x, -y), (-x, y)), "{}", result["tracks"]);
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
    assert_clear(&b, &result);
}

/// @relation(RK-010, scope=function)
#[test]
fn track_arrives_at_a_long_pad_through_a_short_side() {
    // The elongated pad is the target of the search: A begins at the existing
    // track exactly above the centre of the pad. The shortest path would
    // arrive over the long side.
    let b = board(
        &["F.Cu"],
        vec![
            pad("R2.1", "A", 0, -10 * MM, "F.Cu"),
            pad("R3.1", "A", 0, -12 * MM, "F.Cu"),
            pad_of("U1.1", "A", 0, 0, 2 * MM, 6 * MM / 10, "F.Cu"),
        ],
        vec![track("t1", "A", "F.Cu", (0, -12 * MM), (0, -10 * MM))],
    );
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    let (x, y) = (0.99 * MM as f64, 0.3 * MM as f64);
    assert!(!crosses(&result, (-x, y), (x, y)), "{}", result["tracks"]);
    assert!(!crosses(&result, (-x, -y), (x, -y)), "{}", result["tracks"]);
    assert_eq!(connected_after(&b, &result, "A"), (3, 3));
}

/// @relation(RK-015, scope=function)
#[test]
fn only_free_short_side_of_a_long_pad_is_reserved() {
    // RK-015: the left narrow side is blocked by a foreign pad. The stub to
    // the right is laid before the shorter net B is routed.
    let b = board(
        &["F.Cu"],
        vec![
            pad_of("U1.1", "A", 0, 0, 2 * MM, 6 * MM / 10, "F.Cu"),
            pad("R1.1", "A", 10 * MM, 5 * MM, "F.Cu"),
            pad_of("X1.1", "", -15 * MM / 10, 0, 6 * MM / 10, 2 * MM, "F.Cu"),
            pad("R2.1", "B", 20 * MM, 0, "F.Cu"),
            pad("R3.1", "B", 22 * MM, 0, "F.Cu"),
        ],
        vec![],
    );
    let result = route(&b, &["A", "B"]);
    assert_eq!(result["nets"][0]["complete"], true);
    let first = &result["tracks"][0];
    assert_eq!(first["net"], "A");
    assert_eq!(point(&first["start"]).1, 0.0);
    assert_eq!(point(&first["end"]).1, 0.0);
    assert!(point(&first["end"]).0 > MM as f64, "{first}");
    assert_clear(&b, &result);
}

/// @relation(RK-011, scope=function)
#[test]
fn wide_track_narrows_at_a_small_pad() {
    // RK-011: the net P is 0.8 mm wide, the pad 0.4 mm.
    let b = board(
        &["F.Cu"],
        vec![
            pad_of("U1.1", "P", 0, 0, 15 * MM / 10, 4 * MM / 10, "F.Cu"),
            pad_of("C1.1", "P", 10 * MM, 0, 2 * MM, 2 * MM, "F.Cu"),
        ],
        vec![],
    );
    let result = route(&b, &["P"]);
    assert_eq!(result["nets"][0]["complete"], true);
    let tracks = result["tracks"].as_array().unwrap();
    let narrow: Vec<&Value> = tracks.iter().filter(|t| t["width"] == 400_000).collect();
    assert_eq!(narrow.len(), 1, "{}", result["tracks"]);
    assert!(tracks.iter().any(|t| t["width"] == 800_000));
    // The taper begins in the pad and ends outside.
    let (start, end) = (point(&narrow[0]["start"]), point(&narrow[0]["end"]));
    assert!(start.0.abs() < 0.75 * MM as f64 && start.1 == 0.0);
    assert!(end.0.abs() > 0.75 * MM as f64 && end.1 == 0.0);
    assert_eq!(connected_after(&b, &result, "P"), (2, 2));
}

/// @relation(RK-011, scope=function)
#[test]
fn neck_is_dropped_when_the_net_stays_open() {
    // The second pad cannot be reached: the taper would stay as a loose end.
    let mut b = board(
        &["F.Cu"],
        vec![
            pad_of("U1.1", "P", 0, 0, 15 * MM / 10, 4 * MM / 10, "F.Cu"),
            pad_of("C1.1", "P", 10 * MM, 0, 2 * MM, 2 * MM, "F.Cu"),
        ],
        vec![],
    );
    b["keepouts"] = json!([keepout(
        &["F.Cu"],
        rect(5 * MM, 0, MM, 200 * MM),
        true,
        true
    )]);
    b["outline"] = json!([{"points": [[-5 * MM, -50 * MM], [15 * MM, -50 * MM], [15 * MM, 50 * MM],
                                      [-5 * MM, 50 * MM], [-5 * MM, -50 * MM]], "width": 0}]);
    let result = route(&b, &["P"]);
    assert_eq!(result["nets"][0]["complete"], false);
    assert_eq!(result["tracks"], json!([]));
    assert_eq!(result["nets"][0]["tracks"], 0);
}

/// @relation(RK-015, scope=function)
#[test]
fn single_exit_is_taken_before_other_nets() {
    // RK-015: foreign pads leave only the exit to the right at the pad of A.
    // The shorter net B would otherwise get its turn first.
    let mut pads = vec![
        pad("U1.1", "A", 0, 0, "F.Cu"),
        pad("R1.1", "A", 10 * MM, 0, "F.Cu"),
        pad("R2.1", "B", 20 * MM, 0, "F.Cu"),
        pad("R3.1", "B", 22 * MM, 0, "F.Cu"),
    ];
    let around = [
        (0, 15),
        (0, -15),
        (-15, 0),
        (-15, 15),
        (-15, -15),
        (15, 15),
        (15, -15),
    ];
    for (i, (x, y)) in around.into_iter().enumerate() {
        let id = format!("X{i}.1");
        pads.push(pad(&id, "", x * MM / 10, y * MM / 10, "F.Cu"));
    }
    let b = board(&["F.Cu"], pads, vec![]);
    let result = route(&b, &["A", "B"]);
    assert_eq!(result["nets"][0]["complete"], true);
    let first = &result["tracks"][0];
    assert_eq!(first["net"], "A");
    assert_eq!(first["start"], json!([0, 0]));
    assert_eq!(point(&first["end"]).1, 0.0);
    assert!(point(&first["end"]).0 > 0.5 * MM as f64);
    assert_clear(&b, &result);
}

/// @relation(RK-016, scope=function)
#[test]
fn via_may_sit_in_a_large_thermal_pad() {
    // RK-016: the pad on F.Cu measures 4 mm x 4 mm, the target lies on B.Cu
    // below it. The via sits in the pad.
    let b = board(
        &["F.Cu", "B.Cu"],
        vec![
            pad_of("U1.9", "A", 0, 0, 4 * MM, 4 * MM, "F.Cu"),
            pad("C1.1", "A", MM, 0, "B.Cu"),
        ],
        vec![],
    );
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    let vias = result["vias"].as_array().unwrap();
    assert_eq!(vias.len(), 1);
    let at = point(&vias[0]["position"]);
    assert!(
        at.0.abs() < 2.0 * MM as f64 && at.1.abs() < 2.0 * MM as f64,
        "{at:?}"
    );
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
}

/// @relation(RK-019, scope=function)
#[test]
fn pad_on_the_board_edge_is_connected() {
    // RK-019: the pad sticks out over the edge by half. The track ends in the
    // part of the pad that lies far enough from the edge.
    let mut b = board(
        &["F.Cu"],
        vec![
            pad_of("J1.1", "A", 0, 0, 2 * MM, MM, "F.Cu"),
            pad("R1.1", "A", 10 * MM, 0, "F.Cu"),
        ],
        vec![],
    );
    b["outline"] = json!([{"points": [[0, -5 * MM], [20 * MM, -5 * MM], [20 * MM, 5 * MM],
                                      [0, 5 * MM], [0, -5 * MM]], "width": 0}]);
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true, "{}", result["nets"][0]);
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
    assert_clear(&b, &result);
}
