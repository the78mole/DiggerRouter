//! The obstacles of the board in the search grid (`ObstacleMap`) and the pieces
//! that can give way when shoving and ripping up (`CopperUnit`, `ShoveSearch`).
//!
//! @relation(RK-001, RK-005, scope=file)

use super::net_rules::{NetRules, ViaSpec};
use super::oct::{coords, octilinear, Oct};
use super::range_mask;
use super::result::ViaKind;
use super::{MARGIN, NO_NET};
use digger_board::geom::{BBox, Polygon, Pt};
use std::collections::{BTreeSet, HashMap};
use std::hash::{BuildHasherDefault, Hasher};

/// Edge length of the cells of the search grid for obstacles.
const CELL: i64 = 1_000_000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ObstacleKind {
    Copper,
    /// Copper of an SMD pad: the own net places no via here (RK-016).
    ///
    /// @relation(RK-016, scope=function)
    SmdPad,
    Edge,
    Hole,
    /// Keepout area (RK-030), for tracks, vias or both. It applies to every
    /// net and without clearance: nothing may reach into it.
    ///
    /// @relation(RK-030, scope=function)
    Keepout {
        tracks: bool,
        vias: bool,
    },
    /// Copper zone that the user has declared an obstacle (RK-033). It
    /// applies to foreign nets and without clearance, like a keepout area.
    ///
    /// @relation(RK-033, scope=function)
    ZoneObstacle,
}

/// Island of a foreign copper zone in which tracks cost more (RK-033).
///
/// @relation(RK-033, scope=function)
pub(super) struct SurchargeZone {
    pub(super) polygon: Polygon,
    pub(super) layer: usize,
    pub(super) net: u32,
    /// Surcharge on the length in hundredths.
    pub(super) extra: u64,
}

/// At these intervals the search checks whether a segment lies in a zone.
const ZONE_SAMPLE: i64 = 250_000;

pub(super) struct Obstacle {
    pub(super) oct: Oct,
    /// Layers as a bit mask.
    pub(super) layers: u32,
    pub(super) net: u32,
    /// Clearance of the pad or of its component of its own (RK-074), 0
    /// without.
    pub(super) own: i64,
    pub(super) kind: ObstacleKind,
}

#[derive(Default)]
pub(super) struct Fx(u64);

impl Hasher for Fx {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(b as u64);
        }
    }
    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0c95);
    }
    fn write_i64(&mut self, v: i64) {
        self.write_u64(v as u64);
    }
    fn write_u16(&mut self, v: u16) {
        self.write_u64(v as u64);
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

pub(super) type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<Fx>>;

pub(super) struct ObstacleMap {
    pub(super) obstacles: Vec<Obstacle>,
    pub(super) grid: FxMap<(i64, i64), Vec<u32>>,
    /// Largest distance by which an obstacle is ever enlarged.
    pub(super) reach: i64,
    /// Clearance of the net class per net.
    pub(super) clearance: Vec<i64>,
    pub(super) min_clearance: i64,
    pub(super) edge_clearance: i64,
    pub(super) hole_clearance: i64,
    pub(super) hole_to_hole: i64,
    pub(super) layer_count: usize,
    pub(super) bounds: Option<BBox>,
    /// Vias may sit in SMD pads of the own net (RK-016).
    ///
    /// @relation(RK-016, scope=function)
    pub(super) via_in_pad: bool,
    /// Obstacles that give the search no lines.
    pub(super) quiet: std::collections::BTreeSet<u32>,
    /// Zones with a surcharge for foreign tracks (RK-033).
    ///
    /// @relation(RK-033, scope=function)
    pub(super) costly: Vec<SurchargeZone>,
    /// Per obstacle the piece of copper it belongs to, or `NO_UNIT`.
    pub(super) unit_of: Vec<u32>,
    /// The piece that new obstacles belong to.
    pub(super) current: u32,
    /// Tracks and vias that can be taken out as a whole.
    pub(super) units: Vec<CopperUnit>,
    /// Which copper may give way to the search (RK-054).
    ///
    /// @relation(RK-054, scope=function)
    pub(super) give_way: GiveWayRules,
}

/// Which copper may give way when shoving and ripping up: obstacles the
/// search may pass through at a price.
#[derive(Default)]
pub(super) struct GiveWayRules {
    /// The search passes through movable copper (RK-054).
    ///
    /// @relation(RK-054, scope=function)
    pub(super) ghost: Option<ShoveSearch>,
    /// Nets that shoving is working on right now: their copper stays.
    pub(super) busy: Vec<u32>,
    /// Pairs (net, foreign net): the first may no longer rip up the copper of
    /// the second (RK-053).
    ///
    /// @relation(RK-053, scope=function)
    pub(super) banned: BTreeSet<(u32, u32)>,
    /// Nets with priority: ripping up their copper costs more (RK-042).
    ///
    /// @relation(RK-042, scope=function)
    pub(super) priority: BTreeSet<u32>,
    /// Nets that stay in place when shoving (RTE-031): also with what the run
    /// relays for them.
    pub(super) held: BTreeSet<u32>,
}

/// No piece: the obstacle cannot be taken out.
pub(super) const NO_UNIT: u32 = u32::MAX;

/// What a piece of foreign copper costs that the search passes through when
/// shoving: as much as this detour.
pub(super) const SHOVE_COST: u64 = 3_000_000;

/// What it costs in the first pass to rip up a piece of copper of another
/// net, as the length of a track. Every pass adds this much (RK-052).
///
/// @relation(RK-052, scope=function)
pub(super) const RIP_COST: u64 = 2_000_000;

/// Default for ripping up a piece of a net with priority (RK-042): fifty
/// times as much, that is only when the detour would get very long.
///
/// @relation(RK-042, scope=function)
pub(super) const PRIORITY_RIP_COST: u64 = 50 * RIP_COST;

/// The cost of ripping up a piece in the named pass.
pub(super) fn rip_cost(pass: u32) -> u64 {
    RIP_COST * pass.max(1) as u64
}

/// Where a piece of copper comes from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum UnitOrigin {
    /// Track of the board, as index.
    Track(usize),
    /// Via of the board, as index.
    Via(usize),
    /// Laid by the core: its tracks and vias in the result, from and to.
    New {
        tracks: (usize, usize),
        vias: (usize, usize),
    },
}

/// A track or a via of the board or a connection that the core has laid.
pub(super) struct CopperUnit {
    pub(super) net: u32,
    pub(super) origin: UnitOrigin,
    /// Its obstacles, from and to.
    obstacles: (usize, usize),
    /// The user has locked it (RTE-035).
    ///
    /// @relation(RTE-035, scope=function)
    pub(super) locked: bool,
    /// It must not be moved (RK-055).
    ///
    /// @relation(RK-055, scope=function)
    pub(super) fixed: bool,
    /// Taken out: the layers of its obstacles for putting it back.
    pub(super) gone: Option<Vec<u32>>,
    /// Pieces that copper zones have recorded of it.
    pub(super) pieces: Vec<(Pt, Pt)>,
}

/// The search when shoving.
#[derive(Clone, Copy)]
pub(super) struct ShoveSearch {
    /// Pieces from this number on stay: they have only just been created.
    pub(super) floor: usize,
    /// Locked copper counts as movable too.
    pub(super) locked: bool,
    /// What it costs to displace a piece, as the length of a track.
    pub(super) cost: u64,
    /// The same for a piece of a net with priority (RK-042).
    ///
    /// @relation(RK-042, scope=function)
    pub(super) dear: u64,
}

impl ObstacleMap {
    /// Can the piece be shoved aside for a connection with `p`?
    fn soft(&self, unit: u32, p: &NetRules) -> bool {
        let Some(ghost) = self.give_way.ghost else {
            return false;
        };
        if unit == NO_UNIT || unit as usize >= ghost.floor {
            return false;
        }
        let unit = &self.units[unit as usize];
        unit.net != p.net
            && unit.net != NO_NET
            && !unit.fixed
            && (!unit.locked || ghost.locked)
            && !self.give_way.busy.contains(&unit.net)
            && !self.give_way.banned.contains(&(p.net, unit.net))
    }

    /// Begins a piece: what is added up to `end_unit` belongs to it.
    pub(super) fn begin_unit(&mut self, net: u32, origin: UnitOrigin) -> usize {
        self.units.push(CopperUnit {
            net,
            origin,
            obstacles: (self.obstacles.len(), self.obstacles.len()),
            locked: false,
            fixed: self.give_way.held.contains(&net),
            gone: None,
            pieces: Vec::new(),
        });
        self.current = self.units.len() as u32 - 1;
        self.units.len() - 1
    }

    pub(super) fn end_unit(&mut self) {
        if let Some(unit) = self.units.get_mut(self.current as usize) {
            unit.obstacles.1 = self.obstacles.len();
        }
        self.current = NO_UNIT;
    }

    /// Takes out a piece: its obstacles no longer lie on any layer.
    pub(super) fn take(&mut self, unit: usize) {
        let (from, to) = self.units[unit].obstacles;
        let layers = self.obstacles[from..to]
            .iter_mut()
            .map(|o| std::mem::take(&mut o.layers))
            .collect();
        self.units[unit].gone = Some(layers);
    }

    /// Puts back a piece that was taken out.
    pub(super) fn put_back(&mut self, unit: usize) {
        let (from, to) = self.units[unit].obstacles;
        if let Some(layers) = self.units[unit].gone.take() {
            for (obstacle, layers) in self.obstacles[from..to].iter_mut().zip(layers) {
                obstacle.layers = layers;
            }
        }
    }

    /// The movable pieces that a track from `a` to `b` on the layer or
    /// (without a layer) a via at `a` would displace.
    pub(super) fn soft_hits(
        &self,
        p: &NetRules,
        layer: Option<usize>,
        via_layers: u32,
        a: Pt,
        b: Pt,
        out: &mut Vec<u32>,
    ) {
        let n = (b.x - a.x).abs().max((b.y - a.y).abs());
        let (dx, dy) = ((b.x - a.x).signum(), (b.y - a.y).signum());
        let rate = [dx, dy, dx + dy, dx - dy];
        let c = coords(a);
        let straight = octilinear(a, b);
        let bbox = BBox::of_points([a, b]).expect("two points");
        for cell in self.cells(bbox) {
            for &id in cell {
                let unit = self.unit_of[id as usize];
                if !self.soft(unit, p) || out.contains(&unit) {
                    continue;
                }
                let obstacle = &self.obstacles[id as usize];
                let hit = match layer {
                    Some(layer) => {
                        obstacle.layers & 1 << layer != 0
                            && self.track_reach(obstacle, p, layer).is_some_and(|d| {
                                let oct = obstacle.oct.inflated(d);
                                if straight {
                                    oct.hit_by(c, rate, n)
                                } else {
                                    oct.crossed_by(a, b)
                                }
                            })
                    }
                    // A via hits only what lies on its layers.
                    None => {
                        obstacle.layers & via_layers != 0
                            && self
                                .via_reach(obstacle, p)
                                .is_some_and(|d| obstacle.oct.inflated(d).contains(c))
                    }
                };
                if hit {
                    out.push(unit);
                }
            }
        }
    }

    pub(super) fn add(&mut self, obstacle: Obstacle) {
        let id = self.obstacles.len() as u32;
        let wide = obstacle.oct.inflated(self.reach);
        let bbox = wide.bbox();
        self.bounds = Some(match self.bounds {
            Some(bounds) => bounds.union(bbox),
            None => bbox,
        });
        for cy in bbox.min.y.div_euclid(CELL)..=bbox.max.y.div_euclid(CELL) {
            for cx in bbox.min.x.div_euclid(CELL)..=bbox.max.x.div_euclid(CELL) {
                // Cells that the octagon only grazes with its hull stay empty.
                let (x0, y0) = (cx * CELL, cy * CELL);
                let (x1, y1) = (x0 + CELL, y0 + CELL);
                if x1 + y1 < wide.lo[2]
                    || x0 + y0 > wide.hi[2]
                    || x1 - y0 < wide.lo[3]
                    || x0 - y1 > wide.hi[3]
                {
                    continue;
                }
                self.grid.entry((cx, cy)).or_default().push(id);
            }
        }
        self.obstacles.push(obstacle);
        self.unit_of.push(self.current);
    }

    /// Like `add`, but without lines of its own for the search. A slanted
    /// track falls into many short pieces. If each of them formed lines, the
    /// search would grow many times over without finding better paths.
    pub(super) fn add_quiet(&mut self, obstacle: Obstacle) {
        self.quiet.insert(self.obstacles.len() as u32);
        self.add(obstacle);
    }

    /// Takes out again all obstacles from the number `len` on.
    pub(super) fn truncate(&mut self, len: usize) {
        for ids in self.grid.values_mut() {
            while ids.last().is_some_and(|&id| id as usize >= len) {
                ids.pop();
            }
        }
        self.obstacles.truncate(len);
        self.unit_of.truncate(len);
        while self.units.last().is_some_and(|unit| {
            matches!(unit.origin, UnitOrigin::New { .. }) && unit.obstacles.0 >= len
        }) {
            self.units.pop();
        }
        self.quiet.retain(|&id| (id as usize) < len);
    }

    fn clearance_to(&self, obstacle: &Obstacle, p: &NetRules) -> i64 {
        let other = if obstacle.net == NO_NET {
            0
        } else {
            self.clearance[obstacle.net as usize]
        };
        // In KiCad the clearance of a pad of its own applies instead of that
        // of the net classes. The largest of the three is enough for both
        // cases.
        p.clearance
            .max(other)
            .max(obstacle.own)
            .max(self.min_clearance)
            + MARGIN
    }

    /// Distance that the centre line of a track has to keep from the obstacle.
    pub(super) fn track_reach(
        &self,
        obstacle: &Obstacle,
        p: &NetRules,
        layer: usize,
    ) -> Option<i64> {
        let half = p.half(layer);
        match obstacle.kind {
            ObstacleKind::Copper | ObstacleKind::SmdPad => {
                (obstacle.net != p.net).then(|| self.clearance_to(obstacle, p) + half)
            }
            ObstacleKind::Edge => Some(self.edge_clearance + MARGIN + half),
            ObstacleKind::Hole => {
                (obstacle.net != p.net).then(|| self.hole_clearance + MARGIN + half)
            }
            ObstacleKind::Keepout { tracks, .. } => tracks.then_some(MARGIN + half),
            ObstacleKind::ZoneObstacle => (obstacle.net != p.net).then_some(MARGIN + half),
        }
    }

    /// Distance that the centre of a via has to keep from the obstacle.
    ///
    /// @relation(RK-023, scope=function)
    pub(super) fn via_reach(&self, obstacle: &Obstacle, p: &NetRules) -> Option<i64> {
        let half = p.via_diameter / 2 + p.via_diameter % 2;
        match obstacle.kind {
            ObstacleKind::Copper => {
                (obstacle.net != p.net).then(|| self.clearance_to(obstacle, p) + half)
            }
            ObstacleKind::SmdPad if obstacle.net == p.net => (!self.via_in_pad).then_some(half),
            ObstacleKind::SmdPad => Some(self.clearance_to(obstacle, p) + half),
            ObstacleKind::Edge => Some(self.edge_clearance + MARGIN + half),
            ObstacleKind::Hole => {
                // Hole to hole applies in the own net too (RK-023).
                let holes = self.hole_to_hole + MARGIN + p.via_drill / 2 + p.via_drill % 2;
                Some(if obstacle.net == p.net {
                    holes
                } else {
                    holes.max(self.hole_clearance + MARGIN + half)
                })
            }
            ObstacleKind::Keepout { vias, .. } => vias.then_some(MARGIN + half),
            ObstacleKind::ZoneObstacle => (obstacle.net != p.net).then_some(MARGIN + half),
        }
    }

    fn cells(&self, bbox: BBox) -> impl Iterator<Item = &Vec<u32>> + '_ {
        let ys = bbox.min.y.div_euclid(CELL)..=bbox.max.y.div_euclid(CELL);
        ys.flat_map(move |cy| {
            let xs = bbox.min.x.div_euclid(CELL)..=bbox.max.x.div_euclid(CELL);
            xs.filter_map(move |cx| self.grid.get(&(cx, cy)))
        })
    }

    /// The islands of foreign copper zones with a surcharge, from the point
    /// of view of the net.
    pub(super) fn foreign_zones(&self, net: u32) -> impl Iterator<Item = &SurchargeZone> + '_ {
        self.costly.iter().filter(move |zone| zone.net != net)
    }

    /// Does `hits` hit one of the obstacles in the rectangle `bbox` on the
    /// layers `layers`? Copper that is giving way to the net right now does
    /// not count.
    fn any_obstacle(
        &self,
        p: &NetRules,
        bbox: BBox,
        layers: u32,
        mut hits: impl FnMut(&Obstacle) -> bool,
    ) -> bool {
        for cell in self.cells(bbox) {
            for &id in cell {
                let obstacle = &self.obstacles[id as usize];
                // Copper taken out no longer lies on any layer.
                if obstacle.layers & layers == 0 {
                    continue;
                }
                if self.give_way.ghost.is_some() && self.soft(self.unit_of[id as usize], p) {
                    continue;
                }
                if hits(obstacle) {
                    return true;
                }
            }
        }
        false
    }

    pub(super) fn track_blocked(&self, p: &NetRules, layer: usize, a: Pt, b: Pt) -> bool {
        let n = (b.x - a.x).abs().max((b.y - a.y).abs());
        let (dx, dy) = ((b.x - a.x).signum(), (b.y - a.y).signum());
        let rate = [dx, dy, dx + dy, dx - dy];
        let c = coords(a);
        let bbox = BBox::of_points([a, b]).expect("two points");
        self.any_obstacle(p, bbox, 1u32 << layer, |obstacle| {
            self.track_reach(obstacle, p, layer)
                .is_some_and(|d| obstacle.oct.inflated(d).hit_by(c, rate, n))
        })
    }

    /// Surcharge for the segment from `a` to `b` in foreign copper zones, in
    /// hundredths of its length times `steps` (RK-033). For it the segment is
    /// sampled at intervals. If only the edge of the track with the half
    /// width `half` grazes the zone, that counts like a piece in it.
    ///
    /// @relation(RK-033, scope=function)
    pub(super) fn zone_extra(
        &self,
        costly: &[&SurchargeZone],
        half: i64,
        layer: usize,
        a: Pt,
        b: Pt,
        steps: u64,
    ) -> u64 {
        if costly.is_empty() {
            return 0;
        }
        let bbox = BBox::of_points([a, b]).expect("two points").expanded(half);
        let n = ((b.x - a.x).abs().max((b.y - a.y).abs()) / ZONE_SAMPLE + 1) as i128;
        let mut sum = 0u128;
        for zone in costly {
            if zone.layer != layer || !zone.polygon.bbox().intersects(&bbox) {
                continue;
            }
            let hits = (0..n)
                .filter(|&i| {
                    // Centre of the i-th of n equal pieces.
                    let at = |from: i64, to: i64| {
                        (from as i128 + (to - from) as i128 * (2 * i + 1) / (2 * n)) as i64
                    };
                    zone.polygon.contains(Pt::new(at(a.x, b.x), at(a.y, b.y)))
                })
                .count() as u128;
            let hits = match hits {
                0 => u128::from(zone.polygon.near_segment(a, b, half)),
                hits => hits,
            };
            sum += steps as u128 * hits * zone.extra as u128 / n as u128;
        }
        (sum / 100) as u64
    }

    /// Like `track_blocked`, for a segment at any angle.
    pub(super) fn segment_blocked(&self, p: &NetRules, layer: usize, a: Pt, b: Pt) -> bool {
        let bbox = BBox::of_points([a, b]).expect("two points");
        self.any_obstacle(p, bbox, 1u32 << layer, |obstacle| {
            self.track_reach(obstacle, p, layer)
                .is_some_and(|d| obstacle.oct.inflated(d).crossed_by(a, b))
        })
    }

    /// The cheapest via of the net that leads from one layer to the other at
    /// this place (RK-020, RK-022): the type, the layers it occupies, and its
    /// cost. `None` if none fits.
    ///
    /// @relation(RK-020, RK-022, scope=function)
    pub(super) fn via_choice(
        &self,
        p: &NetRules,
        costs: &[u64; 3],
        at: Pt,
        from: usize,
        to: usize,
    ) -> Option<(ViaSpec, u32, u64)> {
        let (lo, hi) = (from.min(to), from.max(to));
        let mut best: Option<(ViaSpec, u32, u64)> = None;
        for spec in p.via_types.iter().flatten() {
            let layers = match spec.kind {
                ViaKind::Through => range_mask(0, self.layer_count.max(1) - 1),
                // Across all layers it is a through via.
                ViaKind::Blind if lo == 0 && hi + 1 >= self.layer_count => continue,
                ViaKind::Blind => range_mask(lo, hi),
                ViaKind::Micro if hi - lo == 1 => range_mask(lo, hi),
                ViaKind::Micro => continue,
            };
            let cost = costs[spec.kind as usize];
            // At equal cost the earlier type stays.
            if best.is_some_and(|(_, _, known)| known <= cost) {
                continue;
            }
            let sized = NetRules {
                via_diameter: spec.diameter,
                via_drill: spec.drill,
                ..*p
            };
            if !self.via_blocked(&sized, at, layers) {
                best = Some((*spec, layers, cost));
            }
        }
        best
    }

    /// The layers that the via of a layer change occupies.
    pub(super) fn via_span(
        &self,
        p: &NetRules,
        costs: &[u64; 3],
        at: Pt,
        from: usize,
        to: usize,
    ) -> u32 {
        self.via_choice(p, costs, at, from, to).map_or(
            range_mask(0, self.layer_count.max(1) - 1),
            |(_, layers, _)| layers,
        )
    }

    /// A via occupies the layers of `layers`, a through via all.
    fn via_blocked(&self, p: &NetRules, at: Pt, layers: u32) -> bool {
        let c = coords(at);
        self.any_obstacle(p, BBox { min: at, max: at }, layers, |obstacle| {
            self.via_reach(obstacle, p)
                .is_some_and(|d| obstacle.oct.inflated(d).contains(c))
        })
    }
}
