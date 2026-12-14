//! Der Stand eines Laufs (`Router`) und das Verbinden der Gruppen eines
//! Netzes. Die einzelnen Schritte liegen in den Untermodulen.
//!
//! @relation(RTE-001, RTE-002, scope=file)

mod connect;
mod dissolve;
mod improve;
mod islands;
mod shove;
mod stubs;

use super::anchors::{components, without_planes, Component, Stuck};
use super::cost::{Params, Tune};
use super::job::{pad_ref, Job, Laid};
use super::options::{End, Level, NetReport, OpenConnection, RouteResult};
use super::setup::Layers;
use super::sweep::sweep_net;
use super::world::{Origin, World};
use super::{via_heights, DIRS};
use crate::connectivity::{self, ModelError};
use crate::geom::Pt;
use crate::model::Board;
use crate::planes::Plane;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// So weit muss eine Leiterbahn von einem Anschlusspunkt aus frei laufen
/// können, damit die Richtung als Austritt zählt (RK-051): in Vielfachen
/// von Breite plus Abstand.
///
/// @relation(RK-051, scope=function)
const EXIT_REACH: i64 = 3;

/// Mehr freie Austritte unterscheidet die Reihenfolge nicht (RK-051).
///
/// @relation(RK-051, scope=function)
const MAX_EXITS: u32 = 8;

pub(super) struct Router<'a> {
    pub(super) board: &'a Board,
    pub(super) world: World,
    pub(super) result: RouteResult,
    pub(super) cancel: &'a AtomicBool,
    pub(super) deadline: Option<Instant>,
    /// Inseln, die neues Kupfer zerteilen kann (RK-034).
    ///
    /// @relation(RK-034, scope=function)
    pub(super) planes: Vec<Plane>,
    /// Netz und Abstand je Insel.
    pub(super) plane_rules: Vec<(u32, i64)>,
    /// Kosten der Suche. Die zweite Fassung lässt auch die Lagen zu, die zu
    /// meiden sind, und kommt erst zum Zug, wenn die erste nichts findet
    /// (RTE-021).
    ///
    /// @relation(RTE-021, scope=function)
    pub(super) tune: Tune,
    pub(super) relaxed: Option<Tune>,
    /// Der Kern darf Vias setzen (RK-024).
    ///
    /// @relation(RK-024, scope=function)
    pub(super) vias: bool,
    /// In der Nachoptimierung: Mehr darf eine Verbindung in der Suche
    /// nicht kosten, und ob sie Vias setzen darf.
    pub(super) ceiling: Option<(u64, bool)>,
    /// Eingriffstiefe und größte Länge der Kette beim Schieben (RK-054).
    ///
    /// @relation(RK-054, scope=function)
    pub(super) level: Level,
    pub(super) shove_depth: u32,
    pub(super) shove_locked: bool,
    /// Wie viele Netze gerade füreinander weichen.
    pub(super) depth: u32,
    /// Während eines Schiebens: die Nummer des ersten Stücks, das dabei
    /// entstanden ist.
    pub(super) txn: Option<usize>,
    /// Herausgenommene Stücke in ihrer Reihenfolge.
    pub(super) taken: Vec<usize>,
    /// Netze, deren Kupfer verschoben wurde: im ganzen Lauf, und seit ihre
    /// Gruppen zuletzt neu bestimmt wurden.
    pub(super) moved: BTreeSet<u32>,
    pub(super) touched: BTreeSet<u32>,
    /// Abgetrennte Pads je Insel beim letzten `refresh` und die Netze,
    /// deren Gruppen sich dadurch geändert haben.
    pub(super) cut_seen: Vec<BTreeSet<usize>>,
    pub(super) cut_nets: BTreeSet<u32>,
    /// Netze, deren Kupfer aufgelöst wurde und die neu zu routen sind.
    pub(super) dissolved: BTreeSet<u32>,
    /// Wie oft ein Netz das Kupfer eines anderen aufgelöst hat (RK-053).
    ///
    /// @relation(RK-053, scope=function)
    pub(super) ripped: BTreeMap<(u32, u32), u32>,
    /// In diesem Durchgang darf der Kern noch auflösen.
    pub(super) may_dissolve: bool,
    /// Kosten, ein Stück eines Netzes mit Vorrang aufzulösen (RK-042).
    ///
    /// @relation(RK-042, scope=function)
    pub(super) priority_rip_cost: u64,
    /// Name und Vorgaben je Netz.
    pub(super) names: Vec<String>,
    pub(super) net_params: Vec<Params>,
}

/// Zahl der Gruppen mit Endpunkten.
fn ends(parts: &[Component]) -> usize {
    parts.iter().filter(|c| !c.pads.is_empty()).count()
}

impl Router<'_> {
    /// Sucht einen Weg von `source` zu einer der anderen Gruppen. Liefert den
    /// Weg und die Gruppe, die er erreicht.
    /// Warum der Lauf jetzt enden soll, wenn er es soll.
    pub(super) fn stop(&self) -> Option<End> {
        if self.cancel.load(Ordering::Relaxed) {
            Some(End::Cancelled)
        } else if self.deadline.is_some_and(|d| Instant::now() >= d) {
            Some(End::TimeLimit)
        } else {
            None
        }
    }

    /// Entfernt vom Kern gelegtes Kupfer, das nichts verbindet (RK-025,
    /// RK-058), siehe `sweep_net`.
    ///
    /// @relation(RK-025, RK-058, scope=function)
    pub(super) fn sweep(&mut self, jobs: &mut [Job]) {
        for job in jobs.iter_mut() {
            if job.tracks + job.vias == 0 {
                continue;
            }
            let swept = sweep_net(self.board, &job.copper, &job.name, &mut self.result);
            job.tracks -= swept.tracks;
            job.vias -= swept.vias;
            // Auch die Flächen vergessen das Kupfer, sonst meldeten sie
            // Pads als abgetrennt, die es nicht sind.
            let vias: Vec<(Pt, Pt)> = swept.cleared_vias.iter().map(|&at| (at, at)).collect();
            for plane in &mut self.planes {
                for &(a, b) in &swept.cleared {
                    plane.remove_within(a, b);
                }
                plane.remove_all(&vias);
            }
        }
    }

    /// Zahl der freien Austritte der engsten Gruppe des Netzes (RK-051):
    /// Von jedem Anschlusspunkt aus zählt jede Lage und jede Richtung, in
    /// der eine Leiterbahn des Netzes ein Stück weit frei laufen kann. Wo
    /// wenig frei ist, gibt es wenige Ausweichmöglichkeiten.
    ///
    /// Gruppen mit einer Kupferfläche zählen nicht: Die Fläche ist von
    /// überall zu erreichen.
    ///
    /// @relation(RK-051, scope=function)
    pub(super) fn exits(&self, job: &Job) -> u32 {
        let p = job.params;
        let reach = |layers: u32| EXIT_REACH * (p.widest(layers) + p.clearance);
        let open = self.tune.open();
        job.parts
            .iter()
            .filter(|part| !part.pads.is_empty() && part.areas.is_empty())
            .map(|part| {
                let mut free = 0;
                for anchor in &part.anchors {
                    let layers = anchor.layers & open;
                    for layer in (0..32).filter(|l| layers >> l & 1 != 0) {
                        let reach = reach(1 << layer);
                        for (k, &(dx, dy)) in DIRS.iter().enumerate() {
                            let to = Pt::new(anchor.at.x + dx * reach, anchor.at.y + dy * reach);
                            if anchor.dirs >> k & 1 != 0
                                && !self.world.track_blocked(&p, layer, anchor.at, to)
                            {
                                free += 1;
                            }
                        }
                    }
                    if free >= MAX_EXITS {
                        break;
                    }
                }
                free.min(MAX_EXITS)
            })
            .min()
            .unwrap_or(MAX_EXITS)
    }

    /// Verbindet die Gruppen des Netzes, soweit es in diesem Durchgang geht.
    /// Endet vorzeitig, wenn der Lauf enden soll.
    pub(super) fn route_job(&mut self, job: &mut Job) {
        while !job.complete() && self.stop().is_none() {
            let Some(source) = job.next() else {
                break;
            };
            match self.connect(job.params, &job.parts, source, &[]) {
                Ok(found) => {
                    let found = self.spare(job, source, found, &[]);
                    let Some((path, reached)) = self.land(job, source, found) else {
                        let part = &mut job.parts[source];
                        part.stuck = Some(Stuck::Blocked);
                        part.tries += 1;
                        part.skip = true;
                        continue;
                    };
                    self.commit(job, source, &path, reached);
                }
                // Die Suche ist nicht zu Ende gekommen: kein Fehlschlag.
                Err(Stuck::Stopped) => break,
                Err(stuck) => {
                    // Fremdes Kupfer beiseite schieben, wenn das erlaubt ist.
                    // Hat sich seit dem letzten Versuch nichts geändert,
                    // scheiterte es wieder.
                    let state = (self.world.obstacles.len(), self.taken.len());
                    if job.parts[source].shove_failed != Some(state) && self.shove(job, source) {
                        continue;
                    }
                    // Reicht das nicht, darf fremdes Kupfer ganz weichen.
                    if self.dissolve(job, source) {
                        continue;
                    }
                    if self.stop().is_some() {
                        break;
                    }
                    let part = &mut job.parts[source];
                    part.shove_failed = Some(state);
                    part.stuck = Some(stuck);
                    part.tries += 1;
                    part.skip = true;
                }
            }
        }
    }

    /// Trägt den gefundenen Weg ein und fasst die beiden Gruppen zusammen.
    fn commit(&mut self, job: &mut Job, source: usize, path: &[(Pt, usize)], reached: usize) {
        self.mark_planes(job.params, path);
        let before = (
            self.world.obstacles.len(),
            self.result.tracks.len(),
            self.result.vias.len(),
        );
        let (anchors, t, v, unit) = self.lay(&job.name, job.params, path);
        job.tracks += t;
        job.vias += v;
        job.laid.push(Laid {
            anchors: anchors.clone(),
            tracks: (before.1, self.result.tracks.len()),
            vias: (before.2, self.result.vias.len()),
            dead: false,
            unit,
            path: path.to_vec(),
        });
        let other = job.parts.remove(reached);
        let source = if reached < source { source - 1 } else { source };
        let merged = &mut job.parts[source];
        merged.anchors.extend(other.anchors);
        merged.anchors.extend(anchors);
        merged.pads.extend(other.pads);
        merged.areas.extend(other.areas);
        let pads = merged.pads.clone();
        self.attach_planes(job.params, path, &pads);
        // Die Gruppe ist eine andere geworden: Frühere
        // Fehlschläge zählen für sie nicht mehr.
        merged.stuck = None;
        merged.tries = 0;
    }

    /// Die Platine ohne das Kupfer, das beim Schieben gewichen ist. Mit
    /// `new` kommt dazu, was der Kern gelegt hat. Mit `net` bleibt nur das
    /// Kupfer dieses Netzes, die Pads bleiben alle: Ihre Nummern gelten weiter.
    pub(super) fn remaining(&self, net: Option<u32>, new: bool) -> Board {
        let name = net.map(|net| self.names[net as usize].as_str());
        let keep = |other: &str| name.is_none_or(|name| name == other);
        let board = self.board;
        let units = &self.world.units;
        let gone = |unit: usize| units.get(unit).is_some_and(|unit| unit.gone.is_some());
        let mut tracks: Vec<crate::model::Track> = board
            .tracks
            .iter()
            .enumerate()
            .filter(|&(i, track)| keep(&track.net) && !gone(i))
            .map(|(_, track)| track.clone())
            .collect();
        let mut vias: Vec<crate::model::Via> = board
            .vias
            .iter()
            .enumerate()
            .filter(|&(i, via)| keep(&via.net) && !gone(board.tracks.len() + i))
            .map(|(_, via)| via.clone())
            .collect();
        if new {
            for unit in units {
                let Origin::New { tracks: t, vias: v } = unit.origin else {
                    continue;
                };
                if unit.gone.is_some() || net.is_some_and(|net| net != unit.net) {
                    continue;
                }
                for i in t.0..t.1 {
                    let track = &self.result.tracks[i];
                    tracks.push(crate::model::Track {
                        id: format!("new-track-{i}"),
                        net: track.net.clone(),
                        layer: track.layer.clone(),
                        start: track.start,
                        end: track.end,
                        width: track.width,
                        ..Default::default()
                    });
                }
                for i in v.0..v.1 {
                    let via = &self.result.vias[i];
                    vias.push(crate::model::Via {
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
        }
        Board {
            layers: board.layers.clone(),
            rules: board.rules.clone(),
            classes: board.classes.clone(),
            outline: Vec::new(),
            nets: board.nets.clone(),
            components: Vec::new(),
            pads: board.pads.clone(),
            tracks,
            vias,
            zones: board
                .zones
                .iter()
                .filter(|zone| keep(&zone.net))
                .cloned()
                .collect(),
            graphics: board
                .graphics
                .iter()
                .filter(|graphic| keep(&graphic.net))
                .cloned()
                .collect(),
            keepouts: Vec::new(),
        }
    }

    /// Die Gruppen des Netzes nach dem Stand des Laufs.
    fn parts_of(&self, net: u32) -> Vec<Component> {
        self.try_parts_of(net).unwrap_or_default()
    }

    /// Wie `parts_of`, meldet aber, wenn sich der Stand nicht lesen lässt.
    pub(super) fn try_parts_of(&self, net: u32) -> Result<Vec<Component>, ModelError> {
        let mini = self.remaining(Some(net), true);
        let layers = Layers {
            index: mini
                .layers
                .iter()
                .enumerate()
                .map(|(i, l)| (l.name.as_str(), i))
                .collect(),
        };
        let mut copper = connectivity::collect(&mini)?;
        let Some(items) = copper.remove(&self.names[net as usize]) else {
            return Ok(Vec::new());
        };
        let params = self.net_params[net as usize];
        let items = without_planes(items, &params);
        components(
            &mini,
            &self.group_cut(net, &mini, items),
            &layers,
            &self.world,
            params,
        )
    }

    /// Bestimmt die Gruppen der Netze neu, deren Kupfer verschoben wurde.
    pub(super) fn refresh(&mut self, jobs: &mut [Job]) {
        // Trennt neues Kupfer Pads von einer Insel ab oder gibt es sie wieder
        // frei, ändern sich die Gruppen ihres Netzes.
        for (i, plane) in self.planes.iter().enumerate() {
            if self.cut_seen[i] != plane.cut {
                self.cut_seen[i] = plane.cut.clone();
                self.cut_nets.insert(self.plane_rules[i].0);
            }
        }
        for job in jobs {
            if self.cut_nets.remove(&job.params.net) && !self.touched.contains(&job.params.net) {
                job.parts = self.parts_of(job.params.net);
            }
            if self.touched.remove(&job.params.net) {
                job.parts = self.parts_of(job.params.net);
                job.shoved = true;
            }
        }
    }

    /// Die Längenvorgabe des Netzes ist nach dem Stand des Laufs erfüllt
    /// (RTE-031). Ohne Vorgabe gilt sie als erfüllt.
    ///
    /// @relation(RTE-031, scope=function)
    fn length_ok(&self, net: u32) -> bool {
        let name = &self.names[net as usize];
        let Some(spec) = self
            .board
            .nets
            .iter()
            .find(|n| &n.name == name)
            .and_then(|n| n.spec.length.as_ref())
        else {
            return true;
        };
        let mini = self.remaining(Some(net), true);
        // Die Länge kommt vom Kupfer selbst: Ein Bogen zählt mit seinem Weg.
        let length: f64 = connectivity::collect(&mini)
            .ok()
            .and_then(|mut copper| copper.remove(name))
            .unwrap_or_default()
            .iter()
            .map(|item| item.length)
            .sum::<f64>()
            + via_heights(&mini, name) as f64;
        spec.min.is_none_or(|min| length >= min as f64)
            && spec.max.is_none_or(|max| length <= max as f64)
    }

    /// Nimmt aus dem Ergebnis, was der Kern gelegt und wieder
    /// herausgenommen hat.
    pub(super) fn drop_dead(&mut self) {
        let (mut tracks, mut vias) = (Vec::new(), Vec::new());
        for unit in &self.world.units {
            if let (Some(_), Origin::New { tracks: t, vias: v }) = (&unit.gone, unit.origin) {
                tracks.push(t);
                vias.push(v);
            }
        }
        let gone = |ranges: &[(usize, usize)], i: usize| ranges.iter().any(|r| r.0 <= i && i < r.1);
        let mut i = 0;
        self.result.tracks.retain(|_| {
            i += 1;
            !gone(&tracks, i - 1)
        });
        let mut i = 0;
        self.result.vias.retain(|_| {
            i += 1;
            !gone(&vias, i - 1)
        });
    }

    pub(super) fn report(&self, job: &Job) -> NetReport {
        let parts = &job.parts;
        // Jede übrige Gruppe meldet ihre kürzeste Luftlinie zu einer Gruppe davor.
        let mut open = Vec::new();
        for (i, part) in parts.iter().enumerate().skip(1) {
            let pair = part
                .pads
                .iter()
                .flat_map(|&a| {
                    parts[..i]
                        .iter()
                        .flat_map(|c| c.pads.iter())
                        .map(move |&b| (a, b))
                })
                .min_by_key(|&(a, b)| {
                    (
                        self.board.pads[a]
                            .position
                            .dist2(self.board.pads[b].position),
                        a,
                        b,
                    )
                });
            if let Some((a, b)) = pair {
                open.push(OpenConnection {
                    from: pad_ref(self.board, b),
                    to: pad_ref(self.board, a),
                });
            }
        }
        NetReport {
            name: job.name.clone(),
            found: true,
            complete: job.complete(),
            search_limit: job.search_limit(),
            tracks: job.tracks,
            vias: job.vias,
            open,
            excluded: job.excluded,
        }
    }
}
