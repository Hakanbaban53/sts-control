//! The sheet: where metal is left, in half-millimetre cells, and the parts that came loose.

use crate::spec::Sheet as SheetSpec;

/// Edge of a cell (mm).
pub const CELL: f64 = 0.5;
/// A tile sent to the screen piece by piece (in cells).
pub const TILE: usize = 256;

pub const EMPTY_CELL: u8 = 0;
pub const METAL: u8 = 1;
/// Melted from above but not cut through (the speed was too high).
pub const GROOVE: u8 = 2;

#[derive(Clone, Debug)]
pub struct Part {
    pub no: u32,
    /// Lower left corner and size in sheet cells.
    pub x0: usize,
    pub y0: usize,
    pub nx: usize,
    pub ny: usize,
    /// The part's own cells (`METAL`/`GROOVE`/`EMPTY_CELL`).
    pub cells: Vec<u8>,
    pub area_mm2: f64,
}

impl Part {
    /// Width and height (mm).
    pub fn length(&self) -> (f64, f64) {
        (self.nx as f64 * CELL, self.ny as f64 * CELL)
    }
}

/// Cells `from..to` of row `y`, side by side.
struct Row {
    y: usize,
    from: usize,
    to: usize,
}

/// The piece of the sheet that is searched for loose parts.
struct Area<'a> {
    cells: &'a [u8],
    stride: usize,
    x0: usize,
    y0: usize,
    w: usize,
    h: usize,
}

impl Area<'_> {
    /// The metal connected to `start` that is not in `seen` yet, in sheet cells. Goes row by row: a large part has millions of cells.
    fn connected(&self, start: (usize, usize), seen: &mut [bool]) -> Vec<Row> {
        let row = |y: usize| &self.cells[(y + self.y0) * self.stride + self.x0..][..self.w];
        let mut rows = Vec::new();
        if seen[start.1 * self.w + start.0] || row(start.1)[start.0] == EMPTY_CELL {
            return rows;
        }
        let mut waiting = vec![start];
        while let Some((x, y)) = waiting.pop() {
            let (metal, seen_row) = (row(y), y * self.w);
            let free = |x: usize, seen: &[bool]| metal[x] != EMPTY_CELL && !seen[seen_row + x];
            if !free(x, seen) {
                continue;
            }
            let from = (0..x).rev().find(|&x| !free(x, seen)).map_or(0, |x| x + 1);
            let to = (x + 1..self.w).find(|&x| !free(x, seen)).unwrap_or(self.w);
            seen[seen_row + from..seen_row + to].fill(true);
            rows.push(Row { y: y + self.y0, from: from + self.x0, to: to + self.x0 });
            for y in [y.wrapping_sub(1), y + 1].into_iter().filter(|&y| y < self.h) {
                let (metal, seen) = (row(y), &seen[y * self.w..]);
                let mut before = false;
                for x in from..to {
                    let free = metal[x] != EMPTY_CELL && !seen[x];
                    if free && !before {
                        waiting.push((x, y));
                    }
                    before = free;
                }
            }
        }
        rows
    }
}

pub struct Sheet {
    pub sheet_spec: SheetSpec,
    pub nx: usize,
    pub ny: usize,
    pub cells: Vec<u8>,
    /// Changed tiles; the screen clears them when it takes them.
    pub dirty: Vec<bool>,
    pub parts: Vec<Part>,
    /// Cell bounds of the contour being cut: x0, y0, x1, y1.
    contour: Option<[usize; 4]>,
    cs: (f64, f64),
}

impl Sheet {
    pub fn new(sheet_spec: SheetSpec) -> Self {
        let nx = (sheet_spec.x / CELL).ceil() as usize;
        let ny = (sheet_spec.y / CELL).ceil() as usize;
        let a = sheet_spec.angle.to_radians();
        Self { sheet_spec, nx, ny, cells: vec![METAL; nx * ny], dirty: vec![true; nx.div_ceil(TILE) * ny.div_ceil(TILE)], parts: Vec::new(), contour: None, cs: (a.cos(), a.sin()) }
    }

    /// Moves or turns the sheet together with its cuts.
    pub fn move_to(&mut self, corner: [f64; 2], angle: f64) {
        (self.sheet_spec.corner, self.sheet_spec.angle) = (corner, angle);
        let a = angle.to_radians();
        self.cs = (a.cos(), a.sin());
    }

    /// Machine coordinates (mm) → sheet cell (with fractions).
    fn local(&self, x: f64, y: f64) -> (f64, f64) {
        let (dx, dy) = (x - self.sheet_spec.corner[0], y - self.sheet_spec.corner[1]);
        let (c, s) = self.cs;
        ((dx * c + dy * s) / CELL, (-dx * s + dy * c) / CELL)
    }

    pub fn metal_under(&self, x: f64, y: f64) -> bool {
        let (u, v) = self.local(x, y);
        u >= 0.0 && v >= 0.0 && (u as usize) < self.nx && (v as usize) < self.ny && self.cells[v as usize * self.nx + u as usize] != EMPTY_CELL
    }

    /// Whether metal is left inside the circle under the torch (the arc clings to its edge).
    pub fn metal_near(&self, x: f64, y: f64, r: f64) -> bool {
        (0..12).any(|i| {
            let a = i as f64 * std::f64::consts::TAU / 12.0;
            self.metal_under(x + r * a.cos(), y + r * a.sin())
        }) || self.metal_under(x, y)
    }

    /// Opens a kerf of radius `r` from `a` to `b`. If not `hole`, only the surface is scarred.
    pub fn cut(&mut self, a: (f64, f64), b: (f64, f64), r: f64, hole: bool) {
        let ((ax, ay), (bx, by)) = (self.local(a.0, a.1), self.local(b.0, b.1));
        let r = r / CELL;
        let clamp_cell = |v: f64, n: usize| v.clamp(0.0, n as f64 - 1.0) as usize;
        if ax.max(bx) + r < 0.0 || ay.max(by) + r < 0.0 || ax.min(bx) - r >= self.nx as f64 || ay.min(by) - r >= self.ny as f64 {
            return;
        }
        let (x0, x1) = (clamp_cell(ax.min(bx) - r, self.nx), clamp_cell(ax.max(bx) + r + 1.0, self.nx));
        let (y0, y1) = (clamp_cell(ay.min(by) - r, self.ny), clamp_cell(ay.max(by) + r + 1.0, self.ny));
        let (dx, dy) = (bx - ax, by - ay);
        let l2 = (dx * dx + dy * dy).max(1e-12);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (px, py) = (x as f64 + 0.5 - ax, y as f64 + 0.5 - ay);
                let t = ((px * dx + py * dy) / l2).clamp(0.0, 1.0);
                let (ex, ey) = (px - t * dx, py - t * dy);
                if ex * ex + ey * ey <= r * r {
                    let h = &mut self.cells[y * self.nx + x];
                    let new = if hole {
                        EMPTY_CELL
                    } else if *h == METAL {
                        GROOVE
                    } else {
                        *h
                    };
                    if *h != new {
                        *h = new;
                        self.dirty[y / TILE * self.nx.div_ceil(TILE) + x / TILE] = true;
                    }
                }
            }
        }
        if hole {
            let k = self.contour.get_or_insert([x0, y0, x1, y1]);
            *k = [k[0].min(x0), k[1].min(y0), k[2].max(x1), k[3].max(y1)];
        }
    }

    /// The contour is done: parts fully separated from the sheet drop. Returns how many dropped.
    pub fn contour_done(&mut self) -> usize {
        let Some(bbox @ [x0, y0, x1, y1]) = self.contour.take() else { return 0 };
        // Go around the contour with one cell to spare: metal still connected to this is the sheet itself
        let (x0, y0) = (x0.saturating_sub(1), y0.saturating_sub(1));
        let (x1, y1) = ((x1 + 1).min(self.nx - 1), (y1 + 1).min(self.ny - 1));
        let area = Area { cells: &self.cells, stride: self.nx, x0, y0, w: x1 - x0 + 1, h: y1 - y0 + 1 };
        let mut seen = vec![false; area.w * area.h];
        for x in 0..area.w {
            area.connected((x, 0), &mut seen);
            area.connected((x, area.h - 1), &mut seen);
        }
        for y in 0..area.h {
            area.connected((0, y), &mut seen);
            area.connected((area.w - 1, y), &mut seen);
        }
        let mut loose = Vec::new();
        for y in 0..area.h {
            for x in 0..area.w {
                let rows = area.connected((x, y), &mut seen);
                if !rows.is_empty() {
                    loose.push(rows);
                }
            }
        }
        let mut falling = 0;
        for rows in loose {
            let (mut a, mut b) = ((usize::MAX, usize::MAX), (0, 0));
            for r in &rows {
                a = (a.0.min(r.from), a.1.min(r.y));
                b = (b.0.max(r.to), b.1.max(r.y + 1));
            }
            let (nx, ny) = (b.0 - a.0, b.1 - a.1);
            let mut cells = vec![EMPTY_CELL; nx * ny];
            for r in &rows {
                let (i, k) = (r.y * self.nx, (r.y - a.1) * nx);
                cells[k + r.from - a.0..k + r.to - a.0].copy_from_slice(&self.cells[i + r.from..i + r.to]);
                self.cells[i + r.from..i + r.to].fill(EMPTY_CELL);
                let tiles = r.y / TILE * self.nx.div_ceil(TILE);
                self.dirty[tiles + r.from / TILE..=tiles + (r.to - 1) / TILE].fill(true);
            }
            let area_mm2 = rows.iter().map(|r| r.to - r.from).sum::<usize>() as f64 * CELL * CELL;
            if area_mm2 >= 4.0 {
                falling += 1;
                self.parts.push(Part { no: self.parts.len() as u32 + 1, x0: a.0, y0: a.1, nx, ny, cells, area_mm2 });
            }
        }
        if falling == 0 {
            self.contour = Some(bbox); // left half done (hold, arc lost): the rest is searched together with this
        }
        falling
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(angle: f64) -> Sheet {
        Sheet::new(SheetSpec { x: 200.0, y: 200.0, thickness: 6.0, corner: [50.0, 50.0], angle })
    }

    fn frame(s: &mut Sheet, x: f64, y: f64, k: f64) {
        for (a, b) in [((x, y), (x + k, y)), ((x + k, y), (x + k, y + k)), ((x + k, y + k), (x, y + k)), ((x, y + k), (x, y))] {
            s.cut(a, b, 0.75, true);
        }
    }

    #[test]
    fn a_closed_contour_drops_a_part() {
        for angle in [0.0, 7.0] {
            let mut s = sheet(angle);
            frame(&mut s, 90.0, 100.0, 40.0);
            assert_eq!(s.contour_done(), 1);
            // 40 mm square, half the kerf is lost on each side: 38.5 mm
            assert!((s.parts[0].area_mm2 - 38.5 * 38.5).abs() < 40.0, "{}", s.parts[0].area_mm2);
            assert!(!s.metal_under(110.0, 120.0) && s.metal_under(150.0, 120.0));
        }
    }

    #[test]
    fn an_open_cut_drops_nothing_until_it_closes() {
        let mut s = sheet(0.0);
        s.cut((90.0, 100.0), (130.0, 100.0), 0.75, true);
        s.cut((130.0, 100.0), (130.0, 140.0), 0.75, true);
        assert_eq!(s.contour_done(), 0);
        s.cut((0.0, 0.0), (20.0, 0.0), 0.75, true);
        assert_eq!(s.contour_done(), 0);
        s.cut((130.0, 140.0), (90.0, 140.0), 0.75, true);
        s.cut((90.0, 140.0), (90.0, 100.0), 0.75, true);
        assert_eq!(s.contour_done(), 1, "the part drops when a half-finished contour is closed later");
    }

    #[test]
    fn a_hole_cut_first_stays_open_in_the_part() {
        let mut s = sheet(0.0);
        frame(&mut s, 105.0, 115.0, 10.0);
        assert_eq!(s.contour_done(), 1);
        frame(&mut s, 90.0, 100.0, 40.0);
        assert_eq!(s.contour_done(), 1);
        let area = s.parts[1].area_mm2;
        assert!((area - (38.5 * 38.5 - 11.5 * 11.5)).abs() < 60.0, "{area}");
    }

    #[test]
    fn a_moved_sheet_takes_its_cuts_along() {
        let mut s = Sheet::new(SheetSpec { x: 200.0, y: 100.0, thickness: 6.0, corner: [50.0, 50.0], angle: 0.0 });
        s.cut((100.0, 100.0), (110.0, 100.0), 1.0, true);
        s.move_to([80.0, 20.0], 0.0);
        assert!(s.metal_under(100.0, 100.0) && !s.metal_under(135.0, 70.0) && !s.metal_under(60.0, 60.0));
    }
}
