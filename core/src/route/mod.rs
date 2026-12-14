//! Wegsuche für neue Leiterbahnen und Vias, Stufe "kein Eingriff" (RTE-001).
//!
//! Der Kern ergänzt die fehlenden Verbindungen eines Netzes und lässt alles
//! Vorhandene stehen. Er arbeitet ohne Raster (RK-001):
//!
//! - Jedes fremde Kupfer, jede Bohrung und der Platinenrand wird durch ein
//!   umschließendes Achteck beschrieben, dessen Seiten waagerecht, senkrecht
//!   oder unter 45° liegen. Um den nötigen Abstand vergrößert ergibt das die
//!   Fläche, in der die Mittellinie einer neuen Leiterbahn nicht liegen darf.
//!   Das Achteck umschließt den Kreis mit diesem Abstand, die Rechnung liegt
//!   deshalb immer auf der sicheren Seite (RK-005).
//! - Die Seiten dieser Achtecke und die Geraden durch die Anschlusspunkte
//!   bilden die Linien, auf denen eine Leiterbahn laufen kann. Ihre
//!   Schnittpunkte sind die Knoten der Suche. Eine Leiterbahn kann so genau
//!   im kleinsten Abstand an einem Hindernis entlanglaufen.
//! - A* sucht darauf den Weg mit den geringsten Kosten aus Länge, Knicken
//!   und Vias (RK-003).
//!
//! Alle Rechnungen sind ganzzahlig in Nanometern.
//!
//! Ein Lauf besteht aus Stufen (`Stage`) in den Abschnitten Vorbereitung,
//! Wegsuche, Nachbearbeitung und Prüfung (ARCH-012). Die Kosten der Suche
//! setzen sich aus Anteilen zusammen (`CostTerm`).
//!
//! Aufbau des Moduls:
//!
//! - `options`: Einstellungen und Ergebnis eines Laufs.
//! - `oct`, `world`, `setup`: Achtecke, Hindernisse und das Einlesen der
//!   Platine.
//! - `cost`, `search`: Kosten und A*-Suche.
//! - `anchors`, `job`, `sweep`: Gruppen und Anschlusspunkte eines Netzes,
//!   das Netz in Arbeit, Aufräumen.
//! - `router`: der Stand eines Laufs und seine Schritte (verbinden,
//!   Kupferflächen, Stummel, schieben, auflösen, nachoptimieren).
//! - `run`, `stages`: ein Lauf mit seinen Ausweichstrategien und die Stufen,
//!   aus denen er besteht.
//!
//! @relation(RTE-001, RK-001, RK-005, RK-003, ARCH-012, scope=file)

#![allow(clippy::needless_range_loop)]

mod anchors;
mod cost;
mod job;
mod oct;
mod options;
mod router;
mod run;
mod search;
mod setup;
mod stages;
mod sweep;
#[cfg(test)]
mod tests;
mod world;
#[cfg(test)]
mod world_tests;

pub use options::{
    Angles, Control, CutZone, Direction, End, LayerOption, Level, NetReport, NewTrack, NewVia,
    ObstacleWord, OpenConnection, Options, PadRef, Progress, RouteResult, Usage, ViaKind,
    ViaOptions, ZoneCost, ZoneOptions, MAX_ZONE_FACTOR,
};

use crate::connectivity::{self, ModelError};
use crate::model::Board;
use run::{route_once, FALLBACKS};
use setup::net_params;
use stages::{default_stages, Plan};
use std::collections::BTreeSet;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

/// Zuschlag auf jeden Abstand, damit Rundungen in KiCad nichts verletzen.
const MARGIN: i64 = 1_000;

/// Größte Abweichung zwischen einem Bogen und seinen Sehnen.
const ARC_ERROR_NM: f64 = 1_000.0;

/// Kosten in Nanometern Leiterbahnlänge.
const BEND_45: u64 = 150_000;
const BEND_90: u64 = 600_000;
const VIA_COST: u64 = 5_000_000;

/// So oft versucht der Kern dieselbe Verbindung höchstens (RK-073). Jeder
/// weitere Versuch sucht gründlicher: mit doppeltem Budget und mit Linien,
/// die doppelt so weit um ihr Hindernis herum gelten.
///
/// @relation(RK-073, scope=function)
const MAX_TRIES: u32 = 3;

/// Gewicht der Länge einer Verbindung in der Reihenfolge, zu dem die Zahl
/// der freien Austritte kommt (RK-051): Ein Netz mit einem Austritt kommt
/// vor einem freien Netz, das weniger als halb so lang ist. Gemessen auf
/// einer dichten Platine: Zählen die Austritte allein vor der Länge,
/// bleibt deutlich mehr offen.
///
/// @relation(RK-051, scope=function)
const EXIT_BASE: u64 = 4;

const NO_NET: u32 = u32::MAX;

/// So viele Kupferlagen kennt der Kern höchstens (RK-092).
const MAX_LAYERS: usize = 32;
const NO_DIR: u8 = 8;

/// Die acht Richtungen, im Kreis geordnet.
const DIRS: [(i64, i64); 8] = [
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];

/// Bitmaske der Lagen von `a` bis `b`, beide eingeschlossen.
fn range_mask(a: usize, b: usize) -> u32 {
    let (lo, hi) = (a.min(b), a.max(b));
    (lo..=hi).fold(0, |mask, l| mask | 1 << l)
}

/// Routet die genannten Netze mit den Vorgaben für die Einstellungen und
/// ohne Abbruch. Siehe `route_nets_with`.
pub fn route_nets(board: &Board, names: &[String]) -> Result<RouteResult, ModelError> {
    let cancel = AtomicBool::new(false);
    route_nets_with(
        board,
        names,
        &Options::default(),
        Control {
            cancel: &cancel,
            progress: &mut |_| {},
        },
    )
}

/// Routet die genannten Netze. Vorhandenes Kupfer bleibt unverändert
/// (RTE-001) und wird mitbenutzt (RTE-002).
///
/// Der Kern legt die Reihenfolge selbst fest (RK-051): zuerst die Netze mit
/// kurzen Verbindungen und wenigen freien Austritten an ihren Anschlüssen
/// (Länge mal `EXIT_BASE` plus Austritte). Sie haben die wenigsten
/// Ausweichmöglichkeiten, und sie versperren den anderen am wenigsten.
/// Zuletzt entscheidet der Name, damit die Reihenfolge der Eingabe das
/// Ergebnis nicht ändert (RK-075).
///
/// Was in einem Durchgang offen bleibt, versucht der nächste gründlicher
/// (RK-050). Der Lauf endet nach RK-070.
///
/// Die Stufe "auflösen" kann einen Lauf auch verschlechtern: Was sie
/// auflöst, bekommt sie nicht immer wieder verbunden. Der Kern routet
/// deshalb zuerst mit "schieben" und löst nur auf, wenn dabei etwas offen
/// bleibt (RK-071).
///
/// Bleibt danach etwas offen, wiederholt der Kern das Routing mit
/// geänderten Einstellungen (RK-059), siehe `Fallback`. Von allen Läufen
/// gilt der beste: der insgesamt weniger offen lässt, oder bei den
/// gewählten Netzen weniger und insgesamt nicht mehr.
///
/// Abstandsverletzungen, die die Platine schon enthält, meldet das
/// Ergebnis getrennt (RK-074).
///
/// @relation(RTE-001, RTE-002, RK-051, RK-075, RK-050, RK-070, RK-071, RK-059, RK-074, scope=function)
pub fn route_nets_with(
    board: &Board,
    names: &[String],
    options: &Options,
    control: Control,
) -> Result<RouteResult, ModelError> {
    let start = Instant::now();
    // Das Zeitlimit gilt für alle Läufe zusammen.
    let rest = |ms: Option<u64>| ms.map(|ms| ms.saturating_sub(start.elapsed().as_millis() as u64));
    // Offene Verbindungen: bei den gewählten Netzen und insgesamt. Die
    // gewählten stehen in der Meldung vorn.
    let open = |result: &RouteResult| -> (usize, usize) {
        let count = |nets: &[NetReport]| -> usize {
            nets.iter()
                .filter(|net| !net.excluded)
                .map(|net| net.open.len())
                .sum()
        };
        let asked = names.len().min(result.nets.len());
        (count(&result.nets[..asked]), count(&result.nets))
    };
    let better = |new: &RouteResult, old: &RouteResult| {
        let (new, old) = (open(new), open(old));
        new.1 < old.1 || (new.0 < old.0 && new.1 <= old.1)
    };
    let over = |result: &RouteResult| matches!(result.end, End::Cancelled | End::TimeLimit);
    let Control { cancel, progress } = control;
    let mut attempt = 0;
    // Netze, die in einem der Läufe offen geblieben sind. Sie sammeln sich
    // über die Läufe: Sonst fiele eine Wiederholung auf die Reihenfolge
    // zurück, die schon gescheitert ist.
    let mut failed: BTreeSet<String> = BTreeSet::new();
    // Netze, für die ein Lauf Kupfer verlegt hat.
    let mut routed: BTreeSet<String> = BTreeSet::new();
    let mut best: Option<RouteResult> = None;
    // Die Läufe der Reihe nach: die eingestellte Stufe (bei "auflösen"
    // zuerst "schieben"), dann die Ausweichstrategien.
    let gentle = (options.level == Level::Dissolve).then_some(Level::Shove);
    let regular = gentle
        .into_iter()
        .chain([options.level])
        .map(|level| (level, None));
    let fallbacks = FALLBACKS
        .iter()
        .take(options.fallback_runs as usize)
        .map(|&fallback| (options.level, Some(fallback)));
    for (level, fallback) in regular.chain(fallbacks) {
        let mut run = Options {
            level,
            time_limit_ms: rest(options.time_limit_ms),
            ..options.clone()
        };
        let first = match fallback {
            None => BTreeSet::new(),
            Some(fallback) => {
                // Eine Strategie, die an diesem Lauf nichts ändert, brächte
                // dasselbe Ergebnis noch einmal.
                // Die Reihenfolge ändert sich nur, wenn der Kern auch
                // Netze routet, die nicht offen geblieben sind.
                let reorders = routed.iter().any(|name| !failed.contains(name));
                if !fallback.apply(&mut run, reorders) {
                    continue;
                }
                failed.clone()
            }
        };
        attempt += 1;
        let result = route_once(
            board,
            names,
            &run,
            Plan { attempt, first },
            Control {
                cancel,
                progress: &mut *progress,
            },
            &default_stages(),
        )?;
        routed.extend(
            result
                .nets
                .iter()
                .filter(|net| net.tracks + net.vias > 0)
                .map(|net| net.name.clone()),
        );
        failed.extend(
            result
                .nets
                .iter()
                .filter(|net| !net.complete && !net.excluded)
                .map(|net| net.name.clone()),
        );
        let stopped = over(&result).then_some(result.end);
        best = Some(match best {
            Some(old) if !better(&result, &old) => old,
            _ => result,
        });
        let best = best.as_mut().expect("eben gesetzt");
        best.attempts = attempt;
        if let Some(end) = stopped {
            // Der Abbruch gilt für den ganzen Lauf, auch wenn ein früheres
            // Ergebnis bleibt. Dessen Netze sind alle zu Ende geroutet.
            if best.end != End::Complete && best.end != end {
                best.end = end;
                best.active = None;
            }
            break;
        }
        if best.end == End::Complete {
            break;
        }
    }
    let mut best = best.expect("mindestens ein Lauf");
    // Was schon vor dem Routen gegen die Abstände verstieß (RK-074).
    let nets = net_params(board);
    let copper = connectivity::collect(board)?;
    best.existing_violations = crate::violations::existing(board, &copper, |net| {
        nets.ids
            .get(net)
            .map_or(0, |&id| nets.params[id as usize].clearance)
    });
    Ok(best)
}

/// Die Höhe der Vias eines Netzes für die Leitungslänge (RTE-031), wie
/// KiCad sie zählt: je Via der Abstand zwischen der obersten und der
/// untersten Lage, auf der eine Leiterbahn des Netzes am Via endet, das
/// Kupfer beider Lagen eingeschlossen. Ohne Angaben zum Lagenaufbau 0.
///
/// @relation(RTE-031, scope=function)
pub fn via_heights(board: &Board, net: &str) -> i64 {
    let index = |name: &str| board.layers.iter().position(|layer| layer.name == name);
    let mut sum = 0;
    for via in board.vias.iter().filter(|via| via.net == net) {
        let (Some(first), Some(last)) = (index(&via.layers.0), index(&via.layers.1)) else {
            continue;
        };
        let (first, last) = (first.min(last), first.max(last));
        let touched = board
            .tracks
            .iter()
            .filter(|track| track.net == net)
            .filter(|track| track.start == via.position || track.end == via.position)
            .filter_map(|track| index(&track.layer))
            .filter(|layer| (first..=last).contains(layer));
        let (mut upper, mut lower) = (usize::MAX, 0);
        for layer in touched {
            upper = upper.min(layer);
            lower = lower.max(layer);
        }
        if upper >= lower {
            continue;
        }
        if let (Some(top), Some(bottom)) = (board.layers[upper].top, board.layers[lower].bottom) {
            sum += (bottom - top).max(0);
        }
    }
    sum
}
