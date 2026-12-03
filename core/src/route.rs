//! Wegsuche für neue Leiterbahnen und Vias, Stufe "kein Eingriff" (RTE-001).
//!
//! Der Kern ergänzt die fehlenden Verbindungen eines Netzes und lässt alles
//! Vorhandene stehen. Er arbeitet ohne Raster (RK-001):
//!
//! - Jedes fremde Kupfer, jede Bohrung und der Platinenrand wird durch ein
//!   umschließendes Achteck beschrieben, dessen Seiten waagerecht, senkrecht
//!   oder unter 45° liegen. Um den nötigen Abstand vergrößert ergibt das die
//!   Fläche, in der die Mittellinie einer neuen Leiterbahn nicht liegen darf.
//!   Das Achteck umschließt den Kreis mit diesem Abstand, die Rechnung liegt
//!   deshalb immer auf der sicheren Seite (RK-005).
//! - Die Seiten dieser Achtecke und die Geraden durch die Anschlusspunkte
//!   bilden die Linien, auf denen eine Leiterbahn laufen kann. Ihre
//!   Schnittpunkte sind die Knoten der Suche. Eine Leiterbahn kann so genau
//!   im kleinsten Abstand an einem Hindernis entlanglaufen.
//! - A* sucht darauf den Weg mit den geringsten Kosten aus Länge, Knicken
//!   und Vias (RK-003).
//!
//! Alle Rechnungen sind ganzzahlig in Nanometern.

#![allow(clippy::needless_range_loop)]

use crate::connectivity::{self, ModelError, NetCopper, Source};
use crate::geom::{flatten_arc, BBox, Polygon, Pt};
use crate::model::Board;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Zuschlag auf jeden Abstand, damit Rundungen in KiCad nichts verletzen.
const MARGIN: i64 = 1_000;
/// Kantenlänge der Zellen des Suchgitters für Hindernisse.
const CELL: i64 = 1_000_000;
/// Schräge Leiterbahnen in anderen Winkeln zerfallen in Stücke dieser Länge.
const PIECE: i64 = 150_000;
/// Größte Abweichung zwischen einem Bogen und seinen Sehnen.
const ARC_ERROR_NM: f64 = 1_000.0;

/// Vorgaben, wenn weder die Netzklasse noch `Default` einen Wert nennt.
const DEFAULT_CLEARANCE: i64 = 200_000;
const DEFAULT_TRACK_WIDTH: i64 = 200_000;
const DEFAULT_VIA_DIAMETER: i64 = 600_000;
const DEFAULT_VIA_DRILL: i64 = 300_000;

/// Kosten in Nanometern Leiterbahnlänge.
const BEND_45: u64 = 150_000;
const BEND_90: u64 = 600_000;
const VIA_COST: u64 = 5_000_000;

/// Höchstzahl der Anschlusspunkte je Suche, die nächsten gewinnen.
const MAX_ANCHORS: usize = 96;
/// Höchstzahl untersuchter Knoten je Suche im Fenster und auf der Platine.
const BUDGET_WINDOW: usize = 250_000;
const BUDGET_BOARD: usize = 1_000_000;
/// So oft versucht der Kern dieselbe Verbindung höchstens (RK-073). Jeder
/// weitere Versuch sucht gründlicher: mit doppeltem Budget und mit Linien,
/// die doppelt so weit um ihr Hindernis herum gelten.
const MAX_TRIES: u32 = 3;
/// Nach so vielen Knoten prüft die Suche, ob sie enden soll.
const STOP_CHECK: usize = 4096;
/// So weit um ein Hindernis bilden seine Linien Knoten der Suche.
const LOCAL: i64 = 2_000_000;

const NO_NET: u32 = u32::MAX;
const NO_DIR: u8 = 8;

/// Die acht Richtungen, im Kreis geordnet.
const DIRS: [(i64, i64); 8] = [
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];

// ---------------------------------------------------------------------------
// Ergebnis

#[derive(Clone, Debug, Serialize)]
pub struct NewTrack {
    pub net: String,
    pub layer: String,
    pub start: Pt,
    pub end: Pt,
    pub width: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct NewVia {
    pub net: String,
    pub position: Pt,
    pub diameter: i64,
    pub drill: i64,
    /// Erste und letzte Lage, die das Via verbindet.
    pub layers: (String, String),
}

/// Ein Endpunkt mit Bauteil und Pin (RK-072).
#[derive(Clone, Debug, Serialize)]
pub struct PadRef {
    pub pad: String,
    pub component: String,
    pub pin: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct OpenConnection {
    pub from: PadRef,
    pub to: PadRef,
}

#[derive(Clone, Debug, Serialize)]
pub struct NetReport {
    pub name: String,
    /// Die Platine kennt das Netz. Sonst gilt es nicht als vollständig.
    pub found: bool,
    /// Alle Endpunkte des Netzes sind verbunden.
    pub complete: bool,
    /// Mindestens eine Suche endete an ihrer Grenze, nicht mit dem Beweis,
    /// dass es keinen Weg gibt.
    pub search_limit: bool,
    /// Zahl der neuen Leiterbahnen und Vias.
    pub tracks: usize,
    pub vias: usize,
    /// Verbindungen, die offen geblieben sind (RTE-006).
    pub open: Vec<OpenConnection>,
}

/// Warum das Routing geendet hat (RK-070).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum End {
    /// Alle Verbindungen sind hergestellt.
    #[default]
    Complete,
    /// Die größte Zahl von Durchgängen ist erreicht, oder jede offene
    /// Verbindung ist so oft versucht, wie der Kern es zulässt (RK-073).
    Passes,
    /// Mehrere Durchgänge in Folge haben nichts verbessert.
    Stagnation,
    /// Das Zeitlimit ist abgelaufen.
    TimeLimit,
    /// Der Nutzer hat abgebrochen (RTE-041).
    Cancelled,
}

/// Einstellungen eines Laufs.
#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Größte Zahl von Durchgängen.
    pub max_passes: u32,
    /// Nach so vielen Durchgängen in Folge ohne neue Verbindung endet der Lauf.
    pub stagnation_passes: u32,
    /// Zeitlimit in Millisekunden, ohne Angabe keines.
    pub time_limit_ms: Option<u64>,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            max_passes: 4,
            stagnation_passes: 1,
            time_limit_ms: None,
        }
    }
}

/// Stand des Laufs, gemeldet vor jedem Netz (SIG-006).
#[derive(Clone, Debug, Serialize)]
pub struct Progress<'a> {
    /// Nummer des Durchgangs, ab 1.
    pub pass: u32,
    /// Das Netz, das der Kern jetzt routet.
    pub net: &'a str,
    /// Stelle des Netzes in diesem Durchgang, ab 1, und ihre Zahl.
    pub index: usize,
    pub count: usize,
    /// Zahl der Netze, die schon vollständig sind, und Zahl aller Netze.
    pub complete: usize,
    pub total: usize,
}

/// Verbindung des Laufs nach außen: Abbruch und Meldungen zum Stand.
pub struct Control<'a> {
    /// Auf `true` gesetzt, beendet der Kern den Lauf mit dem erreichten Stand.
    pub cancel: &'a AtomicBool,
    pub progress: &'a mut dyn FnMut(&Progress),
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct RouteResult {
    pub tracks: Vec<NewTrack>,
    pub vias: Vec<NewVia>,
    pub nets: Vec<NetReport>,
    /// Zahl der begonnenen Durchgänge (RK-050).
    pub passes: u32,
    pub end: End,
    /// Das Netz, an dem der Kern arbeitete, als der Lauf vorzeitig endete,
    /// wenn es unvollständig geblieben ist (RTE-042).
    pub active: Option<String>,
    /// Netze fremder Kupferflächen, durch die neue Leiterbahnen oder Vias
    /// laufen. Nach dem nächsten Füllen weicht die Fläche dort aus, was
    /// ihre Verbindungen trennen kann.
    pub crossed_zones: Vec<String>,
}

// ---------------------------------------------------------------------------
// Achtecke

/// Koordinaten eines Punktes in den vier Richtungen: x, y, x + y, x - y.
fn coords(p: Pt) -> [i64; 4] {
    [p.x, p.y, p.x + p.y, p.x - p.y]
}

/// `d * sqrt(2)`, aufgerundet, mit einem Nanometer Reserve.
fn diagonal(d: i64) -> i64 {
    ((d as i128 * 1_414_213_563 + 999_999_999) / 1_000_000_000) as i64 + 1
}

/// Ein Achteck mit Seiten in den acht Richtungen, als Schranken für
/// x, y, x + y und x - y.
#[derive(Clone, Copy, Debug)]
struct Oct {
    lo: [i64; 4],
    hi: [i64; 4],
}

impl Oct {
    fn of_points<I: IntoIterator<Item = Pt>>(points: I) -> Option<Oct> {
        let mut result: Option<Oct> = None;
        for p in points {
            let c = coords(p);
            match &mut result {
                None => result = Some(Oct { lo: c, hi: c }),
                Some(oct) => {
                    for i in 0..4 {
                        oct.lo[i] = oct.lo[i].min(c[i]);
                        oct.hi[i] = oct.hi[i].max(c[i]);
                    }
                }
            }
        }
        result
    }

    /// Umschließt alle Punkte, die höchstens `r` von der Strecke entfernt sind.
    fn capsule(a: Pt, b: Pt, r: i64) -> Oct {
        Oct::of_points([a, b])
            .expect("zwei Punkte")
            .inflated(r.max(0))
    }

    /// Um `d` nach allen Seiten vergrößert. Enthält jeden Punkt, der weniger
    /// als `d` vom Achteck entfernt ist.
    fn inflated(&self, d: i64) -> Oct {
        let e = diagonal(d);
        let by = [d, d, e, e];
        let mut result = *self;
        for i in 0..4 {
            result.lo[i] -= by[i];
            result.hi[i] += by[i];
        }
        result
    }

    fn bbox(&self) -> BBox {
        BBox {
            min: Pt::new(self.lo[0], self.lo[1]),
            max: Pt::new(self.hi[0], self.hi[1]),
        }
    }

    /// Liegt der Punkt im Inneren?
    fn contains(&self, c: [i64; 4]) -> bool {
        (0..4).all(|i| self.lo[i] < c[i] && c[i] < self.hi[i])
    }

    /// Läuft die Strecke durch das Innere? Sie beginnt bei `c` und ändert
    /// ihre Koordinaten in `n` Schritten um je `rate`.
    fn hit_by(&self, c: [i64; 4], rate: [i64; 4], n: i64) -> bool {
        // Offenes Intervall der Schritte im Inneren, in halben Schritten.
        let (mut from, mut to) = (i64::MIN, i64::MAX);
        for i in 0..4 {
            let r = rate[i];
            if r == 0 {
                if c[i] <= self.lo[i] || c[i] >= self.hi[i] {
                    return false;
                }
                continue;
            }
            let scale = 2 / r.abs();
            let (a, b) = if r > 0 {
                ((self.lo[i] - c[i]) * scale, (self.hi[i] - c[i]) * scale)
            } else {
                ((c[i] - self.hi[i]) * scale, (c[i] - self.lo[i]) * scale)
            };
            from = from.max(a);
            to = to.min(b);
        }
        from < to && from < 2 * n && to > 0
    }
}

// ---------------------------------------------------------------------------
// Hindernisse

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Copper,
    /// Kupfer eines SMD-Pads: Das eigene Netz setzt hier kein Via (RK-016).
    SmdPad,
    Edge,
    Hole,
}

struct Obstacle {
    oct: Oct,
    /// Lagen als Bitmaske.
    layers: u32,
    net: u32,
    kind: Kind,
}

/// Vorgaben für das Netz, das gerade geroutet wird.
#[derive(Clone, Copy)]
struct Params {
    net: u32,
    clearance: i64,
    width: i64,
    via_diameter: i64,
    via_drill: i64,
}

#[derive(Default)]
struct Fx(u64);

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

type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<Fx>>;

struct World {
    obstacles: Vec<Obstacle>,
    grid: FxMap<(i64, i64), Vec<u32>>,
    /// Größter Abstand, um den ein Hindernis je vergrößert wird.
    reach: i64,
    /// Abstand der Netzklasse je Netz.
    clearance: Vec<i64>,
    min_clearance: i64,
    edge_clearance: i64,
    hole_clearance: i64,
    hole_to_hole: i64,
    layer_count: usize,
    bounds: Option<BBox>,
}

impl World {
    fn add(&mut self, obstacle: Obstacle) {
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
    }

    fn clearance_to(&self, obstacle: &Obstacle, p: &Params) -> i64 {
        let other = if obstacle.net == NO_NET {
            0
        } else {
            self.clearance[obstacle.net as usize]
        };
        p.clearance.max(other).max(self.min_clearance) + MARGIN
    }

    /// Abstand, den die Mittellinie einer Leiterbahn vom Hindernis halten muss.
    fn track_reach(&self, obstacle: &Obstacle, p: &Params) -> Option<i64> {
        let half = p.width / 2 + p.width % 2;
        match obstacle.kind {
            Kind::Copper | Kind::SmdPad => {
                (obstacle.net != p.net).then(|| self.clearance_to(obstacle, p) + half)
            }
            Kind::Edge => Some(self.edge_clearance + MARGIN + half),
            Kind::Hole => (obstacle.net != p.net).then(|| self.hole_clearance + MARGIN + half),
        }
    }

    /// Abstand, den die Mitte eines Vias vom Hindernis halten muss.
    fn via_reach(&self, obstacle: &Obstacle, p: &Params) -> Option<i64> {
        let half = p.via_diameter / 2 + p.via_diameter % 2;
        match obstacle.kind {
            Kind::Copper => (obstacle.net != p.net).then(|| self.clearance_to(obstacle, p) + half),
            Kind::SmdPad => Some(if obstacle.net == p.net {
                half
            } else {
                self.clearance_to(obstacle, p) + half
            }),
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
        }
    }

    fn cells(&self, bbox: BBox) -> impl Iterator<Item = &Vec<u32>> + '_ {
        let ys = bbox.min.y.div_euclid(CELL)..=bbox.max.y.div_euclid(CELL);
        ys.flat_map(move |cy| {
            let xs = bbox.min.x.div_euclid(CELL)..=bbox.max.x.div_euclid(CELL);
            xs.filter_map(move |cx| self.grid.get(&(cx, cy)))
        })
    }

    fn track_blocked(&self, p: &Params, layer: usize, a: Pt, b: Pt) -> bool {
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
                if let Some(d) = self.track_reach(obstacle, p) {
                    if obstacle.oct.inflated(d).hit_by(c, rate, n) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Ein durchgehendes Via belegt alle Lagen.
    fn via_blocked(&self, p: &Params, at: Pt) -> bool {
        let c = coords(at);
        for cell in self.cells(BBox { min: at, max: at }) {
            for &id in cell {
                let obstacle = &self.obstacles[id as usize];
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

/// Wie weit eine Rundung über den Linienzug hinausragt, der sie annähert.
///
/// KiCad liefert runde Pads als Vieleck, dessen Ecken auf der Rundung
/// liegen. Das Kupfer reicht zwischen zwei Ecken um die Pfeilhöhe weiter
/// (RK-005). Sie folgt aus der Länge der Sehne und dem Winkel an der Ecke.
fn curve_slack(outline: &[Pt]) -> i64 {
    let n = outline.len();
    if n <= 4 {
        return 0;
    }
    let mut slack: f64 = 0.0;
    for i in 0..n {
        let (a, b, c) = (outline[(i + n - 1) % n], outline[i], outline[(i + 1) % n]);
        let (ux, uy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let (vx, vy) = ((c.x - b.x) as f64, (c.y - b.y) as f64);
        let (lu, lv) = (ux.hypot(uy), vx.hypot(vy));
        if lu == 0.0 || lv == 0.0 {
            continue;
        }
        let turn = (ux * vy - uy * vx).atan2(ux * vx + uy * vy).abs();
        // Scharfe Ecken sind echte Ecken, keine Rundung.
        if turn > 0.0 && turn < 0.6 {
            slack = slack.max(lu.max(lv) / 2.0 * (turn / 4.0).tan());
        }
    }
    slack.ceil() as i64
}

/// Achteck um ein Vieleck samt der Rundungen, die es annähert.
fn polygon_oct(outline: &[Pt]) -> Option<Oct> {
    let oct = Oct::of_points(outline.iter().copied())?;
    Some(match curve_slack(outline) {
        0 => oct,
        slack => oct.inflated(slack),
    })
}

fn octilinear(a: Pt, b: Pt) -> bool {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    dx == 0 || dy == 0 || dx.abs() == dy.abs()
}

/// Achtecke um eine Strecke mit Radius `r`. Strecken in anderen Winkeln
/// zerfallen in kurze Stücke, damit die Achtecke eng anliegen.
fn capsules(a: Pt, b: Pt, r: i64, out: &mut Vec<Oct>) {
    if octilinear(a, b) {
        out.push(Oct::capsule(a, b, r));
        return;
    }
    let pieces = ((a.dist(b) / PIECE as f64).ceil() as i64).max(1);
    let at = |i: i64| {
        Pt::new(
            a.x + ((b.x - a.x) as i128 * i as i128 / pieces as i128) as i64,
            a.y + ((b.y - a.y) as i128 * i as i128 / pieces as i128) as i64,
        )
    };
    for i in 0..pieces {
        out.push(Oct::capsule(at(i), at(i + 1), r));
    }
}

struct Layers<'a> {
    index: HashMap<&'a str, usize>,
}

impl<'a> Layers<'a> {
    fn get(&self, name: &str, item: &str) -> Result<usize, ModelError> {
        self.index
            .get(name)
            .copied()
            .ok_or_else(|| ModelError::UnknownLayer {
                layer: name.to_string(),
                item: item.to_string(),
            })
    }
}

fn range_mask(a: usize, b: usize) -> u32 {
    let (lo, hi) = (a.min(b), a.max(b));
    (lo..=hi).fold(0, |mask, l| mask | 1 << l)
}

struct Nets {
    ids: HashMap<String, u32>,
    params: Vec<Params>,
}

impl Nets {
    fn id(&mut self, name: &str, fallback: Params) -> u32 {
        if name.is_empty() {
            return NO_NET;
        }
        if let Some(&id) = self.ids.get(name) {
            return id;
        }
        let id = self.params.len() as u32;
        self.params.push(Params {
            net: id,
            ..fallback
        });
        self.ids.insert(name.to_string(), id);
        id
    }
}

fn net_params(board: &Board) -> Nets {
    let class = |name: &str| board.classes.iter().find(|c| c.name == name);
    let default = class("Default");
    let rules = &board.rules;
    let resolve = |name: Option<&str>| {
        let own = name.and_then(class);
        let pick = |get: fn(&crate::model::NetClass) -> Option<i64>, fallback: i64| {
            own.and_then(get)
                .or_else(|| default.and_then(get))
                .filter(|&v| v > 0)
                .unwrap_or(fallback)
        };
        let via_diameter =
            pick(|c| c.via_diameter, DEFAULT_VIA_DIAMETER).max(rules.min_via_diameter);
        Params {
            net: NO_NET,
            clearance: pick(|c| c.clearance, DEFAULT_CLEARANCE).max(rules.min_clearance),
            width: pick(|c| c.track_width, DEFAULT_TRACK_WIDTH).max(rules.min_track_width),
            via_diameter,
            via_drill: pick(|c| c.via_drill, DEFAULT_VIA_DRILL),
        }
    };
    let mut nets = Nets {
        ids: HashMap::new(),
        params: Vec::new(),
    };
    for net in &board.nets {
        nets.id(&net.name, resolve(net.class.as_deref()));
    }
    // Netze, die nur an Elementen stehen, bekommen die Vorgaben von `Default`.
    let fallback = resolve(None);
    let names = board
        .pads
        .iter()
        .map(|p| &p.net)
        .chain(board.tracks.iter().map(|t| &t.net))
        .chain(board.vias.iter().map(|v| &v.net))
        .chain(board.graphics.iter().map(|g| &g.net));
    for name in names {
        nets.id(name, fallback);
    }
    nets
}

fn build_world(board: &Board, nets: &Nets, layers: &Layers) -> Result<World, ModelError> {
    let rules = &board.rules;
    // Der größte Abstand, um den ein Hindernis je vergrößert wird: der
    // größte Abstand irgendeiner Klasse oder Regel plus der größte Radius.
    // Beides kann aus verschiedenen Klassen stammen.
    let clearance = nets
        .params
        .iter()
        .map(|p| p.clearance)
        .max()
        .unwrap_or(DEFAULT_CLEARANCE)
        .max(rules.min_copper_edge_clearance)
        .max(rules.min_hole_clearance)
        .max(rules.min_hole_to_hole)
        .max(rules.min_clearance);
    let radius = nets
        .params
        .iter()
        .map(|p| p.width.max(p.via_diameter) / 2 + 1)
        .max()
        .unwrap_or(DEFAULT_VIA_DIAMETER);
    let layer_count = board.layers.len();
    let all = range_mask(0, layer_count.max(1) - 1);
    let mut world = World {
        obstacles: Vec::new(),
        grid: FxMap::default(),
        reach: clearance + radius + MARGIN,
        clearance: nets.params.iter().map(|p| p.clearance).collect(),
        min_clearance: rules.min_clearance,
        edge_clearance: rules.min_copper_edge_clearance,
        hole_clearance: rules.min_hole_clearance,
        hole_to_hole: rules.min_hole_to_hole,
        layer_count,
        bounds: None,
    };
    let net_id = |name: &str| {
        if name.is_empty() {
            NO_NET
        } else {
            nets.ids[name]
        }
    };
    let mut octs = Vec::new();

    for pad in &board.pads {
        let net = net_id(&pad.net);
        let kind = if pad.drill.is_none() {
            Kind::SmdPad
        } else {
            Kind::Copper
        };
        for shape in &pad.shapes {
            let layer = layers.get(&shape.layer, &pad.id)?;
            for polygon in &shape.polygons {
                if let Some(oct) = polygon_oct(&polygon.outline) {
                    world.add(Obstacle {
                        oct,
                        layers: 1 << layer,
                        net,
                        kind,
                    });
                }
            }
        }
        if let Some(drill) = pad.drill {
            world.add(Obstacle {
                oct: Oct::capsule(pad.position, pad.position, drill.x.max(drill.y) / 2),
                layers: all,
                net,
                kind: Kind::Hole,
            });
        }
    }

    for track in &board.tracks {
        let layer = layers.get(&track.layer, &track.id)?;
        let points = match track.mid {
            Some(mid) => flatten_arc(track.start, mid, track.end, ARC_ERROR_NM).points,
            None => vec![track.start, track.end],
        };
        octs.clear();
        for pair in points.windows(2) {
            capsules(
                pair[0],
                pair[1],
                track.width / 2 + track.width % 2,
                &mut octs,
            );
        }
        for &oct in &octs {
            world.add(Obstacle {
                oct,
                layers: 1 << layer,
                net: net_id(&track.net),
                kind: Kind::Copper,
            });
        }
    }

    for via in &board.vias {
        let a = layers.get(&via.layers.0, &via.id)?;
        let b = layers.get(&via.layers.1, &via.id)?;
        let net = net_id(&via.net);
        world.add(Obstacle {
            oct: Oct::capsule(
                via.position,
                via.position,
                via.diameter / 2 + via.diameter % 2,
            ),
            layers: range_mask(a, b),
            net,
            kind: Kind::Copper,
        });
        world.add(Obstacle {
            oct: Oct::capsule(via.position, via.position, via.drill / 2 + via.drill % 2),
            layers: range_mask(a, b),
            net,
            kind: Kind::Hole,
        });
    }

    for graphic in &board.graphics {
        let layer = layers.get(&graphic.layer, &graphic.id)?;
        let net = net_id(&graphic.net);
        octs.clear();
        for polygon in &graphic.polygons {
            octs.extend(polygon_oct(&polygon.outline));
        }
        for stroke in &graphic.strokes {
            let r = stroke.width / 2 + stroke.width % 2;
            if let [only] = stroke.points[..] {
                octs.push(Oct::capsule(only, only, r));
            }
            for pair in stroke.points.windows(2) {
                capsules(pair[0], pair[1], r, &mut octs);
            }
        }
        for &oct in &octs {
            world.add(Obstacle {
                oct,
                layers: 1 << layer,
                net,
                kind: Kind::Copper,
            });
        }
    }

    octs.clear();
    for stroke in &board.outline {
        for pair in stroke.points.windows(2) {
            capsules(pair[0], pair[1], 0, &mut octs);
        }
    }
    for &oct in &octs {
        world.add(Obstacle {
            oct,
            layers: all,
            net: NO_NET,
            kind: Kind::Edge,
        });
    }
    Ok(world)
}

// ---------------------------------------------------------------------------
// Suche

/// Ein Punkt, an dem eine Verbindung beginnen oder enden kann, mit den Lagen
/// als Bitmaske.
#[derive(Clone, Copy)]
struct Anchor {
    at: Pt,
    layers: u32,
}

type Key = (i64, i64, u16);

fn key(p: Pt, layer: usize, dir: u8) -> Key {
    (p.x, p.y, (layer as u16) << 4 | dir as u16)
}

#[derive(Clone, Copy)]
struct Node {
    cost: u64,
    parent: Key,
    closed: bool,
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
enum Outcome {
    Found(Vec<(Pt, usize)>),
    /// Es gibt keinen Weg.
    Blocked,
    /// Die Suche hat ihr Budget an Knoten verbraucht.
    Limit,
    /// Der Lauf soll enden.
    Stopped,
}

struct Search<'a> {
    world: &'a World,
    params: Params,
    /// Linien je Richtung: x, y, x + y, x - y. Nach `at` sortiert.
    lines: [Vec<Line>; 4],
    window: BBox,
    goals: FxMap<(i64, i64), u32>,
    goal_list: Vec<Anchor>,
    via_checked: FxMap<(i64, i64), bool>,
}

fn octile(a: Pt, b: Pt) -> u64 {
    let (dx, dy) = ((a.x - b.x).unsigned_abs(), (a.y - b.y).unsigned_abs());
    let (long, short) = (dx.max(dy), dx.min(dy));
    long - short + short * 14_142 / 10_000
}

impl<'a> Search<'a> {
    /// `local`: Wie weit um ein Hindernis herum seine Linien Knoten bilden.
    fn new(
        world: &'a World,
        params: Params,
        sources: &[Anchor],
        goals: &[Anchor],
        window: BBox,
        allow_via: bool,
        local: i64,
    ) -> Search<'a> {
        let mut lines: [Vec<Line>; 4] = Default::default();
        for obstacle in &world.obstacles {
            // Mit Vias zählen auch die Linien, auf denen ein Via gerade noch
            // Platz hat. Sonst fände die Suche in engen Lagen keine Stelle.
            let via = if allow_via {
                world.via_reach(obstacle, &params)
            } else {
                None
            };
            for d in [world.track_reach(obstacle, &params), via]
                .into_iter()
                .flatten()
            {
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
        for anchor in sources.iter().chain(goals) {
            let c = coords(anchor.at);
            for (i, set) in lines.iter_mut().enumerate() {
                set.push(Line {
                    at: c[i],
                    active: EVERYWHERE,
                });
            }
        }
        for set in &mut lines {
            set.sort_unstable_by_key(|l| (l.at, l.active.min.x, l.active.min.y));
        }
        let mut goal_map: FxMap<(i64, i64), u32> = FxMap::default();
        for goal in goals {
            *goal_map.entry((goal.at.x, goal.at.y)).or_default() |= goal.layers;
        }
        Search {
            world,
            params,
            lines,
            window,
            goals: goal_map,
            goal_list: goals.to_vec(),
            via_checked: FxMap::default(),
        }
    }

    fn heuristic(&self, p: Pt, layer: usize) -> u64 {
        let bit = 1u32 << layer;
        self.goal_list
            .iter()
            .map(|g| octile(p, g.at) + if g.layers & bit == 0 { VIA_COST } else { 0 })
            .min()
            .unwrap_or(0)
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

    fn via_allowed(&mut self, p: Pt) -> bool {
        if let Some(&known) = self.via_checked.get(&(p.x, p.y)) {
            return known;
        }
        let allowed = !self.world.via_blocked(&self.params, p);
        self.via_checked.insert((p.x, p.y), allowed);
        allowed
    }

    /// Der günstigste Weg von einem der Startpunkte zu einem Ziel, als Folge
    /// von Punkten mit Lage. `None`, wenn es keinen gibt oder die Suche zu
    /// groß wird.
    fn run(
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
                    },
                );
                heap.push(Reverse((self.heuristic(source.at, layer), u64::MAX, k)));
            }
        }
        let mut expanded = 0;
        while let Some(Reverse((_, _, current))) = heap.pop() {
            let node = nodes.get_mut(&current).expect("Knoten ist bekannt");
            if node.closed {
                continue;
            }
            node.closed = true;
            let cost = node.cost;
            let p = Pt::new(current.0, current.1);
            let layer = (current.2 >> 4) as usize;
            let dir = (current.2 & 15) as u8;

            if cost > 0 {
                if let Some(&mask) = self.goals.get(&(p.x, p.y)) {
                    if mask & 1 << layer != 0 {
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
                        return Outcome::Found(path);
                    }
                }
            }
            expanded += 1;
            if expanded > budget {
                return Outcome::Limit;
            }
            if expanded % STOP_CHECK == 0 && stop() {
                return Outcome::Stopped;
            }

            let c = coords(p);
            let mut relax = |this: &Self, next: Key, q: Pt, l: usize, total: u64| {
                let better = nodes.get(&next).is_none_or(|n| total < n.cost);
                if better {
                    nodes.insert(
                        next,
                        Node {
                            cost: total,
                            parent: current,
                            closed: false,
                        },
                    );
                    heap.push(Reverse((
                        total + this.heuristic(q, l),
                        u64::MAX - total,
                        next,
                    )));
                }
            };
            for (k, &(dx, dy)) in DIRS.iter().enumerate() {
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
                if !self.window.contains(q) || self.world.track_blocked(&self.params, layer, p, q) {
                    continue;
                }
                let length = if dx != 0 && dy != 0 {
                    t as u64 * 14_142 / 10_000
                } else {
                    t as u64
                };
                relax(self, key(q, layer, k as u8), q, layer, cost + length + bend);
            }
            if allow_via && layer_count > 1 && self.via_allowed(p) {
                for other in 0..layer_count {
                    if other != layer {
                        relax(self, key(p, other, NO_DIR), p, other, cost + VIA_COST);
                    }
                }
            }
        }
        Outcome::Blocked
    }
}

// ---------------------------------------------------------------------------
// Netze

/// Warum eine Gruppe keinen Anschluss fand.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stuck {
    /// Die Suche hat alle Wege geprüft.
    Blocked,
    /// Die Suche hat ihr Budget verbraucht. Es kann einen Weg geben.
    Limit,
    /// Der Lauf endete während der Suche.
    Stopped,
}

/// Kupfer eines Netzes, das schon zusammenhängt.
struct Component {
    anchors: Vec<Anchor>,
    /// Endpunkte als Index in die Pads der Platine.
    pads: Vec<usize>,
    /// Von hier aus fand die Suche zuletzt keinen Weg.
    stuck: Option<Stuck>,
    /// Zahl der Versuche ohne Erfolg (RK-073).
    tries: u32,
    /// In diesem Durchgang nicht mehr versuchen.
    skip: bool,
}

fn components(
    board: &Board,
    copper: &NetCopper,
    layers: &Layers,
) -> Result<Vec<Component>, ModelError> {
    let mut by_group: std::collections::BTreeMap<usize, Component> = Default::default();
    for (item, &group) in copper.items.iter().zip(&copper.group) {
        let component = by_group.entry(group).or_insert_with(|| Component {
            anchors: Vec::new(),
            pads: Vec::new(),
            stuck: None,
            tries: 0,
            skip: false,
        });
        match item.source {
            Source::Pad(i) => {
                let pad = &board.pads[i];
                // Der Anschlusspunkt muss im Kupfer liegen. Bei Pads, deren
                // Kupfer neben ihrem Ursprung liegt, ist es die Mitte der Form.
                for shape in &pad.shapes {
                    let layer = layers.get(&shape.layer, &pad.id)?;
                    if let Some(at) = pad_anchor(pad.position, &shape.polygons) {
                        match component.anchors.iter_mut().find(|a| a.at == at) {
                            Some(anchor) => anchor.layers |= 1 << layer,
                            None => component.anchors.push(Anchor {
                                at,
                                layers: 1 << layer,
                            }),
                        }
                    }
                }
                if !pad.no_connect {
                    component.pads.push(i);
                }
            }
            Source::Track(i) => {
                let track = &board.tracks[i];
                let mask = 1 << layers.get(&track.layer, &track.id)?;
                if track.mid.is_none() {
                    track_anchors(track.start, track.end, mask, &mut component.anchors);
                } else if let Some(mid) = track.mid {
                    // Auf einem Bogen die Punkte der Näherung, höchstens 17.
                    let points = flatten_arc(track.start, mid, track.end, ARC_ERROR_NM).points;
                    let step = points.len().div_ceil(16).max(1);
                    let last = points.len() - 1;
                    for (i, &at) in points.iter().enumerate() {
                        if i % step == 0 || i == last {
                            component.anchors.push(Anchor { at, layers: mask });
                        }
                    }
                }
            }
            Source::Via(i) => {
                let via = &board.vias[i];
                let a = layers.get(&via.layers.0, &via.id)?;
                let b = layers.get(&via.layers.1, &via.id)?;
                component.anchors.push(Anchor {
                    at: via.position,
                    layers: range_mask(a, b),
                });
            }
            Source::Zone(_) | Source::Graphic(_) => {}
        }
    }
    // Kupfer ohne Endpunkt muss nicht angeschlossen werden.
    Ok(by_group
        .into_values()
        .filter(|c| !c.pads.is_empty() && !c.anchors.is_empty())
        .collect())
}

/// Ein Punkt im Kupfer eines Pads auf einer Lage: sein Ursprung, wenn der im
/// Kupfer liegt, sonst die Mitte einer Form.
fn pad_anchor(position: Pt, polygons: &[crate::model::PolygonData]) -> Option<Pt> {
    let shapes: Vec<Polygon> = polygons
        .iter()
        .filter_map(|p| {
            let mut rings = vec![p.outline.clone()];
            rings.extend(p.holes.iter().cloned());
            Polygon::new(&rings)
        })
        .collect();
    if shapes.iter().any(|s| s.contains(position)) {
        return Some(position);
    }
    polygons.iter().zip(&shapes).find_map(|(data, shape)| {
        let n = data.outline.len() as i64;
        let middle = Pt::new(
            data.outline.iter().map(|p| p.x).sum::<i64>() / n,
            data.outline.iter().map(|p| p.y).sum::<i64>() / n,
        );
        shape.contains(middle).then_some(middle)
    })
}

/// Anschlusspunkte einer geraden Leiterbahn: die Enden und Punkte unterwegs,
/// damit ein Abzweig nicht bis zum Ende laufen muss (RK-004).
fn track_anchors(start: Pt, end: Pt, layers: u32, out: &mut Vec<Anchor>) {
    let pieces = ((start.dist(end) / 1e6) as i64).clamp(1, 64);
    for i in 0..=pieces {
        out.push(Anchor {
            at: Pt::new(
                start.x + (end.x - start.x) * i / pieces,
                start.y + (end.y - start.y) * i / pieces,
            ),
            layers,
        });
    }
}

fn anchor_bbox(anchors: &[Anchor]) -> BBox {
    BBox::of_points(anchors.iter().map(|a| a.at)).expect("mindestens ein Anschlusspunkt")
}

/// Die `MAX_ANCHORS` Punkte, die einem der Punkte in `targets` am nächsten
/// liegen.
fn nearest(mut anchors: Vec<Anchor>, targets: &[Anchor]) -> Vec<Anchor> {
    if anchors.len() > MAX_ANCHORS {
        anchors.sort_by_cached_key(|a| {
            let distance = targets.iter().map(|t| a.at.dist2(t.at)).min().unwrap_or(0);
            (distance, a.at.x, a.at.y)
        });
        anchors.truncate(MAX_ANCHORS);
    }
    anchors
}

/// Kürzt den Weg auf das Stück zwischen dem letzten Punkt, der noch zum
/// Start gehört, und dem ersten, der schon zum Ziel gehört. Sonst läge
/// neues Kupfer auf vorhandenem desselben Netzes.
fn trim(path: Vec<(Pt, usize)>, sources: &[Anchor], goals: &[Anchor]) -> Vec<(Pt, usize)> {
    let on = |anchors: &[Anchor], (at, layer): (Pt, usize)| {
        anchors
            .iter()
            .any(|a| a.at == at && a.layers & 1 << layer != 0)
    };
    let start = path.iter().rposition(|&p| on(sources, p)).unwrap_or(0);
    let end = path[start..]
        .iter()
        .position(|&p| on(goals, p))
        .map_or(path.len() - 1, |i| start + i);
    path[start..=end].to_vec()
}

fn pad_ref(board: &Board, index: usize) -> PadRef {
    let pad = &board.pads[index];
    PadRef {
        pad: pad.id.clone(),
        component: pad.component.clone(),
        pin: pad.number.clone(),
    }
}

/// Ein Netz, das zu routen ist, mit seinem Stand.
struct Job {
    name: String,
    params: Params,
    parts: Vec<Component>,
    tracks: usize,
    vias: usize,
}

impl Job {
    fn complete(&self) -> bool {
        self.parts.len() <= 1
    }

    /// Die Gruppe, die als nächste einen Anschluss suchen soll.
    ///
    /// Eine Gruppe, deren eigene Suche alle Wege geprüft hat, ist auch von
    /// außen nicht zu erreichen. Sind alle anderen Gruppen so, lohnt die
    /// Suche von dieser aus nicht.
    fn next(&self) -> Option<usize> {
        let reachable = |c: &Component| c.stuck != Some(Stuck::Blocked);
        let count = self.parts.iter().filter(|c| reachable(c)).count();
        self.parts
            .iter()
            .position(|c| !c.skip && c.tries < MAX_TRIES && count > usize::from(reachable(c)))
    }

    /// Es gibt eine Gruppe, die der Kern noch versuchen darf.
    fn open(&self) -> bool {
        !self.complete() && self.next().is_some()
    }

    /// Mindestens eine offene Verbindung ist nicht als unmöglich erkannt.
    fn search_limit(&self) -> bool {
        let unproven = self
            .parts
            .iter()
            .filter(|c| c.stuck != Some(Stuck::Blocked))
            .count();
        !self.complete() && unproven > 1
    }

    /// Summe der kürzesten Luftlinien jeder Gruppe zu einer anderen.
    fn gap(&self, board: &Board) -> u64 {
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

struct Router<'a> {
    board: &'a Board,
    world: World,
    result: RouteResult,
    cancel: &'a AtomicBool,
    deadline: Option<Instant>,
}

impl<'a> Router<'a> {
    /// Sucht einen Weg von `source` zu einer der anderen Gruppen. Liefert den
    /// Weg und die Gruppe, die er erreicht.
    /// Warum der Lauf jetzt enden soll, wenn er es soll.
    fn stop(&self) -> Option<End> {
        if self.cancel.load(Ordering::Relaxed) {
            Some(End::Cancelled)
        } else if self.deadline.is_some_and(|d| Instant::now() >= d) {
            Some(End::TimeLimit)
        } else {
            None
        }
    }

    fn connect(
        &self,
        params: Params,
        parts: &[Component],
        source: usize,
    ) -> Result<(Vec<(Pt, usize)>, usize), Stuck> {
        let source_box = anchor_bbox(&parts[source].anchors);
        let all_goals: Vec<Anchor> = parts
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != source)
            .flat_map(|(_, c)| c.anchors.iter().copied())
            .collect();
        let all_sources = &parts[source].anchors;
        let goals = nearest(all_goals.clone(), all_sources);
        let sources = nearest(all_sources.clone(), &goals);
        let span = source_box.union(anchor_bbox(&all_goals));
        let near = source_box.union(anchor_bbox(&goals));
        let extent = (near.max.x - near.min.x).max(near.max.y - near.min.y);
        let window = near.expanded((extent / 3).max(3_000_000));
        let board_window = self
            .world
            .bounds
            .map_or(span, |b| b.union(span))
            .expanded(1_000_000);

        let same_layer = sources
            .iter()
            .any(|s| goals.iter().any(|g| s.layers & g.layers != 0));
        let multilayer = self.world.layer_count > 1;
        // Erst ohne Via (RK-012), dann mit, zuletzt auf der ganzen Platine.
        // Der letzte Versuch nimmt alle Anschlusspunkte, nicht nur die nächsten.
        // Nach einem Fehlschlag nur noch die ganze Platine, gründlicher als
        // zuvor (RK-050): Die Versuche im Fenster sind schon gescheitert.
        let level = parts[source].tries.min(MAX_TRIES - 1);
        let mut attempts = Vec::new();
        if level == 0 {
            if same_layer {
                attempts.push((window, false, BUDGET_WINDOW, LOCAL, false));
            }
            if multilayer {
                attempts.push((window, true, BUDGET_WINDOW, LOCAL, false));
            }
        }
        attempts.push((
            board_window,
            multilayer,
            BUDGET_BOARD << level,
            (3 * LOCAL) << level,
            true,
        ));

        let stop = || self.stop().is_some();
        let mut stuck = Stuck::Blocked;
        for (window, allow_via, budget, local, everything) in attempts {
            let (from, to) = if everything {
                (all_sources.as_slice(), all_goals.as_slice())
            } else {
                (sources.as_slice(), goals.as_slice())
            };
            let mut search = Search::new(&self.world, params, from, to, window, allow_via, local);
            match search.run(from, allow_via, budget, &stop) {
                Outcome::Found(path) => {
                    let path = trim(path, all_sources, &all_goals);
                    let end = path.last().expect("ein Weg hat ein Ende").0;
                    let reached = parts
                        .iter()
                        .enumerate()
                        .position(|(i, c)| i != source && c.anchors.iter().any(|a| a.at == end))
                        .expect("das Ziel gehört zu einer Gruppe");
                    return Ok((path, reached));
                }
                Outcome::Limit => stuck = Stuck::Limit,
                Outcome::Blocked => {}
                Outcome::Stopped => return Err(Stuck::Stopped),
            }
            if stop() {
                return Err(Stuck::Stopped);
            }
        }
        Err(stuck)
    }

    /// Trägt den Weg als Leiterbahnen und Vias ein. Liefert die neuen
    /// Anschlusspunkte und die Zahl der Leiterbahnen und Vias.
    fn lay(
        &mut self,
        name: &str,
        params: Params,
        path: &[(Pt, usize)],
    ) -> (Vec<Anchor>, usize, usize) {
        let layer_count = self.world.layer_count;
        let all = range_mask(0, layer_count - 1);
        let mut anchors = Vec::new();
        let (mut tracks, mut vias) = (0, 0);
        let mut run: Option<(Pt, Pt, usize)> = None;
        let mut finished: Vec<(Pt, Pt, usize)> = Vec::new();
        for pair in path.windows(2) {
            let ((a, la), (b, lb)) = (pair[0], pair[1]);
            if la != lb {
                finished.extend(run.take());
                vias += 1;
                anchors.push(Anchor { at: a, layers: all });
                self.result.vias.push(NewVia {
                    net: name.to_string(),
                    position: a,
                    diameter: params.via_diameter,
                    drill: params.via_drill,
                    layers: (
                        self.board.layers[0].name.clone(),
                        self.board.layers[layer_count - 1].name.clone(),
                    ),
                });
                self.world.add(Obstacle {
                    oct: Oct::capsule(a, a, params.via_diameter / 2 + params.via_diameter % 2),
                    layers: all,
                    net: params.net,
                    kind: Kind::Copper,
                });
                self.world.add(Obstacle {
                    oct: Oct::capsule(a, a, params.via_drill / 2 + params.via_drill % 2),
                    layers: all,
                    net: params.net,
                    kind: Kind::Hole,
                });
                continue;
            }
            let direction = ((b.x - a.x).signum(), (b.y - a.y).signum());
            match &mut run {
                Some((start, end, layer))
                    if *layer == la
                        && ((end.x - start.x).signum(), (end.y - start.y).signum())
                            == direction =>
                {
                    *end = b;
                }
                _ => {
                    finished.extend(run.take());
                    run = Some((a, b, la));
                }
            }
        }
        finished.extend(run);
        for (start, end, layer) in finished {
            tracks += 1;
            track_anchors(start, end, 1 << layer, &mut anchors);
            self.result.tracks.push(NewTrack {
                net: name.to_string(),
                layer: self.board.layers[layer].name.clone(),
                start,
                end,
                width: params.width,
            });
            self.world.add(Obstacle {
                oct: Oct::capsule(start, end, params.width / 2 + params.width % 2),
                layers: 1 << layer,
                net: params.net,
                kind: Kind::Copper,
            });
        }
        (anchors, tracks, vias)
    }

    /// Verbindet die Gruppen des Netzes, soweit es in diesem Durchgang geht.
    /// Endet vorzeitig, wenn der Lauf enden soll.
    fn route_job(&mut self, job: &mut Job) {
        while job.parts.len() > 1 && self.stop().is_none() {
            let Some(source) = job.next() else {
                break;
            };
            match self.connect(job.params, &job.parts, source) {
                Ok((path, reached)) => {
                    let (anchors, t, v) = self.lay(&job.name, job.params, &path);
                    job.tracks += t;
                    job.vias += v;
                    let other = job.parts.remove(reached);
                    let source = if reached < source { source - 1 } else { source };
                    let merged = &mut job.parts[source];
                    merged.anchors.extend(other.anchors);
                    merged.anchors.extend(anchors);
                    merged.pads.extend(other.pads);
                    // Die Gruppe ist eine andere geworden: Frühere
                    // Fehlschläge zählen für sie nicht mehr.
                    merged.stuck = None;
                    merged.tries = 0;
                }
                // Die Suche ist nicht zu Ende gekommen: kein Fehlschlag.
                Err(Stuck::Stopped) => break,
                Err(stuck) => {
                    let part = &mut job.parts[source];
                    part.stuck = Some(stuck);
                    part.tries += 1;
                    part.skip = true;
                }
            }
        }
    }

    fn report(&self, job: &Job) -> NetReport {
        let parts = &job.parts;
        // Jede übrige Gruppe meldet ihre kürzeste Luftlinie zu einer Gruppe davor.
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
        }
    }
}

/// Routet die genannten Netze mit den Vorgaben für die Einstellungen und
/// ohne Abbruch. Siehe `route_nets_with`.
pub fn route_nets(board: &Board, names: &[String]) -> Result<RouteResult, ModelError> {
    let cancel = AtomicBool::new(false);
    route_nets_with(
        board,
        names,
        &Options::default(),
        Control {
            cancel: &cancel,
            progress: &mut |_| {},
        },
    )
}

/// Routet die genannten Netze. Vorhandenes Kupfer bleibt unverändert
/// (RTE-001) und wird mitbenutzt (RTE-002).
///
/// Der Kern legt die Reihenfolge selbst fest (RK-051): Netze mit kurzen
/// Verbindungen zuerst. Sie haben die wenigsten Ausweichmöglichkeiten, und
/// sie versperren den anderen am wenigsten. Bei Gleichstand entscheidet der
/// Name, damit die Reihenfolge der Eingabe das Ergebnis nicht ändert (RK-075).
///
/// Was in einem Durchgang offen bleibt, versucht der nächste gründlicher
/// (RK-050). Der Lauf endet nach RK-070. Diese Stufe entfernt nie etwas:
/// Der letzte Stand ist deshalb immer auch der beste (RK-071).
pub fn route_nets_with(
    board: &Board,
    names: &[String],
    options: &Options,
    control: Control,
) -> Result<RouteResult, ModelError> {
    let layers = Layers {
        index: board
            .layers
            .iter()
            .enumerate()
            .map(|(i, l)| (l.name.as_str(), i))
            .collect(),
    };
    // Das Zeitlimit gilt für den ganzen Lauf, auch für die Vorbereitung.
    let deadline = options
        .time_limit_ms
        .map(|ms| Instant::now() + Duration::from_millis(ms));
    let nets = net_params(board);
    let world = build_world(board, &nets, &layers)?;
    let mut copper = connectivity::collect(board)?;
    let mut router = Router {
        board,
        world,
        result: RouteResult::default(),
        cancel: control.cancel,
        deadline,
    };
    let progress = control.progress;

    // Je Name der Eingabe ein Netz zum Routen oder gleich seine Meldung.
    let mut jobs: Vec<Job> = Vec::new();
    let mut slots: Vec<Result<usize, NetReport>> = Vec::new();
    for name in names {
        let slot = match (copper.remove(name), nets.ids.get(name)) {
            (Some(items), Some(&id)) if !board.layers.is_empty() => {
                let params = nets.params[id as usize];
                if params.via_drill >= params.via_diameter {
                    return Err(ModelError::InvalidVia {
                        net: name.clone(),
                        diameter: params.via_diameter,
                        drill: params.via_drill,
                    });
                }
                jobs.push(Job {
                    name: name.clone(),
                    params,
                    parts: components(board, &connectivity::group(items), &layers)?,
                    tracks: 0,
                    vias: 0,
                });
                Ok(jobs.len() - 1)
            }
            _ => Err(NetReport {
                name: name.clone(),
                // Ein Netz ohne Kupfer hat nichts zu verbinden. Ein Name, den
                // die Platine nicht kennt, ist dagegen nicht geroutet.
                found: nets.ids.contains_key(name),
                complete: nets.ids.contains_key(name),
                search_limit: false,
                tracks: 0,
                vias: 0,
                open: Vec::new(),
            }),
        };
        slots.push(slot);
    }

    let total = jobs.len();
    let mut end = None;
    let mut stagnant = 0;
    while end.is_none() {
        for part in jobs.iter_mut().flat_map(|job| job.parts.iter_mut()) {
            part.skip = false;
        }
        let mut order: Vec<(u64, usize)> = jobs
            .iter()
            .enumerate()
            .filter(|(_, job)| job.open())
            .map(|(i, job)| (job.gap(board), i))
            .collect();
        if order.is_empty() {
            end = Some(End::Passes);
            break;
        }
        if router.result.passes >= options.max_passes {
            end = Some(End::Passes);
            break;
        }
        if router.result.passes > 0 && stagnant >= options.stagnation_passes.max(1) {
            end = Some(End::Stagnation);
            break;
        }
        order.sort_by(|a, b| (a.0, &jobs[a.1].name).cmp(&(b.0, &jobs[b.1].name)));
        router.result.passes += 1;
        let mut improved = false;
        for (index, &(_, i)) in order.iter().enumerate() {
            if let Some(reason) = router.stop() {
                end = Some(reason);
                break;
            }
            progress(&Progress {
                pass: router.result.passes,
                net: &jobs[i].name,
                index: index + 1,
                count: order.len(),
                complete: jobs.iter().filter(|job| job.complete()).count(),
                total,
            });
            let job = &mut jobs[i];
            let before = job.parts.len();
            router.route_job(job);
            improved |= job.parts.len() < before;
            if let Some(reason) = router.stop() {
                if !job.complete() {
                    router.result.active = Some(job.name.clone());
                }
                end = Some(reason);
                break;
            }
        }
        stagnant = if improved { 0 } else { stagnant + 1 };
    }
    router.result.nets = slots
        .into_iter()
        .map(|slot| match slot {
            Ok(i) => router.report(&jobs[i]),
            Err(report) => report,
        })
        .collect();
    // Ist alles verbunden, zählt das, auch wenn im selben Augenblick ein
    // Abbruch oder das Zeitlimit kam. Ein Name, den die Platine nicht
    // kennt, ist nicht verbunden.
    router.result.end = if router.result.nets.iter().all(|net| net.complete) {
        router.result.active = None;
        End::Complete
    } else {
        end.unwrap_or(End::Passes)
    };
    router.result.crossed_zones = crossed_zones(board, &router.result);
    Ok(router.result)
}

fn crossed_zones(board: &Board, result: &RouteResult) -> Vec<String> {
    let mut crossed = std::collections::BTreeSet::new();
    for zone in &board.zones {
        if zone.net.is_empty() || crossed.contains(&zone.net) {
            continue;
        }
        let hit = zone.fills.iter().any(|fill| {
            let islands: Vec<Polygon> = fill
                .polygons
                .iter()
                .filter_map(|p| {
                    let mut rings = vec![p.outline.clone()];
                    rings.extend(p.holes.iter().cloned());
                    Polygon::new(&rings)
                })
                .collect();
            let tracks = result
                .tracks
                .iter()
                .filter(|t| t.net != zone.net && t.layer == fill.layer)
                .any(|t| {
                    islands
                        .iter()
                        .any(|i| i.near_segment(t.start, t.end, t.width / 2))
                });
            // Ein durchgehendes Via trifft jede Lage.
            tracks
                || result.vias.iter().filter(|v| v.net != zone.net).any(|v| {
                    islands
                        .iter()
                        .any(|i| i.intersects_circle(v.position, v.diameter / 2))
                })
        });
        if hit {
            crossed.insert(zone.net.clone());
        }
    }
    crossed.into_iter().collect()
}
