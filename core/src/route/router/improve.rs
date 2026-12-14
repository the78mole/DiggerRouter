//! Nachoptimierung: legt die Verbindungen eines Netzes einzeln neu.
//!
//! @relation(RK-057, scope=file)

use super::Router;
use crate::geom::Pt;
use crate::route::anchors::Component;
use crate::route::cost::Params;
use crate::route::job::{regroup, Job};
use crate::route::oct::octilinear;
use crate::route::search::{direction, octile};
use crate::route::world::Costly;
use crate::route::{BEND_45, BEND_90, NO_DIR};

/// Um so viel muss eine Verbindung in der Nachoptimierung besser werden,
/// damit sie die alte ersetzt.
const MIN_GAIN: u64 = 50_000;

impl Router<'_> {
    /// Was die Verbindung in der Suche kostet: Länge, Vias, Knicke und die
    /// Aufschläge der Einstellungen. `None`, wenn die Suche sie so nicht
    /// ginge, etwa über eine Lage, die zu meiden ist.
    pub(in crate::route) fn price(&self, params: Params, path: &[(Pt, usize)]) -> Option<u64> {
        let costly: Vec<&Costly> = self
            .world
            .costly
            .iter()
            .filter(|zone| zone.net != params.net)
            .collect();
        let mut sum = 0;
        let mut before: Option<(u8, usize)> = None;
        for pair in path.windows(2) {
            let ((a, la), (b, lb)) = (pair[0], pair[1]);
            if la != lb {
                // Der Typ, den die Suche an dieser Stelle wählt (RK-022).
                // Liegt die Verbindung schon, passt dort kein weiteres Via:
                // Dann zählt das durchgehende.
                sum += self
                    .world
                    .via_choice(&params, &self.tune.via_costs, a, la, lb)
                    .map_or(self.tune.via_costs[0], |(_, _, cost)| cost);
                before = None;
                continue;
            }
            let k = direction(a, b);
            let plain = if k != NO_DIR && octilinear(a, b) {
                let per = self.tune.rate[la][k as usize];
                if per == 0 {
                    return None;
                }
                (b.x - a.x).abs().max((b.y - a.y).abs()) as u64 * per / 10_000
            } else {
                // Freie Winkel: die Länge zum Satz der Lage.
                let per = self.tune.rate[la].iter().copied().max().unwrap_or(0);
                if per == 0 {
                    return None;
                }
                a.dist(b) as u64 * per / 10_000
            };
            sum += plain
                + self
                    .world
                    .zone_extra(&costly, params.half(la), la, a, b, plain);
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

    /// Legt jede Verbindung des Netzes einzeln neu, während alles andere
    /// liegen bleibt (RK-057). Die neue bleibt nur, wenn sie weniger kostet,
    /// nicht mehr Verbindungen offen sind und keine Kupferfläche mehr Pads
    /// verliert. Sonst kommt die alte zurück. Meldet, ob etwas besser wurde.
    ///
    /// @relation(RK-057, scope=function)
    pub(in crate::route) fn improve(&mut self, job: &mut Job) -> bool {
        let ends = |parts: &[Component]| parts.iter().filter(|c| !c.pads.is_empty()).count();
        let mut improved = false;
        for k in 0..job.laid.len() {
            if self.stop().is_some() {
                break;
            }
            // Als die Verbindung entstand, war sie die günstigste. Besser
            // kann sie nur werden, wo seither Kupfer des Netzes dazukam.
            if job.laid[k].dead || !job.laid[k + 1..].iter().any(|later| !later.dead) {
                continue;
            }
            let Some(parts) = regroup(job, k) else {
                continue;
            };
            let open = ends(&job.parts);
            let Some(price) = self.price(job.params, &job.laid[k].path) else {
                continue;
            };
            // Kürzer als die Luftlinie zwischen den beiden Teilen wird sie nie.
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
            // Die Verbindung herausnehmen.
            let unit = job.laid[k].unit;
            self.world.take(unit);
            let planes: Vec<_> = self.planes.iter().map(|p| p.state()).collect();
            let path = std::mem::take(&mut job.laid[k].path);
            self.unmark_planes(&path);
            let parts = std::mem::replace(&mut job.parts, parts);
            let marks = (
                self.world.obstacles.len(),
                self.result.tracks.len(),
                self.result.vias.len(),
                job.laid.len(),
            );
            let counts = (job.tracks, job.vias);
            // Vias nur, wo schon eines war: Es sollen nicht mehr werden.
            let vias = path.windows(2).any(|pair| pair[0].1 != pair[1].1);
            self.ceiling = Some((price, vias));
            self.route_job(job);
            self.ceiling = None;
            let after = job.laid[marks.3..]
                .iter()
                .map(|laid| self.price(job.params, &laid.path))
                .sum::<Option<u64>>();
            let better = self.stop().is_none()
                && ends(&job.parts) <= open
                // Keine Kupferfläche verliert ein Pad, das vorher an ihr
                // hing, und es werden nicht mehr Vias.
                && self
                    .planes
                    .iter()
                    .zip(&planes)
                    .all(|(plane, before)| plane.cut.is_subset(&before.cut))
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
                self.world.truncate(marks.0);
                self.result.tracks.truncate(marks.1);
                self.result.vias.truncate(marks.2);
                (job.tracks, job.vias) = counts;
                self.world.put_back(unit);
                for (plane, state) in self.planes.iter_mut().zip(planes) {
                    plane.restore(state);
                }
                job.parts = parts;
                job.laid[k].path = path;
            }
        }
        improved
    }
}
