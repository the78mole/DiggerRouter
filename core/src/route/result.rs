//! The result of a run: what the core has laid, what stays open and why the
//! run ended.
//!
//! @relation(RK-072, RK-073, scope=file)

use digger_board::geom::Pt;
use serde::{Deserialize, Serialize};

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
pub enum EndReason {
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
    pub end: EndReason,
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
    pub existing_violations: Vec<digger_board::violations::Violation>,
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
