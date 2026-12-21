//! Level "rip up": copper of other nets is taken out and rerouted.
//!
//! @relation(RTE-032, scope=file)

use super::Router;
use crate::route::cost::MAX_VIA_COST;
use crate::route::job::NetJob;
use crate::route::obstacle_map::{rip_cost, ShoveSearch};
use crate::route::options::InterventionLevel;
use digger_board::geom::Pt;

impl Router<'_> {
    /// Level "rip up" (RTE-032): if the group finds no path even with
    /// shoving, the core takes out the copper of other nets that is in the
    /// way and lays the connection. It reroutes the affected nets in the
    /// following passes (RTE-034). Removing a piece costs more from pass to
    /// pass (RK-052): at first a rough solution is found quickly, later what
    /// is finished rather stays in place.
    ///
    /// @relation(RTE-031, RTE-032, RTE-034, RK-052, RK-053, scope=function)
    pub(in crate::route) fn dissolve(&mut self, job: &mut NetJob, source: usize) -> bool {
        if self.level != InterventionLevel::Dissolve
            || !self.rip_up.allowed
            || self.search.ceiling.is_some()
            || self.shove.txn.is_some()
            || self.shove.depth > 0
        {
            return false;
        }
        let ghost = ShoveSearch {
            floor: self.map.units.len(),
            locked: self.shove.locked,
            cost: rip_cost(self.result.passes),
            dear: self
                .rip_up
                .priority_cost
                .saturating_mul(self.result.passes.max(1) as u64)
                .min(MAX_VIA_COST),
        };
        // A net with a length constraint stays in place (RTE-031): rerouted
        // it would have another length, and nobody checks that here.
        let spared = self.map.give_way.busy.len();
        let limited: Vec<u32> = self
            .board
            .nets
            .iter()
            .filter(|net| net.spec.length.is_some())
            .filter_map(|net| self.names.iter().position(|name| name == &net.name))
            .map(|net| net as u32)
            .collect();
        self.map.give_way.busy.extend(limited);
        self.map.give_way.busy.push(job.rules.net);
        let mut found = self.ghost_path(job, source, ghost);
        // If the path hit a net with priority, the core searches one that
        // leaves these nets in place (RK-042): the first search without a via
        // does not know the detour over another layer.
        let dear = |router: &Router, hit: &[u32]| {
            hit.iter().any(|&unit| {
                router
                    .map
                    .give_way
                    .priority
                    .contains(&router.map.units[unit as usize].net)
            })
        };
        if ghost.dear > ghost.cost && found.as_ref().is_some_and(|(_, _, hit)| dear(self, hit)) {
            let mark = self.map.give_way.busy.len();
            let spared: Vec<u32> = self.map.give_way.priority.iter().copied().collect();
            self.map.give_way.busy.extend(spared);
            // The detour counts only as long as it does not cost more than
            // the path through the net with priority including its surcharge.
            let total = |router: &Router, path: &[(Pt, usize)], hit: &[u32]| {
                let rip = hit
                    .iter()
                    .map(|&unit| {
                        let net = router.map.units[unit as usize].net;
                        if router.map.give_way.priority.contains(&net) {
                            ghost.dear
                        } else {
                            ghost.cost
                        }
                    })
                    .fold(0, u64::saturating_add);
                router
                    .price(job.rules, path)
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
            self.map.give_way.busy.truncate(mark);
        }
        self.map.give_way.busy.truncate(spared);
        let Some((path, reached, hit)) = found else {
            return false;
        };
        let (kill, nets) = self.in_the_way(&hit);
        self.take_out(&kill, &nets);
        self.commit(job, source, &path, reached);
        let own = job.rules.net;
        for net in nets {
            self.shove.moved.insert(net);
            self.shove.touched.insert(net);
            self.rip_up.dissolved.insert(net);
            let count = self.rip_up.ripped.entry((own, net)).or_insert(0);
            *count += 1;
            // If two nets rip each other up repeatedly, the other one may no
            // longer rip up this one (RK-053).
            if *count >= 2 && self.rip_up.ripped.contains_key(&(net, own)) {
                self.map.give_way.banned.insert((net, own));
            }
        }
        true
    }
}
