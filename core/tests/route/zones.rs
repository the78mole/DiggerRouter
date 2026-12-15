//! Keepout areas and copper zones.

use super::common::{
    all_tracks, assert_clear, board, connected_after, keepout, length, pad, point, rect, route,
    route_with, segment_ring, strip, tht, track, zone, MM, P, VIA, WIDTH,
};
use serde_json::{json, Value};

/// Smallest distance of a new track on one of the layers to the rectangle.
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
    // RK-030: the keepout area lies between the pads, only on F.Cu.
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
    // The track must not reach into it with its width either.
    let gap = gap_to_rect(&result, &["F.Cu"], 5 * MM, 0, 2 * MM, 6 * MM);
    assert!(
        gap >= (WIDTH / 2) as f64,
        "track in the keepout area: {gap}"
    );
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
    assert_clear(&b, &result);

    // The same area only for vias: the track runs straight through.
    b["keepouts"][0]["tracks"] = json!(false);
    b["keepouts"][0]["vias"] = json!(true);
    let result = route(&b, &["A"]);
    assert_eq!(result["tracks"].as_array().unwrap().len(), 1);

    // A keepout area that names no copper layer does not apply to the core.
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
    // The path needs a via: the target lies on the other layer. Around the
    // middle of the path vias are forbidden.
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
    assert!(gap >= (VIA / 2) as f64, "via in the keepout area: {gap}");
    let outside = (at.0 - 5.0 * MM as f64).abs() > 3.0 * MM as f64 || at.1.abs() > 3.0 * MM as f64;
    assert!(outside, "via in the keepout area: {at:?}");
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
}

/// @relation(RK-030, scope=function)
#[test]
fn keepout_blocks_only_its_own_shape() {
    // A keepout area in L shape. R2.1 lies in the corner that the L leaves
    // free. If the core blocked the bounding rectangle, the pad could not be
    // reached.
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
    // RK-032: two pads on F.Cu, far apart. On B.Cu lies the zone of the net.
    // One via each is shorter than the track.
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
    // RK-036: the zone on F.Cu already connects both pads. Without the
    // setting it stays that way.
    let mut b = board(
        &["F.Cu", "B.Cu"],
        vec![tht("J1.1", "A", 0, 0), tht("J2.1", "A", 10 * MM, 0)],
        vec![],
    );
    b["zones"] = json!([zone("A", "F.Cu", rect(5 * MM, 0, 30 * MM, 20 * MM))]);
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true, "{result}");
    assert_eq!(result["tracks"].as_array().unwrap().len(), 0);
    // With loops for the net class the core lays the track in addition.
    let (result, _) = route_with(&b, &["A"], json!({"loop_classes": ["Default"]}), None);
    assert_eq!(result["nets"][0]["complete"], true, "{result}");
    assert_eq!(result["tracks"].as_array().unwrap().len(), 1);
    assert_clear(&b, &result);
    // A second run finds the track and lays nothing more.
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
    // The track of 2 mm costs less than two vias.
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
    // The zone leaves out the pad R2.1 (no connection), R1.1 is attached to
    // it. A short track into the zone connects R2.1.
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
    // From R2.1 into the zone, not up to R1.1.
    assert!(length(&result) < 10.0 * MM as f64, "{}", length(&result));
    assert_eq!(connected_after(&b, &result, "A"), (2, 2));
}

/// @relation(RTE-011, scope=function)
#[test]
fn plane_without_pads_is_no_open_connection() {
    // A zone of the net that nobody reaches does not make the net incomplete:
    // the endpoints have to be connected.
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

/// Keepout areas around the pads of `strip` that leave only the path through
/// the strip.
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
    // RK-034: the straight path would separate C1.1 and C2.1 from each other.
    // Around the strip the zone stays whole.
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
    // Both pads of B lie on the same side of the track.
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
    // Keepout areas above and below the strip: there is only the path through
    // the zone. The connection takes precedence, the island is reported. Two
    // further keepout areas take the way around A from B.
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
    // Two pads that fall apart: both are reported.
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
    // The only path of A splits the zone of B. The pads of B count as open
    // afterwards, and the core connects them with a track around A, even if B
    // was not chosen. Then no hint remains.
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
    // B belongs to an excluded net class: the core lays no track for B and
    // reports the pads cut off.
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
    // With a second layer the path leads through below the strip.
    let mut b = strip(-8 * MM, 8 * MM);
    b["layers"] = json!([{"name": "F.Cu"}, {"name": "B.Cu"}]);
    b["keepouts"] = json!(fence(&["F.Cu"]));
    let result = route(&b, &["A"]);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(result["vias"].as_array().unwrap().len(), 2);
    assert_eq!(result["cut_zones"], json!([]));
    assert_clear(&b, &result);
}

/// A is attached to its strip only through the routing: R1.1 lies in it, R2.1
/// is added with a track. B wants to go across the strip, between the two
/// connections. Its pads lie at `-x` and `10 mm + x`.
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
    // B is the longer net and gets its turn after A. The straight path would
    // separate R2.1 from R1.1: B gives way.
    let b = joined_strip(5 * MM);
    let result = route(&b, &["A", "B"]);
    assert_eq!(result["nets"][0]["complete"], true);
    assert_eq!(result["nets"][1]["complete"], true);
    assert_eq!(result["cut_zones"], json!([]));
    // No track in the strip between the two connections.
    let between = gap_to_rect(&result, &["F.Cu"], 5 * MM, 0, 2 * MM, 15 * MM);
    assert!(between >= (WIDTH / 2) as f64, "{between}");
    assert_clear(&b, &result);
}

/// @relation(RK-032, scope=function)
#[test]
fn plane_behind_new_copper_is_no_target() {
    // B is the shorter net and already lies across the strip when A gets its
    // turn. A connection of R2.1 to the upper piece of the strip would no
    // longer be attached to R1.1 after filling: A therefore leads the track
    // up to the pad.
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

/// Two pads of A, between them a strip of the zone of B on F.Cu.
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
    // RK-033: across the zone it is 2 mm, around the outside just under 3 mm
    // more.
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
    // A factor below 1 counts like 1: the zone attracts no track.
    assert!(through(json!({"zones": {"cost": 0.1}})));
}

/// @relation(RK-033, scope=function)
#[test]
fn zone_cost_can_differ_by_net_and_zone() {
    // RK-033: the zone takes precedence over its net, the net over the
    // default.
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
    // RK-033: the zone reaches much further here than a detour would ever pay
    // off.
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
    // On F.Cu a track of B separates the pads up to the edge, on B.Cu the
    // zone of B lies around R2.1: every via would sit in it.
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
    // The zone of the own net stays target and path.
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
    // Straightening does not cut short through the zone.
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
    // The zone of B is an obstacle, R2.1 of A lies in its hole and R1.1 too:
    // the path in the hole stays free.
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
