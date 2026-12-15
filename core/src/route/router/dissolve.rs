//! Level "rip up": copper of other nets is taken out and rerouted.
//!
//! @relation(RTE-032, scope=file)

use super::Router;
use crate::geom::Pt;
use crate::route::cost::MAX_VIA_COST;
use crate::route::job::Job;
use crate::route::options::Level;
use crate::route::world::{rip_cost, Ghost};

impl Router<'_> {
    /// Level "rip up" (RTE-032): if the group finds no path even with
    /// shoving, the core takes out the copper of other nets that is in the
    /// way and lays the connection. It reroutes the affected nets in the
    /// following passes (RTE-034). Removing a piece costs more from pass to
    /// pass (RK-052): at first a rough solution is found quickly, later what
    /// is finished rather stays in place.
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
        // A net with a length constraint stays in place (RTE-031): rerouted
        // it would have another length, and nobody checks that here.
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
        // If the path hit a net with priority, the core searches one that
        // leaves these nets in place (RK-042): the first search without a via
        // does not know the detour over another layer.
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
            // The detour counts only as long as it does not cost more than
            // the path through the net with priority including its surcharge.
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
        let (kill, nets) = self.in_the_way(&hit);
        self.take_out(&kill, &nets);
        self.commit(job, source, &path, reached);
        let own = job.params.net;
        for net in nets {
            self.moved.insert(net);
            self.touched.insert(net);
            self.dissolved.insert(net);
            let count = self.ripped.entry((own, net)).or_insert(0);
            *count += 1;
            // If two nets rip each other up repeatedly, the other one may no
            // longer rip up this one (RK-053).
            if *count >= 2 && self.ripped.contains_key(&(net, own)) {
                self.world.banned.insert((net, own));
            }
        }
        true
    }
}
