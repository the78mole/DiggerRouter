//! Pads: Austritte, Verjüngung und gedrehte Pads.

use super::common::{
    assert_clear, board, connected_after, crosses, keepout, pad, pad_of, point, rect, route, track,
    MM, P,
};
use serde_json::{json, Value};

/// Ein Pad von 0,6 mm x 2 mm um den Ursprung, um `degrees` gedreht: das Pad
/// und seine beiden langen Seiten, an den Enden um 1 % gekürzt.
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
    // RK-010: Das Pad ist um 45°, 30° und 110° gedreht. Das Ziel liegt
    // jeweils quer zu seiner Achse, der kürzeste Weg ginge über eine lange
    // Seite.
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
    // RK-010: Das Pad ist 0,6 mm breit und 2 mm hoch, das Ziel liegt rechts
    // daneben. Der kürzeste Weg ginge über die lange Seite.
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
    // Das längliche Pad ist das Ziel der Suche: A beginnt an der
    // vorhandenen Leiterbahn genau über der Mitte des Pads. Der kürzeste
    // Weg käme über die lange Seite an.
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
    // RK-015: Die linke schmale Seite ist durch ein fremdes Pad versperrt.
    // Der Stummel nach rechts liegt, bevor das kürzere Netz B geroutet wird.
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
    // RK-011: Das Netz P ist 0,8 mm breit, das Pad 0,4 mm.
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
    // Die Verjüngung beginnt im Pad und endet außerhalb.
    let (start, end) = (point(&narrow[0]["start"]), point(&narrow[0]["end"]));
    assert!(start.0.abs() < 0.75 * MM as f64 && start.1 == 0.0);
    assert!(end.0.abs() > 0.75 * MM as f64 && end.1 == 0.0);
    assert_eq!(connected_after(&b, &result, "P"), (2, 2));
}

/// @relation(RK-011, scope=function)
#[test]
fn neck_is_dropped_when_the_net_stays_open() {
    // Das zweite Pad ist nicht zu erreichen: Die Verjüngung bliebe als
    // loses Ende stehen.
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
    // RK-015: Fremde Pads lassen am Pad von A nur den Austritt nach rechts.
    // Das kürzere Netz B käme sonst zuerst an die Reihe.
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
    // RK-016: Das Pad auf F.Cu misst 4 mm x 4 mm, das Ziel liegt auf B.Cu
    // darunter. Das Via sitzt im Pad.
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
    // RK-019: Das Pad ragt zur Hälfte über den Rand. Die Leiterbahn endet
    // im Teil des Pads, der weit genug vom Rand liegt.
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
