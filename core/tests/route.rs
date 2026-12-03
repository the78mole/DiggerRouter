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

#[test]
fn open_connections_are_tried_again_a_limited_number_of_times() {
    // RK-050, RK-073: drei Versuche, dann gibt der Kern die Verbindung auf.
    let (result, events) = route_with(
        &blocked_and_free(),
        &["A", "P"],
        json!({"max_passes": 10, "stagnation_passes": 10}),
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
