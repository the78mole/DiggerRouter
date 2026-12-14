//! Exakte Geometrie auf Ganzzahlen.
//!
//! Alle Koordinaten sind Nanometer wie in KiCad. Die Prädikate rechnen mit
//! `i128` und sind damit für Platinen bis über einen Meter Kantenlänge exakt.
//! Kein Prädikat rundet, deshalb hält das Ergebnis die Abstände auch auf den
//! Koordinaten von KiCad ein (RK-005).
//!
//! @relation(RK-005, scope=file)

use serde::{Deserialize, Serialize};

/// Punkt in Nanometern. In JSON ein Paar `[x, y]`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
#[serde(from = "(i64, i64)", into = "(i64, i64)")]
pub struct Pt {
    pub x: i64,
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
    pub const fn new(x: i64, y: i64) -> Self {
        Pt { x, y }
    }

    /// Quadrat des Abstands zu `other`.
    pub fn dist2(self, other: Pt) -> i128 {
        let dx = (self.x - other.x) as i128;
        let dy = (self.y - other.y) as i128;
        dx * dx + dy * dy
    }

    /// Abstand zu `other` in Nanometern.
    pub fn dist(self, other: Pt) -> f64 {
        (self.dist2(other) as f64).sqrt()
    }
}

/// Achsenparalleles Rechteck, Ränder eingeschlossen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BBox {
    pub min: Pt,
    pub max: Pt,
}

impl BBox {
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

    pub fn add(&mut self, p: Pt) {
        self.min.x = self.min.x.min(p.x);
        self.min.y = self.min.y.min(p.y);
        self.max.x = self.max.x.max(p.x);
        self.max.y = self.max.y.max(p.y);
    }

    pub fn union(self, other: BBox) -> BBox {
        BBox {
            min: Pt::new(self.min.x.min(other.min.x), self.min.y.min(other.min.y)),
            max: Pt::new(self.max.x.max(other.max.x), self.max.y.max(other.max.y)),
        }
    }

    pub fn expanded(self, by: i64) -> BBox {
        BBox {
            min: Pt::new(self.min.x - by, self.min.y - by),
            max: Pt::new(self.max.x + by, self.max.y + by),
        }
    }

    pub fn contains(&self, p: Pt) -> bool {
        p.x >= self.min.x && p.x <= self.max.x && p.y >= self.min.y && p.y <= self.max.y
    }

    pub fn intersects(&self, other: &BBox) -> bool {
        self.min.x <= other.max.x
            && other.min.x <= self.max.x
            && self.min.y <= other.max.y
            && other.min.y <= self.max.y
    }
}

/// Kreuzprodukt von `a - o` und `b - o`. Positiv, wenn `b` in einem
/// Koordinatensystem mit y nach oben links von `o -> a` liegt.
pub fn cross(o: Pt, a: Pt, b: Pt) -> i128 {
    (a.x - o.x) as i128 * (b.y - o.y) as i128 - (a.y - o.y) as i128 * (b.x - o.x) as i128
}

fn dot(o: Pt, a: Pt, b: Pt) -> i128 {
    (a.x - o.x) as i128 * (b.x - o.x) as i128 + (a.y - o.y) as i128 * (b.y - o.y) as i128
}

/// Liegt `p` auf der Strecke `a`-`b` (Enden eingeschlossen)?
pub fn on_segment(p: Pt, a: Pt, b: Pt) -> bool {
    cross(a, b, p) == 0
        && p.x >= a.x.min(b.x)
        && p.x <= a.x.max(b.x)
        && p.y >= a.y.min(b.y)
        && p.y <= a.y.max(b.y)
}

/// Haben die Strecken `a`-`b` und `c`-`d` einen gemeinsamen Punkt? Berühren
/// zählt.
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

/// Ist `p` höchstens `r` von der Strecke `a`-`b` entfernt?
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
    // Abstand² = c² / len². Erst grob prüfen, damit c² nicht überläuft.
    if c.unsigned_abs() > (1u128 << 62) {
        return false;
    }
    match r2.checked_mul(len2) {
        Some(limit) => c * c <= limit,
        None => true,
    }
}

/// Ist `p` höchstens `r` vom Linienzug `points` entfernt? Ein einzelner Punkt
/// ist ein Kreis.
pub fn point_near_polyline(p: Pt, points: &[Pt], r: i64) -> bool {
    match points {
        [] => false,
        [single] => p.dist2(*single) <= r as i128 * r as i128,
        _ => points
            .windows(2)
            .any(|w| point_near_segment(p, w[0], w[1], r)),
    }
}

/// Sind die Strecken `a`-`b` und `c`-`d` höchstens `r` voneinander entfernt?
pub fn segments_near(a: Pt, b: Pt, c: Pt, d: Pt, r: i64) -> bool {
    segments_intersect(a, b, c, d)
        || point_near_segment(a, c, d, r)
        || point_near_segment(b, c, d, r)
        || point_near_segment(c, a, b, r)
        || point_near_segment(d, a, b, r)
}

/// Zerlegt einen Linienzug in Strecken. Ein einzelner Punkt ergibt eine
/// Strecke der Länge 0.
pub fn segments(points: &[Pt]) -> impl Iterator<Item = (Pt, Pt)> + '_ {
    let single = (points.len() == 1).then(|| (points[0], points[0]));
    points.windows(2).map(|w| (w[0], w[1])).chain(single)
}

/// Sind zwei Linienzüge höchstens `r` voneinander entfernt?
pub fn polylines_near(a: &[Pt], b: &[Pt], r: i64) -> bool {
    segments(a).any(|(p, q)| segments(b).any(|(u, v)| segments_near(p, q, u, v, r)))
}

/// Polygon mit Löchern. Innen ist, was eine ungerade Zahl von Rändern
/// umschließt (Even-Odd-Regel), der Rand gehört dazu.
///
/// Die Kanten sind nach waagerechten Streifen sortiert. Damit bleiben Abfragen
/// auch auf gefüllten Kupferflächen mit sehr vielen Kanten schnell.
#[derive(Clone, Debug)]
pub struct Polygon {
    edges: Vec<(Pt, Pt)>,
    /// Ein Punkt je Rand, für den Test "liegt ganz in einem anderen Polygon".
    ring_points: Vec<Pt>,
    bbox: BBox,
    slab_height: i64,
    slabs: Vec<Vec<u32>>,
}

impl Polygon {
    /// Baut ein Polygon aus Rändern: der erste ist der Umriss, die weiteren
    /// sind Löcher. Ränder mit weniger als drei Punkten entfallen. Ohne
    /// gültigen Rand gibt es kein Polygon.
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
        // Eine Kante steht in jedem Streifen, den sie berührt. Viele lange
        // Kanten dürfen den Index nicht aufblähen: Die Streifen sind
        // mindestens so hoch, dass er höchstens viermal so viele Einträge
        // wie Kanten hat.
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

    pub fn bbox(&self) -> BBox {
        self.bbox
    }

    /// Die Ecken des Umrisses, ohne Löcher.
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

    /// Die Kanten der Löcher.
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

    pub fn edge_count(&self) -> usize {
        self.edges.len()
    }

    fn slab_range(&self, y_min: i64, y_max: i64) -> (usize, usize) {
        let last = self.slabs.len() as i64 - 1;
        let lo = ((y_min - self.bbox.min.y).div_euclid(self.slab_height)).clamp(0, last);
        let hi = ((y_max - self.bbox.min.y).div_euclid(self.slab_height)).clamp(0, last);
        (lo as usize, hi as usize)
    }

    /// Kanten, die den Bereich `y_min..=y_max` berühren können. Eine Kante
    /// über mehrere Streifen kommt mehrfach vor.
    fn edges_in(&self, y_min: i64, y_max: i64) -> impl Iterator<Item = (Pt, Pt)> + '_ {
        let (lo, hi) = self.slab_range(y_min, y_max);
        self.slabs[lo..=hi]
            .iter()
            .flat_map(move |slab| slab.iter().map(move |&i| self.edges[i as usize]))
    }

    /// Liegt `p` im Polygon oder auf seinem Rand?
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
                // Die Kante schneidet den Strahl von p nach +x.
                if cross(lo, hi, p) > 0 {
                    inside = !inside;
                }
            }
        }
        inside
    }

    /// Hat die Strecke `a`-`b` einen gemeinsamen Punkt mit dem Rand?
    pub fn boundary_intersects_segment(&self, a: Pt, b: Pt) -> bool {
        let seg = BBox { min: a, max: a }.union(BBox { min: b, max: b });
        if !self.bbox.intersects(&seg) {
            return false;
        }
        self.edges_in(seg.min.y, seg.max.y)
            .any(|(c, d)| segments_intersect(a, b, c, d))
    }

    /// Schritte, nach denen der Weg von `a` in Richtung `(dx, dy)` den
    /// Rand kreuzt, aufgerundet und aufsteigend. Der Weg ist `n` Schritte lang.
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

    /// Stellen, an denen die Waagerechte auf Höhe `y` den Rand kreuzt,
    /// aufsteigend. Zwischen der ersten und zweiten, der dritten und vierten
    /// und so weiter liegt das Innere.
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

    /// Liegt der Rand näher als `r` am Punkt?
    pub fn boundary_near(&self, p: Pt, r: i64) -> bool {
        self.edges_in(p.y - r, p.y + r)
            .any(|(a, b)| point_near_segment(p, a, b, r))
    }

    /// Überdeckt der Kreis um `center` mit Radius `r` einen Teil des Polygons?
    pub fn intersects_circle(&self, center: Pt, r: i64) -> bool {
        if !self.bbox.expanded(r).contains(center) {
            return false;
        }
        self.contains(center)
            || self
                .edges_in(center.y - r, center.y + r)
                .any(|(a, b)| point_near_segment(center, a, b, r))
    }

    /// Liegt der Kreis um `center` mit Radius `r` ganz im Polygon?
    pub fn holds_disc(&self, center: Pt, r: i64) -> bool {
        self.contains(center)
            && !self
                .edges_in(center.y - r, center.y + r)
                .any(|(a, b)| point_near_segment(center, a, b, r))
    }

    /// Ist die Strecke `a`-`b` höchstens `r` vom Polygon entfernt?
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

    /// Die beiden Polygone, das mit weniger Kanten zuerst: Es fragt das
    /// andere ab.
    fn by_size<'a>(&'a self, other: &'a Polygon) -> (&'a Polygon, &'a Polygon) {
        if self.edges.len() <= other.edges.len() {
            (self, other)
        } else {
            (other, self)
        }
    }

    /// Sind die beiden Polygone höchstens `r` voneinander entfernt?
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

    /// Haben die beiden Polygone einen gemeinsamen Punkt?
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
        // Kein Rand schneidet den anderen: Dann liegt jeder Rand ganz innen
        // oder ganz außen, ein Punkt je Rand entscheidet.
        small.ring_points.iter().any(|&p| large.contains(p))
            || large.ring_points.iter().any(|&p| small.contains(p))
    }
}

/// Ein Kreisbogen durch drei Punkte, als Linienzug angenähert.
pub struct FlatArc {
    pub points: Vec<Pt>,
    /// Länge des Bogens in Nanometern.
    pub length: f64,
}

/// Nähert den Bogen von `start` über `mid` nach `end` durch Sehnen an, die
/// höchstens `max_error` Nanometer vom Bogen abweichen.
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
    // Drehsinn so wählen, dass der Bogen über den mittleren Punkt läuft.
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
        // Große Koordinaten wie auf einer echten Platine.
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
            "Kreuzung"
        );
        assert!(polylines_near(&[p(0, 0)], &[p(3, 4)], 5), "zwei Kreise");
        assert!(!polylines_near(&[p(0, 0)], &[p(3, 4)], 4));
        let poly = Polygon::new(&[square(0, 0, 100, 100), square(40, 40, 60, 60)]).unwrap();
        assert!(poly.near_segment(p(-20, 50), p(-5, 50), 5));
        assert!(!poly.near_segment(p(-20, 50), p(-6, 50), 5));
        assert!(poly.near_segment(p(-20, 50), p(120, 50), 0), "quer durch");
        assert!(poly.near_segment(p(10, 10), p(20, 20), 0), "ganz innen");
        assert!(!poly.near_segment(p(48, 48), p(52, 52), 2), "im Loch");
    }

    #[test]
    fn punkt_im_polygon_mit_loch() {
        let poly = Polygon::new(&[square(0, 0, 100, 100), square(40, 40, 60, 60)]).unwrap();
        assert!(poly.contains(Pt::new(10, 10)));
        assert!(poly.contains(Pt::new(0, 50)), "Rand gehört dazu");
        assert!(poly.contains(Pt::new(40, 50)), "Rand des Lochs gehört dazu");
        assert!(!poly.contains(Pt::new(50, 50)), "im Loch");
        assert!(!poly.contains(Pt::new(101, 50)));
        assert!(!poly.contains(Pt::new(-1, 0)));
        // Strahl läuft genau durch Ecken.
        assert!(poly.contains(Pt::new(20, 40)));
        assert!(poly.contains(Pt::new(20, 100)));
    }

    #[test]
    fn punkt_im_polygon_mit_vielen_kanten() {
        // Kreis aus 2000 Kanten, damit mehrere Streifen entstehen.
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
        // Kamm mit 5000 Zinken: Fast jede Kante läuft über die ganze Höhe.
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
        assert!(entries <= 4 * poly.edge_count(), "{entries} Einträge");
        assert!(poly.contains(Pt::new(5, 500_000)), "im ersten Zinken");
        assert!(!poly.contains(Pt::new(15, 500_000)), "in der Lücke");
        assert!(poly.contains(Pt::new(15, -5)), "im Rücken des Kamms");
    }

    #[test]
    fn grosser_bogen_bleibt_genau() {
        // Dreiviertelkreis mit 200 mm Radius.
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
        // Halbkreis mit Radius 1 mm über den oberen Punkt.
        let r = 1_000_000;
        let arc = flatten_arc(Pt::new(-r, 0), Pt::new(0, r), Pt::new(r, 0), 1_000.0);
        assert!((arc.length - std::f64::consts::PI * r as f64).abs() < 1.0);
        assert_eq!(arc.points.first(), Some(&Pt::new(-r, 0)));
        assert_eq!(arc.points.last(), Some(&Pt::new(r, 0)));
        for p in &arc.points {
            assert!(p.y >= 0, "Bogen läuft über den mittleren Punkt");
            assert!((p.dist(Pt::new(0, 0)) - r as f64).abs() < 2.0);
        }
        // Derselbe Halbkreis anders herum.
        let arc = flatten_arc(Pt::new(r, 0), Pt::new(0, r), Pt::new(-r, 0), 1_000.0);
        assert!(arc.points.iter().all(|p| p.y >= 0));
        // Drei Punkte auf einer Geraden.
        let line = flatten_arc(Pt::new(0, 0), Pt::new(5, 0), Pt::new(10, 0), 1_000.0);
        assert_eq!(line.points.len(), 2);
    }
}
