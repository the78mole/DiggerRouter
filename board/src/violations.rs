//! Rule violations that the board contains already before routing (RK-074).
//!
//! Checked are the clearance between copper of different nets and the clearance of the copper
//! to the board edge: pads, tracks, vias and graphics on copper layers, as far as they belong
//! to a net. The rules follow the DRC of KiCad so that both name the same places. Between
//! nets the clearance applies that the path search keeps too: the larger one of the two net
//! classes, at least the smallest clearance of the board. If a pad or its component names a
//! clearance of its own, the largest own clearance of the two pieces applies instead of the
//! net classes. Tracks and vias of a differential pair may be closer to the copper of the
//! other net: the pair sets their clearance, only copper that touches is reported there.
//! Copper zones do not count: KiCad recomputes their fill.
//!
//! The core reports these places so that they do not count as errors of the routing. New
//! copper keeps the clearance to everything, also to copper that itself violates a rule: the
//! number of violations does not rise.
//!
//! @relation(RK-074, scope=file)

use crate::connectivity::{CopperItem, CopperSource};
use crate::model::Board;
use serde::Serialize;
use std::collections::BTreeMap;

/// This much may be missing from the required clearance before the place
/// counts as a violation. KiCad computes with the same tolerance of 0.5 µm:
/// shapes with slanted edges are otherwise off by fractions of a micrometre.
const TOLERANCE: i64 = 500;

/// A piece of copper of the board.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CopperRef {
    /// `pad`, `track`, `via` or `graphic`.
    pub kind: &'static str,
    /// The ID of the item in the board, for a pad `<component>.<pin>` if both
    /// are known.
    pub id: String,
    /// Name of the net of the copper.
    pub net: String,
}

/// Copper that is too close to foreign copper or to the board edge.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Violation {
    /// `clearance` between two nets, `edge` to the board edge.
    pub kind: &'static str,
    /// The first piece of copper.
    pub a: CopperRef,
    /// The second piece of copper. Missing for the board edge.
    pub b: Option<CopperRef>,
    /// Name of the copper layer on which the two are too close.
    pub layer: String,
    /// The clearance the two would have to keep, in nanometres. 0 in a
    /// differential pair: there the copper touches.
    pub clearance: i64,
}

fn reference(board: &Board, net: &str, item: &CopperItem) -> Option<CopperRef> {
    let (kind, id) = match item.source {
        CopperSource::Pad(i) => {
            let pad = &board.pads[i];
            let id = if pad.component.is_empty() || pad.number.is_empty() {
                pad.id.clone()
            } else {
                format!("{}.{}", pad.component, pad.number)
            };
            ("pad", id)
        }
        CopperSource::Track(i) => ("track", board.tracks[i].id.clone()),
        CopperSource::Via(i) => ("via", board.vias[i].id.clone()),
        CopperSource::Graphic(i) => ("graphic", board.graphics[i].id.clone()),
        CopperSource::Zone(_) => return None,
    };
    Some(CopperRef {
        kind,
        id,
        net: net.to_string(),
    })
}

/// The name of the second net of a differential pair as KiCad forms it: `+`
/// becomes `-`, `P` becomes `N` and vice versa, at the end of the name or
/// before a number at the end.
fn pair_name(net: &str) -> Option<String> {
    let stem = net.trim_end_matches(|c: char| c.is_ascii_digit());
    let digits = &net[stem.len()..];
    let mut chars = stem.chars();
    let other = match chars.next_back()? {
        '+' => '-',
        '-' => '+',
        'P' => 'N',
        'N' => 'P',
        'p' => 'n',
        'n' => 'p',
        _ => return None,
    };
    Some(format!("{}{other}{digits}", chars.as_str()))
}

/// The clearance violations in the copper of the board. `clearance` names the
/// clearance of the net class of a net.
///
/// The order is fixed: by the names of the nets and the position of the
/// copper in the board.
pub fn existing(
    board: &Board,
    copper: &BTreeMap<String, Vec<CopperItem>>,
    clearance: impl Fn(&str) -> i64,
) -> Vec<Violation> {
    // All copper with a net, sorted by the left edge: a piece is compared
    // only with those that begin before its right edge. Per piece: net,
    // clearance of the net class, own clearance.
    let mut items: Vec<(&str, i64, &CopperItem, Option<i64>)> = Vec::new();
    for (net, list) in copper {
        let class = clearance(net);
        for item in list {
            let own = match item.source {
                CopperSource::Zone(_) => continue,
                CopperSource::Pad(i) => board.pads[i].clearance,
                _ => None,
            };
            items.push((net.as_str(), class, item, own));
        }
    }
    // The second net of a pair: from the constraints of the net, otherwise by
    // the name if the board knows a net with the counterpart.
    let partner = |net: &str| -> Option<String> {
        let named = board
            .nets
            .iter()
            .find(|n| n.name == net)
            .and_then(|n| n.spec.pair.clone());
        named.or_else(|| pair_name(net).filter(|other| copper.contains_key(other)))
    };
    let partners: BTreeMap<&str, Option<String>> = copper
        .keys()
        .map(|net| (net.as_str(), partner(net)))
        .collect();
    let coupled =
        |a: &str, b: &str| partners[a].as_deref() == Some(b) || partners[b].as_deref() == Some(a);
    // Tracks and vias: what the router of a pair lays side by side, also past
    // the pad of the other net. Between two pads the ordinary clearance
    // applies.
    let routed =
        |item: &CopperItem| matches!(item.source, CopperSource::Track(_) | CopperSource::Via(_));
    let widest = items
        .iter()
        .map(|item| item.1.max(item.3.unwrap_or(0)))
        .max()
        .unwrap_or(0);
    let mut by_left: Vec<usize> = (0..items.len()).collect();
    by_left.sort_by_key(|&i| items[i].2.bbox().min.x);
    let mut found: Vec<((usize, usize), Violation)> = Vec::new();
    for (n, &i) in by_left.iter().enumerate() {
        let (net_a, class_a, a, own_a) = items[i];
        let reach = widest.max(board.rules.min_clearance);
        let right = a.bbox().max.x + reach;
        for &j in &by_left[n + 1..] {
            let (net_b, class_b, b, own_b) = items[j];
            if b.bbox().min.x > right {
                break;
            }
            if net_a == net_b {
                continue;
            }
            if !a.bbox().expanded(reach).intersects(&b.bbox()) {
                continue;
            }
            // A clearance of its own takes precedence over those of the net
            // classes. In the pair the clearance of the pair applies: here
            // only what touches counts.
            let gap = if (routed(a) || routed(b)) && coupled(net_a, net_b) {
                0
            } else {
                match (own_a, own_b) {
                    (None, None) => class_a.max(class_b),
                    (a, b) => a.unwrap_or(0).max(b.unwrap_or(0)),
                }
                .max(board.rules.min_clearance)
            };
            let Some(layer) = a.closer_than(b, gap - TOLERANCE) else {
                continue;
            };
            let (first, second) = if i < j { (i, j) } else { (j, i) };
            let refs = (
                reference(board, items[first].0, items[first].2),
                reference(board, items[second].0, items[second].2),
            );
            if let (Some(a), Some(b)) = refs {
                found.push((
                    (first, second),
                    Violation {
                        kind: "clearance",
                        a,
                        b: Some(b),
                        layer: board.layers[layer].name.clone(),
                        clearance: gap,
                    },
                ));
            }
        }
    }
    found.sort_by_key(|&(key, _)| key);
    let mut found: Vec<Violation> = found.into_iter().map(|(_, violation)| violation).collect();
    // Clearance to the board edge, at most one message per piece of copper.
    let gap = board.rules.min_copper_edge_clearance;
    for &(net, _, item, _) in &items {
        let layer = board
            .outline
            .iter()
            .flat_map(|stroke| stroke.points.windows(2))
            .find_map(|pair| item.closer_to_line(pair[0], pair[1], gap - TOLERANCE));
        if let (Some(layer), Some(a)) = (layer, reference(board, net, item)) {
            found.push(Violation {
                kind: "edge",
                a,
                b: None,
                layer: board.layers[layer].name.clone(),
                clearance: gap,
            });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::pair_name;

    /// @relation(RK-074, scope=function)
    #[test]
    fn pair_partner_follows_the_name() {
        assert_eq!(pair_name("USB_D+").as_deref(), Some("USB_D-"));
        assert_eq!(
            pair_name("/CM5/PCIE.CLK_N").as_deref(),
            Some("/CM5/PCIE.CLK_P")
        );
        assert_eq!(pair_name("LVDS_P3").as_deref(), Some("LVDS_N3"));
        assert_eq!(pair_name("GND"), None);
        assert_eq!(pair_name(""), None);
        assert_eq!(pair_name("12"), None);
    }
}
