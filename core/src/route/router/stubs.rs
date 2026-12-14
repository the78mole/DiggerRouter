//! Stummel vor den Pads, bevor das Routen beginnt.
//!
//! @relation(RK-011, RK-015, scope=file)

use super::Router;
use crate::geom::Pt;
use crate::route::anchors::NECK_STEP;
use crate::route::cost::Params;
use crate::route::job::Job;
use crate::route::options::Angles;
use crate::route::search::{octile, Anchor, ANY};
use crate::route::{DIRS, MARGIN, MAX_LAYERS};

/// Länger wird ein Stummel mit Verjüngung nicht.
const NECK_MAX: i64 = 5_000_000;

impl Router<'_> {
    /// Legt Stummel an einzelne SMD-Pads, bevor das Routen beginnt.
    ///
    /// Ist die Leiterbahn breiter als das Pad, führt ein Stummel in der
    /// Breite des Pads so weit heraus, bis die volle Breite Platz hat
    /// (RK-011). Lässt die Umgebung nur einen einzigen Austritt zu, belegt
    /// ihn ein Stummel, bevor eine andere Leiterbahn ihn versperrt (RK-015).
    /// Die Stummel entstehen in der Reihenfolge der Netznamen.
    ///
    /// @relation(RK-011, RK-015, scope=function)
    pub(in crate::route) fn stubs(&mut self, jobs: &mut [Job], min_width: i64) {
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
                // Auf einer gesperrten Lage liegt kein Stummel, und auf einer,
                // die zu meiden ist, auch nicht: Dort kommt Kupfer nur hin,
                // wenn eine Verbindung es braucht.
                if self.tune.open() & 1 << lone.layer == 0 {
                    continue;
                }
                let wide = job.params;
                let full = wide.width(lone.layer);
                let neck = Some(lone.short().max(min_width)).filter(|&w| w < full);
                let narrow = Params {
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
                // Mögliche Stummel: Länge mit Luftlinie zum Rest des Netzes,
                // Anfang und Ende.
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
                        // Mit "nur 90°" läuft auch der Stummel nicht schräg.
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
                                            && !self.world.track_blocked(&narrow, layer, a, at(t))
                                    })
                                    .map(at)
                                    .find(|&q| !self.world.track_blocked(&wide, layer, q, q))
                            }
                            None => {
                                let q = at(out + wide.clearance + full);
                                (!self.world.track_blocked(&wide, layer, a, q)).then_some(q)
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
                    // An einem länglichen Pad zählt die Seite, nicht die
                    // Richtung: Ist nur eine schmale Seite frei, geht der
                    // Stummel dort gerade heraus, sonst schräg.
                    None if fixed && exits.iter().all(|e| e.1 == exits[0].1) => exits
                        .iter()
                        .min_by_key(|&&(_, a, q)| (octile(a, q), q.x, q.y)),
                    None => None,
                };
                let Some(&(_, a, q)) = chosen else {
                    continue;
                };
                let path = [(a, layer), (q, layer)];
                self.mark_planes(narrow, &path);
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
