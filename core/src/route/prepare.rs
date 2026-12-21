//! Prepares a run from the board and the settings: costs of the search,
//! constraints per net, what may give way and the nets to route.
//!
//! @relation(RK-033, RK-055, RK-042, scope=file)

use super::anchors::{components, without_zones};
use super::cost::{CostTerm, ForeignZones, LayerUsage, PreferredDirection, SearchCosts};
use super::job::NetJob;
use super::net_rules::{NetRules, Nets};
use super::obstacle_map::{Obstacle, ObstacleKind, ObstacleMap};
use super::oct::area_octs_with_holes;
use super::options::{Direction, Options, Usage};
use super::result::NetReport;
use super::router::Router;
use super::setup::Layers;
use super::stages::in_classes;
use super::NO_NET;
use crate::zone_islands::ZoneIsland;
use digger_board::connectivity::{self, CopperItem};
use digger_board::error::ModelError;
use digger_board::model::Board;
use std::collections::BTreeMap;

/// How the settings want every copper layer used, by index of the layer.
pub(super) struct LayerSettings {
    pub(super) usage: Vec<Usage>,
    pub(super) direction: Vec<Direction>,
}

impl LayerSettings {
    pub(super) fn read(
        board: &Board,
        layers: &Layers,
        options: &Options,
    ) -> Result<LayerSettings, ModelError> {
        let mut usage = vec![Usage::Normal; board.layers.len()];
        let mut direction = vec![Direction::None; board.layers.len()];
        for layer in &options.layers {
            let i = layers.get(&layer.name, "options.layers")?;
            usage[i] = layer.usage;
            direction[i] = layer.direction;
        }
        Ok(LayerSettings { usage, direction })
    }
}

/// The cost per via type: through, blind or buried, micro.
fn via_costs(board: &Board, options: &Options) -> [u64; 3] {
    // Types that the board does not allow do not count towards the lower
    // bound of the search: they cost as much as the through via.
    let dearer = options.vias.cost.saturating_add(options.vias.cost / 2);
    let kind_cost = |allowed: bool, cost: Option<u64>| {
        if allowed {
            cost.unwrap_or(dearer)
        } else {
            options.vias.cost
        }
    };
    [
        options.vias.cost,
        kind_cost(board.rules.allow_blind_buried_vias, options.vias.blind_cost),
        kind_cost(board.rules.allow_microvias, options.vias.micro_cost),
    ]
}

/// Net and clearance per island.
pub(super) fn island_rules(board: &Board, nets: &Nets, islands: &[ZoneIsland]) -> Vec<(u32, i64)> {
    islands
        .iter()
        .map(|island| {
            let zone = &board.zones[island.zone];
            let id = nets.ids.get(&zone.net).copied();
            let class = id.map_or(0, |id| nets.rules[id as usize].clearance);
            let clearance = zone.clearance.unwrap_or(0).max(class);
            (
                id.unwrap_or(NO_NET),
                clearance.max(board.rules.min_clearance),
            )
        })
        .collect()
}

/// The costs of the search from their terms (ARCH-012): layers, preferred
/// direction and foreign copper zones with a surcharge (RK-033). The second
/// version also admits the layers to avoid (RTE-021). The zones with a
/// surcharge go into the map.
///
/// @relation(ARCH-012, RK-033, RTE-021, scope=function)
pub(super) fn search_costs(
    board: &Board,
    options: &Options,
    layers: &LayerSettings,
    foreign: &ForeignZones,
    map: &mut ObstacleMap,
) -> (SearchCosts, Option<SearchCosts>) {
    let count = board.layers.len();
    let via_costs = via_costs(board, options);
    let layer_usage = |relaxed| LayerUsage {
        usage: &layers.usage,
        relaxed,
    };
    let preferred = PreferredDirection {
        direction: &layers.direction,
    };
    let costs = {
        let terms: [&dyn CostTerm; 3] = [&layer_usage(false), &preferred, foreign];
        for term in terms {
            map.costly.extend(term.areas());
        }
        SearchCosts::from_terms(count, via_costs, &terms)
    };
    let relaxed = layers.usage.contains(&Usage::Avoid).then(|| {
        let terms: [&dyn CostTerm; 3] = [&layer_usage(true), &preferred, foreign];
        SearchCosts::from_terms(count, via_costs, &terms)
    });
    (costs, relaxed)
}

/// Enters the foreign zones that the user has declared an obstacle (RK-033).
///
/// @relation(RK-033, scope=function)
pub(super) fn add_zone_obstacles(map: &mut ObstacleMap, foreign: &ForeignZones) {
    let mut octs = Vec::new();
    for (island, &(net, _)) in foreign.islands.iter().zip(foreign.rules) {
        if foreign.cost(island).extra().is_none() {
            octs.clear();
            // What the fill leaves out stays free.
            let polygon = &island.polygon;
            area_octs_with_holes(&polygon.outline(), polygon.hole_edges(), &mut octs);
            for &oct in &octs {
                map.add(Obstacle {
                    oct,
                    layers: 1 << island.layer,
                    net,
                    own: 0,
                    kind: ObstacleKind::ZoneObstacle,
                });
            }
        }
    }
}

/// The name per net id, also for nets that only have to give way.
pub(super) fn net_names(nets: &Nets) -> Vec<String> {
    let mut names = vec![String::new(); nets.rules.len()];
    for (name, &id) in &nets.ids {
        names[id as usize] = name.clone();
    }
    names
}

/// The constraints per net id with what the settings add: angles, tightening
/// and loops through copper zones.
pub(super) fn rules_by_net(
    board: &Board,
    options: &Options,
    nets: &Nets,
    names: &[String],
) -> Vec<NetRules> {
    let class_of = |name: &str| {
        board
            .nets
            .iter()
            .find(|net| net.name == name)
            .and_then(|net| net.class.as_deref())
            .unwrap_or("Default")
    };
    let listed = |classes: &[String], name: &str| in_classes(board, classes, name);
    names
        .iter()
        .enumerate()
        .map(|(id, name)| NetRules {
            angles: options
                .net_angles
                .get(name)
                .or_else(|| options.class_angles.get(class_of(name)))
                .copied()
                .unwrap_or(options.angles),
            tighten: !listed(&options.loose_classes, name),
            zone_loops: listed(&options.loop_classes, name),
            ..nets.rules[id]
        })
        .collect()
}

/// Sets which copper may give way: nets with priority (RK-042), nets that
/// stay in place, and the pieces that shoving leaves alone (RK-055).
///
/// @relation(RK-042, RK-055, scope=function)
pub(super) fn set_give_way(
    map: &mut ObstacleMap,
    board: &Board,
    options: &Options,
    names: &[String],
    rules_by_net: &[NetRules],
) {
    let listed = |classes: &[String], name: &str| in_classes(board, classes, name);
    let held = |name: &String| {
        board
            .nets
            .iter()
            .any(|net| &net.name == name && net.spec.fixed)
    };
    map.give_way.priority = names
        .iter()
        .enumerate()
        .filter(|(_, name)| !name.is_empty() && listed(&options.priority_classes, name))
        .map(|(id, _)| id as u32)
        .collect();
    map.give_way.held = names
        .iter()
        .enumerate()
        .filter(|(_, name)| held(name))
        .map(|(id, _)| id as u32)
        .collect();
    // What stays in place when shoving (RK-055): protected and excluded net
    // classes, pairs and nets without a valid via.
    for unit in &mut map.units {
        let Some(name) = names.get(unit.net as usize) else {
            continue;
        };
        let rules = &rules_by_net[unit.net as usize];
        let pair = board.nets.iter().any(|net| {
            (&net.name == name && net.spec.pair.is_some()) || net.spec.pair.as_ref() == Some(name)
        });
        unit.fixed |= pair
            || held(name)
            || listed(&options.fixed_classes, name)
            || listed(&options.exclude_classes, name)
            || rules.via_drill >= rules.via_diameter;
    }
}

/// Per name of the input a net to route or its message right away.
pub(super) type Slots = Vec<Result<usize, NetReport>>;

/// The nets to route with their groups. `copper` loses the copper of these
/// nets.
pub(super) fn jobs(
    router: &Router,
    options: &Options,
    names: &[String],
    nets: &Nets,
    layers: &Layers,
    copper: &mut BTreeMap<String, Vec<CopperItem>>,
) -> Result<(Vec<NetJob>, Slots), ModelError> {
    let board = router.board;
    let listed = |classes: &[String], name: &str| in_classes(board, classes, name);
    let mut jobs: Vec<NetJob> = Vec::new();
    let mut slots: Slots = Vec::new();
    for name in names {
        let slot = match (copper.remove(name), nets.ids.get(name)) {
            (Some(items), Some(&id)) if !board.layers.is_empty() => {
                let rules = router.rules_by_net[id as usize];
                if rules.via_drill >= rules.via_diameter {
                    return Err(ModelError::InvalidVia {
                        net: name.clone(),
                        diameter: rules.via_diameter,
                        drill: rules.via_drill,
                    });
                }
                let net = connectivity::group(without_zones(items, &rules));
                jobs.push(NetJob {
                    name: name.clone(),
                    rules,
                    parts: components(board, &net, layers, &router.map, rules)?,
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
                // A net without copper has nothing to connect. A name that
                // the board does not know, by contrast, is not routed.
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
    Ok((jobs, slots))
}
