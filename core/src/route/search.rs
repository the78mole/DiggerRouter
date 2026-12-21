//! A* search for a path between anchor points.
//!
//! @relation(RK-001, RK-003, scope=file)

use super::cost::SearchCosts;

use super::net_rules::NetRules;
use super::obstacle_map::{FxMap, ObstacleMap, SurchargeZone};
use super::oct::{coords, polygon_oct};
use super::options::Angles;
use super::{BEND_45, BEND_90, DIRS, MARGIN, MAX_LAYERS, NO_DIR};
use digger_board::geom::{BBox, Polygon, Pt};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// After this many nodes the search checks whether it shall end.
const STOP_CHECK: usize = 4096;

/// Like `NO_DIR`, but the point is reached through a via: from here no second
/// via continues at the same place.
const VIA_DIR: u8 = 9;

/// A point at which a connection can begin or end, with the layers as a bit
/// mask.
#[derive(Clone, Copy)]
pub(super) struct Anchor {
    pub(super) at: Pt,
    pub(super) layers: u32,
    /// Directions as a bit mask over `DIRS` in which a track may leave the
    /// point. It may arrive from the opposite direction.
    pub(super) dirs: u8,
}

/// Every direction is allowed.
pub(super) const ANY: u8 = 0xFF;

type Key = (i64, i64, u16);

fn key(p: Pt, layer: usize, dir: u8) -> Key {
    (p.x, p.y, (layer as u16) << 4 | dir as u16)
}

/// The via that the search chooses for a layer change.
#[derive(Clone, Copy)]
struct ViaStep {
    cost: u64,
    layers: u32,
    drill: i64,
}

#[derive(Clone, Copy)]
struct Node {
    cost: u64,
    parent: Key,
    closed: bool,
    /// The last via on the way here: place and drill hole.
    via: Option<(i64, i64, i64)>,
}

/// A line on which a track can run.
#[derive(Clone, Copy)]
struct Line {
    /// Value of the coordinate that stays the same on the line.
    at: i64,
    /// Only here a crossing with the line is a node of the search. Far away
    /// from its obstacle a line does not help and only costs time.
    active: BBox,
}

const EVERYWHERE: BBox = BBox {
    min: Pt::new(i64::MIN, i64::MIN),
    max: Pt::new(i64::MAX, i64::MAX),
};

/// Result of a search.
pub(super) enum Outcome {
    Found(Vec<(Pt, usize)>),
    /// There is no path.
    Blocked,
    /// The search has used up its budget of nodes.
    Limit,
    /// The run shall end.
    Stopped,
}

/// Island of a copper zone of the own net. A track or a via that ends in it
/// is connected (RK-032).
///
/// @relation(RK-032, scope=function)
#[derive(Clone)]
pub(super) struct TargetZone {
    pub(super) layer: usize,
    pub(super) polygon: Polygon,
}

impl TargetZone {
    /// Does the end of a track with radius `r` lie completely in the copper?
    pub(super) fn holds(&self, p: Pt, r: i64) -> bool {
        self.polygon.bbox().contains(p)
            && self.polygon.contains(p)
            && !self.polygon.boundary_near(p, r)
    }
}

pub(super) struct Search<'a> {
    map: &'a ObstacleMap,
    costs: &'a SearchCosts,
    rules: NetRules,
    /// Zones in which the search may end.
    areas: Vec<&'a TargetZone>,
    /// Foreign zones in which the track costs more (RK-033).
    ///
    /// @relation(RK-033, scope=function)
    costly: Vec<&'a SurchargeZone>,
    /// Lines per direction: x, y, x + y, x - y. Sorted by `at`.
    lines: [Vec<Line>; 4],
    window: BBox,
    goals: FxMap<(i64, i64), Vec<(u32, u8)>>,
    /// The start points with their layers and directions.
    starts: FxMap<(i64, i64), Vec<(u32, u8)>>,
    goal_list: Vec<Anchor>,
    via_checked: FxMap<(i64, i64, u8, u8), Option<ViaStep>>,
    /// The path must not cost more than this.
    pub(super) ceiling: u64,
}

/// May a track that runs in direction `dir` end at a point with the exit
/// directions `dirs`?
pub(super) fn arrives(dirs: u8, dir: u8) -> bool {
    dirs == ANY || (dir != NO_DIR && dirs & 1 << ((dir + 4) % 8) != 0)
}

/// The direction `k` and the two diagonals next to it as a bit mask.
pub(super) fn exit_dirs(k: u8) -> u8 {
    1 << k | 1 << ((k + 1) % 8) | 1 << ((k + 7) % 8)
}

/// Direction from `a` to `b` as index into `DIRS`.
pub(super) fn direction(a: Pt, b: Pt) -> u8 {
    let d = ((b.x - a.x).signum(), (b.y - a.y).signum());
    DIRS.iter()
        .position(|&k| k == d)
        .map_or(NO_DIR, |k| k as u8)
}

pub(super) fn octile(a: Pt, b: Pt) -> u64 {
    let (dx, dy) = ((a.x - b.x).unsigned_abs(), (a.y - b.y).unsigned_abs());
    let (long, short) = (dx.max(dy), dx.min(dy));
    long - short + short * 14_142 / 10_000
}

impl<'a> Search<'a> {
    /// `local`: how far around an obstacle its lines form nodes.
    ///
    /// @relation(RK-010, scope=function)
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        map: &'a ObstacleMap,
        costs: &'a SearchCosts,
        rules: NetRules,
        sources: &[Anchor],
        goals: &[Anchor],
        areas: Vec<&'a TargetZone>,
        window: BBox,
        allow_via: bool,
        local: i64,
    ) -> Search<'a> {
        let mut lines: [Vec<Line>; 4] = Default::default();
        for (id, obstacle) in map.obstacles.iter().enumerate() {
            if map.quiet.contains(&(id as u32)) || obstacle.layers == 0 {
                continue;
            }
            // With vias the lines on which a via just about has room count
            // too. Otherwise the search would find no place in tight
            // situations.
            let via = if allow_via {
                map.via_reach(obstacle, &rules)
            } else {
                None
            };
            // Per width of the track on the layers of the obstacle lines of
            // their own (RK-040).
            let mut reaches: Vec<i64> = (0..MAX_LAYERS)
                .filter(|&l| obstacle.layers & 1 << l != 0)
                .filter_map(|l| map.track_reach(obstacle, &rules, l))
                .chain(via)
                .collect();
            reaches.sort_unstable();
            reaches.dedup();
            for d in reaches {
                let oct = obstacle.oct.inflated(d);
                if !oct.bbox().intersects(&window) {
                    continue;
                }
                let active = oct.bbox().expanded(local);
                for (i, set) in lines.iter_mut().enumerate() {
                    set.push(Line {
                        at: oct.lo[i],
                        active,
                    });
                    set.push(Line {
                        at: oct.hi[i],
                        active,
                    });
                }
            }
        }
        // Lines lead around a zone with a surcharge so that the search also
        // knows the way around the outside.
        let costly: Vec<&SurchargeZone> = map
            .foreign_zones(rules.net)
            .filter(|zone| zone.polygon.bbox().intersects(&window))
            .collect();
        for zone in &costly {
            let half = rules.half(zone.layer);
            if let Some(oct) = polygon_oct(&zone.polygon.outline()) {
                let oct = oct.inflated(MARGIN + half);
                let active = oct.bbox().expanded(local);
                for (i, set) in lines.iter_mut().enumerate() {
                    for at in [oct.lo[i], oct.hi[i]] {
                        set.push(Line { at, active });
                    }
                }
            }
        }
        for anchor in sources.iter().chain(goals) {
            // In front of a point with a fixed exit lies a second point at
            // which the track can turn as soon as it has left the pad
            // (RK-010).
            let turn = (0..8)
                .find(|&k| anchor.dirs != ANY && anchor.dirs == exit_dirs(k))
                .map(|k| {
                    let (dx, dy) = DIRS[k as usize];
                    let t = 2 * rules.widest(anchor.layers);
                    Pt::new(anchor.at.x + dx * t, anchor.at.y + dy * t)
                });
            for at in std::iter::once(anchor.at).chain(turn) {
                let c = coords(at);
                for (i, set) in lines.iter_mut().enumerate() {
                    set.push(Line {
                        at: c[i],
                        active: EVERYWHERE,
                    });
                }
            }
        }
        for set in &mut lines {
            set.sort_unstable_by_key(|l| (l.at, l.active.min.x, l.active.min.y));
        }
        let mut goal_map: FxMap<(i64, i64), Vec<(u32, u8)>> = FxMap::default();
        for goal in goals {
            goal_map
                .entry((goal.at.x, goal.at.y))
                .or_default()
                .push((goal.layers, goal.dirs));
        }
        let mut starts: FxMap<(i64, i64), Vec<(u32, u8)>> = FxMap::default();
        for source in sources {
            starts
                .entry((source.at.x, source.at.y))
                .or_default()
                .push((source.layers, source.dirs));
        }
        Search {
            costs,
            map,
            rules,
            lines,
            window,
            areas,
            costly,
            goals: goal_map,
            starts,
            goal_list: goals.to_vec(),
            via_checked: FxMap::default(),
            ceiling: u64::MAX,
        }
    }

    /// When shoving: what it costs that the segment (or without a layer the
    /// via) displaces foreign copper.
    fn ghost_cost(&self, layer: Option<usize>, via_layers: u32, a: Pt, b: Pt) -> u64 {
        if self.map.give_way.ghost.is_none() {
            return 0;
        }
        let mut hits = Vec::new();
        self.map
            .soft_hits(&self.rules, layer, via_layers, a, b, &mut hits);
        let Some(ghost) = self.map.give_way.ghost else {
            return 0;
        };
        hits.iter()
            .map(|&unit| {
                let net = self.map.units[unit as usize].net;
                if self.map.give_way.priority.contains(&net) {
                    ghost.dear
                } else {
                    ghost.cost
                }
            })
            .fold(0, u64::saturating_add)
    }

    fn heuristic(&self, p: Pt, layer: usize) -> u64 {
        let bit = 1u32 << layer;
        let via = self.costs.via_cost;
        let points = self
            .goal_list
            .iter()
            .map(|g| octile(p, g.at) + if g.layers & bit == 0 { via } else { 0 });
        // Up to a zone at least the way up to its rectangle.
        let areas = self.areas.iter().map(|a| {
            let b = a.polygon.bbox();
            let nearest = Pt::new(p.x.clamp(b.min.x, b.max.x), p.y.clamp(b.min.y, b.max.y));
            octile(p, nearest) + if a.layer == layer { 0 } else { via }
        });
        points.chain(areas).min().unwrap_or(0)
    }

    /// The first step before `t` after which the path from `p` in direction
    /// `(dx, dy)` lies completely in a zone of the net.
    fn entry(&self, p: Pt, layer: usize, dx: i64, dy: i64, t: i64) -> Option<i64> {
        let r = self.rules.width(layer) / 2;
        let inset = r + 2 * MARGIN;
        self.areas
            .iter()
            .filter(|a| a.layer == layer)
            .filter_map(|a| {
                let b = a.polygon.bbox();
                let q = Pt::new(p.x + dx * t, p.y + dy * t);
                if !b.intersects(&BBox::of_points([p, q])?) {
                    return None;
                }
                std::iter::once(0)
                    .chain(a.polygon.crossings(p, dx, dy, t))
                    .map(|s| s + inset)
                    .find(|&s| s < t && a.holds(Pt::new(p.x + dx * s, p.y + dy * s), r))
            })
            .min()
    }

    fn at_goal(&self, p: Pt, layer: usize, dir: u8) -> bool {
        if let Some(goals) = self.goals.get(&(p.x, p.y)) {
            if goals
                .iter()
                .any(|&(layers, dirs)| layers & 1 << layer != 0 && arrives(dirs, dir))
            {
                return true;
            }
        }
        let r = self.rules.width(layer) / 2;
        self.areas.iter().any(|a| a.layer == layer && a.holds(p, r))
    }

    /// Does the point lie on a line of direction `i`?
    fn on_line(&self, i: usize, value: i64) -> bool {
        let set = &self.lines[i];
        let start = set.partition_point(|l| l.at < value);
        set.get(start).is_some_and(|l| l.at == value)
    }

    /// Steps from `p` in direction `(dx, dy)` up to the next line that
    /// crosses the path and forms nodes there.
    fn next_step(&self, p: Pt, dx: i64, dy: i64) -> Option<i64> {
        let c = coords(p);
        let rate = [dx, dy, dx + dy, dx - dy];
        let mut best: Option<i64> = None;
        for i in 0..4 {
            let r = rate[i];
            if r == 0 {
                continue;
            }
            let set = &self.lines[i];
            let step = r.abs();
            let check = |line: &Line, best: &mut Option<i64>| -> bool {
                let distance = (line.at - c[i]).abs();
                if best.is_some_and(|b| distance >= b * step) {
                    return false;
                }
                if distance % step == 0 {
                    let t = distance / step;
                    if line.active.contains(Pt::new(p.x + dx * t, p.y + dy * t)) {
                        *best = Some(t);
                        return false;
                    }
                }
                true
            };
            if r > 0 {
                let start = set.partition_point(|l| l.at <= c[i]);
                for line in &set[start..] {
                    if !check(line, &mut best) {
                        break;
                    }
                }
            } else {
                let end = set.partition_point(|l| l.at < c[i]);
                for line in set[..end].iter().rev() {
                    if !check(line, &mut best) {
                        break;
                    }
                }
            }
        }
        best
    }

    /// Cost of the cheapest via from one layer to the other at this place,
    /// `None` if none fits.
    fn via_step(&mut self, p: Pt, from: usize, to: usize) -> Option<ViaStep> {
        let key = (p.x, p.y, from.min(to) as u8, from.max(to) as u8);
        if let Some(&known) = self.via_checked.get(&key) {
            return known;
        }
        let step = self
            .map
            .via_choice(&self.rules, &self.costs.via_costs, p, from, to)
            .map(|(spec, layers, cost)| ViaStep {
                cost,
                layers,
                drill: spec.drill,
            });
        self.via_checked.insert(key, step);
        step
    }

    /// All vias of the path keep the hole-to-hole clearance among each other
    /// (RK-023).
    ///
    /// @relation(RK-023, scope=function)
    fn holes_apart(&mut self, path: &[(Pt, usize)]) -> bool {
        let mut vias: Vec<(Pt, i64)> = Vec::new();
        for pair in path.windows(2) {
            let ((a, la), (_, lb)) = (pair[0], pair[1]);
            if la == lb {
                continue;
            }
            let drill = self
                .via_step(a, la, lb)
                .map_or(self.rules.via_drill, |via| via.drill);
            for &(at, other) in &vias {
                let reach =
                    (self.map.hole_to_hole + MARGIN + (drill + 1) / 2 + (other + 1) / 2) as i128;
                let (dx, dy) = ((at.x - a.x) as i128, (at.y - a.y) as i128);
                if dx * dx + dy * dy < reach * reach {
                    return false;
                }
            }
            vias.push((a, drill));
        }
        true
    }

    /// The cheapest path from one of the start points to a target, as a
    /// sequence of points with layer. `None` if there is none or the search
    /// gets too large.
    ///
    /// @relation(RK-010, scope=function)
    pub(super) fn run(
        &mut self,
        sources: &[Anchor],
        allow_via: bool,
        budget: usize,
        stop: &dyn Fn() -> bool,
    ) -> Outcome {
        let layer_count = self.map.layer_count;
        let mut nodes: FxMap<Key, Node> = FxMap::default();
        let mut heap: BinaryHeap<Reverse<(u64, u64, Key)>> = BinaryHeap::new();
        for source in sources {
            for layer in 0..layer_count {
                if source.layers & 1 << layer == 0 {
                    continue;
                }
                let k = key(source.at, layer, NO_DIR);
                nodes.insert(
                    k,
                    Node {
                        cost: 0,
                        parent: k,
                        closed: false,
                        via: None,
                    },
                );
                heap.push(Reverse((self.heuristic(source.at, layer), u64::MAX, k)));
            }
        }
        let mut expanded = 0;
        while let Some(Reverse((estimate, _, current))) = heap.pop() {
            // The path must not get more expensive, and none gets cheaper from
            // here on.
            if estimate > self.ceiling {
                return Outcome::Blocked;
            }
            let node = nodes.get_mut(&current).expect("the node is known");
            if node.closed {
                continue;
            }
            node.closed = true;
            let cost = node.cost;
            let last_via = node.via;
            let p = Pt::new(current.0, current.1);
            let layer = (current.2 >> 4) as usize;
            let by_via = (current.2 & 15) as u8 == VIA_DIR;
            let dir = if by_via {
                NO_DIR
            } else {
                (current.2 & 15) as u8
            };

            if cost > 0 && self.at_goal(p, layer, dir) {
                let mut path = vec![(p, layer)];
                let mut at = current;
                loop {
                    let parent = nodes[&at].parent;
                    if parent == at {
                        break;
                    }
                    at = parent;
                    path.push((Pt::new(at.0, at.1), (at.2 >> 4) as usize));
                }
                path.reverse();
                // Vias of the path further back keep the clearance of the
                // drill holes too, otherwise this arrival does not count.
                if !self.holes_apart(&path) {
                    continue;
                }
                return Outcome::Found(path);
            }
            expanded += 1;
            if expanded > budget {
                return Outcome::Limit;
            }
            if expanded % STOP_CHECK == 0 && stop() {
                return Outcome::Stopped;
            }

            let c = coords(p);
            // Two vias of the same path keep the hole-to-hole clearance
            // (RK-023): the search does not know the earlier one as an
            // obstacle yet, therefore every node remembers the last via.
            let hole_gap = self.map.hole_to_hole + MARGIN;
            let near_own_via = |drill: i64| {
                last_via.is_some_and(|(x, y, other)| {
                    let reach = (hole_gap + (drill + 1) / 2 + (other + 1) / 2) as i128;
                    let (dx, dy) = ((x - p.x) as i128, (y - p.y) as i128);
                    dx * dx + dy * dy < reach * reach
                })
            };
            let step_via = std::cell::Cell::new(last_via);
            let mut relax = |this: &Self, next: Key, q: Pt, l: usize, total: u64| {
                let better = nodes.get(&next).is_none_or(|n| total < n.cost);
                if better {
                    nodes.insert(
                        next,
                        Node {
                            cost: total,
                            parent: current,
                            closed: false,
                            via: step_via.get(),
                        },
                    );
                    heap.push(Reverse((
                        total + this.heuristic(q, l),
                        u64::MAX - total,
                        next,
                    )));
                }
            };
            // At the start the directions of the anchor point apply (RK-010).
            let leave = match (cost, self.starts.get(&(p.x, p.y))) {
                (0, Some(starts)) => {
                    let here = starts
                        .iter()
                        .filter(|&&(layers, _)| layers & 1 << layer != 0)
                        .fold(0, |mask, &(_, dirs)| mask | dirs);
                    // A layer change at the start leads to a layer for which
                    // the point specifies nothing.
                    if here == 0 {
                        ANY
                    } else {
                        here
                    }
                }
                _ => ANY,
            };
            for (k, &(dx, dy)) in DIRS.iter().enumerate() {
                if leave & 1 << k == 0 {
                    continue;
                }
                let per = self.costs.rate[layer][k];
                if per == 0 || (k % 2 == 1 && self.rules.angles == Angles::Right) {
                    continue;
                }
                let bend = if dir == NO_DIR {
                    0
                } else {
                    let diff = (k as u8 + 8 - dir) % 8;
                    match diff.min(8 - diff) {
                        0 => 0,
                        1 => BEND_45,
                        2 => BEND_90,
                        _ => continue,
                    }
                };
                let rate = [dx, dy, dx + dy, dx - dy];
                // Run only along a line on which the point lies.
                let along = (0..4)
                    .find(|&i| rate[i] == 0)
                    .expect("one direction stays constant");
                if !self.on_line(along, c[along]) {
                    continue;
                }
                let Some(t) = self.next_step(p, dx, dy) else {
                    continue;
                };
                let q = Pt::new(p.x + dx * t, p.y + dy * t);
                let length = |steps: i64| {
                    let plain = steps as u64 * per / 10_000;
                    let to = Pt::new(p.x + dx * steps, p.y + dy * steps);
                    let half = self.rules.half(layer);
                    plain
                        + self.map.zone_extra(&self.costly, half, layer, p, to, plain)
                        + self.ghost_cost(Some(layer), 0, p, to)
                };
                // On the way into a zone of the net: there the path may end.
                if let Some(s) = self.entry(p, layer, dx, dy, t) {
                    let e = Pt::new(p.x + dx * s, p.y + dy * s);
                    if self.window.contains(e) && !self.map.track_blocked(&self.rules, layer, p, e)
                    {
                        relax(
                            self,
                            key(e, layer, k as u8),
                            e,
                            layer,
                            cost + length(s) + bend,
                        );
                    }
                }
                if !self.window.contains(q) || self.map.track_blocked(&self.rules, layer, p, q) {
                    continue;
                }
                relax(
                    self,
                    key(q, layer, k as u8),
                    q,
                    layer,
                    cost + length(t) + bend,
                );
            }
            let free = leave == ANY || self.map.via_in_pad;
            if allow_via && layer_count > 1 && free && !by_via {
                for other in 0..layer_count {
                    if other == layer {
                        continue;
                    }
                    let Some(via) = self.via_step(p, layer, other) else {
                        continue;
                    };
                    if near_own_via(via.drill) {
                        continue;
                    }
                    // Only what lies on the layers of the via is displaced.
                    let ghost = self.ghost_cost(None, via.layers, p, p);
                    step_via.set(Some((p.x, p.y, via.drill)));
                    relax(
                        self,
                        key(p, other, VIA_DIR),
                        p,
                        other,
                        cost + via.cost + ghost,
                    );
                    step_via.set(last_via);
                }
            }
        }
        Outcome::Blocked
    }
}
