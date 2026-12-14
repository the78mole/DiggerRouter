//! Tests für die Hindernisse des Kerns: Was aus der Platine wird und welchen
//! Abstand eine neue Leiterbahn und ein neues Via davon halten.
//!
//! Die Tests fragen nur, ob an einer Stelle ein Via oder eine Leiterbahn
//! passt. Den nötigen Abstand rechnen sie selbst aus den Regeln der Platine.
//! Alle Breiten und Durchmesser sind ungerade, damit auch das Runden der
//! halben Maße geprüft ist.
//!
//! @relation(RK-016, RK-023, scope=file)

use super::cost::Params;
use super::setup::{build_world, net_params, Layers};
use super::world::World;
use super::MARGIN;
use crate::geom::Pt;
use crate::model::Board;
use serde_json::{json, Value};

const MM: i64 = 1_000_000;
/// Abstand der Netzklasse.
const CLEARANCE: i64 = 200_000;
/// Breite der Leiterbahnen von A und ihre aufgerundete Hälfte.
const WIDTH: i64 = 250_001;
const HALF: i64 = 125_001;
/// Via von A: Durchmesser und Bohrung mit ihren aufgerundeten Hälften.
const VIA: i64 = 600_001;
const VIA_HALF: i64 = 300_001;
const DRILL: i64 = 300_001;
const DRILL_HALF: i64 = 150_001;
const EDGE: i64 = 310_000;
const HOLE_TO_HOLE: i64 = 240_000;
const HOLE_CLEARANCE: i64 = 260_000;

/// Platine mit zwei Lagen und den Netzen A (wird geroutet) und B.
fn board(extra: Value) -> Board {
    let mut board = json!({
        "layers": [{"name": "F.Cu"}, {"name": "B.Cu"}],
        "rules": {"min_clearance": 0, "min_copper_edge_clearance": EDGE,
                  "min_hole_to_hole": HOLE_TO_HOLE, "min_hole_clearance": HOLE_CLEARANCE},
        "classes": [{"name": "Default", "clearance": CLEARANCE, "track_width": WIDTH,
                     "via_diameter": VIA, "via_drill": DRILL}],
        "nets": [{"name": "A", "class": "Default"}, {"name": "B", "class": "Default"}],
    });
    for (key, value) in extra.as_object().expect("ein Objekt") {
        board[key] = value.clone();
    }
    serde_json::from_value(board).expect("eine gültige Platine")
}

/// Die Hindernisse der Platine und die Vorgaben des Netzes A.
fn world(board: &Board) -> (World, Params) {
    let nets = net_params(board);
    let world = build_world(board, &nets, &Layers::of(board)).expect("Hindernisse der Platine");
    let params = nets.params[nets.ids["A"] as usize];
    (world, params)
}

/// Passt ein Via von A von der ersten auf die zweite Lage an diese Stelle?
fn via_fits(world: &World, p: &Params, at: Pt) -> bool {
    world.via_choice(p, &[1, 1, 1], at, 0, 1).is_some()
}

/// Passt eine senkrechte Leiterbahn von A bei `x` auf die Lage?
fn track_fits(world: &World, p: &Params, layer: usize, x: i64) -> bool {
    let (a, b) = (Pt::new(x, -MM / 2), Pt::new(x, MM / 2));
    // Beide Prüfungen des Kerns müssen dasselbe sagen.
    let blocked = world.track_blocked(p, layer, a, b);
    assert_eq!(blocked, world.segment_blocked(p, layer, a, b), "x = {x}");
    !blocked
}

/// Der kleinste Abstand von `x = 0` nach rechts, ab dem `fits` gilt. Einen
/// Nanometer näher ist kein Platz mehr.
fn first_fit(fits: impl Fn(i64) -> bool) -> i64 {
    assert!(!fits(0), "bei 0 ist schon Platz");
    let (mut blocked, mut free) = (0, 5 * MM);
    assert!(fits(free), "auch weit weg ist kein Platz");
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

/// Abstand der Mitte eines Vias von A zum Hindernis bei `x = 0`.
fn via_distance(board: &Board) -> i64 {
    let (world, p) = world(board);
    first_fit(|x| via_fits(&world, &p, Pt::new(x, 0)))
}

/// Abstand der Mittellinie einer Leiterbahn von A zum Hindernis bei `x = 0`.
fn track_distance(board: &Board, layer: usize) -> i64 {
    let (world, p) = world(board);
    first_fit(|x| track_fits(&world, &p, layer, x))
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
    // Auf der anderen Lage stört sie keine Leiterbahn.
    let (world, p) = world(&b);
    assert!(track_fits(&world, &p, 1, 0));
}

#[test]
fn track_on_the_second_layer_blocks_only_there_and_every_via() {
    let b = board(json!({"tracks": [track("B", "B.Cu", 300_001)]}));
    let (world, p) = world(&b);
    assert!(track_fits(&world, &p, 0, 0));
    assert_eq!(track_distance(&b, 1), 150_001 + CLEARANCE + MARGIN + HALF);
    assert_eq!(via_distance(&b), 150_001 + CLEARANCE + MARGIN + VIA_HALF);
}

#[test]
fn copper_of_the_own_net_is_no_obstacle() {
    let b = board(json!({"tracks": [track("A", "F.Cu", 300_001)]}));
    let (world, p) = world(&b);
    assert!(track_fits(&world, &p, 0, 0));
    assert!(via_fits(&world, &p, Pt::new(0, 0)));
}

/// Der größere Abstand zweier Netzklassen gilt.
#[test]
fn wider_clearance_of_the_other_class_counts() {
    let mut b = board(json!({"tracks": [track("B", "F.Cu", 300_001)]}));
    b.classes.push(
        serde_json::from_value(json!({"name": "Weit", "clearance": 450_000})).expect("Klasse"),
    );
    b.nets[1].class = Some("Weit".into());
    assert_eq!(track_distance(&b, 0), 150_001 + 450_000 + MARGIN + HALF);
    // Der Mindestabstand der Platine geht noch darüber.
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
    let (world, p) = world(&b);
    let free: Vec<bool> = (0..4).map(|l| track_fits(&world, &p, l, 0)).collect();
    assert_eq!(free, [true, false, false, true]);
    // Ein durchgehendes Via trifft es auf den inneren Lagen.
    assert!(!via_fits(&world, &p, Pt::new(0, 0)));
}

/// RK-023: Zur Bohrung im eigenen Netz hält die neue Bohrung den Abstand
/// Bohrung zu Bohrung, das Kupfer darf sich berühren.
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
    let (world, p) = world(&b);
    assert!(track_fits(&world, &p, 0, 0));
    // Ebenso bei der Bohrung eines Pads. Sie ist länglich: Das größere Maß
    // zählt in jeder Richtung.
    let pad = json!({"id": "p1", "net": "A", "position": [0, 0], "drill": [600_000, 900_000],
                     "shapes": [{"layer": "F.Cu", "polygons": [square(700_000)]},
                                {"layer": "B.Cu", "polygons": [square(700_000)]}]});
    let b = board(json!({"pads": [pad]}));
    assert_eq!(
        via_distance(&b),
        450_000 + HOLE_TO_HOLE + MARGIN + DRILL_HALF
    );
}

/// Eine Bohrung ohne Netz und fast ohne Kupfer.
fn bare_hole() -> Value {
    json!({"pads": [{"id": "p1", "net": "", "position": [0, 0], "drill": [1_000_000, 1_000_000],
                     "shapes": [{"layer": "F.Cu", "polygons": [square(100_000)]}]}]})
}

/// @relation(RK-023, scope=function)
#[test]
fn foreign_hole_keeps_copper_and_drill_away() {
    let b = board(bare_hole());
    // Kupfer zu Bohrung, auf jeder Lage.
    for layer in 0..2 {
        assert_eq!(
            track_distance(&b, layer),
            500_000 + HOLE_CLEARANCE + MARGIN + HALF
        );
    }
    // Beim Via entscheidet hier der Rand des Kupfers ...
    assert_eq!(
        via_distance(&b),
        500_000 + HOLE_CLEARANCE + MARGIN + VIA_HALF
    );
    // ... und mit großem Abstand Bohrung zu Bohrung die Bohrung.
    let mut b = b;
    b.rules.min_hole_to_hole = 700_000;
    assert_eq!(via_distance(&b), 500_000 + 700_000 + MARGIN + DRILL_HALF);
}

/// @relation(RK-016, scope=function)
#[test]
fn via_stays_out_of_a_small_pad_of_the_own_net() {
    let b = board(json!({"pads": [smd("A", 500_000)]}));
    // Das Via berührt das Pad höchstens von außen.
    assert_eq!(via_distance(&b), 500_000 + VIA_HALF);
    let (mut world, p) = world(&b);
    assert!(track_fits(&world, &p, 0, 0));
    // Mit der Einstellung "Via im Pad" darf es hinein.
    world.via_in_pad = true;
    assert!(via_fits(&world, &p, Pt::new(0, 0)));
}

/// RK-016: Ein Pad ab dem Dreifachen des Via-Durchmessers gilt als
/// thermisches Pad, dort sitzt ein Via des eigenen Netzes immer.
///
/// @relation(RK-016, scope=function)
#[test]
fn via_fits_into_a_large_pad_of_the_own_net() {
    let large = (3 * VIA + 1) / 2;
    let (w, p) = world(&board(json!({"pads": [smd("A", large)]})));
    assert!(via_fits(&w, &p, Pt::new(0, 0)));
    let (w, p) = world(&board(json!({"pads": [smd("A", large - 1)]})));
    assert!(!via_fits(&w, &p, Pt::new(0, 0)));
    // Lang, aber schmal ist nicht groß.
    let narrow = json!({"id": "p1", "net": "A", "position": [0, 0],
        "shapes": [{"layer": "F.Cu", "polygons": [{"outline": [
            [-3 * MM, -400_000], [3 * MM, -400_000], [3 * MM, 400_000], [-3 * MM, 400_000]]}]}]});
    let (w, p) = world(&board(json!({"pads": [narrow]})));
    assert!(!via_fits(&w, &p, Pt::new(0, 0)));
}

/// RK-074: Der eigene Abstand eines Pads gilt, wenn er größer ist.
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
    // Auf der Lage ohne Kupfer des Pads ist Platz.
    let (world, p) = world(&b);
    assert!(track_fits(&world, &p, 1, 0));
}

/// Linien und Flächen auf Kupfer, zum Beispiel Text.
#[test]
fn graphic_on_copper_is_an_obstacle_on_its_layer() {
    let line = json!({"id": "g1", "layer": "B.Cu",
                      "strokes": [{"points": [[0, -3 * MM], [0, 3 * MM]], "width": 150_001}]});
    let b = board(json!({"graphics": [line]}));
    let (w, p) = world(&b);
    assert!(track_fits(&w, &p, 0, 0));
    assert_eq!(track_distance(&b, 1), 75_001 + CLEARANCE + MARGIN + HALF);
    assert_eq!(via_distance(&b), 75_001 + CLEARANCE + MARGIN + VIA_HALF);
    let area = json!({"id": "g1", "layer": "F.Cu", "polygons": [square(400_000)]});
    let b = board(json!({"graphics": [area]}));
    assert_eq!(via_distance(&b), 400_000 + CLEARANCE + MARGIN + VIA_HALF);
}

/// Ein einzelner Punkt ist ein Kreis. Er liegt knapp vor einer Grenze des
/// Rasters, in dem der Kern die Hindernisse sucht: Auch von der Zelle
/// daneben aus muss er gefunden werden.
#[test]
fn single_point_is_found_from_the_neighbouring_cell() {
    let dot = json!({"id": "g1", "layer": "F.Cu",
                     "strokes": [{"points": [[900_000, 500_000]], "width": 100_001}]});
    let b = board(json!({"graphics": [dot]}));
    let (w, p) = world(&b);
    let reach = 50_001 + CLEARANCE + MARGIN + VIA_HALF;
    assert!(
        900_000 + reach > MM,
        "die Stelle liegt in der nächsten Zelle"
    );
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
        let (w, p) = world(b);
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
    // Ohne Verbot für Kupfer und auf Lagen ohne Kupfer gilt sie nicht.
    assert_eq!(
        fits(&keepout(json!(["F.Cu", "B.Cu"]), false, false)),
        (true, true, true)
    );
    assert_eq!(
        fits(&keepout(json!(["F.SilkS"]), true, true)),
        (true, true, true)
    );
    // Außerhalb ist Platz, auch dicht am Rand: Die Fläche sperrt die Mitte
    // der Leiterbahn und des Vias nur bis zu deren halber Breite.
    let b = keepout(json!(["F.Cu"]), true, true);
    let (w, p) = world(&b);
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

/// Die Vorgaben eines Netzes: Was seine Klasse nicht nennt, kommt aus der
/// Klasse `Default`. Eine Breite von 0 gilt als nicht genannt.
///
/// @relation(RK-040, scope=function)
#[test]
fn missing_values_of_a_class_come_from_default() {
    let mut b = board(json!({}));
    b.classes.push(
        serde_json::from_value(json!({
            "name": "Leer", "track_width": 0, "layer_widths": {"B.Cu": 0}
        }))
        .expect("Klasse"),
    );
    b.nets[0].class = Some("Leer".into());
    let (_, p) = world(&b);
    assert_eq!(
        (p.clearance, p.via_diameter, p.via_drill),
        (CLEARANCE, VIA, DRILL)
    );
    assert_eq!((p.width(0), p.width(1)), (WIDTH, WIDTH));
    // Eine Breite je Lage geht vor der Breite der Klasse (RK-040).
    b.classes[1].layer_widths.insert("B.Cu".into(), 400_000);
    let (_, p) = world(&b);
    assert_eq!((p.width(0), p.width(1)), (WIDTH, 400_000));
    // Die Mindestmaße der Platine gehen über die Klasse.
    b.rules.min_track_width = 450_000;
    b.rules.min_via_diameter = 700_000;
    let (_, p) = world(&b);
    assert_eq!(
        (p.width(0), p.width(1), p.via_diameter),
        (450_000, 450_000, 700_000)
    );
}

/// RK-022: Ist das Microvia das günstigste, zählen an der Stelle seine
/// Maße, nicht die des durchgehenden Vias.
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
        let (world, p) = world(b);
        first_fit(|x| world.via_choice(&p, &costs, Pt::new(x, 0), 0, 1).is_some())
    };
    let b = micro_board(json!({"tracks": [track("B", "F.Cu", 300_001)]}));
    let copper = 150_001 + CLEARANCE + MARGIN;
    // Das Microvia passt näher heran. Wo es passt, gibt es ein Via.
    assert_eq!(distance(&b, [1, 1, 1]), copper + 150_001);
    let (w, p) = world(&b);
    let kind = |x: i64, costs: [u64; 3]| {
        w.via_choice(&p, &costs, Pt::new(x, 0), 0, 1)
            .map(|(spec, _, cost)| (spec.diameter, spec.drill, cost))
    };
    // Dicht am Hindernis bleibt nur das Microvia, auch wenn es mehr kostet.
    assert_eq!(
        kind(copper + 150_001, [1, 1, 7]),
        Some((300_001, 100_001, 7))
    );
    // Mit Platz für beide gewinnt das billigere, bei Gleichstand das durchgehende.
    assert_eq!(kind(MM, [5, 5, 7]), Some((VIA, DRILL, 5)));
    assert_eq!(kind(MM, [7, 7, 5]), Some((300_001, 100_001, 5)));
    assert_eq!(kind(MM, [5, 5, 5]), Some((VIA, DRILL, 5)));
    // Zur Bohrung im eigenen Netz zählt die Bohrung des Microvias.
    let via = json!({"id": "v1", "net": "A", "position": [0, 0], "diameter": 800_001,
                     "drill": 400_001, "layers": ["F.Cu", "B.Cu"]});
    let b = micro_board(json!({"vias": [via]}));
    assert_eq!(
        distance(&b, [9, 9, 1]),
        200_001 + HOLE_TO_HOLE + MARGIN + 50_001
    );
}

/// RK-020: Vias über einen Teil der Lagen gibt es erst ab drei Lagen, ein
/// Microvia nur mit brauchbaren Maßen.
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
        let (_, p) = world(&b);
        p.via_types
            .map(|spec| spec.map(|spec| (spec.diameter, spec.drill)))
    };
    let through = Some((VIA, DRILL));
    let micro = Some((300_000, 100_000));
    assert_eq!(kinds(3, (300_000, 100_000)), [through, through, micro]);
    assert_eq!(kinds(2, (300_000, 100_000)), [through, None, micro]);
    // Ohne Bohrung, oder die Bohrung so groß wie das Via: kein Microvia.
    assert_eq!(kinds(3, (300_000, 0)), [through, through, None]);
    assert_eq!(kinds(3, (300_000, 300_000)), [through, through, None]);
    assert_eq!(
        kinds(3, (300_000, 299_999)),
        [through, through, Some((300_000, 299_999))]
    );
}
