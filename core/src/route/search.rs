//! A*-Suche nach einem Weg zwischen Anschlusspunkten.
//!
//! @relation(RK-001, RK-003, scope=file)

use super::cost::{Params, Tune};
use super::oct::{coords, polygon_oct};
use super::options::Angles;
use super::world::{Costly, FxMap, World};
use super::{BEND_45, BEND_90, DIRS, MARGIN, MAX_LAYERS, NO_DIR};
use crate::geom::{BBox, Polygon, Pt};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// Nach so vielen Knoten prüft die Suche, ob sie enden soll.
const STOP_CHECK: usize = 4096;

/// Wie `NO_DIR`, aber der Punkt ist über ein Via erreicht: Von hier geht
/// kein zweites Via an derselben Stelle weiter.
const VIA_DIR: u8 = 9;

/// Ein Punkt, an dem eine Verbindung beginnen oder enden kann, mit den Lagen
/// als Bitmaske.
#[derive(Clone, Copy)]
pub(super) struct Anchor {
    pub(super) at: Pt,
    pub(super) layers: u32,
    /// Richtungen als Bitmaske über `DIRS`, in denen eine Leiterbahn den
    /// Punkt verlassen darf. Ankommen darf sie aus der Gegenrichtung.
    pub(super) dirs: u8,
}

/// Jede Richtung ist erlaubt.
pub(super) const ANY: u8 = 0xFF;

type Key = (i64, i64, u16);

fn key(p: Pt, layer: usize, dir: u8) -> Key {
    (p.x, p.y, (layer as u16) << 4 | dir as u16)
}

/// Das Via, das die Suche für einen Lagenwechsel wählt.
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
    /// Das letzte Via auf dem Weg hierher: Ort und Bohrung.
    via: Option<(i64, i64, i64)>,
}

/// Eine Linie, auf der eine Leiterbahn laufen kann.
#[derive(Clone, Copy)]
struct Line {
    /// Wert der Koordinate, die auf der Linie gleich bleibt.
    at: i64,
    /// Nur hier ist eine Kreuzung mit der Linie ein Knoten der Suche. Weit
    /// weg von ihrem Hindernis hilft eine Linie nicht und kostet nur Zeit.
    active: BBox,
}

const EVERYWHERE: BBox = BBox {
    min: Pt::new(i64::MIN, i64::MIN),
    max: Pt::new(i64::MAX, i64::MAX),
};

/// Ergebnis einer Suche.
pub(super) enum Outcome {
    Found(Vec<(Pt, usize)>),
    /// Es gibt keinen Weg.
    Blocked,
    /// Die Suche hat ihr Budget an Knoten verbraucht.
    Limit,
    /// Der Lauf soll enden.
    Stopped,
}

/// Insel einer Kupferfläche des eigenen Netzes. Eine Leiterbahn oder ein
/// Via, das in ihr endet, ist angeschlossen (RK-032).
///
/// @relation(RK-032, scope=function)
#[derive(Clone)]
pub(super) struct Area {
    pub(super) layer: usize,
    pub(super) polygon: Polygon,
}

impl Area {
    /// Liegt das Ende einer Leiterbahn mit Radius `r` ganz im Kupfer?
    pub(super) fn holds(&self, p: Pt, r: i64) -> bool {
        self.polygon.bbox().contains(p)
            && self.polygon.contains(p)
            && !self.polygon.boundary_near(p, r)
    }
}

pub(super) struct Search<'a> {
    world: &'a World,
    tune: &'a Tune,
    params: Params,
    /// Flächen, in denen die Suche enden darf.
    areas: Vec<&'a Area>,
    /// Fremde Flächen, in denen die Leiterbahn mehr kostet (RK-033).
    ///
    /// @relation(RK-033, scope=function)
    costly: Vec<&'a Costly>,
    /// Linien je Richtung: x, y, x + y, x - y. Nach `at` sortiert.
    lines: [Vec<Line>; 4],
    window: BBox,
    goals: FxMap<(i64, i64), Vec<(u32, u8)>>,
    /// Die Startpunkte mit ihren Lagen und Richtungen.
    starts: FxMap<(i64, i64), Vec<(u32, u8)>>,
    goal_list: Vec<Anchor>,
    via_checked: FxMap<(i64, i64, u8, u8), Option<ViaStep>>,
    /// Mehr darf der Weg nicht kosten.
    pub(super) ceiling: u64,
}

/// Darf eine Leiterbahn, die in Richtung `dir` läuft, an einem Punkt mit den
/// Austrittsrichtungen `dirs` enden?
pub(super) fn arrives(dirs: u8, dir: u8) -> bool {
    dirs == ANY || (dir != NO_DIR && dirs & 1 << ((dir + 4) % 8) != 0)
}

/// Die Richtung `k` und die beiden Schrägen daneben als Bitmaske.
pub(super) fn exit_dirs(k: u8) -> u8 {
    1 << k | 1 << ((k + 1) % 8) | 1 << ((k + 7) % 8)
}

/// Richtung von `a` nach `b` als Index in `DIRS`.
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
    /// `local`: Wie weit um ein Hindernis herum seine Linien Knoten bilden.
    ///
    /// @relation(RK-010, scope=function)
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        world: &'a World,
        tune: &'a Tune,
        params: Params,
        sources: &[Anchor],
        goals: &[Anchor],
        areas: Vec<&'a Area>,
        window: BBox,
        allow_via: bool,
        local: i64,
    ) -> Search<'a> {
        let mut lines: [Vec<Line>; 4] = Default::default();
        for (id, obstacle) in world.obstacles.iter().enumerate() {
            if world.quiet.contains(&(id as u32)) || obstacle.layers == 0 {
                continue;
            }
            // Mit Vias zählen auch die Linien, auf denen ein Via gerade noch
            // Platz hat. Sonst fände die Suche in engen Lagen keine Stelle.
            let via = if allow_via {
                world.via_reach(obstacle, &params)
            } else {
                None
            };
            // Je Breite der Leiterbahn auf den Lagen des Hindernisses eigene
            // Linien (RK-040).
            let mut reaches: Vec<i64> = (0..MAX_LAYERS)
                .filter(|&l| obstacle.layers & 1 << l != 0)
                .filter_map(|l| world.track_reach(obstacle, &params, l))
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
        // Um eine Fläche mit Aufschlag herum führen Linien, damit die Suche
        // auch den Weg außen herum kennt.
        let costly: Vec<&Costly> = world
            .costly
            .iter()
            .filter(|zone| zone.net != params.net && zone.polygon.bbox().intersects(&window))
            .collect();
        for zone in &costly {
            let half = params.half(zone.layer);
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
            // Vor einem Punkt mit festem Austritt liegt ein zweiter Punkt,
            // an dem die Leiterbahn abbiegen kann, sobald sie das Pad
            // verlassen hat (RK-010).
            let turn = (0..8)
                .find(|&k| anchor.dirs != ANY && anchor.dirs == exit_dirs(k))
                .map(|k| {
                    let (dx, dy) = DIRS[k as usize];
                    let t = 2 * params.widest(anchor.layers);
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
            tune,
            world,
            params,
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

    /// Beim Schieben: was es kostet, dass die Strecke (oder ohne Lage das
    /// Via) fremdes Kupfer verdrängt.
    fn ghost_cost(&self, layer: Option<usize>, via_layers: u32, a: Pt, b: Pt) -> u64 {
        if self.world.ghost.is_none() {
            return 0;
        }
        let mut hits = Vec::new();
        self.world
            .soft_hits(&self.params, layer, via_layers, a, b, &mut hits);
        let Some(ghost) = self.world.ghost else {
            return 0;
        };
        hits.iter()
            .map(|&unit| {
                let net = self.world.units[unit as usize].net;
                if self.world.priority.contains(&net) {
                    ghost.dear
                } else {
                    ghost.cost
                }
            })
            .fold(0, u64::saturating_add)
    }

    fn heuristic(&self, p: Pt, layer: usize) -> u64 {
        let bit = 1u32 << layer;
        let via = self.tune.via_cost;
        let points = self
            .goal_list
            .iter()
            .map(|g| octile(p, g.at) + if g.layers & bit == 0 { via } else { 0 });
        // Bis zu einer Fläche mindestens der Weg bis zu ihrem Rechteck.
        let areas = self.areas.iter().map(|a| {
            let b = a.polygon.bbox();
            let nearest = Pt::new(p.x.clamp(b.min.x, b.max.x), p.y.clamp(b.min.y, b.max.y));
            octile(p, nearest) + if a.layer == layer { 0 } else { via }
        });
        points.chain(areas).min().unwrap_or(0)
    }

    /// Der erste Schritt vor `t`, nach dem der Weg von `p` in Richtung
    /// `(dx, dy)` ganz in einer Fläche des Netzes liegt.
    fn entry(&self, p: Pt, layer: usize, dx: i64, dy: i64, t: i64) -> Option<i64> {
        let r = self.params.width(layer) / 2;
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
        let r = self.params.width(layer) / 2;
        self.areas.iter().any(|a| a.layer == layer && a.holds(p, r))
    }

    /// Liegt der Punkt auf einer Linie der Richtung `i`?
    fn on_line(&self, i: usize, value: i64) -> bool {
        let set = &self.lines[i];
        let start = set.partition_point(|l| l.at < value);
        set.get(start).is_some_and(|l| l.at == value)
    }

    /// Schritte von `p` in Richtung `(dx, dy)` bis zur nächsten Linie, die
    /// den Weg kreuzt und dort Knoten bildet.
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

    /// Kosten des günstigsten Vias von der einen Lage auf die andere an
    /// dieser Stelle, `None`, wenn keines passt.
    fn via_step(&mut self, p: Pt, from: usize, to: usize) -> Option<ViaStep> {
        let key = (p.x, p.y, from.min(to) as u8, from.max(to) as u8);
        if let Some(&known) = self.via_checked.get(&key) {
            return known;
        }
        let step = self
            .world
            .via_choice(&self.params, &self.tune.via_costs, p, from, to)
            .map(|(spec, layers, cost)| ViaStep {
                cost,
                layers,
                drill: spec.drill,
            });
        self.via_checked.insert(key, step);
        step
    }

    /// Alle Vias des Wegs halten untereinander den Abstand von Bohrung zu
    /// Bohrung (RK-023).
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
                .map_or(self.params.via_drill, |via| via.drill);
            for &(at, other) in &vias {
                let reach =
                    (self.world.hole_to_hole + MARGIN + (drill + 1) / 2 + (other + 1) / 2) as i128;
                let (dx, dy) = ((at.x - a.x) as i128, (at.y - a.y) as i128);
                if dx * dx + dy * dy < reach * reach {
                    return false;
                }
            }
            vias.push((a, drill));
        }
        true
    }

    /// Der günstigste Weg von einem der Startpunkte zu einem Ziel, als Folge
    /// von Punkten mit Lage. `None`, wenn es keinen gibt oder die Suche zu
    /// groß wird.
    ///
    /// @relation(RK-010, scope=function)
    pub(super) fn run(
        &mut self,
        sources: &[Anchor],
        allow_via: bool,
        budget: usize,
        stop: &dyn Fn() -> bool,
    ) -> Outcome {
        let layer_count = self.world.layer_count;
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
            // Teurer darf der Weg nicht werden, und billiger wird ab hier keiner.
            if estimate > self.ceiling {
                return Outcome::Blocked;
            }
            let node = nodes.get_mut(&current).expect("Knoten ist bekannt");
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
                // Auch weiter zurückliegende Vias des Wegs halten den
                // Abstand der Bohrungen, sonst gilt diese Ankunft nicht.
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
            // Zwei Vias desselben Wegs halten den Abstand von Bohrung zu
            // Bohrung (RK-023): Die Suche kennt das frühere noch nicht als
            // Hindernis, deshalb merkt sich jeder Knoten das letzte Via.
            let hole_gap = self.world.hole_to_hole + MARGIN;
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
            // Am Start gelten die Richtungen des Anschlusspunkts (RK-010).
            let leave = match (cost, self.starts.get(&(p.x, p.y))) {
                (0, Some(starts)) => {
                    let here = starts
                        .iter()
                        .filter(|&&(layers, _)| layers & 1 << layer != 0)
                        .fold(0, |mask, &(_, dirs)| mask | dirs);
                    // Ein Lagenwechsel am Start führt auf eine Lage, für die
                    // der Punkt nichts vorgibt.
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
                let per = self.tune.rate[layer][k];
                if per == 0 || (k % 2 == 1 && self.params.angles == Angles::Right) {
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
                // Nur entlang einer Linie laufen, auf der der Punkt liegt.
                let along = (0..4).find(|&i| rate[i] == 0).expect("eine Richtung ruht");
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
                    let half = self.params.half(layer);
                    plain
                        + self
                            .world
                            .zone_extra(&self.costly, half, layer, p, to, plain)
                        + self.ghost_cost(Some(layer), 0, p, to)
                };
                // Unterwegs in eine Fläche des Netzes: Dort darf der Weg enden.
                if let Some(s) = self.entry(p, layer, dx, dy, t) {
                    let e = Pt::new(p.x + dx * s, p.y + dy * s);
                    if self.window.contains(e)
                        && !self.world.track_blocked(&self.params, layer, p, e)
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
                if !self.window.contains(q) || self.world.track_blocked(&self.params, layer, p, q) {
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
            let free = leave == ANY || self.world.via_in_pad;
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
                    // Verdrängt wird nur, was auf den Lagen des Vias liegt.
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
