//! Searches the path for a connection, smooths it and lays it.
//!
//! @relation(RK-001, RK-003, scope=file)

use super::Router;
use crate::route::anchors::{
    anchor_bbox, nearest, track_anchors, trim, ConnectFailure, CopperGroup,
};
use crate::route::cost::SearchCosts;
use crate::route::net_rules::{NetRules, ViaSpec};
use crate::route::obstacle_map::{Obstacle, ObstacleKind, SurchargeZone, UnitOrigin};
use crate::route::oct::{capsules, octilinear, Oct};
use crate::route::options::Angles;
use crate::route::range_mask;
use crate::route::result::{NewTrack, NewVia, ViaKind};
use crate::route::search::{direction, Anchor, Outcome, Search, TargetZone, ANY};
use crate::route::{BEND_45, BEND_90, MAX_TRIES, NO_DIR, VIA_COST};
use digger_board::geom::{BBox, Pt};

/// Every how many-th piece of a new slanted track gives lines to the search.
const LINE_EVERY: usize = 7;

/// Maximum number of examined nodes per search in the window and on the
/// board.
const BUDGET_WINDOW: usize = 250_000;
const BUDGET_BOARD: usize = 1_000_000;

/// This far around an obstacle its lines form nodes of the search.
const LOCAL: i64 = 2_000_000;

/// A section of a path on one layer, from `begin` to `end`.
struct Stretch {
    layer: usize,
    begin: usize,
    end: usize,
    /// The first piece belongs to an anchor point with a fixed exit direction
    /// and stays as it is (RK-010).
    keep_first: bool,
    /// The same for the last piece.
    keep_last: bool,
}

/// Splits the path into its sections per layer. When smoothing, an anchor
/// point with a fixed exit direction keeps its first piece (RK-010).
///
/// @relation(RK-010, scope=function)
fn stretches(path: &[(Pt, usize)], sources: &[Anchor], goals: &[Anchor]) -> Vec<Stretch> {
    let fixed = |anchors: &[Anchor], (at, layer): (Pt, usize)| {
        let mut here = anchors
            .iter()
            .filter(|a| a.at == at && a.layers & 1 << layer != 0)
            .peekable();
        here.peek().is_some() && here.all(|a| a.dirs != ANY)
    };
    let last = path.len() - 1;
    let (keep_start, keep_end) = (fixed(sources, path[0]), fixed(goals, path[last]));
    let mut out = Vec::new();
    let mut begin = 0;
    while begin <= last {
        let layer = path[begin].1;
        let mut end = begin;
        while end < last && path[end + 1].1 == layer {
            end += 1;
        }
        out.push(Stretch {
            layer,
            begin,
            end,
            keep_first: keep_start && begin == 0,
            keep_last: keep_end && end == last && end > begin,
        });
        begin = end + 1;
    }
    out
}

/// One attempt of the search for a connection.
struct Attempt<'c> {
    costs: &'c SearchCosts,
    /// The search stays inside this window.
    window: BBox,
    allow_via: bool,
    /// Largest number of nodes.
    budget: usize,
    /// Up to this distance from its obstacle a line forms nodes.
    local: i64,
    /// All anchor points count, not only the nearest.
    everything: bool,
}

/// The windows the attempts search in.
struct Windows {
    /// Around the nearest anchor points, for the search without a via.
    near: BBox,
    /// The same, wider by what a via costs more than usual (RK-022).
    ///
    /// @relation(RK-022, scope=function)
    via: BBox,
    /// The whole board.
    board: BBox,
}

/// The group in which the path ends: at one of its anchor points or in one
/// of its zones.
fn reached_group(
    rules: &NetRules,
    parts: &[CopperGroup],
    source: usize,
    path: &[(Pt, usize)],
) -> usize {
    let (end, layer) = *path.last().expect("a path has an end");
    let other = |i: &usize| *i != source;
    (0..parts.len())
        .filter(other)
        .find(|&i| {
            parts[i]
                .anchors
                .iter()
                .any(|a| a.at == end && a.layers & 1 << layer != 0)
        })
        .or_else(|| {
            let r = rules.width(layer) / 2;
            (0..parts.len()).filter(other).find(|&i| {
                parts[i]
                    .areas
                    .iter()
                    .any(|a| a.layer == layer && a.holds(end, r))
            })
        })
        .expect("the target belongs to a group")
}

impl Router<'_> {
    /// When shoving, copper nearby gives way: the search through movable
    /// copper and that of the displaced nets stay in a window that is large
    /// enough for the arc around an obstacle. Otherwise every attempt would
    /// cost the whole board.
    fn searches_nearby(&self) -> bool {
        self.map.give_way.ghost.is_some() || self.shove.depth > 0
    }

    /// The windows for a connection whose nearest anchor points span `near`
    /// and all of whose targets span `span`.
    fn windows(&self, rules: &NetRules, near: BBox, span: BBox, nearby: bool) -> Windows {
        let extent = (near.max.x - near.min.x).max(near.max.y - near.min.y);
        let margin = if nearby {
            extent.max(6_000_000)
        } else {
            (extent / 3).max(3_000_000)
        };
        // If vias are more expensive than usual, a further detour without a
        // via pays off. The search with a via therefore looks correspondingly
        // further (RK-022). The cheapest type that this net may place counts.
        let cheapest = (0..3)
            .filter(|&kind| rules.via_types[kind].is_some())
            .map(|kind| self.search.costs.via_costs[kind])
            .min()
            .unwrap_or(self.search.costs.via_cost);
        let dear = cheapest.saturating_sub(VIA_COST) as i64;
        Windows {
            near: near.expanded(margin),
            via: near.expanded(margin + dear),
            board: self
                .map
                .bounds
                .map_or(span, |b| b.union(span))
                .expanded(1_000_000),
        }
    }

    /// The attempts in their order: first without a via (RK-012), then with
    /// one, last on the whole board. The last attempt takes all anchor
    /// points, not only the nearest. After a failure (`level` above 0) only
    /// the whole board, more thoroughly than before (RK-050): the attempts in
    /// the window have already failed.
    ///
    /// @relation(RK-012, RK-050, scope=function)
    fn attempts(
        &self,
        windows: &Windows,
        level: u32,
        nearby: bool,
        same_layer: bool,
    ) -> Vec<Attempt<'_>> {
        let multilayer = self.map.layer_count > 1 && self.search.vias;
        let in_window = |window: BBox, allow_via: bool| Attempt {
            costs: &self.search.costs,
            window,
            allow_via,
            budget: BUDGET_WINDOW,
            local: LOCAL,
            everything: false,
        };
        let mut attempts = Vec::new();
        if let Some((_, vias)) = self.search.ceiling {
            // The upper limit keeps the search small: one attempt suffices.
            attempts.push(Attempt {
                costs: &self.search.costs,
                window: windows.board,
                allow_via: multilayer && vias,
                budget: BUDGET_BOARD,
                local: 3 * LOCAL,
                everything: true,
            });
        } else if level == 0 || nearby {
            if same_layer {
                attempts.push(in_window(windows.near, false));
            }
            if multilayer {
                attempts.push(in_window(windows.via, true));
            }
        }
        for costs in [Some(&self.search.costs), self.search.relaxed.as_ref()]
            .into_iter()
            .flatten()
            .filter(|_| self.search.ceiling.is_none() && !nearby)
        {
            attempts.push(Attempt {
                costs,
                window: windows.board,
                allow_via: multilayer,
                budget: BUDGET_BOARD << level,
                local: (3 * LOCAL) << level,
                everything: true,
            });
        }
        attempts
    }

    /// The targets the search can reach at all. A target that lies only on
    /// blocked layers is reached solely by a via exactly at its place. If
    /// that does not work, the search would scan the whole board in vain.
    fn reachable(
        &self,
        rules: &NetRules,
        costs: &SearchCosts,
        targets: &[Anchor],
        allow_via: bool,
    ) -> Vec<Anchor> {
        let open = costs.open();
        let layers = self.map.layer_count;
        let via_fits = |g: &Anchor, on: usize| {
            (0..layers).any(|other| {
                other != on
                    && self
                        .map
                        .via_choice(rules, &costs.via_costs, g.at, on, other)
                        .is_some()
            })
        };
        targets
            .iter()
            .filter(|g| {
                g.layers & open != 0
                    || (allow_via
                        && (0..layers).any(|on| g.layers & 1 << on != 0 && via_fits(g, on)))
            })
            .copied()
            .collect()
    }

    /// Searches a path from the group `source` to one of the other groups.
    /// Returns the path and the group it reaches.
    ///
    /// @relation(RK-022, RK-032, RK-012, RK-050, scope=function)
    pub(in crate::route) fn connect(
        &self,
        rules: NetRules,
        parts: &[CopperGroup],
        source: usize,
        skip: &[(usize, BBox)],
    ) -> Result<(Vec<(Pt, usize)>, usize), ConnectFailure> {
        let source_box = anchor_bbox(&parts[source].anchors);
        let all_goals: Vec<Anchor> = parts
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != source)
            .flat_map(|(_, c)| c.anchors.iter().copied())
            .collect();
        let areas: Vec<&TargetZone> = parts
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != source)
            .flat_map(|(_, c)| c.areas.iter())
            .filter(|a| !skip.contains(&(a.layer, a.polygon.bbox())))
            .collect();
        let all_sources = &parts[source].anchors;
        let goals = nearest(all_goals.clone(), all_sources);
        let sources = nearest(all_sources.clone(), &goals);
        let with = |b: BBox, anchors: &[Anchor]| {
            BBox::of_points(anchors.iter().map(|a| a.at)).map_or(b, |other| b.union(other))
        };
        let span = areas.iter().fold(with(source_box, &all_goals), |b, a| {
            b.union(a.polygon.bbox())
        });
        let near = with(source_box, &goals);
        let nearby = self.searches_nearby();
        let windows = self.windows(&rules, near, span, nearby);
        let source_layers = sources.iter().fold(0, |mask, s| mask | s.layers);
        // If a zone of the net lies on another layer, the via to it is often
        // the shorter path than the track to the next pad (RK-032). Then the
        // search with a via decides on the cost.
        let zone_elsewhere = areas.iter().any(|a| source_layers & 1 << a.layer == 0);
        let same_layer = !zone_elsewhere
            && (goals.iter().any(|g| source_layers & g.layers != 0)
                || areas.iter().any(|a| source_layers & 1 << a.layer != 0));
        let level = parts[source].tries.min(MAX_TRIES - 1);
        let attempts = self.attempts(&windows, level, nearby, same_layer);

        let stop = || self.stop().is_some();
        let mut stuck = ConnectFailure::Blocked;
        for attempt in attempts {
            let Attempt {
                costs,
                window,
                allow_via,
                budget,
                local,
                ..
            } = attempt;
            let (from, to) = if attempt.everything {
                (all_sources.as_slice(), all_goals.as_slice())
            } else {
                (sources.as_slice(), goals.as_slice())
            };
            let open = costs.open();
            let to = self.reachable(&rules, costs, to, allow_via);
            let areas: Vec<&TargetZone> = areas
                .iter()
                .filter(|a| allow_via || open & 1 << a.layer != 0)
                .copied()
                .collect();
            if to.is_empty() && areas.is_empty() {
                continue;
            }
            let to = to.as_slice();
            let mut search = Search::new(
                &self.map, costs, rules, from, to, areas, window, allow_via, local,
            );
            search.ceiling = self.search.ceiling.map_or(u64::MAX, |(most, _)| most);
            match search.run(from, allow_via, budget, &stop) {
                Outcome::Found(path) => {
                    let mut path = trim(path, all_sources, &all_goals);
                    if rules.angles == Angles::Any {
                        path = self.straighten(costs, rules, path, all_sources, &all_goals);
                    } else if rules.tighten {
                        path = self.tighten(costs, rules, path, all_sources, &all_goals);
                    }
                    let reached = reached_group(&rules, parts, source, &path);
                    return Ok((path, reached));
                }
                Outcome::Limit => stuck = ConnectFailure::Limit,
                Outcome::Blocked => {}
                Outcome::Stopped => return Err(ConnectFailure::Stopped),
            }
            if stop() {
                return Err(ConnectFailure::Stopped);
            }
        }
        Err(stuck)
    }

    /// Straightens the path (RK-002, any angle): between two points of the
    /// same layer what a free straight segment bridges is dropped.
    ///
    /// An anchor point with a fixed exit direction keeps its first piece
    /// (RK-010). On a layer with a preferred direction the path stays as the
    /// search found it: there the direction has priority.
    ///
    /// @relation(RK-002, RK-010, scope=function)
    fn straighten(
        &self,
        costs: &SearchCosts,
        rules: NetRules,
        path: Vec<(Pt, usize)>,
        sources: &[Anchor],
        goals: &[Anchor],
    ) -> Vec<(Pt, usize)> {
        let costly: Vec<&SurchargeZone> = self.map.foreign_zones(rules.net).collect();
        let mut out: Vec<(Pt, usize)> = Vec::with_capacity(path.len());
        for stretch in stretches(&path, sources, goals) {
            let Stretch {
                layer, begin, end, ..
            } = stretch;
            let rates = costs.rate[layer];
            let directed = rates[0] != rates[2];
            // First and last point between which shortening is allowed.
            let lo = begin + usize::from(stretch.keep_first);
            let hi = end - usize::from(stretch.keep_last);
            if directed || lo >= hi {
                out.extend_from_slice(&path[begin..=end]);
            } else {
                out.extend_from_slice(&path[begin..=lo]);
                let extra = |a: Pt, b: Pt| {
                    let steps = ((a.x - b.x) as f64).hypot((a.y - b.y) as f64);
                    self.map
                        .zone_extra(&costly, rules.half(layer), layer, a, b, steps as u64)
                };
                // Surcharge of the found path up to every point.
                let mut paid = vec![0u64; path.len()];
                if !costly.is_empty() {
                    for i in lo + 1..=hi {
                        paid[i] = paid[i - 1] + extra(path[i - 1].0, path[i].0);
                    }
                }
                let mut at = lo;
                while at < hi {
                    let next = (at + 2..=hi)
                        .rev()
                        .find(|&j| {
                            let (a, b) = (path[at].0, path[j].0);
                            // The shortcut must not lead deeper through a
                            // foreign zone than the found path.
                            let dearer = || extra(a, b) > paid[j] - paid[at];
                            !self.map.segment_blocked(&rules, layer, a, b)
                                && (costly.is_empty() || !dearer())
                        })
                        .unwrap_or(at + 1);
                    out.push(path[next]);
                    at = next;
                }
                out.extend_from_slice(&path[hi + 1..=end]);
            }
        }
        out
    }

    /// Pulls the path tight (RK-056): between two points of the same layer a
    /// straight line or a single bend replaces the piece in between if that
    /// is free and costs less by the costs of the search.
    ///
    /// The search knows nodes only close to obstacles. A path can therefore
    /// have bends and detours that nobody needs in the open field. As with
    /// straightening, an anchor point with a fixed exit direction keeps its
    /// first piece (RK-010).
    ///
    /// @relation(RK-056, RK-010, scope=function)
    fn tighten(
        &self,
        costs: &SearchCosts,
        rules: NetRules,
        path: Vec<(Pt, usize)>,
        sources: &[Anchor],
        goals: &[Anchor],
    ) -> Vec<(Pt, usize)> {
        let costly: Vec<&SurchargeZone> = self.map.foreign_zones(rules.net).collect();
        let mut out: Vec<(Pt, usize)> = Vec::with_capacity(path.len());
        for stretch in stretches(&path, sources, goals) {
            let Stretch {
                layer, begin, end, ..
            } = stretch;
            let lo = usize::from(stretch.keep_first);
            let len = end - begin + 1;
            let hi = len - 1 - usize::from(stretch.keep_last);
            let mut run: Vec<Pt> = path[begin..=end].iter().map(|&(at, _)| at).collect();
            if lo < hi {
                // Cost of a segment as in the search, `None` for one that the
                // search would not take.
                let piece = |a: Pt, b: Pt| -> Option<(u8, u64)> {
                    let k = direction(a, b);
                    if k == NO_DIR || !octilinear(a, b) {
                        return None;
                    }
                    let per = costs.rate[layer][k as usize];
                    if per == 0 || (k % 2 == 1 && rules.angles == Angles::Right) {
                        return None;
                    }
                    let steps = (b.x - a.x).abs().max((b.y - a.y).abs()) as u64;
                    let plain = steps * per / 10_000;
                    let extra = self
                        .map
                        .zone_extra(&costly, rules.half(layer), layer, a, b, plain);
                    Some((k, plain + extra))
                };
                let bend = |from: u8, to: u8| {
                    let diff = (to + 8 - from) % 8;
                    match diff.min(8 - diff) {
                        0 => Some(0),
                        1 => Some(BEND_45),
                        2 => Some(BEND_90),
                        _ => None,
                    }
                };
                // Cost of the piece including the bends to its neighbours.
                let chain = |before: Option<u8>, points: &[Pt], after: Option<u8>| {
                    let mut dir = before;
                    let mut sum = 0;
                    for pair in points.windows(2) {
                        let (k, cost) = piece(pair[0], pair[1])?;
                        sum += cost + dir.map_or(Some(0), |d| bend(d, k))?;
                        dir = Some(k);
                    }
                    sum += match (dir, after) {
                        (Some(d), Some(k)) => bend(d, k)?,
                        _ => 0,
                    };
                    Some(sum)
                };
                let free = |points: &[Pt]| {
                    points
                        .windows(2)
                        .all(|w| !self.map.track_blocked(&rules, layer, w[0], w[1]))
                };
                let neighbour = |a: Pt, b: Pt| Some(direction(a, b)).filter(|&k| k != NO_DIR);
                // A few rounds suffice: every round only shortens.
                for _ in 0..4 {
                    let mut changed = false;
                    let mut i = lo;
                    while i + 1 < run.len() - (len - 1 - hi).min(run.len() - 1) {
                        let top = run.len() - 1 - (len - 1 - hi);
                        let before = (i > 0).then(|| neighbour(run[i - 1], run[i])).flatten();
                        for j in (i + 2..=top).rev() {
                            let after = (j + 1 < run.len())
                                .then(|| neighbour(run[j], run[j + 1]))
                                .flatten();
                            let Some(old) = chain(before, &run[i..=j], after) else {
                                continue;
                            };
                            let (p, q) = (run[i], run[j]);
                            let (dx, dy) = (q.x - p.x, q.y - p.y);
                            let d = dx.abs().min(dy.abs());
                            let slant = Pt::new(p.x + dx.signum() * d, p.y + dy.signum() * d);
                            let back = Pt::new(q.x - dx.signum() * d, q.y - dy.signum() * d);
                            let corners = [slant, back, Pt::new(q.x, p.y), Pt::new(p.x, q.y)];
                            let direct = [vec![p, q]];
                            let bent = corners
                                .iter()
                                .filter(|&&m| m != p && m != q)
                                .map(|&m| vec![p, m, q]);
                            let better = direct.into_iter().chain(bent).find(|points| {
                                chain(before, points, after).is_some_and(|new| new < old)
                                    && free(points)
                            });
                            if let Some(points) = better {
                                run.splice(i..=j, points);
                                changed = true;
                                break;
                            }
                        }
                        i += 1;
                    }
                    if !changed {
                        break;
                    }
                }
            }
            out.extend(run.into_iter().map(|at| (at, layer)));
        }
        out
    }

    /// Enters the path as tracks and vias. Returns the new anchor points and
    /// the number of tracks and vias.
    pub(in crate::route) fn lay(
        &mut self,
        name: &str,
        rules: NetRules,
        path: &[(Pt, usize)],
    ) -> (Vec<Anchor>, usize, usize, usize) {
        let layer_count = self.map.layer_count;
        let all = range_mask(0, layer_count - 1);
        let first = (self.result.tracks.len(), self.result.vias.len());
        let unit = self.map.begin_unit(
            rules.net,
            UnitOrigin::New {
                tracks: (first.0, first.0),
                vias: (first.1, first.1),
            },
        );
        self.map.units[unit].pieces = path
            .windows(2)
            .map(|pair| {
                let same = pair[0].1 == pair[1].1;
                (pair[0].0, if same { pair[1].0 } else { pair[0].0 })
            })
            .collect();
        let mut anchors = Vec::new();
        let (mut tracks, mut vias) = (0, 0);
        let mut run: Option<(Pt, Pt, usize)> = None;
        let mut finished: Vec<(Pt, Pt, usize)> = Vec::new();
        for pair in path.windows(2) {
            let ((a, la), (b, lb)) = (pair[0], pair[1]);
            if la != lb {
                finished.extend(run.take());
                vias += 1;
                // The same type that the search has chosen at this place.
                let through = ViaSpec {
                    kind: ViaKind::Through,
                    diameter: rules.via_diameter,
                    drill: rules.via_drill,
                };
                let (spec, span, _) = self
                    .map
                    .via_choice(&rules, &self.search.costs.via_costs, a, la, lb)
                    .unwrap_or((through, all, 0));
                let (first, last) = match spec.kind {
                    ViaKind::Through => (0, layer_count - 1),
                    ViaKind::Blind | ViaKind::Micro => (la.min(lb), la.max(lb)),
                };
                anchors.push(Anchor {
                    at: a,
                    layers: span,
                    dirs: ANY,
                });
                self.result.vias.push(NewVia {
                    net: name.to_string(),
                    position: a,
                    diameter: spec.diameter,
                    drill: spec.drill,
                    kind: spec.kind,
                    layers: (
                        self.board.layers[first].name.clone(),
                        self.board.layers[last].name.clone(),
                    ),
                });
                self.map.add(Obstacle {
                    oct: Oct::capsule(a, a, spec.diameter / 2 + spec.diameter % 2),
                    layers: span,
                    net: rules.net,
                    own: 0,
                    kind: ObstacleKind::Copper,
                });
                self.map.add(Obstacle {
                    oct: Oct::capsule(a, a, spec.drill / 2 + spec.drill % 2),
                    layers: span,
                    net: rules.net,
                    own: 0,
                    kind: ObstacleKind::Hole,
                });
                continue;
            }
            // Only pieces of the same straight line and direction merge.
            let straight = |start: Pt, end: Pt| {
                let (ux, uy) = ((end.x - start.x) as i128, (end.y - start.y) as i128);
                let (vx, vy) = ((b.x - a.x) as i128, (b.y - a.y) as i128);
                ux * vy == uy * vx && ux * vx + uy * vy > 0
            };
            match &mut run {
                Some((start, end, layer)) if *layer == la && straight(*start, *end) => {
                    *end = b;
                }
                _ => {
                    finished.extend(run.take());
                    run = Some((a, b, la));
                }
            }
        }
        finished.extend(run);
        for (start, end, layer) in finished {
            tracks += 1;
            track_anchors(start, end, 1 << layer, &mut anchors);
            self.result.tracks.push(NewTrack {
                net: name.to_string(),
                layer: self.board.layers[layer].name.clone(),
                start,
                end,
                width: rules.width(layer),
            });
            let mut octs = Vec::new();
            capsules(start, end, rules.half(layer), &mut octs);
            // Of the pieces of a slanted track only about one per millimetre
            // forms lines, and the two ends.
            let last = octs.len() - 1;
            for (i, oct) in octs.into_iter().enumerate() {
                let obstacle = Obstacle {
                    oct,
                    layers: 1 << layer,
                    net: rules.net,
                    own: 0,
                    kind: ObstacleKind::Copper,
                };
                if i % LINE_EVERY == 0 || i == last {
                    self.map.add(obstacle);
                } else {
                    self.map.add_quiet(obstacle);
                }
            }
        }
        self.map.units[unit].origin = UnitOrigin::New {
            tracks: (first.0, self.result.tracks.len()),
            vias: (first.1, self.result.vias.len()),
        };
        self.map.end_unit();
        (anchors, tracks, vias, unit)
    }
}
