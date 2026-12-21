//! Reads in the board: its obstacles (`build_obstacle_map`).
//!
//! @relation(RK-001, RK-005, scope=file)

use super::anchors::rect_like;
use super::net_rules::{Nets, DEFAULT_CLEARANCE, DEFAULT_VIA_DIAMETER};
use super::obstacle_map::{
    FxMap, GiveWayRules, Obstacle, ObstacleKind, ObstacleMap, UnitOrigin, NO_UNIT,
};
use super::oct::{area_octs, capsules, polygon_oct, Oct};
use super::{range_mask, ARC_ERROR_NM, MARGIN, NO_NET};
use digger_board::connectivity;
use digger_board::error::ModelError;
use digger_board::geom::flatten_arc;
use digger_board::model::Board;
use std::collections::HashMap;

/// An SMD pad whose short side measures this many via diameters counts as
/// large.
const LARGE_PAD: i64 = 3;

pub(super) struct Layers<'a> {
    pub(super) index: HashMap<&'a str, usize>,
}

impl<'a> Layers<'a> {
    pub(super) fn of(board: &'a Board) -> Layers<'a> {
        Layers {
            index: connectivity::layer_map(board),
        }
    }

    pub(super) fn get(&self, name: &str, item: &str) -> Result<usize, ModelError> {
        connectivity::layer_index(&self.index, name, item)
    }
}

/// The obstacles of the board: its copper, drill holes, keepout areas and
/// edge.
pub(super) fn build_obstacle_map(
    board: &Board,
    nets: &Nets,
    layers: &Layers,
) -> Result<ObstacleMap, ModelError> {
    let board_rules = &board.rules;
    // The largest distance by which an obstacle is ever enlarged: the largest
    // clearance of any class or rule plus the largest radius. Both can come
    // from different classes.
    let clearance = nets
        .rules
        .iter()
        .map(|p| p.clearance)
        .max()
        .unwrap_or(DEFAULT_CLEARANCE)
        .max(board_rules.min_copper_edge_clearance)
        .max(board_rules.min_hole_clearance)
        .max(board_rules.min_hole_to_hole)
        .max(board_rules.min_clearance)
        .max(
            board
                .pads
                .iter()
                .filter_map(|p| p.clearance)
                .max()
                .unwrap_or(0),
        );
    let radius = nets
        .rules
        .iter()
        .map(|p| p.widest(u32::MAX).max(p.via_diameter) / 2 + 1)
        .max()
        .unwrap_or(DEFAULT_VIA_DIAMETER);
    let layer_count = board.layers.len();
    let all = range_mask(0, layer_count.max(1) - 1);
    let map = ObstacleMap {
        obstacles: Vec::new(),
        grid: FxMap::default(),
        reach: clearance + radius + MARGIN,
        clearance: nets.rules.iter().map(|p| p.clearance).collect(),
        min_clearance: board_rules.min_clearance,
        edge_clearance: board_rules.min_copper_edge_clearance,
        hole_clearance: board_rules.min_hole_clearance,
        hole_to_hole: board_rules.min_hole_to_hole,
        layer_count,
        bounds: None,
        via_in_pad: false,
        quiet: Default::default(),
        costly: Vec::new(),
        unit_of: Vec::new(),
        current: NO_UNIT,
        units: Vec::new(),
        give_way: GiveWayRules::default(),
    };
    let mut builder = MapBuilder {
        board,
        nets,
        layers,
        map,
        octs: Vec::new(),
        all,
    };
    builder.pads()?;
    builder.tracks()?;
    builder.vias()?;
    builder.graphics()?;
    builder.keepouts();
    builder.outline();
    Ok(builder.map)
}

/// The id of the net with this name, `NO_NET` for copper without a net.
fn net_id(nets: &Nets, name: &str) -> u32 {
    if name.is_empty() {
        NO_NET
    } else {
        nets.ids[name]
    }
}

/// Enters the items of the board into the map, one kind per step.
struct MapBuilder<'a> {
    board: &'a Board,
    nets: &'a Nets,
    layers: &'a Layers<'a>,
    map: ObstacleMap,
    /// Scratch list of the octagons of one item.
    octs: Vec<Oct>,
    /// Mask of all copper layers.
    all: u32,
}

impl MapBuilder<'_> {
    /// Pads: copper per layer and the drill hole (RK-016).
    ///
    /// @relation(RK-016, scope=function)
    fn pads(&mut self) -> Result<(), ModelError> {
        let (board, nets, layers) = (self.board, self.nets, self.layers);
        for pad in &board.pads {
            let net = net_id(nets, &pad.net);
            // A via of the own net with a margin self.all around fits into a large pad:
            // that is a thermal pad, a via is always allowed there (RK-016). Every
            // piece of copper is measured on its own, and only if it fills its
            // bounding rectangle: a narrow rotated pad is not large.
            let large = |polygon: &digger_board::model::PolygonData| {
                let via = nets
                    .rules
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
                        ObstacleKind::SmdPad
                    } else {
                        ObstacleKind::Copper
                    };
                    if let Some(oct) = polygon_oct(&polygon.outline) {
                        self.map.add(Obstacle {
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
                self.map.add(Obstacle {
                    oct: Oct::capsule(pad.position, pad.position, drill.x.max(drill.y) / 2),
                    layers: self.all,
                    net,
                    own: 0,
                    kind: ObstacleKind::Hole,
                });
            }
        }
        Ok(())
    }

    /// Tracks of the board, each a unit that can be taken out.
    fn tracks(&mut self) -> Result<(), ModelError> {
        let (board, nets, layers) = (self.board, self.nets, self.layers);
        for (index, track) in board.tracks.iter().enumerate() {
            let layer = layers.get(&track.layer, &track.id)?;
            let unit = self
                .map
                .begin_unit(net_id(nets, &track.net), UnitOrigin::Track(index));
            self.map.units[unit].locked = track.locked;
            // The core does not move arcs.
            self.map.units[unit].fixed = track.mid.is_some();
            let points = match track.mid {
                Some(mid) => flatten_arc(track.start, mid, track.end, ARC_ERROR_NM).points,
                None => vec![track.start, track.end],
            };
            self.octs.clear();
            for pair in points.windows(2) {
                capsules(
                    pair[0],
                    pair[1],
                    track.width / 2 + track.width % 2,
                    &mut self.octs,
                );
            }
            for &oct in &self.octs {
                self.map.add(Obstacle {
                    oct,
                    layers: 1 << layer,
                    net: net_id(nets, &track.net),
                    own: 0,
                    kind: ObstacleKind::Copper,
                });
            }
            self.map.end_unit();
        }
        Ok(())
    }

    /// Vias of the board: copper and drill hole, each via a unit.
    fn vias(&mut self) -> Result<(), ModelError> {
        let (board, nets, layers) = (self.board, self.nets, self.layers);
        for (index, via) in board.vias.iter().enumerate() {
            let a = layers.get(&via.layers.0, &via.id)?;
            let b = layers.get(&via.layers.1, &via.id)?;
            let net = net_id(nets, &via.net);
            let unit = self.map.begin_unit(net, UnitOrigin::Via(index));
            self.map.units[unit].locked = via.locked;
            self.map.add(Obstacle {
                oct: Oct::capsule(
                    via.position,
                    via.position,
                    via.diameter / 2 + via.diameter % 2,
                ),
                layers: range_mask(a, b),
                net,
                own: 0,
                kind: ObstacleKind::Copper,
            });
            self.map.add(Obstacle {
                oct: Oct::capsule(via.position, via.position, via.drill / 2 + via.drill % 2),
                layers: range_mask(a, b),
                net,
                own: 0,
                kind: ObstacleKind::Hole,
            });
            self.map.end_unit();
        }
        Ok(())
    }

    /// Graphics on copper layers.
    fn graphics(&mut self) -> Result<(), ModelError> {
        let (board, nets, layers) = (self.board, self.nets, self.layers);
        for graphic in &board.graphics {
            let layer = layers.get(&graphic.layer, &graphic.id)?;
            let net = net_id(nets, &graphic.net);
            self.octs.clear();
            for polygon in &graphic.polygons {
                self.octs.extend(polygon_oct(&polygon.outline));
            }
            for stroke in &graphic.strokes {
                let r = stroke.width / 2 + stroke.width % 2;
                if let [only] = stroke.points[..] {
                    self.octs.push(Oct::capsule(only, only, r));
                }
                for pair in stroke.points.windows(2) {
                    capsules(pair[0], pair[1], r, &mut self.octs);
                }
            }
            for &oct in &self.octs {
                self.map.add(Obstacle {
                    oct,
                    layers: 1 << layer,
                    net,
                    own: 0,
                    kind: ObstacleKind::Copper,
                });
            }
        }
        Ok(())
    }

    /// Keepout areas for tracks, vias or both.
    fn keepouts(&mut self) {
        let (board, layers) = (self.board, self.layers);
        for keepout in &board.keepouts {
            if !keepout.tracks && !keepout.vias {
                continue;
            }
            // In KiCad keepout areas often also lie on layers without copper.
            // Here only the copper layers of the board count.
            let mask = keepout
                .layers
                .iter()
                .filter_map(|name| layers.index.get(name.as_str()))
                .fold(0, |mask, &layer| mask | 1 << layer);
            if mask == 0 {
                continue;
            }
            self.octs.clear();
            for polygon in &keepout.polygons {
                area_octs(&polygon.outline, &mut self.octs);
            }
            for &oct in &self.octs {
                self.map.add(Obstacle {
                    oct,
                    layers: mask,
                    net: NO_NET,
                    own: 0,
                    kind: ObstacleKind::Keepout {
                        tracks: keepout.tracks,
                        vias: keepout.vias,
                    },
                });
            }
        }
    }

    /// The board edge.
    fn outline(&mut self) {
        let board = self.board;
        self.octs.clear();
        for stroke in &board.outline {
            for pair in stroke.points.windows(2) {
                capsules(pair[0], pair[1], 0, &mut self.octs);
            }
        }
        for &oct in &self.octs {
            self.map.add(Obstacle {
                oct,
                layers: self.all,
                net: NO_NET,
                own: 0,
                kind: ObstacleKind::Edge,
            });
        }
    }
}
