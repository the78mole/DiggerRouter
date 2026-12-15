//! The stages that a run consists of and their shared state (`Run`).
//!
//! @relation(ARCH-012, scope=file)

use super::job::{pad_ref, Job};
use super::options::{CutZone, End, NetReport, Options, Progress, RouteResult};
use super::router::Router;
use super::sweep::split_at_short_branches;
use super::world::Origin;
use super::EXIT_BASE;
use crate::connectivity::{self, build_polygons, ModelError};
use crate::model::Board;
use std::collections::BTreeSet;

/// What `route_nets_with` specifies for a run.
#[derive(Default)]
pub(super) struct Plan {
    /// Number of the run, from 1.
    pub(super) attempt: u32,
    /// Nets that get their turn before all others (RK-059).
    pub(super) first: BTreeSet<String>,
}

/// The net belongs to one of the named net classes. Without a class it counts
/// as `Default`.
pub(super) fn in_classes(board: &Board, classes: &[String], name: &str) -> bool {
    let class = board
        .nets
        .iter()
        .find(|net| net.name == name)
        .and_then(|net| net.class.as_deref())
        .unwrap_or("Default");
    classes.iter().any(|c| c == class)
}

/// The state of a run that the stages share with each other (ARCH-012).
///
/// @relation(ARCH-012, scope=function)
pub(super) struct Run<'a> {
    pub(super) board: &'a Board,
    pub(super) options: &'a Options,
    pub(super) plan: Plan,
    pub(super) router: Router<'a>,
    /// The nets of the run: first the chosen ones, then those that the core
    /// had to reroute on its own.
    pub(super) jobs: Vec<Job>,
    /// Per name of the input its net in `jobs` or its message right away.
    pub(super) slots: Vec<Result<usize, NetReport>>,
    /// Number of chosen nets in `jobs`.
    pub(super) asked: usize,
    /// Number of nets for the message about the state.
    pub(super) total: usize,
    /// Why the path search ended, as long as not everything is connected.
    pub(super) end: Option<End>,
    pub(super) progress: &'a mut dyn FnMut(&Progress),
}

impl Run<'_> {
    /// Records after the preparation what the path search begins with: the
    /// state of every net and the number of nets. Only after all stages of
    /// the preparation, so that a new stage can still change something there.
    pub(super) fn snapshot(&mut self) {
        for job in &mut self.jobs {
            job.base = job.parts.clone();
        }
        self.total = self.jobs.iter().filter(|job| !job.excluded).count();
        self.asked = self.jobs.len();
    }
}

/// Section of the sequence that a stage belongs to (ARCH-012). The stages run
/// in this order.
///
/// @relation(ARCH-012, scope=function)
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Phase {
    /// Before the path search: what every net brings along and needs.
    Prepare,
    /// Make connections.
    Search,
    /// Improve and tidy up the result. Meanders for length matching belong
    /// here later.
    Post,
    /// Check and report the result. The check of the protection circuit
    /// belongs here later.
    Check,
}

/// A stage of the sequence (ARCH-012). Every stage works only on the shared
/// state of the run: a new stage goes into the list of `default_stages`
/// without the others changing.
///
/// @relation(ARCH-012, ARCH-009, scope=function)
pub(super) trait Stage {
    fn phase(&self) -> Phase;
    fn run(&self, run: &mut Run) -> Result<(), ModelError>;
}

/// The stages of the core in the order in which they run.
///
/// @relation(ARCH-012, scope=function)
pub(super) fn default_stages() -> Vec<Box<dyn Stage>> {
    vec![
        Box::new(Stubs),
        Box::new(Passes),
        Box::new(Optimize),
        Box::new(Tidy),
        Box::new(Report),
        Box::new(ZoneCheck),
    ]
}

/// Preparation: stubs in front of the pads that need them (RK-011, RK-012).
struct Stubs;

impl Stage for Stubs {
    fn phase(&self) -> Phase {
        Phase::Prepare
    }

    fn run(&self, run: &mut Run) -> Result<(), ModelError> {
        let board = run.board;
        let Run { router, jobs, .. } = run;
        router.stubs(jobs, board.rules.min_track_width);
        Ok(())
    }
}

/// Path search in passes (RK-050), with shoving and ripping up.
struct Passes;

impl Stage for Passes {
    fn phase(&self) -> Phase {
        Phase::Search
    }

    fn run(&self, run: &mut Run) -> Result<(), ModelError> {
        let (board, options) = (run.board, run.options);
        let Run {
            plan,
            router,
            jobs,
            total,
            end,
            progress,
            ..
        } = run;
        let mut stagnant = 0;
        while end.is_none() {
            // Ripped-up nets that were not chosen are rerouted by the core
            // itself (RTE-034). Likewise nets from whose zone the run has cut
            // off pads: the core tore the gap, so it closes it (RK-034).
            let mut reopened: BTreeSet<u32> = router.dissolved.iter().copied().collect();
            reopened.extend(
                router
                    .planes
                    .iter()
                    .zip(&router.plane_rules)
                    .filter(|(plane, _)| !plane.cut.is_empty())
                    .map(|(_, rule)| rule.0),
            );
            for net in reopened {
                let name = &router.names[net as usize];
                // Excluded nets stay as they are: the core only reports their
                // pads that were cut off.
                if !router.dissolved.contains(&net)
                    && in_classes(board, &options.exclude_classes, name)
                {
                    continue;
                }
                if jobs.iter().any(|job| &job.name == name) {
                    continue;
                }
                let rest = router.remaining(Some(net), false);
                // If the state could not be read, the net would count as
                // finished although it lacks copper: the run ends with the
                // error.
                let copper = connectivity::collect(&rest)?
                    .remove(name)
                    .unwrap_or_default();
                jobs.push(Job {
                    name: name.clone(),
                    params: router.net_params[net as usize],
                    parts: router.try_parts_of(net)?,
                    copper,
                    base: Vec::new(),
                    laid: Vec::new(),
                    shoved: true,
                    tracks: 0,
                    vias: 0,
                    priority: in_classes(board, &options.priority_classes, name),
                    excluded: false,
                });
                *total += 1;
            }
            // In the last pass the core no longer rips up anything: what it
            // ripped up it could no longer reroute.
            router.may_dissolve = router.result.passes + 1 < options.max_passes;
            router.refresh(jobs);
            for part in jobs.iter_mut().flat_map(|job| job.parts.iter_mut()) {
                part.skip = false;
            }
            // Nets with priority first (RK-042), then those that failed so far
            // (RK-059), then those with few alternatives (RK-051).
            let mut order: Vec<((bool, bool, u64), usize)> = jobs
                .iter()
                .enumerate()
                .filter(|(_, job)| job.open())
                .map(|(i, job)| {
                    let later = !plan.first.contains(&job.name);
                    // The length counts, weighted with the free exits.
                    let weight = EXIT_BASE + u64::from(router.exits(job));
                    let key = (!job.priority, later, job.gap(board) * weight);
                    (key, i)
                })
                .collect();
            if order.is_empty() {
                *end = Some(End::Passes);
                break;
            }
            if router.result.passes >= options.max_passes {
                *end = Some(End::Passes);
                break;
            }
            if router.result.passes > 0 && stagnant >= options.stagnation_passes.max(1) {
                *end = Some(End::Stagnation);
                break;
            }
            order.sort_by(|a, b| (a.0, &jobs[a.1].name).cmp(&(b.0, &jobs[b.1].name)));
            router.result.passes += 1;
            let mut improved = false;
            for (index, &(_, i)) in order.iter().enumerate() {
                if let Some(reason) = router.stop() {
                    *end = Some(reason);
                    break;
                }
                progress(&Progress {
                    attempt: plan.attempt,
                    pass: router.result.passes,
                    net: &jobs[i].name,
                    index: index + 1,
                    count: order.len(),
                    complete: completed(jobs),
                    total: *total,
                    optimizing: false,
                });
                router.refresh(jobs);
                let job = &mut jobs[i];
                let before = job.parts.len();
                router.route_job(job);
                improved |= job.parts.len() < before;
                if let Some(reason) = router.stop() {
                    if !job.complete() {
                        router.result.active = Some(job.name.clone());
                    }
                    *end = Some(reason);
                    break;
                }
            }
            stagnant = if improved { 0 } else { stagnant + 1 };
        }
        Ok(())
    }
}

/// Post-processing: the post-optimisation (RK-057).
struct Optimize;

impl Stage for Optimize {
    fn phase(&self) -> Phase {
        Phase::Post
    }

    fn run(&self, run: &mut Run) -> Result<(), ModelError> {
        let options = run.options;
        let Run {
            plan,
            router,
            jobs,
            total,
            progress,
            ..
        } = run;
        router.refresh(jobs);
        // Post-optimisation (RK-057): as long as it improves something.
        for _ in 0..options.optimize_passes {
            let mut improved = false;
            // In the order of the names so that the order of the input changes
            // nothing.
            let mut order: Vec<usize> = (0..jobs.len()).filter(|&i| jobs[i].improvable()).collect();
            order.sort_by(|&a, &b| jobs[a].name.cmp(&jobs[b].name));
            let count = order.len();
            for (index, i) in order.into_iter().enumerate() {
                if router.stop().is_some() {
                    break;
                }
                let index = index + 1;
                progress(&Progress {
                    attempt: plan.attempt,
                    pass: router.result.passes,
                    net: &jobs[i].name,
                    index,
                    count,
                    complete: completed(jobs),
                    total: *total,
                    optimizing: true,
                });
                improved |= router.improve(&mut jobs[i]);
            }
            if !improved || router.stop().is_some() {
                break;
            }
        }
        Ok(())
    }
}

/// Post-processing: tidying up. Complete moved nets, remove leftovers and
/// unused stubs.
struct Tidy;

impl Stage for Tidy {
    fn phase(&self) -> Phase {
        Phase::Post
    }

    fn run(&self, run: &mut Run) -> Result<(), ModelError> {
        let Run { router, jobs, .. } = run;
        let guests = router.finish_shoving(jobs);
        router.drop_dead();
        router.sweep_guests(guests);
        for job in jobs.iter_mut() {
            job.tracks = router
                .result
                .tracks
                .iter()
                .filter(|t| t.net == job.name)
                .count();
            job.vias = router
                .result
                .vias
                .iter()
                .filter(|v| v.net == job.name)
                .count();
        }
        router.sweep(jobs);
        for (net, count) in split_at_short_branches(&mut router.result) {
            if let Some(job) = jobs.iter_mut().find(|job| job.name == net) {
                job.tracks += count;
            }
        }
        Ok(())
    }
}

/// Check: the state of every net and the end of the run.
struct Report;

impl Stage for Report {
    fn phase(&self) -> Phase {
        Phase::Check
    }

    fn run(&self, run: &mut Run) -> Result<(), ModelError> {
        let Run {
            router,
            jobs,
            slots,
            asked,
            end,
            ..
        } = run;
        router.result.nets = std::mem::take(slots)
            .into_iter()
            .map(|slot| match slot {
                Ok(i) => router.report(&jobs[i]),
                Err(report) => report,
            })
            .collect();
        // The core also reports what it had to reroute on its own.
        for job in &jobs[*asked..] {
            let report = router.report(job);
            router.result.nets.push(report);
        }
        // Named is whose copper of the board gave way. What the run itself
        // laid and ripped up again is only an intermediate state.
        router.result.dissolved = router
            .dissolved
            .iter()
            .filter(|&&net| {
                router.world.units.iter().any(|unit| {
                    unit.net == net
                        && unit.gone.is_some()
                        && !matches!(unit.origin, Origin::New { .. })
                })
            })
            .map(|&net| router.names[net as usize].clone())
            .collect();
        router.result.dissolved.sort();
        // If everything is connected, that counts, even if a cancellation or
        // the time limit came at the same moment. A name that the board does
        // not know is not connected.
        router.result.end = if router
            .result
            .nets
            .iter()
            .all(|net| net.complete || net.excluded)
        {
            router.result.active = None;
            End::Complete
        } else {
            end.unwrap_or(End::Passes)
        };
        Ok(())
    }
}

/// Check: copper zones that the new copper crosses or splits (RK-032,
/// RK-034).
struct ZoneCheck;

impl Stage for ZoneCheck {
    fn phase(&self) -> Phase {
        Phase::Check
    }

    fn run(&self, run: &mut Run) -> Result<(), ModelError> {
        let board = run.board;
        let router = &mut run.router;
        router.result.crossed_zones = crossed_zones(board, &router.result);
        router.result.cut_zones = router
            .planes
            .iter()
            .zip(&router.plane_rules)
            .filter(|(plane, _)| !plane.cut.is_empty())
            .filter_map(|(plane, rule)| {
                // Pads cut off that a track connects with the main part of
                // the island by now are no longer a hint.
                let joined = router.joined_to(rule.0, plane);
                let pads: Vec<_> = plane
                    .cut
                    .iter()
                    .filter(|pad| !joined.contains(pad))
                    .map(|&pad| pad_ref(board, pad))
                    .collect();
                let zone = &board.zones[plane.zone];
                (!pads.is_empty()).then(|| CutZone {
                    net: zone.net.clone(),
                    zone: if zone.name.is_empty() {
                        zone.id.clone()
                    } else {
                        zone.name.clone()
                    },
                    layer: board.layers[plane.layer].name.clone(),
                    pads,
                })
            })
            .collect();
        Ok(())
    }
}

/// Number of completely connected nets that the run routes.
fn completed(jobs: &[Job]) -> usize {
    jobs.iter()
        .filter(|job| !job.excluded && job.complete())
        .count()
}

fn crossed_zones(board: &Board, result: &RouteResult) -> Vec<String> {
    let mut crossed = std::collections::BTreeSet::new();
    for zone in &board.zones {
        if zone.net.is_empty() || crossed.contains(&zone.net) {
            continue;
        }
        let hit = zone.fills.iter().any(|fill| {
            let islands = build_polygons(&fill.polygons);
            let tracks = result
                .tracks
                .iter()
                .filter(|t| t.net != zone.net && t.layer == fill.layer)
                .any(|t| {
                    islands
                        .iter()
                        .any(|i| i.near_segment(t.start, t.end, t.width / 2))
                });
            // A through via hits every layer.
            tracks
                || result.vias.iter().filter(|v| v.net != zone.net).any(|v| {
                    islands
                        .iter()
                        .any(|i| i.intersects_circle(v.position, v.diameter / 2))
                })
        });
        if hit {
            crossed.insert(zone.net.clone());
        }
    }
    crossed.into_iter().collect()
}
