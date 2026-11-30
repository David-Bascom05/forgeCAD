//! Regions bounded by closed loops of lines and circular arcs, made exact and validated.
//!
//! Input numbers are f64, exact. A line is its two ends. An arc is its two ends, a centre *hint*
//! and its sense: the exact centre is the point on the ends' bisector nearest the hint (a
//! rational point), so the arc passes exactly through both ends and consecutive pieces share
//! their ends exactly. An arc whose ends are the same point is a full circle about the hint.
//!
//! A region is valid when: every loop closes (consecutive ends bit-equal); no piece has zero
//! length; pieces meet only at the ends they share; no vertex turns back on itself (a spike);
//! and each loop's sense matches its nesting: counter-clockwise at even depth, clockwise at odd.
//! The region is then the set on the left of every piece.
use crate::arr::{self, Curve, Piece, Pt};
use crate::real::{Ctx, R};
use std::cell::Cell;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct P2 {
    pub x: f64,
    pub y: f64,
}

pub fn p2(x: f64, y: f64) -> P2 {
    P2 { x, y }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    Line {
        a: P2,
        b: P2,
    },
    /// From a to b about (near) c; a == b: the full circle.
    Arc {
        a: P2,
        b: P2,
        c: P2,
        ccw: bool,
    },
}

impl Seg {
    pub fn start(&self) -> P2 {
        match *self {
            Seg::Line { a, .. } | Seg::Arc { a, .. } => a,
        }
    }
    pub fn end(&self) -> P2 {
        match *self {
            Seg::Line { b, .. } | Seg::Arc { b, .. } => b,
        }
    }
    pub fn reversed(&self) -> Seg {
        match *self {
            Seg::Line { a, b } => Seg::Line { a: b, b: a },
            Seg::Arc { a, b, c, ccw } => Seg::Arc {
                a: b,
                b: a,
                c,
                ccw: !ccw,
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Loop {
    pub segs: Vec<Seg>,
}

impl Loop {
    pub fn reversed(&self) -> Loop {
        let mut v = Vec::with_capacity(self.segs.len());
        let mut i = self.segs.len();
        while i > 0 {
            i -= 1;
            v.push(self.segs[i].reversed());
        }
        Loop { segs: v }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Region {
    pub loops: Vec<Loop>,
}

impl Region {
    pub fn reversed(&self) -> Region {
        let mut v = Vec::with_capacity(self.loops.len());
        let mut i = 0;
        while i < self.loops.len() {
            v.push(self.loops[i].reversed());
            i += 1;
        }
        Region { loops: v }
    }
}

/// Why a region was refused, and where.
#[derive(Clone, Debug, PartialEq)]
pub enum RegionError {
    Empty,
    /// Loop `lp`, piece `seg`: its end is not the next piece's start.
    NotClosed {
        lp: usize,
        seg: usize,
    },
    /// A piece of zero length (or an arc of zero radius).
    Degenerate {
        lp: usize,
        seg: usize,
    },
    /// Two pieces meet away from a shared end.
    Crossing {
        a: (usize, usize),
        b: (usize, usize),
        at: P2,
    },
    /// A vertex where the boundary turns straight back.
    Spike {
        lp: usize,
        seg: usize,
    },
    /// A loop whose sense does not match its nesting depth.
    Sense {
        lp: usize,
        ccw: bool,
        depth: usize,
    },
}

/// One boundary piece, exact.
#[derive(Clone, Copy, Debug)]
pub struct Elem {
    pub piece: Piece,
    pub lp: usize,
    pub seg: usize,
    /// For an arc: the radius ρ and its sense.
    pub rho: Option<R>,
    pub ccw: bool,
}

/// The exact boundary of a region: its pieces, loop by loop.
pub struct Exact {
    pub elems: Vec<Elem>,
    /// For each loop, the range of its elements.
    pub loops: Vec<(usize, usize)>,
    /// For each arc, inside_loop's split at the circle's top and bottom once decided (it does
    /// not depend on the query point): 0 not yet; else 1 + bit 0 top a cut, bit 1 bottom a
    /// cut, bit 2 the bottom before the top along the arc. Only the decisions are kept, not
    /// the points (their nodes may be released): the points are made again, the same
    /// expressions, so the same values.
    ycuts: Vec<Cell<u8>>,
}

/// Makes a region's pieces exact (no validation).
pub fn exact(cx: &mut Ctx, rg: &Region) -> Result<Exact, RegionError> {
    let mut elems = Vec::new();
    let mut loops = Vec::new();
    let mut l = 0;
    while l < rg.loops.len() {
        let lp = &rg.loops[l];
        let first = elems.len();
        let mut i = 0;
        while i < lp.segs.len() {
            let sg = lp.segs[i];
            let a = arr::pt(cx, sg.start().x, sg.start().y);
            let b = arr::pt(cx, sg.end().x, sg.end().y);
            match sg {
                Seg::Line { .. } => {
                    let d = arr::sub(cx, b, a);
                    let dd = arr::norm2(cx, d);
                    if cx.sign(dd) != Ordering::Greater {
                        return Err(RegionError::Degenerate { lp: l, seg: i });
                    }
                    elems.push(Elem {
                        piece: Piece {
                            curve: Curve::Line { p: a, d, dd },
                            s: a,
                            e: b,
                            full: false,
                            tag: elems.len() as u32,
                        },
                        lp: l,
                        seg: i,
                        rho: None,
                        ccw: true,
                    });
                }
                Seg::Arc { c, ccw, .. } => {
                    let h = arr::pt(cx, c.x, c.y);
                    let full = sg.start() == sg.end();
                    let cen = if full {
                        h
                    } else {
                        // m + t perp(b − a), t = ((h − m)·perp) / |perp|²
                        let ab = arr::add(cx, a, b);
                        let half = cx.lit(0.5);
                        let m = arr::scale(cx, ab, half);
                        let d = arr::sub(cx, b, a);
                        let dd = arr::norm2(cx, d);
                        if cx.sign(dd) != Ordering::Greater {
                            return Err(RegionError::Degenerate { lp: l, seg: i });
                        }
                        let pp = arr::perp(cx, d);
                        let hm = arr::sub(cx, h, m);
                        let num = arr::dot(cx, hm, pp);
                        let t = cx.div(num, dd);
                        let off = arr::scale(cx, pp, t);
                        arr::add(cx, m, off)
                    };
                    let ra = arr::sub(cx, a, cen);
                    let q = arr::norm2(cx, ra);
                    if cx.sign(q) != Ordering::Greater {
                        return Err(RegionError::Degenerate { lp: l, seg: i });
                    }
                    let rho = cx.sqrt(q);
                    elems.push(Elem {
                        piece: Piece {
                            curve: Curve::Circle {
                                c: cen,
                                rad: rho,
                                rad2: q,
                                ccw,
                            },
                            s: a,
                            e: b,
                            full,
                            tag: elems.len() as u32,
                        },
                        lp: l,
                        seg: i,
                        rho: Some(rho),
                        ccw,
                    });
                }
            }
            i += 1;
        }
        loops.push((first, elems.len()));
        l += 1;
    }
    let ycuts = vec![Cell::new(0); elems.len()];
    Ok(Exact { elems, loops, ycuts })
}

/// The tangent at the start (`at_end` false) or end of an element, in its direction of travel.
pub fn elem_tangent(cx: &mut Ctx, e: &Elem, at_end: bool) -> Pt {
    let x = if at_end { e.piece.e } else { e.piece.s };
    arr::tangent(cx, &e.piece, x)
}

/// Regions already validated in this process, by content: validation is a function of the
/// region's numbers alone (each decision an exact sign of expressions built from them), so a
/// region equal to one that passed passes again, and only its exact pieces need making. The
/// booleans and offsets take the same regions again and again (a stock's section, a fixture's
/// pocket). Bounded: emptied when full.
static VALID: Mutex<Option<HashMap<u64, Vec<Region>>>> = Mutex::new(None);
const VALID_MAX: usize = 4096;

pub(crate) fn content_hash(rg: &Region) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    for l in &rg.loops {
        l.segs.len().hash(&mut h);
        for sg in &l.segs {
            match *sg {
                Seg::Line { a, b } => {
                    0u8.hash(&mut h);
                    [a.x, a.y, b.x, b.y].map(f64::to_bits).hash(&mut h);
                }
                Seg::Arc { a, b, c, ccw } => {
                    1u8.hash(&mut h);
                    [a.x, a.y, b.x, b.y, c.x, c.y].map(f64::to_bits).hash(&mut h);
                    ccw.hash(&mut h);
                }
            }
        }
    }
    h.finish()
}

/// Checks that a region is valid (module doc). Returns its exact form.
pub fn validate(cx: &mut Ctx, rg: &Region) -> Result<Exact, RegionError> {
    let key = content_hash(rg);
    let known = VALID
        .lock()
        .map(|g| {
            g.as_ref()
                .and_then(|m| m.get(&key))
                .is_some_and(|v| v.contains(rg))
        })
        .unwrap_or(false);
    if known {
        return exact(cx, rg);
    }
    let ex = validate_anew(cx, rg)?;
    if let Ok(mut g) = VALID.lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() >= VALID_MAX {
            m.clear();
        }
        m.entry(key).or_default().push(rg.clone());
    }
    Ok(ex)
}

fn validate_anew(cx: &mut Ctx, rg: &Region) -> Result<Exact, RegionError> {
    if rg.loops.is_empty() {
        return Err(RegionError::Empty);
    }
    let mut l = 0;
    while l < rg.loops.len() {
        let s = &rg.loops[l].segs;
        if s.is_empty() {
            return Err(RegionError::Empty);
        }
        let mut i = 0;
        while i < s.len() {
            let next = s[(i + 1) % s.len()];
            if s[i].end() != next.start() {
                return Err(RegionError::NotClosed { lp: l, seg: i });
            }
            if let Seg::Arc { a, b, .. } = s[i]
                && a == b
                && s.len() != 1
            {
                return Err(RegionError::Degenerate { lp: l, seg: i });
            }
            i += 1;
        }
        l += 1;
    }
    let ex = exact(cx, rg)?;
    // a region of many loops: each verdict that depends on one loop, or on two, known from an
    // earlier region with those loops passes again (the memo's doc); only when every check
    // passes is that the answer. Any failure: the checks below, in order, for its first error
    if rg.loops.len() >= MEMO_LOOPS && validate_memo(cx, rg, &ex) {
        return Ok(ex);
    }
    // pieces meet only at shared ends (each pair whose coarse boxes are apart meets nowhere,
    // arr::meet's own first test: only the others are asked, in the same order)
    let n = ex.elems.len();
    let grid = coarse_grid(cx, &ex);
    let mut near: Vec<u32> = Vec::new();
    let mut i = 0;
    while i < n {
        grid.query(grid.get(i), &mut near);
        let mut c = 0;
        while c < near.len() {
            let j = near[c] as usize;
            c += 1;
            if j <= i {
                continue;
            }
            let (ei, ej) = (ex.elems[i], ex.elems[j]);
            let mut on_i = Vec::new();
            let mut on_j = Vec::new();
            arr::meet(cx, &ei.piece, &ej.piece, &mut on_i, &mut on_j);
            let mut k = 0;
            while k < on_i.len() {
                let x = on_i[k];
                if !shared_end(cx, &ex, i, j, x) {
                    return Err(RegionError::Crossing {
                        a: (ei.lp, ei.seg),
                        b: (ej.lp, ej.seg),
                        at: p2(cx.approx(x.x), cx.approx(x.y)),
                    });
                }
                k += 1;
            }
        }
        i += 1;
    }
    // no spikes
    let mut l = 0;
    while l < ex.loops.len() {
        let (a, b) = ex.loops[l];
        let mut i = a;
        while i < b {
            let nx = if i + 1 == b { a } else { i + 1 };
            if nx != i {
                let m = cx.mark();
                let tin = elem_tangent(cx, &ex.elems[i], true);
                let tout = elem_tangent(cx, &ex.elems[nx], false);
                let c = arr::cross(cx, tin, tout);
                let d = arr::dot(cx, tin, tout);
                let spike = cx.sign(c) == Ordering::Equal && cx.sign(d) == Ordering::Less;
                cx.release(m);
                if spike {
                    return Err(RegionError::Spike { lp: l, seg: i - a });
                }
            }
            i += 1;
        }
        l += 1;
    }
    // sense against depth
    // (a point whose box is apart from a loop's is outside it: inside_loop's crossings of a
    // closed loop from a point beyond its box are even, so it is not asked)
    let lboxes = loop_boxes(cx, &ex);
    let mut l = 0;
    while l < ex.loops.len() {
        let ccw = loop_ccw(cx, &ex, l);
        let mut depth = 0;
        let mut k = 0;
        while k < ex.loops.len() {
            if k != l {
                let q = ex.elems[ex.loops[l].0].piece.s;
                if !crate::boxes::apart(pt_box(cx, q), lboxes[k]) && inside_loop(cx, &ex, k, q) {
                    depth += 1;
                }
            }
            k += 1;
        }
        if ccw != (depth % 2 == 0) {
            return Err(RegionError::Sense { lp: l, ccw, depth });
        }
        l += 1;
    }
    Ok(ex)
}

/// The grid of the elements' coarse boxes (arr::meet's first test), by element.
pub fn coarse_grid(cx: &Ctx, ex: &Exact) -> crate::boxes::Grid {
    let mut b = Vec::with_capacity(ex.elems.len());
    let mut i = 0;
    while i < ex.elems.len() {
        b.push(arr::coarse_box(cx, &ex.elems[i].piece));
        i += 1;
    }
    crate::boxes::Grid::new(b)
}

/// The grid of the elements' boxes (arr::piece_box: each holds its piece), by element.
pub fn piece_grid(cx: &Ctx, ex: &Exact) -> crate::boxes::Grid {
    let mut b = Vec::with_capacity(ex.elems.len());
    let mut i = 0;
    while i < ex.elems.len() {
        b.push(arr::piece_box(cx, &ex.elems[i].piece));
        i += 1;
    }
    crate::boxes::Grid::new(b)
}

/// Each loop's box: its pieces' boxes together.
pub fn loop_boxes(cx: &Ctx, ex: &Exact) -> Vec<crate::boxes::Bx> {
    let mut out = Vec::with_capacity(ex.loops.len());
    let mut l = 0;
    while l < ex.loops.len() {
        let (a, b) = ex.loops[l];
        let mut bx = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        let mut i = a;
        while i < b {
            let p = arr::piece_box(cx, &ex.elems[i].piece);
            // (NaN carried: a box with NaN is never apart)
            bx.0 = if p.0 < bx.0 || p.0.is_nan() { p.0 } else { bx.0 };
            bx.1 = if p.1 < bx.1 || p.1.is_nan() { p.1 } else { bx.1 };
            bx.2 = if p.2 > bx.2 || p.2.is_nan() { p.2 } else { bx.2 };
            bx.3 = if p.3 > bx.3 || p.3.is_nan() { p.3 } else { bx.3 };
            i += 1;
        }
        out.push(bx);
        l += 1;
    }
    out
}

/// The point's box: its coordinates' enclosures.
pub fn pt_box(cx: &Ctx, q: Pt) -> crate::boxes::Bx {
    let (x, y) = (cx.iv(q.x), cx.iv(q.y));
    (x.lo, y.lo, x.hi, y.hi)
}

impl Exact {
    /// The exact pieces of the given loops alone (by index, ascending), as `exact` makes them
    /// for the region of those loops: the same pieces, loops and pieces renumbered.
    pub fn subset(&self, loops: &[usize]) -> Exact {
        let mut elems = Vec::new();
        let mut ranges = Vec::with_capacity(loops.len());
        let mut k = 0;
        while k < loops.len() {
            let (a, b) = self.loops[loops[k]];
            let first = elems.len();
            let mut i = a;
            while i < b {
                let mut e = self.elems[i];
                e.lp = k;
                e.piece.tag = elems.len() as u32;
                elems.push(e);
                i += 1;
            }
            ranges.push((first, elems.len()));
            k += 1;
        }
        let ycuts = vec![Cell::new(0); elems.len()];
        Exact {
            elems,
            loops: ranges,
            ycuts,
        }
    }
}

/// Every piece of the region is a line.
pub fn lines_only(rg: &Region) -> bool {
    let mut l = 0;
    while l < rg.loops.len() {
        let s = &rg.loops[l].segs;
        let mut i = 0;
        while i < s.len() {
            if matches!(s[i], Seg::Arc { .. }) {
                return false;
            }
            i += 1;
        }
        l += 1;
    }
    true
}

/// validate_anew's checks before the exact pieces: loops there, closed, no point arc.
pub fn structural(rg: &Region) -> bool {
    if rg.loops.is_empty() {
        return false;
    }
    let mut l = 0;
    while l < rg.loops.len() {
        let s = &rg.loops[l].segs;
        if s.is_empty() {
            return false;
        }
        let mut i = 0;
        while i < s.len() {
            let next = s[(i + 1) % s.len()];
            if s[i].end() != next.start() {
                return false;
            }
            if let Seg::Arc { a, b, .. } = s[i]
                && a == b
                && s.len() != 1
            {
                return false;
            }
            i += 1;
        }
        l += 1;
    }
    true
}

/// Each loop's box, for a region of lines: its vertices' (a line piece's box is its ends', and
/// a literal's enclosure is its f64), as loop_boxes gives it from the exact pieces.
pub fn line_loop_boxes(rg: &Region) -> Vec<crate::boxes::Bx> {
    let mut out = Vec::with_capacity(rg.loops.len());
    let mut l = 0;
    while l < rg.loops.len() {
        let s = &rg.loops[l].segs;
        let mut bx = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        let mut i = 0;
        while i < s.len() {
            let (a, b) = (s[i].start(), s[i].end());
            let p = (a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y));
            bx.0 = if p.0 < bx.0 || p.0.is_nan() { p.0 } else { bx.0 };
            bx.1 = if p.1 < bx.1 || p.1.is_nan() { p.1 } else { bx.1 };
            bx.2 = if p.2 > bx.2 || p.2.is_nan() { p.2 } else { bx.2 };
            bx.3 = if p.3 > bx.3 || p.3.is_nan() { p.3 } else { bx.3 };
            i += 1;
        }
        out.push(bx);
        l += 1;
    }
    out
}

/// Whether a region of lines (`structural` already true) passes every check of validate_anew,
/// with exact pieces made only for the loops `need` marks and those a memo verdict is not known
/// for (validate_memo's verdicts, by loop content). Some: it passes; the exact pieces of those
/// loops (a region of them alone, Exact::subset's numbering) and which loops they are,
/// ascending. None: a check fails, or the memo cannot be had: validate for the answer.
pub fn validate_local(
    cx: &mut Ctx,
    rg: &Region,
    lboxes: &[crate::boxes::Bx],
    need: &[bool],
) -> Option<(Exact, Vec<usize>)> {
    let nl = rg.loops.len();
    let mut hashes = Vec::with_capacity(nl);
    let mut l = 0;
    while l < nl {
        hashes.push(loop_hash(&rg.loops[l]));
        l += 1;
    }
    let mut ids = Vec::with_capacity(nl);
    let mut ccw: Vec<Option<bool>> = Vec::with_capacity(nl);
    {
        let mut g = MEMO.lock().ok()?;
        let m = g.get_or_insert_with(|| Memo {
            ids: HashMap::new(),
            held: 0,
            next: 0,
            single: HashMap::new(),
            apart: Default::default(),
            inside: HashMap::new(),
        });
        if m.held + nl > MEMO_MAX {
            m.ids.clear();
            m.single.clear();
            m.apart.clear();
            m.inside.clear();
            m.held = 0;
        }
        let mut l = 0;
        while l < nl {
            let bucket = m.ids.entry(hashes[l]).or_default();
            let mut id = None;
            let mut k = 0;
            while k < bucket.len() {
                if bucket[k].0 == rg.loops[l] {
                    id = Some(bucket[k].1);
                    break;
                }
                k += 1;
            }
            let id = match id {
                Some(id) => id,
                None => {
                    let id = m.next;
                    m.next = m.next.wrapping_add(1);
                    bucket.push((rg.loops[l].clone(), id));
                    m.held += 1;
                    id
                }
            };
            ids.push(id);
            ccw.push(m.single.get(&id).copied());
            l += 1;
        }
    }
    // the loop pairs whose boxes meet, and each loop's first point against the loops whose boxes
    // are not apart from it (as validate_memo asks them)
    let lgrid = crate::boxes::Grid::new(lboxes.to_vec());
    let mut near: Vec<u32> = Vec::new();
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    let mut asks: Vec<(usize, usize)> = Vec::new();
    let mut l = 0;
    while l < nl {
        lgrid.query(lboxes[l], &mut near);
        let mut c = 0;
        while c < near.len() {
            let k = near[c] as usize;
            if k > l {
                pairs.push((l, k));
            }
            c += 1;
        }
        let q = rg.loops[l].segs[0].start();
        lgrid.query((q.x, q.y, q.x, q.y), &mut near);
        let mut c = 0;
        while c < near.len() {
            let k = near[c] as usize;
            if k != l {
                asks.push((k, l));
            }
            c += 1;
        }
        l += 1;
    }
    let key = |a: u32, b: u32| if a < b { (a, b) } else { (b, a) };
    let mut known_pair = vec![false; pairs.len()];
    let mut known_in: Vec<Option<bool>> = vec![None; asks.len()];
    {
        let g = MEMO.lock().ok()?;
        let m = g.as_ref()?;
        let mut p = 0;
        while p < pairs.len() {
            known_pair[p] = m.apart.contains(&key(ids[pairs[p].0], ids[pairs[p].1]));
            p += 1;
        }
        let mut p = 0;
        while p < asks.len() {
            known_in[p] = m.inside.get(&(ids[asks[p].0], ids[asks[p].1])).copied();
            p += 1;
        }
    }
    // the loops given exact pieces
    let mut want = need.to_vec();
    let mut l = 0;
    while l < nl {
        if ccw[l].is_none() {
            want[l] = true;
        }
        l += 1;
    }
    let mut p = 0;
    while p < pairs.len() {
        if !known_pair[p] {
            want[pairs[p].0] = true;
            want[pairs[p].1] = true;
        }
        p += 1;
    }
    let mut p = 0;
    while p < asks.len() {
        if known_in[p].is_none() {
            want[asks[p].0] = true;
        }
        p += 1;
    }
    let mut sub: Vec<usize> = Vec::new();
    let mut pos: Vec<usize> = vec![usize::MAX; nl];
    let mut part = Region { loops: Vec::new() };
    let mut l = 0;
    while l < nl {
        if want[l] {
            pos[l] = sub.len();
            sub.push(l);
            part.loops.push(rg.loops[l].clone());
        }
        l += 1;
    }
    let ex = exact(cx, &part).ok()?;
    let grid = coarse_grid(cx, &ex);
    // each new loop alone: its pieces meet only at shared ends, no spike; its sense
    let mut fresh: Vec<(u32, bool)> = Vec::new();
    let mut l = 0;
    while l < nl {
        if ccw[l].is_some() {
            l += 1;
            continue;
        }
        let (a, b) = ex.loops[pos[l]];
        let mut i = a;
        while i < b {
            grid.query(grid.get(i), &mut near);
            let mut c = 0;
            while c < near.len() {
                let j = near[c] as usize;
                c += 1;
                if j <= i || j >= b {
                    continue;
                }
                let mut on_i = Vec::new();
                let mut on_j = Vec::new();
                arr::meet(cx, &ex.elems[i].piece, &ex.elems[j].piece, &mut on_i, &mut on_j);
                let mut k = 0;
                while k < on_i.len() {
                    if !shared_end(cx, &ex, i, j, on_i[k]) {
                        return None;
                    }
                    k += 1;
                }
            }
            let nx = if i + 1 == b { a } else { i + 1 };
            if nx != i {
                let m = cx.mark();
                let tin = elem_tangent(cx, &ex.elems[i], true);
                let tout = elem_tangent(cx, &ex.elems[nx], false);
                let c = arr::cross(cx, tin, tout);
                let d = arr::dot(cx, tin, tout);
                let spike = cx.sign(c) == Ordering::Equal && cx.sign(d) == Ordering::Less;
                cx.release(m);
                if spike {
                    return None;
                }
            }
            i += 1;
        }
        let w = loop_ccw(cx, &ex, pos[l]);
        ccw[l] = Some(w);
        fresh.push((ids[l], w));
        l += 1;
    }
    // loops whose boxes meet: their pieces meet nowhere
    let mut new_pairs: Vec<(u32, u32)> = Vec::new();
    let mut p = 0;
    while p < pairs.len() {
        if known_pair[p] {
            p += 1;
            continue;
        }
        let (l, k) = pairs[p];
        let (a, b) = ex.loops[pos[l]];
        let (ka, kb) = ex.loops[pos[k]];
        let mut i = a;
        while i < b {
            grid.query(grid.get(i), &mut near);
            let mut c = 0;
            while c < near.len() {
                let j = near[c] as usize;
                c += 1;
                if j < ka || j >= kb {
                    continue;
                }
                let mut on_i = Vec::new();
                let mut on_j = Vec::new();
                arr::meet(cx, &ex.elems[i].piece, &ex.elems[j].piece, &mut on_i, &mut on_j);
                if !on_i.is_empty() {
                    return None;
                }
            }
            i += 1;
        }
        new_pairs.push(key(ids[l], ids[k]));
        p += 1;
    }
    // sense against depth
    let mut depth = vec![0usize; nl];
    let mut new_in: Vec<((u32, u32), bool)> = Vec::new();
    let mut p = 0;
    while p < asks.len() {
        let (k, l) = asks[p];
        let inside = match known_in[p] {
            Some(v) => v,
            None => {
                let s = rg.loops[l].segs[0].start();
                let q = arr::pt(cx, s.x, s.y);
                let v = inside_loop(cx, &ex, pos[k], q);
                new_in.push(((ids[k], ids[l]), v));
                v
            }
        };
        if inside {
            depth[l] += 1;
        }
        p += 1;
    }
    let mut l = 0;
    while l < nl {
        if ccw[l] != Some(depth[l].is_multiple_of(2)) {
            return None;
        }
        l += 1;
    }
    if let Ok(mut g) = MEMO.lock()
        && let Some(m) = g.as_mut()
    {
        let mut k = 0;
        while k < fresh.len() {
            m.single.insert(fresh[k].0, fresh[k].1);
            k += 1;
        }
        let mut k = 0;
        while k < new_pairs.len() {
            m.apart.insert(new_pairs[k]);
            k += 1;
        }
        let mut k = 0;
        while k < new_in.len() {
            m.inside.insert(new_in[k].0, new_in[k].1);
            k += 1;
        }
    }
    Some((ex, sub))
}

/// Below this many loops a region is validated whole (each time it is new).
const MEMO_LOOPS: usize = 8;

/// Verdicts of validation that depend on one loop's or two loops' numbers alone, by loop
/// content. A loop passes alone (its pieces meet only at shared ends, no spike) with the same
/// sense in any region; two loops' pieces meet nowhere, and a loop's first point is inside
/// another or not, in any region holding both. A copper pour minus clearance after clearance
/// is a region of the same loops but one each time: its new loops are checked, the rest known.
/// Bounded: emptied when MEMO_MAX loops are held.
struct Memo {
    ids: HashMap<u64, Vec<(Loop, u32)>>,
    held: usize,
    next: u32,
    /// The loop passed alone; its sense (counter-clockwise).
    single: HashMap<u32, bool>,
    /// The two loops' pieces meet nowhere (lesser id first).
    apart: std::collections::HashSet<(u32, u32)>,
    /// (k, l): loop l's first point is inside loop k.
    inside: HashMap<(u32, u32), bool>,
}
static MEMO: Mutex<Option<Memo>> = Mutex::new(None);
const MEMO_MAX: usize = 1 << 17;

fn loop_hash(l: &Loop) -> u64 {
    // (a word at a time, Fx's mix: the memo compares each hit's loop whole, so a collision costs
    // a comparison, never a verdict)
    let mix = |h: u64, w: u64| (h.rotate_left(5) ^ w).wrapping_mul(0x517c_c1b7_2722_0a95);
    let mut h = mix(0, l.segs.len() as u64);
    let mut i = 0;
    while i < l.segs.len() {
        match l.segs[i] {
            Seg::Line { a, b } => {
                h = mix(h, 0);
                h = mix(h, a.x.to_bits());
                h = mix(h, a.y.to_bits());
                h = mix(h, b.x.to_bits());
                h = mix(h, b.y.to_bits());
            }
            Seg::Arc { a, b, c, ccw } => {
                h = mix(h, 1 + u64::from(ccw));
                h = mix(h, a.x.to_bits());
                h = mix(h, a.y.to_bits());
                h = mix(h, b.x.to_bits());
                h = mix(h, b.y.to_bits());
                h = mix(h, c.x.to_bits());
                h = mix(h, c.y.to_bits());
            }
        }
        i += 1;
    }
    h
}

/// Whether the region passes every check of validate_anew (after `exact`), from the memo's
/// verdicts and the checks it does not hold. false: some check fails (or the memo is
/// unavailable): the caller runs the checks in order for the first error.
fn validate_memo(cx: &mut Ctx, rg: &Region, ex: &Exact) -> bool {
    let nl = rg.loops.len();
    let mut hashes = Vec::with_capacity(nl);
    let mut l = 0;
    while l < nl {
        hashes.push(loop_hash(&rg.loops[l]));
        l += 1;
    }
    // the loops' ids, and which passed alone
    let mut ids = Vec::with_capacity(nl);
    let mut ccw: Vec<Option<bool>> = Vec::with_capacity(nl);
    {
        let Ok(mut g) = MEMO.lock() else {
            return false;
        };
        let m = g.get_or_insert_with(|| Memo {
            ids: HashMap::new(),
            held: 0,
            next: 0,
            single: HashMap::new(),
            apart: Default::default(),
            inside: HashMap::new(),
        });
        if m.held + nl > MEMO_MAX {
            m.ids.clear();
            m.single.clear();
            m.apart.clear();
            m.inside.clear();
            m.held = 0;
        }
        let mut l = 0;
        while l < nl {
            let bucket = m.ids.entry(hashes[l]).or_default();
            let mut id = None;
            let mut k = 0;
            while k < bucket.len() {
                if bucket[k].0 == rg.loops[l] {
                    id = Some(bucket[k].1);
                    break;
                }
                k += 1;
            }
            let id = match id {
                Some(id) => id,
                None => {
                    let id = m.next;
                    m.next = m.next.wrapping_add(1);
                    bucket.push((rg.loops[l].clone(), id));
                    m.held += 1;
                    id
                }
            };
            ids.push(id);
            ccw.push(m.single.get(&id).copied());
            l += 1;
        }
    }
    let grid = coarse_grid(cx, ex);
    let mut near: Vec<u32> = Vec::new();
    // each new loop alone: its pieces meet only at shared ends, no spike; its sense
    let mut fresh: Vec<(u32, bool)> = Vec::new();
    let mut l = 0;
    while l < nl {
        if ccw[l].is_some() {
            l += 1;
            continue;
        }
        let (a, b) = ex.loops[l];
        let mut i = a;
        while i < b {
            grid.query(grid.get(i), &mut near);
            let mut c = 0;
            while c < near.len() {
                let j = near[c] as usize;
                c += 1;
                if j <= i || j >= b {
                    continue;
                }
                let (ei, ej) = (ex.elems[i], ex.elems[j]);
                let mut on_i = Vec::new();
                let mut on_j = Vec::new();
                arr::meet(cx, &ei.piece, &ej.piece, &mut on_i, &mut on_j);
                let mut k = 0;
                while k < on_i.len() {
                    if !shared_end(cx, ex, i, j, on_i[k]) {
                        return false;
                    }
                    k += 1;
                }
            }
            let nx = if i + 1 == b { a } else { i + 1 };
            if nx != i {
                let m = cx.mark();
                let tin = elem_tangent(cx, &ex.elems[i], true);
                let tout = elem_tangent(cx, &ex.elems[nx], false);
                let c = arr::cross(cx, tin, tout);
                let d = arr::dot(cx, tin, tout);
                let spike = cx.sign(c) == Ordering::Equal && cx.sign(d) == Ordering::Less;
                cx.release(m);
                if spike {
                    return false;
                }
            }
            i += 1;
        }
        let w = loop_ccw(cx, ex, l);
        ccw[l] = Some(w);
        fresh.push((ids[l], w));
        l += 1;
    }
    // loops whose boxes meet: their pieces meet nowhere (a meet of two loops' pieces is never a
    // shared end); boxes apart meet nowhere (arr::meet's own first test)
    let lboxes = loop_boxes(cx, ex);
    let lgrid = crate::boxes::Grid::new(lboxes.clone());
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    let mut l = 0;
    while l < nl {
        lgrid.query(lboxes[l], &mut near);
        let mut c = 0;
        while c < near.len() {
            let k = near[c] as usize;
            if k > l {
                pairs.push((l, k));
            }
            c += 1;
        }
        l += 1;
    }
    // each loop's first point against the loops whose boxes are not apart from it
    let mut asks: Vec<(usize, usize)> = Vec::new();
    let mut l = 0;
    while l < nl {
        let q = ex.elems[ex.loops[l].0].piece.s;
        lgrid.query(pt_box(cx, q), &mut near);
        let mut c = 0;
        while c < near.len() {
            let k = near[c] as usize;
            if k != l {
                asks.push((k, l));
            }
            c += 1;
        }
        l += 1;
    }
    let key = |a: u32, b: u32| if a < b { (a, b) } else { (b, a) };
    let mut known_pair = vec![false; pairs.len()];
    let mut known_in: Vec<Option<bool>> = vec![None; asks.len()];
    if let Ok(g) = MEMO.lock()
        && let Some(m) = g.as_ref()
    {
        let mut p = 0;
        while p < pairs.len() {
            known_pair[p] = m.apart.contains(&key(ids[pairs[p].0], ids[pairs[p].1]));
            p += 1;
        }
        let mut p = 0;
        while p < asks.len() {
            known_in[p] = m.inside.get(&(ids[asks[p].0], ids[asks[p].1])).copied();
            p += 1;
        }
    }
    let mut new_pairs: Vec<(u32, u32)> = Vec::new();
    let mut p = 0;
    while p < pairs.len() {
        if known_pair[p] {
            p += 1;
            continue;
        }
        let (l, k) = pairs[p];
        let (a, b) = ex.loops[l];
        let (ka, kb) = ex.loops[k];
        let mut i = a;
        while i < b {
            grid.query(grid.get(i), &mut near);
            let mut c = 0;
            while c < near.len() {
                let j = near[c] as usize;
                c += 1;
                if j < ka || j >= kb {
                    continue;
                }
                let mut on_i = Vec::new();
                let mut on_j = Vec::new();
                arr::meet(cx, &ex.elems[i].piece, &ex.elems[j].piece, &mut on_i, &mut on_j);
                if !on_i.is_empty() {
                    return false;
                }
            }
            i += 1;
        }
        new_pairs.push(key(ids[l], ids[k]));
        p += 1;
    }
    // sense against depth
    let mut depth = vec![0usize; nl];
    let mut new_in: Vec<((u32, u32), bool)> = Vec::new();
    let mut p = 0;
    while p < asks.len() {
        let (k, l) = asks[p];
        let inside = match known_in[p] {
            Some(v) => v,
            None => {
                let q = ex.elems[ex.loops[l].0].piece.s;
                let v = inside_loop(cx, ex, k, q);
                new_in.push(((ids[k], ids[l]), v));
                v
            }
        };
        if inside {
            depth[l] += 1;
        }
        p += 1;
    }
    let mut l = 0;
    while l < nl {
        if ccw[l] != Some(depth[l].is_multiple_of(2)) {
            return false;
        }
        l += 1;
    }
    if let Ok(mut g) = MEMO.lock()
        && let Some(m) = g.as_mut()
    {
        let mut k = 0;
        while k < fresh.len() {
            m.single.insert(fresh[k].0, fresh[k].1);
            k += 1;
        }
        let mut k = 0;
        while k < new_pairs.len() {
            m.apart.insert(new_pairs[k]);
            k += 1;
        }
        let mut k = 0;
        while k < new_in.len() {
            m.inside.insert(new_in[k].0, new_in[k].1);
            k += 1;
        }
    }
    true
}

/// Whether x is an end that elements i and j share as neighbours in a loop.
fn shared_end(cx: &mut Ctx, ex: &Exact, i: usize, j: usize, x: Pt) -> bool {
    let (ei, ej) = (&ex.elems[i], &ex.elems[j]);
    if ei.lp != ej.lp {
        return false;
    }
    let (a, b) = ex.loops[ei.lp];
    let next = |k: usize| if k + 1 == b { a } else { k + 1 };
    // i's end is j's start, or j's end is i's start
    (next(i) == j && arr::same(cx, x, ei.piece.e)) || (next(j) == i && arr::same(cx, x, ej.piece.e))
}

/// The sense of loop l, read at its lowest-leftmost point.
pub fn loop_ccw(cx: &mut Ctx, ex: &Exact, l: usize) -> bool {
    let (a, b) = ex.loops[l];
    if b - a == 1 && ex.elems[a].piece.full {
        return ex.elems[a].ccw;
    }
    // candidates: each element's start (a vertex), and each arc's leftmost circle point if inside
    // its span (strictly)
    let mut best: Option<(Pt, usize, bool)> = None; // point, element, is a vertex (start of elem)
    let mut i = a;
    while i < b {
        let e = ex.elems[i];
        let cands: [(Option<Pt>, bool); 2] = [
            (Some(e.piece.s), true),
            (
                match (e.piece.curve, e.rho) {
                    (Curve::Circle { c, .. }, Some(rho)) => {
                        let x = cx.sub(c.x, rho);
                        let lpnt = Pt { x, y: c.y };
                        if arr::on_span(cx, &e.piece, lpnt)
                            && !arr::same(cx, lpnt, e.piece.s)
                            && !arr::same(cx, lpnt, e.piece.e)
                        {
                            Some(lpnt)
                        } else {
                            None
                        }
                    }
                    _ => None,
                },
                false,
            ),
        ];
        let mut k = 0;
        while k < 2 {
            if let (Some(p), vert) = cands[k] {
                let better = match best {
                    None => true,
                    Some((q, _, _)) => {
                        let ox = cx.cmp(p.x, q.x);
                        ox == Ordering::Less || (ox == Ordering::Equal && cx.cmp(p.y, q.y) == Ordering::Less)
                    }
                };
                if better {
                    best = Some((p, i, vert));
                }
            }
            k += 1;
        }
        i += 1;
    }
    let (_, i, vert) = best.unwrap();
    if !vert {
        return ex.elems[i].ccw;
    }
    let prev = if i == a { b - 1 } else { i - 1 };
    let m = cx.mark();
    let tin = elem_tangent(cx, &ex.elems[prev], true);
    let tout = elem_tangent(cx, &ex.elems[i], false);
    let c = arr::cross(cx, tin, tout);
    let s = cx.sign(c);
    cx.release(m);
    match s {
        Ordering::Greater => true,
        Ordering::Less => false,
        Ordering::Equal => {
            if ex.elems[i].rho.is_some() {
                ex.elems[i].ccw
            } else {
                ex.elems[prev].ccw
            }
        }
    }
}

/// Whether q (not on loop l) is inside loop l, by a ray to +x with the half-open rule.
pub fn inside_loop(cx: &mut Ctx, ex: &Exact, l: usize, q: Pt) -> bool {
    let (a, b) = ex.loops[l];
    let mut odd = false;
    let mut i = a;
    while i < b {
        let e = ex.elems[i];
        let m = cx.mark();
        match e.piece.curve {
            Curve::Line { .. } => {
                if crosses_line(cx, e.piece.s, e.piece.e, q) {
                    odd = !odd;
                }
            }
            Curve::Circle { c, rad, ccw, .. } => {
                // the y-monotone parts, split at the circle's top and bottom
                let top = Pt {
                    x: c.x,
                    y: cx.add(c.y, rad),
                };
                let bot = Pt {
                    x: c.x,
                    y: cx.sub(c.y, rad),
                };
                let tb = [top, bot];
                let mut known = ex.ycuts[i].get();
                if known == 0 {
                    let mut cuts: Vec<Pt> = Vec::new();
                    let mut bits = 0u8;
                    let mut k = 0;
                    while k < 2 {
                        if arr::on_span(cx, &e.piece, tb[k]) && !arr::same(cx, tb[k], e.piece.s) {
                            cuts.push(tb[k]);
                            bits |= 1 << k;
                        }
                        k += 1;
                    }
                    arr::sort_along(cx, &e.piece, &mut cuts);
                    // two cuts are the circle's top and bottom, distinct (ρ > 0): both stay
                    if cuts.len() == 2 && cuts[0] == bot {
                        bits |= 4;
                    }
                    known = 1 + bits;
                    ex.ycuts[i].set(known);
                }
                let bits = known - 1;
                let mut cuts: Vec<Pt> = Vec::new();
                if bits & 4 != 0 {
                    cuts.push(bot);
                    cuts.push(top);
                } else {
                    let mut k = 0;
                    while k < 2 {
                        if bits & (1 << k) != 0 {
                            cuts.push(tb[k]);
                        }
                        k += 1;
                    }
                }
                let mut pts = vec![e.piece.s];
                let mut k = 0;
                while k < cuts.len() {
                    pts.push(cuts[k]);
                    k += 1;
                }
                pts.push(e.piece.e);
                let mut k = 0;
                while k + 1 < pts.len() {
                    if crosses_arc_part(cx, c, rad, ccw, pts[k], pts[k + 1], q) {
                        odd = !odd;
                    }
                    k += 1;
                }
            }
        }
        cx.release(m);
        i += 1;
    }
    odd
}

fn crosses_line(cx: &mut Ctx, a: Pt, b: Pt, q: Pt) -> bool {
    let ua = cx.cmp(a.y, q.y) == Ordering::Greater;
    let ub = cx.cmp(b.y, q.y) == Ordering::Greater;
    if ua == ub {
        return false;
    }
    let d = arr::sub(cx, b, a);
    let w = arr::sub(cx, q, a);
    let c = arr::cross(cx, d, w);
    let s = cx.sign(c);
    // upward edge: the crossing is right of q iff q is left of it
    if ub {
        s == Ordering::Greater
    } else {
        s == Ordering::Less
    }
}

fn crosses_arc_part(cx: &mut Ctx, c: Pt, rad: R, ccw: bool, u: Pt, w: Pt, q: Pt) -> bool {
    let uu = cx.cmp(u.y, q.y) == Ordering::Greater;
    let uw = cx.cmp(w.y, q.y) == Ordering::Greater;
    if uu == uw {
        return false;
    }
    // which half of the circle the part is on
    let su = cx.cmp(u.x, c.x);
    let sw = cx.cmp(w.x, c.x);
    let right = if su != Ordering::Equal {
        su == Ordering::Greater
    } else if sw != Ordering::Equal {
        sw == Ordering::Greater
    } else {
        // top to bottom: counter-clockwise goes round the left
        let down = cx.cmp(w.y, u.y) == Ordering::Less;
        down != ccw
    };
    // the crossing's x: c.x ± sqrt(rad² − (q.y − c.y)²)
    let dy = cx.sub(q.y, c.y);
    let dy2 = cx.sqr(dy);
    let r2 = cx.sqr(rad);
    let h2 = cx.sub(r2, dy2);
    let h = cx.sqrt(h2);
    let x = if right { cx.add(c.x, h) } else { cx.sub(c.x, h) };
    cx.cmp(x, q.x) == Ordering::Greater
}

#[cfg(test)]
pub fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Loop {
    let (a, b, c, d) = (p2(x0, y0), p2(x1, y0), p2(x1, y1), p2(x0, y1));
    Loop {
        segs: vec![
            Seg::Line { a, b },
            Seg::Line { a: b, b: c },
            Seg::Line { a: c, b: d },
            Seg::Line { a: d, b: a },
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates() {
        let mut cx = Ctx::new();
        let sq = Region {
            loops: vec![rect(0.0, 0.0, 10.0, 10.0)],
        };
        assert!(validate(&mut cx, &sq).is_ok());
        // reversed alone: wrong sense
        assert!(matches!(
            validate(&mut cx, &sq.reversed()),
            Err(RegionError::Sense { .. })
        ));
        // with a clockwise island
        let hole = Loop {
            segs: vec![Seg::Arc {
                a: p2(6.0, 5.0),
                b: p2(6.0, 5.0),
                c: p2(5.0, 5.0),
                ccw: false,
            }],
        };
        let r2 = Region {
            loops: vec![rect(0.0, 0.0, 10.0, 10.0), hole.clone()],
        };
        assert!(validate(&mut cx, &r2).is_ok());
        // an island crossing the outside
        let bad = Loop {
            segs: vec![Seg::Arc {
                a: p2(11.0, 5.0),
                b: p2(11.0, 5.0),
                c: p2(9.0, 5.0),
                ccw: false,
            }],
        };
        assert!(matches!(
            validate(
                &mut cx,
                &Region {
                    loops: vec![rect(0.0, 0.0, 10.0, 10.0), bad]
                }
            ),
            Err(RegionError::Crossing { .. })
        ));
        // a rounded slot: lines and half circles, tangent at every joint
        let slot = Loop {
            segs: vec![
                Seg::Line {
                    a: p2(0.0, 0.0),
                    b: p2(10.0, 0.0),
                },
                Seg::Arc {
                    a: p2(10.0, 0.0),
                    b: p2(10.0, 4.0),
                    c: p2(10.0, 2.0),
                    ccw: true,
                },
                Seg::Line {
                    a: p2(10.0, 4.0),
                    b: p2(0.0, 4.0),
                },
                Seg::Arc {
                    a: p2(0.0, 4.0),
                    b: p2(0.0, 0.0),
                    c: p2(0.0, 2.0),
                    ccw: true,
                },
            ],
        };
        assert!(
            validate(
                &mut cx,
                &Region {
                    loops: vec![slot.clone()]
                }
            )
            .is_ok()
        );
        assert!(matches!(
            validate(
                &mut cx,
                &Region {
                    loops: vec![slot.reversed()]
                }
            ),
            Err(RegionError::Sense { .. })
        ));
    }
}
