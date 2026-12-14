//! Kupferflächen: was ein neuer Weg von ihnen abtrennt und wie der Lauf
//! Pads an ihnen anschließt.
//!
//! @relation(RK-034, scope=file)

use super::Router;
use crate::connectivity::{self, NetCopper, Source};
use crate::geom::{BBox, Pt};
use crate::model::Board;
use crate::planes::{Copper, Plane};
use crate::route::anchors::Component;
use crate::route::cost::Params;
use crate::route::job::Job;
use crate::route::oct::area_octs;
use crate::route::world::{Kind, Obstacle};
use crate::route::NO_NET;
use std::collections::{BTreeMap, BTreeSet};

/// Spielraum, mit dem ein Leiterbahnende als ganz im Kupfer einer Fläche
/// liegend gilt.
const FIT_SLACK: i64 = 1_000;

impl Router<'_> {
    /// Das Kupfer des Wegs, das die Insel `i` beim Füllen ausspart.
    fn path_copper(&self, params: Params, path: &[(Pt, usize)], i: usize) -> Vec<Copper> {
        let (net, clearance) = self.plane_rules[i];
        if net == params.net {
            return Vec::new();
        }
        let clearance = clearance.max(params.clearance);
        let plane = &self.planes[i];
        path.windows(2)
            .filter_map(|pair| {
                let ((a, la), (b, lb)) = (pair[0], pair[1]);
                let copper = if la != lb {
                    Copper {
                        a,
                        b: a,
                        r: params.via_diameter / 2 + clearance,
                    }
                } else if la == plane.layer {
                    Copper {
                        a,
                        b,
                        r: params.width(la) / 2 + clearance,
                    }
                } else {
                    return None;
                };
                plane.touched_by(&copper).then_some(copper)
            })
            .collect()
    }

    /// Inseln, von denen der Weg Pads abtrennt, die bisher an ihnen hängen.
    fn cuts(&mut self, params: Params, path: &[(Pt, usize)]) -> Vec<usize> {
        (0..self.planes.len())
            .filter(|&i| {
                let copper = self.path_copper(params, path, i);
                if copper.is_empty() {
                    return false;
                }
                let cut = self.planes[i].cut_with(&copper);
                !cut.is_subset(&self.planes[i].cut)
            })
            .collect()
    }

    /// Zerteilt der gefundene Weg eine fremde Kupferfläche, sucht einen
    /// zweiten, der ihre Lage meidet (RK-034). Gibt es keinen, bleibt es
    /// beim ersten: Die Verbindung geht vor, die Insel wird gemeldet.
    ///
    /// @relation(RK-034, scope=function)
    pub(in crate::route) fn spare(
        &mut self,
        job: &Job,
        source: usize,
        found: (Vec<(Pt, usize)>, usize),
        skip: &[(usize, BBox)],
    ) -> (Vec<(Pt, usize)>, usize) {
        let hit = self.cuts(job.params, &found.0);
        if hit.is_empty() {
            return found;
        }
        let mark = self.world.obstacles.len();
        let mut octs = Vec::new();
        for &i in &hit {
            octs.clear();
            area_octs(&self.planes[i].polygon.outline(), &mut octs);
            let layers = 1 << self.planes[i].layer;
            for &oct in &octs {
                self.world.add(Obstacle {
                    oct,
                    layers,
                    net: NO_NET,
                    own: 0,
                    kind: Kind::Keepout {
                        tracks: true,
                        vias: false,
                    },
                });
            }
        }
        let second = self.connect(job.params, &job.parts, source, skip);
        self.world.truncate(mark);
        match second {
            Ok(second) if self.cuts(job.params, &second.0).is_empty() => second,
            _ => found,
        }
    }

    /// Die Insel des eigenen Netzes, in der der Weg endet, wenn schon
    /// gelegtes Kupfer diese Stelle vom Rest der Insel trennt: Lage und
    /// umschließendes Rechteck.
    fn choked(
        &mut self,
        params: Params,
        parts: &[Component],
        path: &[(Pt, usize)],
    ) -> Option<(usize, BBox)> {
        for &(at, layer) in path.first().into_iter().chain(path.last()) {
            // Ein Ende an Kupfer einer Gruppe schließt an dieses Kupfer an,
            // nicht an die Insel um es herum.
            let copper = parts.iter().any(|part| {
                part.anchors
                    .iter()
                    .any(|anchor| anchor.at == at && anchor.layers & (1 << layer) != 0)
            });
            if copper {
                continue;
            }
            let r = params.width(layer) / 2;
            for i in 0..self.planes.len() {
                let plane = &mut self.planes[i];
                if self.plane_rules[i].0 == params.net
                    && plane.layer == layer
                    && plane.polygon.contains(at)
                    && plane.isolated(BBox { min: at, max: at }.expanded(r))
                {
                    return Some((layer, plane.polygon.bbox()));
                }
            }
        }
        None
    }

    /// Endet der Weg in einem abgeschnürten Stück einer Fläche, wäre das
    /// Netz nach dem Füllen nicht verbunden (RK-032, RK-034). Dann sucht der
    /// Kern einen Weg ohne diese Fläche als Ziel. `None`, wenn es keinen gibt.
    ///
    /// @relation(RK-032, RK-034, scope=function)
    pub(in crate::route) fn land(
        &mut self,
        job: &Job,
        source: usize,
        found: (Vec<(Pt, usize)>, usize),
    ) -> Option<(Vec<(Pt, usize)>, usize)> {
        let mut found = found;
        let mut skip = Vec::new();
        // Mehr als ein paar Flächen hat ein Netz selten in Reichweite.
        for _ in 0..4 {
            let Some(area) = self.choked(job.params, &job.parts, &found.0) else {
                return Some(found);
            };
            skip.push(area);
            let next = self.connect(job.params, &job.parts, source, &skip).ok()?;
            // Auch der neue Weg darf keine fremde Fläche zerteilen.
            found = self.spare(job, source, next, &skip);
        }
        self.choked(job.params, &job.parts, &found.0)
            .is_none()
            .then_some(found)
    }

    /// Endet der Weg in einer Insel des eigenen Netzes, hängen die Pads
    /// der verbundenen Gruppe von nun an an ihr (RK-034).
    ///
    /// @relation(RK-034, scope=function)
    pub(in crate::route) fn attach_planes(
        &mut self,
        params: Params,
        path: &[(Pt, usize)],
        pads: &[usize],
    ) {
        for &(at, layer) in path.first().into_iter().chain(path.last()) {
            let r = params.width(layer) / 2;
            for i in 0..self.planes.len() {
                let plane = &mut self.planes[i];
                if self.plane_rules[i].0 == params.net
                    && plane.layer == layer
                    && plane.polygon.contains(at)
                {
                    plane.attach(pads, BBox { min: at, max: at }.expanded(r));
                }
            }
        }
    }

    /// Merkt sich an den Inseln, was der gelegte Weg von ihnen abtrennt.
    pub(in crate::route) fn mark_planes(&mut self, params: Params, path: &[(Pt, usize)]) {
        for i in 0..self.planes.len() {
            let copper = self.path_copper(params, path, i);
            if !copper.is_empty() {
                self.planes[i].add(&copper);
            }
        }
    }

    /// Gruppiert das Kupfer des Netzes. Hat der Lauf Pads von einer Insel
    /// des Netzes abgetrennt, verbindet die Insel nur noch, was an ihrem
    /// Hauptteil hängt: Die abgetrennten Pads sind wieder offen, und der Kern
    /// schließt sie mit einer Leiterbahn an (RK-034).
    ///
    /// @relation(RK-034, scope=function)
    pub(in crate::route) fn group_cut(
        &self,
        net: u32,
        mini: &Board,
        items: Vec<connectivity::Item>,
    ) -> NetCopper {
        let cut: Vec<&Plane> = self
            .planes
            .iter()
            .zip(&self.plane_rules)
            .filter(|(plane, rule)| rule.0 == net && !plane.cut.is_empty())
            .map(|(plane, _)| plane)
            .collect();
        if cut.is_empty() {
            return connectivity::group(items);
        }
        let plane_of = |item: &connectivity::Item| {
            cut.iter()
                .copied()
                .find(|plane| self.is_island(mini, item, plane))
        };
        let (islands, rest): (Vec<_>, Vec<_>) =
            items.into_iter().partition(|item| plane_of(item).is_some());
        let mut copper = connectivity::group(rest);
        for island in islands {
            let plane = plane_of(&island).expect("eben geprüft");
            // Ein Ende im Hauptteil der Insel verbindet mit ihr.
            // Wie beim Anschluss an eine Fläche muss das Ende mit seiner
            // ganzen Breite im Kupfer liegen.
            let lands = |at: Pt, r: i64| {
                plane.polygon.holds_disc(at, (r - FIT_SLACK).max(0))
                    && !plane.isolated_now(BBox { min: at, max: at }.expanded(r))
            };
            let mut merge: BTreeSet<usize> = BTreeSet::new();
            for (item, &group) in copper.items.iter().zip(&copper.group) {
                let joined = match item.source {
                    Source::Pad(i) => plane.pads.contains(&i) && !plane.cut.contains(&i),
                    Source::Track(i) => {
                        let track = &mini.tracks[i];
                        item.touches(&island)
                            && [track.start, track.end]
                                .into_iter()
                                .any(|at| lands(at, track.width / 2))
                    }
                    Source::Via(i) => {
                        let via = &mini.vias[i];
                        item.touches(&island) && lands(via.position, via.diameter / 2)
                    }
                    // Anderes Kupfer des Netzes, das die Insel berührt:
                    // eine weitere Fläche oder Grafik auf Kupfer.
                    Source::Zone(_) | Source::Graphic(_) => item.touches(&island),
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
            copper.items.push(island);
            copper.group.push(id);
        }
        copper
    }

    /// Ist das Element die Insel `plane`? Die Fläche muss dieselbe sein:
    /// Zwei Flächen können Inseln mit gleichem Umriss haben.
    fn is_island(&self, mini: &Board, item: &connectivity::Item, plane: &Plane) -> bool {
        let Source::Zone(zone) = item.source else {
            return false;
        };
        mini.zones[zone].id == self.board.zones[plane.zone].id
            && item.island().is_some_and(|(layer, polygon)| {
                layer == plane.layer && polygon.outline() == plane.polygon.outline()
            })
    }

    /// Pads des Netzes, die im Ergebnis des Laufs mit den meisten Pads der
    /// Insel verbunden sind: über die Insel selbst oder über Leiterbahnen.
    pub(in crate::route) fn joined_to(&self, net: u32, plane: &Plane) -> BTreeSet<usize> {
        let name = &self.names[net as usize];
        let mut mini = self.remaining(Some(net), false);
        for (i, track) in self.result.tracks.iter().enumerate() {
            if &track.net == name {
                mini.tracks.push(crate::model::Track {
                    id: format!("new-track-{i}"),
                    net: track.net.clone(),
                    layer: track.layer.clone(),
                    start: track.start,
                    end: track.end,
                    width: track.width,
                    ..Default::default()
                });
            }
        }
        for (i, via) in self.result.vias.iter().enumerate() {
            if &via.net == name {
                mini.vias.push(crate::model::Via {
                    id: format!("new-via-{i}"),
                    net: via.net.clone(),
                    position: via.position,
                    diameter: via.diameter,
                    drill: via.drill,
                    layers: via.layers.clone(),
                    locked: false,
                });
            }
        }
        let Some(items) = connectivity::collect(&mini)
            .ok()
            .and_then(|mut copper| copper.remove(name))
        else {
            return BTreeSet::new();
        };
        let copper = self.group_cut(net, &mini, items);
        // Hauptteil ist die Gruppe mit den meisten Pads der Insel.
        let island = copper
            .items
            .iter()
            .zip(&copper.group)
            .find_map(|(item, group)| self.is_island(&mini, item, plane).then_some(*group));
        let mut count: BTreeMap<usize, usize> = BTreeMap::new();
        for (item, &group) in copper.items.iter().zip(&copper.group) {
            if matches!(item.source, Source::Pad(i) if plane.pads.contains(&i)) {
                *count.entry(group).or_default() += 1;
            }
        }
        let most = count.values().copied().max().unwrap_or(0);
        let mut largest = count.iter().filter(|&(_, &pads)| pads == most);
        let main = match (largest.next(), largest.next()) {
            (Some((&group, _)), None) => group,
            // Gleich große Teile: Hängt keiner an der Insel, gibt es keinen
            // Hauptteil.
            _ => match island.filter(|group| count.get(group) == Some(&most)) {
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
                Source::Pad(i) => Some(i),
                _ => None,
            })
            .collect()
    }

    /// Nimmt das Kupfer eines Wegs aus den Flächen, die es sich gemerkt haben.
    pub(in crate::route) fn unmark_planes(&mut self, path: &[(Pt, usize)]) {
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
        for plane in &mut self.planes {
            plane.remove_all(&pieces);
        }
    }
}
