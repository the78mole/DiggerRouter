//! Path search for new tracks and vias, level "no intervention" (RTE-001).
//!
//! The core adds the missing connections of a net and leaves everything
//! existing in place. It works without a grid (RK-001):
//!
//! - Every foreign copper, every drill hole and the board edge is described
//!   by a bounding octagon whose sides lie horizontally, vertically or at
//!   45°. Enlarged by the required clearance this yields the area in which
//!   the centre line of a new track must not lie. The octagon encloses the
//!   circle with this clearance, the computation is therefore always on the
//!   safe side (RK-005).
//! - The sides of these octagons and the straight lines through the anchor
//!   points form the lines on which a track can run. Their intersections are
//!   the nodes of the search. A track can thus run along an obstacle exactly
//!   at the smallest clearance.
//! - On it A* searches the path with the lowest cost from length, bends and
//!   vias (RK-003).
//!
//! All computations are integer in nanometres.
//!
//! A run consists of stages (`Stage`) in the sections preparation, path
//! search, post-processing and check (ARCH-012). The costs of the search are
//! made up of terms (`CostTerm`).
//!
//! Structure of the module:
//!
//! - `options`: settings and result of a run.
//! - `oct`, `world`, `setup`: octagons, obstacles and reading in the board.
//! - `cost`, `search`: costs and A* search.
//! - `anchors`, `job`, `sweep`: groups and anchor points of a net, the net in
//!   progress, tidying up.
//! - `router`: the state of a run and its steps (connect, copper zones,
//!   stubs, shove, rip up, post-optimise).
//! - `run`, `stages`: a run with its fallback strategies and the stages it
//!   consists of.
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

/// Allowance on every clearance so that rounding in KiCad violates nothing.
const MARGIN: i64 = 1_000;

/// Largest deviation between an arc and its chords.
const ARC_ERROR_NM: f64 = 1_000.0;

/// Cost in nanometres of track length.
const BEND_45: u64 = 150_000;
const BEND_90: u64 = 600_000;
const VIA_COST: u64 = 5_000_000;

/// At most this often the core tries the same connection (RK-073). Every
/// further attempt searches more thoroughly: with twice the budget and with
/// lines that apply twice as far around their obstacle.
///
/// @relation(RK-073, scope=function)
const MAX_TRIES: u32 = 3;

/// Weight of the length of a connection in the order, to which the number of
/// free exits is added (RK-051): a net with one exit comes before a free net
/// that is less than half as long. Measured on a dense board: if the exits
/// alone count before the length, clearly more stays open.
///
/// @relation(RK-051, scope=function)
const EXIT_BASE: u64 = 4;

const NO_NET: u32 = u32::MAX;

/// At most this many copper layers the core knows (RK-092).
const MAX_LAYERS: usize = 32;
const NO_DIR: u8 = 8;

/// The eight directions, ordered in a circle.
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

/// Bit mask of the layers from `a` to `b`, both included.
fn range_mask(a: usize, b: usize) -> u32 {
    let (lo, hi) = (a.min(b), a.max(b));
    (lo..=hi).fold(0, |mask, l| mask | 1 << l)
}

/// Routes the named nets with the defaults for the settings and without
/// cancellation. See `route_nets_with`.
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

/// Routes the named nets. Existing copper stays unchanged (RTE-001) and is used as well (RTE-002).
///
/// The core determines the order itself (RK-051): first the nets with short connections and few
/// free exits at their connections (length times `EXIT_BASE` plus exits). They have the fewest
/// alternatives, and they block the others the least. Last the name decides, so that the order of
/// the input does not change the result (RK-075).
///
/// What stays open in one pass, the next one tries more thoroughly (RK-050). The run ends according
/// to RK-070.
///
/// The level "rip up" can also make a run worse: it does not always get connected again what it
/// rips up. The core therefore routes with "shove" first and rips up only if something stays open
/// with it (RK-071).
///
/// If something stays open after that, the core repeats the routing with changed settings (RK-059),
/// see `Fallback`. Of all runs the best one counts: the one that leaves less open in total, or less
/// among the chosen nets and not more in total.
///
/// Clearance violations that the board already contains are reported separately by the result
/// (RK-074).
///
/// @relation(RTE-001, RTE-002, RK-051, RK-075, RK-050, RK-070, RK-071, RK-059, RK-074, scope=function)
pub fn route_nets_with(
    board: &Board,
    names: &[String],
    options: &Options,
    control: Control,
) -> Result<RouteResult, ModelError> {
    let start = Instant::now();
    // The time limit applies to all runs together.
    let rest = |ms: Option<u64>| ms.map(|ms| ms.saturating_sub(start.elapsed().as_millis() as u64));
    // Open connections: among the chosen nets and in total. The chosen ones
    // come first in the message.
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
    // Nets that stayed open in one of the runs. They accumulate across the
    // runs: otherwise a repetition would fall back to the order that has
    // already failed.
    let mut failed: BTreeSet<String> = BTreeSet::new();
    // Nets for which a run has relaid copper.
    let mut routed: BTreeSet<String> = BTreeSet::new();
    let mut best: Option<RouteResult> = None;
    // The runs in turn: the level set (with "rip up" first "shove"), then the
    // fallback strategies.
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
                // A strategy that changes nothing about this run would yield
                // the same result once more. The order changes only if the
                // core also routes nets that did not stay open.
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
        let best = best.as_mut().expect("just set");
        best.attempts = attempt;
        if let Some(end) = stopped {
            // The cancellation applies to the whole run, even if an earlier
            // result stays. Its nets are all routed to the end.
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
    let mut best = best.expect("at least one run");
    // What violated the clearances already before routing (RK-074).
    let nets = net_params(board);
    let copper = connectivity::collect(board)?;
    best.existing_violations = crate::violations::existing(board, &copper, |net| {
        nets.ids
            .get(net)
            .map_or(0, |&id| nets.params[id as usize].clearance)
    });
    Ok(best)
}

/// The height of the vias of a net for the track length (RTE-031) as KiCad
/// counts it: per via the distance between the topmost and the bottommost
/// layer on which a track of the net ends at the via, the copper of both
/// layers included. Without values for the stackup 0.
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
