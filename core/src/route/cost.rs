//! Constraints per net (`Params`) and costs of the search (`Tune`) with the
//! terms they are made up of (`CostTerm`).
//!
//! @relation(RK-003, scope=file)

use super::options::{Angles, Direction, Usage, ViaKind, ZoneCost, ZoneOptions};
use super::world::Costly;
use super::{DIRS, MAX_LAYERS};
use crate::model::Board;
use crate::planes::Plane;

/// A via type that the net class allows, with its dimensions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ViaSpec {
    pub(super) kind: ViaKind,
    pub(super) diameter: i64,
    pub(super) drill: i64,
}

/// Costs of the search, from the settings of the run.
pub(super) struct Tune {
    /// Cost of a step of 1 nm per layer and direction, in ten-thousandths. 0
    /// blocks the layer for tracks.
    pub(super) rate: Vec<[u64; 8]>,
    /// The cost of the cheapest via type: lower bound for the search.
    pub(super) via_cost: u64,
    /// Cost per via type in the order of `ViaKind` (RK-022).
    ///
    /// @relation(RK-022, scope=function)
    pub(super) via_costs: [u64; 3],
}

/// Largest cost of a step of 1 nm, in ten-thousandths: a thousand times the
/// length.
pub(super) const MAX_RATE: u64 = 10_000_000;

/// Largest cost of a via: 1000 m of track.
pub(super) const MAX_VIA_COST: u64 = 1_000_000_000_000;

/// Surcharge in percent for layers that are not preferred, if there are
/// preferred ones (RTE-022).
///
/// @relation(RTE-022, scope=function)
const OTHER_LAYER: u64 = 200;

/// Surcharge for a layer that is to be avoided, once it becomes necessary
/// after all.
const AVOIDED_LAYER: u64 = 400;

/// Surcharge across the preferred direction and diagonal to it (RTE-023).
///
/// @relation(RTE-023, scope=function)
const ACROSS: u64 = 200;
const SLANTED: u64 = 150;

/// A term of the cost of the path search (ARCH-012). The terms act as factors
/// in percent: 100 changes nothing, more makes it more expensive. Together
/// they never cost less than the length. A new term goes into the list of
/// `cost_terms` without the others changing.
///
/// @relation(ARCH-012, ARCH-009, scope=function)
pub(super) trait CostTerm {
    /// Factor for a step on the layer in direction `(dx, dy)`. 0 blocks the
    /// layer for tracks.
    fn track(&self, _layer: usize, _dir: (i64, i64)) -> u64 {
        100
    }

    /// Factor for a via of the type, in the order of `ViaKind`. A factor
    /// blocks no type: which types are allowed is determined by the settings
    /// (RK-021).
    fn via(&self, _kind: usize) -> u64 {
        100
    }

    /// Areas in which tracks of foreign nets cost more. This is how a term
    /// acts that depends on the place.
    fn areas(&self) -> Vec<Costly> {
        Vec::new()
    }
}

/// Foreign copper zones with a surcharge (RK-033).
///
/// @relation(RK-033, scope=function)
pub(super) struct ForeignPlanes<'a> {
    pub(super) board: &'a Board,
    pub(super) planes: &'a [Plane],
    /// Net and clearance per island.
    pub(super) rules: &'a [(u32, i64)],
    pub(super) zones: &'a ZoneOptions,
}

impl ForeignPlanes<'_> {
    /// What the settings specify for the zone.
    pub(super) fn cost(&self, plane: &Plane) -> ZoneCost {
        let zone = &self.board.zones[plane.zone];
        self.zones
            .areas
            .get(&zone.id)
            .or_else(|| self.zones.nets.get(&zone.net))
            .copied()
            .unwrap_or(self.zones.cost)
    }
}

impl CostTerm for ForeignPlanes<'_> {
    fn areas(&self) -> Vec<Costly> {
        self.planes
            .iter()
            .zip(self.rules)
            .filter_map(|(plane, &(net, _))| match self.cost(plane).extra() {
                Some(extra) if extra > 0 => Some(Costly {
                    polygon: plane.polygon.clone(),
                    layer: plane.layer,
                    net,
                    extra,
                }),
                _ => None,
            })
            .collect()
    }
}

/// Preferred, avoided and blocked layers (RTE-021, RTE-022).
pub(super) struct LayerUsage<'a> {
    pub(super) usage: &'a [Usage],
    /// The layers that are to be avoided are usable too.
    pub(super) relaxed: bool,
}

impl CostTerm for LayerUsage<'_> {
    fn track(&self, layer: usize, _dir: (i64, i64)) -> u64 {
        let preferred = self.usage.contains(&Usage::Prefer);
        match self.usage[layer] {
            Usage::Exclude => 0,
            Usage::Avoid if !self.relaxed => 0,
            Usage::Avoid => AVOIDED_LAYER,
            Usage::Normal if preferred => OTHER_LAYER,
            Usage::Normal | Usage::Prefer => 100,
        }
    }
}

/// Preferred direction per layer (RTE-023).
pub(super) struct PreferredDirection<'a> {
    pub(super) direction: &'a [Direction],
}

impl CostTerm for PreferredDirection<'_> {
    fn track(&self, layer: usize, (dx, dy): (i64, i64)) -> u64 {
        let across = match self.direction[layer] {
            Direction::None => 0,
            Direction::Horizontal => dy,
            Direction::Vertical => dx,
        };
        let slanted = dx != 0 && dy != 0;
        match (across != 0, slanted) {
            (false, _) => 100,
            (true, true) => SLANTED,
            (true, false) => ACROSS,
        }
    }
}

impl Tune {
    /// The costs from the terms for layers and preferred direction.
    /// `relaxed`: the layers that are to be avoided are usable too.
    #[cfg(test)]
    pub(super) fn new(
        count: usize,
        usage: &[Usage],
        direction: &[Direction],
        via_costs: [u64; 3],
        relaxed: bool,
    ) -> Tune {
        let terms: [&dyn CostTerm; 2] = [
            &LayerUsage { usage, relaxed },
            &PreferredDirection { direction },
        ];
        Tune::from_terms(count, via_costs, &terms)
    }

    /// The costs from their terms (ARCH-012).
    ///
    /// @relation(ARCH-012, scope=function)
    pub(super) fn from_terms(count: usize, via_costs: [u64; 3], terms: &[&dyn CostTerm]) -> Tune {
        let rate = (0..count)
            .map(|layer| {
                let mut rates = [0; 8];
                for (k, &dir) in DIRS.iter().enumerate() {
                    let slanted = dir.0 != 0 && dir.1 != 0;
                    let length = if slanted { 14_142 } else { 10_000 };
                    let factors = terms.iter().map(|term| term.track(layer, dir));
                    let open = factors.clone().all(|factor| factor != 0);
                    let rate = factors.fold(length, |rate: u64, factor| {
                        rate.saturating_mul(factor) / 100
                    });
                    // The direction is blocked only if a term blocks it.
                    // Otherwise it costs at least its length: the estimate of
                    // the search builds on that. Limited upwards so that the
                    // sum of the costs never overflows.
                    rates[k] = if open {
                        rate.clamp(length, MAX_RATE)
                    } else {
                        0
                    };
                }
                rates
            })
            .collect();
        let mut kind = 0;
        let via_costs = via_costs.map(|cost| {
            let cost = terms
                .iter()
                .fold(cost, |cost, term| cost.saturating_mul(term.via(kind)) / 100);
            kind += 1;
            // Limited so that the sum of the costs never overflows.
            cost.min(MAX_VIA_COST)
        });
        Tune {
            rate,
            via_cost: via_costs.into_iter().min().unwrap_or(0),
            via_costs,
        }
    }

    /// Layers on which tracks may run, as a bit mask.
    pub(super) fn open(&self) -> u32 {
        self.rate
            .iter()
            .enumerate()
            .filter(|(_, rates)| rates.iter().any(|&rate| rate != 0))
            .fold(0, |mask, (layer, _)| mask | 1 << layer)
    }
}

/// Constraints for the net that is being routed.
#[derive(Clone, Copy)]
pub(super) struct Params {
    pub(super) net: u32,
    pub(super) clearance: i64,
    /// Width of the track per layer (RK-040).
    ///
    /// @relation(RK-040, scope=function)
    pub(super) widths: [i64; MAX_LAYERS],
    pub(super) via_diameter: i64,
    pub(super) via_drill: i64,
    /// The via types of the net in the order in which the core prefers them
    /// at equal cost (RK-020). The first one is the through via with
    /// `via_diameter` and `via_drill`.
    ///
    /// @relation(RK-020, scope=function)
    pub(super) via_types: [Option<ViaSpec>; 3],
    pub(super) angles: Angles,
    /// The core pulls the tracks of the net tight (RK-056).
    ///
    /// @relation(RK-056, scope=function)
    pub(super) tighten: bool,
    /// Copper zones do not count as a connection for the net (RK-036).
    ///
    /// @relation(RK-036, scope=function)
    pub(super) plane_loops: bool,
}

impl Params {
    /// Width of the track on the layer (RK-040).
    ///
    /// @relation(RK-040, scope=function)
    pub(super) fn width(&self, layer: usize) -> i64 {
        self.widths[layer.min(MAX_LAYERS - 1)]
    }

    /// Half the width of the track on the layer, rounded up.
    pub(super) fn half(&self, layer: usize) -> i64 {
        let width = self.width(layer);
        width / 2 + width % 2
    }

    /// The largest width on the layers of the mask.
    pub(super) fn widest(&self, layers: u32) -> i64 {
        (0..MAX_LAYERS)
            .filter(|&l| layers & 1 << l != 0)
            .map(|l| self.widths[l])
            .max()
            .unwrap_or(self.widths[0])
    }
}
