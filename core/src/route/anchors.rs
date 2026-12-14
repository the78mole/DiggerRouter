//! Gruppen zusammenhängenden Kupfers eines Netzes (`Component`) und ihre
//! Anschlusspunkte.
//!
//! @relation(RTE-002, RK-004, scope=file)

use super::cost::Params;
use super::range_mask;
use super::search::{arrives, direction, exit_dirs, Anchor, Area, ANY};
use super::setup::Layers;
use super::world::World;
use super::{ARC_ERROR_NM, NO_DIR};
use crate::connectivity::{self, ModelError, NetCopper, Source};
use crate::geom::{flatten_arc, BBox, Polygon, Pt};
use crate::model::Board;

/// Höchstzahl der Anschlusspunkte je Suche, die nächsten gewinnen.
const MAX_ANCHORS: usize = 96;

/// Warum eine Gruppe keinen Anschluss fand.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Stuck {
    /// Die Suche hat alle Wege geprüft.
    Blocked,
    /// Die Suche hat ihr Budget verbraucht. Es kann einen Weg geben.
    Limit,
    /// Der Lauf endete während der Suche.
    Stopped,
}

/// Kupfer eines Netzes, das schon zusammenhängt.
#[derive(Clone)]
pub(super) struct Component {
    pub(super) anchors: Vec<Anchor>,
    /// Endpunkte als Index in die Pads der Platine.
    pub(super) pads: Vec<usize>,
    /// Inseln von Kupferflächen, die zur Gruppe gehören.
    pub(super) areas: Vec<Area>,
    /// Von hier aus fand die Suche zuletzt keinen Weg.
    pub(super) stuck: Option<Stuck>,
    /// Zahl der Versuche ohne Erfolg (RK-073).
    ///
    /// @relation(RK-073, scope=function)
    pub(super) tries: u32,
    /// In diesem Durchgang nicht mehr versuchen.
    pub(super) skip: bool,
    /// Die Gruppe ist ein einzelnes SMD-Pad: seine Maße.
    pub(super) lone: Option<Lone>,
    /// Zahl der Kupferstücke der Gruppe.
    pub(super) items: usize,
    /// Bei diesem Stand des Laufs ist das Schieben für die Gruppe
    /// gescheitert: Zahl der Hindernisse und der gewichenen Stücke.
    pub(super) shove_failed: Option<(usize, usize)>,
}

/// Ein SMD-Pad, an dem noch nichts hängt.
#[derive(Clone, Copy)]
pub(super) struct Lone {
    /// Das umschließende Rechteck des Pads.
    bbox: BBox,
    pub(super) layer: usize,
}

impl Lone {
    pub(super) fn short(&self) -> i64 {
        (self.bbox.max.x - self.bbox.min.x).min(self.bbox.max.y - self.bbox.min.y)
    }

    /// Schritte von `a` in Richtung `(dx, dy)` bis zum Rand des Rechtecks.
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

/// Schrittweite, in der ein Stummel mit Verjüngung wächst.
pub(super) const NECK_STEP: i64 = 50_000;

/// @relation(RK-032, RK-011, RK-015, scope=function)
pub(super) fn components(
    board: &Board,
    copper: &NetCopper,
    layers: &Layers,
    world: &World,
    params: Params,
) -> Result<Vec<Component>, ModelError> {
    let mut by_group: std::collections::BTreeMap<usize, Component> = Default::default();
    for (item, &group) in copper.items.iter().zip(&copper.group) {
        let component = by_group.entry(group).or_insert_with(|| Component {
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
            Source::Pad(i) => {
                let pad = &board.pads[i];
                // Der Anschlusspunkt muss im Kupfer liegen. Bei Pads, deren
                // Kupfer neben ihrem Ursprung liegt, ist es die Mitte der Form.
                for shape in &pad.shapes {
                    let layer = layers.get(&shape.layer, &pad.id)?;
                    let bbox = BBox::of_points(
                        shape
                            .polygons
                            .iter()
                            .flat_map(|p| p.outline.iter().copied()),
                    );
                    let smd = pad.drill.is_none();
                    for (at, dirs) in pad_anchors(pad, shape, world, &params, layer) {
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
                        component.lone = Some(Lone { bbox, layer });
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
                            component.anchors.push(Anchor {
                                at,
                                layers: mask,
                                dirs: ANY,
                            });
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
                    dirs: ANY,
                });
            }
            Source::Zone(_) => {
                if let Some((layer, polygon)) = item.island() {
                    component.areas.push(Area {
                        layer,
                        polygon: polygon.clone(),
                    });
                }
            }
            Source::Graphic(_) => {}
        }
    }
    // Kupfer ohne Endpunkt muss nicht angeschlossen werden. Eine Fläche
    // ohne Endpunkt bleibt als Ziel, an das Pads anschließen können (RK-032).
    Ok(by_group
        .into_values()
        .filter(|c| (!c.pads.is_empty() && !c.anchors.is_empty()) || !c.areas.is_empty())
        .map(|mut c| {
            // Nur ein einzelnes SMD-Pad ohne weiteres Kupfer bekommt einen
            // Stummel (RK-011, RK-015).
            if c.items != 1 || c.pads.len() != 1 {
                c.lone = None;
            }
            c
        })
        .collect())
}

/// Das Kupfer eines Netzes, wie es das Routen sieht. Für eine Netzklasse
/// mit Schleifen über Kupferflächen zählen die Flächen nicht: Der Kern
/// verbindet mit Leiterbahnen, was nur die Fläche verbindet (RK-036).
///
/// @relation(RK-036, scope=function)
pub(super) fn without_planes(
    mut items: Vec<connectivity::Item>,
    params: &Params,
) -> Vec<connectivity::Item> {
    if params.plane_loops {
        items.retain(|item| !matches!(item.source, Source::Zone(_)));
    }
    items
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

/// Das umschließende Rechteck des Vielecks, wenn es dieses zu mindestens
/// drei Vierteln ausfüllt. Gedrehte und verwinkelte Formen tun das nicht.
pub(super) fn rect_like(outline: &[Pt]) -> Option<BBox> {
    let b = BBox::of_points(outline.iter().copied())?;
    let (w, h) = (b.max.x - b.min.x, b.max.y - b.min.y);
    let n = outline.len();
    let area: i128 = (0..n)
        .map(|i| {
            let (p, q) = (outline[i], outline[(i + 1) % n]);
            p.x as i128 * q.y as i128 - q.x as i128 * p.y as i128
        })
        .sum();
    (area.abs() / 2 * 4 >= w as i128 * h as i128 * 3).then_some(b)
}

/// Ein gedrehtes Rechteck: Mitte, Richtung der langen Seite als
/// Einheitsvektor und die Maße.
struct Slanted {
    center: Pt,
    axis: (f64, f64),
    long: i64,
    short: i64,
}

/// Das gedrehte Rechteck um das Vieleck, ausgerichtet an dessen längster
/// Kante, wenn das Vieleck es zu mindestens drei Vierteln ausfüllt (RK-010).
/// Abgerundete Ecken stören dabei nicht.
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
    let area: i128 = (0..n)
        .map(|i| {
            let (p, q) = (outline[i], outline[(i + 1) % n]);
            p.x as i128 * q.y as i128 - q.x as i128 * p.y as i128
        })
        .sum();
    if (area.abs() / 2) as f64 * 4.0 < (u1 - u0) * (v1 - v0) * 3.0 {
        return None;
    }
    let (mu, mv) = ((u0 + u1) / 2.0, (v0 + v1) / 2.0);
    let center = Pt::new(
        (mu * u.0 + mv * v.0).round() as i64,
        (mu * u.1 + mv * v.1).round() as i64,
    );
    // Die längste Kante eines Rechtecks ist seine lange Seite.
    Some(Slanted {
        center,
        axis: u,
        long: (u1 - u0).round() as i64,
        short: (v1 - v0).round() as i64,
    })
}

/// Die Richtungen, in denen eine Leiterbahn ein gedrehtes Pad an den beiden
/// Enden seiner Achse verlässt (RK-010): Liegt die Achse auf einer der acht
/// Richtungen, diese und die beiden daneben. Sonst die beiden Richtungen,
/// zwischen denen sie liegt.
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
    // Am anderen Ende dieselben Richtungen, um 180° gedreht.
    (ahead, ahead.rotate_left(4))
}

/// Ab diesem Verhältnis von langer zu kurzer Seite gilt ein Pad als länglich.
const ELONGATED: (i64, i64) = (3, 2);

/// Die Anschlusspunkte eines Pads auf einer Lage mit ihren Richtungen.
///
/// Ein längliches rechteckiges SMD-Pad bekommt je schmaler Seite einen Punkt,
/// den eine Leiterbahn nur nach außen verlässt (RK-010). Liegt ein Punkt zu
/// nah am Platinenrand, weicht er ins Innere der Platine aus, soweit das
/// Kupfer des Pads reicht (RK-019).
///
/// @relation(RK-010, RK-019, scope=function)
fn pad_anchors(
    pad: &crate::model::Pad,
    shape: &crate::model::LayerShape,
    world: &World,
    params: &Params,
    layer: usize,
) -> Vec<(Pt, u8)> {
    let Some(center) = pad_anchor(pad.position, &shape.polygons) else {
        return Vec::new();
    };
    // Ein Anschlusspunkt muss im Kupfer liegen, auch bei Löchern und Kerben.
    let shapes: Vec<Polygon> = shape
        .polygons
        .iter()
        .filter_map(|p| {
            let mut rings = vec![p.outline.clone()];
            rings.extend(p.holes.iter().cloned());
            Polygon::new(&rings)
        })
        .collect();
    let copper = |at: Pt| shapes.iter().any(|s| s.contains(at));
    let free = |at: Pt| !world.track_blocked(params, layer, at, at);
    let mut anchors = Vec::new();
    if let (None, [polygon]) = (pad.drill, shape.polygons.as_slice()) {
        if let Some(b) = rect_like(&polygon.outline) {
            let (w, h) = (b.max.x - b.min.x, b.max.y - b.min.y);
            let (short, long) = (w.min(h), w.max(h));
            if short > 0 && long * ELONGATED.1 >= short * ELONGATED.0 {
                let inset = (params.width(layer) / 2).min(short / 4);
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
            // Ein gedrehtes Pad: dasselbe entlang seiner eigenen Achse.
            let Slanted {
                center,
                axis,
                long,
                short,
            } = slanted;
            if short > 0 && long * ELONGATED.1 >= short * ELONGATED.0 {
                let inset = (params.width(layer) / 2).min(short / 4);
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
    // Sind beide schmalen Seiten versperrt, etwa am Platinenrand, bleibt
    // nur der Punkt in der Mitte ohne feste Richtung: Die Verbindung geht
    // dann vor (RK-019).
    if free(center) {
        return vec![(center, ANY)];
    }
    // Der Punkt im Kupfer, der dem Ursprung am nächsten liegt und an dem
    // eine Leiterbahn enden darf.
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

/// Anschlusspunkte einer geraden Leiterbahn: die Enden und Punkte unterwegs,
/// damit ein Abzweig nicht bis zum Ende laufen muss (RK-004).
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
    BBox::of_points(anchors.iter().map(|a| a.at)).expect("mindestens ein Anschlusspunkt")
}

/// Die `MAX_ANCHORS` Punkte, die einem der Punkte in `targets` am nächsten
/// liegen.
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

/// Kürzt den Weg auf das Stück zwischen dem letzten Punkt, der noch zum
/// Start gehört, und dem ersten, der schon zum Ziel gehört. Sonst läge
/// neues Kupfer auf vorhandenem desselben Netzes.
pub(super) fn trim(
    path: Vec<(Pt, usize)>,
    sources: &[Anchor],
    goals: &[Anchor],
) -> Vec<(Pt, usize)> {
    // Richtung, in der der Weg am Punkt `i` ankommt (`back`) oder ihn
    // verlässt. Über einen Lagenwechsel hinweg gibt es keine.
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
