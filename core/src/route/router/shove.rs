//! Level "shove": copper of other nets gives way to a new path.
//!
//! @relation(RTE-031, scope=file)

use super::{ends, Router};
use crate::route::anchors::{without_zones, CopperGroup};
use crate::route::job::NetJob;
use crate::route::obstacle_map::{ShoveSearch, UnitOrigin, SHOVE_COST};
use crate::route::options::InterventionLevel;
use crate::route::range_mask;
use crate::route::sweep::sweep_net;
use digger_board::connectivity;
use digger_board::geom::{point_near_segment, BBox, Pt};
use std::collections::BTreeSet;

impl Router<'_> {
    /// May the piece give way if another net needs room?
    fn movable(&self, unit: usize) -> bool {
        let unit = &self.map.units[unit];
        unit.gone.is_none()
            && !unit.fixed
            && (!unit.locked || self.shove.locked)
            && !self.map.give_way.busy.contains(&unit.net)
    }

    /// The tracks and vias of the board that form a stretch without a branch
    /// together with the piece: from pad to pad or up to the next junction.
    /// If only a part of it stayed in place, it would end loose.
    pub(in crate::route) fn chain(&self, unit: usize) -> Vec<usize> {
        let board = self.board;
        let units = &self.map.units;
        if matches!(units[unit].origin, UnitOrigin::New { .. }) {
            return vec![unit];
        }
        let net = units[unit].net;
        let name = self.names[net as usize].as_str();
        let layer_of = |name: &str| board.layers.iter().position(|l| l.name == name);
        // Layers and ends of a piece of the board.
        let shape = |unit: usize| -> Option<(u32, Vec<Pt>)> {
            match units[unit].origin {
                UnitOrigin::Track(i) => {
                    let track = &board.tracks[i];
                    Some((1 << layer_of(&track.layer)?, vec![track.start, track.end]))
                }
                UnitOrigin::Via(i) => {
                    let via = &board.vias[i];
                    let (a, b) = (layer_of(&via.layers.0)?, layer_of(&via.layers.1)?);
                    Some((range_mask(a.min(b), a.max(b)), vec![via.position]))
                }
                UnitOrigin::New { .. } => None,
            }
        };
        let at_pad = |p: Pt, mask: u32| {
            board.pads.iter().any(|pad| {
                pad.net == name
                    && pad.shapes.iter().any(|shape| {
                        layer_of(&shape.layer).is_some_and(|layer| mask & 1 << layer != 0)
                            && BBox::of_points(
                                shape
                                    .polygons
                                    .iter()
                                    .flat_map(|p| p.outline.iter().copied()),
                            )
                            .is_some_and(|bbox| bbox.contains(p))
                    })
            })
        };
        // Copper of the net that connects at the point: pieces of the board,
        // and whether new copper ends there too.
        let joined = |p: Pt, mask: u32, but: usize| -> (Vec<usize>, bool) {
            let mut found = Vec::new();
            let mut new = false;
            for (i, other) in units.iter().enumerate() {
                if i == but || other.net != net || other.gone.is_some() {
                    continue;
                }
                match other.origin {
                    UnitOrigin::New { tracks, vias } => {
                        new |= (tracks.0..tracks.1).any(|t| {
                            let track = &self.result.tracks[t];
                            (track.start == p || track.end == p)
                                && layer_of(&track.layer).is_some_and(|l| mask & 1 << l != 0)
                        }) || (vias.0..vias.1).any(|v| self.result.vias[v].position == p);
                    }
                    _ => {
                        if let Some((layers, points)) = shape(i) {
                            if layers & mask != 0 && points.contains(&p) {
                                found.push(i);
                            }
                        }
                    }
                }
            }
            (found, new)
        };
        let mut chain = vec![unit];
        let mut next = 0;
        while next < chain.len() {
            let here = chain[next];
            next += 1;
            let Some((mask, points)) = shape(here) else {
                continue;
            };
            let via = matches!(units[here].origin, UnitOrigin::Via(_));
            for p in points {
                if at_pad(p, mask) {
                    continue;
                }
                let (others, new) = joined(p, mask, here);
                // At a via it continues on two sides, otherwise on one.
                let most = if via { 2 } else { 1 };
                if new || others.len() > most {
                    continue;
                }
                for other in others {
                    if self.movable(other) && !chain.contains(&other) {
                        chain.push(other);
                    }
                }
            }
        }
        chain
    }

    /// Completes the shove: reports what gave way and which locked items are
    /// in the way, and gives the nets their remaining copper for tidying up.
    ///
    /// @relation(RTE-035, scope=function)
    pub(in crate::route) fn finish_shoving(
        &mut self,
        jobs: &mut [NetJob],
    ) -> Vec<(String, Vec<connectivity::CopperItem>)> {
        if self.level == InterventionLevel::None {
            return Vec::new();
        }
        let board = self.board;
        // Locked copper that is in the way of an open connection (RTE-035).
        if !self.shove.locked && self.stop().is_none() {
            let mut locked: BTreeSet<usize> = BTreeSet::new();
            for job in jobs.iter().filter(|job| !job.excluded && !job.complete()) {
                for source in 0..job.parts.len() {
                    if job.parts[source].pads.is_empty() {
                        continue;
                    }
                    self.map.give_way.ghost = Some(ShoveSearch {
                        floor: self.map.units.len(),
                        locked: true,
                        cost: SHOVE_COST,
                        dear: SHOVE_COST,
                    });
                    let mut hit = Vec::new();
                    if let Ok((path, _)) = self.connect(job.rules, &job.parts, source, &[]) {
                        for pair in path.windows(2) {
                            let ((a, la), (b, lb)) = (pair[0], pair[1]);
                            let (layer, b) = if la == lb { (Some(la), b) } else { (None, a) };
                            let span = self.map.via_span(
                                &job.rules,
                                &self.search.costs.via_costs,
                                a,
                                la,
                                lb,
                            );
                            self.map.soft_hits(&job.rules, layer, span, a, b, &mut hit);
                        }
                    }
                    self.map.give_way.ghost = None;
                    locked.extend(
                        hit.iter()
                            .map(|&unit| unit as usize)
                            .filter(|&unit| self.map.units[unit].locked),
                    );
                }
            }
            for unit in locked {
                match self.map.units[unit].origin {
                    UnitOrigin::Track(i) => {
                        self.result.locked_in_way.push(board.tracks[i].id.clone())
                    }
                    UnitOrigin::Via(i) => self.result.locked_in_way.push(board.vias[i].id.clone()),
                    UnitOrigin::New { .. } => {}
                }
            }
        }
        if self.shove.moved.is_empty() {
            return Vec::new();
        }
        for unit in &self.map.units {
            match (unit.gone.is_some(), unit.origin) {
                (true, UnitOrigin::Track(i)) => {
                    self.result.removed_tracks.push(board.tracks[i].id.clone())
                }
                (true, UnitOrigin::Via(i)) => {
                    self.result.removed_vias.push(board.vias[i].id.clone())
                }
                _ => {}
            }
        }
        self.result.shoved = self
            .shove
            .moved
            .iter()
            .map(|&net| self.names[net as usize].clone())
            .collect();
        self.result.shoved.sort();
        // Tidying up measures against the copper of the board that is still
        // in place.
        let rest = self.remaining(None, false);
        let mut copper = connectivity::collect(&rest).unwrap_or_default();
        for job in jobs.iter_mut() {
            job.copper = without_zones(copper.remove(&job.name).unwrap_or_default(), &job.rules);
        }
        // Displaced nets that the run does not route, it tidies up itself.
        self.result
            .shoved
            .iter()
            .filter_map(|name| Some((name.clone(), copper.remove(name)?)))
            .collect()
    }

    /// Tidies up the displaced nets that the run does not route. Only after
    /// `drop_dead`: tidying up compacts the result.
    pub(in crate::route) fn sweep_guests(
        &mut self,
        guests: Vec<(String, Vec<connectivity::CopperItem>)>,
    ) {
        for (name, items) in guests {
            let swept = sweep_net(self.board, &items, &name, &mut self.result);
            self.forget(&swept);
        }
    }

    /// The path of the group through copper of other nets that may give way,
    /// and the pieces it hits. It too spares copper zones like every other
    /// path (RK-032, RK-034): if it split a foreign zone or ended in a
    /// pinched-off piece of the own one, the core searches a second one.
    /// `None` if there is no usable path.
    ///
    /// @relation(RK-032, RK-034, scope=function)
    #[allow(clippy::type_complexity)]
    pub(in crate::route) fn ghost_path(
        &mut self,
        job: &NetJob,
        source: usize,
        ghost: ShoveSearch,
    ) -> Option<(Vec<(Pt, usize)>, usize, Vec<u32>)> {
        self.map.give_way.ghost = Some(ghost);
        let found = self
            .connect(job.rules, &job.parts, source, &[])
            .ok()
            .map(|found| self.spare(job, source, found, &[]))
            .and_then(|found| self.land(job, source, found));
        let mut hit = Vec::new();
        if let Some((path, _)) = &found {
            for pair in path.windows(2) {
                let ((a, la), (b, lb)) = (pair[0], pair[1]);
                let layer = (la == lb).then_some(la);
                let span = self
                    .map
                    .via_span(&job.rules, &self.search.costs.via_costs, a, la, lb);
                self.map.soft_hits(
                    &job.rules,
                    layer,
                    span,
                    a,
                    if la == lb { b } else { a },
                    &mut hit,
                );
            }
        }
        self.map.give_way.ghost = None;
        found.map(|(path, reached)| (path, reached, hit))
    }

    /// Level "shove" (RTE-031, RK-054): if the group finds no path, the core
    /// searches one through movable copper of other nets, takes out what is
    /// in the way, lays the connection and connects the displaced nets again
    /// at once. If they need room themselves, further copper may give way
    /// until the chain is `shove_depth` long. If not everything succeeds,
    /// everything stays as it was.
    ///
    /// @relation(RTE-031, RK-054, scope=function)
    pub(in crate::route) fn shove(&mut self, job: &mut NetJob, source: usize) -> bool {
        if self.level == InterventionLevel::None
            || self.search.ceiling.is_some()
            || self.shove.depth >= self.shove.max_depth
        {
            return false;
        }
        let outer = self.shove.txn.is_none();
        let floor = *self.shove.txn.get_or_insert(self.map.units.len());
        let marks = (
            self.map.obstacles.len(),
            self.result.tracks.len(),
            self.result.vias.len(),
            self.shove.taken.len(),
            job.laid.len(),
        );
        // Every level of the chain takes back on its own what fails for it.
        let (islands, moved, touched, parts, counts) = (
            self.zones.islands.clone(),
            self.shove.moved.clone(),
            self.shove.touched.clone(),
            job.parts.clone(),
            (job.tracks, job.vias),
        );
        self.map.give_way.busy.push(job.rules.net);
        let done = self.shove_aside(job, source, floor);
        self.map.give_way.busy.pop();
        if outer {
            self.shove.txn = None;
        }
        if !done {
            for &unit in self.shove.taken[marks.3..].iter().rev() {
                self.map.put_back(unit);
            }
            self.shove.taken.truncate(marks.3);
            self.map.truncate(marks.0);
            self.result.tracks.truncate(marks.1);
            self.result.vias.truncate(marks.2);
            self.zones.islands = islands;
            self.shove.moved = moved;
            self.shove.touched = touched;
            job.parts = parts;
            job.laid.truncate(marks.4);
            (job.tracks, job.vias) = counts;
        }
        done
    }

    fn shove_aside(&mut self, job: &mut NetJob, source: usize, floor: usize) -> bool {
        let ghost = ShoveSearch {
            floor,
            locked: self.shove.locked,
            cost: SHOVE_COST,
            dear: SHOVE_COST,
        };
        let Some((path, reached, hit)) = self.ghost_path(job, source, ghost) else {
            return false;
        };
        let (kill, nets) = self.in_the_way(&hit);
        let before: Vec<Vec<CopperGroup>> = nets.iter().map(|&net| self.parts_of(net)).collect();
        self.take_out(&kill, &nets);
        self.commit(job, source, &path, reached);
        for (&net, before) in nets.iter().zip(&before) {
            self.shove.moved.insert(net);
            self.shove.touched.insert(net);
            // Only reconnect what was connected before: what the net lacks
            // otherwise is not the business of this step.
            for old in before.iter().filter(|old| !old.pads.is_empty()) {
                let parts: Vec<CopperGroup> = self
                    .parts_of(net)
                    .into_iter()
                    .filter(|part| part.pads.first().is_some_and(|pad| old.pads.contains(pad)))
                    .collect();
                if parts.len() < 2 {
                    continue;
                }
                let mut guest = NetJob {
                    name: self.names[net as usize].clone(),
                    rules: self.rules_by_net[net as usize],
                    parts,
                    tracks: 0,
                    vias: 0,
                    priority: false,
                    excluded: false,
                    copper: Vec::new(),
                    base: Vec::new(),
                    laid: Vec::new(),
                    shoved: true,
                };
                self.map.give_way.busy.push(net);
                self.shove.depth += 1;
                self.route_job(&mut guest);
                self.shove.depth -= 1;
                self.map.give_way.busy.pop();
                if ends(&guest.parts) > 1 {
                    return false;
                }
            }
            if !self.length_ok(net) {
                return false;
            }
        }
        true
    }

    /// What has to give way if a path hits the pieces `hit`: the units
    /// including everything attached to them, and their nets.
    pub(in crate::route) fn in_the_way(&self, hit: &[u32]) -> (Vec<usize>, Vec<u32>) {
        let mut kill: Vec<usize> = Vec::new();
        for &unit in hit {
            for unit in self.chain(unit as usize) {
                if !kill.contains(&unit) {
                    kill.push(unit);
                }
            }
        }
        let mut nets: Vec<u32> = kill.iter().map(|&unit| self.map.units[unit].net).collect();
        nets.sort_unstable();
        nets.dedup();
        (kill, nets)
    }

    /// Takes the units `kill` of the nets `nets` out of the map and out of
    /// the zones, including what ends loose afterwards.
    pub(in crate::route) fn take_out(&mut self, kill: &[usize], nets: &[u32]) {
        let mark = self.shove.taken.len();
        for &unit in kill {
            self.map.take(unit);
            self.shove.taken.push(unit);
            let pieces = std::mem::take(&mut self.map.units[unit].pieces);
            for island in &mut self.zones.islands {
                island.remove_all(&pieces);
            }
            self.map.units[unit].pieces = pieces;
        }
        self.take_loose(nets, mark);
    }

    /// Also takes out the tracks of the board that were attached to what gave
    /// way and now end loose: the replacement connects somewhere to their
    /// net, not to this end. `mark` names from where on `taken` belongs to
    /// this step.
    pub(in crate::route) fn take_loose(&mut self, nets: &[u32], mark: usize) {
        let board = self.board;
        for &net in nets {
            let name = self.names[net as usize].clone();
            // If the run shall end, the caller takes the step back.
            while self.stop().is_none() {
                let mini = self.remaining(Some(net), true);
                let Ok(mut copper) = connectivity::collect(&mini) else {
                    break;
                };
                let items = copper.remove(&name).unwrap_or_default();
                // Where copper gave way in this step.
                let mut holes: Vec<(Pt, Pt)> = Vec::new();
                for &unit in &self.shove.taken[mark..] {
                    match self.map.units[unit].origin {
                        UnitOrigin::Track(i) => {
                            holes.push((board.tracks[i].start, board.tracks[i].end))
                        }
                        UnitOrigin::Via(i) => {
                            holes.push((board.vias[i].position, board.vias[i].position))
                        }
                        UnitOrigin::New { tracks, vias } => {
                            holes.extend(
                                self.result.tracks[tracks.0..tracks.1]
                                    .iter()
                                    .map(|t| (t.start, t.end)),
                            );
                            holes.extend(
                                self.result.vias[vias.0..vias.1]
                                    .iter()
                                    .map(|v| (v.position, v.position)),
                            );
                        }
                    }
                }
                let loose = (0..board.tracks.len()).find(|&i| {
                    let track = &board.tracks[i];
                    if self.map.units[i].net != net || !self.movable(i) {
                        return false;
                    }
                    let Some(layer) = board.layers.iter().position(|l| l.name == track.layer)
                    else {
                        return false;
                    };
                    let own = mini.tracks.iter().position(|t| t.id == track.id);
                    [track.start, track.end].into_iter().any(|p| {
                        holes
                            .iter()
                            .any(|&(a, b)| point_near_segment(p, a, b, track.width))
                            && !items.iter().any(|item| {
                                Some(item.source) != own.map(connectivity::CopperSource::Track)
                                    && item.holds(p, layer)
                            })
                    })
                });
                // A via at which something connects on only one layer any
                // more.
                let loose = loose.or_else(|| {
                    (0..board.vias.len()).find_map(|i| {
                        let via = &board.vias[i];
                        let unit = board.tracks.len() + i;
                        if self.map.units[unit].net != net || !self.movable(unit) {
                            return None;
                        }
                        let at = via.position;
                        if !holes
                            .iter()
                            .any(|&(a, b)| point_near_segment(at, a, b, via.diameter))
                        {
                            return None;
                        }
                        let own = mini.vias.iter().position(|v| v.id == via.id);
                        let joined = (0..board.layers.len())
                            .filter(|&layer| {
                                items.iter().any(|item| {
                                    Some(item.source) != own.map(connectivity::CopperSource::Via)
                                        && item.holds(at, layer)
                                })
                            })
                            .take(2)
                            .count();
                        (joined < 2).then_some(unit)
                    })
                });
                let Some(unit) = loose else {
                    break;
                };
                self.map.take(unit);
                self.shove.taken.push(unit);
            }
        }
    }
}
