//! A net in progress (`NetJob`): its groups and what the run has laid for it.
//!
//! @relation(RTE-002, scope=file)

use super::anchors::{ConnectFailure, CopperGroup};
use super::net_rules::NetRules;
use super::result::PadRef;
use super::search::Anchor;
use super::MAX_TRIES;
use digger_board::connectivity::{self, UnionFind};
use digger_board::geom::Pt;
use digger_board::model::Board;
use std::collections::BTreeMap;

pub(super) fn pad_ref(board: &Board, index: usize) -> PadRef {
    let pad = &board.pads[index];
    PadRef {
        pad: pad.id.clone(),
        component: pad.component.clone(),
        pin: pad.number.clone(),
    }
}

/// A net that is to be routed, with its state.
pub(super) struct NetJob {
    pub(super) name: String,
    pub(super) rules: NetRules,
    pub(super) parts: Vec<CopperGroup>,
    pub(super) tracks: usize,
    pub(super) vias: usize,
    /// The net class has priority (RK-042).
    ///
    /// @relation(RK-042, scope=function)
    pub(super) priority: bool,
    /// The net class is excluded (RK-043).
    ///
    /// @relation(RK-043, scope=function)
    pub(super) excluded: bool,
    /// The copper of the net that already lies on the board.
    pub(super) copper: Vec<connectivity::CopperItem>,
    /// The groups before the first connection, with the stubs.
    pub(super) base: Vec<CopperGroup>,
    /// The connections that the core has laid.
    pub(super) laid: Vec<Laid>,
    /// Shoving has relaid copper of the net: `base` and `laid` no longer
    /// match.
    pub(super) shoved: bool,
}

/// A connection that the core has laid, with what it occupies in the run:
/// obstacles, tracks and vias, each from and to.
pub(super) struct Laid {
    pub(super) path: Vec<(Pt, usize)>,
    pub(super) anchors: Vec<Anchor>,
    pub(super) tracks: (usize, usize),
    pub(super) vias: (usize, usize),
    /// The post-optimisation has replaced it by a better one.
    pub(super) dead: bool,
    /// Its piece among the obstacles.
    pub(super) unit: usize,
}

/// The groups of the net if the connection `without` is missing. `None` if
/// copper without any endpoint would then be left over.
pub(super) fn regroup(job: &NetJob, without: usize) -> Option<Vec<CopperGroup>> {
    let base = job.base.len();
    let alive: Vec<usize> = (0..job.laid.len())
        .filter(|&j| j != without && !job.laid[j].dead)
        .collect();
    let mut groups_of = UnionFind::new(base + alive.len());
    for (n, &j) in alive.iter().enumerate() {
        let path = &job.laid[j].path;
        for &(at, layer) in [path[0], path[path.len() - 1]].iter() {
            let bit = 1u32 << layer;
            let on = |anchors: &[Anchor]| anchors.iter().any(|a| a.at == at && a.layers & bit != 0);
            let owner = job
                .base
                .iter()
                .position(|c| {
                    on(&c.anchors)
                        || c.areas
                            .iter()
                            .any(|a| a.layer == layer && a.holds(at, job.rules.width(layer) / 2))
                })
                .or_else(|| {
                    alive
                        .iter()
                        .position(|&m| m != j && on(&job.laid[m].anchors))
                        .map(|m| base + m)
                });
            if let Some(owner) = owner {
                groups_of.union(base + n, owner);
            }
        }
    }
    let mut groups: BTreeMap<usize, CopperGroup> = BTreeMap::new();
    for (i, part) in job.base.iter().enumerate() {
        let group = groups_of.find(i);
        match groups.get_mut(&group) {
            Some(merged) => {
                merged.anchors.extend(part.anchors.iter().copied());
                merged.pads.extend(part.pads.iter().copied());
                merged.areas.extend(part.areas.iter().cloned());
                merged.items += part.items;
            }
            None => {
                groups.insert(
                    group,
                    CopperGroup {
                        stuck: None,
                        tries: 0,
                        shove_failed: None,
                        skip: false,
                        lone: None,
                        ..part.clone()
                    },
                );
            }
        }
    }
    for (n, &j) in alive.iter().enumerate() {
        let group = groups_of.find(base + n);
        let merged = groups.get_mut(&group)?;
        merged.anchors.extend(job.laid[j].anchors.iter().copied());
    }
    Some(groups.into_values().collect())
}

impl NetJob {
    /// All endpoints are connected. Zones without an endpoint do not count.
    pub(super) fn complete(&self) -> bool {
        self.parts.iter().filter(|c| !c.pads.is_empty()).count() <= 1
    }

    /// The group that shall look for a connection next.
    ///
    /// A group whose own search has checked all paths cannot be reached from
    /// outside either. If all other groups are like that, the search from
    /// this one is not worthwhile.
    pub(super) fn next(&self) -> Option<usize> {
        let reachable = |c: &CopperGroup| c.stuck != Some(ConnectFailure::Blocked);
        let count = self.parts.iter().filter(|c| reachable(c)).count();
        // Small groups search first, groups with a zone last: from a pad the
        // zone of the net is a near target, from the zone the pad could be
        // found only through the pads of the zone.
        self.parts
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                !c.pads.is_empty()
                    && !c.anchors.is_empty()
                    && !c.skip
                    && c.tries < MAX_TRIES
                    && count > usize::from(reachable(c))
            })
            .min_by_key(|&(i, c)| (!c.areas.is_empty(), c.pads.len(), i))
            .map(|(i, _)| i)
    }

    /// There is a group that the core may still try.
    pub(super) fn open(&self) -> bool {
        !self.excluded && !self.complete() && self.next().is_some()
    }

    /// The post-optimisation can do something: a connection gets better only
    /// where copper of the net was added after it. More is attached to zones
    /// of the own net than could be taken back in the process.
    pub(super) fn improvable(&self) -> bool {
        !self.shoved
            && self.laid.iter().filter(|laid| !laid.dead).count() >= 2
            && self.base.iter().all(|c| c.areas.is_empty())
    }

    /// At least one open connection is not recognised as impossible.
    pub(super) fn search_limit(&self) -> bool {
        let unproven = self
            .parts
            .iter()
            .filter(|c| !c.pads.is_empty() && c.stuck != Some(ConnectFailure::Blocked))
            .count();
        !self.complete() && unproven > 1
    }

    /// Sum of the shortest straight lines of every group to another.
    pub(super) fn gap(&self, board: &Board) -> u64 {
        let at = |&i: &usize| board.pads[i].position;
        self.parts
            .iter()
            .enumerate()
            .map(|(i, part)| {
                self.parts
                    .iter()
                    .enumerate()
                    .filter(|&(j, _)| j != i)
                    .flat_map(|(_, other)| other.pads.iter().map(at))
                    .flat_map(|b| part.pads.iter().map(move |a| at(a).dist(b) as u64))
                    .min()
                    .unwrap_or(0)
            })
            .sum()
    }
}
