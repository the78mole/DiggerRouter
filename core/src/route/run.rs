//! Ein Lauf des Kerns und die Ausweichstrategien für Wiederholungsläufe.
//!
//! @relation(RK-059, RTE-030, scope=file)

use super::anchors::{components, without_planes};
use super::cost::{CostTerm, ForeignPlanes, LayerUsage, Params, PreferredDirection, Tune};
use super::job::Job;
use super::oct::area_octs_with_holes;
use super::options::{Control, Direction, NetReport, Options, RouteResult, Usage};
use super::router::Router;
use super::setup::{build_world, net_params, Layers};
use super::stages::{Phase, Run, Stage};
use super::world::{Kind, Obstacle};
use super::NO_NET;
use crate::connectivity::{self, ModelError};
use crate::model::Board;
use crate::planes;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

/// Eine Ausweichstrategie (RK-059): Was ein Wiederholungslauf anders macht
/// als der Lauf mit den Einstellungen des Nutzers.
///
/// @relation(RK-059, scope=function)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fallback {
    /// Die Netze, die bisher offen geblieben sind, kommen zuerst an die
    /// Reihe: Sie finden die Platine so frei vor, wie es geht.
    FailedFirst,
    /// Zusätzlich gelten die Vorzugsrichtungen der Lagen nicht, und ein Via
    /// kostet die Hälfte: Die Wege werden kürzer und versperren weniger.
    Relaxed,
}

/// Die Ausweichstrategien in der Reihenfolge, in der der Kern sie versucht.
pub(super) const FALLBACKS: [Fallback; 2] = [Fallback::FailedFirst, Fallback::Relaxed];

impl Fallback {
    /// Stellt den Lauf ein. `false`, wenn die Strategie an ihm nichts
    /// ändern würde.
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

/// Ein Lauf mit genau der Eingriffstiefe der Einstellungen.
///
/// @relation(RK-033, RK-055, RTE-034, RK-042, RK-057, scope=function)
pub(super) fn route_once<'a>(
    board: &'a Board,
    names: &[String],
    options: &'a Options,
    plan: Plan,
    control: Control<'a>,
    stages: &[Box<dyn Stage>],
) -> Result<RouteResult, ModelError> {
    connectivity::check_layers(board)?;
    let layers = Layers {
        index: board
            .layers
            .iter()
            .enumerate()
            .map(|(i, l)| (l.name.as_str(), i))
            .collect(),
    };
    // Das Zeitlimit gilt für den ganzen Lauf, auch für die Vorbereitung.
    let deadline = options
        .time_limit_ms
        .map(|ms| Instant::now() + Duration::from_millis(ms));
    let nets = net_params(board);
    let mut world = build_world(board, &nets, &layers)?;
    world.via_in_pad = options.vias.in_pad;
    let mut usage = vec![Usage::Normal; board.layers.len()];
    let mut direction = vec![Direction::None; board.layers.len()];
    for layer in &options.layers {
        let i = layers.get(&layer.name, "options.layers")?;
        usage[i] = layer.usage;
        direction[i] = layer.direction;
    }
    let count = board.layers.len();
    // Typen, die die Platine nicht erlaubt, zählen nicht zur unteren
    // Schranke der Suche: Sie kosten so viel wie das durchgehende Via.
    let dearer = options.vias.cost.saturating_add(options.vias.cost / 2);
    let kind_cost = |allowed: bool, cost: Option<u64>| {
        if allowed {
            cost.unwrap_or(dearer)
        } else {
            options.vias.cost
        }
    };
    let via_costs = [
        options.vias.cost,
        kind_cost(board.rules.allow_blind_buried_vias, options.vias.blind_cost),
        kind_cost(board.rules.allow_microvias, options.vias.micro_cost),
    ];
    let class_of = |name: &str| {
        board
            .nets
            .iter()
            .find(|net| net.name == name)
            .and_then(|net| net.class.as_deref())
            .unwrap_or("Default")
    };
    let listed = |classes: &[String], name: &str| in_classes(board, classes, name);
    let mut copper = connectivity::collect(board)?;
    let planes = planes::planes(board, &copper);
    let plane_rules: Vec<(u32, i64)> = planes
        .iter()
        .map(|plane| {
            let zone = &board.zones[plane.zone];
            let id = nets.ids.get(&zone.net).copied();
            let class = id.map_or(0, |id| nets.params[id as usize].clearance);
            let clearance = zone.clearance.unwrap_or(0).max(class);
            (
                id.unwrap_or(NO_NET),
                clearance.max(board.rules.min_clearance),
            )
        })
        .collect();
    // Die Anteile der Kosten (ARCH-012): Lagen, Vorzugsrichtung und fremde
    // Kupferflächen mit Aufschlag (RK-033).
    let foreign = ForeignPlanes {
        board,
        planes: &planes,
        rules: &plane_rules,
        zones: &options.zones,
    };
    let layer_usage = |relaxed| LayerUsage {
        usage: &usage,
        relaxed,
    };
    let preferred = PreferredDirection {
        direction: &direction,
    };
    let tune = {
        let terms: [&dyn CostTerm; 3] = [&layer_usage(false), &preferred, &foreign];
        for term in terms {
            world.costly.extend(term.areas());
        }
        Tune::from_terms(count, via_costs, &terms)
    };
    let relaxed = usage.contains(&Usage::Avoid).then(|| {
        let terms: [&dyn CostTerm; 3] = [&layer_usage(true), &preferred, &foreign];
        Tune::from_terms(count, via_costs, &terms)
    });
    // Fremde Flächen, die der Nutzer zum Hindernis erklärt hat (RK-033).
    let mut octs = Vec::new();
    for (plane, &(net, _)) in planes.iter().zip(&plane_rules) {
        if foreign.cost(plane).extra().is_none() {
            octs.clear();
            // Was die Füllung ausspart, bleibt frei.
            let polygon = &plane.polygon;
            area_octs_with_holes(&polygon.outline(), polygon.hole_edges(), &mut octs);
            for &oct in &octs {
                world.add(Obstacle {
                    oct,
                    layers: 1 << plane.layer,
                    net,
                    own: 0,
                    kind: Kind::Plane,
                });
            }
        }
    }
    // Name und Vorgaben je Netz, auch für Netze, die nur weichen müssen.
    let mut net_names = vec![String::new(); nets.params.len()];
    for (name, &id) in &nets.ids {
        net_names[id as usize] = name.clone();
    }
    let params_of = |name: &str, id: u32| Params {
        angles: options
            .net_angles
            .get(name)
            .or_else(|| options.class_angles.get(class_of(name)))
            .copied()
            .unwrap_or(options.angles),
        tighten: !listed(&options.loose_classes, name),
        plane_loops: listed(&options.loop_classes, name),
        ..nets.params[id as usize]
    };
    let net_params: Vec<Params> = net_names
        .iter()
        .enumerate()
        .map(|(id, name)| params_of(name, id as u32))
        .collect();
    world.priority = net_names
        .iter()
        .enumerate()
        .filter(|(_, name)| !name.is_empty() && listed(&options.priority_classes, name))
        .map(|(id, _)| id as u32)
        .collect();
    world.held = net_names
        .iter()
        .enumerate()
        .filter(|(_, name)| {
            board
                .nets
                .iter()
                .any(|net| &net.name == *name && net.spec.fixed)
        })
        .map(|(id, _)| id as u32)
        .collect();
    // Was beim Schieben liegen bleibt (RK-055): geschützte und
    // ausgeschlossene Netzklassen, Paare und Netze ohne gültiges Via.
    for unit in &mut world.units {
        let Some(name) = net_names.get(unit.net as usize) else {
            continue;
        };
        let params = &net_params[unit.net as usize];
        let pair = board.nets.iter().any(|net| {
            (&net.name == name && net.spec.pair.is_some()) || net.spec.pair.as_ref() == Some(name)
        });
        let held = board
            .nets
            .iter()
            .any(|net| &net.name == name && net.spec.fixed);
        unit.fixed |= pair
            || held
            || listed(&options.fixed_classes, name)
            || listed(&options.exclude_classes, name)
            || params.via_drill >= params.via_diameter;
    }
    let plane_count = planes.len();
    let router = Router {
        board,
        world,
        result: RouteResult::default(),
        cancel: control.cancel,
        deadline,
        planes,
        plane_rules,
        tune,
        relaxed,
        vias: options.vias.allowed,
        ceiling: None,
        level: options.level,
        shove_depth: options.shove_depth,
        shove_locked: options.shove_locked,
        depth: 0,
        txn: None,
        taken: Vec::new(),
        moved: BTreeSet::new(),
        touched: BTreeSet::new(),
        cut_seen: vec![BTreeSet::new(); plane_count],
        cut_nets: BTreeSet::new(),
        dissolved: BTreeSet::new(),
        ripped: BTreeMap::new(),
        may_dissolve: false,
        priority_rip_cost: options.priority_rip_cost,
        names: net_names,
        net_params,
    };
    // Je Name der Eingabe ein Netz zum Routen oder gleich seine Meldung.
    let mut jobs: Vec<Job> = Vec::new();
    let mut slots: Vec<Result<usize, NetReport>> = Vec::new();
    for name in names {
        let slot = match (copper.remove(name), nets.ids.get(name)) {
            (Some(items), Some(&id)) if !board.layers.is_empty() => {
                let params = router.net_params[id as usize];
                if params.via_drill >= params.via_diameter {
                    return Err(ModelError::InvalidVia {
                        net: name.clone(),
                        diameter: params.via_diameter,
                        drill: params.via_drill,
                    });
                }
                let net = connectivity::group(without_planes(items, &params));
                jobs.push(Job {
                    name: name.clone(),
                    params,
                    parts: components(board, &net, &layers, &router.world, params)?,
                    copper: net.items,
                    base: Vec::new(),
                    laid: Vec::new(),
                    shoved: false,
                    tracks: 0,
                    vias: 0,
                    priority: listed(&options.priority_classes, name),
                    excluded: listed(&options.exclude_classes, name),
                });
                Ok(jobs.len() - 1)
            }
            _ => Err(NetReport {
                name: name.clone(),
                // Ein Netz ohne Kupfer hat nichts zu verbinden. Ein Name, den
                // die Platine nicht kennt, ist dagegen nicht geroutet.
                found: nets.ids.contains_key(name),
                complete: nets.ids.contains_key(name),
                search_limit: false,
                tracks: 0,
                vias: 0,
                open: Vec::new(),
                excluded: false,
            }),
        };
        slots.push(slot);
    }

    let mut run = Run {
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
    // Nach Abschnitten geordnet, innerhalb eines Abschnitts in der
    // Reihenfolge der Liste.
    let mut order: Vec<&dyn Stage> = stages.iter().map(|stage| stage.as_ref()).collect();
    order.sort_by_key(|stage| stage.phase());
    let mut prepared = false;
    for stage in order {
        if !prepared && stage.phase() > Phase::Prepare {
            run.snapshot();
            prepared = true;
        }
        stage.run(&mut run)?;
    }
    Ok(run.router.result)
}
