//! Einstellungen des Laufs: Lagen, Vias und Netzklassen.

use super::common::{
    assert_clear, board, connected_after, pad, record, route, route_with, three_nets, tht, track,
    MM,
};
use digger_core::protocol::handle;
use serde_json::{json, Value};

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
    record(&request);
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
        record(&request);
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
