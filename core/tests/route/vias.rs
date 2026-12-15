//! Via types.

use super::common::{board, connected_after, pad, route, route_with, track, MM, VIA};
use serde_json::{json, Value};

/// Four layers, one pad of A on top and one on the first inner layer.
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
    // RK-020: the board allows only through vias, even if the other types are
    // set cheaper.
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
    // RK-022: every via type has a cost of its own. RK-020: without a value
    // the other types are more expensive, the through via wins.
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
    // At equal cost the order stays: through first.
    let even =
        json!({"vias": {"cost": 3_000_000, "blind_cost": 3_000_000, "micro_cost": 3_000_000}});
    assert_eq!(kind(even)["kind"], "through");
}

/// @relation(RK-020, RK-021, RK-023, scope=function)
#[test]
fn microvia_joins_only_neighbouring_layers() {
    // The target lies two layers deeper: one microvia alone does not suffice.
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
    // Two microvias in a row are cheaper than one through via.
    let (result, _) = route_with(&b, &["A"], json!({"vias": {"micro_cost": 1_000_000}}), None);
    let kinds: Vec<&str> = result["vias"]
        .as_array()
        .unwrap()
        .iter()
        .map(|via| via["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["micro", "micro"], "{result}");
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
    // RK-023: the two drill holes keep the clearance of the board.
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
    // The bottommost layer is full of foreign copper: a through via fits
    // nowhere. If the board allows vias across a part of the layers, the core
    // takes one, even if it costs more.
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
