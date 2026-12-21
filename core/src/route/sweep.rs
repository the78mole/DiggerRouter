//! Tidying up: removes copper of a net that connects nothing.
//!
//! @relation(RK-058, scope=file)

use super::result::RouteResult;
use digger_board::connectivity;
use digger_board::geom::{point_near_segment, Pt};
use digger_board::model::Board;

/// What `sweep_net` has removed.
pub(super) struct Swept {
    pub(super) tracks: usize,
    pub(super) vias: usize,
    /// Segments on which no track lies any more.
    pub(super) cleared: Vec<(Pt, Pt)>,
    /// Places at which no via sits any more.
    pub(super) cleared_vias: Vec<Pt>,
}

/// Splits a new track where a short new piece of the same net ends in the
/// middle of it, and names the number of splits per net.
///
/// The check of KiCad counts a track that touches both ends of a piece only
/// for the end that lies closer to one of its own ends. If the other end of
/// the piece lies closer, the end on the track counts as open
/// (`track_dangling`) although it is connected. After the split the track
/// itself ends at this place (UR-016).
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

/// Removes copper of the net laid by the core that connects nothing: vias at
/// which copper of the net connects on only one layer (RK-025), and track
/// pieces with an end that connects nowhere (RK-058). If a track only sticks
/// out beyond its last connection, it is shortened to there. `copper` is the
/// copper of the board: it stays.
///
/// @relation(RK-025, RK-058, scope=function)
pub(super) fn sweep_net(
    board: &Board,
    copper: &[connectivity::CopperItem],
    net: &str,
    result: &mut RouteResult,
) -> Swept {
    let layer_of = |name: &str| {
        board
            .layers
            .iter()
            .position(|l| l.name == name)
            .expect("the layer comes from the core")
    };
    // (index in the result, layer) of the new copper of this net.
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
        // Vias at which nothing connects on two layers.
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
            let stays = keep.next().expect("one verdict per via");
            if !stays {
                gone_vias.push(v);
                gone_at.push(seen.vias[v].position);
                changed = true;
            }
            stays
        });
        // Tracks with a loose end.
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
            // A track in whose copper the whole piece lies holds none of its
            // ends: otherwise a remainder would stay that is shorter than
            // half its width, and with it everything that is attached only to
            // it (UR-016).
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
            // Where other new copper connects on the track.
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
                // If something connects only approximately, it stays whole.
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
