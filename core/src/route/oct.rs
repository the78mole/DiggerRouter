//! Octagons with which the core encloses every obstacle, and the
//! decomposition of areas and tracks into octagons.
//!
//! @relation(RK-001, RK-005, scope=file)

use digger_board::geom::{BBox, Pt};

/// Slanted tracks at other angles fall into pieces of this length.
const PIECE: i64 = 150_000;

/// Coordinates of a point in the four directions: x, y, x + y, x - y.
pub(super) fn coords(p: Pt) -> [i64; 4] {
    [p.x, p.y, p.x + p.y, p.x - p.y]
}

/// `d * sqrt(2)`, rounded up, with one nanometre of reserve.
fn diagonal(d: i64) -> i64 {
    ((d as i128 * 1_414_213_563 + 999_999_999) / 1_000_000_000) as i64 + 1
}

/// An octagon with sides in the eight directions, as bounds for x, y, x + y
/// and x - y.
#[derive(Clone, Copy, Debug)]
pub(super) struct Oct {
    pub(super) lo: [i64; 4],
    pub(super) hi: [i64; 4],
}

impl Oct {
    fn of_points<I: IntoIterator<Item = Pt>>(points: I) -> Option<Oct> {
        let mut result: Option<Oct> = None;
        for p in points {
            let c = coords(p);
            match &mut result {
                None => result = Some(Oct { lo: c, hi: c }),
                Some(oct) => {
                    for i in 0..4 {
                        oct.lo[i] = oct.lo[i].min(c[i]);
                        oct.hi[i] = oct.hi[i].max(c[i]);
                    }
                }
            }
        }
        result
    }

    /// Encloses all points that are at most `r` away from the segment.
    pub(super) fn capsule(a: Pt, b: Pt, r: i64) -> Oct {
        Oct::of_points([a, b])
            .expect("two points")
            .inflated(r.max(0))
    }

    /// Enlarged by `d` on all sides. Contains every point that is less than
    /// `d` away from the octagon.
    pub(super) fn inflated(&self, d: i64) -> Oct {
        let e = diagonal(d);
        let by = [d, d, e, e];
        let mut result = *self;
        for i in 0..4 {
            result.lo[i] -= by[i];
            result.hi[i] += by[i];
        }
        result
    }

    pub(super) fn bbox(&self) -> BBox {
        BBox {
            min: Pt::new(self.lo[0], self.lo[1]),
            max: Pt::new(self.hi[0], self.hi[1]),
        }
    }

    /// Does the point lie in the interior?
    pub(super) fn contains(&self, c: [i64; 4]) -> bool {
        (0..4).all(|i| self.lo[i] < c[i] && c[i] < self.hi[i])
    }

    /// Does the segment run through the interior? It starts at `c` and
    /// changes its coordinates in `n` steps by `rate` each.
    pub(super) fn hit_by(&self, c: [i64; 4], rate: [i64; 4], n: i64) -> bool {
        // Open interval of the steps in the interior, in half steps.
        let (mut from, mut to) = (i64::MIN, i64::MAX);
        for i in 0..4 {
            let r = rate[i];
            if r == 0 {
                if c[i] <= self.lo[i] || c[i] >= self.hi[i] {
                    return false;
                }
                continue;
            }
            let scale = 2 / r.abs();
            let (a, b) = if r > 0 {
                ((self.lo[i] - c[i]) * scale, (self.hi[i] - c[i]) * scale)
            } else {
                ((c[i] - self.hi[i]) * scale, (c[i] - self.lo[i]) * scale)
            };
            from = from.max(a);
            to = to.min(b);
        }
        from < to && from < 2 * n && to > 0
    }

    /// Does the segment from `a` to `b` run through the interior? For
    /// segments at any angle, computed with fractions and thus without
    /// rounding.
    pub(super) fn crossed_by(&self, a: Pt, b: Pt) -> bool {
        let (ca, cb) = (coords(a), coords(b));
        // Open interval of the share of the segment in the interior, as
        // fractions.
        let (mut from, mut to) = ((0i128, 1i128), (1i128, 1i128));
        for i in 0..4 {
            let d = (cb[i] - ca[i]) as i128;
            if d == 0 {
                if ca[i] <= self.lo[i] || ca[i] >= self.hi[i] {
                    return false;
                }
                continue;
            }
            // Entry and exit as fractions with a positive denominator.
            let (lo, hi) = ((self.lo[i] - ca[i]) as i128, (self.hi[i] - ca[i]) as i128);
            let (enter, leave) = if d > 0 {
                ((lo, d), (hi, d))
            } else {
                ((-hi, -d), (-lo, -d))
            };
            if enter.0 * from.1 > from.0 * enter.1 {
                from = enter;
            }
            if leave.0 * to.1 < to.0 * leave.1 {
                to = leave;
            }
        }
        from.0 * to.1 < to.0 * from.1
    }
}

/// How far a rounding sticks out beyond the polyline that approximates it.
///
/// KiCad delivers round pads as a polygon whose corners lie on the rounding.
/// Between two corners the copper reaches further by the sagitta (RK-005). It
/// follows from the length of the chord and the angle at the corner.
///
/// @relation(RK-005, scope=function)
fn curve_slack(outline: &[Pt]) -> i64 {
    let n = outline.len();
    if n <= 4 {
        return 0;
    }
    let mut slack: f64 = 0.0;
    for i in 0..n {
        let (a, b, c) = (outline[(i + n - 1) % n], outline[i], outline[(i + 1) % n]);
        let (ux, uy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let (vx, vy) = ((c.x - b.x) as f64, (c.y - b.y) as f64);
        let (lu, lv) = (ux.hypot(uy), vx.hypot(vy));
        if lu == 0.0 || lv == 0.0 {
            continue;
        }
        let turn = (ux * vy - uy * vx).atan2(ux * vx + uy * vy).abs();
        // Sharp corners are real corners, not a rounding.
        if turn > 0.0 && turn < 0.6 {
            slack = slack.max(lu.max(lv) / 2.0 * (turn / 4.0).tan());
        }
    }
    slack.ceil() as i64
}

/// Octagon around a polygon including the roundings it approximates.
pub(super) fn polygon_oct(outline: &[Pt]) -> Option<Oct> {
    let oct = Oct::of_points(outline.iter().copied())?;
    Some(match curve_slack(outline) {
        0 => oct,
        slack => oct.inflated(slack),
    })
}

/// Largest height of a strip with slanted sides in `area_octs`.
const BAND: i64 = 500_000;

/// `area_octs` does not form more octagons than this for one polygon.
const MAX_AREA_OCTS: usize = 4096;

/// Octagons that together cover the area of a polygon.
///
/// The polygon falls into horizontal strips between the heights of its
/// corners. Every strip consists of trapezoids, an octagon lies around each.
/// For vertical sides and sides at 45° that is exact, otherwise it sticks out
/// by a fraction of the strip height. The cover is never too small.
pub(super) fn area_octs(outline: &[Pt], out: &mut Vec<Oct>) {
    area_octs_with_holes(outline, &[], out);
}

/// Like `area_octs`, without the holes with the edges `holes`.
pub(super) fn area_octs_with_holes(outline: &[Pt], holes: &[(Pt, Pt)], out: &mut Vec<Oct>) {
    let n = outline.len();
    let start = out.len();
    let whole = |out: &mut Vec<Oct>| {
        out.truncate(start);
        out.extend(polygon_oct(outline));
    };
    if n < 3 {
        return;
    }
    let edges: Vec<(Pt, Pt)> = (0..n)
        .map(|i| (outline[i], outline[(i + 1) % n]))
        .chain(holes.iter().copied())
        .filter(|(a, b)| a.y != b.y)
        .map(|(a, b)| if a.y < b.y { (a, b) } else { (b, a) })
        .collect();
    let mut ys: Vec<i64> = outline
        .iter()
        .map(|p| p.y)
        .chain(holes.iter().map(|(a, _)| a.y))
        .collect();
    ys.sort_unstable();
    ys.dedup();
    let x_at = |(a, b): (Pt, Pt), y: i64| {
        a.x + ((b.x - a.x) as i128 * (y - a.y) as i128 / (b.y - a.y) as i128) as i64
    };
    for pair in ys.windows(2) {
        let (top, bottom) = (pair[0], pair[1]);
        let mut crossing: Vec<(Pt, Pt)> = edges
            .iter()
            .copied()
            .filter(|(a, b)| a.y <= top && b.y >= bottom)
            .collect();
        if crossing.len() & 1 == 1 {
            // Not a simple polygon: rather block too much.
            return whole(out);
        }
        crossing.sort_by_key(|&e| x_at(e, top) + x_at(e, bottom));
        let slanted = crossing
            .iter()
            .any(|&(a, b)| a.x != b.x && (b.x - a.x).abs() != b.y - a.y);
        let pieces = if slanted {
            ((bottom - top) / BAND).max(1)
        } else {
            1
        };
        for i in 0..pieces {
            let y0 = top + (bottom - top) * i / pieces;
            let y1 = top + (bottom - top) * (i + 1) / pieces;
            for sides in crossing.chunks(2) {
                let corners = [
                    Pt::new(x_at(sides[0], y0), y0),
                    Pt::new(x_at(sides[1], y0), y0),
                    Pt::new(x_at(sides[0], y1), y1),
                    Pt::new(x_at(sides[1], y1), y1),
                ];
                out.extend(Oct::of_points(corners));
                if out.len() - start > MAX_AREA_OCTS {
                    return whole(out);
                }
            }
        }
    }
    // Roundings that the polygon approximates stick out beyond its chords.
    let slack = curve_slack(outline);
    if slack > 0 {
        for oct in &mut out[start..] {
            *oct = oct.inflated(slack);
        }
    }
}

pub(super) fn octilinear(a: Pt, b: Pt) -> bool {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    dx == 0 || dy == 0 || dx.abs() == dy.abs()
}

/// Octagons around a segment with radius `r`. Segments at other angles fall
/// into short pieces so that the octagons fit closely.
pub(super) fn capsules(a: Pt, b: Pt, r: i64, out: &mut Vec<Oct>) {
    if octilinear(a, b) {
        out.push(Oct::capsule(a, b, r));
        return;
    }
    let pieces = ((a.dist(b) / PIECE as f64).ceil() as i64).max(1);
    let at = |i: i64| {
        Pt::new(
            a.x + ((b.x - a.x) as i128 * i as i128 / pieces as i128) as i64,
            a.y + ((b.y - a.y) as i128 * i as i128 / pieces as i128) as i64,
        )
    };
    for i in 0..pieces {
        out.push(Oct::capsule(at(i), at(i + 1), r));
    }
}
