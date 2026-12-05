//! Routing-Stand je Netz (RTE-010 bis RTE-014, SIG-019, SIG-020).
//!
//! @relation(RTE-010, RTE-011, RTE-012, RTE-013, RTE-014, SIG-019, SIG-020, scope=file)

use crate::connectivity::{self, ModelError, NetCopper, Source};
use crate::geom::Pt;
use crate::model::Board;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RoutingState {
    /// Das Netz hat nur einen Endpunkt, es gibt nichts zu routen (SIG-011).
    ///
    /// @relation(SIG-011, scope=function)
    Single,
    Unrouted,
    Partial,
    Routed,
}

#[derive(Clone, Debug, Serialize)]
pub struct NetStatus {
    pub name: String,
    /// `y`: Zahl der Endpunkte (RTE-010).
    ///
    /// @relation(RTE-010, scope=function)
    pub endpoints: usize,
    /// `x`: Zahl der verbundenen Endpunkte (RTE-012, RTE-014).
    ///
    /// @relation(RTE-012, RTE-014, scope=function)
    pub connected: usize,
    /// `k`: Zahl der Gruppen untereinander verbundener Endpunkte.
    pub groups: usize,
    pub state: RoutingState,
    /// Länge des minimalen Spannbaums über die Endpunkte in Nanometern.
    pub min_length: i64,
    /// Summe der Längen aller Leiterbahnen in Nanometern.
    pub routed_length: i64,
    pub tracks: usize,
    pub vias: usize,
    /// Gesperrte Leiterbahnen und Vias, für die Rückfrage vor dem Auflösen.
    pub locked: usize,
    /// Die Gruppen verbundener Endpunkte als IDs der Pads. Nur auf Wunsch
    /// (`detail`) und nur für Netze, die nicht vollständig geroutet sind.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub islands: Option<Vec<Vec<String>>>,
}

#[derive(Clone, Debug, Serialize)]
pub struct BoardStatus {
    /// Netze mit mindestens einem Endpunkt, nach Name sortiert.
    pub nets: Vec<NetStatus>,
}

/// Länge des minimalen Spannbaums über die Luftlinien zwischen den Punkten.
pub fn spanning_tree_length(points: &[Pt]) -> f64 {
    if points.len() < 2 {
        return 0.0;
    }
    // Prim: für große Netze schneller als alle Kanten zu sortieren.
    let mut best: Vec<i128> = points.iter().map(|p| p.dist2(points[0])).collect();
    let mut done = vec![false; points.len()];
    done[0] = true;
    let mut total = 0.0;
    for _ in 1..points.len() {
        let next = (0..points.len())
            .filter(|&i| !done[i])
            .min_by_key(|&i| best[i])
            .expect("es gibt noch offene Punkte");
        done[next] = true;
        total += (best[next] as f64).sqrt();
        for i in 0..points.len() {
            if !done[i] {
                best[i] = best[i].min(points[i].dist2(points[next]));
            }
        }
    }
    total
}

/// @relation(RTE-014, scope=function)
fn net_status(board: &Board, name: &str, copper: &NetCopper, detail: bool) -> Option<NetStatus> {
    let mut endpoint_groups: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    let mut endpoint_positions = Vec::new();
    let mut groups_with_track: BTreeSet<usize> = BTreeSet::new();
    let (mut tracks, mut vias, mut locked) = (0, 0, 0);
    let mut routed_length = 0.0;

    for (item, &group) in copper.items.iter().zip(&copper.group) {
        match item.source {
            Source::Pad(i) => {
                let pad = &board.pads[i];
                if !pad.no_connect {
                    endpoint_groups
                        .entry(group)
                        .or_default()
                        .push(pad.id.clone());
                    endpoint_positions.push(pad.position);
                }
            }
            Source::Track(i) => {
                tracks += 1;
                routed_length += item.length;
                locked += board.tracks[i].locked as usize;
                groups_with_track.insert(group);
            }
            Source::Via(i) => {
                vias += 1;
                locked += board.vias[i].locked as usize;
            }
            Source::Zone(_) | Source::Graphic(_) => {}
        }
    }

    let endpoints = endpoint_positions.len();
    if endpoints == 0 && tracks + vias == 0 {
        // Ohne Endpunkt gibt es nichts zu routen. Liegen aber noch
        // Leiterbahnen oder Vias im Netz, muss es sich auflösen lassen.
        return None;
    }
    let groups = endpoint_groups.len();
    let connected = if endpoints < 2 {
        0
    } else if groups == endpoints {
        // Kein Endpunkt ist mit einem anderen verbunden. Hängt an einem
        // Endpunkt schon eine Leiterbahn, gilt x = 1 (RTE-014).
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
    Some(NetStatus {
        name: name.to_string(),
        endpoints,
        connected,
        groups,
        state,
        min_length: spanning_tree_length(&endpoint_positions).round() as i64,
        routed_length: routed_length.round() as i64,
        tracks,
        vias,
        locked,
        islands,
    })
}

/// Berechnet den Routing-Stand aller Netze der Platine.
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
