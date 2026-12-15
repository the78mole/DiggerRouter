//! The parts of the state of a run, one per concern: when the run has to
//! stop, what the search may do, and what shoving, ripping up and the copper
//! zones have to remember between the connections.
//!
//! @relation(RTE-001, RK-034, RK-053, RK-054, scope=file)

use crate::route::cost::SearchCosts;
use crate::route::result::EndReason;
use crate::zone_islands::ZoneIsland;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// When the run has to stop: the user cancels or the time limit expires.
pub(in crate::route) struct StopSignal<'a> {
    pub(in crate::route) cancel: &'a AtomicBool,
    pub(in crate::route) deadline: Option<Instant>,
}

impl StopSignal<'_> {
    /// Why the run shall end now, if it shall.
    pub(in crate::route) fn reason(&self) -> Option<EndReason> {
        if self.cancel.load(Ordering::Relaxed) {
            Some(EndReason::Cancelled)
        } else if self.deadline.is_some_and(|d| Instant::now() >= d) {
            Some(EndReason::TimeLimit)
        } else {
            None
        }
    }
}

/// What the path search of a connection works with.
pub(in crate::route) struct SearchSettings {
    /// Costs of the search. The second version also admits the layers that
    /// are to be avoided and comes into play only if the first finds nothing
    /// (RTE-021).
    ///
    /// @relation(RTE-021, scope=function)
    pub(in crate::route) costs: SearchCosts,
    pub(in crate::route) relaxed: Option<SearchCosts>,
    /// The core may place vias (RK-024).
    ///
    /// @relation(RK-024, scope=function)
    pub(in crate::route) vias: bool,
    /// In the post-optimisation: a connection must not cost more than this in
    /// the search, and whether it may place vias.
    pub(in crate::route) ceiling: Option<(u64, bool)>,
}

/// What shoving remembers (RK-054).
///
/// @relation(RK-054, scope=function)
pub(in crate::route) struct ShoveState {
    /// Largest length of the chain when shoving.
    pub(in crate::route) max_depth: u32,
    /// Locked copper may give way too (RTE-035).
    ///
    /// @relation(RTE-035, scope=function)
    pub(in crate::route) locked: bool,
    /// How many nets are giving way to each other right now.
    pub(in crate::route) depth: u32,
    /// During a shove: the number of the first piece that was created in it.
    pub(in crate::route) txn: Option<usize>,
    /// Pieces taken out, in their order.
    pub(in crate::route) taken: Vec<usize>,
    /// Nets whose copper was moved: in the whole run, and since their groups
    /// were last determined anew.
    pub(in crate::route) moved: BTreeSet<u32>,
    pub(in crate::route) touched: BTreeSet<u32>,
}

impl ShoveState {
    pub(in crate::route) fn new(max_depth: u32, locked: bool) -> ShoveState {
        ShoveState {
            max_depth,
            locked,
            depth: 0,
            txn: None,
            taken: Vec::new(),
            moved: BTreeSet::new(),
            touched: BTreeSet::new(),
        }
    }
}

/// What ripping up remembers (RTE-032).
///
/// @relation(RTE-032, scope=function)
pub(in crate::route) struct RipUpState {
    /// Nets whose copper was ripped up and which are to be rerouted.
    pub(in crate::route) dissolved: BTreeSet<u32>,
    /// How often a net has ripped up the copper of another (RK-053).
    ///
    /// @relation(RK-053, scope=function)
    pub(in crate::route) ripped: BTreeMap<(u32, u32), u32>,
    /// In this pass the core may still rip up.
    pub(in crate::route) allowed: bool,
    /// Cost of ripping up a piece of a net with priority (RK-042).
    ///
    /// @relation(RK-042, scope=function)
    pub(in crate::route) priority_cost: u64,
}

impl RipUpState {
    pub(in crate::route) fn new(priority_cost: u64) -> RipUpState {
        RipUpState {
            dissolved: BTreeSet::new(),
            ripped: BTreeMap::new(),
            allowed: false,
            priority_cost,
        }
    }
}

/// The islands of the copper zones and what the run has cut off from them.
pub(in crate::route) struct IslandTracker {
    /// Islands that new copper can split (RK-034).
    ///
    /// @relation(RK-034, scope=function)
    pub(in crate::route) islands: Vec<ZoneIsland>,
    /// Net and clearance per island.
    pub(in crate::route) rules: Vec<(u32, i64)>,
    /// Pads cut off per island at the last `refresh` and the nets whose
    /// groups have changed because of it.
    pub(in crate::route) cut_seen: Vec<BTreeSet<usize>>,
    pub(in crate::route) cut_nets: BTreeSet<u32>,
}

impl IslandTracker {
    pub(in crate::route) fn new(islands: Vec<ZoneIsland>, rules: Vec<(u32, i64)>) -> IslandTracker {
        IslandTracker {
            cut_seen: vec![BTreeSet::new(); islands.len()],
            cut_nets: BTreeSet::new(),
            islands,
            rules,
        }
    }
}
