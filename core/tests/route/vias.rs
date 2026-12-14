//! Via-Typen.

use super::common::{board, connected_after, pad, route, route_with, track, MM, VIA};
use serde_json::{json, Value};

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
