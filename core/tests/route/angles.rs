//! Angles of the tracks (RK-002).

use super::common::{
    all_tracks, assert_clear, board, connected_after, crosses, length, pad, pad_of, point,
    route_with, MM,
};
use serde_json::{json, Value};

/// Two pads diagonal to each other, 10 mm and 4 mm apart.
fn slanted() -> Value {
    board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 4 * MM, "F.Cu"),
            pad("R3.1", "P", 0, 10 * MM, "F.Cu"),
            pad("R4.1", "P", 10 * MM, 14 * MM, "F.Cu"),
        ],
        vec![],
    )
}

/// @relation(RK-002, scope=function)
#[test]
fn right_angles_use_no_diagonal() {
    let b = slanted();
    let (usual, _) = route_with(&b, &["A"], json!({}), None);
    assert!(!all_tracks(&usual, |dx, dy| dx == 0.0 || dy == 0.0));
    assert!(all_tracks(&usual, |dx, dy| dx == 0.0
        || dy == 0.0
        || dx == dy));

    let (result, _) = route_with(&b, &["A"], json!({"angles": "90"}), None);
    assert_eq!(result["nets"][0]["complete"], true);
    assert!(
        all_tracks(&result, |dx, dy| dx == 0.0 || dy == 0.0),
        "{}",
        result["tracks"]
    );
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
}

/// @relation(RK-002, scope=function)
#[test]
fn any_angle_takes_the_straight_line() {
    let b = slanted();
    let (result, _) = route_with(&b, &["A"], json!({"angles": "any"}), None);
    assert_eq!(result["nets"][0]["complete"], true);
    let tracks = result["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 1, "{tracks:?}");
    assert_eq!(tracks[0]["start"], json!([0, 0]));
    assert_eq!(tracks[0]["end"], json!([10 * MM, 4 * MM]));
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
}

/// @relation(RK-002, scope=function)
#[test]
fn any_angle_keeps_the_clearance() {
    // A foreign pad lies exactly on the straight line. Nets laid later keep
    // the clearance to the slanted tracks too.
    let mut b = slanted();
    b["pads"]
        .as_array_mut()
        .unwrap()
        .push(pad("R5.1", "B", 5 * MM, 2 * MM, "F.Cu"));
    b["pads"]
        .as_array_mut()
        .unwrap()
        .push(pad("R6.1", "B", 5 * MM, -4 * MM, "F.Cu"));
    let (result, _) = route_with(&b, &["A", "B"], json!({"angles": "any"}), None);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(result["nets"][1]["complete"], true);
    assert!(!all_tracks(&result, |dx, dy| dx == 0.0
        || dy == 0.0
        || dx == dy));
    assert_clear(&b, &result);
    let (octilinear, _) = route_with(&b, &["A", "B"], json!({}), None);
    assert!(length(&result) < length(&octilinear));
}

/// @relation(RK-002, scope=function)
#[test]
fn angles_can_differ_by_class_and_net() {
    // The net takes precedence over the net class, the net class over the
    // default.
    let b = slanted();
    let options = json!({
        "angles": "any",
        "class_angles": {"Power": "90", "Default": "90"},
        "net_angles": {"A": "45"}
    });
    let (result, _) = route_with(&b, &["A", "P"], options, None);
    let of = |net: &str| {
        let tracks: Vec<Value> = result["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["net"] == net)
            .cloned()
            .collect();
        json!({"tracks": tracks})
    };
    for (i, net) in ["A", "P"].iter().enumerate() {
        assert_eq!(result["nets"][i]["name"], *net);
        assert_eq!(result["nets"][i]["complete"], true);
        assert!(!of(net)["tracks"].as_array().unwrap().is_empty());
        assert_eq!(connected_after(&b, &result, net), (2, 2));
    }
    assert!(all_tracks(&of("P"), |dx, dy| dx == 0.0 || dy == 0.0));
    assert!(all_tracks(&of("A"), |dx, dy| dx == 0.0
        || dy == 0.0
        || dx == dy));
    assert!(!all_tracks(&of("A"), |dx, dy| dx == 0.0 || dy == 0.0));
}

/// @relation(RK-002, scope=function)
#[test]
fn right_angles_lay_no_slanted_stub() {
    // The left narrow side is blocked, and straight in front of the right one
    // lies a foreign pad: only the exit diagonally to the right is free.
    let b = board(
        &["F.Cu"],
        vec![
            pad_of("U1.1", "A", 0, 0, 2 * MM, 6 * MM / 10, "F.Cu"),
            pad("R1.1", "A", 10 * MM, 5 * MM, "F.Cu"),
            pad_of("X1.1", "", -15 * MM / 10, 0, 6 * MM / 10, 2 * MM, "F.Cu"),
            pad_of(
                "X2.1",
                "",
                17 * MM / 10,
                0,
                3 * MM / 10,
                3 * MM / 10,
                "F.Cu",
            ),
        ],
        vec![],
    );
    let (usual, _) = route_with(&b, &["A"], json!({}), None);
    let first = &usual["tracks"][0];
    let (s, e) = (point(&first["start"]), point(&first["end"]));
    assert!(s.1 == 0.0 && e.1 != 0.0 && e.0 != s.0, "{first}");

    let (result, _) = route_with(&b, &["A"], json!({"angles": "90"}), None);
    assert!(
        all_tracks(&result, |dx, dy| dx == 0.0 || dy == 0.0),
        "{}",
        result["tracks"]
    );
}

/// @relation(RK-010, scope=function)
#[test]
fn any_angle_still_leaves_a_long_pad_through_a_short_side() {
    // RK-010 applies to straightened paths too.
    let b = board(
        &["F.Cu"],
        vec![
            pad_of("U1.1", "A", 0, 0, 6 * MM / 10, 2 * MM, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 3 * MM, "F.Cu"),
        ],
        vec![],
    );
    let (result, _) = route_with(&b, &["A"], json!({"angles": "any"}), None);
    assert_eq!(result["nets"][0]["complete"], true);
    let (x, y) = (0.3 * MM as f64, 0.99 * MM as f64);
    assert!(!crosses(&result, (x, -y), (x, y)), "{}", result["tracks"]);
    assert!(!crosses(&result, (-x, -y), (-x, y)), "{}", result["tracks"]);
    assert!(!all_tracks(&result, |dx, dy| dx == 0.0
        || dy == 0.0
        || dx == dy));
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
}

/// @relation(RTE-023, scope=function)
#[test]
fn layer_with_a_direction_is_not_straightened() {
    let b = slanted();
    let options = json!({
        "angles": "any",
        "layers": [{"name": "F.Cu", "direction": "horizontal"}]
    });
    let (result, _) = route_with(&b, &["A"], options, None);
    assert_eq!(result["nets"][0]["complete"], true);
    assert!(all_tracks(&result, |dx, dy| dx == 0.0
        || dy == 0.0
        || dx == dy));
}
