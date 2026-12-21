//! Tests for the obstacles of the core: what the board turns into and which
//! distance a new track and a new via keep from it.
//!
//! The tests only ask whether a via or a track fits at a place. They compute
//! the required distance themselves from the rules of the board. All widths
//! and diameters are odd so that the rounding of the half sizes is checked
//! too.
//!
//! @relation(RK-016, RK-023, scope=file)

use super::net_rules::net_table;
use super::net_rules::NetRules;
use super::obstacle_map::ObstacleMap;
use super::setup::{build_obstacle_map, Layers};
use super::MARGIN;
use digger_board::geom::Pt;
use digger_board::model::Board;
use serde_json::{json, Value};

const MM: i64 = 1_000_000;
/// Clearance of the net class.
const CLEARANCE: i64 = 200_000;
/// Width of the tracks of A and its half, rounded up.
const WIDTH: i64 = 250_001;
const HALF: i64 = 125_001;
/// Via of A: diameter and drill with their halves, rounded up.
const VIA: i64 = 600_001;
const VIA_HALF: i64 = 300_001;
const DRILL: i64 = 300_001;
const DRILL_HALF: i64 = 150_001;
const EDGE: i64 = 310_000;
const HOLE_TO_HOLE: i64 = 240_000;
const HOLE_CLEARANCE: i64 = 260_000;

/// Board with two layers and the nets A (is routed) and B.
fn board(extra: Value) -> Board {
    let mut board = json!({
        "layers": [{"name": "F.Cu"}, {"name": "B.Cu"}],
        "rules": {"min_clearance": 0, "min_copper_edge_clearance": EDGE,
                  "min_hole_to_hole": HOLE_TO_HOLE, "min_hole_clearance": HOLE_CLEARANCE},
        "classes": [{"name": "Default", "clearance": CLEARANCE, "track_width": WIDTH,
                     "via_diameter": VIA, "via_drill": DRILL}],
        "nets": [{"name": "A", "class": "Default"}, {"name": "B", "class": "Default"}],
    });
    for (key, value) in extra.as_object().expect("an object") {
        board[key] = value.clone();
    }
    serde_json::from_value(board).expect("a valid board")
}

/// The obstacles of the board and the parameters of net A.
fn obstacle_map(board: &Board) -> (ObstacleMap, NetRules) {
    let nets = net_table(board);
    let map = build_obstacle_map(board, &nets, &Layers::of(board)).expect("obstacles of the board");
    let rules = nets.rules[nets.ids["A"] as usize];
    (map, rules)
}

/// Does a via of A from the first to the second layer fit at this place?
fn via_fits(map: &ObstacleMap, p: &NetRules, at: Pt) -> bool {
    map.via_choice(p, &[1, 1, 1], at, 0, 1).is_some()
}

/// Does a vertical track of A at `x` fit on the layer?
fn track_fits(map: &ObstacleMap, p: &NetRules, layer: usize, x: i64) -> bool {
    let (a, b) = (Pt::new(x, -MM / 2), Pt::new(x, MM / 2));
    // Both checks of the core have to agree.
    let blocked = map.track_blocked(p, layer, a, b);
    assert_eq!(blocked, map.segment_blocked(p, layer, a, b), "x = {x}");
    !blocked
}

/// The smallest distance from `x = 0` to the right from which `fits` holds.
/// One nanometre closer there is no room any more.
fn first_fit(fits: impl Fn(i64) -> bool) -> i64 {
    assert!(!fits(0), "there is room at 0 already");
    let (mut blocked, mut free) = (0, 5 * MM);
    assert!(fits(free), "no room even far away");
    while free - blocked > 1 {
        let middle = (blocked + free) / 2;
        if fits(middle) {
            free = middle;
        } else {
            blocked = middle;
        }
    }
    free
}

/// Distance of the centre of a via of A from the obstacle at `x = 0`.
fn via_distance(board: &Board) -> i64 {
    let (map, p) = obstacle_map(board);
    first_fit(|x| via_fits(&map, &p, Pt::new(x, 0)))
}

/// Distance of the centre line of a track of A from the obstacle at `x = 0`.
fn track_distance(board: &Board, layer: usize) -> i64 {
    let (map, p) = obstacle_map(board);
    first_fit(|x| track_fits(&map, &p, layer, x))
}

fn track(net: &str, layer: &str, width: i64) -> Value {
    json!({"id": "t1", "net": net, "layer": layer, "width": width,
           "start": [0, -3 * MM], "end": [0, 3 * MM]})
}

fn square(half: i64) -> Value {
    json!({"outline": [[-half, -half], [half, -half], [half, half], [-half, half]]})
}

fn smd(net: &str, half: i64) -> Value {
    json!({"id": "p1", "net": net, "position": [0, 0],
           "shapes": [{"layer": "F.Cu", "polygons": [square(half)]}]})
}

/// @relation(RK-023, scope=function)
#[test]
fn foreign_track_keeps_track_and_via_at_the_clearance_of_the_class() {
    let b = board(json!({"tracks": [track("B", "F.Cu", 300_001)]}));
    let copper = 150_001 + CLEARANCE + MARGIN;
    assert_eq!(track_distance(&b, 0), copper + HALF);
    assert_eq!(via_distance(&b), copper + VIA_HALF);
    // On the other layer it is in the way of no track.
    let (map, p) = obstacle_map(&b);
    assert!(track_fits(&map, &p, 1, 0));
}

#[test]
fn track_on_the_second_layer_blocks_only_there_and_every_via() {
    let b = board(json!({"tracks": [track("B", "B.Cu", 300_001)]}));
    let (map, p) = obstacle_map(&b);
    assert!(track_fits(&map, &p, 0, 0));
    assert_eq!(track_distance(&b, 1), 150_001 + CLEARANCE + MARGIN + HALF);
    assert_eq!(via_distance(&b), 150_001 + CLEARANCE + MARGIN + VIA_HALF);
}

#[test]
fn copper_of_the_own_net_is_no_obstacle() {
    let b = board(json!({"tracks": [track("A", "F.Cu", 300_001)]}));
    let (map, p) = obstacle_map(&b);
    assert!(track_fits(&map, &p, 0, 0));
    assert!(via_fits(&map, &p, Pt::new(0, 0)));
}

/// The larger clearance of two net classes applies.
#[test]
fn wider_clearance_of_the_other_class_counts() {
    let mut b = board(json!({"tracks": [track("B", "F.Cu", 300_001)]}));
    b.classes.push(
        serde_json::from_value(json!({"name": "Wide", "clearance": 450_000})).expect("class"),
    );
    b.nets[1].class = Some("Wide".into());
    assert_eq!(track_distance(&b, 0), 150_001 + 450_000 + MARGIN + HALF);
    // The minimum clearance of the board goes beyond that.
    b.rules.min_clearance = 500_000;
    assert_eq!(via_distance(&b), 150_001 + 500_000 + MARGIN + VIA_HALF);
}

/// @relation(RK-023, scope=function)
#[test]
fn foreign_via_blocks_with_its_copper_on_its_layers() {
    let via = json!({"id": "v1", "net": "B", "position": [0, 0], "diameter": 800_001,
                     "drill": 400_001, "layers": ["F.Cu", "B.Cu"]});
    let b = board(json!({"vias": [via]}));
    let copper = 400_001 + CLEARANCE + MARGIN;
    assert_eq!(track_distance(&b, 0), copper + HALF);
    assert_eq!(track_distance(&b, 1), copper + HALF);
    assert_eq!(via_distance(&b), copper + VIA_HALF);
}

#[test]
fn via_over_part_of_the_layers_blocks_only_there() {
    let via = json!({"id": "v1", "net": "B", "position": [0, 0], "diameter": 800_001,
                     "drill": 400_001, "layers": ["In1.Cu", "In2.Cu"]});
    let b = board(json!({
        "layers": [{"name": "F.Cu"}, {"name": "In1.Cu"}, {"name": "In2.Cu"}, {"name": "B.Cu"}],
        "vias": [via],
    }));
    let (map, p) = obstacle_map(&b);
    let free: Vec<bool> = (0..4).map(|l| track_fits(&map, &p, l, 0)).collect();
    assert_eq!(free, [true, false, false, true]);
    // A through via hits it on the inner layers.
    assert!(!via_fits(&map, &p, Pt::new(0, 0)));
}

/// RK-023: from a hole of the own net the new drill keeps the hole to hole
/// distance, the copper may touch.
///
/// @relation(RK-023, scope=function)
#[test]
fn hole_of_the_own_net_keeps_the_new_drill_away() {
    let via = json!({"id": "v1", "net": "A", "position": [0, 0], "diameter": 800_001,
                     "drill": 400_001, "layers": ["F.Cu", "B.Cu"]});
    let b = board(json!({"vias": [via]}));
    assert_eq!(
        via_distance(&b),
        200_001 + HOLE_TO_HOLE + MARGIN + DRILL_HALF
    );
    let (map, p) = obstacle_map(&b);
    assert!(track_fits(&map, &p, 0, 0));
    // The same for the hole of a pad. It is oblong: the larger size counts
    // in every direction.
    let pad = json!({"id": "p1", "net": "A", "position": [0, 0], "drill": [600_000, 900_000],
                     "shapes": [{"layer": "F.Cu", "polygons": [square(700_000)]},
                                {"layer": "B.Cu", "polygons": [square(700_000)]}]});
    let b = board(json!({"pads": [pad]}));
    assert_eq!(
        via_distance(&b),
        450_000 + HOLE_TO_HOLE + MARGIN + DRILL_HALF
    );
}

/// A hole without a net and almost without copper.
fn bare_hole() -> Value {
    json!({"pads": [{"id": "p1", "net": "", "position": [0, 0], "drill": [1_000_000, 1_000_000],
                     "shapes": [{"layer": "F.Cu", "polygons": [square(100_000)]}]}]})
}

/// @relation(RK-023, scope=function)
#[test]
fn foreign_hole_keeps_copper_and_drill_away() {
    let b = board(bare_hole());
    // Copper to hole, on every layer.
    for layer in 0..2 {
        assert_eq!(
            track_distance(&b, layer),
            500_000 + HOLE_CLEARANCE + MARGIN + HALF
        );
    }
    // For the via the edge of the copper decides here ...
    assert_eq!(
        via_distance(&b),
        500_000 + HOLE_CLEARANCE + MARGIN + VIA_HALF
    );
    // ... and with a large hole to hole distance the drill.
    let mut b = b;
    b.rules.min_hole_to_hole = 700_000;
    assert_eq!(via_distance(&b), 500_000 + 700_000 + MARGIN + DRILL_HALF);
}

/// @relation(RK-016, scope=function)
#[test]
fn via_stays_out_of_a_small_pad_of_the_own_net() {
    let b = board(json!({"pads": [smd("A", 500_000)]}));
    // The via touches the pad from outside at most.
    assert_eq!(via_distance(&b), 500_000 + VIA_HALF);
    let (mut map, p) = obstacle_map(&b);
    assert!(track_fits(&map, &p, 0, 0));
    // With the option "via in pad" it may go inside.
    map.via_in_pad = true;
    assert!(via_fits(&map, &p, Pt::new(0, 0)));
}

/// RK-016: a pad from three times the via diameter counts as a thermal pad,
/// a via of the own net always fits there.
///
/// @relation(RK-016, scope=function)
#[test]
fn via_fits_into_a_large_pad_of_the_own_net() {
    let large = (3 * VIA + 1) / 2;
    let (w, p) = obstacle_map(&board(json!({"pads": [smd("A", large)]})));
    assert!(via_fits(&w, &p, Pt::new(0, 0)));
    let (w, p) = obstacle_map(&board(json!({"pads": [smd("A", large - 1)]})));
    assert!(!via_fits(&w, &p, Pt::new(0, 0)));
    // Long but narrow is not large.
    let narrow = json!({"id": "p1", "net": "A", "position": [0, 0],
        "shapes": [{"layer": "F.Cu", "polygons": [{"outline": [
            [-3 * MM, -400_000], [3 * MM, -400_000], [3 * MM, 400_000], [-3 * MM, 400_000]]}]}]});
    let (w, p) = obstacle_map(&board(json!({"pads": [narrow]})));
    assert!(!via_fits(&w, &p, Pt::new(0, 0)));
}

/// RK-074: the own clearance of a pad applies if it is larger.
///
/// @relation(RK-074, scope=function)
#[test]
fn foreign_pad_keeps_its_own_clearance() {
    let b = board(json!({"pads": [smd("B", 500_000)]}));
    let copper = 500_000 + CLEARANCE + MARGIN;
    assert_eq!(track_distance(&b, 0), copper + HALF);
    assert_eq!(via_distance(&b), copper + VIA_HALF);
    let mut pad = smd("B", 500_000);
    pad["clearance"] = json!(350_000);
    let b = board(json!({"pads": [pad]}));
    let copper = 500_000 + 350_000 + MARGIN;
    assert_eq!(track_distance(&b, 0), copper + HALF);
    assert_eq!(via_distance(&b), copper + VIA_HALF);
    // On the layer without copper of the pad there is room.
    let (map, p) = obstacle_map(&b);
    assert!(track_fits(&map, &p, 1, 0));
}

/// Lines and areas on copper, for example text.
#[test]
fn graphic_on_copper_is_an_obstacle_on_its_layer() {
    let line = json!({"id": "g1", "layer": "B.Cu",
                      "strokes": [{"points": [[0, -3 * MM], [0, 3 * MM]], "width": 150_001}]});
    let b = board(json!({"graphics": [line]}));
    let (w, p) = obstacle_map(&b);
    assert!(track_fits(&w, &p, 0, 0));
    assert_eq!(track_distance(&b, 1), 75_001 + CLEARANCE + MARGIN + HALF);
    assert_eq!(via_distance(&b), 75_001 + CLEARANCE + MARGIN + VIA_HALF);
    let area = json!({"id": "g1", "layer": "F.Cu", "polygons": [square(400_000)]});
    let b = board(json!({"graphics": [area]}));
    assert_eq!(via_distance(&b), 400_000 + CLEARANCE + MARGIN + VIA_HALF);
}

/// A single point is a circle. It lies just before a border of the grid in
/// which the core looks up the obstacles: it has to be found from the cell
/// next to it too.
#[test]
fn single_point_is_found_from_the_neighbouring_cell() {
    let dot = json!({"id": "g1", "layer": "F.Cu",
                     "strokes": [{"points": [[900_000, 500_000]], "width": 100_001}]});
    let b = board(json!({"graphics": [dot]}));
    let (w, p) = obstacle_map(&b);
    let reach = 50_001 + CLEARANCE + MARGIN + VIA_HALF;
    assert!(900_000 + reach > MM, "the place lies in the next cell");
    assert!(!via_fits(&w, &p, Pt::new(900_000 + reach - 1, 500_000)));
    assert!(via_fits(&w, &p, Pt::new(900_000 + reach, 500_000)));
    let reach = 50_001 + CLEARANCE + MARGIN + HALF;
    assert!(!track_fits(&w, &p, 0, 900_000 + reach - 1));
    assert!(track_fits(&w, &p, 0, 900_000 + reach));
}

/// @relation(RK-030, scope=function)
#[test]
fn keepout_bans_what_it_names_on_its_copper_layers() {
    let keepout = |layers: Value, tracks: bool, vias: bool| {
        board(
            json!({"keepouts": [{"id": "k1", "layers": layers, "tracks": tracks, "vias": vias,
                                   "polygons": [square(2 * MM)]}]}),
        )
    };
    let fits = |b: &Board| {
        let (w, p) = obstacle_map(b);
        (
            track_fits(&w, &p, 0, 0),
            track_fits(&w, &p, 1, 0),
            via_fits(&w, &p, Pt::new(0, 0)),
        )
    };
    assert_eq!(
        fits(&keepout(json!(["F.Cu"]), true, true)),
        (false, true, false)
    );
    assert_eq!(
        fits(&keepout(json!(["B.Cu"]), true, true)),
        (true, false, false)
    );
    assert_eq!(
        fits(&keepout(json!(["F.Cu", "B.Cu"]), true, false)),
        (false, false, true)
    );
    assert_eq!(
        fits(&keepout(json!(["F.Cu", "B.Cu"]), false, true)),
        (true, true, false)
    );
    // Without a ban for copper and on layers without copper it does not apply.
    assert_eq!(
        fits(&keepout(json!(["F.Cu", "B.Cu"]), false, false)),
        (true, true, true)
    );
    assert_eq!(
        fits(&keepout(json!(["F.SilkS"]), true, true)),
        (true, true, true)
    );
    // Outside there is room, even close to the edge: the area blocks the
    // centre of the track and of the via only up to half their width.
    let b = keepout(json!(["F.Cu"]), true, true);
    let (w, p) = obstacle_map(&b);
    assert!(!track_fits(&w, &p, 0, 2 * MM + HALF));
    assert!(track_fits(&w, &p, 0, 2 * MM + HALF + MARGIN));
    assert!(!via_fits(&w, &p, Pt::new(2 * MM + VIA_HALF, 0)));
    assert!(via_fits(&w, &p, Pt::new(2 * MM + VIA_HALF + MARGIN, 0)));
}

#[test]
fn board_edge_keeps_copper_away_on_every_layer() {
    let b = board(json!({"outline": [{"points": [[0, -3 * MM], [0, 3 * MM]], "width": 0}]}));
    for layer in 0..2 {
        assert_eq!(track_distance(&b, layer), EDGE + MARGIN + HALF);
    }
    assert_eq!(via_distance(&b), EDGE + MARGIN + VIA_HALF);
}

/// The parameters of a net: what its class does not name comes from the
/// class `Default`. A width of 0 counts as not named.
///
/// @relation(RK-040, scope=function)
#[test]
fn missing_values_of_a_class_come_from_default() {
    let mut b = board(json!({}));
    b.classes.push(
        serde_json::from_value(json!({
            "name": "Empty", "track_width": 0, "layer_widths": {"B.Cu": 0}
        }))
        .expect("class"),
    );
    b.nets[0].class = Some("Empty".into());
    let (_, p) = obstacle_map(&b);
    assert_eq!(
        (p.clearance, p.via_diameter, p.via_drill),
        (CLEARANCE, VIA, DRILL)
    );
    assert_eq!((p.width(0), p.width(1)), (WIDTH, WIDTH));
    // A width per layer takes precedence over the width of the class (RK-040).
    b.classes[1].layer_widths.insert("B.Cu".into(), 400_000);
    let (_, p) = obstacle_map(&b);
    assert_eq!((p.width(0), p.width(1)), (WIDTH, 400_000));
    // The minimum sizes of the board go beyond the class.
    b.rules.min_track_width = 450_000;
    b.rules.min_via_diameter = 700_000;
    let (_, p) = obstacle_map(&b);
    assert_eq!(
        (p.width(0), p.width(1), p.via_diameter),
        (450_000, 450_000, 700_000)
    );
}

/// RK-022: if the microvia is the cheapest, its sizes count at the place, not
/// those of the through via.
///
/// @relation(RK-022, RK-023, scope=function)
#[test]
fn cheapest_via_type_is_checked_with_its_own_size() {
    let micro_board = |extra: Value| {
        let mut b = board(extra);
        b.rules.allow_microvias = true;
        b.classes[0].microvia_diameter = Some(300_001);
        b.classes[0].microvia_drill = Some(100_001);
        b
    };
    let distance = |b: &Board, costs: [u64; 3]| {
        let (map, p) = obstacle_map(b);
        first_fit(|x| map.via_choice(&p, &costs, Pt::new(x, 0), 0, 1).is_some())
    };
    let b = micro_board(json!({"tracks": [track("B", "F.Cu", 300_001)]}));
    let copper = 150_001 + CLEARANCE + MARGIN;
    // The microvia fits closer. Where it fits, there is a via.
    assert_eq!(distance(&b, [1, 1, 1]), copper + 150_001);
    let (w, p) = obstacle_map(&b);
    let kind = |x: i64, costs: [u64; 3]| {
        w.via_choice(&p, &costs, Pt::new(x, 0), 0, 1)
            .map(|(spec, _, cost)| (spec.diameter, spec.drill, cost))
    };
    // Close to the obstacle only the microvia is left, even if it costs more.
    assert_eq!(
        kind(copper + 150_001, [1, 1, 7]),
        Some((300_001, 100_001, 7))
    );
    // With room for both the cheaper one wins, the through via on a tie.
    assert_eq!(kind(MM, [5, 5, 7]), Some((VIA, DRILL, 5)));
    assert_eq!(kind(MM, [7, 7, 5]), Some((300_001, 100_001, 5)));
    assert_eq!(kind(MM, [5, 5, 5]), Some((VIA, DRILL, 5)));
    // Against a hole of the own net the drill of the microvia counts.
    let via = json!({"id": "v1", "net": "A", "position": [0, 0], "diameter": 800_001,
                     "drill": 400_001, "layers": ["F.Cu", "B.Cu"]});
    let b = micro_board(json!({"vias": [via]}));
    assert_eq!(
        distance(&b, [9, 9, 1]),
        200_001 + HOLE_TO_HOLE + MARGIN + 50_001
    );
}

/// RK-020: vias over a part of the layers exist only from three layers on,
/// a microvia only with usable sizes.
///
/// @relation(RK-020, scope=function)
#[test]
fn via_types_need_layers_and_sizes() {
    let kinds = |layers: usize, micro: (i64, i64)| {
        let names = ["F.Cu", "In1.Cu", "B.Cu"];
        let pick: Vec<Value> = [0, 1, 2]
            .iter()
            .filter(|&&i| i != 1 || layers == 3)
            .map(|&i| json!({"name": names[i]}))
            .collect();
        let mut b = board(json!({"layers": pick}));
        b.rules.allow_blind_buried_vias = true;
        b.rules.allow_microvias = true;
        b.classes[0].microvia_diameter = Some(micro.0);
        b.classes[0].microvia_drill = Some(micro.1);
        let (_, p) = obstacle_map(&b);
        p.via_types
            .map(|spec| spec.map(|spec| (spec.diameter, spec.drill)))
    };
    let through = Some((VIA, DRILL));
    let micro = Some((300_000, 100_000));
    assert_eq!(kinds(3, (300_000, 100_000)), [through, through, micro]);
    assert_eq!(kinds(2, (300_000, 100_000)), [through, None, micro]);
    // Without a drill, or the drill as large as the via: no microvia.
    assert_eq!(kinds(3, (300_000, 0)), [through, through, None]);
    assert_eq!(kinds(3, (300_000, 300_000)), [through, through, None]);
    assert_eq!(
        kinds(3, (300_000, 299_999)),
        [through, through, Some((300_000, 299_999))]
    );
}
