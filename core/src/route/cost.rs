//! Vorgaben je Netz (`Params`) und Kosten der Suche (`Tune`) mit den
//! Anteilen, aus denen sie sich zusammensetzen (`CostTerm`).
//!
//! @relation(RK-003, scope=file)

use super::options::{Angles, Direction, Usage, ViaKind, ZoneCost, ZoneOptions};
use super::world::Costly;
use super::{DIRS, MAX_LAYERS};
use crate::model::Board;
use crate::planes::Plane;

/// Ein Via-Typ, den die Netzklasse erlaubt, mit seinen Maßen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ViaSpec {
    pub(super) kind: ViaKind,
    pub(super) diameter: i64,
    pub(super) drill: i64,
}

/// Kosten der Suche, aus den Einstellungen des Laufs.
pub(super) struct Tune {
    /// Kosten eines Schritts von 1 nm je Lage und Richtung, in
    /// Zehntausendsteln. 0 sperrt die Lage für Leiterbahnen.
    pub(super) rate: Vec<[u64; 8]>,
    /// Die Kosten des billigsten Via-Typs: untere Schranke für die Suche.
    pub(super) via_cost: u64,
    /// Kosten je Via-Typ in der Reihenfolge von `ViaKind` (RK-022).
    ///
    /// @relation(RK-022, scope=function)
    pub(super) via_costs: [u64; 3],
}

/// Größte Kosten eines Schritts von 1 nm, in Zehntausendsteln: das
/// Tausendfache der Länge.
pub(super) const MAX_RATE: u64 = 10_000_000;

/// Größte Kosten eines Vias: 1000 m Leiterbahn.
pub(super) const MAX_VIA_COST: u64 = 1_000_000_000_000;

/// Aufschlag in Prozent für Lagen, die nicht bevorzugt sind, wenn es
/// bevorzugte gibt (RTE-022).
///
/// @relation(RTE-022, scope=function)
const OTHER_LAYER: u64 = 200;

/// Aufschlag für eine Lage, die zu meiden ist, sobald sie doch nötig wird.
const AVOIDED_LAYER: u64 = 400;

/// Aufschlag quer zur Vorzugsrichtung und schräg zu ihr (RTE-023).
///
/// @relation(RTE-023, scope=function)
const ACROSS: u64 = 200;
const SLANTED: u64 = 150;

/// Ein Anteil an den Kosten der Wegsuche (ARCH-012). Die Anteile wirken
/// als Faktoren in Prozent: 100 ändert nichts, mehr verteuert. Zusammen
/// kosten sie nie weniger als die Länge. Ein neuer Anteil
/// kommt in die Liste von `cost_terms`, ohne dass sich die anderen ändern.
///
/// @relation(ARCH-012, ARCH-009, scope=function)
pub(super) trait CostTerm {
    /// Faktor für einen Schritt auf der Lage in Richtung `(dx, dy)`. 0
    /// sperrt die Lage für Leiterbahnen.
    fn track(&self, _layer: usize, _dir: (i64, i64)) -> u64 {
        100
    }

    /// Faktor für ein Via des Typs, in der Reihenfolge von `ViaKind`. Ein
    /// Faktor sperrt keinen Typ: Welche Typen erlaubt sind, legen die
    /// Einstellungen fest (RK-021).
    fn via(&self, _kind: usize) -> u64 {
        100
    }

    /// Flächen, in denen Leiterbahnen fremder Netze mehr kosten. So wirkt
    /// ein Anteil, der vom Ort abhängt.
    fn areas(&self) -> Vec<Costly> {
        Vec::new()
    }
}

/// Fremde Kupferflächen mit Aufschlag (RK-033).
///
/// @relation(RK-033, scope=function)
pub(super) struct ForeignPlanes<'a> {
    pub(super) board: &'a Board,
    pub(super) planes: &'a [Plane],
    /// Netz und Abstand je Insel.
    pub(super) rules: &'a [(u32, i64)],
    pub(super) zones: &'a ZoneOptions,
}

impl ForeignPlanes<'_> {
    /// Was die Einstellungen für die Fläche vorgeben.
    pub(super) fn cost(&self, plane: &Plane) -> ZoneCost {
        let zone = &self.board.zones[plane.zone];
        self.zones
            .areas
            .get(&zone.id)
            .or_else(|| self.zones.nets.get(&zone.net))
            .copied()
            .unwrap_or(self.zones.cost)
    }
}

impl CostTerm for ForeignPlanes<'_> {
    fn areas(&self) -> Vec<Costly> {
        self.planes
            .iter()
            .zip(self.rules)
            .filter_map(|(plane, &(net, _))| match self.cost(plane).extra() {
                Some(extra) if extra > 0 => Some(Costly {
                    polygon: plane.polygon.clone(),
                    layer: plane.layer,
                    net,
                    extra,
                }),
                _ => None,
            })
            .collect()
    }
}

/// Bevorzugte, gemiedene und gesperrte Lagen (RTE-021, RTE-022).
pub(super) struct LayerUsage<'a> {
    pub(super) usage: &'a [Usage],
    /// Auch die Lagen, die zu meiden sind, sind nutzbar.
    pub(super) relaxed: bool,
}

impl CostTerm for LayerUsage<'_> {
    fn track(&self, layer: usize, _dir: (i64, i64)) -> u64 {
        let preferred = self.usage.contains(&Usage::Prefer);
        match self.usage[layer] {
            Usage::Exclude => 0,
            Usage::Avoid if !self.relaxed => 0,
            Usage::Avoid => AVOIDED_LAYER,
            Usage::Normal if preferred => OTHER_LAYER,
            Usage::Normal | Usage::Prefer => 100,
        }
    }
}

/// Vorzugsrichtung je Lage (RTE-023).
pub(super) struct PreferredDirection<'a> {
    pub(super) direction: &'a [Direction],
}

impl CostTerm for PreferredDirection<'_> {
    fn track(&self, layer: usize, (dx, dy): (i64, i64)) -> u64 {
        let across = match self.direction[layer] {
            Direction::None => 0,
            Direction::Horizontal => dy,
            Direction::Vertical => dx,
        };
        let slanted = dx != 0 && dy != 0;
        match (across != 0, slanted) {
            (false, _) => 100,
            (true, true) => SLANTED,
            (true, false) => ACROSS,
        }
    }
}

impl Tune {
    /// Die Kosten aus den Anteilen für Lagen und Vorzugsrichtung.
    /// `relaxed`: Auch die Lagen, die zu meiden sind, sind nutzbar.
    #[cfg(test)]
    pub(super) fn new(
        count: usize,
        usage: &[Usage],
        direction: &[Direction],
        via_costs: [u64; 3],
        relaxed: bool,
    ) -> Tune {
        let terms: [&dyn CostTerm; 2] = [
            &LayerUsage { usage, relaxed },
            &PreferredDirection { direction },
        ];
        Tune::from_terms(count, via_costs, &terms)
    }

    /// Die Kosten aus ihren Anteilen (ARCH-012).
    ///
    /// @relation(ARCH-012, scope=function)
    pub(super) fn from_terms(count: usize, via_costs: [u64; 3], terms: &[&dyn CostTerm]) -> Tune {
        let rate = (0..count)
            .map(|layer| {
                let mut rates = [0; 8];
                for (k, &dir) in DIRS.iter().enumerate() {
                    let slanted = dir.0 != 0 && dir.1 != 0;
                    let length = if slanted { 14_142 } else { 10_000 };
                    let factors = terms.iter().map(|term| term.track(layer, dir));
                    let open = factors.clone().all(|factor| factor != 0);
                    let rate = factors.fold(length, |rate: u64, factor| {
                        rate.saturating_mul(factor) / 100
                    });
                    // Gesperrt ist die Richtung nur, wenn ein Anteil sie
                    // sperrt. Sonst kostet sie mindestens ihre Länge: Darauf
                    // baut die Schätzung der Suche. Nach oben begrenzt,
                    // damit die Summe der Kosten nie überläuft.
                    rates[k] = if open {
                        rate.clamp(length, MAX_RATE)
                    } else {
                        0
                    };
                }
                rates
            })
            .collect();
        let mut kind = 0;
        let via_costs = via_costs.map(|cost| {
            let cost = terms
                .iter()
                .fold(cost, |cost, term| cost.saturating_mul(term.via(kind)) / 100);
            kind += 1;
            // Begrenzt, damit die Summe der Kosten nie überläuft.
            cost.min(MAX_VIA_COST)
        });
        Tune {
            rate,
            via_cost: via_costs.into_iter().min().unwrap_or(0),
            via_costs,
        }
    }

    /// Lagen, auf denen Leiterbahnen laufen dürfen, als Bitmaske.
    pub(super) fn open(&self) -> u32 {
        self.rate
            .iter()
            .enumerate()
            .filter(|(_, rates)| rates.iter().any(|&rate| rate != 0))
            .fold(0, |mask, (layer, _)| mask | 1 << layer)
    }
}

/// Vorgaben für das Netz, das gerade geroutet wird.
#[derive(Clone, Copy)]
pub(super) struct Params {
    pub(super) net: u32,
    pub(super) clearance: i64,
    /// Breite der Leiterbahn je Lage (RK-040).
    ///
    /// @relation(RK-040, scope=function)
    pub(super) widths: [i64; MAX_LAYERS],
    pub(super) via_diameter: i64,
    pub(super) via_drill: i64,
    /// Die Via-Typen des Netzes in der Reihenfolge, in der der Kern sie
    /// bei gleichen Kosten bevorzugt (RK-020). Der erste ist das
    /// durchgehende Via mit `via_diameter` und `via_drill`.
    ///
    /// @relation(RK-020, scope=function)
    pub(super) via_types: [Option<ViaSpec>; 3],
    pub(super) angles: Angles,
    /// Der Kern strafft die Leiterbahnen des Netzes (RK-056).
    ///
    /// @relation(RK-056, scope=function)
    pub(super) tighten: bool,
    /// Kupferflächen zählen für das Netz nicht als Verbindung (RK-036).
    ///
    /// @relation(RK-036, scope=function)
    pub(super) plane_loops: bool,
}

impl Params {
    /// Breite der Leiterbahn auf der Lage (RK-040).
    ///
    /// @relation(RK-040, scope=function)
    pub(super) fn width(&self, layer: usize) -> i64 {
        self.widths[layer.min(MAX_LAYERS - 1)]
    }

    /// Halbe Breite der Leiterbahn auf der Lage, aufgerundet.
    pub(super) fn half(&self, layer: usize) -> i64 {
        let width = self.width(layer);
        width / 2 + width % 2
    }

    /// Die größte Breite auf den Lagen der Maske.
    pub(super) fn widest(&self, layers: u32) -> i64 {
        (0..MAX_LAYERS)
            .filter(|&l| layers & 1 << l != 0)
            .map(|l| self.widths[l])
            .max()
            .unwrap_or(self.widths[0])
    }
}
