//! Stufe "auflösen": Kupfer anderer Netze wird herausgenommen und neu
//! geroutet.
//!
//! @relation(RTE-032, scope=file)

use super::Router;
use crate::geom::Pt;
use crate::route::cost::MAX_VIA_COST;
use crate::route::job::Job;
use crate::route::options::Level;
use crate::route::world::{rip_cost, Ghost};

impl Router<'_> {
    /// Stufe "auflösen" (RTE-032): Findet die Gruppe auch mit Schieben
    /// keinen Weg, nimmt der Kern das Kupfer anderer Netze heraus, das im
    /// Weg ist, und legt die Verbindung. Die betroffenen Netze routet er in
    /// den folgenden Durchgängen neu (RTE-034). Ein Stück zu entfernen
    /// kostet von Durchgang zu Durchgang mehr (RK-052): Anfangs findet sich
    /// schnell eine grobe Lösung, später bleibt Fertiges eher liegen.
    ///
    /// @relation(RTE-031, RTE-032, RTE-034, RK-052, RK-053, scope=function)
    pub(in crate::route) fn dissolve(&mut self, job: &mut Job, source: usize) -> bool {
        if self.level != Level::Dissolve
            || !self.may_dissolve
            || self.ceiling.is_some()
            || self.txn.is_some()
            || self.depth > 0
        {
            return false;
        }
        let ghost = Ghost {
            floor: self.world.units.len(),
            locked: self.shove_locked,
            cost: rip_cost(self.result.passes),
            dear: self
                .priority_rip_cost
                .saturating_mul(self.result.passes.max(1) as u64)
                .min(MAX_VIA_COST),
        };
        // Ein Netz mit Längenvorgabe bleibt liegen (RTE-031): Neu geroutet
        // hätte es eine andere Länge, und die prüft hier niemand.
        let spared = self.world.busy.len();
        let limited: Vec<u32> = self
            .board
            .nets
            .iter()
            .filter(|net| net.spec.length.is_some())
            .filter_map(|net| self.names.iter().position(|name| name == &net.name))
            .map(|net| net as u32)
            .collect();
        self.world.busy.extend(limited);
        self.world.busy.push(job.params.net);
        let mut found = self.ghost_path(job, source, ghost);
        // Träfe der Weg ein Netz mit Vorrang, sucht der Kern einen, der
        // diese Netze liegen lässt (RK-042): Die erste Suche ohne Via
        // kennt den Umweg über eine andere Lage nicht.
        let dear = |router: &Router, hit: &[u32]| {
            hit.iter().any(|&unit| {
                router
                    .world
                    .priority
                    .contains(&router.world.units[unit as usize].net)
            })
        };
        if ghost.dear > ghost.cost && found.as_ref().is_some_and(|(_, _, hit)| dear(self, hit)) {
            let mark = self.world.busy.len();
            let spared: Vec<u32> = self.world.priority.iter().copied().collect();
            self.world.busy.extend(spared);
            // Der Umweg gilt nur, solange er nicht mehr kostet als der Weg
            // durch das Netz mit Vorrang samt dessen Aufschlag.
            let total = |router: &Router, path: &[(Pt, usize)], hit: &[u32]| {
                let rip = hit
                    .iter()
                    .map(|&unit| {
                        let net = router.world.units[unit as usize].net;
                        if router.world.priority.contains(&net) {
                            ghost.dear
                        } else {
                            ghost.cost
                        }
                    })
                    .fold(0, u64::saturating_add);
                router
                    .price(job.params, path)
                    .map(|price| price.saturating_add(rip))
            };
            if let Some(second) = self.ghost_path(job, source, ghost) {
                let first = found
                    .as_ref()
                    .and_then(|(path, _, hit)| total(self, path, hit));
                let other = total(self, &second.0, &second.2);
                if first.zip(other).is_none_or(|(first, other)| other <= first) {
                    found = Some(second);
                }
            }
            self.world.busy.truncate(mark);
        }
        self.world.busy.truncate(spared);
        let Some((path, reached, hit)) = found else {
            return false;
        };
        let mut kill: Vec<usize> = Vec::new();
        for unit in hit {
            for unit in self.chain(unit as usize) {
                if !kill.contains(&unit) {
                    kill.push(unit);
                }
            }
        }
        let mut nets: Vec<u32> = kill
            .iter()
            .map(|&unit| self.world.units[unit].net)
            .collect();
        nets.sort_unstable();
        nets.dedup();
        let mark = self.taken.len();
        for &unit in &kill {
            self.world.take(unit);
            self.taken.push(unit);
            let pieces = std::mem::take(&mut self.world.units[unit].pieces);
            for plane in &mut self.planes {
                plane.remove_all(&pieces);
            }
            self.world.units[unit].pieces = pieces;
        }
        self.take_loose(&nets, mark);
        self.commit(job, source, &path, reached);
        let own = job.params.net;
        for net in nets {
            self.moved.insert(net);
            self.touched.insert(net);
            self.dissolved.insert(net);
            let count = self.ripped.entry((own, net)).or_insert(0);
            *count += 1;
            // Lösen sich zwei Netze wiederholt gegenseitig auf, darf das
            // andere dieses nicht mehr auflösen (RK-053).
            if *count >= 2 && self.ripped.contains_key(&(net, own)) {
                self.world.banned.insert((net, own));
            }
        }
        true
    }
}
