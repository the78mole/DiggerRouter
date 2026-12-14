//! Liest die Platine ein: Vorgaben der Netze (`net_params`) und Hindernisse
//! (`build_world`).
//!
//! @relation(RK-001, RK-005, scope=file)

use super::anchors::rect_like;
use super::cost::{Params, ViaSpec};
use super::oct::{area_octs, capsules, polygon_oct, Oct};
use super::options::{Angles, ViaKind};
use super::world::{FxMap, Kind, Obstacle, Origin, World, NO_UNIT};
use super::{range_mask, ARC_ERROR_NM, MARGIN, NO_NET};
use crate::connectivity::ModelError;
use crate::geom::flatten_arc;
use crate::model::Board;
use std::collections::{BTreeSet, HashMap};

/// Vorgaben, wenn weder die Netzklasse noch `Default` einen Wert nennt.
const DEFAULT_CLEARANCE: i64 = 200_000;
const DEFAULT_TRACK_WIDTH: i64 = 200_000;
const DEFAULT_VIA_DIAMETER: i64 = 600_000;
const DEFAULT_VIA_DRILL: i64 = 300_000;

/// Ein SMD-Pad, dessen kurze Seite so viele Via-Durchmesser misst, gilt als
/// großflächig.
const LARGE_PAD: i64 = 3;

pub(super) struct Layers<'a> {
    pub(super) index: HashMap<&'a str, usize>,
}

impl<'a> Layers<'a> {
    pub(super) fn get(&self, name: &str, item: &str) -> Result<usize, ModelError> {
        self.index
            .get(name)
            .copied()
            .ok_or_else(|| ModelError::UnknownLayer {
                layer: name.to_string(),
                item: item.to_string(),
            })
    }
}

pub(super) struct Nets {
    pub(super) ids: HashMap<String, u32>,
    pub(super) params: Vec<Params>,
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

pub(super) fn net_params(board: &Board) -> Nets {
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
        let via_drill = pick(|c| c.via_drill, DEFAULT_VIA_DRILL);
        let through = ViaSpec {
            kind: ViaKind::Through,
            diameter: via_diameter,
            drill: via_drill,
        };
        // Vias über einen Teil der Lagen gibt es erst ab drei Lagen.
        let blind = (rules.allow_blind_buried_vias && board.layers.len() > 2).then_some(ViaSpec {
            kind: ViaKind::Blind,
            ..through
        });
        let micro = ViaSpec {
            kind: ViaKind::Micro,
            diameter: pick(|c| c.microvia_diameter, 0).max(rules.min_microvia_diameter),
            drill: pick(|c| c.microvia_drill, 0),
        };
        // Ohne brauchbare Maße gibt es für das Netz kein Microvia.
        let micro = (rules.allow_microvias && micro.drill > 0 && micro.drill < micro.diameter)
            .then_some(micro);
        Params {
            net: NO_NET,
            clearance: pick(|c| c.clearance, DEFAULT_CLEARANCE).max(rules.min_clearance),
            widths: std::array::from_fn(|l| {
                // Die Breite der Lage aus der eigenen Klasse, dann die Breite
                // der Klasse, dann dasselbe aus `Default` (RK-040).
                let on_layer = |c: &crate::model::NetClass| {
                    board
                        .layers
                        .get(l)
                        .and_then(|layer| c.layer_widths.get(&layer.name).copied())
                        .filter(|&w| w > 0)
                };
                let class_width =
                    |c: &crate::model::NetClass| on_layer(c).or(c.track_width.filter(|&w| w > 0));
                own.and_then(class_width)
                    .or_else(|| default.and_then(class_width))
                    .unwrap_or(DEFAULT_TRACK_WIDTH)
                    .max(rules.min_track_width)
            }),
            via_diameter,
            via_drill,
            via_types: [Some(through), blind, micro],
            angles: Angles::default(),
            tighten: true,
            plane_loops: false,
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

/// @relation(RK-016, scope=function)
pub(super) fn build_world(
    board: &Board,
    nets: &Nets,
    layers: &Layers,
) -> Result<World, ModelError> {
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
        .max(rules.min_clearance)
        .max(
            board
                .pads
                .iter()
                .filter_map(|p| p.clearance)
                .max()
                .unwrap_or(0),
        );
    let radius = nets
        .params
        .iter()
        .map(|p| p.widest(u32::MAX).max(p.via_diameter) / 2 + 1)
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
        via_in_pad: false,
        quiet: Default::default(),
        costly: Vec::new(),
        unit_of: Vec::new(),
        current: NO_UNIT,
        units: Vec::new(),
        ghost: None,
        busy: Vec::new(),
        banned: BTreeSet::new(),
        priority: BTreeSet::new(),
        held: BTreeSet::new(),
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
        // In ein großes Pad passt ein Via des eigenen Netzes mit Rand ringsum:
        // Das ist ein thermisches Pad, dort ist ein Via immer erlaubt (RK-016).
        // Gemessen wird jedes Stück Kupfer für sich, und nur, wenn es sein
        // umschließendes Rechteck ausfüllt: Ein schmales gedrehtes Pad ist
        // nicht groß.
        let large = |polygon: &crate::model::PolygonData| {
            let via = nets
                .params
                .get(net as usize)
                .map_or(DEFAULT_VIA_DIAMETER, |p| p.via_diameter);
            let short = rect_like(&polygon.outline)
                .map_or(0, |b| (b.max.x - b.min.x).min(b.max.y - b.min.y));
            short >= LARGE_PAD * via
        };
        let smd = pad.drill.is_none();
        for shape in &pad.shapes {
            let layer = layers.get(&shape.layer, &pad.id)?;
            for polygon in &shape.polygons {
                let kind = if smd && !large(polygon) {
                    Kind::SmdPad
                } else {
                    Kind::Copper
                };
                if let Some(oct) = polygon_oct(&polygon.outline) {
                    world.add(Obstacle {
                        oct,
                        layers: 1 << layer,
                        net,
                        own: pad.clearance.unwrap_or(0),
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
                own: 0,
                kind: Kind::Hole,
            });
        }
    }

    for (index, track) in board.tracks.iter().enumerate() {
        let layer = layers.get(&track.layer, &track.id)?;
        let unit = world.begin_unit(net_id(&track.net), Origin::Track(index));
        world.units[unit].locked = track.locked;
        // Bögen verschiebt der Kern nicht.
        world.units[unit].fixed = track.mid.is_some();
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
                own: 0,
                kind: Kind::Copper,
            });
        }
        world.end_unit();
    }

    for (index, via) in board.vias.iter().enumerate() {
        let a = layers.get(&via.layers.0, &via.id)?;
        let b = layers.get(&via.layers.1, &via.id)?;
        let net = net_id(&via.net);
        let unit = world.begin_unit(net, Origin::Via(index));
        world.units[unit].locked = via.locked;
        world.add(Obstacle {
            oct: Oct::capsule(
                via.position,
                via.position,
                via.diameter / 2 + via.diameter % 2,
            ),
            layers: range_mask(a, b),
            net,
            own: 0,
            kind: Kind::Copper,
        });
        world.add(Obstacle {
            oct: Oct::capsule(via.position, via.position, via.drill / 2 + via.drill % 2),
            layers: range_mask(a, b),
            net,
            own: 0,
            kind: Kind::Hole,
        });
        world.end_unit();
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
                own: 0,
                kind: Kind::Copper,
            });
        }
    }

    for keepout in &board.keepouts {
        if !keepout.tracks && !keepout.vias {
            continue;
        }
        // Sperrflächen liegen in KiCad oft auch auf Lagen ohne Kupfer. Hier
        // zählen nur die Kupferlagen der Platine.
        let mask = keepout
            .layers
            .iter()
            .filter_map(|name| layers.index.get(name.as_str()))
            .fold(0, |mask, &layer| mask | 1 << layer);
        if mask == 0 {
            continue;
        }
        octs.clear();
        for polygon in &keepout.polygons {
            area_octs(&polygon.outline, &mut octs);
        }
        for &oct in &octs {
            world.add(Obstacle {
                oct,
                layers: mask,
                net: NO_NET,
                own: 0,
                kind: Kind::Keepout {
                    tracks: keepout.tracks,
                    vias: keepout.vias,
                },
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
            own: 0,
            kind: Kind::Edge,
        });
    }
    Ok(world)
}
