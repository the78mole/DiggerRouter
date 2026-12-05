//! Regelverletzungen, die die Platine schon vor dem Routen enthält (RK-074).
//!
//! Geprüft wird der Abstand zwischen Kupfer verschiedener Netze und der
//! Abstand des Kupfers zum Platinenrand: Pads, Leiterbahnen, Vias und Grafik
//! auf Kupferlagen, soweit sie zu einem Netz gehören. Die Regeln folgen dem
//! DRC von KiCad, damit beide dieselben Stellen nennen. Zwischen Netzen gilt der Abstand, den
//! auch die Wegsuche einhält: der größere der beiden Netzklassen, mindestens
//! der kleinste Abstand der Platine. Nennt ein Pad oder sein Bauteil einen
//! eigenen Abstand, gilt statt der Netzklassen der größte eigene Abstand
//! der beiden Stücke. Leiterbahnen und Vias eines differentiellen Paars dürfen
//! dem Kupfer des anderen Netzes näher sein: Ihren Abstand gibt das Paar vor,
//! gemeldet wird dort nur Kupfer, das sich berührt. Kupferflächen
//! zählen nicht mit: Ihre Füllung berechnet KiCad neu.
//!
//! Der Kern meldet diese Stellen, damit sie nicht als Fehler des Routens
//! gelten. Neues Kupfer hält den Abstand zu allem ein, auch zu Kupfer, das
//! selbst eine Regel verletzt: Die Zahl der Verletzungen steigt nicht.
//!
//! @relation(RK-074, scope=file)

use crate::connectivity::{Item, Source};
use crate::model::Board;
use serde::Serialize;
use std::collections::BTreeMap;

/// So viel darf zum verlangten Abstand fehlen, bevor die Stelle als
/// Verletzung gilt. KiCad rechnet mit derselben Toleranz von 0,5 µm:
/// Formen mit schrägen Kanten liegen sonst um Bruchteile eines Mikrometers
/// daneben.
const TOLERANCE: i64 = 500;

/// Ein Stück Kupfer der Platine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CopperRef {
    /// `pad`, `track`, `via` oder `graphic`.
    pub kind: &'static str,
    /// Die ID des Elements in der Platine, beim Pad `<Bauteil>.<Pin>`,
    /// wenn beides bekannt ist.
    pub id: String,
    pub net: String,
}

/// Kupfer, das fremdem Kupfer oder dem Platinenrand zu nah ist.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Violation {
    /// `clearance` zwischen zwei Netzen, `edge` zum Platinenrand.
    pub kind: &'static str,
    pub a: CopperRef,
    /// Das zweite Stück Kupfer. Fehlt beim Platinenrand.
    pub b: Option<CopperRef>,
    pub layer: String,
    /// Der Abstand, den die beiden halten müssten, in Nanometern. 0 im
    /// differentiellen Paar: Dort berührt sich das Kupfer.
    pub clearance: i64,
}

fn reference(board: &Board, net: &str, item: &Item) -> Option<CopperRef> {
    let (kind, id) = match item.source {
        Source::Pad(i) => {
            let pad = &board.pads[i];
            let id = if pad.component.is_empty() || pad.number.is_empty() {
                pad.id.clone()
            } else {
                format!("{}.{}", pad.component, pad.number)
            };
            ("pad", id)
        }
        Source::Track(i) => ("track", board.tracks[i].id.clone()),
        Source::Via(i) => ("via", board.vias[i].id.clone()),
        Source::Graphic(i) => ("graphic", board.graphics[i].id.clone()),
        Source::Zone(_) => return None,
    };
    Some(CopperRef {
        kind,
        id,
        net: net.to_string(),
    })
}

/// Der Name des zweiten Netzes eines differentiellen Paars, wie KiCad ihn
/// bildet: Aus `+` wird `-`, aus `P` wird `N` und umgekehrt, am Ende des
/// Namens oder vor einer Nummer am Ende.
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

/// Die Abstandsverletzungen im Kupfer der Platine. `clearance` nennt den
/// Abstand der Netzklasse eines Netzes.
///
/// Die Reihenfolge ist fest: nach den Namen der Netze und der Stelle des
/// Kupfers in der Platine.
pub fn existing(
    board: &Board,
    copper: &BTreeMap<String, Vec<Item>>,
    clearance: impl Fn(&str) -> i64,
) -> Vec<Violation> {
    // Alles Kupfer mit Netz, nach der linken Kante sortiert: Ein Stück
    // wird nur mit denen verglichen, die vor seiner rechten Kante beginnen.
    // Je Stück: Netz, Abstand der Netzklasse, eigener Abstand.
    let mut items: Vec<(&str, i64, &Item, Option<i64>)> = Vec::new();
    for (net, list) in copper {
        let class = clearance(net);
        for item in list {
            let own = match item.source {
                Source::Zone(_) => continue,
                Source::Pad(i) => board.pads[i].clearance,
                _ => None,
            };
            items.push((net.as_str(), class, item, own));
        }
    }
    // Das zweite Netz eines Paars: aus den Vorgaben des Netzes, sonst nach
    // dem Namen, wenn die Platine ein Netz mit dem Gegenstück kennt.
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
    // Leiterbahnen und Vias: was der Router eines Paars nebeneinander legt,
    // auch am Pad des anderen Netzes vorbei. Zwischen zwei Pads gilt der
    // gewöhnliche Abstand.
    let routed = |item: &Item| matches!(item.source, Source::Track(_) | Source::Via(_));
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
            // Ein eigener Abstand geht vor denen der Netzklassen. Im Paar
            // gilt der Abstand des Paars: Hier zählt nur, was sich berührt.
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
    // Abstand zum Platinenrand, je Stück Kupfer höchstens eine Meldung.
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
