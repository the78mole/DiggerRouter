//! Post-optimisation: relays the connections of a net one by one.
//!
//! @relation(RK-057, scope=file)

use super::Router;
use crate::route::anchors::CopperGroup;
use crate::route::job::{regroup, NetJob};
use crate::route::net_rules::NetRules;
use crate::route::obstacle_map::SurchargeZone;
use crate::route::oct::octilinear;
use crate::route::search::{direction, octile};
use crate::route::{BEND_45, BEND_90, NO_DIR};
use digger_board::geom::Pt;

/// By this much a connection has to get better in the post-optimisation in
/// order to replace the old one.
const MIN_GAIN: u64 = 50_000;

impl Router<'_> {
    /// What the connection costs in the search: length, vias, bends and the
    /// surcharges of the settings. `None` if the search would not take it
    /// that way, for instance over a layer that is to be avoided.
    pub(in crate::route) fn price(&self, rules: NetRules, path: &[(Pt, usize)]) -> Option<u64> {
        let costly: Vec<&SurchargeZone> = self.map.foreign_zones(rules.net).collect();
        let mut sum = 0;
        let mut before: Option<(u8, usize)> = None;
        for pair in path.windows(2) {
            let ((a, la), (b, lb)) = (pair[0], pair[1]);
            if la != lb {
                // The type that the search chooses at this place (RK-022). If
                // the connection is already laid, no further via fits there:
                // then the through via counts.
                sum += self
                    .map
                    .via_choice(&rules, &self.search.costs.via_costs, a, la, lb)
                    .map_or(self.search.costs.via_costs[0], |(_, _, cost)| cost);
                before = None;
                continue;
            }
            let k = direction(a, b);
            let plain = if k != NO_DIR && octilinear(a, b) {
                let per = self.search.costs.rate[la][k as usize];
                if per == 0 {
                    return None;
                }
                (b.x - a.x).abs().max((b.y - a.y).abs()) as u64 * per / 10_000
            } else {
                // Free angles: the length at the rate of the layer.
                let per = self.search.costs.rate[la]
                    .iter()
                    .copied()
                    .max()
                    .unwrap_or(0);
                if per == 0 {
                    return None;
                }
                a.dist(b) as u64 * per / 10_000
            };
            sum += plain
                + self
                    .map
                    .zone_extra(&costly, rules.half(la), la, a, b, plain);
            if let Some((d, layer)) = before.filter(|&(d, _)| d != k) {
                let diff = (k + 8 - d) % 8;
                sum += if layer == la && diff.min(8 - diff) == 1 {
                    BEND_45
                } else {
                    BEND_90
                };
            }
            before = Some((k, la));
        }
        Some(sum)
    }

    /// Relays every connection of the net one by one while everything else
    /// stays in place (RK-057). The new one stays only if it costs less, no
    /// more connections are open and no copper zone loses more pads.
    /// Otherwise the old one comes back. Reports whether something got
    /// better.
    ///
    /// @relation(RK-057, scope=function)
    pub(in crate::route) fn improve(&mut self, job: &mut NetJob) -> bool {
        let ends = |parts: &[CopperGroup]| parts.iter().filter(|c| !c.pads.is_empty()).count();
        let mut improved = false;
        for k in 0..job.laid.len() {
            if self.stop().is_some() {
                break;
            }
            // When the connection was created it was the cheapest. It can get
            // better only where copper of the net has been added since.
            if job.laid[k].dead || !job.laid[k + 1..].iter().any(|later| !later.dead) {
                continue;
            }
            let Some(parts) = regroup(job, k) else {
                continue;
            };
            let open = ends(&job.parts);
            let Some(price) = self.price(job.rules, &job.laid[k].path) else {
                continue;
            };
            // It never gets shorter than the straight line between the two
            // parts.
            if let [a, b] = &parts[..] {
                let gap = a
                    .anchors
                    .iter()
                    .flat_map(|p| b.anchors.iter().map(move |q| octile(p.at, q.at)))
                    .min()
                    .unwrap_or(0);
                if gap + MIN_GAIN > price {
                    continue;
                }
            }
            // Take out the connection.
            let unit = job.laid[k].unit;
            self.map.take(unit);
            let islands: Vec<_> = self.zones.islands.iter().map(|p| p.state()).collect();
            let path = std::mem::take(&mut job.laid[k].path);
            self.unmark_islands(&path);
            let parts = std::mem::replace(&mut job.parts, parts);
            let marks = (
                self.map.obstacles.len(),
                self.result.tracks.len(),
                self.result.vias.len(),
                job.laid.len(),
            );
            let counts = (job.tracks, job.vias);
            // Vias only where there already was one: there shall not be more.
            let vias = path.windows(2).any(|pair| pair[0].1 != pair[1].1);
            self.search.ceiling = Some((price, vias));
            self.route_job(job);
            self.search.ceiling = None;
            let after = job.laid[marks.3..]
                .iter()
                .map(|laid| self.price(job.rules, &laid.path))
                .sum::<Option<u64>>();
            let better = self.stop().is_none()
                && ends(&job.parts) <= open
                // No copper zone loses a pad that was attached to it before,
                // and there are no more vias.
                && self
                    .zones.islands
                    .iter()
                    .zip(&islands)
                    .all(|(island, before)| island.cut.is_subset(&before.cut))
                && job.vias - counts.1 <= job.laid[k].vias.1 - job.laid[k].vias.0
                && after.is_some_and(|after| after + MIN_GAIN <= price);
            if better {
                let old = &mut job.laid[k];
                old.dead = true;
                job.tracks -= old.tracks.1 - old.tracks.0;
                job.vias -= old.vias.1 - old.vias.0;
                improved = true;
            } else {
                job.laid.truncate(marks.3);
                self.map.truncate(marks.0);
                self.result.tracks.truncate(marks.1);
                self.result.vias.truncate(marks.2);
                (job.tracks, job.vias) = counts;
                self.map.put_back(unit);
                for (island, state) in self.zones.islands.iter_mut().zip(islands) {
                    island.restore(state);
                }
                job.parts = parts;
                job.laid[k].path = path;
            }
        }
        improved
    }
}
