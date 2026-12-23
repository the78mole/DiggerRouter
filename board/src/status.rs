//! Routing state per net (RTE-010 to RTE-014, SIG-019, SIG-020), plus the endpoints and
//! the length per layer for the tooltips of the signal list (SIG-025, SIG-029).
//!
//! @relation(RTE-010, RTE-011, RTE-012, RTE-013, RTE-014, SIG-019, SIG-020, scope=file)

use crate::connectivity::{self, CopperSource, NetCopper};
use crate::error::ModelError;
use crate::geom::Pt;
use crate::model::Board;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// How far a net is routed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RoutingState {
    /// The net has only one endpoint, there is nothing to route (SIG-011).
    ///
    /// @relation(SIG-011, scope=function)
    Single,
    /// No endpoint is connected to another one.
    Unrouted,
    /// Some endpoints are connected, but not all.
    Partial,
    /// All endpoints are connected.
    Routed,
}

/// The routing state of one net.
#[derive(Clone, Debug, Serialize)]
pub struct NetStatus {
    /// Name of the net.
    pub name: String,
    /// `y`: number of endpoints (RTE-010).
    ///
    /// @relation(RTE-010, scope=function)
    pub endpoints: usize,
    /// `x`: number of connected endpoints (RTE-012, RTE-014).
    ///
    /// @relation(RTE-012, RTE-014, scope=function)
    pub connected: usize,
    /// `k`: number of groups of endpoints connected among themselves.
    pub groups: usize,
    /// The state that follows from `endpoints` and `connected`.
    pub state: RoutingState,
    /// Length of the minimum spanning tree over the endpoints in nanometres.
    pub min_length: i64,
    /// Sum of the lengths of all tracks in nanometres.
    pub routed_length: i64,
    /// Number of tracks of the net.
    pub tracks: usize,
    /// Number of vias of the net.
    pub vias: usize,
    /// Locked tracks and vias, for the question before ripping up.
    pub locked: usize,
    /// The endpoints of the net as pairs of component and number of the pad,
    /// sorted (SIG-025).
    ///
    /// @relation(SIG-025, scope=function)
    pub pads: Vec<(String, String)>,
    /// The length of the tracks per layer in nanometres, in the order of the
    /// stackup. Layers without a track of the net are missing. The sum is
    /// `routed_length` (SIG-029).
    ///
    /// @relation(SIG-029, scope=function)
    pub layers: Vec<LayerLength>,
    /// The groups of connected endpoints as IDs of the pads. Only on request
    /// (`detail`) and only for nets that are not completely routed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub islands: Option<Vec<Vec<String>>>,
}

/// The length of the tracks of a net on one layer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LayerLength {
    /// Name of the copper layer.
    pub name: String,
    /// Length of the tracks on the layer in nanometres.
    pub length: i64,
}

/// The routing state of a board.
#[derive(Clone, Debug, Serialize)]
pub struct BoardStatus {
    /// Nets with at least one endpoint, sorted by name.
    pub nets: Vec<NetStatus>,
}

/// Edges of the minimum spanning tree over the straight lines between the
/// points: the lines of the ratsnest of a net that has no copper yet.
///
/// Every edge is a pair of indices into `points`. The first index is the
/// point that was already in the tree, the second the point that the edge
/// adds. The edges come in the order in which Prim's algorithm adds them,
/// starting from `points[0]`; there are `points.len() - 1` of them, none for
/// fewer than two points.
///
/// The distances are compared exactly on integers, so the result does not
/// depend on the machine. Ties are broken by the index: of several points
/// that are equally near to the tree, the one with the lowest index is added
/// next, and of several points of the tree that are equally near to it, the
/// one that was added first becomes its partner. The same points in the same
/// order therefore always give the same edges. Points that are repeated are
/// joined by an edge of length 0.
///
/// [`spanning_tree_length`] is the sum over exactly these edges.
///
/// ```
/// use digger_board::geom::Pt;
/// use digger_board::status::spanning_tree;
///
/// let points = [Pt::new(0, 0), Pt::new(3, 4), Pt::new(3, 0)];
/// assert_eq!(spanning_tree(&points), [(0, 2), (2, 1)]);
/// ```
///
/// @relation(SIG-019, ARCH-021, scope=function)
pub fn spanning_tree(points: &[Pt]) -> Vec<(usize, usize)> {
    if points.len() < 2 {
        return Vec::new();
    }
    // Prim: faster for large nets than sorting all edges. `best[i]` is the
    // square of the distance from point i to the tree, `from[i]` the point
    // of the tree that is this near.
    let mut best: Vec<i128> = points.iter().map(|p| p.dist2(points[0])).collect();
    let mut from = vec![0; points.len()];
    let mut done = vec![false; points.len()];
    done[0] = true;
    let mut edges = Vec::with_capacity(points.len() - 1);
    for _ in 1..points.len() {
        // `min_by_key` returns the first of several minima: the lowest index.
        let next = (0..points.len())
            .filter(|&i| !done[i])
            .min_by_key(|&i| best[i])
            .expect("there are still open points");
        done[next] = true;
        edges.push((from[next], next));
        for i in 0..points.len() {
            if !done[i] {
                let d = points[i].dist2(points[next]);
                // Only a strictly nearer point replaces the partner.
                if d < best[i] {
                    best[i] = d;
                    from[i] = next;
                }
            }
        }
    }
    edges
}

/// Length of the minimum spanning tree over the straight lines between the
/// points: the sum of the lengths of the edges of [`spanning_tree`].
pub fn spanning_tree_length(points: &[Pt]) -> f64 {
    spanning_tree(points)
        .iter()
        .map(|&(a, b)| points[a].dist(points[b]))
        .sum()
}

/// @relation(RTE-014, scope=function)
fn net_status(board: &Board, name: &str, copper: &NetCopper, detail: bool) -> Option<NetStatus> {
    let mut endpoint_groups: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    let mut endpoint_positions = Vec::new();
    let mut groups_with_track: BTreeSet<usize> = BTreeSet::new();
    let (mut tracks, mut vias, mut locked) = (0, 0, 0);
    let mut pads = Vec::new();
    // Length per layer, by the position of the layer in the stackup.
    let mut layer_lengths: BTreeMap<(usize, &str), f64> = BTreeMap::new();

    for (item, &group) in copper.items.iter().zip(&copper.group) {
        match item.source {
            CopperSource::Pad(i) => {
                let pad = &board.pads[i];
                if !pad.no_connect {
                    endpoint_groups
                        .entry(group)
                        .or_default()
                        .push(pad.id.clone());
                    endpoint_positions.push(pad.position);
                    pads.push((pad.component.clone(), pad.number.clone()));
                }
            }
            CopperSource::Track(i) => {
                tracks += 1;
                let name = board.tracks[i].layer.as_str();
                let place = board
                    .layers
                    .iter()
                    .position(|l| l.name == name)
                    .unwrap_or(usize::MAX);
                *layer_lengths.entry((place, name)).or_default() += item.length;
                locked += board.tracks[i].locked as usize;
                groups_with_track.insert(group);
            }
            CopperSource::Via(i) => {
                vias += 1;
                locked += board.vias[i].locked as usize;
            }
            CopperSource::Zone(_) | CopperSource::Graphic(_) => {}
        }
    }

    let endpoints = endpoint_positions.len();
    if endpoints == 0 && tracks + vias == 0 {
        // Without an endpoint there is nothing to route. But if tracks or
        // vias still lie in the net, it has to be possible to rip it up.
        return None;
    }
    let groups = endpoint_groups.len();
    let connected = if endpoints < 2 {
        0
    } else if groups == endpoints {
        // No endpoint is connected to another. If a track is already attached
        // to an endpoint, x = 1 applies (RTE-014).
        endpoint_groups
            .keys()
            .any(|g| groups_with_track.contains(g)) as usize
    } else {
        endpoints - (groups - 1)
    };
    let state = if endpoints < 2 {
        RoutingState::Single
    } else if connected == 0 {
        RoutingState::Unrouted
    } else if connected < endpoints {
        RoutingState::Partial
    } else {
        RoutingState::Routed
    };
    let islands = (detail && groups > 1).then(|| {
        let mut islands: Vec<Vec<String>> = endpoint_groups.into_values().collect();
        for island in &mut islands {
            island.sort();
        }
        islands.sort();
        islands
    });
    // The order of the board must not change the result (RK-075).
    pads.sort();
    // Rounding is per layer: so the layers add up to exactly the routed
    // length.
    let layers: Vec<LayerLength> = layer_lengths
        .into_iter()
        .map(|((_, name), length)| LayerLength {
            name: name.to_string(),
            length: length.round() as i64,
        })
        .collect();
    Some(NetStatus {
        name: name.to_string(),
        endpoints,
        connected,
        groups,
        state,
        min_length: spanning_tree_length(&endpoint_positions).round() as i64,
        routed_length: layers.iter().map(|l| l.length).sum(),
        tracks,
        vias,
        locked,
        pads,
        layers,
        islands,
    })
}

/// Computes the routing state of all nets of the board.
pub fn board_status(board: &Board, detail: bool) -> Result<BoardStatus, ModelError> {
    let copper: BTreeMap<String, NetCopper> = connectivity::collect(board)?
        .into_iter()
        .map(|(name, items)| (name, connectivity::group(items)))
        .collect();
    let nets = copper
        .iter()
        .filter_map(|(name, copper)| net_status(board, name, copper, detail))
        .collect();
    Ok(BoardStatus { nets })
}
