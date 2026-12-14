//! Mehrere Netze, Durchgänge und Abbruch.

use super::common::{
    assert_clear, board, connected_after, pad, rect, route, route_with, three_nets, tht, track,
    CLEARANCE, EDGE, MM, VIA, WIDTH,
};
use serde_json::{json, Value};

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
