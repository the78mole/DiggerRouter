//! Sperrflächen und Kupferflächen.

use super::common::{
    all_tracks, assert_clear, board, connected_after, keepout, length, pad, point, rect, route,
    route_with, segment_ring, strip, tht, track, zone, MM, P, VIA, WIDTH,
};
use serde_json::{json, Value};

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
