//! A run of the core and the fallback strategies for repeated runs.
//!
//! @relation(RK-059, RTE-030, scope=file)

use super::control::Control;
use super::cost::ForeignZones;
use super::net_rules::net_table;
use super::options::{Direction, InterventionLevel, Options, DEFAULT_FALLBACK_RUNS};
use super::prepare::{self, LayerSettings};
use super::result::{EndReason, NetReport, RouteResult};
use super::router::state::{IslandTracker, RipUpState, SearchSettings, ShoveState, StopSignal};
use super::router::Router;
use super::setup::{build_obstacle_map, Layers};
use super::stages::{default_stages, AttemptPlan, Phase, Stage, StageContext};
use crate::zone_islands;
use digger_board::connectivity;
use digger_board::error::ModelError;
use digger_board::model::Board;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

/// A fallback strategy (RK-059): what a repeated run does differently from
/// the run with the settings of the user.
///
/// @relation(RK-059, scope=function)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fallback {
    /// The nets that have stayed open so far get their turn first: they find
    /// the board as free as possible.
    FailedFirst,
    /// Additionally the preferred directions of the layers do not apply, and
    /// a via costs half: the paths get shorter and block less.
    Relaxed,
}

/// The fallback strategies in the order in which the core tries them.
pub(super) const FALLBACKS: [Fallback; 2] = [Fallback::FailedFirst, Fallback::Relaxed];

// The default of the settings uses every strategy once.
const _: () = assert!(FALLBACKS.len() == DEFAULT_FALLBACK_RUNS as usize);

impl Fallback {
    /// Sets up the run. `false` if the strategy would change nothing about
    /// it.
    pub(super) fn apply(self, run: &mut Options, reorders: bool) -> bool {
        match self {
            Fallback::FailedFirst => reorders,
            Fallback::Relaxed => {
                let directed = run
                    .layers
                    .iter()
                    .any(|layer| layer.direction != Direction::None);
                for layer in &mut run.layers {
                    layer.direction = Direction::None;
                }
                let before = (run.vias.cost, run.vias.blind_cost, run.vias.micro_cost);
                run.vias.cost /= 2;
                run.vias.blind_cost = run.vias.blind_cost.map(|cost| cost / 2);
                run.vias.micro_cost = run.vias.micro_cost.map(|cost| cost / 2);
                let cheaper = before != (run.vias.cost, run.vias.blind_cost, run.vias.micro_cost);
                directed || (run.vias.allowed && cheaper)
            }
        }
    }
}

/// A run with exactly the intervention level of the settings.
///
/// @relation(RK-033, RK-055, RTE-034, RK-042, RK-057, scope=function)
pub(super) fn route_once<'a>(
    board: &'a Board,
    names: &[String],
    options: &'a Options,
    plan: AttemptPlan,
    control: Control<'a>,
    stages: &[Box<dyn Stage>],
) -> Result<RouteResult, ModelError> {
    connectivity::check_layers(board)?;
    let layers = Layers::of(board);
    // The time limit applies to the whole run, also to the preparation.
    let deadline = options
        .time_limit_ms
        .map(|ms| Instant::now() + Duration::from_millis(ms));
    let nets = net_table(board);
    let mut map = build_obstacle_map(board, &nets, &layers)?;
    map.via_in_pad = options.vias.in_pad;
    let layer_settings = LayerSettings::read(board, &layers, options)?;
    let mut copper = connectivity::collect(board)?;
    let islands = zone_islands::islands(board, &copper);
    let island_rules = prepare::island_rules(board, &nets, &islands);
    let foreign = ForeignZones {
        board,
        islands: &islands,
        rules: &island_rules,
        zones: &options.zones,
    };
    let (costs, relaxed) =
        prepare::search_costs(board, options, &layer_settings, &foreign, &mut map);
    prepare::add_zone_obstacles(&mut map, &foreign);
    let net_names = prepare::net_names(&nets);
    let rules_by_net = prepare::rules_by_net(board, options, &nets, &net_names);
    prepare::set_give_way(&mut map, board, options, &net_names, &rules_by_net);
    let router = Router {
        board,
        map,
        result: RouteResult::default(),
        stop: StopSignal {
            cancel: control.cancel,
            deadline,
        },
        search: SearchSettings {
            costs,
            relaxed,
            vias: options.vias.allowed,
            ceiling: None,
        },
        level: options.level,
        shove: ShoveState::new(options.shove_depth, options.shove_locked),
        rip_up: RipUpState::new(options.priority_rip_cost),
        zones: IslandTracker::new(islands, island_rules),
        names: net_names,
        rules_by_net,
    };
    let (jobs, slots) = prepare::jobs(&router, options, names, &nets, &layers, &mut copper)?;
    let mut ctx = StageContext {
        board,
        options,
        plan,
        router,
        jobs,
        slots,
        asked: 0,
        total: 0,
        end: None,
        progress: control.progress,
    };
    run_stages(&mut ctx, stages)?;
    Ok(ctx.router.result)
}

/// Runs the stages ordered by sections, within a section in the order of the
/// list.
fn run_stages(ctx: &mut StageContext, stages: &[Box<dyn Stage>]) -> Result<(), ModelError> {
    let mut order: Vec<&dyn Stage> = stages.iter().map(|stage| stage.as_ref()).collect();
    order.sort_by_key(|stage| stage.phase());
    let mut prepared = false;
    for stage in order {
        if !prepared && stage.phase() > Phase::Prepare {
            ctx.snapshot();
            prepared = true;
        }
        stage.run(ctx)?;
    }
    Ok(())
}

/// Open connections of a result: among the chosen nets and in total. The
/// chosen ones come first in the message.
fn open_connections(names: &[String], result: &RouteResult) -> (usize, usize) {
    let count = |nets: &[NetReport]| -> usize {
        nets.iter()
            .filter(|net| !net.excluded)
            .map(|net| net.open.len())
            .sum()
    };
    let asked = names.len().min(result.nets.len());
    (count(&result.nets[..asked]), count(&result.nets))
}

/// Is the new result the better one: less open in total, or less among the
/// chosen nets and not more in total.
fn better(names: &[String], new: &RouteResult, old: &RouteResult) -> bool {
    let (new, old) = (open_connections(names, new), open_connections(names, old));
    new.1 < old.1 || (new.0 < old.0 && new.1 <= old.1)
}

/// Did the user or the time limit end the run?
fn stopped_early(result: &RouteResult) -> bool {
    matches!(result.end, EndReason::Cancelled | EndReason::TimeLimit)
}

/// Routes in several runs and returns the best result: first with the level
/// set (with "rip up" first "shove", RK-071), then with the fallback
/// strategies (RK-059).
///
/// @relation(RK-059, RK-071, scope=function)
pub(super) fn best_attempt(
    board: &Board,
    names: &[String],
    options: &Options,
    control: Control,
) -> Result<RouteResult, ModelError> {
    let start = Instant::now();
    // The time limit applies to all runs together.
    let rest = |ms: Option<u64>| ms.map(|ms| ms.saturating_sub(start.elapsed().as_millis() as u64));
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
    let gentle = (options.level == InterventionLevel::Dissolve).then_some(InterventionLevel::Shove);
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
            AttemptPlan { attempt, first },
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
        let stopped = stopped_early(&result).then_some(result.end);
        best = Some(match best {
            Some(old) if !better(names, &result, &old) => old,
            _ => result,
        });
        let best = best.as_mut().expect("just set");
        best.attempts = attempt;
        if let Some(end) = stopped {
            // The cancellation applies to the whole run, even if an earlier
            // result stays. Its nets are all routed to the end.
            if best.end != EndReason::Complete && best.end != end {
                best.end = end;
                best.active = None;
            }
            break;
        }
        if best.end == EndReason::Complete {
            break;
        }
    }
    Ok(best.expect("at least one run"))
}
