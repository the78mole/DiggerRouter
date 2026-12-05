//! Bestimmt, welches Kupfer eines Netzes elektrisch zusammenhängt.
//!
//! Die Regeln folgen dem Ratsnest von KiCad und sind gegen KiCad 10 geprüft:
//! - Zwei Stücke Kupfer desselben Netzes sind verbunden, wenn sie sich auf
//!   einer gemeinsamen Lage überlappen. Das gilt für Leiterbahnen, Vias,
//!   Pads und für Grafik auf Kupferlagen, die zu einem Netz gehört.
//! - Eine gefüllte Kupferfläche verbindet Pads und Vias, deren Kupfer sie
//!   berührt, und Leiterbahnen, deren Ende in ihr liegt (RTE-011). Jede Insel
//!   einer Kupferfläche zählt für sich. Zwei Flächen desselben Netzes, die
//!   aneinanderstoßen, sind verbunden.
//!
//! @relation(RTE-011, scope=file)

use crate::geom::{flatten_arc, point_near_polyline, polylines_near, segments, BBox, Polygon, Pt};
use crate::model::{Board, PolygonData, ZoneConnection};
use std::collections::{BTreeMap, HashMap};

/// Größte Abweichung zwischen einem Bogen und seinen Sehnen in Nanometern.
const ARC_ERROR_NM: f64 = 1_000.0;

#[derive(Debug)]
pub enum ModelError {
    UnknownLayer {
        layer: String,
        item: String,
    },
    /// Die Platine hat mehr Kupferlagen, als der Kern verwaltet.
    TooManyLayers {
        count: usize,
    },
    /// Die Bohrung eines Vias ist nicht kleiner als sein Durchmesser.
    InvalidVia {
        net: String,
        diameter: i64,
        drill: i64,
    },
}

impl std::fmt::Display for ModelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ModelError::UnknownLayer { layer, item } => {
                write!(f, "Element {item} liegt auf der unbekannten Lage {layer:?}")
            }
            ModelError::TooManyLayers { count } => write!(
                f,
                "Die Platine hat {count} Kupferlagen. DiggerRouter verwaltet höchstens {MAX_LAYERS}."
            ),
            ModelError::InvalidVia {
                net,
                diameter,
                drill,
            } => write!(
                f,
                "Die Netzklasse von {net:?} verlangt Vias mit {} mm Durchmesser und {} mm Bohrung. \
                 Die Bohrung muss kleiner sein als das Via.",
                *diameter as f64 / 1e6,
                *drill as f64 / 1e6
            ),
        }
    }
}

impl std::error::Error for ModelError {}

/// Größte Zahl von Kupferlagen (RK-092). So viele kennt KiCad: F.Cu, 30
/// Innenlagen und B.Cu. Der Kern führt Lagen als Bitmaske in 32 Bit.
///
/// @relation(RK-092, scope=function)
pub const MAX_LAYERS: usize = 32;

pub fn check_layers(board: &Board) -> Result<(), ModelError> {
    match board.layers.len() {
        count if count > MAX_LAYERS => Err(ModelError::TooManyLayers { count }),
        _ => Ok(()),
    }
}

/// Woher ein Stück Kupfer stammt. Der Index zeigt in die Liste der Platine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Pad(usize),
    Track(usize),
    Via(usize),
    /// Eine Insel einer Kupferfläche.
    Zone(usize),
    Graphic(usize),
}

enum Shape {
    /// Linienzug mit Radius: Leiterbahn, Bogen oder (ein Punkt) Via.
    Stroke {
        points: Vec<Pt>,
        radius: i64,
    },
    Polygons(Vec<Polygon>),
}

struct Part {
    /// Erste und letzte Lage als Index in den Lagenaufbau.
    layers: (usize, usize),
    shape: Shape,
    bbox: BBox,
}

/// Ein Stück Kupfer eines Netzes.
pub struct Item {
    pub source: Source,
    parts: Vec<Part>,
    /// Enden einer Leiterbahn. Nur mit ihnen schließt sie an eine
    /// Kupferfläche an.
    anchors: Vec<Pt>,
    bbox: BBox,
    /// Länge der Leiterbahn in Nanometern, sonst 0.
    pub length: f64,
    /// Anschlussart an Kupferflächen (RK-035): am Pad seine eigene, an der
    /// Insel die Vorgabe ihrer Fläche.
    ///
    /// @relation(RK-035, scope=function)
    plane: Option<ZoneConnection>,
}

impl Item {
    pub fn bbox(&self) -> BBox {
        self.bbox
    }

    /// Berührt sich das Kupfer der beiden Elemente?
    pub fn touches(&self, other: &Item) -> bool {
        self.bbox.intersects(&other.bbox) && connected(self, other)
    }

    /// Liegt der Punkt auf der Lage im Kupfer des Elements?
    pub fn holds(&self, p: Pt, layer: usize) -> bool {
        self.parts
            .iter()
            .any(|part| part.layers.0 <= layer && layer <= part.layers.1 && hits(p, part))
    }

    /// Die erste gemeinsame Lage, auf der das Kupfer der beiden Elemente
    /// näher als `gap` beieinander liegt (RK-074). Mit einem `gap` von
    /// höchstens 0 zählt nur Kupfer, das sich berührt oder überlappt.
    ///
    /// @relation(RK-074, scope=function)
    pub fn closer_than(&self, other: &Item, gap: i64) -> Option<usize> {
        let gap = gap.max(1);
        if !self.bbox.expanded(gap).intersects(&other.bbox) {
            return None;
        }
        let reach = gap - 1;
        for a in &self.parts {
            for b in &other.parts {
                if a.layers.0 > b.layers.1 || b.layers.0 > a.layers.1 {
                    continue;
                }
                if !a.bbox.expanded(gap).intersects(&b.bbox) {
                    continue;
                }
                let near = match (&a.shape, &b.shape) {
                    (Shape::Polygons(pa), Shape::Polygons(pb)) => {
                        pa.iter().any(|x| pb.iter().any(|y| x.near(y, reach)))
                    }
                    (
                        Shape::Stroke {
                            points: pa,
                            radius: ra,
                        },
                        Shape::Stroke {
                            points: pb,
                            radius: rb,
                        },
                    ) => polylines_near(pa, pb, ra + rb + reach),
                    (Shape::Stroke { points, radius }, Shape::Polygons(polygons))
                    | (Shape::Polygons(polygons), Shape::Stroke { points, radius }) => {
                        polygons.iter().any(|polygon| {
                            segments(points)
                                .any(|(p, q)| polygon.near_segment(p, q, radius + reach))
                        })
                    }
                };
                if near {
                    return Some(a.layers.0.max(b.layers.0));
                }
            }
        }
        None
    }

    /// Die erste Lage, auf der das Kupfer des Elements näher als `gap` an
    /// der Strecke `a`-`b` liegt (RK-074).
    ///
    /// @relation(RK-074, scope=function)
    pub fn closer_to_line(&self, a: Pt, b: Pt, gap: i64) -> Option<usize> {
        let line = BBox::of_points([a, b])?;
        if gap <= 0 || !self.bbox.expanded(gap).intersects(&line) {
            return None;
        }
        let reach = gap - 1;
        self.parts
            .iter()
            .find(|part| match &part.shape {
                Shape::Stroke { points, radius } => polylines_near(points, &[a, b], radius + reach),
                Shape::Polygons(polygons) => polygons
                    .iter()
                    .any(|polygon| polygon.near_segment(a, b, reach)),
            })
            .map(|part| part.layers.0)
    }

    /// Lage und Umriss, wenn das Element die Insel einer Kupferfläche ist.
    pub fn island(&self) -> Option<(usize, &Polygon)> {
        match (self.source, self.parts.first()) {
            (Source::Zone(_), Some(part)) => match &part.shape {
                Shape::Polygons(polygons) => polygons.first().map(|p| (part.layers.0, p)),
                Shape::Stroke { .. } => None,
            },
            _ => None,
        }
    }
}

/// Das Kupfer eines Netzes und seine zusammenhängenden Gruppen.
pub struct NetCopper {
    pub items: Vec<Item>,
    /// Gruppe je Element, gleiche Zahl heißt elektrisch verbunden.
    pub group: Vec<usize>,
}

fn layer_index(layers: &HashMap<&str, usize>, name: &str, item: &str) -> Result<usize, ModelError> {
    layers
        .get(name)
        .copied()
        .ok_or_else(|| ModelError::UnknownLayer {
            layer: name.to_string(),
            item: item.to_string(),
        })
}

fn build_polygons(data: &[PolygonData]) -> Vec<Polygon> {
    data.iter()
        .filter_map(|p| {
            let mut rings = Vec::with_capacity(1 + p.holes.len());
            rings.push(p.outline.clone());
            rings.extend(p.holes.iter().cloned());
            Polygon::new(&rings)
        })
        .collect()
}

fn polygons_bbox(polygons: &[Polygon]) -> Option<BBox> {
    polygons.iter().map(Polygon::bbox).reduce(BBox::union)
}

/// Sammelt das Kupfer aller Netze. Elemente ohne Netz entfallen.
pub fn collect(board: &Board) -> Result<BTreeMap<String, Vec<Item>>, ModelError> {
    check_layers(board)?;
    let layers: HashMap<&str, usize> = board
        .layers
        .iter()
        .enumerate()
        .map(|(i, l)| (l.name.as_str(), i))
        .collect();
    let mut nets: BTreeMap<String, Vec<Item>> = BTreeMap::new();

    for (index, pad) in board.pads.iter().enumerate() {
        if pad.net.is_empty() {
            continue;
        }
        let mut parts = Vec::new();
        for shape in &pad.shapes {
            let layer = layer_index(&layers, &shape.layer, &pad.id)?;
            let polygons = build_polygons(&shape.polygons);
            if let Some(bbox) = polygons_bbox(&polygons) {
                parts.push(Part {
                    layers: (layer, layer),
                    shape: Shape::Polygons(polygons),
                    bbox,
                });
            }
        }
        let bbox = parts.iter().map(|p| p.bbox).fold(
            BBox {
                min: pad.position,
                max: pad.position,
            },
            BBox::union,
        );
        nets.entry(pad.net.clone()).or_default().push(Item {
            source: Source::Pad(index),
            parts,
            anchors: vec![pad.position],
            bbox,
            length: 0.0,
            plane: pad.zone_connection,
        });
    }

    for (index, track) in board.tracks.iter().enumerate() {
        if track.net.is_empty() {
            continue;
        }
        let layer = layer_index(&layers, &track.layer, &track.id)?;
        let (points, length) = match track.mid {
            Some(mid) => {
                let arc = flatten_arc(track.start, mid, track.end, ARC_ERROR_NM);
                (arc.points, arc.length)
            }
            None => (vec![track.start, track.end], track.start.dist(track.end)),
        };
        let radius = track.width / 2;
        let bbox = BBox::of_points(points.iter().copied())
            .expect("eine Leiterbahn hat zwei Punkte")
            .expanded(radius);
        nets.entry(track.net.clone()).or_default().push(Item {
            source: Source::Track(index),
            parts: vec![Part {
                layers: (layer, layer),
                shape: Shape::Stroke { points, radius },
                bbox,
            }],
            anchors: vec![track.start, track.end],
            bbox,
            length,
            plane: None,
        });
    }

    for (index, via) in board.vias.iter().enumerate() {
        if via.net.is_empty() {
            continue;
        }
        let a = layer_index(&layers, &via.layers.0, &via.id)?;
        let b = layer_index(&layers, &via.layers.1, &via.id)?;
        let radius = via.diameter / 2;
        let bbox = BBox {
            min: via.position,
            max: via.position,
        }
        .expanded(radius);
        nets.entry(via.net.clone()).or_default().push(Item {
            source: Source::Via(index),
            parts: vec![Part {
                layers: (a.min(b), a.max(b)),
                shape: Shape::Stroke {
                    points: vec![via.position],
                    radius,
                },
                bbox,
            }],
            anchors: vec![via.position],
            bbox,
            length: 0.0,
            plane: None,
        });
    }

    for (index, zone) in board.zones.iter().enumerate() {
        if zone.net.is_empty() {
            continue;
        }
        for fill in &zone.fills {
            let layer = layer_index(&layers, &fill.layer, &zone.id)?;
            for island in build_polygons(&fill.polygons) {
                let bbox = island.bbox();
                nets.entry(zone.net.clone()).or_default().push(Item {
                    source: Source::Zone(index),
                    parts: vec![Part {
                        layers: (layer, layer),
                        shape: Shape::Polygons(vec![island]),
                        bbox,
                    }],
                    anchors: Vec::new(),
                    bbox,
                    length: 0.0,
                    plane: zone.pad_connection,
                });
            }
        }
    }

    for (index, graphic) in board.graphics.iter().enumerate() {
        if graphic.net.is_empty() {
            continue;
        }
        let layer = layer_index(&layers, &graphic.layer, &graphic.id)?;
        let mut parts = Vec::new();
        let mut anchors = Vec::new();
        let polygons = build_polygons(&graphic.polygons);
        if let Some(bbox) = polygons_bbox(&polygons) {
            parts.push(Part {
                layers: (layer, layer),
                shape: Shape::Polygons(polygons),
                bbox,
            });
        }
        for stroke in &graphic.strokes {
            let Some(bbox) = BBox::of_points(stroke.points.iter().copied()) else {
                continue;
            };
            let radius = stroke.width / 2;
            anchors.extend(stroke.points.iter().copied());
            parts.push(Part {
                layers: (layer, layer),
                shape: Shape::Stroke {
                    points: stroke.points.clone(),
                    radius,
                },
                bbox: bbox.expanded(radius),
            });
        }
        let Some(bbox) = parts.iter().map(|p| p.bbox).reduce(BBox::union) else {
            continue;
        };
        nets.entry(graphic.net.clone()).or_default().push(Item {
            source: Source::Graphic(index),
            parts,
            anchors,
            bbox,
            length: 0.0,
            plane: None,
        });
    }
    Ok(nets)
}

/// Liegt der Punkt `anchor` im Kupfer `part`?
fn hits(anchor: Pt, part: &Part) -> bool {
    if !part.bbox.contains(anchor) {
        return false;
    }
    match &part.shape {
        Shape::Stroke { points, radius } => point_near_polyline(anchor, points, *radius),
        Shape::Polygons(polygons) => polygons.iter().any(|p| p.contains(anchor)),
    }
}

/// Überlappt sich das Kupfer der beiden Teile?
///
/// Wie in KiCad schließt Kupfer, das sich nur in einem Punkt berührt, bei
/// Leiterbahnen und Vias nicht an. Polygone, die aneinanderstoßen, zählen als
/// verbunden: So liegen benachbarte Kupferflächen desselben Netzes.
fn collide(a: &Part, b: &Part) -> bool {
    match (&a.shape, &b.shape) {
        (Shape::Polygons(pa), Shape::Polygons(pb)) => {
            pa.iter().any(|x| pb.iter().any(|y| x.intersects(y)))
        }
        (
            Shape::Stroke {
                points: pa,
                radius: ra,
            },
            Shape::Stroke {
                points: pb,
                radius: rb,
            },
        ) => polylines_near(pa, pb, (ra + rb - 1).max(0)),
        (Shape::Stroke { points, radius }, Shape::Polygons(polygons))
        | (Shape::Polygons(polygons), Shape::Stroke { points, radius }) => {
            let reach = (radius - 1).max(0);
            polygons
                .iter()
                .any(|polygon| segments(points).any(|(p, q)| polygon.near_segment(p, q, reach)))
        }
    }
}

/// Ein Pad, das an Kupferflächen nicht anschließen soll, ist mit der Insel
/// nicht verbunden, auch wenn eine veraltete Füllung es noch berührt
/// (RK-035). Die Angabe am Pad geht vor der an der Fläche. Mit Wärmefallen
/// und vollflächig entscheidet die Füllung: Erreicht kein Steg das Pad,
/// berührt sie es nicht.
///
/// @relation(RK-035, scope=function)
fn kept_apart(a: &Item, b: &Item) -> bool {
    let (pad, zone) = match (a.source, b.source) {
        (Source::Pad(_), Source::Zone(_)) => (a, b),
        (Source::Zone(_), Source::Pad(_)) => (b, a),
        _ => return false,
    };
    pad.plane.or(zone.plane) == Some(ZoneConnection::None)
}

fn connected(a: &Item, b: &Item) -> bool {
    if kept_apart(a, b) {
        return false;
    }
    for pa in &a.parts {
        for pb in &b.parts {
            if pa.layers.0 > pb.layers.1 || pb.layers.0 > pa.layers.1 {
                continue;
            }
            if !pa.bbox.intersects(&pb.bbox) {
                continue;
            }
            let touching = match (a.source, b.source) {
                // Eine Leiterbahn schließt nur mit einem Ende an eine
                // Kupferfläche an.
                (Source::Zone(_), Source::Track(_)) => b.anchors.iter().any(|&p| hits(p, pa)),
                (Source::Track(_), Source::Zone(_)) => a.anchors.iter().any(|&p| hits(p, pb)),
                _ => collide(pa, pb),
            };
            if touching {
                return true;
            }
        }
    }
    false
}

struct UnionFind(Vec<usize>);

impl UnionFind {
    fn find(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        // Die kleinere Nummer gewinnt, damit das Ergebnis nicht von der
        // Reihenfolge der Vergleiche abhängt.
        if a != b {
            self.0[a.max(b)] = a.min(b);
        }
    }
}

/// Fasst das Kupfer eines Netzes zu verbundenen Gruppen zusammen.
pub fn group(items: Vec<Item>) -> NetCopper {
    let mut uf = UnionFind((0..items.len()).collect());
    // Nach linkem Rand sortiert muss jedes Element nur mit denen verglichen
    // werden, die vor seinem rechten Rand beginnen.
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by_key(|&i| items[i].bbox.min.x);
    for (pos, &i) in order.iter().enumerate() {
        for &j in &order[pos + 1..] {
            if items[j].bbox.min.x > items[i].bbox.max.x {
                break;
            }
            if uf.find(i) == uf.find(j) {
                continue;
            }
            if items[i].bbox.intersects(&items[j].bbox) && connected(&items[i], &items[j]) {
                uf.union(i, j);
            }
        }
    }
    let group = (0..items.len()).map(|i| uf.find(i)).collect();
    NetCopper { items, group }
}
