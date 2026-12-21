//! Copper zones: what a new path cuts off from them and how the run connects
//! pads to them.
//!
//! @relation(RK-034, scope=file)

use super::board_view::{board_track, board_via};
use super::Router;
use crate::route::anchors::CopperGroup;
use crate::route::job::NetJob;
use crate::route::net_rules::NetRules;
use crate::route::obstacle_map::{Obstacle, ObstacleKind};
use crate::route::oct::area_octs;
use crate::route::NO_NET;
use crate::zone_islands::{NewCopper, ZoneIsland};
use digger_board::connectivity::{self, CopperSource, NetCopper};
use digger_board::geom::{BBox, Pt};
use digger_board::model::Board;
use std::collections::{BTreeMap, BTreeSet};

/// Margin with which a track end counts as lying completely in the copper of
/// a zone.
const FIT_SLACK: i64 = 1_000;

impl Router<'_> {
    /// The copper of the path that the island `i` leaves out when filling.
    fn path_copper(&self, rules: NetRules, path: &[(Pt, usize)], i: usize) -> Vec<NewCopper> {
        let (net, clearance) = self.zones.rules[i];
        if net == rules.net {
            return Vec::new();
        }
        let clearance = clearance.max(rules.clearance);
        let island = &self.zones.islands[i];
        path.windows(2)
            .filter_map(|pair| {
                let ((a, la), (b, lb)) = (pair[0], pair[1]);
                let copper = if la != lb {
                    NewCopper {
                        a,
                        b: a,
                        r: rules.via_diameter / 2 + clearance,
                    }
                } else if la == island.layer {
                    NewCopper {
                        a,
                        b,
                        r: rules.width(la) / 2 + clearance,
                    }
                } else {
                    return None;
                };
                island.touched_by(&copper).then_some(copper)
            })
            .collect()
    }

    /// Islands from which the path cuts off pads that have been attached to
    /// them so far.
    fn cuts(&mut self, rules: NetRules, path: &[(Pt, usize)]) -> Vec<usize> {
        (0..self.zones.islands.len())
            .filter(|&i| {
                let copper = self.path_copper(rules, path, i);
                if copper.is_empty() {
                    return false;
                }
                let cut = self.zones.islands[i].cut_with(&copper);
                !cut.is_subset(&self.zones.islands[i].cut)
            })
            .collect()
    }

    /// If the found path splits a foreign copper zone, searches a second one
    /// that avoids its layer (RK-034). If there is none, the first one stays:
    /// the connection takes precedence, the island is reported.
    ///
    /// @relation(RK-034, scope=function)
    pub(in crate::route) fn spare(
        &mut self,
        job: &NetJob,
        source: usize,
        found: (Vec<(Pt, usize)>, usize),
        skip: &[(usize, BBox)],
    ) -> (Vec<(Pt, usize)>, usize) {
        let hit = self.cuts(job.rules, &found.0);
        if hit.is_empty() {
            return found;
        }
        let mark = self.map.obstacles.len();
        let mut octs = Vec::new();
        for &i in &hit {
            octs.clear();
            area_octs(&self.zones.islands[i].polygon.outline(), &mut octs);
            let layers = 1 << self.zones.islands[i].layer;
            for &oct in &octs {
                self.map.add(Obstacle {
                    oct,
                    layers,
                    net: NO_NET,
                    own: 0,
                    kind: ObstacleKind::Keepout {
                        tracks: true,
                        vias: false,
                    },
                });
            }
        }
        let second = self.connect(job.rules, &job.parts, source, skip);
        self.map.truncate(mark);
        match second {
            Ok(second) if self.cuts(job.rules, &second.0).is_empty() => second,
            _ => found,
        }
    }

    /// The islands of the net that contain the point `at` on the layer.
    fn own_islands_at(
        &mut self,
        net: u32,
        at: Pt,
        layer: usize,
    ) -> impl Iterator<Item = &mut ZoneIsland> + '_ {
        self.zones
            .islands
            .iter_mut()
            .zip(&self.zones.rules)
            .filter(move |(island, rule)| {
                rule.0 == net && island.layer == layer && island.polygon.contains(at)
            })
            .map(|(island, _)| island)
    }

    /// The island of the own net in which the path ends, if copper already
    /// laid separates this place from the rest of the island: layer and
    /// bounding rectangle.
    fn choked(
        &mut self,
        rules: NetRules,
        parts: &[CopperGroup],
        path: &[(Pt, usize)],
    ) -> Option<(usize, BBox)> {
        for &(at, layer) in path.first().into_iter().chain(path.last()) {
            // An end at copper of a group connects to this copper, not to the
            // island around it.
            let copper = parts.iter().any(|part| {
                part.anchors
                    .iter()
                    .any(|anchor| anchor.at == at && anchor.layers & (1 << layer) != 0)
            });
            if copper {
                continue;
            }
            let spot = BBox { min: at, max: at }.expanded(rules.width(layer) / 2);
            for island in self.own_islands_at(rules.net, at, layer) {
                if island.isolated(spot) {
                    return Some((layer, island.polygon.bbox()));
                }
            }
        }
        None
    }

    /// If the path ends in a pinched-off piece of a zone, the net would not be
    /// connected after filling (RK-032, RK-034). Then the core searches a path
    /// without this zone as a target. `None` if there is none.
    ///
    /// @relation(RK-032, RK-034, scope=function)
    pub(in crate::route) fn land(
        &mut self,
        job: &NetJob,
        source: usize,
        found: (Vec<(Pt, usize)>, usize),
    ) -> Option<(Vec<(Pt, usize)>, usize)> {
        let mut found = found;
        let mut skip = Vec::new();
        // A net rarely has more than a few zones within reach.
        for _ in 0..4 {
            let Some(area) = self.choked(job.rules, &job.parts, &found.0) else {
                return Some(found);
            };
            skip.push(area);
            let next = self.connect(job.rules, &job.parts, source, &skip).ok()?;
            // The new path must not split a foreign zone either.
            found = self.spare(job, source, next, &skip);
        }
        self.choked(job.rules, &job.parts, &found.0)
            .is_none()
            .then_some(found)
    }

    /// If the path ends in an island of the own net, the pads of the
    /// connected group are attached to it from now on (RK-034).
    ///
    /// @relation(RK-034, scope=function)
    pub(in crate::route) fn attach_islands(
        &mut self,
        rules: NetRules,
        path: &[(Pt, usize)],
        pads: &[usize],
    ) {
        for &(at, layer) in path.first().into_iter().chain(path.last()) {
            let spot = BBox { min: at, max: at }.expanded(rules.width(layer) / 2);
            for island in self.own_islands_at(rules.net, at, layer) {
                island.attach(pads, spot);
            }
        }
    }

    /// Records at the islands what the laid path cuts off from them.
    pub(in crate::route) fn mark_islands(&mut self, rules: NetRules, path: &[(Pt, usize)]) {
        for i in 0..self.zones.islands.len() {
            let copper = self.path_copper(rules, path, i);
            if !copper.is_empty() {
                self.zones.islands[i].add(&copper);
            }
        }
    }

    /// Groups the copper of the net. If the run has cut off pads from an
    /// island of the net, the island connects only what is attached to its
    /// main part: the pads cut off are open again, and the core connects them
    /// with a track (RK-034).
    ///
    /// @relation(RK-034, scope=function)
    pub(in crate::route) fn group_cut(
        &self,
        net: u32,
        mini: &Board,
        items: Vec<connectivity::CopperItem>,
    ) -> NetCopper {
        let cut: Vec<&ZoneIsland> = self
            .zones
            .islands
            .iter()
            .zip(&self.zones.rules)
            .filter(|(island, rule)| rule.0 == net && !island.cut.is_empty())
            .map(|(island, _)| island)
            .collect();
        if cut.is_empty() {
            return connectivity::group(items);
        }
        let island_of = |item: &connectivity::CopperItem| {
            cut.iter()
                .copied()
                .find(|island| self.is_island(mini, item, island))
        };
        let (zone_items, rest): (Vec<_>, Vec<_>) = items
            .into_iter()
            .partition(|item| island_of(item).is_some());
        let mut copper = connectivity::group(rest);
        for zone_item in zone_items {
            let island = island_of(&zone_item).expect("just checked");
            // An end in the main part of the island connects with it. As with
            // the connection to a zone, the end has to lie in the copper with
            // its whole width.
            let lands = |at: Pt, r: i64| {
                island.polygon.holds_disc(at, (r - FIT_SLACK).max(0))
                    && !island.isolated_now(BBox { min: at, max: at }.expanded(r))
            };
            let mut merge: BTreeSet<usize> = BTreeSet::new();
            for (item, &group) in copper.items.iter().zip(&copper.group) {
                let joined = match item.source {
                    CopperSource::Pad(i) => island.pads.contains(&i) && !island.cut.contains(&i),
                    CopperSource::Track(i) => {
                        let track = &mini.tracks[i];
                        item.touches(&zone_item)
                            && [track.start, track.end]
                                .into_iter()
                                .any(|at| lands(at, track.width / 2))
                    }
                    CopperSource::Via(i) => {
                        let via = &mini.vias[i];
                        item.touches(&zone_item) && lands(via.position, via.diameter / 2)
                    }
                    // Other copper of the net that touches the island: a
                    // further zone or graphics on copper.
                    CopperSource::Zone(_) | CopperSource::Graphic(_) => item.touches(&zone_item),
                };
                if joined {
                    merge.insert(group);
                }
            }
            let id = merge
                .first()
                .copied()
                .unwrap_or_else(|| copper.group.iter().max().map_or(0, |max| max + 1));
            for group in &mut copper.group {
                if merge.contains(group) {
                    *group = id;
                }
            }
            copper.items.push(zone_item);
            copper.group.push(id);
        }
        copper
    }

    /// Is the item the island `island`? The zone has to be the same: two zones
    /// can have islands with the same outline.
    fn is_island(
        &self,
        mini: &Board,
        item: &connectivity::CopperItem,
        island: &ZoneIsland,
    ) -> bool {
        let CopperSource::Zone(zone) = item.source else {
            return false;
        };
        mini.zones[zone].id == self.board.zones[island.zone].id
            && item.island().is_some_and(|(layer, polygon)| {
                layer == island.layer && polygon.outline() == island.polygon.outline()
            })
    }

    /// Pads of the net that are connected, in the result of the run, with the
    /// most pads of the island: through the island itself or through tracks.
    pub(in crate::route) fn joined_to(&self, net: u32, island: &ZoneIsland) -> BTreeSet<usize> {
        let name = &self.names[net as usize];
        let mut mini = self.remaining(Some(net), false);
        for (i, track) in self.result.tracks.iter().enumerate() {
            if &track.net == name {
                mini.tracks.push(board_track(i, track));
            }
        }
        for (i, via) in self.result.vias.iter().enumerate() {
            if &via.net == name {
                mini.vias.push(board_via(i, via));
            }
        }
        let Some(items) = connectivity::collect(&mini)
            .ok()
            .and_then(|mut copper| copper.remove(name))
        else {
            return BTreeSet::new();
        };
        let copper = self.group_cut(net, &mini, items);
        // The main part is the group with the most pads of the island.
        let own_group = copper
            .items
            .iter()
            .zip(&copper.group)
            .find_map(|(item, group)| self.is_island(&mini, item, island).then_some(*group));
        let mut count: BTreeMap<usize, usize> = BTreeMap::new();
        for (item, &group) in copper.items.iter().zip(&copper.group) {
            if matches!(item.source, CopperSource::Pad(i) if island.pads.contains(&i)) {
                *count.entry(group).or_default() += 1;
            }
        }
        let most = count.values().copied().max().unwrap_or(0);
        let mut largest = count.iter().filter(|&(_, &pads)| pads == most);
        let main = match (largest.next(), largest.next()) {
            (Some((&group, _)), None) => group,
            // Parts of equal size: if none is attached to the island, there
            // is no main part.
            _ => match own_group.filter(|group| count.get(group) == Some(&most)) {
                Some(group) => group,
                None => return BTreeSet::new(),
            },
        };
        copper
            .items
            .iter()
            .zip(&copper.group)
            .filter(|(_, group)| **group == main)
            .filter_map(|(item, _)| match item.source {
                CopperSource::Pad(i) => Some(i),
                _ => None,
            })
            .collect()
    }

    /// Takes the copper of a path out of the zones that have recorded it.
    pub(in crate::route) fn unmark_islands(&mut self, path: &[(Pt, usize)]) {
        let pieces: Vec<(Pt, Pt)> = path
            .windows(2)
            .map(|pair| {
                (
                    pair[0].0,
                    if pair[0].1 == pair[1].1 {
                        pair[1].0
                    } else {
                        pair[0].0
                    },
                )
            })
            .collect();
        for island in &mut self.zones.islands {
            island.remove_all(&pieces);
        }
    }
}
