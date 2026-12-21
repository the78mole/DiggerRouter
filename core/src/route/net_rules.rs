//! Constraints per net (`NetRules`), resolved from the net classes and the
//! rules of the board (`net_table`).
//!
//! @relation(RK-020, RK-040, scope=file)

use super::options::Angles;
use super::result::ViaKind;
use super::{MAX_LAYERS, NO_NET};
use digger_board::model::Board;
use std::collections::HashMap;

/// Defaults if neither the net class nor `Default` names a value.
pub(super) const DEFAULT_CLEARANCE: i64 = 200_000;
pub(super) const DEFAULT_TRACK_WIDTH: i64 = 200_000;
pub(super) const DEFAULT_VIA_DIAMETER: i64 = 600_000;
pub(super) const DEFAULT_VIA_DRILL: i64 = 300_000;

/// A via type that the net class allows, with its dimensions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ViaSpec {
    pub(super) kind: ViaKind,
    pub(super) diameter: i64,
    pub(super) drill: i64,
}

/// Constraints for the net that is being routed.
#[derive(Clone, Copy)]
pub(super) struct NetRules {
    pub(super) net: u32,
    pub(super) clearance: i64,
    /// Width of the track per layer (RK-040).
    ///
    /// @relation(RK-040, scope=function)
    pub(super) widths: [i64; MAX_LAYERS],
    pub(super) via_diameter: i64,
    pub(super) via_drill: i64,
    /// The via types of the net in the order in which the core prefers them
    /// at equal cost (RK-020). The first one is the through via with
    /// `via_diameter` and `via_drill`.
    ///
    /// @relation(RK-020, scope=function)
    pub(super) via_types: [Option<ViaSpec>; 3],
    pub(super) angles: Angles,
    /// The core pulls the tracks of the net tight (RK-056).
    ///
    /// @relation(RK-056, scope=function)
    pub(super) tighten: bool,
    /// Copper zones do not count as a connection for the net (RK-036).
    ///
    /// @relation(RK-036, scope=function)
    pub(super) zone_loops: bool,
}

impl NetRules {
    /// Width of the track on the layer (RK-040).
    ///
    /// @relation(RK-040, scope=function)
    pub(super) fn width(&self, layer: usize) -> i64 {
        self.widths[layer.min(MAX_LAYERS - 1)]
    }

    /// Half the width of the track on the layer, rounded up.
    pub(super) fn half(&self, layer: usize) -> i64 {
        let width = self.width(layer);
        width / 2 + width % 2
    }

    /// The largest width on the layers of the mask.
    pub(super) fn widest(&self, layers: u32) -> i64 {
        (0..MAX_LAYERS)
            .filter(|&l| layers & 1 << l != 0)
            .map(|l| self.widths[l])
            .max()
            .unwrap_or(self.widths[0])
    }
}

pub(super) struct Nets {
    pub(super) ids: HashMap<String, u32>,
    pub(super) rules: Vec<NetRules>,
}

impl Nets {
    fn id(&mut self, name: &str, fallback: NetRules) -> u32 {
        if name.is_empty() {
            return NO_NET;
        }
        if let Some(&id) = self.ids.get(name) {
            return id;
        }
        let id = self.rules.len() as u32;
        self.rules.push(NetRules {
            net: id,
            ..fallback
        });
        self.ids.insert(name.to_string(), id);
        id
    }
}

pub(super) fn net_table(board: &Board) -> Nets {
    let class = |name: &str| board.classes.iter().find(|c| c.name == name);
    let default = class("Default");
    let board_rules = &board.rules;
    let resolve = |name: Option<&str>| {
        let own = name.and_then(class);
        let pick = |get: fn(&digger_board::model::NetClass) -> Option<i64>, fallback: i64| {
            own.and_then(get)
                .or_else(|| default.and_then(get))
                .filter(|&v| v > 0)
                .unwrap_or(fallback)
        };
        let via_diameter =
            pick(|c| c.via_diameter, DEFAULT_VIA_DIAMETER).max(board_rules.min_via_diameter);
        let via_drill = pick(|c| c.via_drill, DEFAULT_VIA_DRILL);
        let through = ViaSpec {
            kind: ViaKind::Through,
            diameter: via_diameter,
            drill: via_drill,
        };
        // Vias across a part of the layers exist only from three layers on.
        let blind =
            (board_rules.allow_blind_buried_vias && board.layers.len() > 2).then_some(ViaSpec {
                kind: ViaKind::Blind,
                ..through
            });
        let micro = ViaSpec {
            kind: ViaKind::Micro,
            diameter: pick(|c| c.microvia_diameter, 0).max(board_rules.min_microvia_diameter),
            drill: pick(|c| c.microvia_drill, 0),
        };
        // Without usable dimensions there is no microvia for the net.
        let micro =
            (board_rules.allow_microvias && micro.drill > 0 && micro.drill < micro.diameter)
                .then_some(micro);
        NetRules {
            net: NO_NET,
            clearance: pick(|c| c.clearance, DEFAULT_CLEARANCE).max(board_rules.min_clearance),
            widths: std::array::from_fn(|l| {
                // The width of the layer from the own class, then the width
                // of the class, then the same from `Default` (RK-040).
                let on_layer = |c: &digger_board::model::NetClass| {
                    board
                        .layers
                        .get(l)
                        .and_then(|layer| c.layer_widths.get(&layer.name).copied())
                        .filter(|&w| w > 0)
                };
                let class_width = |c: &digger_board::model::NetClass| {
                    on_layer(c).or(c.track_width.filter(|&w| w > 0))
                };
                own.and_then(class_width)
                    .or_else(|| default.and_then(class_width))
                    .unwrap_or(DEFAULT_TRACK_WIDTH)
                    .max(board_rules.min_track_width)
            }),
            via_diameter,
            via_drill,
            via_types: [Some(through), blind, micro],
            angles: Angles::default(),
            tighten: true,
            zone_loops: false,
        }
    };
    let mut nets = Nets {
        ids: HashMap::new(),
        rules: Vec::new(),
    };
    for net in &board.nets {
        nets.id(&net.name, resolve(net.class.as_deref()));
    }
    // Nets that appear only at items get the constraints of `Default`.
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
