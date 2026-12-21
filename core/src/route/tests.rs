//! Tests for parts of the core that cannot be reached from outside.
//!
//! @relation(ARCH-012, RK-058, scope=file)

use super::control::Control;
use super::cost::{CostTerm, LayerUsage, PreferredDirection, SearchCosts, MAX_RATE};
use super::obstacle_map::{rip_cost, RIP_COST};
use super::options::{Direction, Options, Usage};
use super::result::{NewTrack, NewVia, RouteResult, ViaKind};
use super::run::{route_once, Fallback, FALLBACKS};
use super::stages::{default_stages, AttemptPlan, Phase, Stage, StageContext};
use super::sweep::{split_at_short_branches, sweep_net};
use digger_board::connectivity;
use digger_board::error::ModelError;
use digger_board::geom::Pt;
use digger_board::model::Board;
use std::collections::BTreeSet;
use std::sync::atomic::AtomicBool;

use serde_json::json;

const MM: i64 = 1_000_000;

fn pad(id: &str, x: i64, y: i64, layer: &str) -> serde_json::Value {
    let h = MM / 2;
    json!({
        "id": id, "net": "A", "component": id, "number": "1", "position": [x, y],
        "shapes": [{"layer": layer, "polygons": [{"outline": [
            [x - h, y - h], [x + h, y - h], [x + h, y + h], [x - h, y + h]
        ]}]}]
    })
}

fn board(pads: Vec<serde_json::Value>, tracks: serde_json::Value) -> Board {
    serde_json::from_value(json!({
        "layers": [{"name": "F.Cu"}, {"name": "B.Cu"}],
        "classes": [{"name": "Default", "clearance": 200_000, "track_width": 250_000,
                     "via_diameter": 600_000, "via_drill": 300_000}],
        "nets": [{"name": "A", "class": "Default"}],
        "pads": pads,
        "tracks": tracks,
    }))
    .expect("a valid board")
}

fn track(layer: &str, a: (i64, i64), b: (i64, i64)) -> NewTrack {
    NewTrack {
        net: "A".into(),
        layer: layer.into(),
        start: Pt::new(a.0 * MM, a.1 * MM),
        end: Pt::new(b.0 * MM, b.1 * MM),
        width: 250_000,
    }
}

fn via(x: i64, y: i64) -> NewVia {
    NewVia {
        kind: ViaKind::Through,
        net: "A".into(),
        position: Pt::new(x * MM, y * MM),
        diameter: 600_000,
        drill: 300_000,
        layers: ("F.Cu".into(), "B.Cu".into()),
    }
}

/// Tidies up the net A and returns what remains of tracks and vias.
fn swept(
    board: &Board,
    tracks: Vec<NewTrack>,
    vias: Vec<NewVia>,
) -> (Vec<(String, Pt, Pt)>, Vec<Pt>) {
    let copper = connectivity::collect(board)
        .expect("copper of the board")
        .remove("A")
        .unwrap_or_default();
    let mut result = RouteResult {
        tracks,
        vias,
        ..RouteResult::default()
    };
    let before = (result.tracks.len(), result.vias.len());
    let gone = sweep_net(board, &copper, "A", &mut result);
    assert_eq!(before.0 - gone.tracks, result.tracks.len());
    assert_eq!(before.1 - gone.vias, result.vias.len());
    // Every removed via names its place so that the zones forget it.
    assert_eq!(gone.cleared_vias.len(), gone.vias);
    (
        result
            .tracks
            .iter()
            .map(|t| (t.layer.clone(), t.start, t.end))
            .collect(),
        result.vias.iter().map(|v| v.position).collect(),
    )
}

fn two_pads() -> Board {
    board(
        vec![pad("R1", 0, 0, "F.Cu"), pad("R2", 10 * MM, 0, "F.Cu")],
        json!([]),
    )
}

fn run_stages(board: &Board, stages: &[Box<dyn Stage>]) -> RouteResult {
    let cancel = AtomicBool::new(false);
    let control = Control {
        cancel: &cancel,
        progress: &mut |_| {},
    };
    let plan = AttemptPlan {
        attempt: 1,
        first: BTreeSet::new(),
    };
    let names = ["A".to_string()];
    route_once(board, &names, &Options::default(), plan, control, stages)
        .expect("a run without an error")
}

/// A check that sees and extends the result after the path search.
struct CountCheck;

impl Stage for CountCheck {
    fn phase(&self) -> Phase {
        Phase::Check
    }

    fn run(&self, run: &mut StageContext) -> Result<(), ModelError> {
        let tracks = run.router.result.tracks.len();
        run.router.result.crossed_zones = vec![format!("{tracks} tracks checked")];
        Ok(())
    }
}

/// A preparation that exempts every net from routing.
struct ExcludeAll;

impl Stage for ExcludeAll {
    fn phase(&self) -> Phase {
        Phase::Prepare
    }

    fn run(&self, run: &mut StageContext) -> Result<(), ModelError> {
        for job in &mut run.jobs {
            job.excluded = true;
            job.parts.truncate(1);
        }
        Ok(())
    }
}

/// ARCH-012: the sequence consists of stages in the sections preparation,
/// path search, post-processing and check.
///
/// @relation(ARCH-012, scope=function)
#[test]
fn run_is_made_of_stages_in_four_phases() {
    let phases: Vec<Phase> = default_stages().iter().map(|s| s.phase()).collect();
    let mut sorted = phases.clone();
    sorted.sort();
    assert_eq!(phases, sorted);
    for phase in [Phase::Prepare, Phase::Search, Phase::Post, Phase::Check] {
        assert!(phases.contains(&phase), "{phase:?}");
    }
}

/// ARCH-012, ARCH-009: a new stage goes into the list, the others stay as
/// they are. Where it stands in the list does not matter: it runs in its
/// section.
///
/// @relation(ARCH-012, ARCH-009, scope=function)
#[test]
fn new_stage_is_added_without_touching_the_others() {
    let board = two_pads();
    let plain = run_stages(&board, &default_stages());
    assert!(plain.nets[0].complete);
    assert!(!plain.tracks.is_empty());

    // A further check after those of the core: it sees the result.
    let mut stages = default_stages();
    stages.push(Box::new(CountCheck));
    let checked = run_stages(&board, &stages);
    assert_eq!(checked.tracks.len(), plain.tracks.len());
    assert_eq!(
        checked.crossed_zones,
        vec![format!("{} tracks checked", plain.tracks.len())]
    );

    // A preparation, at the back of the list: it still runs before the path
    // search.
    let mut stages = default_stages();
    stages.push(Box::new(ExcludeAll));
    let excluded = run_stages(&board, &stages);
    assert!(excluded.tracks.is_empty());
}

/// A cost term that makes one layer more expensive and vias cheaper.
struct DearTop;

impl CostTerm for DearTop {
    fn track(&self, layer: usize, _dir: (i64, i64)) -> u64 {
        if layer == 0 {
            300
        } else {
            100
        }
    }

    fn via(&self, _kind: usize) -> u64 {
        50
    }
}

/// ARCH-012: the costs of the path search can be extended by terms.
///
/// @relation(ARCH-012, scope=function)
#[test]
fn search_cost_takes_further_terms() {
    let usage = [Usage::Normal, Usage::Normal];
    let direction = [Direction::Horizontal, Direction::None];
    let costs = [1_000, 2_000, 3_000];
    let plain = SearchCosts::new(2, &usage, &direction, costs, false);
    let terms: [&dyn CostTerm; 3] = [
        &LayerUsage {
            usage: &usage,
            relaxed: false,
        },
        &PreferredDirection {
            direction: &direction,
        },
        &DearTop,
    ];
    let dear = SearchCosts::from_terms(2, costs, &terms);
    for k in 0..8 {
        assert_eq!(dear.rate[0][k], plain.rate[0][k] * 3);
        assert_eq!(dear.rate[1][k], plain.rate[1][k]);
    }
    assert_eq!(dear.via_costs, [500, 1_000, 1_500]);
    assert_eq!(dear.via_cost, 500);
    // Small factors do not block and cost at least the length, large ones do
    // not overflow.
    struct Factor(u64);
    impl CostTerm for Factor {
        fn track(&self, layer: usize, dir: (i64, i64)) -> u64 {
            if layer == 1 && dir == (1, 0) {
                0
            } else {
                self.0
            }
        }
    }
    let tiny: [&dyn CostTerm; 3] = [&Factor(1), &Factor(1), &Factor(1)];
    let tiny = SearchCosts::from_terms(2, costs, &tiny);
    assert_eq!(tiny.rate[0][0], 10_000);
    assert_eq!(tiny.rate[0][1], 14_142);
    let huge: [&dyn CostTerm; 2] = [&Factor(u64::MAX), &Factor(u64::MAX)];
    let huge = SearchCosts::from_terms(2, costs, &huge);
    assert_eq!(huge.rate[0], [MAX_RATE; 8]);
    // A blocked direction does not block the whole layer.
    assert_eq!(tiny.rate[1][0], 0);
    assert_eq!(tiny.open(), 0b11);
    // The terms of the core: across the preferred direction costs double.
    assert_eq!(plain.rate[0][0], 10_000);
    assert_eq!(plain.rate[0][2], 20_000);
    assert_eq!(plain.rate[0][1], 21_213);
    assert_eq!(plain.rate[1][1], 14_142);
}

/// RK-058: a piece that connects nowhere at one end is dropped. The
/// connection it branches off from stays. RK-052: ripping up costs more from
/// pass to pass.
///
/// @relation(RK-058, RK-052, scope=function)
#[test]
fn dissolving_costs_more_with_every_pass() {
    assert_eq!(rip_cost(1), RIP_COST);
    for pass in 1..10 {
        assert!(rip_cost(pass + 1) > rip_cost(pass));
    }
}

#[test]
fn dangling_track_is_removed() {
    let (tracks, _) = swept(
        &two_pads(),
        vec![
            track("F.Cu", (0, 0), (10, 0)),
            track("F.Cu", (5, 0), (5, 3)),
            track("F.Cu", (5, 3), (7, 3)),
        ],
        vec![],
    );
    assert_eq!(tracks.len(), 1, "{tracks:?}");
    assert_eq!(tracks[0].2, Pt::new(10 * MM, 0));
}

/// UR-016: a remainder that is shorter than half the width of the track in
/// front of it does not hold it: the whole branch without a connection is
/// dropped.
///
/// @relation(UR-016, RK-058, scope=function)
#[test]
fn branch_ending_in_a_tiny_rest_is_removed() {
    let mut rest = track("F.Cu", (5, 3), (5, 3));
    rest.end = Pt::new(5 * MM + 18_000, 3 * MM + 18_000);
    let (tracks, _) = swept(
        &two_pads(),
        vec![
            track("F.Cu", (0, 0), (10, 0)),
            track("F.Cu", (5, 0), (5, 3)),
            rest,
        ],
        vec![],
    );
    assert_eq!(tracks.len(), 1, "{tracks:?}");
    assert_eq!(tracks[0].2, Pt::new(10 * MM, 0));
}

/// An equally short piece between two tracks stays: something connects at
/// both ends.
#[test]
fn tiny_piece_between_two_tracks_stays() {
    let mut jog = track("F.Cu", (5, 0), (5, 0));
    jog.end = Pt::new(5 * MM + 18_000, 18_000);
    let mut second = track("F.Cu", (5, 0), (10, 0));
    second.start = jog.end;
    second.end = Pt::new(10 * MM, 0);
    let (tracks, _) = swept(
        &two_pads(),
        vec![track("F.Cu", (0, 0), (5, 0)), jog, second],
        vec![],
    );
    assert_eq!(tracks.len(), 3, "{tracks:?}");
}

/// UR-016: if a short piece ends in the middle of a track that also touches
/// its other end, the track is split there. Otherwise the check of KiCad
/// reports the end as open.
///
/// @relation(RK-058, UR-016, scope=function)
#[test]
fn track_is_split_where_a_short_branch_ends_on_it() {
    let mut feeder = track("F.Cu", (6, 1), (5, 0));
    feeder.end = Pt::new(5 * MM + 280_000, 0);
    let mut piece = track("F.Cu", (5, 0), (5, 0));
    piece.start = feeder.end;
    let mut result = RouteResult {
        tracks: vec![track("F.Cu", (0, 5), (10, -5)), feeder, piece],
        ..RouteResult::default()
    };
    let split = split_at_short_branches(&mut result);
    assert_eq!(split, vec![("A".to_string(), 1)]);
    assert_eq!(result.tracks.len(), 4, "{:?}", result.tracks);
    let at = Pt::new(5 * MM, 0);
    assert_eq!(result.tracks[0].end, at);
    assert_eq!(
        (result.tracks[3].start, result.tracks[3].end),
        (at, Pt::new(10 * MM, -5 * MM))
    );
    // A second pass finds nothing more.
    assert!(split_at_short_branches(&mut result).is_empty());
}

/// A long branch touches the track with only one end: it stays whole.
#[test]
fn track_with_a_long_branch_stays_whole() {
    let mut result = RouteResult {
        tracks: vec![
            track("F.Cu", (0, 0), (10, 0)),
            track("F.Cu", (5, 0), (5, 5)),
        ],
        ..RouteResult::default()
    };
    assert!(split_at_short_branches(&mut result).is_empty());
    assert_eq!(result.tracks.len(), 2);
}

/// RK-058: if a track sticks out beyond its last connection, it stays up to
/// there.
///
/// @relation(RK-058, scope=function)
#[test]
fn overhanging_track_is_shortened() {
    let board = board(
        vec![pad("R1", 0, 0, "F.Cu"), pad("R2", 5 * MM, 5 * MM, "F.Cu")],
        json!([]),
    );
    let (tracks, _) = swept(
        &board,
        vec![track("F.Cu", (0, 0), (8, 0)), track("F.Cu", (5, 0), (5, 5))],
        vec![],
    );
    assert_eq!(tracks.len(), 2, "{tracks:?}");
    assert_eq!(
        (tracks[0].1, tracks[0].2),
        (Pt::new(0, 0), Pt::new(5 * MM, 0))
    );
}

/// RK-058: copper of the user stays, even if it ends loose, and what connects
/// to it counts as connected.
///
/// @relation(RK-058, scope=function)
#[test]
fn copper_of_the_user_stays_and_counts() {
    let board = board(
        vec![pad("R1", 0, 0, "F.Cu")],
        json!([{"id": "t1", "net": "A", "layer": "F.Cu",
                "start": [6 * MM, 0], "end": [9 * MM, 0], "width": 250_000}]),
    );
    let (tracks, _) = swept(&board, vec![track("F.Cu", (0, 0), (6, 0))], vec![]);
    assert_eq!(
        tracks,
        vec![("F.Cu".to_string(), Pt::new(0, 0), Pt::new(6 * MM, 0))]
    );
    assert_eq!(board.tracks.len(), 1);
}

/// RK-025: a via at which copper connects on only one layer is dropped,
/// including the piece that leads only to it.
///
/// @relation(RK-025, scope=function)
#[test]
fn via_without_function_is_removed() {
    let (tracks, vias) = swept(
        &two_pads(),
        vec![track("F.Cu", (0, 0), (10, 0))],
        vec![via(5, 0)],
    );
    // The track between the pads stays as it was.
    let front = ("F.Cu".to_string(), Pt::new(0, 0), Pt::new(10 * MM, 0));
    assert_eq!(tracks, vec![front.clone()]);
    assert!(vias.is_empty(), "{vias:?}");
    // The piece on the back side ends loose: the via is dropped with it.
    let (tracks, vias) = swept(
        &two_pads(),
        vec![
            track("F.Cu", (0, 0), (10, 0)),
            track("B.Cu", (5, 0), (5, 4)),
        ],
        vec![via(5, 0)],
    );
    assert_eq!(tracks, vec![front]);
    assert!(vias.is_empty(), "{vias:?}");
}

/// RK-025: a via that connects two layers stays.
///
/// @relation(RK-025, scope=function)
#[test]
fn via_between_two_layers_stays() {
    let board = board(
        vec![pad("R1", 0, 0, "F.Cu"), pad("R2", 10 * MM, 0, "B.Cu")],
        json!([]),
    );
    let (tracks, vias) = swept(
        &board,
        vec![
            track("F.Cu", (0, 0), (5, 0)),
            track("B.Cu", (5, 0), (10, 0)),
        ],
        vec![via(5, 0)],
    );
    assert_eq!(
        tracks,
        vec![
            ("F.Cu".to_string(), Pt::new(0, 0), Pt::new(5 * MM, 0)),
            ("B.Cu".to_string(), Pt::new(5 * MM, 0), Pt::new(10 * MM, 0)),
        ]
    );
    assert_eq!(vias, vec![Pt::new(5 * MM, 0)]);
}

fn options(value: serde_json::Value) -> Options {
    serde_json::from_value(value).expect("valid options")
}

/// RK-059: the first fallback run only changes the order. It is worth it
/// only if there is something to reorder.
///
/// @relation(RK-059, scope=function)
#[test]
fn failed_first_only_reorders() {
    assert_eq!(FALLBACKS, [Fallback::FailedFirst, Fallback::Relaxed]);
    let given = json!({
        "layers": [{"name": "F.Cu", "direction": "horizontal"}],
        "vias": {"cost": 3_000_000, "blind_cost": 5_000_000}
    });
    let mut run = options(given.clone());
    assert!(Fallback::FailedFirst.apply(&mut run, true));
    assert!(!Fallback::FailedFirst.apply(&mut run, false));
    let same = options(given);
    assert_eq!(run.layers[0].direction, same.layers[0].direction);
    assert_eq!(
        (run.vias.cost, run.vias.blind_cost, run.vias.micro_cost),
        (3_000_000, Some(5_000_000), None)
    );
}

/// RK-059: the second fallback run drops the preferred directions and halves
/// the cost of every via type.
///
/// @relation(RK-059, scope=function)
#[test]
fn relaxed_drops_directions_and_halves_via_costs() {
    let mut run = options(json!({
        "layers": [{"name": "F.Cu", "direction": "horizontal"},
                   {"name": "B.Cu", "direction": "vertical", "usage": "avoid"}],
        "vias": {"cost": 3_000_001, "blind_cost": 5_000_000, "micro_cost": 700_000}
    }));
    assert!(Fallback::Relaxed.apply(&mut run, false));
    assert!(run.layers.iter().all(|l| l.direction == Direction::None));
    // The usage of the layers stays.
    assert_eq!(run.layers[1].usage, Usage::Avoid);
    assert_eq!(run.layers[1].name, "B.Cu");
    assert_eq!(
        (run.vias.cost, run.vias.blind_cost, run.vias.micro_cost),
        (1_500_000, Some(2_500_000), Some(350_000))
    );
    // Types without a cost of their own stay without: they follow the
    // through via.
    let mut run = options(json!({"vias": {"cost": 3_000_000}}));
    assert!(Fallback::Relaxed.apply(&mut run, false));
    assert_eq!(
        (run.vias.cost, run.vias.blind_cost, run.vias.micro_cost),
        (1_500_000, None, None)
    );
}

/// The second fallback run is skipped if it would change nothing.
///
/// @relation(RK-059, scope=function)
#[test]
fn relaxed_is_skipped_when_it_changes_nothing() {
    let changes = |value: serde_json::Value| Fallback::Relaxed.apply(&mut options(value), true);
    // No preferred direction, vias already cost nothing.
    assert!(!changes(json!({"vias": {"cost": 0}})));
    assert!(!changes(
        json!({"vias": {"cost": 0, "blind_cost": 0, "micro_cost": 0}})
    ));
    // Cheaper vias do not help if the core may not place any ...
    assert!(!changes(
        json!({"vias": {"allowed": false, "cost": 3_000_000}})
    ));
    // ... but the preferred direction is dropped even then.
    assert!(changes(json!({
        "layers": [{"name": "F.Cu"}, {"name": "B.Cu", "direction": "vertical"}],
        "vias": {"allowed": false, "cost": 0}
    })));
    assert!(changes(json!({
        "layers": [{"name": "F.Cu", "direction": "horizontal"},
                   {"name": "B.Cu", "direction": "vertical"}],
        "vias": {"allowed": false}
    })));
    assert!(!changes(json!({
        "layers": [{"name": "F.Cu"}, {"name": "B.Cu"}],
        "vias": {"allowed": false}
    })));
    // A single type that gets cheaper is enough.
    assert!(changes(json!({"vias": {"cost": 0, "micro_cost": 2}})));
    assert!(changes(json!({"vias": {"cost": 0, "blind_cost": 2}})));
    assert!(changes(json!({"vias": {"cost": 1}})));
}
