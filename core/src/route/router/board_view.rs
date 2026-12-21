//! The board as it stands during the run: without the copper that has given
//! way and with what the core has laid, and the groups of a net on it.
//!
//! @relation(RTE-001, RTE-002, scope=file)

use super::Router;
use crate::route::anchors::{components, without_zones, CopperGroup};
use crate::route::obstacle_map::UnitOrigin;
use crate::route::result::{NewTrack, NewVia};
use crate::route::setup::Layers;
use digger_board::connectivity;
use digger_board::error::ModelError;
use digger_board::model::Board;

/// The new track number `i` of the result as a track of the board.
pub(in crate::route) fn board_track(i: usize, track: &NewTrack) -> digger_board::model::Track {
    digger_board::model::Track {
        id: format!("new-track-{i}"),
        net: track.net.clone(),
        layer: track.layer.clone(),
        start: track.start,
        end: track.end,
        width: track.width,
        ..Default::default()
    }
}

/// The new via number `i` of the result as a via of the board.
pub(in crate::route) fn board_via(i: usize, via: &NewVia) -> digger_board::model::Via {
    digger_board::model::Via {
        id: format!("new-via-{i}"),
        net: via.net.clone(),
        position: via.position,
        diameter: via.diameter,
        drill: via.drill,
        layers: via.layers.clone(),
        locked: false,
    }
}

impl Router<'_> {
    /// The board without the copper that gave way when shoving. With `new`,
    /// what the core has laid is added. With `net` only the copper of this net
    /// stays, the pads all stay: their numbers remain valid.
    pub(in crate::route) fn remaining(&self, net: Option<u32>, new: bool) -> Board {
        let name = net.map(|net| self.names[net as usize].as_str());
        let keep = |other: &str| name.is_none_or(|name| name == other);
        let board = self.board;
        let units = &self.map.units;
        let gone = |unit: usize| units.get(unit).is_some_and(|unit| unit.gone.is_some());
        let mut tracks: Vec<digger_board::model::Track> = board
            .tracks
            .iter()
            .enumerate()
            .filter(|&(i, track)| keep(&track.net) && !gone(i))
            .map(|(_, track)| track.clone())
            .collect();
        let mut vias: Vec<digger_board::model::Via> = board
            .vias
            .iter()
            .enumerate()
            .filter(|&(i, via)| keep(&via.net) && !gone(board.tracks.len() + i))
            .map(|(_, via)| via.clone())
            .collect();
        if new {
            for unit in units {
                let UnitOrigin::New { tracks: t, vias: v } = unit.origin else {
                    continue;
                };
                if unit.gone.is_some() || net.is_some_and(|net| net != unit.net) {
                    continue;
                }
                for i in t.0..t.1 {
                    tracks.push(board_track(i, &self.result.tracks[i]));
                }
                for i in v.0..v.1 {
                    vias.push(board_via(i, &self.result.vias[i]));
                }
            }
        }
        Board {
            layers: board.layers.clone(),
            rules: board.rules.clone(),
            classes: board.classes.clone(),
            outline: Vec::new(),
            nets: board.nets.clone(),
            components: Vec::new(),
            pads: board.pads.clone(),
            tracks,
            vias,
            zones: board
                .zones
                .iter()
                .filter(|zone| keep(&zone.net))
                .cloned()
                .collect(),
            graphics: board
                .graphics
                .iter()
                .filter(|graphic| keep(&graphic.net))
                .cloned()
                .collect(),
            keepouts: Vec::new(),
        }
    }

    /// The groups of the net according to the state of the run.
    pub(super) fn parts_of(&self, net: u32) -> Vec<CopperGroup> {
        self.try_parts_of(net).unwrap_or_default()
    }

    /// Like `parts_of`, but reports if the state cannot be read.
    pub(in crate::route) fn try_parts_of(&self, net: u32) -> Result<Vec<CopperGroup>, ModelError> {
        let mini = self.remaining(Some(net), true);
        let layers = Layers::of(&mini);
        let mut copper = connectivity::collect(&mini)?;
        let Some(items) = copper.remove(&self.names[net as usize]) else {
            return Ok(Vec::new());
        };
        let rules = self.rules_by_net[net as usize];
        let items = without_zones(items, &rules);
        components(
            &mini,
            &self.group_cut(net, &mini, items),
            &layers,
            &self.map,
            rules,
        )
    }
}
