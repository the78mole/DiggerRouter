//! Settings of a run and its result: what the plugin specifies to the core
//! and what it gets back.
//!
//! @relation(RTE-030, RK-072, scope=file)

use super::world::PRIORITY_RIP_COST;
use super::VIA_COST;
use crate::geom::Pt;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

#[derive(Clone, Debug, Serialize)]
pub struct NewTrack {
    pub net: String,
    pub layer: String,
    pub start: Pt,
    pub end: Pt,
    pub width: i64,
}

/// Kind of a via (RK-020): through all layers, between any two layers or as a
/// microvia between two adjacent ones.
///
/// @relation(RK-020, scope=function)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ViaKind {
    #[default]
    Through,
    Blind,
    Micro,
}

#[derive(Clone, Debug, Serialize)]
pub struct NewVia {
    pub net: String,
    pub position: Pt,
    pub diameter: i64,
    pub drill: i64,
    pub kind: ViaKind,
    /// First and last layer that the via connects.
    pub layers: (String, String),
}

/// An endpoint with component and pin (RK-072).
///
/// @relation(RK-072, scope=function)
#[derive(Clone, Debug, Serialize)]
pub struct PadRef {
    pub pad: String,
    pub component: String,
    pub pin: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct OpenConnection {
    pub from: PadRef,
    pub to: PadRef,
}

#[derive(Clone, Debug, Serialize)]
pub struct NetReport {
    pub name: String,
    /// The board knows the net. Otherwise it does not count as complete.
    pub found: bool,
    /// All endpoints of the net are connected.
    pub complete: bool,
    /// At least one search ended at its limit, not with the proof that there
    /// is no path.
    pub search_limit: bool,
    /// Number of new tracks and vias.
    pub tracks: usize,
    pub vias: usize,
    /// Connections that stayed open (RTE-006).
    ///
    /// @relation(RTE-006, scope=function)
    pub open: Vec<OpenConnection>,
    /// The net class is excluded from routing (RK-043): the core has not
    /// touched the net.
    ///
    /// @relation(RK-043, scope=function)
    pub excluded: bool,
}

/// Why the routing ended (RK-070).
///
/// @relation(RK-070, scope=function)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum End {
    /// All connections are made.
    #[default]
    Complete,
    /// The largest number of passes is reached, or every open connection has
    /// been tried as often as the core allows (RK-073).
    ///
    /// @relation(RK-073, scope=function)
    Passes,
    /// Several passes in a row have improved nothing.
    Stagnation,
    /// The time limit has expired.
    TimeLimit,
    /// The user has cancelled (RTE-041).
    ///
    /// @relation(RTE-041, scope=function)
    Cancelled,
}

/// Settings of a run.
#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Largest number of passes.
    pub max_passes: u32,
    /// After this many passes in a row without a new connection the run ends.
    pub stagnation_passes: u32,
    /// Time limit in milliseconds, none without a value.
    pub time_limit_ms: Option<u64>,
    /// Settings per layer (RTE-020 to RTE-023). A layer without an entry is
    /// usable normally and has no preferred direction.
    ///
    /// @relation(RTE-020, RTE-021, RTE-022, RTE-023, scope=function)
    pub layers: Vec<LayerOption>,
    pub vias: ViaOptions,
    /// Angles of the tracks (RK-002), with exceptions per net class and per
    /// net. The net takes precedence over the net class.
    ///
    /// @relation(RK-002, scope=function)
    pub angles: Angles,
    pub class_angles: BTreeMap<String, Angles>,
    pub net_angles: BTreeMap<String, Angles>,
    /// Net classes whose nets the core does not route (RK-043).
    ///
    /// @relation(RK-043, scope=function)
    pub exclude_classes: Vec<String>,
    /// Net classes with priority: the core routes their nets first (RK-042).
    ///
    /// @relation(RK-042, scope=function)
    pub priority_classes: Vec<String>,
    /// What it costs to rip up a piece of copper of a net with priority, as
    /// the length of a track in nanometres (RK-042). As for the other nets
    /// the value grows from pass to pass.
    ///
    /// @relation(RK-042, scope=function)
    pub priority_rip_cost: u64,
    /// Tracks through copper zones of foreign nets (RK-033).
    ///
    /// @relation(RK-033, scope=function)
    pub zones: ZoneOptions,
    /// Net classes whose tracks the core does not pull tight (RK-056).
    ///
    /// @relation(RK-056, scope=function)
    pub loose_classes: Vec<String>,
    /// Net classes whose nets the core connects with tracks also where a
    /// copper zone already connects them (RK-036).
    ///
    /// @relation(RK-036, scope=function)
    pub loop_classes: Vec<String>,
    /// Largest number of passes of the post-optimisation (RK-057), 0 for
    /// none.
    ///
    /// @relation(RK-057, scope=function)
    pub optimize_passes: u32,
    /// Intervention level (RTE-030).
    ///
    /// @relation(RTE-030, scope=function)
    pub level: Level,
    /// How long the chain may get when shoving (RK-054): copper that has to
    /// give way may displace further copper this often.
    ///
    /// @relation(RK-054, scope=function)
    pub shove_depth: u32,
    /// Net classes whose copper the core does not move (RK-055).
    ///
    /// @relation(RK-055, scope=function)
    pub fixed_classes: Vec<String>,
    /// Locked tracks and vias may give way too (RTE-035).
    ///
    /// @relation(RTE-035, scope=function)
    pub shove_locked: bool,
    /// At most this often the core repeats the routing with a fallback
    /// strategy if connections stay open (RK-059). 0 for no repetition.
    ///
    /// @relation(RK-059, scope=function)
    pub fallback_runs: u32,
}

/// What the core may do with existing copper of other nets (RTE-030).
///
/// @relation(RTE-030, scope=function)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// No intervention: what exists stays as it is.
    #[default]
    None,
    /// Shove: foreign copper may give way but stays connected and
    /// rule-compliant (RTE-031).
    ///
    /// @relation(RTE-031, scope=function)
    Shove,
    /// Rip up: foreign copper may additionally be removed completely. The
    /// core reroutes the affected nets afterwards (RTE-032, RTE-034).
    ///
    /// @relation(RTE-032, RTE-034, scope=function)
    Dissolve,
}

/// What a track in the copper zone of a foreign net costs (RK-033). The value
/// at the zone takes precedence over that at the net, that at the net over
/// the default.
///
/// @relation(RK-033, scope=function)
#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct ZoneOptions {
    /// Default for all zones.
    pub cost: ZoneCost,
    /// Per net of the zone.
    pub nets: BTreeMap<String, ZoneCost>,
    /// Per zone, by its ID.
    pub areas: BTreeMap<String, ZoneCost>,
}

impl Default for ZoneOptions {
    fn default() -> ZoneOptions {
        ZoneOptions {
            cost: ZoneCost::Factor(1.0),
            nets: BTreeMap::new(),
            areas: BTreeMap::new(),
        }
    }
}

/// A cost factor or the word `"obstacle"`.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum ZoneCost {
    /// The length in the zone counts this many times. 1 means: as everywhere.
    Factor(f64),
    /// No foreign track and no foreign via in the zone.
    Obstacle(ObstacleWord),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObstacleWord {
    Obstacle,
}

/// Largest cost factor of a zone. Beyond it only the obstacle helps.
pub const MAX_ZONE_FACTOR: f64 = 100.0;

impl ZoneCost {
    /// Surcharge on the length in hundredths, `None` for the obstacle.
    pub(super) fn extra(self) -> Option<u64> {
        match self {
            ZoneCost::Factor(f) if f.is_finite() => {
                Some(((f.clamp(1.0, MAX_ZONE_FACTOR) - 1.0) * 100.0).round() as u64)
            }
            ZoneCost::Factor(_) => Some(0),
            ZoneCost::Obstacle(_) => None,
        }
    }
}

/// At which angles the core lays tracks (RK-002).
///
/// @relation(RK-002, scope=function)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum Angles {
    /// In steps of 45°.
    #[default]
    #[serde(rename = "45")]
    Octilinear,
    /// Only horizontal and vertical.
    #[serde(rename = "90")]
    Right,
    /// At any angle: the core searches in 45° steps and afterwards
    /// straightens the path where nothing is in the way.
    #[serde(rename = "any")]
    Any,
}

/// How the core may use a layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Usage {
    #[default]
    Normal,
    /// Tracks preferably here (RTE-022).
    ///
    /// @relation(RTE-022, scope=function)
    Prefer,
    /// Use only if there is no connection without the layer (RTE-021).
    ///
    /// @relation(RTE-021, scope=function)
    Avoid,
    /// No track on this layer (RTE-020).
    ///
    /// @relation(RTE-020, scope=function)
    Exclude,
}

/// Preferred direction of a layer (RTE-023).
///
/// @relation(RTE-023, scope=function)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    #[default]
    None,
    Horizontal,
    Vertical,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct LayerOption {
    pub name: String,
    #[serde(default)]
    pub usage: Usage,
    #[serde(default)]
    pub direction: Direction,
}

/// Settings for vias.
#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct ViaOptions {
    /// The core may place vias (RK-024).
    ///
    /// @relation(RK-024, scope=function)
    pub allowed: bool,
    /// Cost of a through via as the length of a track in nanometres (RK-022):
    /// a via pays off if it saves more detour.
    ///
    /// @relation(RK-022, scope=function)
    pub cost: u64,
    /// Cost of the other via types (RK-022). Without a value one and a half
    /// times a through via: they are more expensive to manufacture. At equal
    /// cost the order through, blind, microvia applies (RK-020).
    ///
    /// @relation(RK-020, RK-022, scope=function)
    pub blind_cost: Option<u64>,
    pub micro_cost: Option<u64>,
    /// A via may sit in an SMD pad of its own net (RK-016).
    ///
    /// @relation(RK-016, scope=function)
    pub in_pad: bool,
}

impl Default for ViaOptions {
    fn default() -> ViaOptions {
        ViaOptions {
            allowed: true,
            cost: VIA_COST,
            blind_cost: None,
            micro_cost: None,
            in_pad: false,
        }
    }
}

/// Default for `Options::fallback_runs`: every fallback strategy of the core
/// once (RK-059).
///
/// @relation(RK-059, scope=function)
pub(super) const DEFAULT_FALLBACK_RUNS: u32 = 2;

impl Default for Options {
    fn default() -> Options {
        Options {
            max_passes: 4,
            stagnation_passes: 1,
            time_limit_ms: None,
            layers: Vec::new(),
            vias: ViaOptions::default(),
            angles: Angles::default(),
            class_angles: BTreeMap::new(),
            net_angles: BTreeMap::new(),
            exclude_classes: Vec::new(),
            priority_classes: Vec::new(),
            priority_rip_cost: PRIORITY_RIP_COST,
            zones: ZoneOptions::default(),
            loose_classes: Vec::new(),
            loop_classes: Vec::new(),
            optimize_passes: 1,
            level: Level::None,
            shove_depth: 3,
            fixed_classes: Vec::new(),
            shove_locked: false,
            fallback_runs: DEFAULT_FALLBACK_RUNS,
        }
    }
}

/// State of the run, reported before every net (SIG-006).
///
/// @relation(SIG-006, scope=function)
#[derive(Clone, Debug, Serialize)]
pub struct Progress<'a> {
    /// Number of the run, from 1. From the second on the core repeats the
    /// routing (RK-071, RK-059).
    ///
    /// @relation(RK-059, scope=function)
    pub attempt: u32,
    /// Number of the pass, from 1.
    pub pass: u32,
    /// The net that the core routes now.
    pub net: &'a str,
    /// Position of the net in this pass, from 1, and their number.
    pub index: usize,
    pub count: usize,
    /// Number of nets that are already complete, and number of all nets.
    pub complete: usize,
    pub total: usize,
    /// The core no longer routes, it improves the result (RK-057).
    ///
    /// @relation(RK-057, scope=function)
    pub optimizing: bool,
}

/// Connection of the run to the outside: cancellation and messages about the
/// state.
pub struct Control<'a> {
    /// Once set to `true`, the core ends the run with the state reached.
    pub cancel: &'a AtomicBool,
    pub progress: &'a mut dyn FnMut(&Progress),
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct RouteResult {
    pub tracks: Vec<NewTrack>,
    pub vias: Vec<NewVia>,
    pub nets: Vec<NetReport>,
    /// Number of passes begun (RK-050).
    ///
    /// @relation(RK-050, scope=function)
    pub passes: u32,
    /// Number of runs: more than one if the core has repeated the routing
    /// with the level "rip up" or with a fallback strategy (RK-059). The
    /// result is that of the best run.
    ///
    /// @relation(RK-059, scope=function)
    pub attempts: u32,
    pub end: End,
    /// The net the core was working on when the run ended early, if it stayed
    /// incomplete (RTE-042).
    ///
    /// @relation(RTE-042, scope=function)
    pub active: Option<String>,
    /// Nets of foreign copper zones that new tracks or vias run through.
    /// After the next fill the zone gives way there, which can separate its
    /// connections.
    pub crossed_zones: Vec<String>,
    /// Islands of copper zones from which new copper cuts off pads (RK-034).
    ///
    /// @relation(RK-034, scope=function)
    pub cut_zones: Vec<CutZone>,
    /// IDs of the tracks and vias of the board that had to give way when
    /// shoving. Their replacement is among the new ones (RTE-031).
    ///
    /// @relation(RTE-031, scope=function)
    pub removed_tracks: Vec<String>,
    pub removed_vias: Vec<String>,
    /// Nets whose copper the core has moved.
    pub shoved: Vec<String>,
    /// IDs of locked tracks and vias that are in the way of an open
    /// connection and could give way with permission (RTE-035).
    ///
    /// @relation(RTE-035, scope=function)
    pub locked_in_way: Vec<String>,
    /// Nets whose copper the core has ripped up (RTE-032). It reroutes them
    /// itself (RTE-034): the ones not chosen are in `nets` too.
    ///
    /// @relation(RTE-032, RTE-034, scope=function)
    pub dissolved: Vec<String>,
    /// Clearance violations that the board contained already before routing
    /// (RK-074). They are not errors of this run, and new copper keeps the
    /// clearance to these places too.
    ///
    /// @relation(RK-074, scope=function)
    pub existing_violations: Vec<crate::violations::Violation>,
}

/// An island of a copper zone that falls apart after the next fill.
#[derive(Clone, Debug, Serialize)]
pub struct CutZone {
    pub net: String,
    /// Name of the zone, otherwise its identifier.
    pub zone: String,
    pub layer: String,
    /// Pads that lose the connection to the rest of the island.
    pub pads: Vec<PadRef>,
}
