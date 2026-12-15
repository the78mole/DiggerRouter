//! The state of a run (`Router`) and connecting the groups of a net. The
//! single steps are in the submodules.
//!
//! @relation(RTE-001, RTE-002, scope=file)

mod connect;
mod dissolve;
mod improve;
mod islands;
mod shove;
mod stubs;

use super::anchors::{components, without_planes, Component, Stuck};
use super::cost::{Params, Tune};
use super::job::{pad_ref, Job, Laid};
use super::options::{End, Level, NetReport, NewTrack, NewVia, OpenConnection, RouteResult};
use super::setup::Layers;
use super::sweep::{sweep_net, Swept};
use super::world::{Origin, World};
use super::{via_heights, DIRS};
use crate::connectivity::{self, ModelError};
use crate::geom::Pt;
use crate::model::Board;
use crate::planes::Plane;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// This far a track has to be able to run freely from an anchor point for the
/// direction to count as an exit (RK-051): in multiples of width plus
/// clearance.
///
/// @relation(RK-051, scope=function)
const EXIT_REACH: i64 = 3;

/// The order does not distinguish more free exits (RK-051).
///
/// @relation(RK-051, scope=function)
const MAX_EXITS: u32 = 8;

pub(super) struct Router<'a> {
    pub(super) board: &'a Board,
    pub(super) world: World,
    pub(super) result: RouteResult,
    pub(super) cancel: &'a AtomicBool,
    pub(super) deadline: Option<Instant>,
    /// Islands that new copper can split (RK-034).
    ///
    /// @relation(RK-034, scope=function)
    pub(super) planes: Vec<Plane>,
    /// Net and clearance per island.
    pub(super) plane_rules: Vec<(u32, i64)>,
    /// Costs of the search. The second version also admits the layers that
    /// are to be avoided and comes into play only if the first finds nothing
    /// (RTE-021).
    ///
    /// @relation(RTE-021, scope=function)
    pub(super) tune: Tune,
    pub(super) relaxed: Option<Tune>,
    /// The core may place vias (RK-024).
    ///
    /// @relation(RK-024, scope=function)
    pub(super) vias: bool,
    /// In the post-optimisation: a connection must not cost more than this in
    /// the search, and whether it may place vias.
    pub(super) ceiling: Option<(u64, bool)>,
    /// Intervention level and largest length of the chain when shoving
    /// (RK-054).
    ///
    /// @relation(RK-054, scope=function)
    pub(super) level: Level,
    pub(super) shove_depth: u32,
    pub(super) shove_locked: bool,
    /// How many nets are giving way to each other right now.
    pub(super) depth: u32,
    /// During a shove: the number of the first piece that was created in it.
    pub(super) txn: Option<usize>,
    /// Pieces taken out, in their order.
    pub(super) taken: Vec<usize>,
    /// Nets whose copper was moved: in the whole run, and since their groups
    /// were last determined anew.
    pub(super) moved: BTreeSet<u32>,
    pub(super) touched: BTreeSet<u32>,
    /// Pads cut off per island at the last `refresh` and the nets whose
    /// groups have changed because of it.
    pub(super) cut_seen: Vec<BTreeSet<usize>>,
    pub(super) cut_nets: BTreeSet<u32>,
    /// Nets whose copper was ripped up and which are to be rerouted.
    pub(super) dissolved: BTreeSet<u32>,
    /// How often a net has ripped up the copper of another (RK-053).
    ///
    /// @relation(RK-053, scope=function)
    pub(super) ripped: BTreeMap<(u32, u32), u32>,
    /// In this pass the core may still rip up.
    pub(super) may_dissolve: bool,
    /// Cost of ripping up a piece of a net with priority (RK-042).
    ///
    /// @relation(RK-042, scope=function)
    pub(super) priority_rip_cost: u64,
    /// Name and constraints per net.
    pub(super) names: Vec<String>,
    pub(super) net_params: Vec<Params>,
}

/// Number of groups with endpoints. The new track number `i` of the result as
/// a track of the board.
pub(super) fn board_track(i: usize, track: &NewTrack) -> crate::model::Track {
    crate::model::Track {
        id: format!("new-track-{i}"),
        net: track.net.clone(),
        layer: track.layer.clone(),
        start: track.start,
        end: track.end,
        width: track.width,
        ..Default::default()
    }
}

/// The new via number `i` of the result as a via of the board.
pub(super) fn board_via(i: usize, via: &NewVia) -> crate::model::Via {
    crate::model::Via {
        id: format!("new-via-{i}"),
        net: via.net.clone(),
        position: via.position,
        diameter: via.diameter,
        drill: via.drill,
        layers: via.layers.clone(),
        locked: false,
    }
}

fn ends(parts: &[Component]) -> usize {
    parts.iter().filter(|c| !c.pads.is_empty()).count()
}

impl Router<'_> {
    /// Searches a path from `source` to one of the other groups. Returns the
    /// path and the group it reaches. Why the run shall end now, if it shall.
    pub(super) fn stop(&self) -> Option<End> {
        if self.cancel.load(Ordering::Relaxed) {
            Some(End::Cancelled)
        } else if self.deadline.is_some_and(|d| Instant::now() >= d) {
            Some(End::TimeLimit)
        } else {
            None
        }
    }

    /// Removes copper laid by the core that connects nothing (RK-025,
    /// RK-058), see `sweep_net`.
    ///
    /// @relation(RK-025, RK-058, scope=function)
    pub(super) fn sweep(&mut self, jobs: &mut [Job]) {
        for job in jobs.iter_mut() {
            if job.tracks + job.vias == 0 {
                continue;
            }
            let swept = sweep_net(self.board, &job.copper, &job.name, &mut self.result);
            job.tracks -= swept.tracks;
            job.vias -= swept.vias;
            self.forget(&swept);
        }
    }

    /// The zones forget the tidied-up copper too, otherwise they would report
    /// pads as cut off that are not.
    pub(super) fn forget(&mut self, swept: &Swept) {
        let vias: Vec<(Pt, Pt)> = swept.cleared_vias.iter().map(|&at| (at, at)).collect();
        for plane in &mut self.planes {
            for &(a, b) in &swept.cleared {
                plane.remove_within(a, b);
            }
            plane.remove_all(&vias);
        }
    }

    /// Number of free exits of the tightest group of the net (RK-051): from
    /// every anchor point every layer and every direction counts in which a
    /// track of the net can run freely for a bit. Where little is free there
    /// are few alternatives.
    ///
    /// Groups with a copper zone do not count: the zone can be reached from
    /// everywhere.
    ///
    /// @relation(RK-051, scope=function)
    pub(super) fn exits(&self, job: &Job) -> u32 {
        let p = job.params;
        let reach = |layers: u32| EXIT_REACH * (p.widest(layers) + p.clearance);
        let open = self.tune.open();
        job.parts
            .iter()
            .filter(|part| !part.pads.is_empty() && part.areas.is_empty())
            .map(|part| {
                let mut free = 0;
                for anchor in &part.anchors {
                    let layers = anchor.layers & open;
                    for layer in (0..32).filter(|l| layers >> l & 1 != 0) {
                        let reach = reach(1 << layer);
                        for (k, &(dx, dy)) in DIRS.iter().enumerate() {
                            let to = Pt::new(anchor.at.x + dx * reach, anchor.at.y + dy * reach);
                            if anchor.dirs >> k & 1 != 0
                                && !self.world.track_blocked(&p, layer, anchor.at, to)
                            {
                                free += 1;
                            }
                        }
                    }
                    if free >= MAX_EXITS {
                        break;
                    }
                }
                free.min(MAX_EXITS)
            })
            .min()
            .unwrap_or(MAX_EXITS)
    }

    /// Connects the groups of the net as far as possible in this pass. Ends
    /// early if the run shall end.
    pub(super) fn route_job(&mut self, job: &mut Job) {
        while !job.complete() && self.stop().is_none() {
            let Some(source) = job.next() else {
                break;
            };
            match self.connect(job.params, &job.parts, source, &[]) {
                Ok(found) => {
                    let found = self.spare(job, source, found, &[]);
                    let Some((path, reached)) = self.land(job, source, found) else {
                        let part = &mut job.parts[source];
                        part.stuck = Some(Stuck::Blocked);
                        part.tries += 1;
                        part.skip = true;
                        continue;
                    };
                    self.commit(job, source, &path, reached);
                }
                // The search did not come to an end: not a failure.
                Err(Stuck::Stopped) => break,
                Err(stuck) => {
                    // Shove foreign copper aside if that is allowed. If
                    // nothing has changed since the last attempt, it would
                    // fail again.
                    let state = (self.world.obstacles.len(), self.taken.len());
                    if job.parts[source].shove_failed != Some(state) && self.shove(job, source) {
                        continue;
                    }
                    // If that does not suffice, foreign copper may be removed
                    // completely.
                    if self.dissolve(job, source) {
                        continue;
                    }
                    if self.stop().is_some() {
                        break;
                    }
                    let part = &mut job.parts[source];
                    part.shove_failed = Some(state);
                    part.stuck = Some(stuck);
                    part.tries += 1;
                    part.skip = true;
                }
            }
        }
    }

    /// Enters the found path and merges the two groups.
    fn commit(&mut self, job: &mut Job, source: usize, path: &[(Pt, usize)], reached: usize) {
        self.mark_planes(job.params, path);
        let before = (
            self.world.obstacles.len(),
            self.result.tracks.len(),
            self.result.vias.len(),
        );
        let (anchors, t, v, unit) = self.lay(&job.name, job.params, path);
        job.tracks += t;
        job.vias += v;
        job.laid.push(Laid {
            anchors: anchors.clone(),
            tracks: (before.1, self.result.tracks.len()),
            vias: (before.2, self.result.vias.len()),
            dead: false,
            unit,
            path: path.to_vec(),
        });
        let other = job.parts.remove(reached);
        let source = if reached < source { source - 1 } else { source };
        let merged = &mut job.parts[source];
        merged.anchors.extend(other.anchors);
        merged.anchors.extend(anchors);
        merged.pads.extend(other.pads);
        merged.areas.extend(other.areas);
        let pads = merged.pads.clone();
        self.attach_planes(job.params, path, &pads);
        // The group has become a different one: earlier failures no longer
        // count for it.
        merged.stuck = None;
        merged.tries = 0;
    }

    /// The board without the copper that gave way when shoving. With `new`,
    /// what the core has laid is added. With `net` only the copper of this net
    /// stays, the pads all stay: their numbers remain valid.
    pub(super) fn remaining(&self, net: Option<u32>, new: bool) -> Board {
        let name = net.map(|net| self.names[net as usize].as_str());
        let keep = |other: &str| name.is_none_or(|name| name == other);
        let board = self.board;
        let units = &self.world.units;
        let gone = |unit: usize| units.get(unit).is_some_and(|unit| unit.gone.is_some());
        let mut tracks: Vec<crate::model::Track> = board
            .tracks
            .iter()
            .enumerate()
            .filter(|&(i, track)| keep(&track.net) && !gone(i))
            .map(|(_, track)| track.clone())
            .collect();
        let mut vias: Vec<crate::model::Via> = board
            .vias
            .iter()
            .enumerate()
            .filter(|&(i, via)| keep(&via.net) && !gone(board.tracks.len() + i))
            .map(|(_, via)| via.clone())
            .collect();
        if new {
            for unit in units {
                let Origin::New { tracks: t, vias: v } = unit.origin else {
                    continue;
                };
                if unit.gone.is_some() || net.is_some_and(|net| net != unit.net) {
                    continue;
                }
                for i in t.0..t.1 {
                    tracks.push(board_track(i, &self.result.tracks[i]));
                }
                for i in v.0..v.1 {
                    vias.push(board_via(i, &self.result.vias[i]));
                }
            }
        }
        Board {
            layers: board.layers.clone(),
            rules: board.rules.clone(),
            classes: board.classes.clone(),
            outline: Vec::new(),
            nets: board.nets.clone(),
            components: Vec::new(),
            pads: board.pads.clone(),
            tracks,
            vias,
            zones: board
                .zones
                .iter()
                .filter(|zone| keep(&zone.net))
                .cloned()
                .collect(),
            graphics: board
                .graphics
                .iter()
                .filter(|graphic| keep(&graphic.net))
                .cloned()
                .collect(),
            keepouts: Vec::new(),
        }
    }

    /// The groups of the net according to the state of the run.
    fn parts_of(&self, net: u32) -> Vec<Component> {
        self.try_parts_of(net).unwrap_or_default()
    }

    /// Like `parts_of`, but reports if the state cannot be read.
    pub(super) fn try_parts_of(&self, net: u32) -> Result<Vec<Component>, ModelError> {
        let mini = self.remaining(Some(net), true);
        let layers = Layers::of(&mini);
        let mut copper = connectivity::collect(&mini)?;
        let Some(items) = copper.remove(&self.names[net as usize]) else {
            return Ok(Vec::new());
        };
        let params = self.net_params[net as usize];
        let items = without_planes(items, &params);
        components(
            &mini,
            &self.group_cut(net, &mini, items),
            &layers,
            &self.world,
            params,
        )
    }

    /// Determines anew the groups of the nets whose copper was moved.
    pub(super) fn refresh(&mut self, jobs: &mut [Job]) {
        // If new copper cuts off pads from an island or releases them again,
        // the groups of its net change.
        for (i, plane) in self.planes.iter().enumerate() {
            if self.cut_seen[i] != plane.cut {
                self.cut_seen[i] = plane.cut.clone();
                self.cut_nets.insert(self.plane_rules[i].0);
            }
        }
        for job in jobs {
            if self.cut_nets.remove(&job.params.net) && !self.touched.contains(&job.params.net) {
                job.parts = self.parts_of(job.params.net);
            }
            if self.touched.remove(&job.params.net) {
                job.parts = self.parts_of(job.params.net);
                job.shoved = true;
            }
        }
    }

    /// The length constraint of the net is met according to the state of the
    /// run (RTE-031). Without a constraint it counts as met.
    ///
    /// @relation(RTE-031, scope=function)
    fn length_ok(&self, net: u32) -> bool {
        let name = &self.names[net as usize];
        let Some(spec) = self
            .board
            .nets
            .iter()
            .find(|n| &n.name == name)
            .and_then(|n| n.spec.length.as_ref())
        else {
            return true;
        };
        let mini = self.remaining(Some(net), true);
        // The length comes from the copper itself: an arc counts with its
        // path.
        let length: f64 = connectivity::collect(&mini)
            .ok()
            .and_then(|mut copper| copper.remove(name))
            .unwrap_or_default()
            .iter()
            .map(|item| item.length)
            .sum::<f64>()
            + via_heights(&mini, name) as f64;
        spec.min.is_none_or(|min| length >= min as f64)
            && spec.max.is_none_or(|max| length <= max as f64)
    }

    /// Takes from the result what the core has laid and taken out again.
    pub(super) fn drop_dead(&mut self) {
        let (mut tracks, mut vias) = (Vec::new(), Vec::new());
        for unit in &self.world.units {
            if let (Some(_), Origin::New { tracks: t, vias: v }) = (&unit.gone, unit.origin) {
                tracks.push(t);
                vias.push(v);
            }
        }
        let gone = |ranges: &[(usize, usize)], i: usize| ranges.iter().any(|r| r.0 <= i && i < r.1);
        let mut i = 0;
        self.result.tracks.retain(|_| {
            i += 1;
            !gone(&tracks, i - 1)
        });
        let mut i = 0;
        self.result.vias.retain(|_| {
            i += 1;
            !gone(&vias, i - 1)
        });
    }

    pub(super) fn report(&self, job: &Job) -> NetReport {
        let parts = &job.parts;
        // Every remaining group reports its shortest straight line to a group
        // before it.
        let mut open = Vec::new();
        for (i, part) in parts.iter().enumerate().skip(1) {
            let pair = part
                .pads
                .iter()
                .flat_map(|&a| {
                    parts[..i]
                        .iter()
                        .flat_map(|c| c.pads.iter())
                        .map(move |&b| (a, b))
                })
                .min_by_key(|&(a, b)| {
                    (
                        self.board.pads[a]
                            .position
                            .dist2(self.board.pads[b].position),
                        a,
                        b,
                    )
                });
            if let Some((a, b)) = pair {
                open.push(OpenConnection {
                    from: pad_ref(self.board, b),
                    to: pad_ref(self.board, a),
                });
            }
        }
        NetReport {
            name: job.name.clone(),
            found: true,
            complete: job.complete(),
            search_limit: job.search_limit(),
            tracks: job.tracks,
            vias: job.vias,
            open,
            excluded: job.excluded,
        }
    }
}
