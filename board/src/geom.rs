//! Exact geometry on integers.
//!
//! All coordinates are nanometres as in KiCad. The predicates compute with
//! `i128` and are thus exact for boards of more than a metre edge length. No
//! predicate rounds, therefore the result keeps the clearances also on the
//! coordinates of KiCad (RK-005).
//!
//! @relation(RK-005, scope=file)

use serde::{Deserialize, Serialize};

/// Point in nanometres. In JSON a pair `[x, y]`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
#[serde(from = "(i64, i64)", into = "(i64, i64)")]
pub struct Pt {
    /// To the right, in nanometres.
    pub x: i64,
    /// Downwards as in KiCad, in nanometres.
    pub y: i64,
}

impl From<(i64, i64)> for Pt {
    fn from((x, y): (i64, i64)) -> Self {
        Pt { x, y }
    }
}

impl From<Pt> for (i64, i64) {
    fn from(p: Pt) -> Self {
        (p.x, p.y)
    }
}

impl Pt {
    /// The point `x`, `y`.
    pub const fn new(x: i64, y: i64) -> Self {
        Pt { x, y }
    }

    /// Square of the distance to `other`.
    ///
    /// Exact for all points whose coordinates differ by less than 2^63, far
    /// beyond any board. The differences are formed in `i128`, so the whole
    /// range of `i64` is accepted without an overflow; beyond that limit the
    /// result saturates at `i128::MAX` instead of wrapping around.
    pub fn dist2(self, other: Pt) -> i128 {
        let dx = self.x as i128 - other.x as i128;
        let dy = self.y as i128 - other.y as i128;
        dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy))
    }

    /// Distance to `other` in nanometres.
    pub fn dist(self, other: Pt) -> f64 {
        (self.dist2(other) as f64).sqrt()
    }
}

/// Axis-parallel rectangle, edges included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BBox {
    /// The corner with the smallest coordinates.
    pub min: Pt,
    /// The corner with the largest coordinates.
    pub max: Pt,
}

impl BBox {
    /// The smallest rectangle around the points. `None` without a point.
    pub fn of_points<I: IntoIterator<Item = Pt>>(points: I) -> Option<BBox> {
        let mut iter = points.into_iter();
        let first = iter.next()?;
        let mut bbox = BBox {
            min: first,
            max: first,
        };
        for p in iter {
            bbox.add(p);
        }
        Some(bbox)
    }

    /// Enlarges the rectangle so that it holds `p`.
    pub fn add(&mut self, p: Pt) {
        self.min.x = self.min.x.min(p.x);
        self.min.y = self.min.y.min(p.y);
        self.max.x = self.max.x.max(p.x);
        self.max.y = self.max.y.max(p.y);
    }

    /// The smallest rectangle around both rectangles.
    pub fn union(self, other: BBox) -> BBox {
        BBox {
            min: Pt::new(self.min.x.min(other.min.x), self.min.y.min(other.min.y)),
            max: Pt::new(self.max.x.max(other.max.x), self.max.y.max(other.max.y)),
        }
    }

    /// The rectangle, larger by `by` on every side.
    pub fn expanded(self, by: i64) -> BBox {
        BBox {
            min: Pt::new(self.min.x - by, self.min.y - by),
            max: Pt::new(self.max.x + by, self.max.y + by),
        }
    }

    /// Does the point lie in the rectangle? The edge counts.
    pub fn contains(&self, p: Pt) -> bool {
        p.x >= self.min.x && p.x <= self.max.x && p.y >= self.min.y && p.y <= self.max.y
    }

    /// Do the rectangles overlap? Touching counts.
    pub fn intersects(&self, other: &BBox) -> bool {
        self.min.x <= other.max.x
            && other.min.x <= self.max.x
            && self.min.y <= other.max.y
            && other.min.y <= self.max.y
    }
}

/// Cross product of `a - o` and `b - o`. Positive if `b` lies to the left of
/// `o -> a` in a coordinate system with y pointing up.
pub fn cross(o: Pt, a: Pt, b: Pt) -> i128 {
    (a.x - o.x) as i128 * (b.y - o.y) as i128 - (a.y - o.y) as i128 * (b.x - o.x) as i128
}

fn dot(o: Pt, a: Pt, b: Pt) -> i128 {
    (a.x - o.x) as i128 * (b.x - o.x) as i128 + (a.y - o.y) as i128 * (b.y - o.y) as i128
}

/// Does `p` lie on the segment `a`-`b` (ends included)?
pub fn on_segment(p: Pt, a: Pt, b: Pt) -> bool {
    cross(a, b, p) == 0
        && p.x >= a.x.min(b.x)
        && p.x <= a.x.max(b.x)
        && p.y >= a.y.min(b.y)
        && p.y <= a.y.max(b.y)
}

/// Do the segments `a`-`b` and `c`-`d` have a common point? Touching counts.
pub fn segments_intersect(a: Pt, b: Pt, c: Pt, d: Pt) -> bool {
    let d1 = cross(c, d, a).signum();
    let d2 = cross(c, d, b).signum();
    let d3 = cross(a, b, c).signum();
    let d4 = cross(a, b, d).signum();
    if d1 * d2 < 0 && d3 * d4 < 0 {
        return true;
    }
    (d1 == 0 && on_segment(a, c, d))
        || (d2 == 0 && on_segment(b, c, d))
        || (d3 == 0 && on_segment(c, a, b))
        || (d4 == 0 && on_segment(d, a, b))
}

/// Is `p` at most `r` away from the segment `a`-`b`?
pub fn point_near_segment(p: Pt, a: Pt, b: Pt, r: i64) -> bool {
    let r2 = r as i128 * r as i128;
    let len2 = a.dist2(b);
    if len2 == 0 {
        return p.dist2(a) <= r2;
    }
    let t = dot(a, b, p);
    if t <= 0 {
        return p.dist2(a) <= r2;
    }
    if t >= len2 {
        return p.dist2(b) <= r2;
    }
    let c = cross(a, b, p);
    // distance² = c² / len². Check roughly first so that c² does not
    // overflow.
    if c.unsigned_abs() > (1u128 << 62) {
        return false;
    }
    match r2.checked_mul(len2) {
        Some(limit) => c * c <= limit,
        None => true,
    }
}

/// Is `p` at most `r` away from the polyline `points`? A single point is a
/// circle.
pub fn point_near_polyline(p: Pt, points: &[Pt], r: i64) -> bool {
    match points {
        [] => false,
        [single] => p.dist2(*single) <= r as i128 * r as i128,
        _ => points
            .windows(2)
            .any(|w| point_near_segment(p, w[0], w[1], r)),
    }
}

/// Are the segments `a`-`b` and `c`-`d` at most `r` apart?
pub fn segments_near(a: Pt, b: Pt, c: Pt, d: Pt, r: i64) -> bool {
    segments_intersect(a, b, c, d)
        || point_near_segment(a, c, d, r)
        || point_near_segment(b, c, d, r)
        || point_near_segment(c, a, b, r)
        || point_near_segment(d, a, b, r)
}

/// Splits a polyline into segments. A single point yields a segment of length
/// 0.
pub fn segments(points: &[Pt]) -> impl Iterator<Item = (Pt, Pt)> + '_ {
    let single = (points.len() == 1).then(|| (points[0], points[0]));
    points.windows(2).map(|w| (w[0], w[1])).chain(single)
}

/// Are two polylines at most `r` apart?
pub fn polylines_near(a: &[Pt], b: &[Pt], r: i64) -> bool {
    segments(a).any(|(p, q)| segments(b).any(|(u, v)| segments_near(p, q, u, v, r)))
}

/// Polygon with holes. Inside is what an odd number of boundaries encloses
/// (even-odd rule), the boundary belongs to it.
///
/// The edges are sorted by horizontal strips. That keeps queries fast also on
/// filled copper zones with very many edges.
#[derive(Clone, Debug)]
pub struct Polygon {
    edges: Vec<(Pt, Pt)>,
    /// One point per boundary, for the test "lies completely inside another
    /// polygon".
    ring_points: Vec<Pt>,
    bbox: BBox,
    slab_height: i64,
    slabs: Vec<Vec<u32>>,
}

impl Polygon {
    /// Builds a polygon from boundaries: the first one is the outline, the
    /// others are holes. Boundaries with fewer than three points are dropped.
    /// Without a valid boundary there is no polygon.
    pub fn new(rings: &[Vec<Pt>]) -> Option<Polygon> {
        let mut edges = Vec::new();
        let mut ring_points = Vec::new();
        for ring in rings {
            let mut pts: Vec<Pt> = Vec::with_capacity(ring.len());
            for &p in ring {
                if pts.last() != Some(&p) {
                    pts.push(p);
                }
            }
            if pts.len() > 1 && pts.first() == pts.last() {
                pts.pop();
            }
            if pts.len() < 3 {
                continue;
            }
            ring_points.push(pts[0]);
            for i in 0..pts.len() {
                edges.push((pts[i], pts[(i + 1) % pts.len()]));
            }
        }
        let bbox = BBox::of_points(edges.iter().map(|e| e.0))?;
        let slab_count = (edges.len() / 8).clamp(1, 4096);
        let height = bbox.max.y - bbox.min.y + 1;
        let slab_height = (height + slab_count as i64 - 1) / slab_count as i64;
        // An edge is listed in every strip it touches. Many long edges must
        // not bloat the index: the strips are at least so high that it has at
        // most four times as many entries as edges.
        let span: i128 = edges.iter().map(|(a, b)| (a.y - b.y).abs() as i128).sum();
        let min_height = (span / (3 * edges.len() as i128)) as i64;
        let slab_height = slab_height.max(min_height);
        let slab_count = ((height + slab_height.max(1) - 1) / slab_height.max(1)).max(1) as usize;
        let mut polygon = Polygon {
            edges,
            ring_points,
            bbox,
            slab_height: slab_height.max(1),
            slabs: vec![Vec::new(); slab_count],
        };
        for i in 0..polygon.edges.len() {
            let (a, b) = polygon.edges[i];
            let (lo, hi) = polygon.slab_range(a.y.min(b.y), a.y.max(b.y));
            for slab in lo..=hi {
                polygon.slabs[slab].push(i as u32);
            }
        }
        Some(polygon)
    }

    /// The smallest rectangle around the polygon.
    pub fn bbox(&self) -> BBox {
        self.bbox
    }

    /// The corners of the outline, without holes.
    pub fn outline(&self) -> Vec<Pt> {
        let Some(&(first, _)) = self.edges.first() else {
            return Vec::new();
        };
        let mut points = Vec::new();
        for &(a, b) in &self.edges {
            points.push(a);
            if b == first {
                break;
            }
        }
        points
    }

    /// The edges of the holes.
    pub fn hole_edges(&self) -> &[(Pt, Pt)] {
        let Some(&(first, _)) = self.edges.first() else {
            return &[];
        };
        let ring = self
            .edges
            .iter()
            .position(|&(_, b)| b == first)
            .map_or(self.edges.len(), |i| i + 1);
        &self.edges[ring..]
    }

    /// Number of edges of the outline and of all holes.
    pub fn edge_count(&self) -> usize {
        self.edges.len()
    }

    fn slab_range(&self, y_min: i64, y_max: i64) -> (usize, usize) {
        let last = self.slabs.len() as i64 - 1;
        let lo = ((y_min - self.bbox.min.y).div_euclid(self.slab_height)).clamp(0, last);
        let hi = ((y_max - self.bbox.min.y).div_euclid(self.slab_height)).clamp(0, last);
        (lo as usize, hi as usize)
    }

    /// Edges that can touch the range `y_min..=y_max`. An edge across several
    /// strips occurs several times.
    fn edges_in(&self, y_min: i64, y_max: i64) -> impl Iterator<Item = (Pt, Pt)> + '_ {
        let (lo, hi) = self.slab_range(y_min, y_max);
        self.slabs[lo..=hi]
            .iter()
            .flat_map(move |slab| slab.iter().map(move |&i| self.edges[i as usize]))
    }

    /// Does `p` lie in the polygon or on its boundary?
    pub fn contains(&self, p: Pt) -> bool {
        if !self.bbox.contains(p) {
            return false;
        }
        let (slab, _) = self.slab_range(p.y, p.y);
        let mut inside = false;
        for &i in &self.slabs[slab] {
            let (a, b) = self.edges[i as usize];
            if on_segment(p, a, b) {
                return true;
            }
            if (a.y > p.y) != (b.y > p.y) {
                let (lo, hi) = if a.y < b.y { (a, b) } else { (b, a) };
                // The edge crosses the ray from p towards +x.
                if cross(lo, hi, p) > 0 {
                    inside = !inside;
                }
            }
        }
        inside
    }

    /// Does the segment `a`-`b` have a common point with the boundary?
    pub fn boundary_intersects_segment(&self, a: Pt, b: Pt) -> bool {
        let seg = BBox { min: a, max: a }.union(BBox { min: b, max: b });
        if !self.bbox.intersects(&seg) {
            return false;
        }
        self.edges_in(seg.min.y, seg.max.y)
            .any(|(c, d)| segments_intersect(a, b, c, d))
    }

    /// Steps after which the path from `a` in direction `(dx, dy)` crosses the
    /// boundary, rounded up and ascending. The path is `n` steps long.
    pub fn crossings(&self, a: Pt, dx: i64, dy: i64, n: i64) -> Vec<i64> {
        let b = Pt::new(a.x + dx * n, a.y + dy * n);
        let mut steps: Vec<i64> = self
            .edges_in(a.y.min(b.y), a.y.max(b.y))
            .filter_map(|(c, d)| {
                let (ex, ey) = ((d.x - c.x) as f64, (d.y - c.y) as f64);
                let denom = dx as f64 * ey - dy as f64 * ex;
                if denom == 0.0 {
                    return None;
                }
                let (wx, wy) = ((c.x - a.x) as f64, (c.y - a.y) as f64);
                let s = (wx * ey - wy * ex) / denom;
                let u = (wx * dy as f64 - wy * dx as f64) / denom;
                ((0.0..=1.0).contains(&u) && s >= 0.0 && s <= n as f64).then(|| s.ceil() as i64)
            })
            .collect();
        steps.sort_unstable();
        steps.dedup();
        steps
    }

    /// Places at which the horizontal line at height `y` crosses the
    /// boundary, ascending. Between the first and second, the third and
    /// fourth and so on lies the interior.
    pub fn row(&self, y: i64) -> Vec<f64> {
        if y < self.bbox.min.y || y > self.bbox.max.y {
            return Vec::new();
        }
        let (slab, _) = self.slab_range(y, y);
        let mut xs: Vec<f64> = self.slabs[slab]
            .iter()
            .map(|&i| self.edges[i as usize])
            .filter(|(a, b)| (a.y > y) != (b.y > y))
            .map(|(a, b)| a.x as f64 + (b.x - a.x) as f64 * (y - a.y) as f64 / (b.y - a.y) as f64)
            .collect();
        xs.sort_by(f64::total_cmp);
        xs
    }

    /// Is the boundary closer than `r` to the point?
    pub fn boundary_near(&self, p: Pt, r: i64) -> bool {
        self.edges_in(p.y - r, p.y + r)
            .any(|(a, b)| point_near_segment(p, a, b, r))
    }

    /// Does the circle around `center` with radius `r` cover a part of the
    /// polygon?
    pub fn intersects_circle(&self, center: Pt, r: i64) -> bool {
        if !self.bbox.expanded(r).contains(center) {
            return false;
        }
        self.contains(center)
            || self
                .edges_in(center.y - r, center.y + r)
                .any(|(a, b)| point_near_segment(center, a, b, r))
    }

    /// Does the circle around `center` with radius `r` lie completely in the
    /// polygon?
    pub fn holds_disc(&self, center: Pt, r: i64) -> bool {
        self.contains(center)
            && !self
                .edges_in(center.y - r, center.y + r)
                .any(|(a, b)| point_near_segment(center, a, b, r))
    }

    /// Is the segment `a`-`b` at most `r` away from the polygon?
    pub fn near_segment(&self, a: Pt, b: Pt, r: i64) -> bool {
        let seg = BBox { min: a, max: a }
            .union(BBox { min: b, max: b })
            .expanded(r);
        if !self.bbox.intersects(&seg) {
            return false;
        }
        self.contains(a)
            || self
                .edges_in(seg.min.y, seg.max.y)
                .any(|(c, d)| segments_near(a, b, c, d, r))
    }

    /// The two polygons, the one with fewer edges first: it queries the
    /// other.
    fn by_size<'a>(&'a self, other: &'a Polygon) -> (&'a Polygon, &'a Polygon) {
        if self.edges.len() <= other.edges.len() {
            (self, other)
        } else {
            (other, self)
        }
    }

    /// Are the two polygons at most `r` apart?
    pub fn near(&self, other: &Polygon, r: i64) -> bool {
        if !self.bbox.expanded(r).intersects(&other.bbox) {
            return false;
        }
        let (small, large) = self.by_size(other);
        self.intersects(other)
            || small
                .edges
                .iter()
                .any(|&(a, b)| large.near_segment(a, b, r))
    }

    /// Do the two polygons have a common point?
    pub fn intersects(&self, other: &Polygon) -> bool {
        if !self.bbox.intersects(&other.bbox) {
            return false;
        }
        let (small, large) = self.by_size(other);
        if small
            .edges
            .iter()
            .any(|&(a, b)| large.boundary_intersects_segment(a, b))
        {
            return true;
        }
        // No boundary crosses the other: then every boundary lies completely
        // inside or completely outside, one point per boundary decides.
        small.ring_points.iter().any(|&p| large.contains(p))
            || large.ring_points.iter().any(|&p| small.contains(p))
    }
}

/// A circular arc through three points, approximated as a polyline.
pub struct FlatArc {
    /// The points of the polyline, from the start to the end of the arc.
    pub points: Vec<Pt>,
    /// Length of the arc in nanometres.
    pub length: f64,
}

/// Approximates the arc from `start` over `mid` to `end` by chords that
/// deviate from the arc by at most `max_error` nanometres.
pub fn flatten_arc(start: Pt, mid: Pt, end: Pt, max_error: f64) -> FlatArc {
    let straight = || FlatArc {
        points: vec![start, end],
        length: start.dist(end),
    };
    let (ax, ay) = (start.x as f64, start.y as f64);
    let (bx, by) = (mid.x as f64, mid.y as f64);
    let (cx, cy) = (end.x as f64, end.y as f64);
    let d = 2.0 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by));
    if d.abs() < 1.0 {
        return straight();
    }
    let a2 = ax * ax + ay * ay;
    let b2 = bx * bx + by * by;
    let c2 = cx * cx + cy * cy;
    let ux = (a2 * (by - cy) + b2 * (cy - ay) + c2 * (ay - by)) / d;
    let uy = (a2 * (cx - bx) + b2 * (ax - cx) + c2 * (bx - ax)) / d;
    let radius = ((ax - ux).powi(2) + (ay - uy).powi(2)).sqrt();
    if !radius.is_finite() || radius > 1e12 {
        return straight();
    }
    let tau = std::f64::consts::TAU;
    let a_start = (ay - uy).atan2(ax - ux);
    let a_mid = (by - uy).atan2(bx - ux);
    let a_end = (cy - uy).atan2(cx - ux);
    // Choose the sense of rotation so that the arc runs over the middle
    // point.
    let ccw_mid = (a_mid - a_start).rem_euclid(tau);
    let ccw_end = (a_end - a_start).rem_euclid(tau);
    let sweep = if ccw_mid <= ccw_end {
        ccw_end
    } else {
        ccw_end - tau
    };
    let step = if max_error < radius {
        2.0 * (1.0 - max_error / radius).acos()
    } else {
        std::f64::consts::PI
    };
    let segments = ((sweep.abs() / step).ceil() as usize).clamp(2, 1 << 16);
    let mut points = Vec::with_capacity(segments + 1);
    points.push(start);
    for i in 1..segments {
        let angle = a_start + sweep * i as f64 / segments as f64;
        points.push(Pt::new(
            (ux + radius * angle.cos()).round() as i64,
            (uy + radius * angle.sin()).round() as i64,
        ));
    }
    points.push(end);
    FlatArc {
        points,
        length: radius * sweep.abs(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<Pt> {
        vec![
            Pt::new(x0, y0),
            Pt::new(x1, y0),
            Pt::new(x1, y1),
            Pt::new(x0, y1),
        ]
    }

    #[test]
    fn strecken_schneiden_und_beruehren() {
        let p = Pt::new;
        assert!(segments_intersect(p(0, 0), p(10, 10), p(0, 10), p(10, 0)));
        assert!(segments_intersect(p(0, 0), p(10, 0), p(10, 0), p(20, 5)));
        assert!(segments_intersect(p(0, 0), p(10, 0), p(5, 0), p(15, 0)));
        assert!(!segments_intersect(p(0, 0), p(10, 0), p(11, 0), p(15, 0)));
        assert!(!segments_intersect(p(0, 0), p(10, 0), p(0, 1), p(10, 1)));
    }

    #[test]
    fn abstand_zur_strecke() {
        let p = Pt::new;
        assert!(point_near_segment(p(5, 3), p(0, 0), p(10, 0), 3));
        assert!(!point_near_segment(p(5, 4), p(0, 0), p(10, 0), 3));
        assert!(point_near_segment(p(13, 4), p(0, 0), p(10, 0), 5));
        assert!(!point_near_segment(p(14, 4), p(0, 0), p(10, 0), 5));
        // Large coordinates as on a real board.
        let m = 1_000_000;
        assert!(point_near_segment(
            p(150 * m, 100 * m + 125_000),
            p(100 * m, 100 * m),
            p(300 * m, 100 * m),
            125_000
        ));
        assert!(!point_near_segment(
            p(150 * m, 100 * m + 125_001),
            p(100 * m, 100 * m),
            p(300 * m, 100 * m),
            125_000
        ));
    }

    #[test]
    fn abstand_zwischen_strecken_und_zum_polygon() {
        let p = Pt::new;
        assert!(segments_near(p(0, 0), p(10, 0), p(5, 3), p(5, 9), 3));
        assert!(!segments_near(p(0, 0), p(10, 0), p(5, 4), p(5, 9), 3));
        assert!(
            segments_near(p(0, 0), p(10, 0), p(5, -5), p(5, 5), 0),
            "crossing"
        );
        assert!(polylines_near(&[p(0, 0)], &[p(3, 4)], 5), "two circles");
        assert!(!polylines_near(&[p(0, 0)], &[p(3, 4)], 4));
        let poly = Polygon::new(&[square(0, 0, 100, 100), square(40, 40, 60, 60)]).unwrap();
        assert!(poly.near_segment(p(-20, 50), p(-5, 50), 5));
        assert!(!poly.near_segment(p(-20, 50), p(-6, 50), 5));
        assert!(
            poly.near_segment(p(-20, 50), p(120, 50), 0),
            "straight across"
        );
        assert!(
            poly.near_segment(p(10, 10), p(20, 20), 0),
            "completely inside"
        );
        assert!(!poly.near_segment(p(48, 48), p(52, 52), 2), "in the hole");
    }

    #[test]
    fn punkt_im_polygon_mit_loch() {
        let poly = Polygon::new(&[square(0, 0, 100, 100), square(40, 40, 60, 60)]).unwrap();
        assert!(poly.contains(Pt::new(10, 10)));
        assert!(poly.contains(Pt::new(0, 50)), "the boundary belongs to it");
        assert!(
            poly.contains(Pt::new(40, 50)),
            "the boundary of the hole belongs to it"
        );
        assert!(!poly.contains(Pt::new(50, 50)), "in the hole");
        assert!(!poly.contains(Pt::new(101, 50)));
        assert!(!poly.contains(Pt::new(-1, 0)));
        // Ray runs exactly through corners.
        assert!(poly.contains(Pt::new(20, 40)));
        assert!(poly.contains(Pt::new(20, 100)));
    }

    #[test]
    fn punkt_im_polygon_mit_vielen_kanten() {
        // Circle of 2000 edges so that several strips are created.
        let n = 2000;
        let ring: Vec<Pt> = (0..n)
            .map(|i| {
                let a = std::f64::consts::TAU * i as f64 / n as f64;
                Pt::new((1e6 * a.cos()) as i64, (1e6 * a.sin()) as i64)
            })
            .collect();
        let poly = Polygon::new(&[ring]).unwrap();
        assert!(poly.slabs.len() > 100);
        for i in 0..200 {
            let a = 0.0314 * i as f64;
            let inside = Pt::new((9.9e5 * a.cos()) as i64, (9.9e5 * a.sin()) as i64);
            let outside = Pt::new((1.01e6 * a.cos()) as i64, (1.01e6 * a.sin()) as i64);
            assert!(poly.contains(inside), "{inside:?}");
            assert!(!poly.contains(outside), "{outside:?}");
        }
        assert!(poly.intersects_circle(Pt::new(1_050_000, 0), 60_000));
        assert!(!poly.intersects_circle(Pt::new(1_050_000, 0), 40_000));
    }

    #[test]
    fn lange_kanten_blaehen_den_index_nicht_auf() {
        // Comb with 5000 teeth: almost every edge runs across the whole
        // height.
        let teeth = 5000;
        let mut ring = vec![Pt::new(0, -10)];
        for i in 0..teeth {
            let x = i * 20;
            ring.extend([
                Pt::new(x, 1_000_000),
                Pt::new(x + 10, 1_000_000),
                Pt::new(x + 10, 0),
                Pt::new(x + 20, 0),
            ]);
        }
        ring.push(Pt::new(teeth * 20, -10));
        let poly = Polygon::new(&[ring]).unwrap();
        let entries: usize = poly.slabs.iter().map(Vec::len).sum();
        assert!(entries <= 4 * poly.edge_count(), "{entries} entries");
        assert!(poly.contains(Pt::new(5, 500_000)), "in the first tooth");
        assert!(!poly.contains(Pt::new(15, 500_000)), "in the gap");
        assert!(
            poly.contains(Pt::new(15, -5)),
            "behind the back of the comb"
        );
    }

    #[test]
    fn grosser_bogen_bleibt_genau() {
        // Three-quarter circle with 200 mm radius.
        let r = 200_000_000;
        let arc = flatten_arc(Pt::new(r, 0), Pt::new(-r, 0), Pt::new(0, -r), 1_000.0);
        assert!(arc.points.len() > 513);
        for w in arc.points.windows(2) {
            let mid = Pt::new((w[0].x + w[1].x) / 2, (w[0].y + w[1].y) / 2);
            assert!(r as f64 - mid.dist(Pt::new(0, 0)) < 1_100.0);
        }
    }

    #[test]
    fn polygone_ueberlappen() {
        let big = Polygon::new(&[square(0, 0, 100, 100), square(40, 40, 60, 60)]).unwrap();
        let crossing = Polygon::new(&[square(90, 90, 120, 120)]).unwrap();
        let inside = Polygon::new(&[square(10, 10, 20, 20)]).unwrap();
        let in_hole = Polygon::new(&[square(45, 45, 55, 55)]).unwrap();
        let around = Polygon::new(&[square(-10, -10, 110, 110)]).unwrap();
        let apart = Polygon::new(&[square(200, 0, 300, 100)]).unwrap();
        assert!(big.intersects(&crossing) && crossing.intersects(&big));
        assert!(big.intersects(&inside) && inside.intersects(&big));
        assert!(!big.intersects(&in_hole) && !in_hole.intersects(&big));
        assert!(big.intersects(&around) && around.intersects(&big));
        assert!(!big.intersects(&apart));
    }

    #[test]
    fn bogen_wird_zum_linienzug() {
        // Semicircle with radius 1 mm over the upper point.
        let r = 1_000_000;
        let arc = flatten_arc(Pt::new(-r, 0), Pt::new(0, r), Pt::new(r, 0), 1_000.0);
        assert!((arc.length - std::f64::consts::PI * r as f64).abs() < 1.0);
        assert_eq!(arc.points.first(), Some(&Pt::new(-r, 0)));
        assert_eq!(arc.points.last(), Some(&Pt::new(r, 0)));
        for p in &arc.points {
            assert!(p.y >= 0, "the arc runs over the middle point");
            assert!((p.dist(Pt::new(0, 0)) - r as f64).abs() < 2.0);
        }
        // The same semicircle the other way round.
        let arc = flatten_arc(Pt::new(r, 0), Pt::new(0, r), Pt::new(-r, 0), 1_000.0);
        assert!(arc.points.iter().all(|p| p.y >= 0));
        // Three points on a straight line.
        let line = flatten_arc(Pt::new(0, 0), Pt::new(5, 0), Pt::new(10, 0), 1_000.0);
        assert_eq!(line.points.len(), 2);
    }
}
