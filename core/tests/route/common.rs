//! Gemeinsames der Tests: Platinen bauen, den Kern aufrufen und Abstände mit
//! eigener Rechnung prüfen.

use digger_core::protocol::handle;
use serde_json::{json, Value};

pub use crate::shared::{rect, track, MM, WIDTH};

pub const CLEARANCE: i64 = 200_000;
pub const VIA: i64 = 600_000;
pub const EDGE: i64 = 300_000;

/// SMD-Pad von 1 mm x 1 mm. Die ID ist `<Bauteil>.<Pin>`.
pub fn pad(id: &str, net: &str, x: i64, y: i64, layer: &str) -> Value {
    let (component, number) = id.split_once('.').unwrap();
    json!({
        "id": id, "net": net, "component": component, "number": number, "position": [x, y],
        "shapes": [{"layer": layer, "polygons": [rect(x, y, MM, MM)]}]
    })
}

/// Durchkontaktiertes Pad von 1,6 mm mit 0,8 mm Bohrung.
pub fn tht(id: &str, net: &str, x: i64, y: i64) -> Value {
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

pub fn board(layers: &[&str], pads: Vec<Value>, tracks: Vec<Value>) -> Value {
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

/// Eine Platine von 20 mm x 12 mm, die eine fremde Leiterbahn des Netzes B
/// auf F.Cu bei x = 5 mm von Rand zu Rand teilt.
pub fn walled(layers: &[&str], pads: Vec<Value>) -> Value {
    let wall = track("t1", "B", "F.Cu", (5 * MM, -6 * MM), (5 * MM, 6 * MM));
    let mut b = board(layers, pads, vec![wall]);
    b["outline"] = json!([{"points": [[-5 * MM, -6 * MM], [15 * MM, -6 * MM], [15 * MM, 6 * MM],
                                      [-5 * MM, 6 * MM], [-5 * MM, -6 * MM]], "width": 0}]);
    b
}

/// Zwei Stiftleisten mit je sechs Pins, die Netze A und B im Wechsel. Die
/// zweite Leiste ist gespiegelt, die Verbindungen kreuzen sich also.
pub fn crossed_headers() -> Vec<Value> {
    (0..6)
        .flat_map(|i| {
            let net = if i % 2 == 0 { "A" } else { "B" };
            [
                tht(&format!("J1.{i}"), net, i * 2_540_000, 0),
                tht(&format!("J2.{i}"), net, (5 - i) * 2_540_000, 12 * MM),
            ]
        })
        .collect()
}

/// Legt die Anfrage als Datei ab, wenn `DIGGER_RECORD_REQUESTS` einen Ordner
/// nennt. Mit diesen Anfragen vergleicht `tools/compare_cores.py` zwei
/// Fassungen des Kerns. Der Name der Datei folgt aus dem Inhalt: Gleiche
/// Anfragen landen in derselben Datei.
pub fn record(request: &Value) {
    use std::hash::{Hash, Hasher};

    let Some(dir) = std::env::var_os("DIGGER_RECORD_REQUESTS") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let text = request.to_string();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    let name = format!("{:016x}.json", hasher.finish());
    std::fs::create_dir_all(&dir).expect("Ordner für die Anfragen");
    // Erst unter eigenem Namen schreiben: Die Tests laufen nebeneinander.
    let part = dir.join(format!("{name}.{:?}.part", std::thread::current().id()));
    std::fs::write(&part, text).expect("Anfrage schreiben");
    std::fs::rename(&part, dir.join(name)).expect("Anfrage ablegen");
}

pub fn route(board: &Value, nets: &[&str]) -> Value {
    let request = json!({"schema": 1, "command": "route", "board": board, "nets": nets});
    record(&request);
    let response = serde_json::to_value(handle(&request.to_string())).unwrap();
    assert_eq!(response["ok"], true, "{response}");
    response["result"].clone()
}

pub type P = (f64, f64);

pub fn point(value: &Value) -> P {
    (value[0].as_f64().unwrap(), value[1].as_f64().unwrap())
}

pub fn point_segment(p: P, a: P, b: P) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0)
    };
    ((p.0 - a.0 - t * dx).powi(2) + (p.1 - a.1 - t * dy).powi(2)).sqrt()
}

pub fn crossing(a: P, b: P, c: P, d: P) -> bool {
    let side = |p: P, q: P, r: P| (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0);
    side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0
}

pub fn segment_segment(a: P, b: P, c: P, d: P) -> f64 {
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
pub fn segment_ring(a: P, b: P, ring: &[P]) -> f64 {
    (0..ring.len())
        .map(|i| segment_segment(a, b, ring[i], ring[(i + 1) % ring.len()]))
        .fold(f64::INFINITY, f64::min)
}

pub fn pad_ring(pad: &Value, layer: &str) -> Option<Vec<P>> {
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
pub fn assert_clear(board: &Value, result: &Value) {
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

pub fn length(result: &Value) -> f64 {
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
pub fn connected_after(board: &Value, result: &Value, net: &str) -> (u64, u64) {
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
    record(&request);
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

/// Routet mit Einstellungen. `cancel_at` bricht ab, sobald der Kern das Netz
/// an dieser Stelle des ersten Durchgangs meldet. Liefert das Ergebnis und
/// die Meldungen zum Stand.
pub fn route_with(
    board: &Value,
    nets: &[&str],
    options: Value,
    cancel_at: Option<u64>,
) -> (Value, Vec<Value>) {
    use digger_core::protocol::{respond, Request};
    use std::sync::atomic::{AtomicBool, Ordering};

    let request = json!({
        "schema": 1, "command": "route", "board": board, "nets": nets, "options": options
    });
    record(&request);
    let request: Request = serde_json::from_value(request).unwrap();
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
pub fn three_nets() -> Value {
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

pub fn keepout(layers: &[&str], polygon: Value, tracks: bool, vias: bool) -> Value {
    json!({"id": "ko", "layers": layers, "polygons": [polygon], "tracks": tracks, "vias": vias})
}

pub fn zone(net: &str, layer: &str, polygon: Value) -> Value {
    json!({"id": format!("zone-{net}-{layer}"), "net": net,
           "fills": [{"layer": layer, "polygons": [polygon]}]})
}

/// Netz A quer über einen Streifen der Fläche von B, an dem zwei Pads von B
/// hängen: bei `y` oben und unten.
pub fn strip(upper: i64, lower: i64) -> Value {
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

/// SMD-Pad mit freien Maßen.
pub fn pad_of(id: &str, net: &str, x: i64, y: i64, w: i64, h: i64, layer: &str) -> Value {
    let (component, number) = id.split_once('.').unwrap();
    json!({
        "id": id, "net": net, "component": component, "number": number, "position": [x, y],
        "shapes": [{"layer": layer, "polygons": [rect(x, y, w, h)]}]
    })
}

/// Kreuzt eine neue Leiterbahn die Strecke `c`-`d`?
pub fn crosses(result: &Value, c: P, d: P) -> bool {
    result["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| crossing(point(&t["start"]), point(&t["end"]), c, d))
}

/// Ist jede neue Leiterbahn waagrecht, senkrecht oder (wenn erlaubt) unter 45°?
pub fn all_tracks(result: &Value, allowed: impl Fn(f64, f64) -> bool) -> bool {
    result["tracks"].as_array().unwrap().iter().all(|t| {
        let (a, b) = (point(&t["start"]), point(&t["end"]));
        allowed((b.0 - a.0).abs(), (b.1 - a.1).abs())
    })
}

/// Der Stand nach dem Schieben: die Platine ohne das Kupfer, das weichen
/// musste. Die neuen Leiterbahnen stehen weiter im Ergebnis.
pub fn without_removed(board: &Value, result: &Value) -> Value {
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
pub fn crossing_board(other: &str, right: i64) -> Value {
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

/// Wie `crossing_board`, aber zu beiden Seiten ohne Platz: Auf einer Lage
/// kann nur eines der beiden Netze verbunden sein.
pub fn narrow_board() -> Value {
    let mut b = crossing_board("B", 15 * MM);
    b["outline"] = json!([{"points": [[-MM, -6 * MM], [11 * MM, -6 * MM], [11 * MM, 6 * MM],
                                      [-MM, 6 * MM], [-MM, -6 * MM]], "width": 0}]);
    b
}
