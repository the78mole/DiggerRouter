//! Routen über das Protokoll, wie es das Plugin aufruft. Die Abstände prüft
//! der Test mit eigener Rechnung, unabhängig von der Geometrie des Kerns.

use digger_core::protocol::handle;
use serde_json::{json, Value};

const MM: i64 = 1_000_000;
const CLEARANCE: i64 = 200_000;
const WIDTH: i64 = 250_000;
const VIA: i64 = 600_000;
const EDGE: i64 = 300_000;

fn rect(cx: i64, cy: i64, w: i64, h: i64) -> Value {
    json!({"outline": [
        [cx - w / 2, cy - h / 2], [cx + w / 2, cy - h / 2],
        [cx + w / 2, cy + h / 2], [cx - w / 2, cy + h / 2]
    ]})
}

/// SMD-Pad von 1 mm x 1 mm. Die ID ist `<Bauteil>.<Pin>`.
fn pad(id: &str, net: &str, x: i64, y: i64, layer: &str) -> Value {
    let (component, number) = id.split_once('.').unwrap();
    json!({
        "id": id, "net": net, "component": component, "number": number, "position": [x, y],
        "shapes": [{"layer": layer, "polygons": [rect(x, y, MM, MM)]}]
    })
}

/// Durchkontaktiertes Pad von 1,6 mm mit 0,8 mm Bohrung.
fn tht(id: &str, net: &str, x: i64, y: i64) -> Value {
    let (component, number) = id.split_once('.').unwrap();
    let size = 16 * MM / 10;
    json!({
        "id": id, "net": net, "component": component, "number": number, "position": [x, y],
        "drill": [8 * MM / 10, 8 * MM / 10],
        "shapes": [
            {"layer": "F.Cu", "polygons": [rect(x, y, size, size)]},
            {"layer": "B.Cu", "polygons": [rect(x, y, size, size)]}
        ]
    })
}

fn track(id: &str, net: &str, layer: &str, a: (i64, i64), b: (i64, i64)) -> Value {
    json!({"id": id, "net": net, "layer": layer, "start": [a.0, a.1], "end": [b.0, b.1], "width": WIDTH})
}

fn board(layers: &[&str], pads: Vec<Value>, tracks: Vec<Value>) -> Value {
    json!({
        "layers": layers.iter().map(|l| json!({"name": l})).collect::<Vec<_>>(),
        "rules": {"min_clearance": 0, "min_copper_edge_clearance": EDGE,
                  "min_hole_to_hole": 250_000, "min_hole_clearance": 250_000},
        "classes": [
            {"name": "Default", "clearance": CLEARANCE, "track_width": WIDTH,
             "via_diameter": VIA, "via_drill": 300_000},
            {"name": "Power", "clearance": CLEARANCE, "track_width": 800_000}
        ],
        "nets": [{"name": "A", "class": "Default"}, {"name": "B", "class": "Default"},
                 {"name": "P", "class": "Power"}],
        "pads": pads,
        "tracks": tracks,
    })
}

fn route(board: &Value, nets: &[&str]) -> Value {
    let request = json!({"schema": 1, "command": "route", "board": board, "nets": nets});
    let response = serde_json::to_value(handle(&request.to_string())).unwrap();
    assert_eq!(response["ok"], true, "{response}");
    response["result"].clone()
}

type P = (f64, f64);

fn point(value: &Value) -> P {
    (value[0].as_f64().unwrap(), value[1].as_f64().unwrap())
}

fn point_segment(p: P, a: P, b: P) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0)
    };
    ((p.0 - a.0 - t * dx).powi(2) + (p.1 - a.1 - t * dy).powi(2)).sqrt()
}

fn crossing(a: P, b: P, c: P, d: P) -> bool {
    let side = |p: P, q: P, r: P| (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0);
    side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0
}

fn segment_segment(a: P, b: P, c: P, d: P) -> f64 {
    if crossing(a, b, c, d) {
        return 0.0;
    }
    point_segment(a, c, d)
        .min(point_segment(b, c, d))
        .min(point_segment(c, a, b))
        .min(point_segment(d, a, b))
}

/// Abstand einer Strecke zu einem geschlossenen Linienzug. 0, wenn sie ihn
/// kreuzt. (Strecken ganz im Inneren kommen in den Tests nicht vor.)
fn segment_ring(a: P, b: P, ring: &[P]) -> f64 {
    (0..ring.len())
        .map(|i| segment_segment(a, b, ring[i], ring[(i + 1) % ring.len()]))
        .fold(f64::INFINITY, f64::min)
}

fn pad_ring(pad: &Value, layer: &str) -> Option<Vec<P>> {
    pad["shapes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["layer"] == layer)
        .map(|s| {
            s["polygons"][0]["outline"]
                .as_array()
                .unwrap()
                .iter()
                .map(point)
                .collect()
        })
}

/// Prüft alle neuen Leiterbahnen und Vias gegen fremde Pads, fremde
/// Leiterbahnen (alte und neue) und den Platinenrand.
fn assert_clear(board: &Value, result: &Value) {
    let layers: Vec<&str> = board["layers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["name"].as_str().unwrap())
        .collect();
    let empty = Vec::new();
    let old_tracks = board["tracks"].as_array().unwrap_or(&empty);
    let new_tracks = result["tracks"].as_array().unwrap();
    let all_tracks: Vec<&Value> = old_tracks.iter().chain(new_tracks).collect();
    let pads = board["pads"].as_array().unwrap();
    let outline = board["outline"].as_array().unwrap_or(&empty);
    // Neues Kupfer als (Strecke, Radius, Lagen, Netz).
    let mut copper: Vec<(P, P, f64, Vec<&str>, &str)> = Vec::new();
    for t in new_tracks {
        copper.push((
            point(&t["start"]),
            point(&t["end"]),
            t["width"].as_f64().unwrap() / 2.0,
            vec![t["layer"].as_str().unwrap()],
            t["net"].as_str().unwrap(),
        ));
    }
    for v in result["vias"].as_array().unwrap() {
        let at = point(&v["position"]);
        copper.push((
            at,
            at,
            v["diameter"].as_f64().unwrap() / 2.0,
            layers.clone(),
            v["net"].as_str().unwrap(),
        ));
    }
    for (a, b, r, on, net) in &copper {
        for pad in pads {
            if pad["net"] == *net {
                continue;
            }
            for layer in on {
                if let Some(ring) = pad_ring(pad, layer) {
                    let gap = segment_ring(*a, *b, &ring) - r;
                    assert!(
                        gap >= CLEARANCE as f64,
                        "Abstand {gap} zu Pad {} auf {layer}",
                        pad["id"]
                    );
                }
            }
        }
        for other in &all_tracks {
            if other["net"] == *net || !on.contains(&other["layer"].as_str().unwrap()) {
                continue;
            }
            let gap = segment_segment(*a, *b, point(&other["start"]), point(&other["end"]))
                - r
                - other["width"].as_f64().unwrap() / 2.0;
            assert!(
                gap >= CLEARANCE as f64,
                "Abstand {gap} zu Leiterbahn {other}"
            );
        }
        for stroke in outline {
            let points: Vec<P> = stroke["points"]
                .as_array()
                .unwrap()
                .iter()
                .map(point)
                .collect();
            for pair in points.windows(2) {
                let gap = segment_segment(*a, *b, pair[0], pair[1]) - r;
                assert!(gap >= EDGE as f64, "Abstand {gap} zum Platinenrand");
            }
        }
    }
}

fn length(result: &Value) -> f64 {
    result["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            let (a, b) = (point(&t["start"]), point(&t["end"]));
            ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
        })
        .sum()
}

/// Der Stand nach dem Routen: Platine mit den neuen Leiterbahnen und Vias.
fn connected_after(board: &Value, result: &Value, net: &str) -> (u64, u64) {
    let mut after = board.clone();
    let tracks = after["tracks"].as_array_mut().unwrap();
    for (i, t) in result["tracks"].as_array().unwrap().iter().enumerate() {
        let mut t = t.clone();
        t["id"] = json!(format!("new-{i}"));
        tracks.push(t);
    }
    let vias: Vec<Value> = result["vias"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let mut v = v.clone();
            v["id"] = json!(format!("via-{i}"));
            v
        })
        .collect();
    after["vias"] = json!(vias);
    let request = json!({"schema": 1, "command": "status", "board": after});
    let response = serde_json::to_value(handle(&request.to_string())).unwrap();
    assert_eq!(response["ok"], true, "{response}");
    let status = response["result"]["nets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == net)
        .unwrap()
        .clone();
    (
        status["connected"].as_u64().unwrap(),
        status["endpoints"].as_u64().unwrap(),
    )
}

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
    // RK-001: krumme Koordinaten, schräg zueinander.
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
    // Nur 45°-Schritte.
    for t in result["tracks"].as_array().unwrap() {
        let (a, e) = (point(&t["start"]), point(&t["end"]));
        let (dx, dy) = ((a.0 - e.0).abs(), (a.1 - e.1).abs());
        assert!(dx == 0.0 || dy == 0.0 || dx == dy, "{t}");
    }
    // Kürzester Weg in 45°-Schritten, höchstens ein Knick.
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
    // Der Weg führt dicht um das Pad herum, nicht weit außen.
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
    // RK-016: kein Via im SMD-Pad des eigenen Netzes.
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
    // Eine fremde Leiterbahn teilt die Platine. Nur ein Lagenwechsel hilft.
    let mut b = board(
        &["F.Cu", "B.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "F.Cu"),
        ],
        vec![track(
            "t1",
            "B",
            "F.Cu",
            (5 * MM, -6 * MM),
            (5 * MM, 6 * MM),
        )],
    );
    b["outline"] = json!([{"points": [[-5 * MM, -6 * MM], [15 * MM, -6 * MM], [15 * MM, 6 * MM],
                                      [-5 * MM, 6 * MM], [-5 * MM, -6 * MM]], "width": 0}]);
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true, "{result}");
    assert_eq!(result["vias"].as_array().unwrap().len(), 2);
    assert_clear(&b, &result);
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
}

/// @relation(RK-072, scope=function)
#[test]
fn blocked_net_reports_the_open_connection() {
    // Wie oben, aber mit nur einer Lage: kein Weg.
    let mut b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.2", "A", 10 * MM, 0, "F.Cu"),
        ],
        vec![track(
            "t1",
            "B",
            "F.Cu",
            (5 * MM, -6 * MM),
            (5 * MM, 6 * MM),
        )],
    );
    b["outline"] = json!([{"points": [[-5 * MM, -6 * MM], [15 * MM, -6 * MM], [15 * MM, 6 * MM],
                                      [-5 * MM, 6 * MM], [-5 * MM, -6 * MM]], "width": 0}]);
    let result = route(&b, &["A"]);
    let report = &result["nets"][0];
    assert_eq!(report["complete"], false);
    assert_eq!(result["tracks"].as_array().unwrap().len(), 0);
    // RK-072: Bauteil und Pin der beiden Endpunkte.
    assert_eq!(
        report["open"],
        json!([{"from": {"pad": "R1.1", "component": "R1", "pin": "1"},
                "to": {"pad": "R2.2", "component": "R2", "pin": "2"}}])
    );
}

/// @relation(RTE-006, scope=function)
#[test]
fn partial_net_keeps_the_routed_part() {
    // RTE-006: Drei Pads, das dritte ist abgeschnitten.
    let mut b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 3 * MM, 0, "F.Cu"),
            pad("R3.1", "A", 10 * MM, 0, "F.Cu"),
        ],
        vec![track(
            "t1",
            "B",
            "F.Cu",
            (5 * MM, -6 * MM),
            (5 * MM, 6 * MM),
        )],
    );
    b["outline"] = json!([{"points": [[-5 * MM, -6 * MM], [15 * MM, -6 * MM], [15 * MM, 6 * MM],
                                      [-5 * MM, 6 * MM], [-5 * MM, -6 * MM]], "width": 0}]);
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
    // RTE-001, RTE-002: Die halbe Strecke liegt schon.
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
    // RK-004: Das dritte Pad liegt unter der Mitte der vorhandenen Leiterbahn.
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
    // RK-017: Das durchkontaktierte Pad verbindet oben und unten, ohne Via.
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
    // Das fremde Pad drängt den Weg an den Rand.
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
        "zwischen Pad und Rand ist kein Platz"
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
    // Zwei Netze kreuzen sich. Das zweite muss um das erste herum.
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
    // Ein Name, den die Platine nicht kennt, gilt nicht als geroutet.
    let unknown = &result["nets"][2];
    assert_eq!(unknown["found"], false);
    assert_eq!(unknown["complete"], false);
    // Der Lauf gilt damit nicht als vollständig.
    assert_eq!(result["end"], "passes");
}

/// @relation(RK-041, scope=function)
#[test]
fn clearance_and_width_may_come_from_different_classes() {
    // Der große Abstand gehört zum Hindernis, die große Breite zum Netz.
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
        assert!(gap >= 2e6, "Abstand {gap}");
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
    let response = serde_json::to_value(handle(&request.to_string())).unwrap();
    assert_eq!(response["ok"], false);
    assert_eq!(response["error"]["code"], "invalid_board");
    assert!(response["error"]["message"]
        .as_str()
        .unwrap()
        .contains("Bohrung"));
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
    let mut b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.2", "A", 10 * MM, 0, "F.Cu"),
        ],
        vec![track(
            "t1",
            "B",
            "F.Cu",
            (5 * MM, -6 * MM),
            (5 * MM, 6 * MM),
        )],
    );
    b["outline"] = json!([{"points": [[-5 * MM, -6 * MM], [15 * MM, -6 * MM], [15 * MM, 6 * MM],
                                      [-5 * MM, 6 * MM], [-5 * MM, -6 * MM]], "width": 0}]);
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], false);
    assert_eq!(result["nets"][0]["search_limit"], false);
}

/// @relation(RK-075, scope=function)
#[test]
fn result_is_reproducible() {
    let pads = (0..6)
        .flat_map(|i| {
            let net = if i % 2 == 0 { "A" } else { "B" };
            [
                tht(&format!("J1.{i}"), net, i * 2_540_000, 0),
                tht(&format!("J2.{i}"), net, (5 - i) * 2_540_000, 12 * MM),
            ]
        })
        .collect();
    let b = board(&["F.Cu", "B.Cu"], pads, vec![]);
    let first = route(&b, &["A", "B"]);
    let second = route(&b, &["A", "B"]);
    assert_eq!(first, second);
    assert_clear(&b, &first);
    assert_eq!(first["nets"][0]["complete"], true);
}

/// @relation(RK-005, scope=function)
#[test]
fn round_pad_counts_with_its_true_outline() {
    // KiCad liefert ein rundes Pad als Vieleck mit Ecken auf dem Kreis. Der
    // Abstand muss zum Kreis stimmen, nicht nur zum Vieleck (RK-005).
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
    assert!(closest >= CLEARANCE as f64, "Abstand {closest} zum Kreis");
    // Und nicht unnötig weit weg: Das Achteck um den Kreis reicht.
    assert!(closest < (CLEARANCE + 150_000) as f64, "Abstand {closest}");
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

// ---------------------------------------------------------------------------
// Mehrere Netze, Durchgänge und Abbruch

/// Routet mit Einstellungen. `cancel_at` bricht ab, sobald der Kern das Netz
/// an dieser Stelle des ersten Durchgangs meldet. Liefert das Ergebnis und
/// die Meldungen zum Stand.
fn route_with(
    board: &Value,
    nets: &[&str],
    options: Value,
    cancel_at: Option<u64>,
) -> (Value, Vec<Value>) {
    use digger_core::protocol::{respond, Request};
    use std::sync::atomic::{AtomicBool, Ordering};

    let request: Request = serde_json::from_value(json!({
        "schema": 1, "command": "route", "board": board, "nets": nets, "options": options
    }))
    .unwrap();
    let cancel = AtomicBool::new(false);
    let mut events = Vec::new();
    let response = respond(request, &cancel, &mut |event| {
        let event = serde_json::to_value(event).unwrap();
        if cancel_at.is_some_and(|at| event["index"] == at) {
            cancel.store(true, Ordering::Relaxed);
        }
        events.push(event);
    });
    let response = serde_json::to_value(response).unwrap();
    assert_eq!(response["ok"], true, "{response}");
    (response["result"].clone(), events)
}

/// Drei Netze nebeneinander, das kürzeste in der Mitte der Namen.
fn three_nets() -> Value {
    let mut b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R1.2", "A", 12 * MM, 0, "F.Cu"),
            pad("R2.1", "B", 0, 4 * MM, "F.Cu"),
            pad("R2.2", "B", 3 * MM, 4 * MM, "F.Cu"),
            pad("R3.1", "C", 0, 8 * MM, "F.Cu"),
            pad("R3.2", "C", 6 * MM, 8 * MM, "F.Cu"),
        ],
        vec![],
    );
    b["nets"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "C", "class": "Default"}));
    b
}

/// @relation(RK-051, scope=function)
#[test]
fn short_connections_come_first() {
    // RK-051: Die Reihenfolge legt der Kern fest, nicht die Eingabe.
    let (result, events) = route_with(&three_nets(), &["A", "B", "C"], json!({}), None);
    let order: Vec<&str> = events.iter().map(|e| e["net"].as_str().unwrap()).collect();
    assert_eq!(order, ["B", "C", "A"]);
    assert_eq!(events[0]["event"], "progress");
    assert_eq!(events[0]["pass"], 1);
    assert_eq!(events[0]["count"], 3);
    assert_eq!(events[2]["complete"], 2);
    assert_eq!(events[2]["total"], 3);
    // Die Meldungen je Netz stehen in der Reihenfolge der Eingabe.
    let names: Vec<&str> = result["nets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["A", "B", "C"]);
    assert_eq!(result["end"], "complete");
    assert_eq!(result["passes"], 1);
    assert_eq!(result["active"], Value::Null);
}

/// @relation(RK-051, scope=function)
#[test]
fn few_exits_come_before_short_connections() {
    // RK-051: Das Pad von A ist von fremden Leiterbahnen umstellt, nur
    // nach rechts ist ein Austritt frei. B ist etwas kürzer und liegt frei.
    let mut b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R1.2", "A", 5 * MM, 0, "F.Cu"),
            pad("R2.1", "B", 0, 6 * MM, "F.Cu"),
            pad("R2.2", "B", 3 * MM, 6 * MM, "F.Cu"),
        ],
        vec![
            track("t1", "C", "F.Cu", (-3 * MM / 2, -MM), (3 * MM / 2, -MM)),
            track("t2", "C", "F.Cu", (-3 * MM / 2, MM), (3 * MM / 2, MM)),
            track("t3", "C", "F.Cu", (-3 * MM / 2, -MM), (-3 * MM / 2, MM)),
        ],
    );
    b["nets"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "C", "class": "Default"}));
    let (result, events) = route_with(&b, &["A", "B"], json!({}), None);
    let order: Vec<&str> = events.iter().map(|e| e["net"].as_str().unwrap()).collect();
    assert_eq!(order, ["A", "B"]);
    assert_eq!(result["end"], "complete");
    assert_clear(&b, &result);
    // Ohne die Leiterbahnen entscheidet die Länge: B zuerst.
    b["tracks"] = json!([]);
    let (_, events) = route_with(&b, &["A", "B"], json!({}), None);
    let order: Vec<&str> = events.iter().map(|e| e["net"].as_str().unwrap()).collect();
    assert_eq!(order, ["B", "A"]);
}

/// Eine Lage, ringsum eine fremde Leiterbahn. B liegt quer zwischen den
/// Pads von A und reicht bis an den Zaun: Liegt B gerade, kommt A nicht
/// vorbei. Mit `room` ist unter A Platz für einen Umweg von B.
fn crossing_nets(room: bool) -> Value {
    let low = if room { -4 * MM } else { -MM };
    let mut b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R1.2", "A", 0, 10 * MM, "F.Cu"),
            pad("R2.1", "B", -3 * MM, 5 * MM, "F.Cu"),
            pad("R2.2", "B", 3 * MM, 5 * MM, "F.Cu"),
        ],
        vec![
            track("f1", "C", "F.Cu", (-4 * MM, low), (4 * MM, low)),
            track("f2", "C", "F.Cu", (4 * MM, low), (4 * MM, 11 * MM)),
            track("f3", "C", "F.Cu", (4 * MM, 11 * MM), (-4 * MM, 11 * MM)),
            track("f4", "C", "F.Cu", (-4 * MM, 11 * MM), (-4 * MM, low)),
        ],
    );
    b["nets"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "C", "class": "Default"}));
    b
}

/// @relation(RK-059, scope=function)
#[test]
fn open_net_comes_first_in_a_repeated_run() {
    // RK-059: Der erste Lauf legt das kürzere B gerade, A bleibt offen und
    // ein weiterer Durchgang hilft nicht. Der Kern wiederholt das Routing
    // mit A zuerst, B weicht um das Pad von A aus.
    let b = crossing_nets(true);
    let (result, events) = route_with(&b, &["A", "B"], json!({}), None);
    assert_eq!(result["end"], "complete");
    assert_eq!(result["attempts"], 2);
    let order: Vec<(u64, &str)> = events
        .iter()
        .filter(|e| e["pass"] == 1 && e["optimizing"] == false)
        .map(|e| (e["attempt"].as_u64().unwrap(), e["net"].as_str().unwrap()))
        .collect();
    assert_eq!(order, [(1, "B"), (1, "A"), (2, "A"), (2, "B")]);
    assert_clear(&b, &result);
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
    assert_eq!(connected_after(&b, &result, "B"), (2, 2));

    // Ohne Wiederholung bleibt es beim ersten Lauf.
    let (result, _) = route_with(&b, &["A", "B"], json!({"fallback_runs": 0}), None);
    assert_eq!(result["end"], "stagnation");
    assert_eq!(result["attempts"], 1);
    assert_eq!(result["nets"][0]["complete"], false);
    assert_eq!(result["nets"][1]["complete"], true);
}

/// @relation(RK-059, scope=function)
#[test]
fn best_run_is_kept() {
    // RK-059: Ohne Platz für den Umweg lässt jede Reihenfolge ein Netz
    // offen. Keine Wiederholung ist besser, das erste Ergebnis bleibt.
    let b = crossing_nets(false);
    let (result, events) = route_with(&b, &["A", "B"], json!({}), None);
    assert_ne!(result["end"], "complete");
    assert!(result["attempts"].as_u64().unwrap() >= 2);
    assert!(events.iter().any(|e| e["attempt"] == 2 && e["net"] == "A"));
    assert_eq!(result["nets"][0]["complete"], false);
    assert_eq!(result["nets"][1]["complete"], true);
    let nets: Vec<&str> = result["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["net"].as_str().unwrap())
        .collect();
    assert!(!nets.is_empty() && nets.iter().all(|&net| net == "B"));
    let (single, _) = route_with(&b, &["A", "B"], json!({"fallback_runs": 0}), None);
    assert_eq!(result["tracks"], single["tracks"]);
}

/// @relation(RK-059, scope=function)
#[test]
fn strategy_that_changes_nothing_is_skipped() {
    // RK-059: Eine Lage, A hat keinen Weg, B ist schon verbunden. Die
    // Reihenfolge kann sich nicht ändern, Vorzugsrichtungen gibt es nicht.
    let mut b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.2", "A", 10 * MM, 0, "F.Cu"),
            pad("R3.1", "B", 5 * MM, -6 * MM, "F.Cu"),
            pad("R3.2", "B", 5 * MM, 6 * MM, "F.Cu"),
        ],
        vec![track(
            "t1",
            "B",
            "F.Cu",
            (5 * MM, -6 * MM),
            (5 * MM, 6 * MM),
        )],
    );
    b["outline"] = json!([{"points": [[-5 * MM, -7 * MM], [15 * MM, -7 * MM], [15 * MM, 7 * MM],
                                      [-5 * MM, 7 * MM], [-5 * MM, -7 * MM]], "width": 0}]);
    // Mit halben Via-Kosten wäre der Lauf ein anderer: eine Wiederholung.
    let (result, _) = route_with(&b, &["A", "B"], json!({}), None);
    assert_eq!(result["attempts"], 2);
    // Kosten die Vias schon nichts, ändert keine Strategie etwas.
    let free = json!({"vias": {"cost": 0, "blind_cost": 0, "micro_cost": 0}});
    let (result, _) = route_with(&b, &["A", "B"], free, None);
    assert_eq!(result["attempts"], 1);
    assert_eq!(result["nets"][0]["complete"], false);
    let (result, _) = route_with(&b, &["A", "B"], json!({"vias": {"allowed": false}}), None);
    assert_eq!(result["attempts"], 1);
}

/// @relation(RK-059, RTE-041, scope=function)
#[test]
fn cancel_in_a_repeated_run_keeps_the_best_result() {
    // Abbruch im zweiten Lauf: Es bleibt das Ergebnis des ersten, und der
    // Lauf endet als abgebrochen.
    use digger_core::protocol::{respond, Request};
    use std::sync::atomic::{AtomicBool, Ordering};

    let b = crossing_nets(false);
    let request: Request = serde_json::from_value(json!({
        "schema": 1, "command": "route", "board": b, "nets": ["A", "B"]
    }))
    .unwrap();
    let cancel = AtomicBool::new(false);
    let response = respond(request, &cancel, &mut |event| {
        if serde_json::to_value(event).unwrap()["attempt"] == 2 {
            cancel.store(true, Ordering::Relaxed);
        }
    });
    let result = serde_json::to_value(response).unwrap()["result"].clone();
    assert_eq!(result["end"], "cancelled");
    assert_eq!(result["active"], Value::Null);
    assert_eq!(result["attempts"], 2);
    assert_eq!(result["nets"][1]["complete"], true);
    assert_clear(&b, &result);
}

/// @relation(RK-074, scope=function)
#[test]
fn violations_of_the_board_are_reported_and_not_increased() {
    // RK-074: Die Leiterbahn von B läuft 0,1 mm neben dem Pad R1.1 von A,
    // verlangt sind 0,2 mm. Zwei Leiterbahnen von B und C kreuzen sich.
    let mut b = board(
        &["F.Cu", "B.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "F.Cu"),
        ],
        vec![
            track("t1", "B", "F.Cu", (-3 * MM, 725_000), (3 * MM, 725_000)),
            track("t2", "B", "B.Cu", (20 * MM, -2 * MM), (20 * MM, 2 * MM)),
            track("t3", "C", "B.Cu", (18 * MM, 0), (22 * MM, 0)),
            // Auf verschiedenen Lagen übereinander: kein Verstoß.
            track("t4", "C", "F.Cu", (20 * MM, 5 * MM), (22 * MM, 5 * MM)),
            track("t5", "B", "B.Cu", (20 * MM, 5 * MM), (22 * MM, 5 * MM)),
            // Genau im verlangten Abstand: kein Verstoß.
            track("t6", "C", "F.Cu", (20 * MM, 8 * MM), (22 * MM, 8 * MM)),
            track(
                "t7",
                "B",
                "F.Cu",
                (20 * MM, 8 * MM + 450_000),
                (22 * MM, 8 * MM + 450_000),
            ),
        ],
    );
    b["nets"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "C", "class": "Default"}));
    let result = route(&b, &["A"]);
    assert_eq!(
        result["existing_violations"],
        json!([
            {"kind": "clearance",
             "a": {"kind": "pad", "id": "R1.1", "net": "A"},
             "b": {"kind": "track", "id": "t1", "net": "B"},
             "layer": "F.Cu", "clearance": CLEARANCE},
            {"kind": "clearance",
             "a": {"kind": "track", "id": "t2", "net": "B"},
             "b": {"kind": "track", "id": "t3", "net": "C"},
             "layer": "B.Cu", "clearance": CLEARANCE},
        ])
    );
    // Der Platinenrand läuft 0,2 mm neben der Leiterbahn t7 und weit weg
    // von allem anderen, verlangt sind 0,3 mm.
    let mut edged = b.clone();
    let y = 8 * MM + 450_000 + WIDTH / 2 + 200_000;
    edged["outline"] = json!([{"points": [[-30 * MM, y], [30 * MM, y]], "width": 0}]);
    let found = route(&edged, &["A"])["existing_violations"].clone();
    assert_eq!(found.as_array().unwrap().len(), 3);
    assert_eq!(
        found[2],
        json!({"kind": "edge", "a": {"kind": "track", "id": "t7", "net": "B"}, "b": null,
               "layer": "F.Cu", "clearance": EDGE})
    );
    // Das Netz am Pad mit dem Verstoß wird trotzdem verbunden, und das neue
    // Kupfer hält den Abstand zu allem ein: Es kommt kein Verstoß dazu.
    assert_eq!(result["nets"][0]["complete"], true);
    assert_clear(&b, &result);
    let mut after = b.clone();
    let tracks = after["tracks"].as_array_mut().unwrap();
    for (i, t) in result["tracks"].as_array().unwrap().iter().enumerate() {
        let (a, e) = (&t["start"], &t["end"]);
        tracks.push(
            json!({"id": format!("n{i}"), "net": "A", "layer": t["layer"],
                           "start": a, "end": e, "width": t["width"]}),
        );
    }
    let again = route(&after, &["A"]);
    assert_eq!(again["existing_violations"], result["existing_violations"]);
    // Mit einem eigenen Abstand des Pads von 0,05 mm ist die Leiterbahn
    // von B weit genug weg: Wie in KiCad geht der eigene Abstand vor denen
    // der Netzklassen.
    let mut own = b.clone();
    own["pads"][0]["clearance"] = json!(50_000);
    let found = route(&own, &["A"])["existing_violations"].clone();
    assert_eq!(found.as_array().unwrap().len(), 1);
    assert_eq!(found[0]["a"]["id"], "t2");
    // Zwei Pads im Abstand von 0,1 mm: Nennt nur eines einen eigenen
    // Abstand, gilt dieser, nennen beide einen, der größere.
    let near = |first: Value, second: Value| {
        let mut b = board(
            &["F.Cu"],
            vec![
                pad("JP1.1", "A", 0, 0, "F.Cu"),
                pad("JP1.2", "B", 1_100_000, 0, "F.Cu"),
            ],
            vec![],
        );
        b["pads"][0]["clearance"] = first;
        b["pads"][1]["clearance"] = second;
        route(&b, &["A"])["existing_violations"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(near(Value::Null, Value::Null), 1);
    assert_eq!(near(json!(100_000), Value::Null), 0);
    assert_eq!(near(json!(100_000), json!(100_000)), 0);
    assert_eq!(near(json!(100_000), json!(150_000)), 1);
    // Wie in KiCad darf bis zu 0,5 µm fehlen.
    assert_eq!(near(json!(100_400), Value::Null), 0);
    assert_eq!(near(json!(100_600), Value::Null), 1);
    // Die Leiterbahnen eines differentiellen Paars dürfen einander und dem
    // Pad des anderen Netzes näher sein, die Pads einander nicht.
    let mut pair = board(
        &["F.Cu"],
        vec![
            pad("J1.1", "D+", 0, 0, "F.Cu"),
            pad("J1.2", "D-", 0, 1_100_000, "F.Cu"),
        ],
        vec![
            track("p", "D+", "F.Cu", (0, 0), (5 * MM, 0)),
            track("n", "D-", "F.Cu", (700_000, 350_000), (5 * MM, 350_000)),
        ],
    );
    pair["nets"] = json!([{"name": "D+", "class": "Default", "spec": {"pair": "D-"}},
                          {"name": "D-", "class": "Default", "spec": {"pair": "D+"}}]);
    // Ohne die Angabe am Netz zählt der Name: D+ und D- sind ein Paar.
    let mut named = pair.clone();
    named["nets"] = json!([{"name": "D+", "class": "Default"}, {"name": "D-", "class": "Default"}]);
    assert_eq!(
        route(&named, &[])["existing_violations"],
        route(&pair, &[])["existing_violations"]
    );
    let found = route(&pair, &[])["existing_violations"].clone();
    let kinds: Vec<(&str, &str)> = found
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            (
                v["a"]["kind"].as_str().unwrap(),
                v["b"]["kind"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(kinds, [("pad", "pad")]);
    // Kreuzen sich die Leiterbahnen des Paars, ist das ein Kurzschluss:
    // Er wird gemeldet, verlangt ist dort kein Abstand.
    let mut shorted = pair.clone();
    shorted["tracks"].as_array_mut().unwrap().push(track(
        "x",
        "D-",
        "F.Cu",
        (3 * MM, -MM),
        (3 * MM, 350_000),
    ));
    let found = route(&shorted, &[])["existing_violations"].clone();
    assert_eq!(found.as_array().unwrap().len(), 2);
    assert_eq!(
        found[1],
        json!({"kind": "clearance", "a": {"kind": "track", "id": "p", "net": "D+"},
               "b": {"kind": "track", "id": "x", "net": "D-"},
               "layer": "F.Cu", "clearance": 0})
    );
    // Ein Via ist ein einzelner Punkt mit Radius: Auch sein Abstand zu
    // Leiterbahn, Pad und anderem Via wird geprüft.
    let mut vias = board(
        &["F.Cu", "B.Cu"],
        vec![pad("R1.1", "A", 0, 3 * MM, "B.Cu")],
        vec![track("t", "A", "F.Cu", (-2 * MM, 0), (2 * MM, 0))],
    );
    let via = |id: &str, x: i64, y: i64| {
        json!({"id": id, "net": "B", "position": [x, y], "diameter": VIA, "drill": 300_000,
               "layers": ["F.Cu", "B.Cu"]})
    };
    let reach = VIA / 2 + CLEARANCE - 50_000;
    vias["vias"] = json!([
        via("v1", 0, WIDTH / 2 + reach),
        via("v2", 0, 3 * MM - MM / 2 - reach),
        via("v3", 10 * MM, 0),
        via("v4", 10 * MM + VIA + CLEARANCE, 0),
    ]);
    vias["vias"][3]["net"] = json!("A");
    let found = route(&vias, &[])["existing_violations"].clone();
    let ids: Vec<(&str, &str)> = found
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            (
                v["a"]["id"].as_str().unwrap(),
                v["b"]["id"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(ids, [("R1.1", "v2"), ("t", "v1")]);
    vias["vias"][3]["position"] = json!([10 * MM + VIA + CLEARANCE - 50_000, 0]);
    let found = route(&vias, &[])["existing_violations"].clone();
    assert_eq!(found.as_array().unwrap().len(), 3);
    assert_eq!(found[2]["a"]["id"], "v4");
    assert_eq!(found[2]["b"]["id"], "v3");
    // Verlangt ein Pad keinen Abstand, bleibt Kupfer, das es überlappt,
    // ein Kurzschluss und wird gemeldet.
    let mut zero = board(
        &["F.Cu"],
        vec![
            pad("JP1.1", "A", 0, 0, "F.Cu"),
            pad("JP1.2", "B", 900_000, 0, "F.Cu"),
        ],
        vec![],
    );
    zero["pads"][0]["clearance"] = json!(0);
    let found = route(&zero, &[])["existing_violations"].clone();
    assert_eq!(found.as_array().unwrap().len(), 1);
    assert_eq!(found[0]["clearance"], 0);
    zero["pads"][1]["position"] = json!([1_100_000, 0]);
    zero["pads"][1]["shapes"][0]["polygons"] = json!([rect(1_100_000, 0, MM, MM)]);
    assert_eq!(route(&zero, &[])["existing_violations"], json!([]));
    // Neues Kupfer hält auch den eigenen Abstand eines fremden Pads ein,
    // wenn er größer ist als der der Netzklassen.
    let mut wide = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "F.Cu"),
            pad("TP1.1", "B", 5 * MM, MM, "F.Cu"),
        ],
        vec![],
    );
    wide["pads"][2]["clearance"] = json!(MM);
    let result = route(&wide, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    let tracks = wide["tracks"].as_array_mut().unwrap();
    for (i, t) in result["tracks"].as_array().unwrap().iter().enumerate() {
        tracks.push(
            json!({"id": format!("n{i}"), "net": "A", "layer": t["layer"],
                   "start": t["start"], "end": t["end"], "width": t["width"]}),
        );
    }
    assert_eq!(route(&wide, &["A"])["existing_violations"], json!([]));
    // Eine Platine ohne Verstoß meldet keinen.
    let clean = board(&["F.Cu"], vec![pad("R1.1", "A", 0, 0, "F.Cu")], vec![]);
    assert_eq!(route(&clean, &["A"])["existing_violations"], json!([]));
}

/// @relation(RK-075, scope=function)
#[test]
fn input_order_does_not_change_the_result() {
    // RK-075: KiCad darf die Netze in anderer Reihenfolge liefern.
    let pads = (0..6)
        .flat_map(|i| {
            let net = if i % 2 == 0 { "A" } else { "B" };
            [
                tht(&format!("J1.{i}"), net, i * 2_540_000, 0),
                tht(&format!("J2.{i}"), net, (5 - i) * 2_540_000, 12 * MM),
            ]
        })
        .collect();
    let b = board(&["F.Cu", "B.Cu"], pads, vec![]);
    let forward = route(&b, &["A", "B"]);
    let backward = route(&b, &["B", "A"]);
    assert_eq!(forward["tracks"], backward["tracks"]);
    assert_eq!(forward["vias"], backward["vias"]);
}

/// Ein Netz ohne Weg (Leiterbahn quer über die einlagige Platine) und eines
/// mit Weg.
fn blocked_and_free() -> Value {
    let mut b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.2", "A", 10 * MM, 0, "F.Cu"),
            pad("R3.1", "P", 0, 3 * MM, "F.Cu"),
            pad("R3.2", "P", 3 * MM, 3 * MM, "F.Cu"),
        ],
        vec![track(
            "t1",
            "B",
            "F.Cu",
            (5 * MM, -6 * MM),
            (5 * MM, 6 * MM),
        )],
    );
    b["outline"] = json!([{"points": [[-5 * MM, -6 * MM], [15 * MM, -6 * MM], [15 * MM, 6 * MM],
                                      [-5 * MM, 6 * MM], [-5 * MM, -6 * MM]], "width": 0}]);
    b
}

/// @relation(RK-050, RK-073, scope=function)
#[test]
fn open_connections_are_tried_again_a_limited_number_of_times() {
    // RK-050, RK-073: drei Versuche, dann gibt der Kern die Verbindung auf.
    let (result, events) = route_with(
        &blocked_and_free(),
        &["A", "P"],
        json!({"max_passes": 10, "stagnation_passes": 10, "fallback_runs": 0}),
        None,
    );
    let passes: Vec<(u64, &str)> = events
        .iter()
        .map(|e| (e["pass"].as_u64().unwrap(), e["net"].as_str().unwrap()))
        .collect();
    assert_eq!(passes, [(1, "P"), (1, "A"), (2, "A"), (3, "A")]);
    assert_eq!(result["passes"], 3);
    assert_eq!(result["end"], "passes");
    assert_eq!(result["nets"][0]["complete"], false);
    assert_eq!(result["nets"][0]["search_limit"], false);
    assert_eq!(result["nets"][1]["complete"], true);
}

/// @relation(RK-070, scope=function)
#[test]
fn passes_without_improvement_end_the_run() {
    // RK-070: Der zweite Durchgang bringt nichts, ein dritter beginnt nicht.
    let (result, _) = route_with(
        &blocked_and_free(),
        &["A", "P"],
        json!({"max_passes": 10, "stagnation_passes": 1}),
        None,
    );
    assert_eq!(result["passes"], 2);
    assert_eq!(result["end"], "stagnation");
}

/// @relation(RK-070, scope=function)
#[test]
fn the_number_of_passes_is_limited() {
    let (result, _) = route_with(
        &blocked_and_free(),
        &["A", "P"],
        json!({"max_passes": 1}),
        None,
    );
    assert_eq!(result["passes"], 1);
    assert_eq!(result["end"], "passes");
    assert_eq!(result["nets"][1]["complete"], true);
}

/// @relation(RK-070, RK-071, scope=function)
#[test]
fn time_limit_ends_the_run_with_what_is_laid() {
    let (result, events) = route_with(
        &three_nets(),
        &["A", "B", "C"],
        json!({"time_limit_ms": 0}),
        None,
    );
    assert_eq!(result["end"], "time_limit");
    assert!(events.is_empty());
    assert_eq!(result["tracks"].as_array().unwrap().len(), 0);
    assert_eq!(result["nets"][0]["complete"], false);
    // Nicht versucht ist kein Beweis, dass es keinen Weg gibt.
    assert_eq!(result["nets"][0]["search_limit"], true);
}

/// @relation(RTE-041, RTE-042, scope=function)
#[test]
fn cancel_keeps_what_is_laid_so_far() {
    // RTE-041: Abbruch, sobald der Kern das zweite Netz beginnt. Was bis
    // dahin verlegt ist, bleibt.
    let b = three_nets();
    let (result, events) = route_with(&b, &["A", "B", "C"], json!({}), Some(2));
    assert_eq!(result["end"], "cancelled");
    assert_eq!(events.len(), 2);
    // Das Netz, an dem der Kern gerade arbeitete (RTE-042).
    assert_eq!(result["active"], "C");
    assert_eq!(result["nets"][1]["complete"], true);
    assert_eq!(result["nets"][0]["complete"], false);
    assert_eq!(result["nets"][2]["complete"], false);
    assert_eq!(result["tracks"].as_array().unwrap().len(), 1);
    assert_eq!(result["tracks"][0]["net"], "B");
    assert_clear(&b, &result);
}

// ---------------------------------------------------------------------------
// Sperrflächen und Kupferflächen

fn keepout(layers: &[&str], polygon: Value, tracks: bool, vias: bool) -> Value {
    json!({"id": "ko", "layers": layers, "polygons": [polygon], "tracks": tracks, "vias": vias})
}

/// Kleinster Abstand einer neuen Leiterbahn auf einer der Lagen zum Rechteck.
fn gap_to_rect(result: &Value, layers: &[&str], cx: i64, cy: i64, w: i64, h: i64) -> f64 {
    let ring: Vec<P> = rect(cx, cy, w, h)["outline"]
        .as_array()
        .unwrap()
        .iter()
        .map(point)
        .collect();
    result["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| layers.contains(&t["layer"].as_str().unwrap()))
        .map(|t| segment_ring(point(&t["start"]), point(&t["end"]), &ring))
        .fold(f64::INFINITY, f64::min)
}

/// @relation(RK-030, scope=function)
#[test]
fn tracks_stay_out_of_a_keepout() {
    // RK-030: Die Sperrfläche liegt zwischen den Pads, nur auf F.Cu.
    let mut b = board(
        &["F.Cu", "B.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "F.Cu"),
        ],
        vec![],
    );
    b["keepouts"] = json!([keepout(
        &["F.Cu", "F.SilkS"],
        rect(5 * MM, 0, 2 * MM, 6 * MM),
        true,
        false
    )]);
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    // Die Leiterbahn darf auch mit ihrer Breite nicht hineinragen.
    let gap = gap_to_rect(&result, &["F.Cu"], 5 * MM, 0, 2 * MM, 6 * MM);
    assert!(
        gap >= (WIDTH / 2) as f64,
        "Leiterbahn in der Sperrfläche: {gap}"
    );
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
    assert_clear(&b, &result);

    // Dieselbe Fläche nur für Vias: Die Leiterbahn läuft gerade durch.
    b["keepouts"][0]["tracks"] = json!(false);
    b["keepouts"][0]["vias"] = json!(true);
    let result = route(&b, &["A"]);
    assert_eq!(result["tracks"].as_array().unwrap().len(), 1);

    // Eine Sperrfläche, die keine Kupferlage nennt, gilt für den Kern nicht.
    b["keepouts"] = json!([keepout(
        &["F.SilkS"],
        rect(5 * MM, 0, 2 * MM, 6 * MM),
        true,
        true
    )]);
    let result = route(&b, &["A"]);
    assert_eq!(result["tracks"].as_array().unwrap().len(), 1);
}

/// @relation(RK-030, scope=function)
#[test]
fn keepout_on_all_layers_blocks_the_way() {
    let mut b = board(
        &["F.Cu", "B.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "F.Cu"),
        ],
        vec![],
    );
    b["outline"] = json!([{"points": [[-5 * MM, -6 * MM], [15 * MM, -6 * MM], [15 * MM, 6 * MM],
                                      [-5 * MM, 6 * MM], [-5 * MM, -6 * MM]], "width": 0}]);
    b["keepouts"] = json!([keepout(
        &["F.Cu", "B.Cu"],
        rect(5 * MM, 0, 2 * MM, 12 * MM),
        true,
        false
    )]);
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], false);
    assert_eq!(result["tracks"].as_array().unwrap().len(), 0);
}

/// @relation(RK-030, scope=function)
#[test]
fn vias_stay_out_of_a_via_keepout() {
    // Der Weg braucht ein Via: Das Ziel liegt auf der anderen Lage. Um die
    // Mitte des Wegs sind Vias verboten.
    let mut b = board(
        &["F.Cu", "B.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "B.Cu"),
        ],
        vec![],
    );
    b["keepouts"] = json!([keepout(
        &["F.Cu"],
        rect(5 * MM, 0, 6 * MM, 6 * MM),
        false,
        true
    )]);
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    let vias = result["vias"].as_array().unwrap();
    assert_eq!(vias.len(), 1);
    let at = point(&vias[0]["position"]);
    let ring: Vec<P> = rect(5 * MM, 0, 6 * MM, 6 * MM)["outline"]
        .as_array()
        .unwrap()
        .iter()
        .map(point)
        .collect();
    let gap = segment_ring(at, at, &ring);
    assert!(gap >= (VIA / 2) as f64, "Via in der Sperrfläche: {gap}");
    let outside = (at.0 - 5.0 * MM as f64).abs() > 3.0 * MM as f64 || at.1.abs() > 3.0 * MM as f64;
    assert!(outside, "Via in der Sperrfläche: {at:?}");
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
}

/// @relation(RK-030, scope=function)
#[test]
fn keepout_blocks_only_its_own_shape() {
    // Eine Sperrfläche in L-Form. R2.1 liegt in der Ecke, die das L frei
    // lässt. Sperrte der Kern das umschließende Rechteck, wäre das Pad nicht
    // zu erreichen.
    let mut b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, -2 * MM, "F.Cu"),
            pad("R2.1", "A", 5 * MM, -2 * MM, "F.Cu"),
        ],
        vec![],
    );
    let l = json!({"outline": [
        [3 * MM, MM], [7 * MM, MM], [7 * MM, -6 * MM], [8 * MM, -6 * MM],
        [8 * MM, 2 * MM], [3 * MM, 2 * MM]
    ]});
    b["keepouts"] = json!([keepout(&["F.Cu"], l, true, true)]);
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(result["tracks"].as_array().unwrap().len(), 1);
    assert!(length(&result) <= 5.0 * MM as f64, "{}", length(&result));
}

fn zone(net: &str, layer: &str, polygon: Value) -> Value {
    json!({"id": format!("zone-{net}-{layer}"), "net": net,
           "fills": [{"layer": layer, "polygons": [polygon]}]})
}

/// @relation(RK-032, scope=function)
#[test]
fn pads_join_the_plane_of_their_net_with_a_via() {
    // RK-032: Zwei Pads auf F.Cu, weit auseinander. Auf B.Cu liegt die
    // Fläche des Netzes. Je ein Via ist kürzer als die Leiterbahn.
    let mut b = board(
        &["F.Cu", "B.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 40 * MM, 0, "F.Cu"),
        ],
        vec![],
    );
    b["zones"] = json!([zone("A", "B.Cu", rect(20 * MM, 0, 60 * MM, 20 * MM))]);
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true, "{}", result["nets"][0]);
    assert_eq!(result["vias"].as_array().unwrap().len(), 2);
    assert!(length(&result) < 6.0 * MM as f64, "{}", length(&result));
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
    assert_clear(&b, &result);
}

/// @relation(RK-036, scope=function)
#[test]
fn class_with_loops_gets_tracks_despite_the_plane() {
    // RK-036: Die Fläche auf F.Cu verbindet beide Pads schon. Ohne die
    // Einstellung bleibt es dabei.
    let mut b = board(
        &["F.Cu", "B.Cu"],
        vec![tht("J1.1", "A", 0, 0), tht("J2.1", "A", 10 * MM, 0)],
        vec![],
    );
    b["zones"] = json!([zone("A", "F.Cu", rect(5 * MM, 0, 30 * MM, 20 * MM))]);
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true, "{result}");
    assert_eq!(result["tracks"].as_array().unwrap().len(), 0);
    // Mit Schleifen für die Netzklasse verlegt der Kern die Leiterbahn dazu.
    let (result, _) = route_with(&b, &["A"], json!({"loop_classes": ["Default"]}), None);
    assert_eq!(result["nets"][0]["complete"], true, "{result}");
    assert_eq!(result["tracks"].as_array().unwrap().len(), 1);
    assert_clear(&b, &result);
    // Ein zweiter Lauf findet die Leiterbahn vor und verlegt nichts mehr.
    let mut again = b.clone();
    let mut laid = result["tracks"][0].clone();
    laid["id"] = json!("t-new");
    again["tracks"] = json!([laid]);
    let (result, _) = route_with(&again, &["A"], json!({"loop_classes": ["Default"]}), None);
    assert_eq!(result["tracks"].as_array().unwrap().len(), 0);
}

/// @relation(RK-036, scope=function)
#[test]
fn near_pads_are_joined_directly_despite_the_plane() {
    // Die Leiterbahn von 2 mm kostet weniger als zwei Vias.
    let mut b = board(
        &["F.Cu", "B.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 3 * MM, 0, "F.Cu"),
        ],
        vec![],
    );
    b["zones"] = json!([zone("A", "B.Cu", rect(0, 0, 60 * MM, 20 * MM))]);
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(result["vias"].as_array().unwrap().len(), 0);
    assert_eq!(result["tracks"].as_array().unwrap().len(), 1);
}

/// @relation(RK-032, scope=function)
#[test]
fn pad_joins_the_plane_on_its_own_layer_with_a_track() {
    // Die Fläche spart das Pad R2.1 aus (keine Verbindung), R1.1 hängt an
    // ihr. Eine kurze Leiterbahn in die Fläche schließt R2.1 an.
    let mut b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 20 * MM, 0, "F.Cu"),
        ],
        vec![],
    );
    b["zones"] = json!([zone("A", "F.Cu", rect(5 * MM, 0, 14 * MM, 10 * MM))]);
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(result["vias"].as_array().unwrap().len(), 0);
    // Von R2.1 bis in die Fläche, nicht bis zu R1.1.
    assert!(length(&result) < 10.0 * MM as f64, "{}", length(&result));
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
}

/// @relation(RTE-011, scope=function)
#[test]
fn plane_without_pads_is_no_open_connection() {
    // Eine Fläche des Netzes, die niemand erreicht, macht das Netz nicht
    // unvollständig: Verbunden sein müssen die Endpunkte.
    let mut b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 3 * MM, 0, "F.Cu"),
        ],
        vec![],
    );
    b["zones"] = json!([zone("A", "F.Cu", rect(40 * MM, 40 * MM, 5 * MM, 5 * MM))]);
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(result["end"], "complete");
    assert_eq!(result["tracks"].as_array().unwrap().len(), 1);
}

/// Netz A quer über einen Streifen der Fläche von B, an dem zwei Pads von B
/// hängen: bei `y` oben und unten.
fn strip(upper: i64, lower: i64) -> Value {
    let mut b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "F.Cu"),
            pad("C1.1", "B", 5 * MM, upper, "F.Cu"),
            pad("C2.1", "B", 5 * MM, lower, "F.Cu"),
        ],
        vec![],
    );
    b["zones"] = json!([zone("B", "F.Cu", rect(5 * MM, 0, 2 * MM, 20 * MM))]);
    b
}

/// Sperrflächen rund um die Pads von `strip`, die nur den Weg durch den
/// Streifen lassen.
fn fence(layers: &[&str]) -> Vec<Value> {
    [
        rect(5 * MM, -14 * MM, 40 * MM, 10 * MM),
        rect(5 * MM, 14 * MM, 40 * MM, 10 * MM),
        rect(-16 * MM, 0, 2 * MM, 40 * MM),
        rect(26 * MM, 0, 2 * MM, 40 * MM),
    ]
    .into_iter()
    .map(|area| keepout(layers, area, true, true))
    .collect()
}

/// @relation(RK-034, scope=function)
#[test]
fn track_goes_around_a_plane_it_would_cut() {
    // RK-034: Der gerade Weg trennte C1.1 und C2.1 voneinander. Um den
    // Streifen herum bleibt die Fläche ganz.
    let b = strip(-8 * MM, 8 * MM);
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(result["cut_zones"], json!([]));
    assert_eq!(result["crossed_zones"], json!([]));
    assert!(length(&result) > 20.0 * MM as f64, "{}", length(&result));
    assert_clear(&b, &result);
}

/// @relation(RK-034, scope=function)
#[test]
fn crossing_a_plane_is_fine_while_its_pads_stay_together() {
    // Beide Pads von B liegen auf derselben Seite der Leiterbahn.
    let b = strip(-8 * MM, -5 * MM);
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(result["tracks"].as_array().unwrap().len(), 1);
    assert_eq!(result["cut_zones"], json!([]));
    assert_eq!(result["crossed_zones"], json!(["B"]));
}

/// @relation(RK-034, scope=function)
#[test]
fn unavoidable_cut_is_reported_with_its_pads() {
    // Sperrflächen über und unter dem Streifen: Es gibt nur den Weg durch
    // die Fläche. Die Verbindung geht vor, die Insel wird gemeldet. Zwei
    // weitere Sperrflächen nehmen B den Weg um A herum.
    let mut b = strip(-8 * MM, 8 * MM);
    let mut keepouts = fence(&["F.Cu"]);
    for x in [-12 * MM / 10, 112 * MM / 10] {
        keepouts.push(keepout(&["F.Cu"], rect(x, 0, MM, 20 * MM), true, true));
    }
    b["keepouts"] = json!(keepouts);
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    let cut = result["cut_zones"].as_array().unwrap();
    assert_eq!(cut.len(), 1, "{}", result["cut_zones"]);
    assert_eq!(cut[0]["net"], "B");
    assert_eq!(cut[0]["layer"], "F.Cu");
    // Zwei Pads, die auseinanderfallen: Beide sind gemeldet.
    let pads: Vec<&str> = cut[0]["pads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pad| pad["component"].as_str().unwrap())
        .collect();
    assert_eq!(pads, ["C1", "C2"]);
}

/// @relation(RK-034, UR-015, scope=function)
#[test]
fn pads_cut_off_a_plane_are_joined_again_with_a_track() {
    // Der einzige Weg von A zerteilt die Fläche von B. Die Pads von B
    // gelten danach als offen, und der Kern verbindet sie mit einer
    // Leiterbahn um A herum, auch wenn B nicht gewählt war. Dann bleibt
    // kein Hinweis.
    let mut b = strip(-8 * MM, 8 * MM);
    b["keepouts"] = json!(fence(&["F.Cu"]));
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"].as_array().unwrap().len(), 2);
    for net in result["nets"].as_array().unwrap() {
        assert_eq!(net["complete"], true, "{net}");
    }
    assert_eq!(result["end"], "complete");
    assert_eq!(result["cut_zones"], json!([]));
    assert!(
        result["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|track| track["net"] == "B"),
        "{}",
        result["tracks"]
    );
    assert_clear(&b, &result);
}

/// @relation(RK-034, RK-043, scope=function)
#[test]
fn excluded_net_is_not_joined_again() {
    // B gehört zu einer ausgeschlossenen Netzklasse: Der Kern legt für B
    // keine Leiterbahn und meldet die abgetrennten Pads.
    let mut b = strip(-8 * MM, 8 * MM);
    b["keepouts"] = json!(fence(&["F.Cu"]));
    b["nets"][1]["class"] = json!("Power");
    let options = json!({"exclude_classes": ["Power"]});
    let (result, _) = route_with(&b, &["A"], options, None);
    assert_eq!(result["nets"].as_array().unwrap().len(), 1);
    assert_eq!(result["nets"][0]["complete"], true);
    assert!(result["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .all(|track| track["net"] == "A"));
    assert_eq!(result["cut_zones"][0]["net"], "B");
}

/// @relation(RK-034, scope=function)
#[test]
fn second_layer_spares_the_plane() {
    // Mit einer zweiten Lage führt der Weg unter dem Streifen durch.
    let mut b = strip(-8 * MM, 8 * MM);
    b["layers"] = json!([{"name": "F.Cu"}, {"name": "B.Cu"}]);
    b["keepouts"] = json!(fence(&["F.Cu"]));
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(result["vias"].as_array().unwrap().len(), 2);
    assert_eq!(result["cut_zones"], json!([]));
    assert_clear(&b, &result);
}

/// A hängt erst durch das Routen an seinem Streifen: R1.1 liegt in ihm,
/// R2.1 kommt mit einer Leiterbahn dazu. B will quer durch den Streifen,
/// zwischen den beiden Anschlüssen. Seine Pads liegen bei `-x` und `10 mm + x`.
fn joined_strip(x: i64) -> Value {
    let mut b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 5 * MM, -8 * MM, "F.Cu"),
            pad("R2.1", "A", 8 * MM, 8 * MM, "F.Cu"),
            pad("C1.1", "B", -x, 0, "F.Cu"),
            pad("C2.1", "B", 10 * MM + x, 0, "F.Cu"),
        ],
        vec![],
    );
    b["zones"] = json!([zone("A", "F.Cu", rect(5 * MM, 0, 2 * MM, 20 * MM))]);
    b
}

/// @relation(RK-034, scope=function)
#[test]
fn pad_joined_to_a_plane_during_the_run_is_protected() {
    // B ist das längere Netz und kommt nach A an die Reihe. Der gerade Weg
    // trennte R2.1 von R1.1: B weicht aus.
    let b = joined_strip(5 * MM);
    let result = route(&b, &["A", "B"]);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(result["nets"][1]["complete"], true);
    assert_eq!(result["cut_zones"], json!([]));
    // Keine Leiterbahn im Streifen zwischen den beiden Anschlüssen.
    let between = gap_to_rect(&result, &["F.Cu"], 5 * MM, 0, 2 * MM, 15 * MM);
    assert!(between >= (WIDTH / 2) as f64, "{between}");
    assert_clear(&b, &result);
}

/// @relation(RK-032, scope=function)
#[test]
fn plane_behind_new_copper_is_no_target() {
    // B ist das kürzere Netz und liegt schon quer im Streifen, wenn A an
    // die Reihe kommt. Ein Anschluss von R2.1 an das obere Stück des
    // Streifens hinge nach dem Füllen nicht mehr an R1.1: A führt die
    // Leiterbahn deshalb bis zum Pad.
    let b = joined_strip(0);
    let result = route(&b, &["A", "B"]);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(result["cut_zones"], json!([]));
    let at_pad = result["tracks"].as_array().unwrap().iter().any(|t| {
        t["net"] == "A"
            && [&t["start"], &t["end"]].into_iter().map(point).any(|p| {
                (p.0 - 5.0 * MM as f64).abs() <= 0.5 * MM as f64
                    && (p.1 + 8.0 * MM as f64).abs() <= 0.5 * MM as f64
            })
    });
    assert!(at_pad, "{}", result["tracks"]);
    assert_clear(&b, &result);
}

// ---------------------------------------------------------------------------
// Pads

/// SMD-Pad mit freien Maßen.
fn pad_of(id: &str, net: &str, x: i64, y: i64, w: i64, h: i64, layer: &str) -> Value {
    let (component, number) = id.split_once('.').unwrap();
    json!({
        "id": id, "net": net, "component": component, "number": number, "position": [x, y],
        "shapes": [{"layer": layer, "polygons": [rect(x, y, w, h)]}]
    })
}

/// Kreuzt eine neue Leiterbahn die Strecke `c`-`d`?
fn crosses(result: &Value, c: P, d: P) -> bool {
    result["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| crossing(point(&t["start"]), point(&t["end"]), c, d))
}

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

// ---------------------------------------------------------------------------
// Einstellungen des Laufs

fn layers_of(result: &Value) -> Vec<&str> {
    let mut layers: Vec<&str> = result["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["layer"].as_str().unwrap())
        .collect();
    layers.sort();
    layers.dedup();
    layers
}

/// Zwei durchkontaktierte Pads, 20 mm auseinander, auf zwei Lagen.
fn two_layers() -> Value {
    board(
        &["F.Cu", "B.Cu"],
        vec![tht("J1.1", "A", 0, 0), tht("J2.1", "A", 20 * MM, 0)],
        vec![],
    )
}

/// @relation(RTE-020, scope=function)
#[test]
fn excluded_layer_carries_no_track() {
    for (excluded, used) in [("F.Cu", "B.Cu"), ("B.Cu", "F.Cu")] {
        let options = json!({"layers": [{"name": excluded, "usage": "exclude"}]});
        let (result, _) = route_with(&two_layers(), &["A"], options, None);
        assert_eq!(result["nets"][0]["complete"], true);
        assert_eq!(layers_of(&result), [used]);
    }
}

/// @relation(RTE-020, scope=function)
#[test]
fn pad_on_an_excluded_layer_stays_open() {
    let b = board(
        &["F.Cu", "B.Cu"],
        vec![pad("R1.1", "A", 0, 0, "F.Cu"), tht("J1.1", "A", 10 * MM, 0)],
        vec![],
    );
    let options = json!({"layers": [{"name": "F.Cu", "usage": "exclude"}]});
    let (result, _) = route_with(&b, &["A"], options, None);
    assert_eq!(result["nets"][0]["complete"], false);
    assert_eq!(result["tracks"].as_array().unwrap().len(), 0);
    assert_eq!(result["vias"].as_array().unwrap().len(), 0);
}

/// @relation(RK-016, scope=function)
#[test]
fn via_in_the_pad_is_a_setting() {
    // RK-016: Mit der Erlaubnis sitzt das Via im Pad, und die Leiterbahn
    // läuft auf der anderen Lage.
    let b = board(
        &["F.Cu", "B.Cu"],
        vec![pad("R1.1", "A", 0, 0, "F.Cu"), tht("J1.1", "A", 10 * MM, 0)],
        vec![],
    );
    let options = json!({
        "layers": [{"name": "F.Cu", "usage": "exclude"}],
        "vias": {"in_pad": true}
    });
    let (result, _) = route_with(&b, &["A"], options, None);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(result["vias"][0]["position"], json!([0, 0]));
    assert_eq!(layers_of(&result), ["B.Cu"]);
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
}

/// @relation(RTE-021, scope=function)
#[test]
fn avoided_layer_is_used_only_when_nothing_else_works() {
    let options = json!({"layers": [{"name": "B.Cu", "usage": "avoid"}]});
    let (result, _) = route_with(&two_layers(), &["A"], options.clone(), None);
    assert_eq!(layers_of(&result), ["F.Cu"]);

    // Eine fremde Leiterbahn quer über die Platine versperrt die obere Lage.
    let mut b = two_layers();
    b["outline"] = json!([{"points": [
        [-5 * MM, -5 * MM], [25 * MM, -5 * MM], [25 * MM, 5 * MM], [-5 * MM, 5 * MM],
        [-5 * MM, -5 * MM]
    ], "width": 0}]);
    b["tracks"] = json!([track(
        "t1",
        "B",
        "F.Cu",
        (10 * MM, -5 * MM),
        (10 * MM, 5 * MM)
    )]);
    let (result, _) = route_with(&b, &["A"], options, None);
    assert_eq!(result["nets"][0]["complete"], true);
    assert!(layers_of(&result).contains(&"B.Cu"));
    assert_clear(&b, &result);
}

/// @relation(RTE-022, scope=function)
#[test]
fn preferred_layer_takes_the_tracks() {
    for preferred in ["F.Cu", "B.Cu"] {
        let options = json!({"layers": [{"name": preferred, "usage": "prefer"}]});
        let (result, _) = route_with(&two_layers(), &["A"], options, None);
        assert_eq!(result["nets"][0]["complete"], true);
        assert_eq!(layers_of(&result), [preferred]);
    }
}

/// @relation(RTE-023, scope=function)
#[test]
fn track_follows_the_direction_of_its_layer() {
    // RTE-023: Die Verbindung läuft waagrecht, also auf der Lage dafür.
    for (horizontal, vertical) in [("F.Cu", "B.Cu"), ("B.Cu", "F.Cu")] {
        let options = json!({"layers": [
            {"name": horizontal, "direction": "horizontal"},
            {"name": vertical, "direction": "vertical"}
        ]});
        let (result, _) = route_with(&two_layers(), &["A"], options, None);
        assert_eq!(layers_of(&result), [horizontal]);
    }
}

/// @relation(RTE-020, scope=function)
#[test]
fn unknown_layer_in_the_options_is_an_error() {
    let request = json!({
        "schema": 1, "command": "route", "board": two_layers(), "nets": ["A"],
        "options": {"layers": [{"name": "In7.Cu", "usage": "avoid"}]}
    });
    let response = serde_json::to_value(handle(&request.to_string())).unwrap();
    assert_eq!(response["ok"], false);
    assert_eq!(response["error"]["code"], "invalid_board");
}

/// @relation(RK-024, scope=function)
#[test]
fn vias_can_be_forbidden() {
    let b = board(
        &["F.Cu", "B.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "B.Cu"),
        ],
        vec![],
    );
    let (result, _) = route_with(&b, &["A"], json!({"vias": {"allowed": false}}), None);
    assert_eq!(result["nets"][0]["complete"], false);
    assert_eq!(result["vias"].as_array().unwrap().len(), 0);
}

/// @relation(RK-022, scope=function)
#[test]
fn via_cost_decides_between_via_and_detour() {
    // RK-022: Um die fremde Leiterbahn herum sind es gut 26 mm, unten durch
    // 10 mm und zwei Vias.
    let b = board(
        &["F.Cu", "B.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "F.Cu"),
        ],
        vec![track(
            "t1",
            "B",
            "F.Cu",
            (5 * MM, -12 * MM),
            (5 * MM, 12 * MM),
        )],
    );
    let (cheap, _) = route_with(&b, &["A"], json!({"vias": {"cost": 2_000_000}}), None);
    assert_eq!(cheap["nets"][0]["complete"], true);
    assert_eq!(cheap["vias"].as_array().unwrap().len(), 2);
    let (dear, _) = route_with(&b, &["A"], json!({"vias": {"cost": 20_000_000}}), None);
    assert_eq!(dear["nets"][0]["complete"], true);
    assert_eq!(dear["vias"].as_array().unwrap().len(), 0);
    assert_clear(&b, &dear);
    // Auch der größte Wert der Schnittstelle bringt die Rechnung nicht durcheinander.
    let (most, _) = route_with(&b, &["A"], json!({"vias": {"cost": u64::MAX}}), None);
    assert_eq!(most["nets"][0]["complete"], true);
    assert_eq!(most["vias"].as_array().unwrap().len(), 0);
}

/// @relation(RK-043, scope=function)
#[test]
fn excluded_class_is_left_alone() {
    let b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R1.2", "A", 5 * MM, 0, "F.Cu"),
            pad("R2.1", "P", 0, 5 * MM, "F.Cu"),
            pad("R2.2", "P", 5 * MM, 5 * MM, "F.Cu"),
        ],
        vec![],
    );
    let options = json!({"exclude_classes": ["Power"]});
    let (result, events) = route_with(&b, &["A", "P"], options, None);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(result["nets"][0]["excluded"], false);
    assert_eq!(result["nets"][1]["complete"], false);
    assert_eq!(result["nets"][1]["excluded"], true);
    assert_eq!(result["nets"][1]["tracks"], 0);
    // Was der Lauf routen sollte, ist verbunden.
    assert_eq!(result["end"], "complete");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["total"], 1);
}

/// @relation(RK-042, scope=function)
#[test]
fn class_with_priority_comes_first() {
    let mut b = three_nets();
    b["nets"][0]["class"] = json!("Power");
    let options = json!({"priority_classes": ["Power"]});
    let (_, events) = route_with(&b, &["A", "B", "C"], options, None);
    let order: Vec<&str> = events.iter().map(|e| e["net"].as_str().unwrap()).collect();
    assert_eq!(order, ["A", "B", "C"]);
}

// ---------------------------------------------------------------------------
// Winkel der Leiterbahnen (RK-002)

/// Ist jede neue Leiterbahn waagrecht, senkrecht oder (wenn erlaubt) unter 45°?
fn all_tracks(result: &Value, allowed: impl Fn(f64, f64) -> bool) -> bool {
    result["tracks"].as_array().unwrap().iter().all(|t| {
        let (a, b) = (point(&t["start"]), point(&t["end"]));
        allowed((b.0 - a.0).abs(), (b.1 - a.1).abs())
    })
}

/// Zwei Pads schräg zueinander, 10 mm und 4 mm auseinander.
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
    // Ein fremdes Pad liegt genau auf der geraden Linie. Später verlegte
    // Netze halten auch zu den schrägen Leiterbahnen Abstand.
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
    // Das Netz geht vor der Netzklasse, die Netzklasse vor der Vorgabe.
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
    // Die linke schmale Seite ist versperrt, und gerade vor der rechten
    // liegt ein fremdes Pad: Frei ist nur der Austritt schräg nach rechts.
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
    // RK-010 gilt auch für gerade gezogene Wege.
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

/// Zwei Pads von A, dazwischen ein Streifen der Fläche von B auf F.Cu.
fn across_a_zone() -> Value {
    let mut b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "F.Cu"),
        ],
        vec![],
    );
    b["zones"] = json!([zone("B", "F.Cu", rect(5 * MM, 0, 2 * MM, 6 * MM))]);
    b
}

/// @relation(RK-033, scope=function)
#[test]
fn foreign_zone_costs_more() {
    // RK-033: Quer durch die Fläche sind es 2 mm, außen herum knapp 3 mm mehr.
    let b = across_a_zone();
    let through = |options: Value| {
        let (result, _) = route_with(&b, &["A"], options, None);
        assert_eq!(result["nets"][0]["complete"], true);
        assert_eq!(connected_after(&b, &result, "A"), (2, 2));
        result["crossed_zones"] == json!(["B"])
    };
    assert!(through(json!({})));
    assert!(through(json!({"zones": {"cost": 1.5}})));
    assert!(!through(json!({"zones": {"cost": 5}})));
    // Ein Faktor unter 1 zählt wie 1: Die Fläche zieht keine Leiterbahn an.
    assert!(through(json!({"zones": {"cost": 0.1}})));
}

/// @relation(RK-033, scope=function)
#[test]
fn zone_cost_can_differ_by_net_and_zone() {
    // RK-033: Die Fläche geht vor ihrem Netz, das Netz vor der Vorgabe.
    let b = across_a_zone();
    let through = |zones: Value| {
        let (result, _) = route_with(&b, &["A"], json!({"zones": zones}), None);
        assert_eq!(result["nets"][0]["complete"], true);
        result["crossed_zones"] == json!(["B"])
    };
    assert!(!through(json!({"nets": {"B": 5}})));
    assert!(through(json!({"nets": {"P": 5}})));
    assert!(through(json!({"cost": 5, "nets": {"B": 1}})));
    assert!(through(
        json!({"nets": {"B": 5}, "areas": {"zone-B-F.Cu": 1}})
    ));
    assert!(!through(
        json!({"nets": {"B": 1}, "areas": {"zone-B-F.Cu": 5}})
    ));
}

/// @relation(RK-033, scope=function)
#[test]
fn zone_as_obstacle_is_not_entered() {
    // RK-033: Die Fläche reicht hier viel weiter, als ein Umweg je lohnte.
    let mut b = across_a_zone();
    b["zones"] = json!([zone("B", "F.Cu", rect(5 * MM, 0, 2 * MM, 60 * MM))]);
    let (usual, _) = route_with(&b, &["A"], json!({"zones": {"cost": 5}}), None);
    assert_eq!(usual["crossed_zones"], json!(["B"]));

    for zones in [
        json!({"cost": "obstacle"}),
        json!({"nets": {"B": "obstacle"}}),
        json!({"areas": {"zone-B-F.Cu": "obstacle"}}),
    ] {
        let (result, _) = route_with(&b, &["A"], json!({"zones": zones}), None);
        assert_eq!(result["nets"][0]["complete"], true, "{zones}");
        assert_eq!(result["crossed_zones"], json!([]), "{zones}");
        assert_eq!(connected_after(&b, &result, "A"), (2, 2));
    }
}

/// @relation(RK-033, scope=function)
#[test]
fn zone_as_obstacle_takes_no_foreign_via() {
    // Auf F.Cu trennt eine Leiterbahn von B die Pads bis zum Rand, auf B.Cu
    // liegt um R2.1 die Fläche von B: Jedes Via säße in ihr.
    let mut b = board(
        &["F.Cu", "B.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "F.Cu"),
        ],
        vec![
            track("t1", "B", "F.Cu", (5 * MM, -10 * MM), (5 * MM, 10 * MM)),
            track("t2", "B", "F.Cu", (5 * MM, -10 * MM), (15 * MM, -10 * MM)),
            track("t3", "B", "F.Cu", (15 * MM, -10 * MM), (15 * MM, 10 * MM)),
            track("t4", "B", "F.Cu", (5 * MM, 10 * MM), (15 * MM, 10 * MM)),
        ],
    );
    b["zones"] = json!([zone("B", "B.Cu", rect(10 * MM, 0, 12 * MM, 22 * MM))]);
    let (usual, _) = route_with(&b, &["A"], json!({}), None);
    assert_eq!(usual["nets"][0]["complete"], true);
    assert_eq!(usual["vias"].as_array().unwrap().len(), 2);

    let (result, _) = route_with(&b, &["A"], json!({"zones": {"cost": "obstacle"}}), None);
    assert_eq!(result["nets"][0]["complete"], false);
    assert_eq!(result["vias"], json!([]));
}

/// @relation(RK-033, scope=function)
#[test]
fn own_zone_is_no_obstacle() {
    // Die Fläche des eigenen Netzes bleibt Ziel und Weg.
    let mut b = across_a_zone();
    b["zones"] = json!([zone("A", "F.Cu", rect(5 * MM, 0, 2 * MM, 60 * MM))]);
    let (result, _) = route_with(&b, &["A"], json!({"zones": {"cost": "obstacle"}}), None);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
    assert!(
        all_tracks(&result, |_, dy| dy == 0.0),
        "{}",
        result["tracks"]
    );
}

/// @relation(RK-033, scope=function)
#[test]
fn any_angle_respects_the_zone_cost() {
    // Das Geradeziehen kürzt nicht durch die Fläche ab.
    let mut b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 2 * MM, "F.Cu"),
        ],
        vec![],
    );
    b["zones"] = json!([zone("B", "F.Cu", rect(5 * MM, MM, 2 * MM, 6 * MM))]);
    let (usual, _) = route_with(&b, &["A"], json!({"angles": "any"}), None);
    assert_eq!(usual["crossed_zones"], json!(["B"]));
    let options = json!({"angles": "any", "zones": {"cost": 8}});
    let (result, _) = route_with(&b, &["A"], options, None);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(result["crossed_zones"], json!([]), "{}", result["tracks"]);
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
}

/// @relation(RK-033, scope=function)
#[test]
fn hole_in_an_obstacle_zone_stays_free() {
    // Die Fläche von B ist ein Hindernis, R2.1 von A liegt in ihrem Loch
    // und R1.1 auch: Der Weg im Loch bleibt frei.
    let mut b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "F.Cu"),
        ],
        vec![],
    );
    let mut ring = rect(5 * MM, 0, 40 * MM, 40 * MM);
    ring["holes"] = json!([rect(5 * MM, 0, 16 * MM, 6 * MM)["outline"]]);
    b["zones"] = json!([zone("B", "F.Cu", ring)]);
    let (result, _) = route_with(&b, &["A"], json!({"zones": {"cost": "obstacle"}}), None);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(result["crossed_zones"], json!([]));
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
}

/// Namen der Kupferlagen einer Platine mit `count` Lagen, wie KiCad sie nennt.
fn copper_layers(count: usize) -> Vec<String> {
    let inner = (1..count - 1).map(|i| format!("In{i}.Cu"));
    std::iter::once("F.Cu".to_string())
        .chain(inner)
        .chain(std::iter::once("B.Cu".to_string()))
        .collect()
}

/// @relation(RK-092, scope=function)
#[test]
fn board_with_32_copper_layers_is_routed() {
    // RK-092: KiCad kennt höchstens 32 Kupferlagen. Ein Pad liegt oben, eins
    // unten, eins auf der letzten Innenlage hinter einer Leiterbahn von B.
    let names = copper_layers(32);
    let layers: Vec<&str> = names.iter().map(String::as_str).collect();
    let b = board(
        &layers,
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "B.Cu"),
            pad("R3.1", "A", 20 * MM, 0, "In30.Cu"),
        ],
        vec![track(
            "t1",
            "B",
            "In30.Cu",
            (15 * MM, -20 * MM),
            (15 * MM, 20 * MM),
        )],
    );
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true, "{result}");
    assert_eq!(connected_after(&b, &result, "A"), (3, 3));
    assert_clear(&b, &result);
    // Ein Via reicht von der ersten bis zur letzten Lage.
    for via in result["vias"].as_array().unwrap() {
        assert_eq!(via["layers"], json!(["F.Cu", "B.Cu"]));
    }
    assert!(!result["vias"].as_array().unwrap().is_empty());

    // Die Einstellungen je Lage gelten auch für die letzte.
    let options = json!({"layers": [{"name": "B.Cu", "usage": "exclude"},
                                     {"name": "In30.Cu", "direction": "vertical"}]});
    let (result, _) = route_with(&b, &["A"], options, None);
    // Das Pad auf der gesperrten Lage bleibt offen, die anderen sind verbunden.
    assert_eq!(result["nets"][0]["complete"], false);
    assert_eq!(connected_after(&b, &result, "A"), (2, 3));
    assert!(!result["tracks"].as_array().unwrap().is_empty());
    assert_clear(&b, &result);
    let on_bottom = result["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["layer"] == "B.Cu");
    assert!(!on_bottom, "{}", result["tracks"]);
}

/// @relation(RK-092, scope=function)
#[test]
fn more_than_32_copper_layers_are_refused() {
    let names = copper_layers(33);
    let layers: Vec<&str> = names.iter().map(String::as_str).collect();
    let b = board(
        &layers,
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "F.Cu"),
        ],
        vec![],
    );
    for command in ["route", "status"] {
        let request = json!({"schema": 1, "command": command, "board": b, "nets": ["A"]});
        let response = serde_json::to_value(handle(&request.to_string())).unwrap();
        assert_eq!(response["ok"], false, "{command}: {response}");
        assert_eq!(response["error"]["code"], "invalid_board", "{response}");
        let message = response["error"]["message"].as_str().unwrap();
        assert!(
            message.contains("33") && message.contains("32"),
            "{message}"
        );
    }
}

// ---------------------------------------------------------------------------
// Aufräumen nach dem Routen

/// Vier fremde Pads um die Luftlinie von U1 nach U2: Die Suche findet einen
/// Weg mit kleinen Versätzen an den Linien der Hindernisse.
fn jogged() -> Value {
    board(
        &["F.Cu"],
        vec![
            pad("U1.1", "A", 0, 0, "F.Cu"),
            pad("U2.1", "A", 16 * MM, 3 * MM, "F.Cu"),
            pad("X1.1", "B", 4 * MM, 0, "F.Cu"),
            pad("X2.1", "B", 13 * MM, 3 * MM, "F.Cu"),
            pad("X3.1", "B", 2 * MM, 5 * MM, "F.Cu"),
            pad("X4.1", "B", 10 * MM, MM, "F.Cu"),
        ],
        vec![],
    )
}

/// RK-056: Der Kern strafft, was er verlegt. Unnötige Knicke fallen weg,
/// die Länge wächst nicht, und die Abstände bleiben.
///
/// @relation(RK-056, scope=function)
#[test]
fn laid_tracks_are_pulled_tight() {
    let b = jogged();
    let (tight, _) = route_with(&b, &["A"], json!({}), None);
    let (loose, _) = route_with(&b, &["A"], json!({"loose_classes": ["Default"]}), None);
    let count = |r: &Value| r["tracks"].as_array().unwrap().len();
    assert_eq!(tight["nets"][0]["complete"], true);
    assert_eq!(connected_after(&b, &tight, "A"), (2, 2));
    assert_clear(&b, &tight);
    assert!(
        count(&tight) < count(&loose),
        "{} {}",
        count(&tight),
        count(&loose)
    );
    assert!(length(&tight) <= length(&loose) + 1.0);
}

/// RK-056: Für eine Netzklasse lässt sich das Straffen abschalten. Andere
/// Netzklassen strafft der Kern weiter.
///
/// @relation(RK-056, scope=function)
#[test]
fn tightening_can_be_switched_off_per_class() {
    let b = jogged();
    let count = |options: Value| {
        let (result, _) = route_with(&b, &["A"], options, None);
        assert_eq!(result["nets"][0]["complete"], true);
        assert_clear(&b, &result);
        result["tracks"].as_array().unwrap().len()
    };
    let tight = count(json!({}));
    assert!(count(json!({"loose_classes": ["Default"]})) > tight);
    assert_eq!(count(json!({"loose_classes": ["Power"]})), tight);
}

/// Vier Pads eines Netzes. Die erste Verbindung entsteht, bevor die Äste
/// zu den anderen Pads liegen, an die sie kürzer anschlösse.
fn four_pads() -> Value {
    board(
        &["F.Cu"],
        vec![
            pad("U1.1", "A", 14 * MM, 6 * MM, "F.Cu"),
            pad("U2.1", "A", 12 * MM, 0, "F.Cu"),
            pad("U3.1", "A", 2 * MM, 6 * MM, "F.Cu"),
            pad("U4.1", "A", 2 * MM, 8 * MM, "F.Cu"),
        ],
        vec![],
    )
}

/// RK-057: Die Nachoptimierung legt Verbindungen neu, wo das Netz
/// inzwischen kürzer zusammenkommt. Ohne sie bleibt das erste Ergebnis.
///
/// @relation(RK-057, scope=function)
#[test]
fn optimization_shortens_the_result() {
    let b = four_pads();
    let (plain, _) = route_with(&b, &["A"], json!({"optimize_passes": 0}), None);
    let (better, events) = route_with(&b, &["A"], json!({"optimize_passes": 1}), None);
    for result in [&plain, &better] {
        assert_eq!(result["nets"][0]["complete"], true);
        assert_eq!(connected_after(&b, result, "A"), (4, 4));
        assert_clear(&b, result);
    }
    assert!(
        length(&better) + 500_000.0 < length(&plain),
        "{} {}",
        length(&better),
        length(&plain)
    );
    let count = |r: &Value| r["tracks"].as_array().unwrap().len();
    assert!(count(&better) <= count(&plain));
    assert_eq!(better["nets"][0]["tracks"], count(&better));
    // Der Kern meldet, dass er nicht mehr routet, sondern verbessert.
    assert_eq!(events.first().unwrap()["optimizing"], false);
    assert_eq!(events.last().unwrap()["optimizing"], true);
}

/// RK-057: Eine Änderung bleibt nur, wenn danach nicht mehr offen ist und
/// nichts gegen die Regeln liegt. Geprüft an vielen zufälligen Platinen mit
/// zwei Netzen, die sich im Weg sind.
///
/// @relation(RK-057, scope=function)
#[test]
fn optimization_never_makes_it_worse() {
    let mut seed: u64 = 4711;
    let mut random = |n: i64| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((seed >> 33) as i64).rem_euclid(n)
    };
    let mut gains = 0;
    for _ in 0..60 {
        let mut pads = Vec::new();
        let mut taken = Vec::new();
        for i in 0..8 {
            let at = loop {
                let at = (2 * random(9), 2 * random(7));
                if !taken.contains(&at) {
                    break at;
                }
            };
            taken.push(at);
            let net = if i < 4 { "A" } else { "B" };
            pads.push(pad(&format!("U{i}.1"), net, at.0 * MM, at.1 * MM, "F.Cu"));
        }
        let b = board(&["F.Cu", "B.Cu"], pads, vec![]);
        let (plain, _) = route_with(&b, &["A", "B"], json!({"optimize_passes": 0}), None);
        let (better, _) = route_with(&b, &["A", "B"], json!({"optimize_passes": 3}), None);
        assert_clear(&b, &better);
        for (i, net) in ["A", "B"].iter().enumerate() {
            let (before, after) = (
                connected_after(&b, &plain, net),
                connected_after(&b, &better, net),
            );
            assert!(after.0 >= before.0, "{taken:?} {net}");
            assert_eq!(
                better["nets"][i]["complete"],
                after.0 == after.1,
                "{taken:?}"
            );
        }
        let vias = |r: &Value| r["vias"].as_array().unwrap().len();
        assert!(vias(&better) <= vias(&plain), "{taken:?}");
        if length(&better) + 1000.0 < length(&plain) {
            gains += 1;
        }
    }
    assert!(gains > 10, "{gains}");
}

/// Der Stand nach dem Schieben: die Platine ohne das Kupfer, das weichen
/// musste. Die neuen Leiterbahnen stehen weiter im Ergebnis.
fn without_removed(board: &Value, result: &Value) -> Value {
    let mut after = board.clone();
    let removed = result["removed_tracks"].as_array().unwrap();
    after["tracks"]
        .as_array_mut()
        .unwrap()
        .retain(|t| !removed.contains(&t["id"]));
    after
}

/// Netz A will von links nach rechts, die Leiterbahn von `other` liegt
/// quer. Auf einer Lage geht es nur, wenn sie um ein Pad von A ausweicht.
fn crossing_board(other: &str, right: i64) -> Value {
    let mut b = board(
        &["F.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.2", "A", 10 * MM, 0, "F.Cu"),
            pad("C1.1", other, 5 * MM, -5 * MM, "F.Cu"),
            pad("C1.2", other, 5 * MM, 5 * MM, "F.Cu"),
        ],
        vec![track(
            "t1",
            other,
            "F.Cu",
            (5 * MM, -5 * MM),
            (5 * MM, 5 * MM),
        )],
    );
    b["outline"] = json!([{"points": [[-5 * MM, -6 * MM], [right, -6 * MM], [right, 6 * MM],
                                      [-5 * MM, 6 * MM], [-5 * MM, -6 * MM]], "width": 0}]);
    b
}

/// @relation(RTE-030, scope=function)
#[test]
fn without_shoving_the_foreign_track_blocks() {
    let b = crossing_board("B", 15 * MM);
    let (result, _) = route_with(&b, &["A"], json!({}), None);
    assert_eq!(result["nets"][0]["complete"], false);
    assert_eq!(result["removed_tracks"], json!([]));
}

/// @relation(RTE-031, RK-054, scope=function)
#[test]
fn foreign_track_is_shoved_aside_and_stays_connected() {
    // RTE-031, RK-054: Die Leiterbahn von B weicht, B bleibt verbunden.
    let b = crossing_board("B", 15 * MM);
    let (result, _) = route_with(&b, &["A"], json!({"level": "shove"}), None);
    assert_eq!(result["nets"][0]["complete"], true, "{result}");
    assert_eq!(result["removed_tracks"], json!(["t1"]));
    assert_eq!(result["shoved"], json!(["B"]));
    let after = without_removed(&b, &result);
    assert_eq!(connected_after(&after, &result, "A"), (2, 2));
    assert_eq!(connected_after(&after, &result, "B"), (2, 2));
    assert_clear(&after, &result);
}

/// @relation(RTE-031, scope=function)
#[test]
fn shoving_is_undone_when_the_other_net_finds_no_way() {
    // Zu beiden Seiten kein Platz um die Pads von A: B käme nicht mehr
    // zusammen. Dann bleibt alles, wie es war.
    let mut b = crossing_board("B", 15 * MM);
    b["outline"] = json!([{"points": [[-MM, -6 * MM], [11 * MM, -6 * MM], [11 * MM, 6 * MM],
                                      [-MM, 6 * MM], [-MM, -6 * MM]], "width": 0}]);
    let (result, _) = route_with(&b, &["A"], json!({"level": "shove"}), None);
    assert_eq!(result["nets"][0]["complete"], false);
    assert_eq!(result["removed_tracks"], json!([]));
    assert_eq!(result["shoved"], json!([]));
    assert_eq!(result["tracks"], json!([]));
    assert_eq!(connected_after(&b, &result, "B"), (2, 2));
}

/// @relation(RK-055, scope=function)
#[test]
fn fixed_class_is_not_shoved() {
    // RK-055: Netze der Klasse Power bleiben liegen.
    let b = crossing_board("P", 15 * MM);
    let options = json!({"level": "shove", "fixed_classes": ["Power"]});
    let (result, _) = route_with(&b, &["A"], options, None);
    assert_eq!(result["nets"][0]["complete"], false);
    assert_eq!(result["removed_tracks"], json!([]));
    assert_eq!(result["tracks"], json!([]));
    // Ohne die Vorgabe weicht auch sie.
    let (result, _) = route_with(&b, &["A"], json!({"level": "shove"}), None);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(result["removed_tracks"], json!(["t1"]));
}

/// @relation(RTE-035, scope=function)
#[test]
fn locked_track_stays_and_is_reported() {
    // RTE-035: Gesperrtes weicht erst nach der Zustimmung.
    let mut b = crossing_board("B", 15 * MM);
    b["tracks"][0]["locked"] = json!(true);
    let (result, _) = route_with(&b, &["A"], json!({"level": "shove"}), None);
    assert_eq!(result["nets"][0]["complete"], false);
    assert_eq!(result["removed_tracks"], json!([]));
    assert_eq!(result["locked_in_way"], json!(["t1"]));
    let options = json!({"level": "shove", "shove_locked": true});
    let (result, _) = route_with(&b, &["A"], options, None);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(result["removed_tracks"], json!(["t1"]));
    assert_eq!(result["locked_in_way"], json!([]));
    let after = without_removed(&b, &result);
    assert_eq!(connected_after(&after, &result, "B"), (2, 2));
    assert_clear(&after, &result);
}

/// Wie `crossing_board`, links ist kein Platz, und rechts neben dem Pad
/// von A liegt eine Leiterbahn von P so dicht, dass B nur vorbeikommt,
/// wenn auch sie weicht.
fn chain_board() -> Value {
    let mut b = crossing_board("B", 20 * MM);
    b["outline"][0]["points"] = json!([
        [-MM, -6 * MM],
        [20 * MM, -6 * MM],
        [20 * MM, 6 * MM],
        [-MM, 6 * MM],
        [-MM, -6 * MM]
    ]);
    let x = 112 * MM / 10;
    let pads = b["pads"].as_array_mut().unwrap();
    pads.push(pad("C2.1", "P", x, -5 * MM, "F.Cu"));
    pads.push(pad("C2.2", "P", x, 5 * MM, "F.Cu"));
    let mut t = track("t2", "P", "F.Cu", (x, -5 * MM), (x, 5 * MM));
    t["width"] = json!(WIDTH);
    b["tracks"].as_array_mut().unwrap().push(t);
    b
}

/// @relation(RK-054, scope=function)
#[test]
fn shoving_goes_on_until_the_depth_is_reached() {
    // RK-054: A verdrängt B, B verdrängt P. Mit Tiefe 1 geht das nicht.
    let b = chain_board();
    let options = json!({"level": "shove", "shove_depth": 1});
    let (result, _) = route_with(&b, &["A"], options, None);
    assert_eq!(result["nets"][0]["complete"], false, "{result}");
    assert_eq!(result["removed_tracks"], json!([]));
    assert_eq!(result["tracks"], json!([]));

    let options = json!({"level": "shove", "shove_depth": 2});
    let (result, _) = route_with(&b, &["A"], options, None);
    assert_eq!(result["nets"][0]["complete"], true, "{result}");
    assert_eq!(result["removed_tracks"], json!(["t1", "t2"]));
    assert_eq!(result["shoved"], json!(["B", "P"]));
    let after = without_removed(&b, &result);
    for net in ["A", "B", "P"] {
        assert_eq!(connected_after(&after, &result, net), (2, 2), "{net}");
    }
    assert_clear(&after, &result);
}

/// @relation(RTE-031, scope=function)
#[test]
fn shoved_net_of_the_same_run_is_complete() {
    // Beide Netze im Lauf: B hat schon eine Leiterbahn, A verdrängt sie.
    let b = crossing_board("B", 15 * MM);
    let (result, _) = route_with(&b, &["A", "B"], json!({"level": "shove"}), None);
    for report in result["nets"].as_array().unwrap() {
        assert_eq!(report["complete"], true, "{report}");
    }
    let after = without_removed(&b, &result);
    assert_eq!(connected_after(&after, &result, "A"), (2, 2));
    assert_eq!(connected_after(&after, &result, "B"), (2, 2));
    assert_clear(&after, &result);
}

/// @relation(RTE-031, scope=function)
#[test]
fn shoving_respects_the_length_limit_of_the_other_net() {
    // RTE-031: Der Umweg machte B länger, als seine Vorgabe erlaubt.
    let mut b = crossing_board("B", 15 * MM);
    b["nets"][1]["spec"] = json!({"length": {"max": 12 * MM}});
    let (result, _) = route_with(&b, &["A"], json!({"level": "shove"}), None);
    assert_eq!(result["nets"][0]["complete"], false);
    assert_eq!(result["removed_tracks"], json!([]));
    assert_eq!(result["tracks"], json!([]));
    // Mit genug Spielraum weicht B.
    b["nets"][1]["spec"] = json!({"length": {"max": 40 * MM}});
    let (result, _) = route_with(&b, &["A"], json!({"level": "shove"}), None);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(result["removed_tracks"], json!(["t1"]));
}

/// @relation(RTE-031, scope=function)
#[test]
fn net_that_must_keep_its_length_match_is_not_shoved() {
    // RTE-031: B muss so lang bleiben wie seine Partner und bleibt liegen.
    let mut b = crossing_board("B", 15 * MM);
    b["nets"][1]["spec"] = json!({"fixed": true});
    let (result, _) = route_with(&b, &["A"], json!({"level": "shove"}), None);
    assert_eq!(result["nets"][0]["complete"], false);
    assert_eq!(result["removed_tracks"], json!([]));
    assert_eq!(result["tracks"], json!([]));
}

/// @relation(RTE-031, scope=function)
#[test]
fn net_that_must_keep_its_length_match_is_not_dissolved() {
    // RTE-031: Auch "auflösen" lässt B liegen.
    let mut b = narrow_board();
    b["nets"][1]["spec"] = json!({"fixed": true});
    let (result, _) = route_with(&b, &["A"], json!({"level": "dissolve"}), None);
    assert_eq!(result["nets"][0]["complete"], false);
    assert_eq!(result["removed_tracks"], json!([]));
    assert_eq!(result["dissolved"], json!([]));
}

/// @relation(RTE-031, scope=function)
#[test]
fn new_copper_of_a_net_that_must_keep_its_length_match_stays() {
    // RTE-031: B ist kürzer und wird im selben Lauf zuerst verlegt. A
    // käme am kürzesten durch, wenn B wiche, darf aber auch das neue Kupfer
    // von B nicht verschieben.
    let mut b = crossing_board("B", 15 * MM);
    b["tracks"] = json!([]);
    b["pads"][2]["position"] = json!([5 * MM, -4 * MM]);
    b["pads"][3]["position"] = json!([5 * MM, 4 * MM]);
    let complete = |result: &Value, net: &str| -> Value {
        let nets = result["nets"].as_array().unwrap();
        nets.iter().find(|n| n["name"] == net).unwrap()["complete"].clone()
    };
    let (free, _) = route_with(
        &b,
        &["A", "B"],
        json!({"level": "shove", "fallback_runs": 0}),
        None,
    );
    assert_eq!(free["shoved"], json!(["B"]), "{free}");
    assert_eq!(complete(&free, "A"), true);
    b["nets"][1]["spec"] = json!({"fixed": true});
    let (held, _) = route_with(
        &b,
        &["A", "B"],
        json!({"level": "shove", "fallback_runs": 0}),
        None,
    );
    assert_eq!(held["shoved"], json!([]), "{held}");
    // B bleibt die gerade Leiterbahn, A findet in diesem Lauf keinen Weg.
    assert_eq!(complete(&held, "A"), false);
    assert_eq!(complete(&held, "B"), true);
    let tracks = held["tracks"].as_array().unwrap();
    assert_eq!(tracks.iter().filter(|t| t["net"] == "B").count(), 1);
}

/// @relation(RTE-031, scope=function)
#[test]
fn via_height_counts_for_the_length_like_in_kicad() {
    // RTE-031: Zwischen den Leiterbahnen auf F.Cu und In2.Cu liegt das Via
    // mit seiner Höhe von der Oberseite von F.Cu bis zur Unterseite von
    // In2.Cu, auch wenn es bis B.Cu durchgeht.
    let mut b = board(
        &["F.Cu", "In1.Cu", "In2.Cu", "B.Cu"],
        vec![],
        vec![
            track("t1", "A", "F.Cu", (0, 0), (5 * MM, 0)),
            track("t2", "A", "In2.Cu", (5 * MM, 0), (9 * MM, 0)),
            track("t3", "B", "B.Cu", (5 * MM, 0), (5 * MM, 4 * MM)),
        ],
    );
    b["vias"] = json!([
        {"id": "v1", "net": "A", "position": [5 * MM, 0], "diameter": 600_000,
         "drill": 300_000, "layers": ["F.Cu", "B.Cu"]},
        // Ein Via ohne zweite Leiterbahn zählt nicht.
        {"id": "v2", "net": "A", "position": [9 * MM, 0], "diameter": 600_000,
         "drill": 300_000, "layers": ["F.Cu", "B.Cu"]},
    ]);
    let parsed =
        |b: &Value| serde_json::from_value::<digger_core::model::Board>(b.clone()).unwrap();
    // Ohne Angaben zum Lagenaufbau zählt kein Via.
    assert_eq!(digger_core::route::via_heights(&parsed(&b), "A"), 0);
    let depths = [
        (0, 35_000),
        (235_000, 270_000),
        (1_310_000, 1_345_000),
        (1_545_000, 1_580_000),
    ];
    for (layer, (top, bottom)) in depths.iter().enumerate() {
        b["layers"][layer]["top"] = json!(top);
        b["layers"][layer]["bottom"] = json!(bottom);
    }
    assert_eq!(digger_core::route::via_heights(&parsed(&b), "A"), 1_345_000);
    assert_eq!(digger_core::route::via_heights(&parsed(&b), "B"), 0);
}

/// @relation(RK-058, scope=function)
#[test]
fn track_that_hung_on_the_shoved_one_goes_with_it() {
    // RK-058: t3 endete mitten auf t1. Ohne t1 hinge sein Ende in der Luft.
    let mut b = crossing_board("B", 15 * MM);
    b["pads"]
        .as_array_mut()
        .unwrap()
        .push(pad("C3.1", "B", 8 * MM, 3 * MM, "F.Cu"));
    b["tracks"].as_array_mut().unwrap().push(track(
        "t3",
        "B",
        "F.Cu",
        (5 * MM, 3 * MM),
        (8 * MM, 3 * MM),
    ));
    assert_eq!(
        connected_after(&b, &json!({"tracks": [], "vias": []}), "B"),
        (3, 3)
    );
    let (result, _) = route_with(&b, &["A"], json!({"level": "shove"}), None);
    assert_eq!(result["nets"][0]["complete"], true, "{result}");
    assert_eq!(result["removed_tracks"], json!(["t1", "t3"]));
    let after = without_removed(&b, &result);
    assert_eq!(connected_after(&after, &result, "B"), (3, 3));
    assert_clear(&after, &result);
}

/// @relation(RK-056, scope=function)
#[test]
fn shoved_tracks_are_pulled_tight() {
    // RK-056: Auch der Ersatz für verschobenes Kupfer wird gestrafft.
    let b = crossing_board("B", 15 * MM);
    let count = |options: Value| {
        let (result, _) = route_with(&b, &["A"], options, None);
        assert_eq!(result["removed_tracks"], json!(["t1"]));
        let tracks = result["tracks"].as_array().unwrap();
        tracks.iter().filter(|t| t["net"] == "B").count()
    };
    let tight = count(json!({"level": "shove"}));
    let loose = count(json!({"level": "shove", "loose_classes": ["Default"]}));
    assert!(tight < loose, "{tight} {loose}");
}

/// @relation(RTE-031, scope=function)
#[test]
fn via_that_hung_on_the_shoved_track_goes_with_it() {
    // t1 trägt in der Mitte ein Via, an dem sonst nichts hängt. Ohne t1
    // stünde es allein.
    let mut b = crossing_board("B", 15 * MM);
    b["layers"] = json!([{"name": "F.Cu"}, {"name": "B.Cu"}]);
    b["vias"] = json!([{"id": "v1", "net": "B", "position": [5 * MM, 3 * MM],
                        "diameter": VIA, "drill": 300_000, "layers": ["F.Cu", "B.Cu"]}]);
    // Die Rückseite ist zu, damit A nicht einfach die Lage wechselt.
    let options = json!({"level": "shove", "layers": [{"name": "B.Cu", "usage": "exclude"}]});
    let (result, _) = route_with(&b, &["A"], options, None);
    assert_eq!(result["nets"][0]["complete"], true, "{result}");
    assert_eq!(result["removed_tracks"], json!(["t1"]));
    assert_eq!(result["removed_vias"], json!(["v1"]));
}

/// @relation(RTE-031, scope=function)
#[test]
fn partner_of_a_pair_is_not_shoved() {
    // Das Paar steht nur an A2: Auch sein Partner B bleibt liegen.
    let mut b = crossing_board("B", 15 * MM);
    b["nets"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "A2", "class": "Default", "spec": {"pair": "B"}}));
    let (result, _) = route_with(&b, &["A"], json!({"level": "shove"}), None);
    assert_eq!(result["nets"][0]["complete"], false);
    assert_eq!(result["removed_tracks"], json!([]));
}

/// Wie `crossing_board`, aber zu beiden Seiten ohne Platz: Auf einer Lage
/// kann nur eines der beiden Netze verbunden sein.
fn narrow_board() -> Value {
    let mut b = crossing_board("B", 15 * MM);
    b["outline"] = json!([{"points": [[-MM, -6 * MM], [11 * MM, -6 * MM], [11 * MM, 6 * MM],
                                      [-MM, 6 * MM], [-MM, -6 * MM]], "width": 0}]);
    b
}

/// @relation(RTE-032, RTE-034, scope=function)
#[test]
fn dissolving_removes_what_cannot_be_shoved() {
    // RTE-032: B kann nicht ausweichen. Mit "auflösen" weicht es ganz, und
    // der Kern meldet das Netz, das er nicht wieder verbinden konnte.
    let b = narrow_board();
    let (result, _) = route_with(&b, &["A"], json!({"level": "dissolve"}), None);
    let nets = result["nets"].as_array().unwrap();
    assert_eq!(nets[0]["name"], "A");
    assert_eq!(nets[0]["complete"], true, "{result}");
    assert_eq!(result["removed_tracks"], json!(["t1"]));
    assert_eq!(result["dissolved"], json!(["B"]));
    // RTE-034: B war nicht gewählt und steht trotzdem in der Meldung.
    assert_eq!(nets.len(), 2);
    assert_eq!(nets[1]["name"], "B");
    assert_eq!(nets[1]["complete"], false);
    assert_eq!(nets[1]["open"].as_array().unwrap().len(), 1);
    let after = without_removed(&b, &result);
    assert_eq!(connected_after(&after, &result, "A"), (2, 2));
    assert_clear(&after, &result);
}

/// @relation(RTE-034, scope=function)
#[test]
fn dissolved_net_is_routed_again() {
    // RTE-034: Ohne Schieben (Tiefe 0) löst A die Leiterbahn von B auf.
    // Der Kern routet B danach neu, um das Pad von A herum.
    let b = crossing_board("B", 15 * MM);
    let options = json!({"level": "dissolve", "shove_depth": 0});
    let (result, _) = route_with(&b, &["A"], options, None);
    for report in result["nets"].as_array().unwrap() {
        assert_eq!(report["complete"], true, "{report}");
    }
    assert_eq!(result["removed_tracks"], json!(["t1"]));
    assert_eq!(result["dissolved"], json!(["B"]));
    assert_eq!(result["end"], "complete");
    let after = without_removed(&b, &result);
    assert_eq!(connected_after(&after, &result, "A"), (2, 2));
    assert_eq!(connected_after(&after, &result, "B"), (2, 2));
    assert_clear(&after, &result);
}

/// @relation(RTE-031, scope=function)
#[test]
fn net_with_a_length_limit_is_not_dissolved() {
    // RTE-031: Neu geroutet hätte B eine andere Länge. Es bleibt liegen.
    let mut b = narrow_board();
    b["nets"][1]["spec"] = json!({"length": {"max": 40 * MM}});
    let (result, _) = route_with(&b, &["A"], json!({"level": "dissolve"}), None);
    assert_eq!(result["nets"][0]["complete"], false);
    assert_eq!(result["removed_tracks"], json!([]));
    assert_eq!(result["dissolved"], json!([]));
}

/// @relation(RTE-034, scope=function)
#[test]
fn last_pass_dissolves_nothing() {
    // Was der letzte Durchgang auflöste, könnte keiner mehr neu routen.
    let b = narrow_board();
    let options = json!({"level": "dissolve", "max_passes": 1});
    let (result, _) = route_with(&b, &["A"], options, None);
    assert_eq!(result["nets"][0]["complete"], false);
    assert_eq!(result["removed_tracks"], json!([]));
    assert_eq!(result["dissolved"], json!([]));
}

/// @relation(RK-053, scope=function)
#[test]
fn two_nets_do_not_dissolve_each_other_forever() {
    // RK-053: Nur eines der beiden Netze passt. Lösen sie einander
    // wiederholt auf, darf eines das andere nicht mehr auflösen, und der
    // Lauf endet, lange bevor die Durchgänge ausgehen.
    let mut b = narrow_board();
    b["tracks"] = json!([]);
    let options = json!({"level": "dissolve", "max_passes": 20, "stagnation_passes": 2});
    let (result, _) = route_with(&b, &["A", "B"], options, None);
    let complete: Vec<bool> = result["nets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["complete"].as_bool().unwrap())
        .collect();
    assert_eq!(complete.iter().filter(|&&c| c).count(), 1, "{result}");
    assert!(
        result["passes"].as_u64().unwrap() <= 6,
        "{}",
        result["passes"]
    );
    assert_clear(&b, &result);
}

/// @relation(RK-055, RTE-035, scope=function)
#[test]
fn dissolving_keeps_fixed_and_locked_copper() {
    // RK-055, RTE-035: Geschützte Klassen und Gesperrtes bleiben auch hier.
    let mut b = narrow_board();
    let options = json!({"level": "dissolve", "fixed_classes": ["Default"]});
    let (result, _) = route_with(&b, &["A"], options, None);
    assert_eq!(result["removed_tracks"], json!([]));
    b["tracks"][0]["locked"] = json!(true);
    let (result, _) = route_with(&b, &["A"], json!({"level": "dissolve"}), None);
    assert_eq!(result["removed_tracks"], json!([]));
    assert_eq!(result["locked_in_way"], json!(["t1"]));
    let options = json!({"level": "dissolve", "shove_locked": true});
    let (result, _) = route_with(&b, &["A"], options, None);
    assert_eq!(result["removed_tracks"], json!(["t1"]));
    assert_eq!(result["nets"][0]["complete"], true);
}

/// @relation(RK-071, scope=function)
#[test]
fn dissolving_counts_only_when_it_helps() {
    // RK-071: Beide Netze sind gewählt, nur eines passt. B ist verbunden.
    // Auflösen tauschte nur, welches offen ist: Es bleibt beim Stand ohne.
    let b = narrow_board();
    // Ohne Ausweichstrategien (RK-059), damit die Läufe zu zählen sind.
    let options = |level: &str| json!({"level": level, "fallback_runs": 0});
    let (result, events) = route_with(&b, &["A", "B"], options("dissolve"), None);
    assert_eq!(result["removed_tracks"], json!([]));
    assert_eq!(result["dissolved"], json!([]));
    assert_eq!(result["nets"][0]["complete"], false);
    assert_eq!(result["nets"][1]["complete"], true);
    // Der Kern hat es mit Auflösen versucht: Nach dem Lauf mit "schieben"
    // beginnt ein zweiter wieder bei Durchgang 1.
    let (_, gentle) = route_with(&b, &["A", "B"], options("shove"), None);
    assert_eq!(runs(&gentle), 1);
    assert_eq!(runs(&events), 2);
    // Und der zweite Lauf hätte B aufgelöst: Für sich allein tut er es.
    let (alone, _) = route_with(&b, &["A"], json!({"level": "dissolve"}), None);
    assert_eq!(alone["dissolved"], json!(["B"]));
}

/// Zahl der Läufe hinter den Meldungen: Jeder beginnt mit dem ersten Netz
/// von Durchgang 1.
fn runs(events: &[Value]) -> usize {
    let mut runs = 0;
    for event in events {
        if event["pass"] == 1 && event["index"] == 1 {
            runs += 1;
        }
    }
    runs
}

/// Wie `strip`, dazu eine Leiterbahn von C, die A den Weg versperrt. Am
/// Streifen vorbei ist oben und unten Platz.
fn strip_behind_track() -> Value {
    let mut b = strip(-5 * MM, 5 * MM);
    // Kurz genug, dass der Weg außen herum in Reichweite der Suche liegt.
    b["zones"] = json!([zone("B", "F.Cu", rect(5 * MM, 0, 2 * MM, 12 * MM))]);
    b["pads"].as_array_mut().unwrap().extend([
        pad("D1.1", "C", 2 * MM, -12 * MM, "F.Cu"),
        pad("D1.2", "C", 2 * MM, 12 * MM, "F.Cu"),
    ]);
    b["tracks"] = json!([track(
        "t1",
        "C",
        "F.Cu",
        (2 * MM, -12 * MM),
        (2 * MM, 12 * MM)
    )]);
    b["outline"] = json!([{"points": [[-3 * MM, -13 * MM], [14 * MM, -13 * MM], [14 * MM, 13 * MM],
                                      [-3 * MM, 13 * MM], [-3 * MM, -13 * MM]], "width": 0}]);
    b
}

/// @relation(RK-034, scope=function)
#[test]
fn dissolving_spares_a_plane_like_any_other_way() {
    // RK-034: Auch der Weg durch aufgelöstes Kupfer zerteilt die Fläche von
    // B nicht, wenn es um sie herum geht.
    let b = strip_behind_track();
    let options = json!({"level": "dissolve", "shove_depth": 0});
    let (result, _) = route_with(&b, &["A"], options, None);
    assert_eq!(result["nets"][0]["complete"], true, "{result}");
    assert_eq!(result["removed_tracks"], json!(["t1"]));
    assert_eq!(result["cut_zones"], json!([]));
}

/// @relation(RK-034, scope=function)
#[test]
fn shoving_spares_a_plane_like_any_other_way() {
    // RK-034: Dasselbe gilt für den Weg durch verdrängtes Kupfer.
    let b = strip_behind_track();
    let (result, _) = route_with(&b, &["A"], json!({"level": "shove"}), None);
    assert_eq!(result["nets"][0]["complete"], true, "{result}");
    assert_eq!(result["removed_tracks"], json!(["t1"]));
    assert_eq!(result["cut_zones"], json!([]));
}

/// Vier Lagen, ein Pad von A oben und eines auf der ersten Innenlage.
fn inner_board() -> Value {
    board(
        &["F.Cu", "In1.Cu", "In2.Cu", "B.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "In1.Cu"),
        ],
        vec![],
    )
}

/// @relation(RK-020, RK-021, scope=function)
#[test]
fn via_goes_through_all_layers_unless_the_board_allows_more() {
    // RK-020: Die Platine erlaubt nur durchgehende Vias, auch wenn die
    // anderen Typen billiger eingestellt sind.
    let b = inner_board();
    let cheap = json!({"vias": {"blind_cost": 1, "micro_cost": 1}});
    let (result, _) = route_with(&b, &["A"], cheap, None);
    assert_eq!(result["nets"][0]["complete"], true, "{result}");
    let vias = result["vias"].as_array().unwrap();
    assert_eq!(vias.len(), 1);
    assert_eq!(vias[0]["kind"], "through");
    assert_eq!(vias[0]["layers"], json!(["F.Cu", "B.Cu"]));
}

/// @relation(RK-020, RK-022, scope=function)
#[test]
fn via_type_follows_its_cost() {
    // RK-022: Jeder Via-Typ hat eigene Kosten. RK-020: Ohne Angabe sind
    // die anderen Typen teurer, das durchgehende Via gewinnt.
    let mut b = inner_board();
    b["rules"]["allow_blind_buried_vias"] = json!(true);
    b["rules"]["allow_microvias"] = json!(true);
    b["classes"][0]["microvia_diameter"] = json!(300_000);
    b["classes"][0]["microvia_drill"] = json!(100_000);
    let kind = |options: Value| {
        let (result, _) = route_with(&b, &["A"], options, None);
        assert_eq!(result["nets"][0]["complete"], true, "{result}");
        let vias = result["vias"].as_array().unwrap();
        assert_eq!(vias.len(), 1);
        assert_eq!(connected_after(&b, &result, "A"), (2, 2));
        vias[0].clone()
    };
    assert_eq!(kind(json!({}))["kind"], "through");
    let blind = kind(json!({"vias": {"blind_cost": 1_000_000}}));
    assert_eq!(blind["kind"], "blind");
    assert_eq!(blind["layers"], json!(["F.Cu", "In1.Cu"]));
    assert_eq!(blind["diameter"], VIA);
    let micro = kind(json!({"vias": {"micro_cost": 1_000_000}}));
    assert_eq!(micro["kind"], "micro");
    assert_eq!(micro["layers"], json!(["F.Cu", "In1.Cu"]));
    assert_eq!(micro["diameter"], 300_000);
    assert_eq!(micro["drill"], 100_000);
    // Bei gleichen Kosten bleibt es bei der Reihenfolge: durchgehend zuerst.
    let even =
        json!({"vias": {"cost": 3_000_000, "blind_cost": 3_000_000, "micro_cost": 3_000_000}});
    assert_eq!(kind(even)["kind"], "through");
}

/// @relation(RK-020, RK-021, RK-023, scope=function)
#[test]
fn microvia_joins_only_neighbouring_layers() {
    // Das Ziel liegt zwei Lagen tiefer: Ein Microvia allein reicht nicht.
    let mut b = inner_board();
    b["pads"][1] = pad("R2.1", "A", 10 * MM, 0, "In2.Cu");
    b["rules"]["allow_microvias"] = json!(true);
    b["classes"][0]["microvia_diameter"] = json!(300_000);
    b["classes"][0]["microvia_drill"] = json!(100_000);
    let (result, _) = route_with(&b, &["A"], json!({"vias": {"micro_cost": 4_000_000}}), None);
    assert_eq!(result["nets"][0]["complete"], true, "{result}");
    let vias = result["vias"].as_array().unwrap();
    assert_eq!(vias.len(), 1);
    assert_eq!(vias[0]["kind"], "through");
    // Zwei Microvias nacheinander sind billiger als ein durchgehendes Via.
    let (result, _) = route_with(&b, &["A"], json!({"vias": {"micro_cost": 1_000_000}}), None);
    let kinds: Vec<&str> = result["vias"]
        .as_array()
        .unwrap()
        .iter()
        .map(|via| via["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["micro", "micro"], "{result}");
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
    // RK-023: Die beiden Bohrungen halten den Abstand der Platine.
    let at = |i: usize| {
        let p = &result["vias"][i]["position"];
        (p[0].as_i64().unwrap() as f64, p[1].as_i64().unwrap() as f64)
    };
    let gap = ((at(0).0 - at(1).0).powi(2) + (at(0).1 - at(1).1).powi(2)).sqrt();
    assert!(gap >= 250_000.0 + 100_000.0, "{result}");
}

/// @relation(RK-020, RK-021, scope=function)
#[test]
fn blind_via_fits_where_a_through_via_does_not() {
    // Die unterste Lage ist voll mit fremdem Kupfer: Ein durchgehendes Via
    // passt nirgends. Erlaubt die Platine Vias über einen Teil der Lagen,
    // nimmt der Kern eines, auch wenn es mehr kostet.
    let mut b = inner_board();
    let mut wide = track("t1", "B", "B.Cu", (-3 * MM, 0), (13 * MM, 0));
    wide["width"] = json!(12 * MM);
    b["tracks"] = json!([wide]);
    b["outline"] = json!([{"points": [[-4 * MM, -5 * MM], [14 * MM, -5 * MM], [14 * MM, 5 * MM],
                                      [-4 * MM, 5 * MM], [-4 * MM, -5 * MM]], "width": 0}]);
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], false);
    b["rules"]["allow_blind_buried_vias"] = json!(true);
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true, "{result}");
    assert_eq!(result["vias"][0]["kind"], "blind");
    assert_eq!(result["vias"][0]["layers"], json!(["F.Cu", "In1.Cu"]));
}

/// Zwei Wände zwischen den Pads von A: oben eine Leiterbahn von P, unten
/// eine von B. Außen herum ist kein Platz.
fn two_walls() -> Value {
    let mut b = board(
        &["F.Cu", "B.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.2", "A", 10 * MM, 0, "F.Cu"),
            pad("C1.1", "P", 5 * MM, -5 * MM, "F.Cu"),
            pad("C1.2", "P", 5 * MM, 5 * MM, "F.Cu"),
            pad("C2.1", "B", 5 * MM, -5 * MM, "B.Cu"),
            pad("C2.2", "B", 5 * MM, 5 * MM, "B.Cu"),
        ],
        vec![
            track("t1", "P", "F.Cu", (5 * MM, -5 * MM), (5 * MM, 5 * MM)),
            track("t2", "B", "B.Cu", (5 * MM, -5 * MM), (5 * MM, 5 * MM)),
        ],
    );
    b["outline"] = json!([{"points": [[-MM, -6 * MM], [11 * MM, -6 * MM], [11 * MM, 6 * MM],
                                      [-MM, 6 * MM], [-MM, -6 * MM]], "width": 0}]);
    b
}

/// @relation(RK-042, scope=function)
#[test]
fn net_with_priority_is_dissolved_last() {
    // RK-042: Ohne Vorrang weicht die Leiterbahn von P, das spart zwei Vias.
    let b = two_walls();
    let options = json!({"level": "dissolve", "shove_depth": 0});
    let (result, _) = route_with(&b, &["A"], options, None);
    assert_eq!(result["nets"][0]["complete"], true, "{result}");
    assert_eq!(result["removed_tracks"], json!(["t1"]));
    // Mit Vorrang für P geht A lieber über die andere Lage.
    let options = json!({"level": "dissolve", "shove_depth": 0, "priority_classes": ["Power"]});
    let (result, _) = route_with(&b, &["A"], options, None);
    assert_eq!(result["nets"][0]["complete"], true, "{result}");
    assert_eq!(result["removed_tracks"], json!(["t2"]));
    // Die Kosten sind einstellbar: Sind sie so niedrig wie bei den anderen
    // Netzen, weicht wieder P.
    let options = json!({"level": "dissolve", "shove_depth": 0, "priority_classes": ["Power"],
                         "priority_rip_cost": 2_000_000});
    let (result, _) = route_with(&b, &["A"], options, None);
    assert_eq!(result["removed_tracks"], json!(["t1"]));
    // Etwas teurer als andere Netze, aber billiger als der Umweg mit zwei
    // Vias: P weicht weiterhin.
    let options = json!({"level": "dissolve", "shove_depth": 0, "priority_classes": ["Power"],
                         "priority_rip_cost": 3_000_000});
    let (result, _) = route_with(&b, &["A"], options, None);
    assert_eq!(result["removed_tracks"], json!(["t1"]));
}

/// @relation(RK-040, scope=function)
#[test]
fn track_width_follows_the_layer() {
    // RK-040: Die Netzklasse gibt für B.Cu eine andere Breite vor. Eine
    // fremde Leiterbahn zwingt den Weg auf die andere Lage.
    let mut b = board(
        &["F.Cu", "B.Cu"],
        vec![
            pad("R1.1", "A", 0, 0, "F.Cu"),
            pad("R2.1", "A", 10 * MM, 0, "F.Cu"),
        ],
        vec![track(
            "t1",
            "B",
            "F.Cu",
            (5 * MM, -6 * MM),
            (5 * MM, 6 * MM),
        )],
    );
    b["outline"] = json!([{"points": [[-5 * MM, -6 * MM], [15 * MM, -6 * MM], [15 * MM, 6 * MM],
                                      [-5 * MM, 6 * MM], [-5 * MM, -6 * MM]], "width": 0}]);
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
    // Der Abstand gilt mit der Breite der jeweiligen Lage.
    assert_clear(&b, &result);
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
    // Eine andere Klasse ohne eigene Angabe übernimmt die der Lage nicht
    // von `Default`, wenn sie selbst eine Breite nennt.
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
    // RK-040: Zwischen zwei fremden Leiterbahnen auf B.Cu ist Platz für
    // 0,15 mm, aber nicht für 0,25 mm. Die Pads liegen auf B.Cu, auf F.Cu
    // sperrt eine fremde Leiterbahn den Weg nicht: Es gibt nur eine Lage.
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
