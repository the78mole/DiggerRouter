//! Stufe "auflösen".

use super::common::{
    assert_clear, board, connected_after, crossing_board, narrow_board, pad, rect, route_with,
    strip, track, without_removed, zone, MM,
};
use serde_json::{json, Value};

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
