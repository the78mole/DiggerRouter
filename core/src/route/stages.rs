//! Die Stufen, aus denen ein Lauf besteht, und ihr gemeinsamer Stand (`Run`).
//!
//! @relation(ARCH-012, scope=file)

use super::job::{pad_ref, Job};
use super::options::{CutZone, End, NetReport, Options, Progress, RouteResult};
use super::router::Router;
use super::sweep::split_at_short_branches;
use super::world::Origin;
use super::EXIT_BASE;
use crate::connectivity::{self, ModelError};
use crate::geom::Polygon;
use crate::model::Board;
use std::collections::BTreeSet;

/// Was ein Lauf von `route_nets_with` vorgibt.
#[derive(Default)]
pub(super) struct Plan {
    /// Nummer des Laufs, ab 1.
    pub(super) attempt: u32,
    /// Netze, die vor allen anderen an die Reihe kommen (RK-059).
    pub(super) first: BTreeSet<String>,
}

/// Das Netz gehört zu einer der genannten Netzklassen. Ohne Klasse zählt
/// es zu `Default`.
pub(super) fn in_classes(board: &Board, classes: &[String], name: &str) -> bool {
    let class = board
        .nets
        .iter()
        .find(|net| net.name == name)
        .and_then(|net| net.class.as_deref())
        .unwrap_or("Default");
    classes.iter().any(|c| c == class)
}

/// Der Stand eines Laufs, den die Stufen miteinander teilen (ARCH-012).
///
/// @relation(ARCH-012, scope=function)
pub(super) struct Run<'a> {
    pub(super) board: &'a Board,
    pub(super) options: &'a Options,
    pub(super) plan: Plan,
    pub(super) router: Router<'a>,
    /// Die Netze des Laufs: erst die gewählten, dann die, die der Kern von
    /// sich aus neu routen musste.
    pub(super) jobs: Vec<Job>,
    /// Je Name der Eingabe sein Netz in `jobs` oder gleich seine Meldung.
    pub(super) slots: Vec<Result<usize, NetReport>>,
    /// Zahl der gewählten Netze in `jobs`.
    pub(super) asked: usize,
    /// Zahl der Netze für die Meldung zum Stand.
    pub(super) total: usize,
    /// Warum die Wegsuche geendet hat, solange nicht alles verbunden ist.
    pub(super) end: Option<End>,
    pub(super) progress: &'a mut dyn FnMut(&Progress),
}

impl Run<'_> {
    /// Hält nach der Vorbereitung fest, womit die Wegsuche beginnt: den
    /// Stand jedes Netzes und die Zahl der Netze. Erst nach allen Stufen
    /// der Vorbereitung, damit auch eine neue Stufe dort noch etwas ändern
    /// kann.
    pub(super) fn snapshot(&mut self) {
        for job in &mut self.jobs {
            job.base = job.parts.clone();
        }
        self.total = self.jobs.iter().filter(|job| !job.excluded).count();
        self.asked = self.jobs.len();
    }
}

/// Abschnitt des Ablaufs, zu dem eine Stufe gehört (ARCH-012). Die Stufen
/// laufen in dieser Reihenfolge.
///
/// @relation(ARCH-012, scope=function)
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Phase {
    /// Vor der Wegsuche: Was jedes Netz mitbringt und braucht.
    Prepare,
    /// Verbindungen herstellen.
    Search,
    /// Das Ergebnis verbessern und aufräumen. Hierher gehören später
    /// Mäander für den Längenabgleich.
    Post,
    /// Das Ergebnis prüfen und melden. Hierher gehört später die Prüfung
    /// der Schutzbeschaltung.
    Check,
}

/// Eine Stufe des Ablaufs (ARCH-012). Jede Stufe arbeitet nur auf dem
/// gemeinsamen Stand des Laufs: Eine neue Stufe kommt in die Liste von
/// `default_stages`, ohne dass sich die anderen ändern.
///
/// @relation(ARCH-012, ARCH-009, scope=function)
pub(super) trait Stage {
    fn phase(&self) -> Phase;
    fn run(&self, run: &mut Run) -> Result<(), ModelError>;
}

/// Die Stufen des Kerns in der Reihenfolge, in der sie laufen.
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

/// Vorbereitung: Stummel vor den Pads, die sie brauchen (RK-011, RK-012).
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

/// Wegsuche in Durchgängen (RK-050), mit Schieben und Auflösen.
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
            // Aufgelöste Netze, die nicht gewählt waren, routet der Kern
            // selbst neu (RTE-034).
            // Ebenso Netze, von deren Fläche der Lauf Pads abgetrennt hat:
            // Die Lücke hat der Kern gerissen, also schließt er sie (RK-034).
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
                // Ausgeschlossene Netze bleiben, wie sie sind: Ihre
                // abgetrennten Pads meldet der Kern nur.
                if !router.dissolved.contains(&net)
                    && in_classes(board, &options.exclude_classes, name)
                {
                    continue;
                }
                if jobs.iter().any(|job| &job.name == name) {
                    continue;
                }
                let rest = router.remaining(Some(net), false);
                // Ließe sich der Stand nicht lesen, gälte das Netz als fertig,
                // obwohl ihm Kupfer fehlt: Der Lauf endet mit dem Fehler.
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
            // Im letzten Durchgang löst der Kern nichts mehr auf: Was er
            // auflöste, könnte er nicht mehr neu routen.
            router.may_dissolve = router.result.passes + 1 < options.max_passes;
            router.refresh(jobs);
            for part in jobs.iter_mut().flat_map(|job| job.parts.iter_mut()) {
                part.skip = false;
            }
            // Netze mit Vorrang zuerst (RK-042), dann die bisher gescheiterten
            // (RK-059), dann die mit wenigen Ausweichmöglichkeiten (RK-051).
            let mut order: Vec<((bool, bool, u64), usize)> = jobs
                .iter()
                .enumerate()
                .filter(|(_, job)| job.open())
                .map(|(i, job)| {
                    let later = !plan.first.contains(&job.name);
                    // Die Länge zählt, gewichtet mit den freien Austritten.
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
                    complete: jobs
                        .iter()
                        .filter(|job| !job.excluded && job.complete())
                        .count(),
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

/// Nachbearbeitung: die Nachoptimierung (RK-057).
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
        // Nachoptimierung (RK-057): solange sie etwas verbessert.
        for _ in 0..options.optimize_passes {
            let mut improved = false;
            // In der Reihenfolge der Namen, damit die der Eingabe nichts ändert.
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
                    complete: jobs
                        .iter()
                        .filter(|job| !job.excluded && job.complete())
                        .count(),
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

/// Nachbearbeitung: Aufräumen. Verschobene Netze abschließen, Reste und
/// unbenutzte Stummel entfernen.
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

/// Prüfung: der Stand jedes Netzes und das Ende des Laufs.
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
        // Auch was der Kern von sich aus neu routen musste, meldet er.
        for job in &jobs[*asked..] {
            let report = router.report(job);
            router.result.nets.push(report);
        }
        // Genannt wird, wessen Kupfer der Platine gewichen ist. Was der Lauf
        // selbst gelegt und wieder aufgelöst hat, ist nur ein Zwischenstand.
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
        // Ist alles verbunden, zählt das, auch wenn im selben Augenblick ein
        // Abbruch oder das Zeitlimit kam. Ein Name, den die Platine nicht
        // kennt, ist nicht verbunden.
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

/// Prüfung: Kupferflächen, die das neue Kupfer kreuzt oder zerteilt
/// (RK-032, RK-034).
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
                // Abgetrennte Pads, die inzwischen eine Leiterbahn mit dem
                // Hauptteil der Insel verbindet, sind kein Hinweis mehr.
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

fn crossed_zones(board: &Board, result: &RouteResult) -> Vec<String> {
    let mut crossed = std::collections::BTreeSet::new();
    for zone in &board.zones {
        if zone.net.is_empty() || crossed.contains(&zone.net) {
            continue;
        }
        let hit = zone.fills.iter().any(|fill| {
            let islands: Vec<Polygon> = fill
                .polygons
                .iter()
                .filter_map(|p| {
                    let mut rings = vec![p.outline.clone()];
                    rings.extend(p.holes.iter().cloned());
                    Polygon::new(&rings)
                })
                .collect();
            let tracks = result
                .tracks
                .iter()
                .filter(|t| t.net != zone.net && t.layer == fill.layer)
                .any(|t| {
                    islands
                        .iter()
                        .any(|i| i.near_segment(t.start, t.end, t.width / 2))
                });
            // Ein durchgehendes Via trifft jede Lage.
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
