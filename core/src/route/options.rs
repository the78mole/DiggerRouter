//! Settings of a run: what the plugin specifies to the core.
//!
//! @relation(RTE-030, scope=file)

use super::obstacle_map::PRIORITY_RIP_COST;
use super::VIA_COST;
use serde::Deserialize;
use std::collections::BTreeMap;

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
    pub level: InterventionLevel,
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
pub enum InterventionLevel {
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
            level: InterventionLevel::None,
            shove_depth: 3,
            fixed_classes: Vec::new(),
            shove_locked: false,
            fallback_runs: DEFAULT_FALLBACK_RUNS,
        }
    }
}
