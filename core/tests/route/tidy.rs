//! Straffen und Nachoptimierung.

use super::common::{assert_clear, board, connected_after, length, pad, route_with, MM};
use serde_json::{json, Value};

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
