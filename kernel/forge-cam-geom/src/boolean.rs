//! Exact booleans of line/arc regions: union, difference, intersection.
//!
//! The arrangement of the two boundaries (offset.rs's machinery): every meet found exactly, every
//! piece split there, and each split piece kept or dropped by where a rational point inside it
//! lies against the other region: inside, outside, or on its boundary (then by whether the two
//! boundaries run the same way there). The kept pieces link into loops with the result on their
//! left. One rule per case, no tolerance:
//!
//! | op | a piece of A is kept when it is | a piece of B is kept when it is |
//! |---|---|---|
//! | A ∪ B | outside B, or on ∂B the same way | outside A |
//! | A ∩ B | inside B, or on ∂B the same way | inside A |
//! | A − B | outside B, or on ∂B the opposite way | inside A, reversed |
use crate::arr::{self, Curve, Piece, Pt};
use crate::offset::{OLoop, OffsetError};
use crate::real::Ctx;
use crate::region::{self, Exact, Region, RegionError};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Union,
    Inter,
    Diff,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Where {
    In,
    Out,
    Same,
    Opposite,
}

fn on_curve(cx: &mut Ctx, pc: &Piece, q: Pt) -> bool {
    let m = cx.mark();
    let on = match pc.curve {
        Curve::Line { p, d, .. } => {
            let v = arr::sub(cx, q, p);
            let c = arr::cross(cx, d, v);
            cx.sign(c) == Ordering::Equal
        }
        Curve::Circle { c, rad2, .. } => {
            let v = arr::sub(cx, q, c);
            let n = arr::norm2(cx, v);
            cx.cmp(n, rad2) == Ordering::Equal
        }
    };
    let r = on && arr::on_span(cx, pc, q);
    cx.release(m);
    r
}

/// A region's boxes for locate: each piece's and each loop's.
struct Locator {
    pieces: crate::boxes::Grid,
    loops: Vec<crate::boxes::Bx>,
}
impl Locator {
    fn new(cx: &Ctx, ex: &Exact) -> Locator {
        Locator {
            pieces: region::piece_grid(cx, ex),
            loops: region::loop_boxes(cx, ex),
        }
    }
    /// The region's box: its loops' together (NaN carried: then never apart).
    fn whole(&self) -> crate::boxes::Bx {
        let mut bx = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        let mut l = 0;
        while l < self.loops.len() {
            let p = self.loops[l];
            bx.0 = if p.0 < bx.0 || p.0.is_nan() { p.0 } else { bx.0 };
            bx.1 = if p.1 < bx.1 || p.1.is_nan() { p.1 } else { bx.1 };
            bx.2 = if p.2 > bx.2 || p.2.is_nan() { p.2 } else { bx.2 };
            bx.3 = if p.3 > bx.3 || p.3.is_nan() { p.3 } else { bx.3 };
            l += 1;
        }
        bx
    }
}

/// Where q (a point inside the piece `pc`) is against the region `ex`.
/// (Only the pieces whose boxes hold q's can have q on them, and only the loops whose boxes do
/// can hold it: the others answer "no" in either test, so they are not asked.)
fn locate(cx: &mut Ctx, ex: &Exact, boxes: &Locator, q: Pt, pc: &Piece) -> Where {
    let qb = region::pt_box(cx, q);
    let mut near: Vec<u32> = Vec::new();
    boxes.pieces.query(qb, &mut near);
    let mut c = 0;
    while c < near.len() {
        let i = near[c] as usize;
        c += 1;
        let e = ex.elems[i].piece;
        // the same circle (one centre, one squared radius, as expressions): q, on pc, is on e's
        // circle by construction, and the pieces run the same way exactly when their senses
        // agree; only the span is left to decide
        if let (
            Curve::Circle {
                c: c1,
                rad2: q1,
                ccw: w1,
                ..
            },
            Curve::Circle {
                c: c2,
                rad2: q2,
                ccw: w2,
                ..
            },
        ) = (pc.curve, e.curve)
            && c1 == c2
            && q1 == q2
        {
            if arr::on_span(cx, &e, q) {
                return if w1 == w2 { Where::Same } else { Where::Opposite };
            }
            continue;
        }
        if on_curve(cx, &e, q) {
            let m = cx.mark();
            let (t1, t2) = (arr::tangent(cx, pc, q), arr::tangent(cx, &e, q));
            let d = arr::dot(cx, t1, t2);
            let s = cx.sign(d);
            cx.release(m);
            return if s == Ordering::Greater {
                Where::Same
            } else {
                Where::Opposite
            };
        }
    }
    let mut odd = false;
    let mut l = 0;
    while l < ex.loops.len() {
        if !crate::boxes::apart(qb, boxes.loops[l]) && region::inside_loop(cx, ex, l, q) {
            odd = !odd;
        }
        l += 1;
    }
    if odd { Where::In } else { Where::Out }
}

fn reversed(cx: &mut Ctx, p: &Piece) -> Piece {
    match p.curve {
        Curve::Line { d, dd, .. } => {
            let nd = Pt {
                x: cx.neg(d.x),
                y: cx.neg(d.y),
            };
            Piece {
                curve: Curve::Line { p: p.e, d: nd, dd },
                s: p.e,
                e: p.s,
                full: p.full,
                tag: p.tag,
            }
        }
        Curve::Circle { c, rad, rad2, ccw } => Piece {
            curve: Curve::Circle {
                c,
                rad,
                rad2,
                ccw: !ccw,
            },
            s: p.e,
            e: p.s,
            full: p.full,
            tag: p.tag,
        },
    }
}

type Made = HashMap<(u64, u64, u8), Vec<(Region, Region, Result<Vec<OLoop>, OffsetError>)>>;

/// Booleans already made in this process, by the operands' content and the operation: a
/// function of those numbers alone (each decision an exact sign), so a repeat has the same
/// result. The in-process stock's material at a height is made again for its faces and for the
/// leftover. Bounded: emptied when full.
static MADE: Mutex<Option<Made>> = Mutex::new(None);
const MADE_MAX: usize = 512;
const MADE_LOOPS: usize = 64;

/// The boolean of two valid regions (their loops with the region on the left), as loops.
pub fn boolean(a: &Region, b: &Region, op: Op) -> Result<Vec<OLoop>, OffsetError> {
    // a region of many loops of lines (a copper pour) is made anew: such a boolean is seldom
    // asked twice, and keeping it would hash and copy the whole region each time
    if a.loops.len() >= MADE_LOOPS && region::lines_only(a) {
        return boolean_anew(a, b, op);
    }
    let key = (region::content_hash(a), region::content_hash(b), op as u8);
    let known = MADE.lock().ok().and_then(|g| {
        g.as_ref()?
            .get(&key)?
            .iter()
            .find(|(x, y, _)| x == a && y == b)
            .map(|(_, _, o)| o.clone())
    });
    if let Some(o) = known {
        return o;
    }
    let o = boolean_anew(a, b, op);
    if let Ok(mut g) = MADE.lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() >= MADE_MAX {
            m.clear();
        }
        m.entry(key).or_default().push((a.clone(), b.clone(), o.clone()));
    }
    o
}

fn boolean_anew(a: &Region, b: &Region, op: Op) -> Result<Vec<OLoop>, OffsetError> {
    if let Some(o) = boolean_local(a, b, op) {
        return o;
    }
    // (an arrangement makes 2 to 8 nodes a segment: room for 8, so it seldom grows)
    let segs: usize = a.loops.iter().chain(&b.loops).map(|l| l.segs.len()).sum();
    let mut cx = Ctx::with_capacity(8 * segs);
    let ea = region::validate(&mut cx, a).map_err(OffsetError::Region)?;
    let eb = region::validate(&mut cx, b).map_err(OffsetError::Region)?;
    let kept = pieces_of(&arrange(&mut cx, &ea, &eb, op));
    let mut out = Vec::new();
    let links = crate::offset::link_starts(&mut cx, &kept)?;
    let mut k = 0;
    while k < links.len() {
        out.push(links[k].1.clone());
        k += 1;
    }
    Ok(out)
}

/// Below this many loops in A the boolean is made whole.
const LOCAL_LOOPS: usize = 16;

/// A − B, A ∪ B or A ∩ B when most of A is far from B: a copper pour (hundreds of loops) less
/// one clearance. Each loop of A whose box is apart from B's box ("far") meets B nowhere, and
/// every point of it is outside B: whole_boolean keeps each of its pieces as it is (A − B, A ∪ B)
/// or drops them all (A ∩ B), and links it, alone, into the loop it was (no other kept piece
/// starts at its points: A's loops share none, B's pieces are inside B's box). So the far loops
/// are given out as their rounded selves, and only the rest of A (the near loops) is arranged
/// with B, exactly; the loops come out in the order whole_boolean's link finds them, by where
/// each one's first piece is in its kept list. A is validated as a whole, from the memo of
/// verdicts by loop (region::validate_local), with exact pieces made only for the loops a
/// verdict is not known for. None when A is small, has an arc (an arc's box is the exact
/// centre's), has no far loop, or anything fails: the whole boolean then, for the same answer
/// or the same first error.
fn boolean_local(a: &Region, b: &Region, op: Op) -> Option<Result<Vec<OLoop>, OffsetError>> {
    let nl = a.loops.len();
    if nl < LOCAL_LOOPS || !region::lines_only(a) || !region::structural(a) {
        return None;
    }
    let mut cx = Ctx::new();
    let eb = region::validate(&mut cx, b).ok()?;
    let boxb = Locator::new(&cx, &eb).whole();
    let lboxes = region::line_loop_boxes(a);
    let mut far = vec![false; nl];
    let mut any = false;
    let mut l = 0;
    while l < nl {
        let bx = lboxes[l];
        far[l] = crate::boxes::apart(bx, boxb)
            && bx.0.is_finite()
            && bx.1.is_finite()
            && bx.2.is_finite()
            && bx.3.is_finite();
        any |= far[l];
        l += 1;
    }
    if !any {
        return None;
    }
    let mut near = vec![false; nl];
    let mut l = 0;
    while l < nl {
        near[l] = !far[l];
        l += 1;
    }
    let (ex, sub) = region::validate_local(&mut cx, a, &lboxes, &near)?;
    // the near loops' exact pieces, alone
    let mut tl: Vec<usize> = Vec::new();
    let mut t_of: Vec<usize> = Vec::new();
    let mut k = 0;
    while k < sub.len() {
        if near[sub[k]] {
            tl.push(k);
            t_of.push(sub[k]);
        }
        k += 1;
    }
    let ea = ex.subset(&tl);
    let kept = arrange(&mut cx, &ea, &eb, op);
    let na = ea.elems.len();
    // each kept piece's place in whole_boolean's kept list, as (A's loop, or nl for B; index)
    let links = match crate::offset::link_starts(&mut cx, &pieces_of(&kept)) {
        Ok(v) => v,
        Err(e) => return Some(Err(e)),
    };
    let mut placed: Vec<((usize, usize), OLoop)> = Vec::with_capacity(links.len() + nl);
    let mut k = 0;
    while k < links.len() {
        let (start, ref lp) = links[k];
        let from = kept[start].1;
        let rank = if from < na { t_of[ea.elems[from].lp] } else { nl };
        placed.push(((rank, start + 1), lp.clone()));
        k += 1;
    }
    if op != Op::Inter {
        let mut l = 0;
        while l < nl {
            if far[l] {
                placed.push(((l, 0), crate::offset::line_loop(&a.loops[l].segs)));
            }
            l += 1;
        }
    }
    placed.sort_by_key(|p| p.0);
    let mut out = Vec::with_capacity(placed.len());
    let mut k = 0;
    while k < placed.len() {
        out.push(placed[k].1.clone());
        k += 1;
    }
    Some(Ok(out))
}

fn pieces_of(kept: &[(Piece, usize)]) -> Vec<Piece> {
    let mut v = Vec::with_capacity(kept.len());
    let mut k = 0;
    while k < kept.len() {
        v.push(kept[k].0);
        k += 1;
    }
    v
}

/// The arrangement of A's and B's boundaries: each piece split at every meet, kept or dropped
/// (or reversed) by where it lies against the other region, with the index of the piece it is
/// of (A's pieces first, then B's).
fn arrange(cx: &mut Ctx, ea: &Exact, eb: &Exact, op: Op) -> Vec<(Piece, usize)> {
    let na = ea.elems.len();
    let mut pieces: Vec<Piece> = Vec::new();
    let mut i = 0;
    while i < na {
        pieces.push(ea.elems[i].piece);
        i += 1;
    }
    let mut j = 0;
    while j < eb.elems.len() {
        pieces.push(eb.elems[j].piece);
        j += 1;
    }
    let n = pieces.len();
    let mut on: Vec<Vec<Pt>> = vec![Vec::new(); n];
    // every A piece against the B pieces whose coarse boxes are not apart from its own (the rest
    // meet nowhere: arr::meet's first test), in the same order
    let gb = region::coarse_grid(cx, eb);
    let mut near: Vec<u32> = Vec::new();
    let mut i = 0;
    while i < na {
        gb.query(arr::coarse_box(cx, &pieces[i]), &mut near);
        let mut c = 0;
        while c < near.len() {
            let j = na + near[c] as usize;
            let (mut x, mut y) = (Vec::new(), Vec::new());
            arr::meet(cx, &pieces[i], &pieces[j], &mut x, &mut y);
            on[i].append(&mut x);
            on[j].append(&mut y);
            c += 1;
        }
        i += 1;
    }
    let (la, lb) = (Locator::new(cx, ea), Locator::new(cx, eb));
    let (boxa, boxb) = (la.whole(), lb.whole());
    let mut kept: Vec<(Piece, usize)> = Vec::new();
    let mut i = 0;
    while i < n {
        let from_a = i < na;
        let pc = pieces[i];
        let mut pts = std::mem::take(&mut on[i]);
        // a piece met nowhere is one piece, as split makes it (its ends sorted along it are
        // already in order, and apart: exact's pieces run from s to e, none of zero length)
        let subs = if pts.is_empty() && !pc.full {
            vec![pc]
        } else {
            crate::offset::split(cx, &pc, &mut pts)
        };
        // a piece whose box is apart from the other region's box is outside it (every point
        // inside a region is inside its boundary's box): locate's answer, without a point
        let far = crate::boxes::apart(arr::piece_box(cx, &pc), if from_a { boxb } else { boxa });
        let mut k = 0;
        while k < subs.len() {
            let sp = subs[k];
            let w = if far {
                Where::Out
            } else {
                let m = cx.mark();
                let q = arr::rep_point(cx, &sp, sp.s, sp.e);
                let w = if from_a {
                    locate(cx, eb, &lb, q, &sp)
                } else {
                    locate(cx, ea, &la, q, &sp)
                };
                cx.release(m);
                w
            };
            let keep = match (op, from_a, w) {
                (Op::Union, true, Where::Out | Where::Same) => 1,
                (Op::Union, false, Where::Out) => 1,
                (Op::Inter, true, Where::In | Where::Same) => 1,
                (Op::Inter, false, Where::In) => 1,
                (Op::Diff, true, Where::Out | Where::Opposite) => 1,
                (Op::Diff, false, Where::In) => -1,
                _ => 0,
            };
            if keep == 1 {
                kept.push((sp, i));
            } else if keep == -1 {
                let r = reversed(cx, &sp);
                kept.push((r, i));
            }
            k += 1;
        }
        i += 1;
    }
    kept
}

/// The loops as a region (each loop's pieces as given). A loop that is one point is left out:
/// a region is its area, and a point has none.
pub fn region_of(loops: &[OLoop]) -> Region {
    Region {
        loops: loops
            .iter()
            .filter(|l| !(l.segs.len() == 1 && matches!(l.segs[0], region::Seg::Line { a, b } if a == b)))
            .map(|l| region::Loop { segs: l.segs.clone() })
            .collect(),
    }
}

#[allow(dead_code)]
fn _unused(_: RegionError) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::region::{Loop, Seg, p2, rect};

    fn circle(x: f64, y: f64, r: f64, ccw: bool) -> Loop {
        let a = p2(x + r, y);
        Loop {
            segs: vec![Seg::Arc {
                a,
                b: a,
                c: p2(x, y),
                ccw,
            }],
        }
    }

    /// The whole boolean, with no local path (as boolean_anew makes it otherwise).
    fn whole(a: &Region, b: &Region, op: Op) -> Result<Vec<OLoop>, OffsetError> {
        let mut cx = Ctx::new();
        let ea = region::validate(&mut cx, a).map_err(OffsetError::Region)?;
        let eb = region::validate(&mut cx, b).map_err(OffsetError::Region)?;
        let kept = pieces_of(&arrange(&mut cx, &ea, &eb, op));
        crate::offset::link(&mut cx, &kept)
    }

    fn square(x: f64, y: f64, w: f64, ccw: bool) -> Loop {
        let l = rect(x, y, x + w, y + w);
        if ccw { l } else { l.reversed() }
    }

    #[test]
    fn local_boolean_is_the_whole_one() {
        // a pour: a plate with a grid of square holes, less, with and against shapes far from
        // most holes, over one, across several, over the plate's edge, and an island in a hole
        let mut plate = Region {
            loops: vec![square(0.0, 0.0, 40.0, true)],
        };
        let mut i = 0;
        while i < 36 {
            let (x, y) = (2.0 + 6.0 * (i % 6) as f64, 2.0 + 6.0 * (i / 6) as f64);
            plate.loops.push(square(x, y, 3.0 + 0.01 * i as f64, false));
            i += 1;
        }
        plate.loops.push(square(2.5, 2.5, 1.0, true));
        let cut = |x: f64, y: f64, w: f64| Region {
            loops: vec![square(x, y, w, true)],
        };
        let shapes = [
            cut(4.5, 4.5, 0.6),
            cut(1.0, 1.0, 5.0),
            cut(9.0, 9.0, 12.0),
            cut(38.0, 10.0, 4.0),
            cut(5.5, 0.5, 0.3),
            Region {
                loops: vec![circle(20.0, 20.0, 1.2, true)],
            },
            cut(2.0, 2.0, 3.0),
        ];
        for b in &shapes {
            for op in [Op::Diff, Op::Union, Op::Inter] {
                let local = boolean_local(&plate, b, op).expect("a far loop");
                assert_eq!(local, whole(&plate, b, op), "{op:?} {b:?}");
                // and again on the result: the memo's verdicts, known now
                if let Ok(r) = &local
                    && op == Op::Diff
                {
                    let next = region_of(r);
                    if next.loops.len() >= LOCAL_LOOPS {
                        let c = cut(30.0, 30.0, 2.0);
                        let local = boolean_local(&next, &c, op);
                        if let Some(local) = local {
                            assert_eq!(local, whole(&next, &c, op));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn square_minus_disc_and_shared_edges() {
        let sq = Region {
            loops: vec![rect(0.0, 0.0, 10.0, 10.0)],
        };
        let hole = Region {
            loops: vec![circle(5.0, 5.0, 2.0, true)],
        };
        let d = boolean(&sq, &hole, Op::Diff).unwrap();
        assert_eq!(d.len(), 2, "{d:?}");
        // a disc over the edge: the square with a bite
        let bite = Region {
            loops: vec![circle(10.0, 5.0, 2.0, true)],
        };
        let d = boolean(&sq, &bite, Op::Diff).unwrap();
        assert_eq!(d.len(), 1);
        assert!(
            d[0].segs.iter().any(|s| matches!(s, Seg::Arc { ccw: false, .. })),
            "{d:?}"
        );
        // two squares sharing an edge: their union is one rectangle's worth of loop
        let s2 = Region {
            loops: vec![rect(10.0, 0.0, 20.0, 10.0)],
        };
        let u = boolean(&sq, &s2, Op::Union).unwrap();
        assert_eq!(u.len(), 1, "{u:?}");
        let i = boolean(&sq, &s2, Op::Inter).unwrap();
        assert!(i.is_empty(), "{i:?}");
        // a square minus itself: nothing
        assert!(boolean(&sq, &sq, Op::Diff).unwrap().is_empty());
        let x = boolean(
            &sq,
            &Region {
                loops: vec![rect(5.0, 5.0, 15.0, 15.0)],
            },
            Op::Inter,
        )
        .unwrap();
        assert_eq!(x.len(), 1);
        assert_eq!(x[0].segs.len(), 4, "{x:?}");
    }
}
