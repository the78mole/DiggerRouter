//! Stufe "schieben".

use super::common::{
    assert_clear, board, connected_after, crossing_board, narrow_board, pad, route_with, track,
    without_removed, MM, VIA, WIDTH,
};
use serde_json::{json, Value};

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
