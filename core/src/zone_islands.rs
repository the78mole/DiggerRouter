//! Copper zones that new tracks could split (RK-034).
//!
//! KiCad refills a zone after routing and leaves out foreign copper with
//! clearance. If a new track runs across an island, the island can fall into
//! pieces, and pads lose the connection to the rest. This module predicts
//! that: it rasterises the island, takes out the new copper including
//! clearance and checks whether the pads still lie in the same piece.
//!
//! @relation(RK-034, scope=file)

use std::collections::{BTreeMap, BTreeSet};

use digger_board::connectivity::{CopperItem, CopperSource};
use digger_board::geom::{point_near_segment, BBox, Polygon, Pt};
use digger_board::model::Board;

/// Finest edge length of a grid cell.
const CELL: i64 = 100_000;
/// The grid of an island does not get more cells: larger islands are
/// rasterised more coarsely.
const MAX_CELLS: i64 = 1_000_000;
const NONE: u32 = u32::MAX;

/// New copper as a segment with radius. The radius already contains the
/// clearance that the zone keeps.
#[derive(Clone, Copy)]
pub struct NewCopper {
    pub a: Pt,
    pub b: Pt,
    pub r: i64,
}

#[derive(Clone)]
struct PadSeat {
    pad: usize,
    /// Cells under the pad.
    cells: Vec<u32>,
    /// Piece of the untouched island that the pad is attached to.
    home: u32,
}

#[derive(Clone)]
struct Raster {
    cell: i64,
    origin: Pt,
    cols: usize,
    rows: usize,
    inside: Vec<bool>,
    seats: Vec<PadSeat>,
}

/// An island of a filled copper zone with the pads of its net that are
/// attached to it.
#[derive(Clone)]
pub struct ZoneIsland {
    /// Index of the zone in the board.
    pub zone: usize,
    pub layer: usize,
    pub polygon: Polygon,
    /// Pads of the net that are attached to the island, as index into the
    /// board.
    pub pads: Vec<usize>,
    pad_boxes: Vec<BBox>,
    /// Half the minimum width of the zone: KiCad does not fill narrower
    /// necks.
    half_width: i64,
    raster: Option<Raster>,
    /// Copper that the run has already laid through the island.
    pub copper: Vec<NewCopper>,
    /// Pads that this copper cuts off from the island.
    pub cut: BTreeSet<usize>,
}

/// State of an island, see `ZoneIsland::state`.
#[derive(Clone)]
pub struct IslandState {
    copper: Vec<NewCopper>,
    pub cut: BTreeSet<usize>,
    pads: Vec<usize>,
    pad_boxes: Vec<BBox>,
}

/// The islands of the board. They can lose pads only if at least two are
/// attached to them. During routing more are added (`attach`).
pub fn islands(board: &Board, copper: &BTreeMap<String, Vec<CopperItem>>) -> Vec<ZoneIsland> {
    let mut islands = Vec::new();
    for items in copper.values() {
        let pads: Vec<_> = items
            .iter()
            .filter_map(|item| match item.source {
                CopperSource::Pad(index) => Some((index, item)),
                _ => None,
            })
            .collect();
        for item in items {
            let (CopperSource::Zone(zone), Some((layer, polygon))) = (item.source, item.island())
            else {
                continue;
            };
            let attached: Vec<_> = pads.iter().filter(|(_, pad)| pad.touches(item)).collect();
            islands.push(ZoneIsland {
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
    islands
}

/// Numbers the connected pieces of the mask. Cells adjoin through their four
/// sides.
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
                // Cells whose centre lies between the two edges.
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
        // The copper of the pad itself belongs to it: it stays, even if the
        // zone next to it gives way to foreign copper. The pad counts here as
        // its bounding rectangle.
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
            raster.seats.push(PadSeat { pad, cells, home });
        }
        raster
    }

    /// Cells whose centre can lie in `bbox`.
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

    /// The pieces into which the island falls when the copper with the
    /// allowance `extra` is left out: per cell the number of its piece. The
    /// copper of the pads and the place `also` stay.
    fn rests(&self, copper: &[&NewCopper], extra: i64, also: Option<BBox>) -> Vec<u32> {
        let mut mask = self.inside.clone();
        for c in copper {
            // A strip narrower than a cell would not separate in the grid.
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

    /// Would a connection at the place `at` lie in a piece that is separated
    /// from the piece with the most pads?
    fn isolated(&self, copper: &[&NewCopper], extra: i64, at: BBox) -> bool {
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
            // Several pieces of equal size: none is "the" island, a
            // connection to one does not reach the pads of the others.
            (Some(_), Some(_)) => true,
            _ => false,
        }
    }

    /// Pads that are no longer attached to the piece with the most pads when
    /// the copper with the allowance `extra` is left out.
    fn cut(&self, copper: &[&NewCopper], extra: i64) -> BTreeSet<usize> {
        let labels = self.rests(copper, extra, None);
        // Per piece of the untouched island: which pads are attached to which
        // remainder.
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
        // The piece with the most pads counts as the island, the other pads
        // as cut off. If there is no largest piece, none of the pads is
        // attached to "the" island any more: then all count.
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

impl ZoneIsland {
    /// Can the copper touch the island?
    pub fn touched_by(&self, c: &NewCopper) -> bool {
        self.polygon.near_segment(c.a, c.b, c.r + self.half_width)
    }

    /// Pads that are separated from the rest of the island when `more` is
    /// added to the copper already laid.
    pub fn cut_with(&mut self, more: &[NewCopper]) -> BTreeSet<usize> {
        if self.pads.len() < 2 {
            return BTreeSet::new();
        }
        if self.raster.is_none() {
            self.raster = Some(Raster::new(&self.polygon, &self.pads, &self.pad_boxes));
        }
        let raster = self.raster.as_ref().expect("just created");
        let copper: Vec<&NewCopper> = self.copper.iter().chain(more).collect();
        raster.cut(&copper, self.half_width)
    }

    /// Would a new connection at the place `at` lie in a piece of the island
    /// that copper already laid separates from the piece with the most pads?
    pub fn isolated(&mut self, at: BBox) -> bool {
        if self.copper.is_empty() || self.pads.is_empty() {
            return false;
        }
        if self.raster.is_none() {
            self.raster = Some(Raster::new(&self.polygon, &self.pads, &self.pad_boxes));
        }
        let raster = self.raster.as_ref().expect("just created");
        let copper: Vec<&NewCopper> = self.copper.iter().collect();
        raster.isolated(&copper, self.half_width, at)
    }

    /// Like `isolated`, without changing the island.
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
        let copper: Vec<&NewCopper> = self.copper.iter().collect();
        raster.isolated(&copper, self.half_width, at)
    }

    /// Attaches pads to the island that a new track or a new via at the place
    /// `at` connects with it.
    pub fn attach(&mut self, pads: &[usize], at: BBox) {
        for &pad in pads {
            if !self.pads.contains(&pad) {
                self.pads.push(pad);
                self.pad_boxes.push(at);
                // The grid is created anew at the next check.
                self.raster = None;
            }
        }
        // Copper already laid can separate the new pads from the rest.
        self.cut = self.cut_with(&[]);
    }

    /// The state of the island for resetting later: the copper laid, what it
    /// cuts off, and the pads attached to it.
    pub fn state(&self) -> IslandState {
        IslandState {
            copper: self.copper.clone(),
            cut: self.cut.clone(),
            pads: self.pads.clone(),
            pad_boxes: self.pad_boxes.clone(),
        }
    }

    /// Resets the island to a state from `state`.
    pub fn restore(&mut self, state: IslandState) {
        // With other pads the grid no longer applies.
        if self.pads != state.pads {
            self.raster = None;
        }
        self.copper = state.copper;
        self.cut = state.cut;
        self.pads = state.pads;
        self.pad_boxes = state.pad_boxes;
    }

    /// Forgets copper that was removed again: per piece start and end.
    pub fn remove_all(&mut self, pieces: &[(Pt, Pt)]) {
        let before = self.copper.len();
        self.copper.retain(|c| !pieces.contains(&(c.a, c.b)));
        if self.copper.len() != before {
            self.cut = self.cut_with(&[]);
        }
    }

    /// Forgets all copper that lies completely on the segment from `a` to
    /// `b`.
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

    /// Records the copper as laid and remembers what it cuts off.
    pub fn add(&mut self, more: &[NewCopper]) {
        self.cut = self.cut_with(more);
        self.copper.extend_from_slice(more);
    }
}
