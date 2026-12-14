//! Kupferflächen, die neue Leiterbahnen zerteilen könnten (RK-034).
//!
//! KiCad füllt eine Fläche nach dem Routen neu und spart dabei fremdes Kupfer
//! mit Abstand aus. Läuft eine neue Leiterbahn quer durch eine Insel, kann
//! diese in Stücke zerfallen, und Pads verlieren den Anschluss an den Rest.
//! Dieses Modul sagt das voraus: Es rastert die Insel, nimmt das neue Kupfer
//! samt Abstand heraus und prüft, ob die Pads noch im selben Stück liegen.
//!
//! @relation(RK-034, scope=file)

use std::collections::{BTreeMap, BTreeSet};

use crate::connectivity::{Item, Source};
use crate::geom::{point_near_segment, BBox, Polygon, Pt};
use crate::model::Board;

/// Feinste Kantenlänge einer Rasterzelle.
const CELL: i64 = 100_000;
/// Mehr Zellen bekommt das Raster einer Insel nicht: Größere Inseln werden
/// gröber gerastert.
const MAX_CELLS: i64 = 1_000_000;
const NONE: u32 = u32::MAX;

/// Neues Kupfer als Strecke mit Radius. Der Radius enthält schon den Abstand,
/// den die Fläche hält.
#[derive(Clone, Copy)]
pub struct Copper {
    pub a: Pt,
    pub b: Pt,
    pub r: i64,
}

#[derive(Clone)]
struct Seat {
    pad: usize,
    /// Zellen unter dem Pad.
    cells: Vec<u32>,
    /// Stück der unberührten Insel, an dem das Pad hängt.
    home: u32,
}

#[derive(Clone)]
struct Raster {
    cell: i64,
    origin: Pt,
    cols: usize,
    rows: usize,
    inside: Vec<bool>,
    seats: Vec<Seat>,
}

/// Eine Insel einer gefüllten Kupferfläche mit den Pads ihres Netzes, die an
/// ihr hängen.
#[derive(Clone)]
pub struct Plane {
    /// Index der Fläche in der Platine.
    pub zone: usize,
    pub layer: usize,
    pub polygon: Polygon,
    /// Pads des Netzes, die an der Insel hängen, als Index in die Platine.
    pub pads: Vec<usize>,
    pad_boxes: Vec<BBox>,
    /// Halbe Mindestbreite der Fläche: Schmalere Stege füllt KiCad nicht.
    half_width: i64,
    raster: Option<Raster>,
    /// Kupfer, das der Lauf schon durch die Insel gelegt hat.
    pub copper: Vec<Copper>,
    /// Pads, die dieses Kupfer von der Insel abtrennt.
    pub cut: BTreeSet<usize>,
}

/// Stand einer Insel, siehe `Plane::state`.
#[derive(Clone)]
pub struct PlaneState {
    copper: Vec<Copper>,
    pub cut: BTreeSet<usize>,
    pads: Vec<usize>,
    pad_boxes: Vec<BBox>,
}

/// Die Inseln der Platine. Pads können sie erst verlieren, wenn mindestens
/// zwei an ihnen hängen. Beim Routen kommen weitere dazu (`attach`).
pub fn planes(board: &Board, copper: &BTreeMap<String, Vec<Item>>) -> Vec<Plane> {
    let mut planes = Vec::new();
    for items in copper.values() {
        let pads: Vec<_> = items
            .iter()
            .filter_map(|item| match item.source {
                Source::Pad(index) => Some((index, item)),
                _ => None,
            })
            .collect();
        for item in items {
            let (Source::Zone(zone), Some((layer, polygon))) = (item.source, item.island()) else {
                continue;
            };
            let attached: Vec<_> = pads.iter().filter(|(_, pad)| pad.touches(item)).collect();
            planes.push(Plane {
                zone,
                layer,
                polygon: polygon.clone(),
                pads: attached.iter().map(|(index, _)| *index).collect(),
                pad_boxes: attached.iter().map(|(_, pad)| pad.bbox()).collect(),
                half_width: board.zones[zone].min_width.unwrap_or(0).max(0) / 2,
                raster: None,
                copper: Vec::new(),
                cut: BTreeSet::new(),
            });
        }
    }
    planes
}

/// Nummeriert die zusammenhängenden Stücke der Maske. Zellen stoßen über
/// ihre vier Seiten aneinander.
fn label(mask: &[bool], cols: usize) -> Vec<u32> {
    let mut labels = vec![NONE; mask.len()];
    let mut next = 0;
    let mut stack = Vec::new();
    for start in 0..mask.len() {
        if !mask[start] || labels[start] != NONE {
            continue;
        }
        labels[start] = next;
        stack.push(start);
        while let Some(i) = stack.pop() {
            let x = i % cols;
            let mut visit = |j: usize| {
                if mask[j] && labels[j] == NONE {
                    labels[j] = next;
                    stack.push(j);
                }
            };
            if x > 0 {
                visit(i - 1);
            }
            if x + 1 < cols {
                visit(i + 1);
            }
            if i >= cols {
                visit(i - cols);
            }
            if i + cols < mask.len() {
                visit(i + cols);
            }
        }
        next += 1;
    }
    labels
}

impl Raster {
    fn new(polygon: &Polygon, pads: &[usize], boxes: &[BBox]) -> Raster {
        let bbox = polygon.bbox();
        let (w, h) = (bbox.max.x - bbox.min.x + 1, bbox.max.y - bbox.min.y + 1);
        let mut cell = CELL;
        while (w / cell + 1) * (h / cell + 1) > MAX_CELLS {
            cell = cell * 3 / 2;
        }
        let (cols, rows) = ((w / cell + 1) as usize, (h / cell + 1) as usize);
        let mut inside = vec![false; cols * rows];
        for row in 0..rows {
            let y = bbox.min.y + row as i64 * cell + cell / 2;
            let xs = polygon.row(y);
            for pair in xs.chunks_exact(2) {
                // Zellen, deren Mitte zwischen den beiden Rändern liegt.
                let first = ((pair[0] - bbox.min.x as f64) / cell as f64 - 0.5).ceil();
                let last = ((pair[1] - bbox.min.x as f64) / cell as f64 - 0.5).floor();
                let first = first.max(0.0) as usize;
                let last = (last.min(cols as f64 - 1.0)).max(-1.0) as i64;
                for col in first as i64..=last {
                    inside[row * cols + col as usize] = true;
                }
            }
        }
        let mut raster = Raster {
            cell,
            origin: bbox.min,
            cols,
            rows,
            inside,
            seats: Vec::new(),
        };
        // Das Kupfer des Pads selbst gehört dazu: Es bleibt stehen, auch
        // wenn die Fläche daneben fremdem Kupfer ausweicht. Als Pad gilt hier
        // sein umschließendes Rechteck.
        let seats: Vec<(usize, Vec<u32>)> = pads
            .iter()
            .zip(boxes)
            .map(|(&pad, bbox)| (pad, raster.cells(*bbox).map(|i| i as u32).collect()))
            .collect();
        for (_, cells) in &seats {
            for &i in cells {
                raster.inside[i as usize] = true;
            }
        }
        let home = label(&raster.inside, cols);
        for (pad, cells) in seats {
            let home = home[cells[0] as usize];
            raster.seats.push(Seat { pad, cells, home });
        }
        raster
    }

    /// Zellen, deren Mitte in `bbox` liegen kann.
    fn cells(&self, bbox: BBox) -> impl Iterator<Item = usize> + '_ {
        let clamp = |v: i64, n: usize| v.div_euclid(self.cell).clamp(0, n as i64 - 1) as usize;
        let (x0, x1) = (
            clamp(bbox.min.x - self.origin.x, self.cols),
            clamp(bbox.max.x - self.origin.x, self.cols),
        );
        let (y0, y1) = (
            clamp(bbox.min.y - self.origin.y, self.rows),
            clamp(bbox.max.y - self.origin.y, self.rows),
        );
        (y0..=y1).flat_map(move |y| (x0..=x1).map(move |x| y * self.cols + x))
    }

    fn center(&self, i: usize) -> Pt {
        Pt::new(
            self.origin.x + (i % self.cols) as i64 * self.cell + self.cell / 2,
            self.origin.y + (i / self.cols) as i64 * self.cell + self.cell / 2,
        )
    }

    /// Die Stücke, in die die Insel zerfällt, wenn das Kupfer mit dem
    /// Zuschlag `extra` ausgespart ist: je Zelle die Nummer ihres Stücks.
    /// Das Kupfer der Pads und die Stelle `also` bleiben stehen.
    fn rests(&self, copper: &[&Copper], extra: i64, also: Option<BBox>) -> Vec<u32> {
        let mut mask = self.inside.clone();
        for c in copper {
            // Ein Streifen, der schmaler ist als eine Zelle, trennte im
            // Raster nicht.
            let r = (c.r + extra).max(self.cell);
            let bbox = BBox { min: c.a, max: c.a }
                .union(BBox { min: c.b, max: c.b })
                .expanded(r);
            let reach = BBox {
                min: self.origin,
                max: Pt::new(
                    self.origin.x + self.cols as i64 * self.cell,
                    self.origin.y + self.rows as i64 * self.cell,
                ),
            };
            if !bbox.intersects(&reach) {
                continue;
            }
            let hit: Vec<usize> = self
                .cells(bbox)
                .filter(|&i| mask[i] && point_near_segment(self.center(i), c.a, c.b, r))
                .collect();
            for i in hit {
                mask[i] = false;
            }
        }
        for seat in &self.seats {
            for &i in &seat.cells {
                mask[i as usize] = true;
            }
        }
        if let Some(at) = also {
            let cells: Vec<usize> = self.cells(at).collect();
            for i in cells {
                mask[i] = true;
            }
        }
        label(&mask, self.cols)
    }

    /// Läge ein Anschluss an der Stelle `at` in einem Stück, das vom Stück
    /// mit den meisten Pads getrennt ist?
    fn isolated(&self, copper: &[&Copper], extra: i64, at: BBox) -> bool {
        let labels = self.rests(copper, extra, Some(at));
        let mut pads: BTreeMap<u32, BTreeSet<usize>> = BTreeMap::new();
        for seat in &self.seats {
            for &i in &seat.cells {
                pads.entry(labels[i as usize]).or_default().insert(seat.pad);
            }
        }
        let most = pads.values().map(|p| p.len()).max().unwrap_or(0);
        let mut largest = pads.iter().filter(|(_, p)| p.len() == most);
        match (largest.next(), largest.next()) {
            (Some((&main, _)), None) => !self.cells(at).any(|i| labels[i] == main),
            // Mehrere gleich große Stücke: Keines ist "die" Insel, ein
            // Anschluss an eines erreicht die Pads der anderen nicht.
            (Some(_), Some(_)) => true,
            _ => false,
        }
    }

    /// Pads, die nicht mehr am Stück mit den meisten Pads hängen, wenn das
    /// Kupfer mit dem Zuschlag `extra` ausgespart ist.
    fn cut(&self, copper: &[&Copper], extra: i64) -> BTreeSet<usize> {
        let labels = self.rests(copper, extra, None);
        // Je Stück der unberührten Insel: welche Pads an welchem Rest hängen.
        let mut homes: BTreeMap<u32, BTreeMap<u32, BTreeSet<usize>>> = BTreeMap::new();
        for seat in &self.seats {
            let rests = homes.entry(seat.home).or_default();
            for &i in &seat.cells {
                let rest = labels[i as usize];
                if rest != NONE {
                    rests.entry(rest).or_default().insert(seat.pad);
                }
            }
        }
        // Das Stück mit den meisten Pads gilt als die Insel, die übrigen
        // Pads als abgetrennt. Gibt es kein größtes Stück, hängt keines der
        // Pads mehr an "der" Insel: Dann zählen alle.
        let mut cut = BTreeSet::new();
        for seat in &self.seats {
            let rests = homes.get(&seat.home);
            let most = rests
                .and_then(|rests| rests.values().map(|pads| pads.len()).max())
                .unwrap_or(0);
            let mut largest = rests
                .into_iter()
                .flat_map(|rests| rests.values())
                .filter(|pads| pads.len() == most);
            let main = largest.next().filter(|_| largest.next().is_none());
            if !main.is_some_and(|pads| pads.contains(&seat.pad)) {
                cut.insert(seat.pad);
            }
        }
        cut
    }
}

impl Plane {
    /// Kann das Kupfer die Insel berühren?
    pub fn touched_by(&self, c: &Copper) -> bool {
        self.polygon.near_segment(c.a, c.b, c.r + self.half_width)
    }

    /// Pads, die vom Rest der Insel getrennt sind, wenn zum schon gelegten
    /// Kupfer noch `more` hinzukommt.
    pub fn cut_with(&mut self, more: &[Copper]) -> BTreeSet<usize> {
        if self.pads.len() < 2 {
            return BTreeSet::new();
        }
        if self.raster.is_none() {
            self.raster = Some(Raster::new(&self.polygon, &self.pads, &self.pad_boxes));
        }
        let raster = self.raster.as_ref().expect("eben angelegt");
        let copper: Vec<&Copper> = self.copper.iter().chain(more).collect();
        raster.cut(&copper, self.half_width)
    }

    /// Läge ein neuer Anschluss an der Stelle `at` in einem Stück der Insel,
    /// das schon gelegtes Kupfer vom Stück mit den meisten Pads trennt?
    pub fn isolated(&mut self, at: BBox) -> bool {
        if self.copper.is_empty() || self.pads.is_empty() {
            return false;
        }
        if self.raster.is_none() {
            self.raster = Some(Raster::new(&self.polygon, &self.pads, &self.pad_boxes));
        }
        let raster = self.raster.as_ref().expect("eben angelegt");
        let copper: Vec<&Copper> = self.copper.iter().collect();
        raster.isolated(&copper, self.half_width, at)
    }

    /// Wie `isolated`, ohne die Insel zu ändern.
    pub fn isolated_now(&self, at: BBox) -> bool {
        if self.copper.is_empty() || self.pads.is_empty() {
            return false;
        }
        let fresh;
        let raster = match self.raster.as_ref() {
            Some(raster) => raster,
            None => {
                fresh = Raster::new(&self.polygon, &self.pads, &self.pad_boxes);
                &fresh
            }
        };
        let copper: Vec<&Copper> = self.copper.iter().collect();
        raster.isolated(&copper, self.half_width, at)
    }

    /// Hängt Pads an die Insel, die eine neue Leiterbahn oder ein neues Via
    /// an der Stelle `at` mit ihr verbindet.
    pub fn attach(&mut self, pads: &[usize], at: BBox) {
        for &pad in pads {
            if !self.pads.contains(&pad) {
                self.pads.push(pad);
                self.pad_boxes.push(at);
                // Das Raster entsteht bei der nächsten Prüfung neu.
                self.raster = None;
            }
        }
        // Schon gelegtes Kupfer kann die neuen Pads vom Rest trennen.
        self.cut = self.cut_with(&[]);
    }

    /// Der Stand der Insel zum späteren Zurücksetzen: das gelegte Kupfer,
    /// was es abtrennt, und die Pads, die an ihr hängen.
    pub fn state(&self) -> PlaneState {
        PlaneState {
            copper: self.copper.clone(),
            cut: self.cut.clone(),
            pads: self.pads.clone(),
            pad_boxes: self.pad_boxes.clone(),
        }
    }

    /// Setzt die Insel auf einen Stand aus `state` zurück.
    pub fn restore(&mut self, state: PlaneState) {
        // Mit anderen Pads gilt das Raster nicht mehr.
        if self.pads != state.pads {
            self.raster = None;
        }
        self.copper = state.copper;
        self.cut = state.cut;
        self.pads = state.pads;
        self.pad_boxes = state.pad_boxes;
    }

    /// Vergisst Kupfer, das wieder entfernt wurde: je Stück Anfang und Ende.
    pub fn remove_all(&mut self, pieces: &[(Pt, Pt)]) {
        let before = self.copper.len();
        self.copper.retain(|c| !pieces.contains(&(c.a, c.b)));
        if self.copper.len() != before {
            self.cut = self.cut_with(&[]);
        }
    }

    /// Vergisst alles Kupfer, das ganz auf der Strecke von `a` nach `b`
    /// liegt.
    pub fn remove_within(&mut self, a: Pt, b: Pt) {
        if a == b {
            return;
        }
        let before = self.copper.len();
        self.copper.retain(|c| {
            c.a == c.b || !(point_near_segment(c.a, a, b, 0) && point_near_segment(c.b, a, b, 0))
        });
        if self.copper.len() != before {
            self.cut = self.cut_with(&[]);
        }
    }

    /// Nimmt das Kupfer als gelegt auf und merkt sich, was es abtrennt.
    pub fn add(&mut self, more: &[Copper]) {
        self.cut = self.cut_with(more);
        self.copper.extend_from_slice(more);
    }
}
