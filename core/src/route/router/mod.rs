//! The router of a run (`Router`): it connects the groups of a net. Its
//! state is grouped by concern in `state`, the single steps are in the other
//! submodules.
//!
//! @relation(RTE-001, RTE-002, scope=file)

mod board_view;
mod connect;
mod dissolve;
mod improve;
mod islands;
mod shove;
pub(super) mod state;
mod stubs;

use super::anchors::{ConnectFailure, CopperGroup};
use super::job::{pad_ref, Laid, NetJob};
use super::net_rules::NetRules;
use super::obstacle_map::{ObstacleMap, UnitOrigin};
use super::options::InterventionLevel;
use super::result::{EndReason, NetReport, OpenConnection, RouteResult};
use super::sweep::{sweep_net, Swept};
use super::{via_heights, DIRS};
use digger_board::connectivity;
use digger_board::geom::Pt;
use digger_board::model::Board;
use state::{IslandTracker, RipUpState, SearchSettings, ShoveState, StopSignal};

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
    pub(super) map: ObstacleMap,
    pub(super) result: RouteResult,
    pub(super) stop: StopSignal<'a>,
    pub(super) search: SearchSettings,
    /// Intervention level (RTE-030).
    ///
    /// @relation(RTE-030, scope=function)
    pub(super) level: InterventionLevel,
    pub(super) shove: ShoveState,
    pub(super) rip_up: RipUpState,
    pub(super) zones: IslandTracker,
    /// Name and constraints per net.
    pub(super) names: Vec<String>,
    pub(super) rules_by_net: Vec<NetRules>,
}

/// Number of groups with endpoints.
fn ends(parts: &[CopperGroup]) -> usize {
    parts.iter().filter(|c| !c.pads.is_empty()).count()
}

impl Router<'_> {
    /// Why the run shall end now, if it shall.
    pub(super) fn stop(&self) -> Option<EndReason> {
        self.stop.reason()
    }

    /// Removes copper laid by the core that connects nothing (RK-025,
    /// RK-058), see `sweep_net`.
    ///
    /// @relation(RK-025, RK-058, scope=function)
    pub(super) fn sweep(&mut self, jobs: &mut [NetJob]) {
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
        for island in &mut self.zones.islands {
            for &(a, b) in &swept.cleared {
                island.remove_within(a, b);
            }
            island.remove_all(&vias);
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
    pub(super) fn exits(&self, job: &NetJob) -> u32 {
        let p = job.rules;
        let reach = |layers: u32| EXIT_REACH * (p.widest(layers) + p.clearance);
        let open = self.search.costs.open();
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
                                && !self.map.track_blocked(&p, layer, anchor.at, to)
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
    pub(super) fn route_job(&mut self, job: &mut NetJob) {
        while !job.complete() && self.stop().is_none() {
            let Some(source) = job.next() else {
                break;
            };
            match self.connect(job.rules, &job.parts, source, &[]) {
                Ok(found) => {
                    let found = self.spare(job, source, found, &[]);
                    let Some((path, reached)) = self.land(job, source, found) else {
                        let part = &mut job.parts[source];
                        part.stuck = Some(ConnectFailure::Blocked);
                        part.tries += 1;
                        part.skip = true;
                        continue;
                    };
                    self.commit(job, source, &path, reached);
                }
                // The search did not come to an end: not a failure.
                Err(ConnectFailure::Stopped) => break,
                Err(stuck) => {
                    // Shove foreign copper aside if that is allowed. If
                    // nothing has changed since the last attempt, it would
                    // fail again.
                    let state = (self.map.obstacles.len(), self.shove.taken.len());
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
    fn commit(&mut self, job: &mut NetJob, source: usize, path: &[(Pt, usize)], reached: usize) {
        self.mark_islands(job.rules, path);
        let before = (
            self.map.obstacles.len(),
            self.result.tracks.len(),
            self.result.vias.len(),
        );
        let (anchors, t, v, unit) = self.lay(&job.name, job.rules, path);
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
        self.attach_islands(job.rules, path, &pads);
        // The group has become a different one: earlier failures no longer
        // count for it.
        merged.stuck = None;
        merged.tries = 0;
    }

    /// Determines anew the groups of the nets whose copper was moved.
    pub(super) fn refresh(&mut self, jobs: &mut [NetJob]) {
        // If new copper cuts off pads from an island or releases them again,
        // the groups of its net change.
        for (i, island) in self.zones.islands.iter().enumerate() {
            if self.zones.cut_seen[i] != island.cut {
                self.zones.cut_seen[i] = island.cut.clone();
                self.zones.cut_nets.insert(self.zones.rules[i].0);
            }
        }
        for job in jobs {
            if self.zones.cut_nets.remove(&job.rules.net)
                && !self.shove.touched.contains(&job.rules.net)
            {
                job.parts = self.parts_of(job.rules.net);
            }
            if self.shove.touched.remove(&job.rules.net) {
                job.parts = self.parts_of(job.rules.net);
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
        for unit in &self.map.units {
            if let (Some(_), UnitOrigin::New { tracks: t, vias: v }) = (&unit.gone, unit.origin) {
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

    pub(super) fn report(&self, job: &NetJob) -> NetReport {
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
