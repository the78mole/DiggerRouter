//! Routing-Stand je Netz (RTE-010 bis RTE-014, SIG-019, SIG-020), dazu die
//! Endpunkte und die Länge je Lage für die Tooltips der Signalliste
//! (SIG-025, SIG-029).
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
    /// Die Endpunkte des Netzes als Paare aus Bauteil und Nummer des Pads,
    /// sortiert (SIG-025).
    ///
    /// @relation(SIG-025, scope=function)
    pub pads: Vec<(String, String)>,
    /// Die Länge der Leiterbahnen je Lage in Nanometern, in der Reihenfolge
    /// des Lagenaufbaus. Lagen ohne Leiterbahn des Netzes fehlen. Die Summe
    /// ist `routed_length` (SIG-029).
    ///
    /// @relation(SIG-029, scope=function)
    pub layers: Vec<LayerLength>,
    /// Die Gruppen verbundener Endpunkte als IDs der Pads. Nur auf Wunsch
    /// (`detail`) und nur für Netze, die nicht vollständig geroutet sind.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub islands: Option<Vec<Vec<String>>>,
}

/// Die Länge der Leiterbahnen eines Netzes auf einer Lage.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LayerLength {
    pub name: String,
    pub length: i64,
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
    let mut pads = Vec::new();
    // Länge je Lage, nach der Stelle der Lage im Lagenaufbau.
    let mut layer_lengths: BTreeMap<(usize, &str), f64> = BTreeMap::new();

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
                    pads.push((pad.component.clone(), pad.number.clone()));
                }
            }
            Source::Track(i) => {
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
    // Die Reihenfolge der Platine darf das Ergebnis nicht ändern (RK-075).
    pads.sort();
    // Gerundet wird je Lage: So ergeben die Lagen zusammen genau die
    // geroutete Länge.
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
