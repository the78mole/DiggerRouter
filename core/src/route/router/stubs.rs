//! Stubs in front of the pads before routing begins.
//!
//! @relation(RK-011, RK-015, scope=file)

use super::Router;
use crate::route::anchors::NECK_STEP;
use crate::route::job::NetJob;
use crate::route::net_rules::NetRules;
use crate::route::options::Angles;
use crate::route::search::{octile, Anchor, ANY};
use crate::route::{DIRS, MARGIN, MAX_LAYERS};
use digger_board::geom::Pt;

/// A stub with taper does not get longer than this.
const NECK_MAX: i64 = 5_000_000;

impl Router<'_> {
    /// Lays stubs at single SMD pads before routing begins.
    ///
    /// If the track is wider than the pad, a stub in the width of the pad
    /// leads out so far that the full width has room (RK-011). If the
    /// surroundings allow only a single exit, a stub occupies it before
    /// another track blocks it (RK-015). The stubs are created in the order
    /// of the net names.
    ///
    /// @relation(RK-011, RK-015, scope=function)
    pub(in crate::route) fn stubs(&mut self, jobs: &mut [NetJob], min_width: i64) {
        let mut order: Vec<usize> = (0..jobs.len()).collect();
        order.sort_by(|&a, &b| jobs[a].name.cmp(&jobs[b].name));
        for j in order {
            if self.stop().is_some() {
                break;
            }
            let job = &mut jobs[j];
            if job.excluded || job.parts.iter().filter(|p| !p.pads.is_empty()).count() < 2 {
                continue;
            }
            for i in 0..job.parts.len() {
                let Some(lone) = job.parts[i].lone else {
                    continue;
                };
                // No stub lies on a blocked layer, nor on one that is to be
                // avoided: copper gets there only if a connection needs it.
                if self.search.costs.open() & 1 << lone.layer == 0 {
                    continue;
                }
                let wide = job.rules;
                let full = wide.width(lone.layer);
                let neck = Some(lone.short().max(min_width)).filter(|&w| w < full);
                let narrow = NetRules {
                    widths: [neck.unwrap_or(full); MAX_LAYERS],
                    ..wide
                };
                let others: Vec<Pt> = job
                    .parts
                    .iter()
                    .enumerate()
                    .filter(|&(other, _)| other != i)
                    .flat_map(|(_, part)| part.anchors.iter().map(|a| a.at))
                    .collect();
                let layer = lone.layer;
                // Possible stubs: length with straight line to the rest of
                // the net, start and end.
                let mut exits: Vec<(u64, Pt, Pt)> = Vec::new();
                let fixed = job.parts[i].anchors.iter().all(|a| a.dirs != ANY);
                for anchor in &job.parts[i].anchors {
                    if anchor.layers & 1 << layer == 0 {
                        continue;
                    }
                    for (k, &(dx, dy)) in DIRS.iter().enumerate() {
                        if anchor.dirs & 1 << k == 0 {
                            continue;
                        }
                        // With "only 90°" the stub does not run diagonally
                        // either.
                        if wide.angles == Angles::Right && k % 2 == 1 {
                            continue;
                        }
                        let a = anchor.at;
                        let at = |t: i64| Pt::new(a.x + dx * t, a.y + dy * t);
                        let out = lone.exit(a, dx, dy);
                        let end = match neck {
                            Some(_) => {
                                let first = out + full / 2 + MARGIN;
                                (0..)
                                    .map(|n| first + n * NECK_STEP)
                                    .take_while(|&t| {
                                        t <= first + NECK_MAX
                                            && !self.map.track_blocked(&narrow, layer, a, at(t))
                                    })
                                    .map(at)
                                    .find(|&q| !self.map.track_blocked(&wide, layer, q, q))
                            }
                            None => {
                                let q = at(out + wide.clearance + full);
                                (!self.map.track_blocked(&wide, layer, a, q)).then_some(q)
                            }
                        };
                        if let Some(q) = end {
                            let rest = others.iter().map(|&o| octile(q, o)).min().unwrap_or(0);
                            exits.push((octile(a, q) + rest, a, q));
                        }
                    }
                }
                let chosen = match neck {
                    Some(_) => exits
                        .iter()
                        .min_by_key(|&&(score, a, q)| (score, a.x, a.y, q.x, q.y)),
                    None if exits.len() == 1 => exits.first(),
                    // At an elongated pad the side counts, not the direction:
                    // if only one narrow side is free, the stub goes straight
                    // out there, otherwise diagonally.
                    None if fixed && exits.iter().all(|e| e.1 == exits[0].1) => exits
                        .iter()
                        .min_by_key(|&&(_, a, q)| (octile(a, q), q.x, q.y)),
                    None => None,
                };
                let Some(&(_, a, q)) = chosen else {
                    continue;
                };
                let path = [(a, layer), (q, layer)];
                self.mark_islands(narrow, &path);
                let (_, tracks, _, _) = self.lay(&job.name, narrow, &path);
                job.tracks += tracks;
                let part = &mut job.parts[i];
                part.anchors = vec![Anchor {
                    at: q,
                    layers: 1 << layer,
                    dirs: ANY,
                }];
                part.lone = None;
            }
        }
    }
}
