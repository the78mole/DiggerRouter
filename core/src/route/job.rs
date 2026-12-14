//! Ein Netz in Arbeit (`Job`): seine Gruppen und was der Lauf für es
//! verlegt hat.
//!
//! @relation(RTE-002, scope=file)

use super::anchors::{Component, Stuck};
use super::cost::Params;
use super::options::PadRef;
use super::search::Anchor;
use super::MAX_TRIES;
use crate::connectivity;
use crate::geom::Pt;
use crate::model::Board;
use std::collections::BTreeMap;

pub(super) fn pad_ref(board: &Board, index: usize) -> PadRef {
    let pad = &board.pads[index];
    PadRef {
        pad: pad.id.clone(),
        component: pad.component.clone(),
        pin: pad.number.clone(),
    }
}

/// Ein Netz, das zu routen ist, mit seinem Stand.
pub(super) struct Job {
    pub(super) name: String,
    pub(super) params: Params,
    pub(super) parts: Vec<Component>,
    pub(super) tracks: usize,
    pub(super) vias: usize,
    /// Die Netzklasse hat Vorrang (RK-042).
    ///
    /// @relation(RK-042, scope=function)
    pub(super) priority: bool,
    /// Die Netzklasse ist ausgeschlossen (RK-043).
    ///
    /// @relation(RK-043, scope=function)
    pub(super) excluded: bool,
    /// Das Kupfer des Netzes, das schon auf der Platine liegt.
    pub(super) copper: Vec<connectivity::Item>,
    /// Die Gruppen vor der ersten Verbindung, mit den Stummeln.
    pub(super) base: Vec<Component>,
    /// Die Verbindungen, die der Kern gelegt hat.
    pub(super) laid: Vec<Laid>,
    /// Das Schieben hat Kupfer des Netzes verlegt: `base` und `laid`
    /// stimmen nicht mehr.
    pub(super) shoved: bool,
}

/// Eine Verbindung, die der Kern gelegt hat, mit dem, was sie im Lauf
/// belegt: Hindernisse, Leiterbahnen und Vias, je von und bis.
pub(super) struct Laid {
    pub(super) path: Vec<(Pt, usize)>,
    pub(super) anchors: Vec<Anchor>,
    pub(super) tracks: (usize, usize),
    pub(super) vias: (usize, usize),
    /// Die Nachoptimierung hat sie durch eine bessere ersetzt.
    pub(super) dead: bool,
    /// Ihr Stück unter den Hindernissen.
    pub(super) unit: usize,
}

/// Die Gruppen des Netzes, wenn die Verbindung `without` fehlt. `None`,
/// wenn dann Kupfer ohne jeden Endpunkt übrig bliebe.
pub(super) fn regroup(job: &Job, without: usize) -> Option<Vec<Component>> {
    let base = job.base.len();
    let alive: Vec<usize> = (0..job.laid.len())
        .filter(|&j| j != without && !job.laid[j].dead)
        .collect();
    let mut root: Vec<usize> = (0..base + alive.len()).collect();
    fn find(root: &mut [usize], mut i: usize) -> usize {
        while root[i] != i {
            root[i] = root[root[i]];
            i = root[i];
        }
        i
    }
    for (n, &j) in alive.iter().enumerate() {
        let path = &job.laid[j].path;
        for &(at, layer) in [path[0], path[path.len() - 1]].iter() {
            let bit = 1u32 << layer;
            let on = |anchors: &[Anchor]| anchors.iter().any(|a| a.at == at && a.layers & bit != 0);
            let owner = job
                .base
                .iter()
                .position(|c| {
                    on(&c.anchors)
                        || c.areas
                            .iter()
                            .any(|a| a.layer == layer && a.holds(at, job.params.width(layer) / 2))
                })
                .or_else(|| {
                    alive
                        .iter()
                        .position(|&m| m != j && on(&job.laid[m].anchors))
                        .map(|m| base + m)
                });
            if let Some(owner) = owner {
                let (a, b) = (find(&mut root, base + n), find(&mut root, owner));
                // Die kleinere Nummer gewinnt: So steht eine Gruppe mit
                // Kupfer der Platine unter einer Nummer von ihm.
                root[a.max(b)] = a.min(b);
            }
        }
    }
    let mut groups: BTreeMap<usize, Component> = BTreeMap::new();
    for (i, part) in job.base.iter().enumerate() {
        let group = find(&mut root, i);
        match groups.get_mut(&group) {
            Some(merged) => {
                merged.anchors.extend(part.anchors.iter().copied());
                merged.pads.extend(part.pads.iter().copied());
                merged.areas.extend(part.areas.iter().cloned());
                merged.items += part.items;
            }
            None => {
                groups.insert(
                    group,
                    Component {
                        stuck: None,
                        tries: 0,
                        shove_failed: None,
                        skip: false,
                        lone: None,
                        ..part.clone()
                    },
                );
            }
        }
    }
    for (n, &j) in alive.iter().enumerate() {
        let group = find(&mut root, base + n);
        let merged = groups.get_mut(&group)?;
        merged.anchors.extend(job.laid[j].anchors.iter().copied());
    }
    Some(groups.into_values().collect())
}

impl Job {
    /// Alle Endpunkte hängen zusammen. Flächen ohne Endpunkt zählen nicht.
    pub(super) fn complete(&self) -> bool {
        self.parts.iter().filter(|c| !c.pads.is_empty()).count() <= 1
    }

    /// Die Gruppe, die als nächste einen Anschluss suchen soll.
    ///
    /// Eine Gruppe, deren eigene Suche alle Wege geprüft hat, ist auch von
    /// außen nicht zu erreichen. Sind alle anderen Gruppen so, lohnt die
    /// Suche von dieser aus nicht.
    pub(super) fn next(&self) -> Option<usize> {
        let reachable = |c: &Component| c.stuck != Some(Stuck::Blocked);
        let count = self.parts.iter().filter(|c| reachable(c)).count();
        // Kleine Gruppen suchen zuerst, Gruppen mit einer Fläche zuletzt:
        // Von einem Pad aus ist die Fläche des Netzes ein nahes Ziel, von
        // der Fläche aus wäre das Pad nur über die Pads der Fläche zu finden.
        self.parts
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                !c.pads.is_empty()
                    && !c.anchors.is_empty()
                    && !c.skip
                    && c.tries < MAX_TRIES
                    && count > usize::from(reachable(c))
            })
            .min_by_key(|&(i, c)| (!c.areas.is_empty(), c.pads.len(), i))
            .map(|(i, _)| i)
    }

    /// Es gibt eine Gruppe, die der Kern noch versuchen darf.
    pub(super) fn open(&self) -> bool {
        !self.excluded && !self.complete() && self.next().is_some()
    }

    /// Die Nachoptimierung kann etwas tun: Besser wird eine Verbindung nur,
    /// wo nach ihr Kupfer des Netzes dazukam. An Flächen des eigenen Netzes
    /// hängt mehr, als sich dabei zurücknehmen ließe.
    pub(super) fn improvable(&self) -> bool {
        !self.shoved
            && self.laid.iter().filter(|laid| !laid.dead).count() >= 2
            && self.base.iter().all(|c| c.areas.is_empty())
    }

    /// Mindestens eine offene Verbindung ist nicht als unmöglich erkannt.
    pub(super) fn search_limit(&self) -> bool {
        let unproven = self
            .parts
            .iter()
            .filter(|c| !c.pads.is_empty() && c.stuck != Some(Stuck::Blocked))
            .count();
        !self.complete() && unproven > 1
    }

    /// Summe der kürzesten Luftlinien jeder Gruppe zu einer anderen.
    pub(super) fn gap(&self, board: &Board) -> u64 {
        let at = |&i: &usize| board.pads[i].position;
        self.parts
            .iter()
            .enumerate()
            .map(|(i, part)| {
                self.parts
                    .iter()
                    .enumerate()
                    .filter(|&(j, _)| j != i)
                    .flat_map(|(_, other)| other.pads.iter().map(at))
                    .flat_map(|b| part.pads.iter().map(move |a| at(a).dist(b) as u64))
                    .min()
                    .unwrap_or(0)
            })
            .sum()
    }
}
