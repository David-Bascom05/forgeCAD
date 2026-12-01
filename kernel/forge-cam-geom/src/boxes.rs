//! Which boxes of a set a query box may meet: a uniform grid over f64 boxes.
//!
//! The arrangement's pair work (region::validate, boolean's meets and locations, offset::link's
//! next piece) asks of every piece against every other; each pair whose enclosing boxes are apart
//! is answered at once (no meet, not on the curve, not the same point), without touching the
//! exact context. So the pairs left out by a box test are exactly the ones those tests answer
//! "nothing" for, and asking only the rest, in the same (ascending) order, gives the same
//! results and the same context: the grid changes how many pairs are looked at, never an answer.
//! A region with thousands of pieces (a copper pour's clearance holes) is then pairs near each
//! other, not all n² of them.

/// A box: (xmin, ymin, xmax, ymax).
pub type Bx = (f64, f64, f64, f64);

/// The boxes are apart: one is wholly beyond the other on an axis (NaN is never apart).
pub fn apart(a: Bx, b: Bx) -> bool {
    a.0 > b.2 || b.0 > a.2 || a.1 > b.3 || b.1 > a.3
}

fn finite(b: Bx) -> bool {
    b.0.is_finite() && b.1.is_finite() && b.2.is_finite() && b.3.is_finite()
}

/// Below this many boxes the grid is not built: each query is every box (the same answers).
pub const MIN: usize = 48;

pub struct Grid {
    boxes: Vec<Bx>,
    x0: f64,
    y0: f64,
    cw: f64,
    ch: f64,
    nx: usize,
    ny: usize,
    cells: Vec<Vec<u32>>,
    /// Boxes in no cell (not finite, or over too many cells): a candidate of every query.
    wide: Vec<u32>,
    /// Every box a candidate (too few to bin, or no finite extent).
    all: bool,
}

impl Grid {
    pub fn new(boxes: Vec<Bx>) -> Grid {
        let n = boxes.len();
        let mut g = Grid {
            boxes,
            x0: 0.0,
            y0: 0.0,
            cw: 1.0,
            ch: 1.0,
            nx: 1,
            ny: 1,
            cells: Vec::new(),
            wide: Vec::new(),
            all: n < MIN,
        };
        if g.all {
            return g;
        }
        let (mut x0, mut y0, mut x1, mut y1) =
            (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        let mut i = 0;
        while i < n {
            let b = g.boxes[i];
            if finite(b) {
                x0 = x0.min(b.0);
                y0 = y0.min(b.1);
                x1 = x1.max(b.2);
                y1 = y1.max(b.3);
            }
            i += 1;
        }
        if !(x0 <= x1 && y0 <= y1) {
            g.all = true;
            return g;
        }
        let mut side = 1;
        while side * side < n && side < 1024 {
            side += 1;
        }
        g.x0 = x0;
        g.y0 = y0;
        g.nx = side;
        g.ny = side;
        g.cw = (x1 - x0) / side as f64;
        g.ch = (y1 - y0) / side as f64;
        if !(g.cw > 0.0) {
            g.cw = 1.0;
        }
        if !(g.ch > 0.0) {
            g.ch = 1.0;
        }
        g.cells = vec![Vec::new(); side * side];
        let most = 4 * side;
        let mut i = 0;
        while i < n {
            let b = g.boxes[i];
            if !finite(b) {
                g.wide.push(i as u32);
                i += 1;
                continue;
            }
            let (ix0, iy0, ix1, iy1) = (g.cx(b.0), g.cy(b.1), g.cx(b.2), g.cy(b.3));
            if (ix1 - ix0 + 1) * (iy1 - iy0 + 1) > most {
                g.wide.push(i as u32);
                i += 1;
                continue;
            }
            let mut y = iy0;
            while y <= iy1 {
                let mut x = ix0;
                while x <= ix1 {
                    g.cells[y * side + x].push(i as u32);
                    x += 1;
                }
                y += 1;
            }
            i += 1;
        }
        g
    }

    /// The cell column of x (monotone in x, so boxes that meet share a cell).
    fn cx(&self, x: f64) -> usize {
        let k = ((x - self.x0) / self.cw).floor();
        if !(k > 0.0) {
            0
        } else if k >= self.nx as f64 {
            self.nx - 1
        } else {
            k as usize
        }
    }
    fn cy(&self, y: f64) -> usize {
        let k = ((y - self.y0) / self.ch).floor();
        if !(k > 0.0) {
            0
        } else if k >= self.ny as f64 {
            self.ny - 1
        } else {
            k as usize
        }
    }

    pub fn len(&self) -> usize {
        self.boxes.len()
    }
    pub fn is_empty(&self) -> bool {
        self.boxes.is_empty()
    }
    pub fn get(&self, i: usize) -> Bx {
        self.boxes[i]
    }

    /// Every box not apart from q, ascending, once each.
    pub fn query(&self, q: Bx, out: &mut Vec<u32>) {
        out.clear();
        if self.all || !finite(q) {
            let mut i = 0;
            while i < self.boxes.len() {
                if !apart(q, self.boxes[i]) {
                    out.push(i as u32);
                }
                i += 1;
            }
            return;
        }
        let (ix0, iy0, ix1, iy1) = (self.cx(q.0), self.cy(q.1), self.cx(q.2), self.cy(q.3));
        let mut y = iy0;
        while y <= iy1 {
            let mut x = ix0;
            while x <= ix1 {
                let c = &self.cells[y * self.nx + x];
                let mut k = 0;
                while k < c.len() {
                    if !apart(q, self.boxes[c[k] as usize]) {
                        out.push(c[k]);
                    }
                    k += 1;
                }
                x += 1;
            }
            y += 1;
        }
        let mut k = 0;
        while k < self.wide.len() {
            if !apart(q, self.boxes[self.wide[k] as usize]) {
                out.push(self.wide[k]);
            }
            k += 1;
        }
        out.sort_unstable();
        out.dedup();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_answers_as_every_pair() {
        // a deterministic scatter of small and long boxes, NaN and infinite ones among them
        let mut s: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut boxes = Vec::new();
        let mut i = 0;
        while i < 600 {
            let (x, y) = (next() * 100.0, next() * 60.0);
            let (w, h) = if i % 37 == 0 {
                (80.0, 0.5)
            } else {
                (next() * 3.0, next() * 3.0)
            };
            boxes.push((x, y, x + w, y + h));
            i += 1;
        }
        boxes.push((f64::NAN, 0.0, 1.0, 1.0));
        boxes.push((f64::NEG_INFINITY, 2.0, 3.0, 4.0));
        let g = Grid::new(boxes.clone());
        let mut out = Vec::new();
        for q in boxes
            .iter()
            .copied()
            .chain([(-5.0, -5.0, 200.0, 200.0), (f64::NAN, 1.0, 2.0, 3.0)])
        {
            g.query(q, &mut out);
            let want: Vec<u32> = (0..boxes.len() as u32)
                .filter(|&j| !apart(q, boxes[j as usize]))
                .collect();
            assert_eq!(out, want);
        }
    }
}
