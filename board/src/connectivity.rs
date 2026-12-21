//! Determines which copper of a net is electrically connected.
//!
//! The rules follow the ratsnest of KiCad and are checked against KiCad 10:
//! - Two pieces of copper of the same net are connected if they overlap on a
//!   common layer. That applies to tracks, vias, pads and to graphics on
//!   copper layers that belong to a net.
//! - A filled copper zone connects pads and vias whose copper it touches, and
//!   tracks whose end lies in it (RTE-011). Every island of a copper zone
//!   counts on its own. Two zones of the same net that adjoin are connected.
//!
//! @relation(RTE-011, scope=file)

use crate::error::ModelError;
use crate::geom::{flatten_arc, point_near_polyline, polylines_near, segments, BBox, Polygon, Pt};
use crate::model::{Board, PolygonData, ZoneConnection};
use std::collections::{BTreeMap, HashMap};

/// Largest deviation between an arc and its chords in nanometres.
const ARC_ERROR_NM: f64 = 1_000.0;

/// Largest number of copper layers (RK-092). KiCad knows this many: F.Cu, 30
/// inner layers and B.Cu. The core keeps layers as a bit mask in 32 bits.
///
/// @relation(RK-092, scope=function)
pub const MAX_LAYERS: usize = 32;

/// Checks that the board has at most [`MAX_LAYERS`] copper layers (RK-092).
pub fn check_layers(board: &Board) -> Result<(), ModelError> {
    match board.layers.len() {
        count if count > MAX_LAYERS => Err(ModelError::TooManyLayers { count }),
        _ => Ok(()),
    }
}

/// Where a piece of copper comes from. The index points into the list of the
/// board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopperSource {
    /// A pad, index into `Board::pads`.
    Pad(usize),
    /// A track, index into `Board::tracks`.
    Track(usize),
    /// A via, index into `Board::vias`.
    Via(usize),
    /// An island of a copper zone.
    Zone(usize),
    /// A graphic on a copper layer, index into `Board::graphics`.
    Graphic(usize),
}

enum Shape {
    /// Polyline with radius: track, arc or (one point) via.
    Stroke {
        points: Vec<Pt>,
        radius: i64,
    },
    Polygons(Vec<Polygon>),
}

struct Part {
    /// First and last layer as index into the stackup.
    layers: (usize, usize),
    shape: Shape,
    bbox: BBox,
}

/// A piece of copper of a net.
pub struct CopperItem {
    /// The item of the board this copper comes from.
    pub source: CopperSource,
    parts: Vec<Part>,
    /// Ends of a track. Only with them it connects to a copper zone.
    anchors: Vec<Pt>,
    bbox: BBox,
    /// Length of the track in nanometres, otherwise 0.
    pub length: f64,
    /// Kind of connection to copper zones (RK-035): at the pad its own, at
    /// the island the default of its zone.
    ///
    /// @relation(RK-035, scope=function)
    island: Option<ZoneConnection>,
}

impl CopperItem {
    /// The smallest rectangle around the copper of the item on all its layers.
    pub fn bbox(&self) -> BBox {
        self.bbox
    }

    /// Does the copper of the two items touch?
    pub fn touches(&self, other: &CopperItem) -> bool {
        self.bbox.intersects(&other.bbox) && connected(self, other)
    }

    /// Does the point lie in the copper of the item on the layer?
    pub fn holds(&self, p: Pt, layer: usize) -> bool {
        self.parts
            .iter()
            .any(|part| part.layers.0 <= layer && layer <= part.layers.1 && hits(p, part))
    }

    /// The first common layer on which the copper of the two items lies
    /// closer together than `gap` (RK-074). With a `gap` of at most 0 only
    /// copper that touches or overlaps counts.
    ///
    /// @relation(RK-074, scope=function)
    pub fn closer_than(&self, other: &CopperItem, gap: i64) -> Option<usize> {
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
                if within(a, b, reach) {
                    return Some(a.layers.0.max(b.layers.0));
                }
            }
        }
        None
    }

    /// The first layer on which the copper of the item lies closer than `gap`
    /// to the segment `a`-`b` (RK-074).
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

    /// Layer and outline if the item is the island of a copper zone.
    pub fn island(&self) -> Option<(usize, &Polygon)> {
        match (self.source, self.parts.first()) {
            (CopperSource::Zone(_), Some(part)) => match &part.shape {
                Shape::Polygons(polygons) => polygons.first().map(|p| (part.layers.0, p)),
                Shape::Stroke { .. } => None,
            },
            _ => None,
        }
    }
}

/// The copper of a net and its connected groups.
pub struct NetCopper {
    /// The pieces of copper of the net.
    pub items: Vec<CopperItem>,
    /// Group per item, the same number means electrically connected.
    pub group: Vec<usize>,
}

/// The number of every copper layer of the board by its name.
pub fn layer_map(board: &Board) -> HashMap<&str, usize> {
    board
        .layers
        .iter()
        .enumerate()
        .map(|(i, l)| (l.name.as_str(), i))
        .collect()
}

/// The number of the layer `name`. `item` names in the error the item that
/// uses it.
pub fn layer_index(
    layers: &HashMap<&str, usize>,
    name: &str,
    item: &str,
) -> Result<usize, ModelError> {
    layers
        .get(name)
        .copied()
        .ok_or_else(|| ModelError::UnknownLayer {
            layer: name.to_string(),
            item: item.to_string(),
        })
}

/// The polygons of the board with their holes. Degenerate ones are dropped.
pub fn build_polygons(data: &[PolygonData]) -> Vec<Polygon> {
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

/// The polygons as copper on one layer. `None` if none remains.
fn polygon_part(data: &[PolygonData], layer: usize) -> Option<Part> {
    let polygons = build_polygons(data);
    let bbox = polygons_bbox(&polygons)?;
    Some(Part {
        layers: (layer, layer),
        shape: Shape::Polygons(polygons),
        bbox,
    })
}

/// Collects the copper of all nets. Items without a net are dropped.
pub fn collect(board: &Board) -> Result<BTreeMap<String, Vec<CopperItem>>, ModelError> {
    check_layers(board)?;
    let layers = layer_map(board);
    let mut nets: BTreeMap<String, Vec<CopperItem>> = BTreeMap::new();

    for (index, pad) in board.pads.iter().enumerate() {
        if pad.net.is_empty() {
            continue;
        }
        let mut parts = Vec::new();
        for shape in &pad.shapes {
            let layer = layer_index(&layers, &shape.layer, &pad.id)?;
            parts.extend(polygon_part(&shape.polygons, layer));
        }
        let bbox = parts.iter().map(|p| p.bbox).fold(
            BBox {
                min: pad.position,
                max: pad.position,
            },
            BBox::union,
        );
        nets.entry(pad.net.clone()).or_default().push(CopperItem {
            source: CopperSource::Pad(index),
            parts,
            anchors: vec![pad.position],
            bbox,
            length: 0.0,
            island: pad.zone_connection,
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
            .expect("a track has two points")
            .expanded(radius);
        nets.entry(track.net.clone()).or_default().push(CopperItem {
            source: CopperSource::Track(index),
            parts: vec![Part {
                layers: (layer, layer),
                shape: Shape::Stroke { points, radius },
                bbox,
            }],
            anchors: vec![track.start, track.end],
            bbox,
            length,
            island: None,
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
        nets.entry(via.net.clone()).or_default().push(CopperItem {
            source: CopperSource::Via(index),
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
            island: None,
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
                nets.entry(zone.net.clone()).or_default().push(CopperItem {
                    source: CopperSource::Zone(index),
                    parts: vec![Part {
                        layers: (layer, layer),
                        shape: Shape::Polygons(vec![island]),
                        bbox,
                    }],
                    anchors: Vec::new(),
                    bbox,
                    length: 0.0,
                    island: zone.pad_connection,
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
        parts.extend(polygon_part(&graphic.polygons, layer));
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
        nets.entry(graphic.net.clone())
            .or_default()
            .push(CopperItem {
                source: CopperSource::Graphic(index),
                parts,
                anchors,
                bbox,
                length: 0.0,
                island: None,
            });
    }
    Ok(nets)
}

/// Does the point `anchor` lie in the copper `part`?
fn hits(anchor: Pt, part: &Part) -> bool {
    if !part.bbox.contains(anchor) {
        return false;
    }
    match &part.shape {
        Shape::Stroke { points, radius } => point_near_polyline(anchor, points, *radius),
        Shape::Polygons(polygons) => polygons.iter().any(|p| p.contains(anchor)),
    }
}

/// Does the copper of the two parts overlap?
///
/// As in KiCad, copper that touches only in one point does not connect for
/// tracks and vias. Polygons that adjoin count as connected: that is how
/// neighbouring copper zones of the same net lie.
fn collide(a: &Part, b: &Part) -> bool {
    within(a, b, -1)
}

/// Is the copper of the two pieces at most `reach` apart? With -1 it has to
/// touch or overlap: polylines must then not merely graze each other,
/// polygons count already when they adjoin.
fn within(a: &Part, b: &Part, reach: i64) -> bool {
    match (&a.shape, &b.shape) {
        (Shape::Polygons(pa), Shape::Polygons(pb)) => pa.iter().any(|x| {
            pb.iter().any(|y| match reach {
                ..0 => x.intersects(y),
                _ => x.near(y, reach),
            })
        }),
        (
            Shape::Stroke {
                points: pa,
                radius: ra,
            },
            Shape::Stroke {
                points: pb,
                radius: rb,
            },
        ) => polylines_near(pa, pb, (ra + rb + reach).max(0)),
        (Shape::Stroke { points, radius }, Shape::Polygons(polygons))
        | (Shape::Polygons(polygons), Shape::Stroke { points, radius }) => {
            let r = (radius + reach).max(0);
            polygons
                .iter()
                .any(|polygon| segments(points).any(|(p, q)| polygon.near_segment(p, q, r)))
        }
    }
}

/// A pad that shall not connect to copper zones is not connected to the
/// island, even if an outdated fill still touches it (RK-035). The value at
/// the pad takes precedence over that at the zone. With thermal reliefs and
/// solid the fill decides: if no spoke reaches the pad, it does not touch it.
///
/// @relation(RK-035, scope=function)
fn kept_apart(a: &CopperItem, b: &CopperItem) -> bool {
    let (pad, zone) = match (a.source, b.source) {
        (CopperSource::Pad(_), CopperSource::Zone(_)) => (a, b),
        (CopperSource::Zone(_), CopperSource::Pad(_)) => (b, a),
        _ => return false,
    };
    pad.island.or(zone.island) == Some(ZoneConnection::None)
}

fn connected(a: &CopperItem, b: &CopperItem) -> bool {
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
                // A track connects to a copper zone only with an end.
                (CopperSource::Zone(_), CopperSource::Track(_)) => {
                    b.anchors.iter().any(|&p| hits(p, pa))
                }
                (CopperSource::Track(_), CopperSource::Zone(_)) => {
                    a.anchors.iter().any(|&p| hits(p, pb))
                }
                _ => collide(pa, pb),
            };
            if touching {
                return true;
            }
        }
    }
    false
}

/// Disjoint sets over the numbers 0 to `len` - 1.
pub struct UnionFind(Vec<usize>);

impl UnionFind {
    /// `len` sets with one number each.
    pub fn new(len: usize) -> UnionFind {
        UnionFind((0..len).collect())
    }

    /// The smallest number of the set that holds `i`.
    pub fn find(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    /// Joins the sets of `a` and `b`.
    pub fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        // The smaller number wins so that the result does not depend on the
        // order of the comparisons. During routing a group with copper of the
        // board thus stands under a number of it.
        if a != b {
            self.0[a.max(b)] = a.min(b);
        }
    }
}

/// Combines the copper of a net into connected groups.
pub fn group(items: Vec<CopperItem>) -> NetCopper {
    let mut uf = UnionFind::new(items.len());
    // Sorted by the left edge, every item has to be compared only with those
    // that begin before its right edge.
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
