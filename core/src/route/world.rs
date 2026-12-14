//! Die Hindernisse der Platine im Suchgitter (`World`) und die Stücke, die
//! beim Schieben und Auflösen weichen können (`Unit`, `Ghost`).
//!
//! @relation(RK-001, RK-005, scope=file)

use super::cost::{Params, ViaSpec};
use super::oct::{coords, octilinear, Oct};
use super::options::ViaKind;
use super::range_mask;
use super::{MARGIN, NO_NET};
use crate::geom::{BBox, Polygon, Pt};
use std::collections::{BTreeSet, HashMap};
use std::hash::{BuildHasherDefault, Hasher};

/// Kantenlänge der Zellen des Suchgitters für Hindernisse.
const CELL: i64 = 1_000_000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Copper,
    /// Kupfer eines SMD-Pads: Das eigene Netz setzt hier kein Via (RK-016).
    ///
    /// @relation(RK-016, scope=function)
    SmdPad,
    Edge,
    Hole,
    /// Sperrfläche (RK-030), für Leiterbahnen, Vias oder beides. Sie gilt
    /// für jedes Netz und ohne Abstand: Nichts darf in sie hineinragen.
    ///
    /// @relation(RK-030, scope=function)
    Keepout {
        tracks: bool,
        vias: bool,
    },
    /// Kupferfläche, die der Nutzer zum Hindernis erklärt hat (RK-033). Sie
    /// gilt für fremde Netze und ohne Abstand, wie eine Sperrfläche.
    ///
    /// @relation(RK-033, scope=function)
    Plane,
}

/// Insel einer fremden Kupferfläche, in der Leiterbahnen mehr kosten (RK-033).
///
/// @relation(RK-033, scope=function)
pub(super) struct Costly {
    pub(super) polygon: Polygon,
    pub(super) layer: usize,
    pub(super) net: u32,
    /// Aufschlag auf die Länge in Hundertsteln.
    pub(super) extra: u64,
}

/// In diesen Abständen prüft die Suche, ob eine Strecke in einer Fläche liegt.
const ZONE_SAMPLE: i64 = 250_000;

pub(super) struct Obstacle {
    pub(super) oct: Oct,
    /// Lagen als Bitmaske.
    pub(super) layers: u32,
    pub(super) net: u32,
    /// Eigener Abstand des Pads oder seines Bauteils (RK-074), 0 ohne.
    pub(super) own: i64,
    pub(super) kind: Kind,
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

pub(super) struct World {
    pub(super) obstacles: Vec<Obstacle>,
    pub(super) grid: FxMap<(i64, i64), Vec<u32>>,
    /// Größter Abstand, um den ein Hindernis je vergrößert wird.
    pub(super) reach: i64,
    /// Abstand der Netzklasse je Netz.
    pub(super) clearance: Vec<i64>,
    pub(super) min_clearance: i64,
    pub(super) edge_clearance: i64,
    pub(super) hole_clearance: i64,
    pub(super) hole_to_hole: i64,
    pub(super) layer_count: usize,
    pub(super) bounds: Option<BBox>,
    /// Vias dürfen in SMD-Pads des eigenen Netzes sitzen (RK-016).
    ///
    /// @relation(RK-016, scope=function)
    pub(super) via_in_pad: bool,
    /// Hindernisse, die der Suche keine Linien geben.
    pub(super) quiet: std::collections::BTreeSet<u32>,
    /// Flächen mit Aufschlag für fremde Leiterbahnen (RK-033).
    ///
    /// @relation(RK-033, scope=function)
    pub(super) costly: Vec<Costly>,
    /// Je Hindernis das Stück Kupfer, zu dem es gehört, oder `NO_UNIT`.
    pub(super) unit_of: Vec<u32>,
    /// Das Stück, zu dem neue Hindernisse gehören.
    pub(super) current: u32,
    /// Leiterbahnen und Vias, die sich als Ganzes herausnehmen lassen.
    pub(super) units: Vec<Unit>,
    /// Die Suche geht durch verschiebbares Kupfer hindurch (RK-054).
    ///
    /// @relation(RK-054, scope=function)
    pub(super) ghost: Option<Ghost>,
    /// Netze, an denen das Schieben gerade arbeitet: Ihr Kupfer bleibt.
    pub(super) busy: Vec<u32>,
    /// Paare (Netz, fremdes Netz): Das erste darf das Kupfer des zweiten
    /// nicht mehr auflösen (RK-053).
    ///
    /// @relation(RK-053, scope=function)
    pub(super) banned: BTreeSet<(u32, u32)>,
    /// Netze mit Vorrang: Ihr Kupfer aufzulösen kostet mehr (RK-042).
    ///
    /// @relation(RK-042, scope=function)
    pub(super) priority: BTreeSet<u32>,
    /// Netze, die beim Schieben liegen bleiben (RTE-031): auch mit dem,
    /// was der Lauf für sie neu verlegt.
    pub(super) held: BTreeSet<u32>,
}

/// Kein Stück: Das Hindernis lässt sich nicht herausnehmen.
pub(super) const NO_UNIT: u32 = u32::MAX;

/// Was ein Stück fremdes Kupfer kostet, durch das die Suche beim Schieben
/// geht: so viel wie dieser Umweg.
pub(super) const SHOVE_COST: u64 = 3_000_000;

/// Was es im ersten Durchgang kostet, ein Stück Kupfer eines anderen Netzes
/// aufzulösen, als Länge einer Leiterbahn. Jeder Durchgang legt so viel
/// darauf (RK-052).
///
/// @relation(RK-052, scope=function)
pub(super) const RIP_COST: u64 = 2_000_000;

/// Vorgabe für das Auflösen eines Stücks eines Netzes mit Vorrang (RK-042):
/// das Fünfzigfache, also erst, wenn der Umweg sehr lang würde.
///
/// @relation(RK-042, scope=function)
pub(super) const PRIORITY_RIP_COST: u64 = 50 * RIP_COST;

/// Die Kosten für das Auflösen eines Stücks im genannten Durchgang.
pub(super) fn rip_cost(pass: u32) -> u64 {
    RIP_COST * pass.max(1) as u64
}

/// Woher ein Stück Kupfer stammt.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Origin {
    /// Leiterbahn der Platine, als Index.
    Track(usize),
    /// Via der Platine, als Index.
    Via(usize),
    /// Vom Kern gelegt: seine Leiterbahnen und Vias im Ergebnis, von und bis.
    New {
        tracks: (usize, usize),
        vias: (usize, usize),
    },
}

/// Eine Leiterbahn oder ein Via der Platine oder eine Verbindung, die der
/// Kern gelegt hat.
pub(super) struct Unit {
    pub(super) net: u32,
    pub(super) origin: Origin,
    /// Seine Hindernisse, von und bis.
    obstacles: (usize, usize),
    /// Der Nutzer hat es gesperrt (RTE-035).
    ///
    /// @relation(RTE-035, scope=function)
    pub(super) locked: bool,
    /// Es darf nicht verschoben werden (RK-055).
    ///
    /// @relation(RK-055, scope=function)
    pub(super) fixed: bool,
    /// Herausgenommen: die Lagen seiner Hindernisse zum Zurücklegen.
    pub(super) gone: Option<Vec<u32>>,
    /// Stücke, die sich Kupferflächen von ihm gemerkt haben.
    pub(super) pieces: Vec<(Pt, Pt)>,
}

/// Die Suche beim Schieben.
#[derive(Clone, Copy)]
pub(super) struct Ghost {
    /// Stücke ab dieser Nummer bleiben: Sie sind eben erst entstanden.
    pub(super) floor: usize,
    /// Auch gesperrtes Kupfer gilt als verschiebbar.
    pub(super) locked: bool,
    /// Was es kostet, ein Stück zu verdrängen, als Länge einer Leiterbahn.
    pub(super) cost: u64,
    /// Dasselbe für ein Stück eines Netzes mit Vorrang (RK-042).
    ///
    /// @relation(RK-042, scope=function)
    pub(super) dear: u64,
}

impl World {
    /// Lässt sich das Stück für eine Verbindung mit `p` beiseite schieben?
    fn soft(&self, unit: u32, p: &Params) -> bool {
        let Some(ghost) = self.ghost else {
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
            && !self.busy.contains(&unit.net)
            && !self.banned.contains(&(p.net, unit.net))
    }

    /// Beginnt ein Stück: Was bis `end_unit` dazukommt, gehört zu ihm.
    pub(super) fn begin_unit(&mut self, net: u32, origin: Origin) -> usize {
        self.units.push(Unit {
            net,
            origin,
            obstacles: (self.obstacles.len(), self.obstacles.len()),
            locked: false,
            fixed: self.held.contains(&net),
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

    /// Nimmt ein Stück heraus: Seine Hindernisse liegen auf keiner Lage mehr.
    pub(super) fn take(&mut self, unit: usize) {
        let (from, to) = self.units[unit].obstacles;
        let layers = self.obstacles[from..to]
            .iter_mut()
            .map(|o| std::mem::take(&mut o.layers))
            .collect();
        self.units[unit].gone = Some(layers);
    }

    /// Legt ein herausgenommenes Stück zurück.
    pub(super) fn put_back(&mut self, unit: usize) {
        let (from, to) = self.units[unit].obstacles;
        if let Some(layers) = self.units[unit].gone.take() {
            for (obstacle, layers) in self.obstacles[from..to].iter_mut().zip(layers) {
                obstacle.layers = layers;
            }
        }
    }

    /// Die verschiebbaren Stücke, die eine Leiterbahn von `a` nach `b` auf
    /// der Lage oder (ohne Lage) ein Via bei `a` verdrängte.
    pub(super) fn soft_hits(
        &self,
        p: &Params,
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
        let bbox = BBox::of_points([a, b]).expect("zwei Punkte");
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
                    // Ein Via trifft nur, was auf seinen Lagen liegt.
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
                // Zellen, die das Achteck nur mit ihrer Hülle streifen, bleiben leer.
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

    /// Wie `add`, aber ohne eigene Linien für die Suche. Eine schräge
    /// Leiterbahn zerfällt in viele kurze Stücke. Bildete jedes davon Linien,
    /// wüchse die Suche um ein Vielfaches, ohne bessere Wege zu finden.
    pub(super) fn add_quiet(&mut self, obstacle: Obstacle) {
        self.quiet.insert(self.obstacles.len() as u32);
        self.add(obstacle);
    }

    /// Nimmt alle Hindernisse ab der Nummer `len` wieder heraus.
    pub(super) fn truncate(&mut self, len: usize) {
        for ids in self.grid.values_mut() {
            while ids.last().is_some_and(|&id| id as usize >= len) {
                ids.pop();
            }
        }
        self.obstacles.truncate(len);
        self.unit_of.truncate(len);
        while self.units.last().is_some_and(|unit| {
            matches!(unit.origin, Origin::New { .. }) && unit.obstacles.0 >= len
        }) {
            self.units.pop();
        }
        self.quiet.retain(|&id| (id as usize) < len);
    }

    fn clearance_to(&self, obstacle: &Obstacle, p: &Params) -> i64 {
        let other = if obstacle.net == NO_NET {
            0
        } else {
            self.clearance[obstacle.net as usize]
        };
        // Der eigene Abstand eines Pads gilt in KiCad statt dem der
        // Netzklassen. Der größte der drei ist für beide Fälle genug.
        p.clearance
            .max(other)
            .max(obstacle.own)
            .max(self.min_clearance)
            + MARGIN
    }

    /// Abstand, den die Mittellinie einer Leiterbahn vom Hindernis halten muss.
    pub(super) fn track_reach(&self, obstacle: &Obstacle, p: &Params, layer: usize) -> Option<i64> {
        let half = p.half(layer);
        match obstacle.kind {
            Kind::Copper | Kind::SmdPad => {
                (obstacle.net != p.net).then(|| self.clearance_to(obstacle, p) + half)
            }
            Kind::Edge => Some(self.edge_clearance + MARGIN + half),
            Kind::Hole => (obstacle.net != p.net).then(|| self.hole_clearance + MARGIN + half),
            Kind::Keepout { tracks, .. } => tracks.then_some(MARGIN + half),
            Kind::Plane => (obstacle.net != p.net).then_some(MARGIN + half),
        }
    }

    /// Abstand, den die Mitte eines Vias vom Hindernis halten muss.
    ///
    /// @relation(RK-023, scope=function)
    pub(super) fn via_reach(&self, obstacle: &Obstacle, p: &Params) -> Option<i64> {
        let half = p.via_diameter / 2 + p.via_diameter % 2;
        match obstacle.kind {
            Kind::Copper => (obstacle.net != p.net).then(|| self.clearance_to(obstacle, p) + half),
            Kind::SmdPad if obstacle.net == p.net => (!self.via_in_pad).then_some(half),
            Kind::SmdPad => Some(self.clearance_to(obstacle, p) + half),
            Kind::Edge => Some(self.edge_clearance + MARGIN + half),
            Kind::Hole => {
                // Bohrung zu Bohrung gilt auch im eigenen Netz (RK-023).
                let holes = self.hole_to_hole + MARGIN + p.via_drill / 2 + p.via_drill % 2;
                Some(if obstacle.net == p.net {
                    holes
                } else {
                    holes.max(self.hole_clearance + MARGIN + half)
                })
            }
            Kind::Keepout { vias, .. } => vias.then_some(MARGIN + half),
            Kind::Plane => (obstacle.net != p.net).then_some(MARGIN + half),
        }
    }

    fn cells(&self, bbox: BBox) -> impl Iterator<Item = &Vec<u32>> + '_ {
        let ys = bbox.min.y.div_euclid(CELL)..=bbox.max.y.div_euclid(CELL);
        ys.flat_map(move |cy| {
            let xs = bbox.min.x.div_euclid(CELL)..=bbox.max.x.div_euclid(CELL);
            xs.filter_map(move |cx| self.grid.get(&(cx, cy)))
        })
    }

    pub(super) fn track_blocked(&self, p: &Params, layer: usize, a: Pt, b: Pt) -> bool {
        let n = (b.x - a.x).abs().max((b.y - a.y).abs());
        let (dx, dy) = ((b.x - a.x).signum(), (b.y - a.y).signum());
        let rate = [dx, dy, dx + dy, dx - dy];
        let c = coords(a);
        let bbox = BBox::of_points([a, b]).expect("zwei Punkte");
        let bit = 1u32 << layer;
        for cell in self.cells(bbox) {
            for &id in cell {
                let obstacle = &self.obstacles[id as usize];
                if obstacle.layers & bit == 0 {
                    continue;
                }
                if self.ghost.is_some() && self.soft(self.unit_of[id as usize], p) {
                    continue;
                }
                if let Some(d) = self.track_reach(obstacle, p, layer) {
                    if obstacle.oct.inflated(d).hit_by(c, rate, n) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Aufschlag für die Strecke von `a` nach `b` in fremden Kupferflächen,
    /// in Hundertsteln ihrer Länge mal `steps` (RK-033). Die Strecke wird
    /// dazu in Abständen abgetastet. Streift nur der Rand der Leiterbahn mit
    /// der halben Breite `half` die Fläche, zählt das wie ein Stück in ihr.
    ///
    /// @relation(RK-033, scope=function)
    pub(super) fn zone_extra(
        &self,
        costly: &[&Costly],
        half: i64,
        layer: usize,
        a: Pt,
        b: Pt,
        steps: u64,
    ) -> u64 {
        if costly.is_empty() {
            return 0;
        }
        let bbox = BBox::of_points([a, b]).expect("zwei Punkte").expanded(half);
        let n = ((b.x - a.x).abs().max((b.y - a.y).abs()) / ZONE_SAMPLE + 1) as i128;
        let mut sum = 0u128;
        for zone in costly {
            if zone.layer != layer || !zone.polygon.bbox().intersects(&bbox) {
                continue;
            }
            let hits = (0..n)
                .filter(|&i| {
                    // Mitte des i-ten von n gleichen Stücken.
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

    /// Wie `track_blocked`, für eine Strecke in beliebigem Winkel.
    pub(super) fn segment_blocked(&self, p: &Params, layer: usize, a: Pt, b: Pt) -> bool {
        let bbox = BBox::of_points([a, b]).expect("zwei Punkte");
        let bit = 1u32 << layer;
        for cell in self.cells(bbox) {
            for &id in cell {
                let obstacle = &self.obstacles[id as usize];
                if obstacle.layers & bit == 0 {
                    continue;
                }
                if self.ghost.is_some() && self.soft(self.unit_of[id as usize], p) {
                    continue;
                }
                if let Some(d) = self.track_reach(obstacle, p, layer) {
                    if obstacle.oct.inflated(d).crossed_by(a, b) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Das günstigste Via des Netzes, das an dieser Stelle von der einen
    /// Lage auf die andere führt (RK-020, RK-022): der Typ, die Lagen, die
    /// er belegt, und seine Kosten. `None`, wenn keines passt.
    ///
    /// @relation(RK-020, RK-022, scope=function)
    pub(super) fn via_choice(
        &self,
        p: &Params,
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
                // Über alle Lagen ist es ein durchgehendes Via.
                ViaKind::Blind if lo == 0 && hi + 1 >= self.layer_count => continue,
                ViaKind::Blind => range_mask(lo, hi),
                ViaKind::Micro if hi - lo == 1 => range_mask(lo, hi),
                ViaKind::Micro => continue,
            };
            let cost = costs[spec.kind as usize];
            // Bei gleichen Kosten bleibt es beim früheren Typ.
            if best.is_some_and(|(_, _, known)| known <= cost) {
                continue;
            }
            let sized = Params {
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

    /// Die Lagen, die das Via eines Lagenwechsels belegt.
    pub(super) fn via_span(
        &self,
        p: &Params,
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

    /// Ein Via belegt die Lagen von `layers`, ein durchgehendes alle.
    fn via_blocked(&self, p: &Params, at: Pt, layers: u32) -> bool {
        let c = coords(at);
        for cell in self.cells(BBox { min: at, max: at }) {
            for &id in cell {
                let obstacle = &self.obstacles[id as usize];
                // Herausgenommenes Kupfer liegt auf keiner Lage mehr.
                if obstacle.layers & layers == 0 {
                    continue;
                }
                if self.ghost.is_some() && self.soft(self.unit_of[id as usize], p) {
                    continue;
                }
                if let Some(d) = self.via_reach(obstacle, p) {
                    if obstacle.oct.inflated(d).contains(c) {
                        return true;
                    }
                }
            }
        }
        false
    }
}
