//! Groups of connected copper of a net (`CopperGroup`) and their anchor points.
//!
//! @relation(RTE-002, RK-004, scope=file)

use super::net_rules::NetRules;
use super::obstacle_map::ObstacleMap;
use super::range_mask;
use super::search::{arrives, direction, exit_dirs, Anchor, TargetZone, ANY};
use super::setup::Layers;
use super::{ARC_ERROR_NM, NO_DIR};
use digger_board::connectivity::{self, build_polygons, CopperSource, NetCopper};
use digger_board::error::ModelError;
use digger_board::geom::{flatten_arc, BBox, Polygon, Pt};
use digger_board::model::Board;

/// Maximum number of anchor points per search, the nearest ones win.
const MAX_ANCHORS: usize = 96;

/// Why a group found no connection.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ConnectFailure {
    /// The search has checked all paths.
    Blocked,
    /// The search has used up its budget. There may be a path.
    Limit,
    /// The run ended during the search.
    Stopped,
}

/// Copper of a net that is already connected.
#[derive(Clone)]
pub(super) struct CopperGroup {
    pub(super) anchors: Vec<Anchor>,
    /// Endpoints as index into the pads of the board.
    pub(super) pads: Vec<usize>,
    /// Islands of copper zones that belong to the group.
    pub(super) areas: Vec<TargetZone>,
    /// From here the search last found no path.
    pub(super) stuck: Option<ConnectFailure>,
    /// Number of attempts without success (RK-073).
    ///
    /// @relation(RK-073, scope=function)
    pub(super) tries: u32,
    /// Do not try again in this pass.
    pub(super) skip: bool,
    /// The group is a single SMD pad: its dimensions.
    pub(super) lone: Option<LoneSmdPad>,
    /// Number of copper pieces of the group.
    pub(super) items: usize,
    /// At this state of the run shoving failed for the group: number of
    /// obstacles and of the pieces that gave way.
    pub(super) shove_failed: Option<(usize, usize)>,
}

/// An SMD pad that nothing is attached to yet.
#[derive(Clone, Copy)]
pub(super) struct LoneSmdPad {
    /// The bounding rectangle of the pad.
    bbox: BBox,
    pub(super) layer: usize,
}

impl LoneSmdPad {
    pub(super) fn short(&self) -> i64 {
        (self.bbox.max.x - self.bbox.min.x).min(self.bbox.max.y - self.bbox.min.y)
    }

    /// Steps from `a` in direction `(dx, dy)` up to the edge of the
    /// rectangle.
    pub(super) fn exit(&self, a: Pt, dx: i64, dy: i64) -> i64 {
        let side = |d: i64, at: i64, lo: i64, hi: i64| match d {
            1 => hi - at,
            -1 => at - lo,
            _ => i64::MAX,
        };
        side(dx, a.x, self.bbox.min.x, self.bbox.max.x)
            .min(side(dy, a.y, self.bbox.min.y, self.bbox.max.y))
            .max(0)
    }
}

/// Step size in which a stub with taper grows.
pub(super) const NECK_STEP: i64 = 50_000;

/// @relation(RK-032, RK-011, RK-015, scope=function)
pub(super) fn components(
    board: &Board,
    copper: &NetCopper,
    layers: &Layers,
    map: &ObstacleMap,
    rules: NetRules,
) -> Result<Vec<CopperGroup>, ModelError> {
    let mut by_group: std::collections::BTreeMap<usize, CopperGroup> = Default::default();
    for (item, &group) in copper.items.iter().zip(&copper.group) {
        let component = by_group.entry(group).or_insert_with(|| CopperGroup {
            anchors: Vec::new(),
            pads: Vec::new(),
            areas: Vec::new(),
            stuck: None,
            tries: 0,
            shove_failed: None,
            skip: false,
            lone: None,
            items: 0,
        });
        component.items += 1;
        match item.source {
            CopperSource::Pad(i) => {
                let pad = &board.pads[i];
                // The anchor point has to lie in the copper. For pads whose
                // copper lies next to their origin it is the centre of the
                // shape.
                for shape in &pad.shapes {
                    let layer = layers.get(&shape.layer, &pad.id)?;
                    let bbox = BBox::of_points(
                        shape
                            .polygons
                            .iter()
                            .flat_map(|p| p.outline.iter().copied()),
                    );
                    let smd = pad.drill.is_none();
                    for (at, dirs) in pad_anchors(pad, shape, map, &rules, layer) {
                        match component
                            .anchors
                            .iter_mut()
                            .find(|a| a.at == at && a.dirs == dirs)
                        {
                            Some(anchor) => anchor.layers |= 1 << layer,
                            None => component.anchors.push(Anchor {
                                at,
                                layers: 1 << layer,
                                dirs,
                            }),
                        }
                    }
                    if let (true, Some(bbox)) = (smd, bbox) {
                        component.lone = Some(LoneSmdPad { bbox, layer });
                    }
                }
                if !pad.no_connect {
                    component.pads.push(i);
                }
            }
            CopperSource::Track(i) => {
                let track = &board.tracks[i];
                let mask = 1 << layers.get(&track.layer, &track.id)?;
                if track.mid.is_none() {
                    track_anchors(track.start, track.end, mask, &mut component.anchors);
                } else if let Some(mid) = track.mid {
                    // On an arc the points of the approximation, at most 17.
                    let points = flatten_arc(track.start, mid, track.end, ARC_ERROR_NM).points;
                    let step = points.len().div_ceil(16).max(1);
                    let last = points.len() - 1;
                    for (i, &at) in points.iter().enumerate() {
                        if i % step == 0 || i == last {
                            component.anchors.push(Anchor {
                                at,
                                layers: mask,
                                dirs: ANY,
                            });
                        }
                    }
                }
            }
            CopperSource::Via(i) => {
                let via = &board.vias[i];
                let a = layers.get(&via.layers.0, &via.id)?;
                let b = layers.get(&via.layers.1, &via.id)?;
                component.anchors.push(Anchor {
                    at: via.position,
                    layers: range_mask(a, b),
                    dirs: ANY,
                });
            }
            CopperSource::Zone(_) => {
                if let Some((layer, polygon)) = item.island() {
                    component.areas.push(TargetZone {
                        layer,
                        polygon: polygon.clone(),
                    });
                }
            }
            CopperSource::Graphic(_) => {}
        }
    }
    // Copper without an endpoint does not have to be connected. A zone
    // without an endpoint stays as a target that pads can connect to
    // (RK-032).
    Ok(by_group
        .into_values()
        .filter(|c| (!c.pads.is_empty() && !c.anchors.is_empty()) || !c.areas.is_empty())
        .map(|mut c| {
            // Only a single SMD pad without further copper gets a stub
            // (RK-011, RK-015).
            if c.items != 1 || c.pads.len() != 1 {
                c.lone = None;
            }
            c
        })
        .collect())
}

/// The copper of a net as routing sees it. For a net class with loops across
/// copper zones the zones do not count: the core connects with tracks what
/// only the zone connects (RK-036).
///
/// @relation(RK-036, scope=function)
pub(super) fn without_zones(
    mut items: Vec<connectivity::CopperItem>,
    rules: &NetRules,
) -> Vec<connectivity::CopperItem> {
    if rules.zone_loops {
        items.retain(|item| !matches!(item.source, CopperSource::Zone(_)));
    }
    items
}

/// A point in the copper of a pad on one layer: its origin if that lies in
/// the copper, otherwise the centre of a shape.
fn pad_anchor(position: Pt, polygons: &[digger_board::model::PolygonData]) -> Option<Pt> {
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

/// Twice the area of the polygon.
fn area2(outline: &[Pt]) -> i128 {
    let n = outline.len();
    let sum: i128 = (0..n)
        .map(|i| {
            let (p, q) = (outline[i], outline[(i + 1) % n]);
            p.x as i128 * q.y as i128 - q.x as i128 * p.y as i128
        })
        .sum();
    sum.abs()
}

/// The bounding rectangle of the polygon if the polygon fills at least three
/// quarters of it. Rotated and angled shapes do not.
pub(super) fn rect_like(outline: &[Pt]) -> Option<BBox> {
    let b = BBox::of_points(outline.iter().copied())?;
    let (w, h) = (b.max.x - b.min.x, b.max.y - b.min.y);
    (area2(outline) / 2 * 4 >= w as i128 * h as i128 * 3).then_some(b)
}

/// A rotated rectangle: centre, direction of the long side as a unit vector
/// and the dimensions.
struct Slanted {
    center: Pt,
    axis: (f64, f64),
    long: i64,
    short: i64,
}

/// The rotated rectangle around the polygon, aligned with its longest edge,
/// if the polygon fills at least three quarters of it (RK-010). Rounded
/// corners do not interfere.
///
/// @relation(RK-010, scope=function)
fn slanted_rect(outline: &[Pt]) -> Option<Slanted> {
    let n = outline.len();
    let (a, b) = (0..n)
        .map(|i| (outline[i], outline[(i + 1) % n]))
        .max_by_key(|&(a, b)| a.dist2(b))?;
    let length = a.dist(b);
    if length <= 0.0 {
        return None;
    }
    let u = ((b.x - a.x) as f64 / length, (b.y - a.y) as f64 / length);
    let v = (-u.1, u.0);
    let along = |p: Pt, d: (f64, f64)| p.x as f64 * d.0 + p.y as f64 * d.1;
    let span = |d: (f64, f64)| {
        outline
            .iter()
            .map(|&p| along(p, d))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| {
                (lo.min(x), hi.max(x))
            })
    };
    let ((u0, u1), (v0, v1)) = (span(u), span(v));
    if (area2(outline) / 2) as f64 * 4.0 < (u1 - u0) * (v1 - v0) * 3.0 {
        return None;
    }
    let (mu, mv) = ((u0 + u1) / 2.0, (v0 + v1) / 2.0);
    let center = Pt::new(
        (mu * u.0 + mv * v.0).round() as i64,
        (mu * u.1 + mv * v.1).round() as i64,
    );
    // The longest edge of a rectangle is its long side.
    Some(Slanted {
        center,
        axis: u,
        long: (u1 - u0).round() as i64,
        short: (v1 - v0).round() as i64,
    })
}

/// The directions in which a track leaves a rotated pad at the two ends of
/// its axis (RK-010): if the axis lies on one of the eight directions, this
/// one and the two next to it. Otherwise the two directions between which it
/// lies.
///
/// @relation(RK-010, scope=function)
fn slanted_dirs(axis: (f64, f64)) -> (u8, u8) {
    let turns = axis.1.atan2(axis.0) / std::f64::consts::FRAC_PI_4;
    let nearest = turns.round();
    let ahead = if (turns - nearest).abs() < 0.02 {
        exit_dirs(nearest.rem_euclid(8.0) as u8)
    } else {
        let low = turns.floor().rem_euclid(8.0) as u8;
        1 << low | 1 << ((low + 1) % 8)
    };
    // At the other end the same directions, rotated by 180°.
    (ahead, ahead.rotate_left(4))
}

/// From this ratio of long to short side on a pad counts as elongated.
const ELONGATED: (i64, i64) = (3, 2);

/// The anchor points of a pad on one layer with their directions.
///
/// An elongated rectangular SMD pad gets one point per narrow side that a
/// track leaves only outwards (RK-010). If a point lies too close to the
/// board edge, it moves into the interior of the board as far as the copper
/// of the pad reaches (RK-019).
///
/// @relation(RK-010, RK-019, scope=function)
fn pad_anchors(
    pad: &digger_board::model::Pad,
    shape: &digger_board::model::LayerShape,
    map: &ObstacleMap,
    rules: &NetRules,
    layer: usize,
) -> Vec<(Pt, u8)> {
    let Some(center) = pad_anchor(pad.position, &shape.polygons) else {
        return Vec::new();
    };
    // An anchor point has to lie in the copper, also with holes and notches.
    let shapes = build_polygons(&shape.polygons);
    let copper = |at: Pt| shapes.iter().any(|s| s.contains(at));
    let free = |at: Pt| !map.track_blocked(rules, layer, at, at);
    let mut anchors = Vec::new();
    if let (None, [polygon]) = (pad.drill, shape.polygons.as_slice()) {
        if let Some(b) = rect_like(&polygon.outline) {
            let (w, h) = (b.max.x - b.min.x, b.max.y - b.min.y);
            let (short, long) = (w.min(h), w.max(h));
            if short > 0 && long * ELONGATED.1 >= short * ELONGATED.0 {
                let inset = (rules.width(layer) / 2).min(short / 4);
                let (cx, cy) = ((b.min.x + b.max.x) / 2, (b.min.y + b.max.y) / 2);
                let ends = if w > h {
                    [
                        (Pt::new(b.max.x - inset, cy), exit_dirs(0)),
                        (Pt::new(b.min.x + inset, cy), exit_dirs(4)),
                    ]
                } else {
                    [
                        (Pt::new(cx, b.max.y - inset), exit_dirs(2)),
                        (Pt::new(cx, b.min.y + inset), exit_dirs(6)),
                    ]
                };
                anchors.extend(ends.into_iter().filter(|&(at, _)| copper(at) && free(at)));
            }
        } else if let Some(slanted) = slanted_rect(&polygon.outline) {
            // A rotated pad: the same along its own axis.
            let Slanted {
                center,
                axis,
                long,
                short,
            } = slanted;
            if short > 0 && long * ELONGATED.1 >= short * ELONGATED.0 {
                let inset = (rules.width(layer) / 2).min(short / 4);
                let reach = (long / 2 - inset) as f64;
                let end = |sign: f64| {
                    Pt::new(
                        center.x + (sign * reach * axis.0).round() as i64,
                        center.y + (sign * reach * axis.1).round() as i64,
                    )
                };
                let (ahead, back) = slanted_dirs(axis);
                let ends = [(end(1.0), ahead), (end(-1.0), back)];
                anchors.extend(ends.into_iter().filter(|&(at, _)| copper(at) && free(at)));
            }
        }
    }
    if !anchors.is_empty() {
        return anchors;
    }
    // If both narrow sides are blocked, for instance at the board edge, only
    // the point in the centre without a fixed direction remains: the
    // connection then takes precedence (RK-019).
    if free(center) {
        return vec![(center, ANY)];
    }
    // The point in the copper that lies closest to the origin and at which a
    // track may end.
    let moved = shapes
        .iter()
        .flat_map(|polygon| {
            let b = polygon.bbox();
            const STEPS: i64 = 8;
            (0..=STEPS).flat_map(move |i| {
                (0..=STEPS).map(move |j| {
                    Pt::new(
                        b.min.x + (b.max.x - b.min.x) * i / STEPS,
                        b.min.y + (b.max.y - b.min.y) * j / STEPS,
                    )
                })
            })
        })
        .filter(|&at| copper(at) && free(at))
        .min_by_key(|&at| (at.dist2(center), at.x, at.y));
    vec![(moved.unwrap_or(center), ANY)]
}

/// Anchor points of a straight track: the ends and points along the way, so
/// that a branch does not have to run to the end (RK-004).
///
/// @relation(RK-004, scope=function)
pub(super) fn track_anchors(start: Pt, end: Pt, layers: u32, out: &mut Vec<Anchor>) {
    let pieces = ((start.dist(end) / 1e6) as i64).clamp(1, 64);
    for i in 0..=pieces {
        out.push(Anchor {
            at: Pt::new(
                start.x + (end.x - start.x) * i / pieces,
                start.y + (end.y - start.y) * i / pieces,
            ),
            layers,
            dirs: ANY,
        });
    }
}

pub(super) fn anchor_bbox(anchors: &[Anchor]) -> BBox {
    BBox::of_points(anchors.iter().map(|a| a.at)).expect("at least one anchor point")
}

/// The `MAX_ANCHORS` points that lie closest to one of the points in
/// `targets`.
pub(super) fn nearest(mut anchors: Vec<Anchor>, targets: &[Anchor]) -> Vec<Anchor> {
    if anchors.len() > MAX_ANCHORS {
        anchors.sort_by_cached_key(|a| {
            let distance = targets.iter().map(|t| a.at.dist2(t.at)).min().unwrap_or(0);
            (distance, a.at.x, a.at.y)
        });
        anchors.truncate(MAX_ANCHORS);
    }
    anchors
}

/// Shortens the path to the piece between the last point that still belongs
/// to the start and the first that already belongs to the target. Otherwise
/// new copper would lie on existing copper of the same net.
pub(super) fn trim(
    path: Vec<(Pt, usize)>,
    sources: &[Anchor],
    goals: &[Anchor],
) -> Vec<(Pt, usize)> {
    // Direction in which the path arrives at point `i` (`back`) or leaves it.
    // Across a layer change there is none.
    let dir = |i: usize, back: bool| {
        let other = if back { i.checked_sub(1) } else { Some(i + 1) };
        match other.and_then(|j| path.get(j)) {
            Some(&(q, layer)) if layer == path[i].1 => {
                if back {
                    direction(q, path[i].0)
                } else {
                    direction(path[i].0, q)
                }
            }
            _ => NO_DIR,
        }
    };
    let on = |anchors: &[Anchor], i: usize, back: bool| {
        let (at, layer) = path[i];
        anchors.iter().any(|a| {
            a.at == at
                && a.layers & 1 << layer != 0
                && if back {
                    arrives(a.dirs, dir(i, true))
                } else {
                    let leave = dir(i, false);
                    a.dirs == ANY || (leave != NO_DIR && a.dirs & 1 << leave != 0)
                }
        })
    };
    let start = (0..path.len())
        .rev()
        .find(|&i| on(sources, i, false))
        .unwrap_or(0);
    let end = (start + 1..path.len())
        .find(|&i| on(goals, i, true))
        .unwrap_or(path.len() - 1);
    path[start..=end].to_vec()
}
