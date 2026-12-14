//! Aufräumen: entfernt Kupfer eines Netzes, das nichts verbindet.
//!
//! @relation(RK-058, scope=file)

use super::options::RouteResult;
use crate::connectivity;
use crate::geom::{point_near_segment, Pt};
use crate::model::Board;

/// Was `sweep_net` entfernt hat.
pub(super) struct Swept {
    pub(super) tracks: usize,
    pub(super) vias: usize,
    /// Strecken, auf denen keine Leiterbahn mehr liegt.
    pub(super) cleared: Vec<(Pt, Pt)>,
    /// Stellen, an denen kein Via mehr sitzt.
    pub(super) cleared_vias: Vec<Pt>,
}

/// Teilt eine neue Leiterbahn dort, wo ein kurzes neues Stück desselben
/// Netzes mitten auf ihr endet, und nennt je Netz die Zahl der Teilungen.
///
/// Die Prüfung von KiCad zählt eine Leiterbahn, die beide Enden eines Stücks
/// berührt, nur für das Ende, das einem ihrer eigenen Enden näher liegt.
/// Liegt das andere Ende des Stücks näher, gilt das Ende auf der Leiterbahn
/// als offen (`track_dangling`), obwohl es angeschlossen ist. Nach der
/// Teilung endet die Leiterbahn selbst an dieser Stelle (UR-016).
///
/// @relation(RK-058, UR-016, scope=function)
pub(super) fn split_at_short_branches(result: &mut RouteResult) -> Vec<(String, usize)> {
    let mut split: Vec<(String, usize)> = Vec::new();
    let mut i = 0;
    while i < result.tracks.len() {
        let piece = result.tracks[i].clone();
        for (at, other) in [(piece.start, piece.end), (piece.end, piece.start)] {
            let hit = result.tracks.iter().position(|t| {
                t.net == piece.net
                    && t.layer == piece.layer
                    && at != t.start
                    && at != t.end
                    && (t.start, t.end) != (piece.start, piece.end)
                    && (t.start, t.end) != (piece.end, piece.start)
                    && point_near_segment(at, t.start, t.end, 0)
                    && point_near_segment(other, t.start, t.end, (t.width + piece.width) / 2)
            });
            let Some(j) = hit else { continue };
            let mut rest = result.tracks[j].clone();
            rest.start = at;
            result.tracks[j].end = at;
            result.tracks.push(rest);
            match split.iter_mut().find(|(net, _)| *net == piece.net) {
                Some((_, count)) => *count += 1,
                None => split.push((piece.net.clone(), 1)),
            }
        }
        i += 1;
    }
    split
}

/// Entfernt vom Kern gelegtes Kupfer des Netzes, das nichts verbindet: Vias,
/// an denen nur auf einer Lage Kupfer des Netzes anschließt (RK-025), und
/// Leiterbahnstücke mit einem Ende, das nirgends anschließt (RK-058). Ragt
/// eine Leiterbahn nur über ihren letzten Anschluss hinaus, wird sie bis
/// dorthin gekürzt. `copper` ist das Kupfer der Platine: Es bleibt.
///
/// @relation(RK-025, RK-058, scope=function)
pub(super) fn sweep_net(
    board: &Board,
    copper: &[connectivity::Item],
    net: &str,
    result: &mut RouteResult,
) -> Swept {
    let layer_of = |name: &str| {
        board
            .layers
            .iter()
            .position(|l| l.name == name)
            .expect("die Lage stammt vom Kern")
    };
    // (Index im Ergebnis, Lage) des neuen Kupfers dieses Netzes.
    let mut tracks: Vec<(usize, usize)> = result
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| t.net == net)
        .map(|(i, t)| (i, layer_of(&t.layer)))
        .collect();
    let mut vias: Vec<usize> = (0..result.vias.len())
        .filter(|&i| result.vias[i].net == net)
        .collect();
    let (mut gone_tracks, mut gone_vias) = (Vec::new(), Vec::new());
    let mut cleared = Vec::new();
    let mut gone_at = Vec::new();
    loop {
        let mut changed = false;
        let seen = &*result;
        let old = |p: Pt, layer: usize| copper.iter().any(|item| item.holds(p, layer));
        // Vias, an denen nicht auf zwei Lagen etwas anschließt.
        let keep: Vec<bool> = vias
            .iter()
            .map(|&v| {
                let at = seen.vias[v].position;
                let joined = (0..board.layers.len())
                    .filter(|&layer| {
                        old(at, layer)
                            || tracks.iter().any(|&(i, l)| {
                                let t = &seen.tracks[i];
                                l == layer && point_near_segment(at, t.start, t.end, 0)
                            })
                    })
                    .take(2)
                    .count();
                joined >= 2
            })
            .collect();
        let mut keep = keep.into_iter();
        vias.retain(|&v| {
            let stays = keep.next().expect("je Via ein Urteil");
            if !stays {
                gone_vias.push(v);
                gone_at.push(seen.vias[v].position);
                changed = true;
            }
            stays
        });
        // Leiterbahnen mit einem losen Ende.
        let mut at = 0;
        while at < tracks.len() {
            let (i, layer) = tracks[at];
            let (start, end) = (result.tracks[i].start, result.tracks[i].end);
            let laid = &*result;
            let others = || {
                tracks
                    .iter()
                    .filter(move |&&(j, l)| j != i && l == layer)
                    .map(|&(j, _)| &laid.tracks[j])
            };
            let via_at = |p: Pt| vias.iter().any(|&v| laid.vias[v].position == p);
            // Eine Leiterbahn, in deren Kupfer das ganze Stück liegt, hält
            // keines seiner Enden: Sonst bliebe ein Rest stehen, der kürzer
            // ist als ihre halbe Breite, und mit ihm alles, was nur an ihm
            // hängt (UR-016).
            let joined = |p: Pt, other: Pt| {
                old(p, layer)
                    || via_at(p)
                    || others().any(|t| {
                        point_near_segment(p, t.start, t.end, t.width / 2)
                            && !point_near_segment(other, t.start, t.end, t.width / 2)
                    })
            };
            let (first, last) = (joined(start, end), joined(end, start));
            if first && last {
                at += 1;
                continue;
            }
            // Wo auf der Leiterbahn anderes neues Kupfer anschließt.
            let mut points: Vec<Pt> = Vec::new();
            let mut loose = false;
            for q in others()
                .flat_map(|t| [t.start, t.end])
                .chain(vias.iter().map(|&v| laid.vias[v].position))
            {
                if point_near_segment(q, start, end, 0) {
                    points.push(q);
                } else {
                    let reach = laid.tracks[i].width / 2;
                    loose |= point_near_segment(q, start, end, reach);
                }
            }
            if first {
                points.push(start);
            }
            if last {
                points.push(end);
            }
            points.sort_by_key(|p| start.dist2(*p));
            points.dedup();
            match (points.first(), points.last()) {
                // Schließt etwas nur ungefähr an, bleibt sie ganz.
                _ if loose => at += 1,
                (Some(&a), Some(&b)) if a != b => {
                    if (a, b) == (start, end) {
                        at += 1;
                        continue;
                    }
                    cleared.extend([(start, a), (b, end)]);
                    let track = &mut result.tracks[i];
                    (track.start, track.end) = (a, b);
                    changed = true;
                    at += 1;
                }
                _ => {
                    cleared.push((start, end));
                    gone_tracks.push(i);
                    tracks.remove(at);
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    let mut index = 0;
    result.tracks.retain(|_| {
        index += 1;
        !gone_tracks.contains(&(index - 1))
    });
    let mut index = 0;
    result.vias.retain(|_| {
        index += 1;
        !gone_vias.contains(&(index - 1))
    });
    Swept {
        tracks: gone_tracks.len(),
        vias: gone_vias.len(),
        cleared,
        cleared_vias: gone_at,
    }
}
