//! Trim, Extend and Split on lines, arcs and circles, and on the sides of a rectangle or a
//! polygon (exploded into its lines first, the shape's own constraints kept as rows).
//!
//! The pieces are found from exact crossings: line × line, line × circle and circle × circle,
//! each other curve's own extent checked exactly (a segment's span, an arc's angles). A cut end
//! sits on the curve it was cut at (a `coincident` row), so the trim stays put when that curve
//! moves. A trimmed-away end takes its constraints with it, and geometry that shared it keeps its
//! place, detached; an end that moves to a new piece takes its constraints there.

use super::rows::{Pt, Ref, Row};
use super::{SkTool, SketchMode};
use forge_sketch::Entity;
use std::collections::HashMap;
use std::f64::consts::TAU;

type P = (f64, f64);

/// What a curve lies on, as the solver has it.
#[derive(Clone, Copy, Debug)]
enum Carrier {
    /// From a to b.
    Line { a: P, b: P },
    /// A whole circle, or (`arc`) the counter-clockwise run from angle `lo` through `sweep`.
    Round { c: P, r: f64, arc: Option<(f64, f64)> },
}

const EPS: f64 = 1e-9;

fn sub(a: P, b: P) -> P {
    (a.0 - b.0, a.1 - b.1)
}

fn cross(a: P, b: P) -> f64 {
    a.0 * b.1 - a.1 * b.0
}

fn dot(a: P, b: P) -> f64 {
    a.0 * b.0 + a.1 * b.1
}

fn turn(t: f64) -> f64 {
    t.rem_euclid(TAU)
}

fn ang(c: P, p: P) -> f64 {
    let (dy, dx) = (p.1 - c.1, p.0 - c.0);
    turn(forge_math::dmath::atan2(dy, dx))
}

fn on_circle(c: P, r: f64, t: f64) -> P {
    let (s, k) = forge_math::dmath::sin_cos(t);
    (c.0 + r * k, c.1 + r * s)
}

impl Carrier {
    /// Whether a point on its carrier lies within its own extent.
    fn holds(&self, p: P) -> bool {
        match *self {
            Carrier::Line { a, b } => {
                let u = sub(b, a);
                let t = dot(sub(p, a), u) / dot(u, u).max(1e-24);
                (-EPS..=1.0 + EPS).contains(&t)
            }
            Carrier::Round { arc: None, .. } => true,
            Carrier::Round {
                c,
                r,
                arc: Some((lo, sweep)),
            } => {
                let d = turn(ang(c, p) - lo);
                // a hair either side of the ends, measured along the rim
                d * r <= sweep * r + 1e-7 || (TAU - d) * r <= 1e-7
            }
        }
    }

    /// Where its carrier (a line's whole line, an arc's whole circle) meets another's.
    fn meets(&self, o: &Carrier) -> Vec<P> {
        match (*self, *o) {
            (Carrier::Line { a, b }, Carrier::Line { a: p, b: q }) => {
                let (u, v) = (sub(b, a), sub(q, p));
                let den = cross(u, v);
                if den.abs() < 1e-12 * (dot(u, u) * dot(v, v)).sqrt().max(1e-24) {
                    return vec![];
                }
                let t = cross(sub(p, a), v) / den;
                vec![(a.0 + u.0 * t, a.1 + u.1 * t)]
            }
            (Carrier::Line { a, b }, Carrier::Round { c, r, .. })
            | (Carrier::Round { c, r, .. }, Carrier::Line { a, b }) => {
                let u = sub(b, a);
                let uu = dot(u, u).max(1e-24);
                let w = sub(a, c);
                let (bq, cq) = (2.0 * dot(w, u), dot(w, w) - r * r);
                let disc = bq * bq - 4.0 * uu * cq;
                if disc < -1e-12 * uu * r * r {
                    return vec![];
                }
                let s = disc.max(0.0).sqrt();
                let mut out = vec![];
                for sgn in [-1.0, 1.0] {
                    let t = (-bq + sgn * s) / (2.0 * uu);
                    out.push((a.0 + u.0 * t, a.1 + u.1 * t));
                    if s == 0.0 {
                        break;
                    }
                }
                out
            }
            (Carrier::Round { c: c0, r: r0, .. }, Carrier::Round { c: c1, r: r1, .. }) => {
                let d = sub(c1, c0);
                let dd = dot(d, d);
                let l = dd.sqrt();
                if l < 1e-12 || l > r0 + r1 + 1e-9 || l < (r0 - r1).abs() - 1e-9 {
                    return vec![];
                }
                let x = (dd + r0 * r0 - r1 * r1) / (2.0 * l);
                let h = (r0 * r0 - x * x).max(0.0).sqrt();
                let (ex, ey) = (d.0 / l, d.1 / l);
                let m = (c0.0 + ex * x, c0.1 + ey * x);
                if h == 0.0 {
                    return vec![m];
                }
                vec![(m.0 - ey * h, m.1 + ex * h), (m.0 + ey * h, m.1 - ex * h)]
            }
        }
    }
}

/// A crossing on the curve being cut: its place, its parameter, and the curve it meets there.
#[derive(Clone, Debug)]
struct Hit {
    at: P,
    t: f64,
    by: String,
}

/// The names each row makes, in order, counted as the rows make them.
pub(super) fn made_names(rows: &[Row]) -> Vec<Vec<String>> {
    let mut counts: HashMap<char, usize> = HashMap::new();
    rows.iter()
        .map(|r| {
            r.made()
                .into_iter()
                .map(|k| {
                    let c = counts.entry(k).or_default();
                    *c += 1;
                    format!("{k}{c}")
                })
                .collect()
        })
        .collect()
}

/// After rows changed kind in place (a circle become an arc), the names every reference reads,
/// moved to what each row makes now; rows added at the end keep the names they were given.
fn rename_in_place(before: &[Row], rows: &mut [Row]) {
    let (was, now) = (made_names(before), made_names(rows));
    let mut map: HashMap<String, String> = HashMap::new();
    for (w, n) in was.iter().zip(&now) {
        for (a, b) in w.iter().zip(n) {
            if a != b {
                map.insert(a.clone(), b.clone());
            }
        }
    }
    if map.is_empty() {
        return;
    }
    for r in rows.iter_mut().take(before.len()) {
        for x in r.refs_mut() {
            if let Some(n) = map.get(&x.base) {
                x.base = n.clone();
            }
        }
    }
}

/// Puts a row in at `at`, every reference after it moved to the names the rows make now (a line
/// put in among lines takes the next name, the later ones one more). Returns the names it makes.
fn insert_row(rows: &mut Vec<Row>, at: usize, row: Row) -> Vec<String> {
    let was = made_names(rows);
    rows.insert(at, row);
    let now = made_names(rows);
    let mut map: HashMap<String, String> = HashMap::new();
    for (i, w) in was.iter().enumerate() {
        let j = if i < at { i } else { i + 1 };
        for (a, b) in w.iter().zip(&now[j]) {
            if a != b {
                map.insert(a.clone(), b.clone());
            }
        }
    }
    for (j, r) in rows.iter_mut().enumerate() {
        if j == at {
            continue;
        }
        for x in r.refs_mut() {
            if let Some(n) = map.get(&x.base) {
                x.base = n.clone();
            }
        }
    }
    now[at].clone()
}

/// A name read before a row was put in at `at`, as the rows name it now.
fn renamed(rows: &[Row], was: &str, at: usize) -> String {
    let kind = was.chars().next().unwrap_or('?');
    let Ok(n) = was[1..].parse::<usize>() else {
        return was.to_string();
    };
    // the row now at `at` made one name of its kind; those after it moved up by it
    let before: usize = rows[..at]
        .iter()
        .flat_map(Row::made)
        .filter(|c| *c == kind)
        .count();
    let adds = rows[at].made().iter().filter(|c| **c == kind).count();
    if n > before {
        format!("{kind}{}", n + adds)
    } else {
        was.to_string()
    }
}

/// What happens to one end of the curve being cut.
enum End {
    /// Trimmed away: its constraints go; geometry that shared it stays where it was, detached.
    Gone(P),
    /// Now the end of another piece, which takes its constraints and what shares it.
    Moved(Ref),
}

/// Applies what happened to an end (`me`) in every row but the one cutting it (`skip`).
fn settle(rows: &mut Vec<Row>, me: &Ref, end: &End, skip: &[usize]) {
    let mut drop = vec![];
    for (k, r) in rows.iter_mut().enumerate() {
        if skip.contains(&k) {
            continue;
        }
        // geometry through it
        for p in r.points_mut() {
            if let Pt::R(x) = p
                && x == me
            {
                *p = match end {
                    End::Gone(at) => super::tools::pt(*at),
                    End::Moved(to) => Pt::R(to.clone()),
                };
            }
        }
        if r.is_geometry() {
            continue;
        }
        match end {
            End::Moved(to) => {
                for x in r.refs_mut() {
                    if x == me {
                        *x = to.clone();
                    }
                }
            }
            End::Gone(_) => match r {
                Row::Fix(rs) | Row::Hor(rs) | Row::Ver(rs) | Row::Eq(rs) => {
                    rs.retain(|x| x != me);
                    let least = if matches!(r, Row::Eq(_)) { 2 } else { 1 };
                    let n = match r {
                        Row::Fix(rs) | Row::Hor(rs) | Row::Ver(rs) | Row::Eq(rs) => rs.len(),
                        _ => unreachable!(),
                    };
                    if n < least {
                        drop.push(k);
                    }
                }
                _ if r.refs().contains(&me) => drop.push(k),
                _ => {}
            },
        }
    }
    for k in drop.into_iter().rev() {
        rows.remove(k);
    }
}

/// The rows of a rectangle or polygon as lines (each side its own line, sharing corners), and
/// the constraints the shape held (a rectangle's sides level and plumb). Same names: the sides
/// were `l` names and stay the same ones.
fn explode(m: &SketchMode, k: usize) -> Option<(Vec<Row>, Vec<Row>)> {
    let names = made_names(&m.rows);
    let sides = &names[k];
    let cons = m.rows[k].is_cons();
    let line = |a: Pt, b: Pt| {
        let r = Row::Line(a, b);
        if cons { r.cons() } else { r }
    };
    let end_of = |n: &str| Pt::R(Ref::b(n));
    match m.rows[k].plain() {
        Row::Rect(x, y, ..) => {
            let s = m.solved.as_ref()?;
            let mut lines = vec![];
            for (i, n) in sides.iter().enumerate() {
                let (_, b) = super::rows::line(s, n).ok()?;
                let start = if i == 0 {
                    Pt::At(x.clone(), y.clone())
                } else {
                    end_of(&sides[i - 1])
                };
                let finish = if i == 3 {
                    Pt::R(Ref::a(&sides[0]))
                } else {
                    super::tools::pt((b.x, b.y))
                };
                lines.push(line(start, finish));
            }
            let held = vec![
                Row::Hor(vec![Ref::to(&sides[0]), Ref::to(&sides[2])]),
                Row::Ver(vec![Ref::to(&sides[1]), Ref::to(&sides[3])]),
            ];
            Some((lines, held))
        }
        Row::Poly(pts, open) => {
            let n = sides.len();
            let lines = (0..n)
                .map(|i| {
                    let start = if i == 0 {
                        pts[0].clone()
                    } else {
                        end_of(&sides[i - 1])
                    };
                    let finish = if i + 1 == n && !open {
                        Pt::R(Ref::a(&sides[0]))
                    } else {
                        pts[i + 1].clone()
                    };
                    line(start, finish)
                })
                .collect();
            Some((lines, vec![]))
        }
        _ => None,
    }
}

impl SketchMode {
    /// What a named curve lies on, as solved.
    fn carrier(&self, name: &str) -> Option<Carrier> {
        let s = self.solved.as_ref()?;
        let g = &s.solved;
        let id = s.names.iter().find(|n| n.0 == name)?.1;
        let xy = |p| {
            let q = g.point(p);
            (q.x, q.y)
        };
        Some(match g.entity(id)? {
            Entity::Line { a, b } => Carrier::Line { a: xy(a), b: xy(b) },
            Entity::Circle { center, .. } => Carrier::Round {
                c: xy(center),
                r: g.radius(id),
                arc: None,
            },
            Entity::Arc {
                center,
                start,
                end,
                ccw,
            } => {
                let c = xy(center);
                let (s0, e0) = (ang(c, xy(start)), ang(c, xy(end)));
                let (lo, hi) = if ccw { (s0, e0) } else { (e0, s0) };
                let sweep = match turn(hi - lo) {
                    x if x < 1e-12 => TAU,
                    x => x,
                };
                Carrier::Round {
                    c,
                    r: g.radius(id),
                    arc: Some((lo, sweep)),
                }
            }
            _ => return None,
        })
    }

    /// Every place another curve's own extent meets this one's carrier.
    fn hits_on(&self, name: &str, me: &Carrier) -> Vec<(P, String)> {
        let Some(s) = &self.solved else { return vec![] };
        let mut out = vec![];
        for (other, _) in &s.names {
            if other == name {
                continue;
            }
            let Some(o) = self.carrier(other) else { continue };
            for p in me.meets(&o) {
                if o.holds(p) {
                    out.push((p, other.clone()));
                }
            }
        }
        out
    }

    /// Trims the piece of a line, arc or circle clicked back to where it meets others; extends
    /// its nearer end to the next it meets; splits it there. A rectangle's or polygon's side is
    /// cut as a line, the shape made lines first.
    pub(super) fn cut_curve(&mut self, tool: SkTool, at: P, reach: f64) {
        self.note = None;
        let Some(name) = self.entity_near(at, reach, "lca") else {
            self.error = Some(format!(
                "{} works on lines, arcs and circles: click one",
                tool.word()
            ));
            return;
        };
        let Some(mut k) = self.row_of(&name) else { return };
        let mut rows = self.rows.clone();
        let mut note = None;
        if matches!(rows[k].plain(), Row::Rect(..) | Row::Poly(..)) {
            let shape = if matches!(rows[k].plain(), Row::Rect(..)) {
                "rectangle"
            } else {
                "polygon"
            };
            let Some((lines, held)) = explode(self, k) else {
                return;
            };
            let first = made_names(&rows)[k].iter().position(|n| *n == name).unwrap_or(0);
            let n = lines.len();
            rows.splice(k..=k, lines);
            rows.extend(held);
            k += first;
            note = Some(format!("The {shape} became {n} lines"));
        }
        let Some(me) = self.carrier(&name) else { return };
        let hits = self.hits_on(&name, &me);
        let made = match me {
            Carrier::Line { a, b } => self.cut_line_rows(tool, &name, &mut rows, k, (a, b), at, &hits),
            Carrier::Round { c, r, arc } => {
                self.cut_round_rows(tool, &name, &mut rows, k, (c, r, arc), at, &hits)
            }
        };
        if let Err(e) = made {
            self.error = Some(e);
            return;
        }
        match self.build(&rows) {
            Ok(s) => {
                let was = (std::mem::replace(&mut self.rows, rows), self.opened_at.clone());
                self.remember(was.0, was.1);
                self.solved = Some(s);
                self.error = None;
                self.note = note;
            }
            Err(e) => self.error = Some(e),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn cut_line_rows(
        &self,
        tool: SkTool,
        ln: &str,
        rows: &mut Vec<Row>,
        k: usize,
        (a, b): (P, P),
        at: P,
        hits: &[(P, String)],
    ) -> Result<(), String> {
        let u = sub(b, a);
        let uu = dot(u, u).max(1e-24);
        let param = |p: P| dot(sub(p, a), u) / uu;
        let t_at = param(at);
        let mut hs: Vec<Hit> = hits
            .iter()
            .map(|(p, by)| Hit {
                at: *p,
                t: param(*p),
                by: by.clone(),
            })
            .collect();
        hs.sort_by(|x, y| x.t.total_cmp(&y.t));
        let inside: Vec<&Hit> = hs.iter().filter(|h| h.t > 1e-6 && h.t < 1.0 - 1e-6).collect();
        let before = inside.iter().rev().find(|h| h.t < t_at).copied().cloned();
        let after = inside.iter().find(|h| h.t > t_at).copied().cloned();
        let cons = rows[k].is_cons();
        let (pa, pb) = match rows[k].plain() {
            Row::Line(p, q) => (p.clone(), q.clone()),
            _ => return Err(format!("{ln} isn't a line")),
        };
        let line = |p: Pt, q: Pt| {
            let r = Row::Line(p, q);
            if cons { r.cons() } else { r }
        };
        let fresh = |hit: &Hit| super::tools::pt(hit.at);
        let me_a = Ref::a(ln);
        let me_b = Ref::b(ln);
        match tool {
            SkTool::Trim => match (before, after) {
                (None, None) => return Err(format!("{ln} meets nothing to trim back to")),
                (Some(h0), None) => {
                    rows[k] = line(pa, fresh(&h0));
                    settle(rows, &me_b, &End::Gone(b), &[k]);
                    rows.push(Row::Co(me_b, Ref::to(&h0.by)));
                }
                (None, Some(h1)) => {
                    rows[k] = line(fresh(&h1), pb);
                    settle(rows, &me_a, &End::Gone(a), &[k]);
                    rows.push(Row::Co(me_a, Ref::to(&h1.by)));
                }
                (Some(h0), Some(h1)) => {
                    rows[k] = line(pa, fresh(&h0));
                    let next = insert_row(rows, k + 1, line(fresh(&h1), pb)).remove(0);
                    let by = |h: &Hit| renamed(rows, &h.by, k + 1);
                    let (b0, b1) = (by(&h0), by(&h1));
                    settle(rows, &me_b, &End::Moved(Ref::b(&next)), &[k, k + 1]);
                    rows.push(Row::Co(me_b, Ref::to(&b0)));
                    rows.push(Row::Co(Ref::a(&next), Ref::to(&b1)));
                    // the two pieces still one line
                    rows.push(Row::Colin(Ref::to(ln), Ref::to(&next)));
                }
            },
            SkTool::Split => {
                let Some(h) = inside
                    .iter()
                    .min_by(|x, y| (x.t - t_at).abs().total_cmp(&(y.t - t_at).abs()))
                    .copied()
                    .cloned()
                else {
                    return Err(format!("{ln} meets nothing to split it at"));
                };
                rows[k] = line(pa, fresh(&h));
                let next = insert_row(rows, k + 1, line(Pt::R(me_b.clone()), pb)).remove(0);
                settle(rows, &me_b, &End::Moved(Ref::b(&next)), &[k, k + 1]);
                // sharing the point, parallel is collinear
                rows.push(Row::Par(Ref::to(ln), Ref::to(&next)));
            }
            _ => {
                // the end nearer the click goes on to the next thing beyond it
                if t_at > 0.5 {
                    let h = hs
                        .iter()
                        .find(|h| h.t > 1.0 + 1e-6)
                        .ok_or(format!("nothing beyond {ln}'s end to extend it to"))?;
                    rows[k] = line(pa, fresh(h));
                    settle(rows, &me_b, &End::Gone(b), &[k]);
                    rows.push(Row::Co(me_b, Ref::to(&h.by)));
                } else {
                    let h = hs
                        .iter()
                        .rev()
                        .find(|h| h.t < -1e-6)
                        .ok_or(format!("nothing beyond {ln}'s start to extend it to"))?;
                    rows[k] = line(fresh(h), pb);
                    settle(rows, &me_a, &End::Gone(a), &[k]);
                    rows.push(Row::Co(me_a, Ref::to(&h.by)));
                }
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn cut_round_rows(
        &self,
        tool: SkTool,
        name: &str,
        rows: &mut Vec<Row>,
        k: usize,
        (c, r, arc): (P, f64, Option<(f64, f64)>),
        at: P,
        hits: &[(P, String)],
    ) -> Result<(), String> {
        let cons = rows[k].is_cons();
        let fresh = super::tools::pt;
        let mk = |row: Row| if cons { row.cons() } else { row };
        let t_click = ang(c, at);
        let Some((lo, sweep)) = arc else {
            // a circle: what is kept runs from the first crossing past the click round to the
            // last one before it
            if tool != SkTool::Trim {
                return Err(format!(
                    "{} works on arcs; a circle can only be trimmed",
                    tool.word()
                ));
            }
            let mut ds: Vec<(f64, &(P, String))> =
                hits.iter().map(|h| (turn(ang(c, h.0) - t_click), h)).collect();
            ds.sort_by(|x, y| x.0.total_cmp(&y.0));
            ds.dedup_by(|x, y| (x.0 - y.0).abs() * r < 1e-7);
            if ds.len() < 2 {
                return Err(format!("{name} needs to meet others twice to be trimmed"));
            }
            let (from, to) = (ds[0].1, ds[ds.len() - 1].1);
            let centre = match rows[k].plain() {
                Row::Circle(cp, _) => cp.clone(),
                _ => return Err(format!("{name} isn't a circle")),
            };
            let before = rows.clone();
            rows[k] = mk(Row::Arc(centre, fresh(from.0), fresh(to.0), false));
            rename_in_place(&before, rows);
            let arc = made_names(rows)[k][0].clone();
            rows.push(Row::Co(Ref::a(&arc), Ref::to(&from.1)));
            rows.push(Row::Co(Ref::b(&arc), Ref::to(&to.1)));
            return Ok(());
        };
        // an arc, by its counter-clockwise parameter: 0 at `lo`, 1 at the far end
        let u = |p: P| turn(ang(c, p) - lo) / sweep;
        let gap = TAU / sweep;
        let u_at = u(at);
        let mut hs: Vec<Hit> = hits
            .iter()
            .map(|(p, by)| Hit {
                at: *p,
                t: u(*p),
                by: by.clone(),
            })
            .collect();
        hs.sort_by(|x, y| x.t.total_cmp(&y.t));
        let (centre, from, to, cw) = match rows[k].plain() {
            Row::Arc(cp, f, t, cw) => (cp.clone(), f.clone(), t.clone(), *cw),
            _ => return Err(format!("{name} isn't an arc")),
        };
        // the rows' points and names at the ccw ends: `lo` is `from` unless clockwise
        let (p_lo, p_hi) = if cw {
            (to.clone(), from.clone())
        } else {
            (from.clone(), to.clone())
        };
        let (r_lo, r_hi) = if cw {
            (Ref::b(name), Ref::a(name))
        } else {
            (Ref::a(name), Ref::b(name))
        };
        let arc_of = |lo_pt: Pt, hi_pt: Pt, centre: Pt| {
            mk(if cw {
                Row::Arc(centre, hi_pt, lo_pt, true)
            } else {
                Row::Arc(centre, lo_pt, hi_pt, false)
            })
        };
        let at_u = |t: f64| on_circle(c, r, lo + t * sweep);
        // the new piece's ends at `lo`/`hi`, as references
        let n_lo = |n: &str| if cw { Ref::b(n) } else { Ref::a(n) };
        let n_hi = |n: &str| if cw { Ref::a(n) } else { Ref::b(n) };
        let inside: Vec<&Hit> = hs.iter().filter(|h| h.t > 1e-6 && h.t < 1.0 - 1e-6).collect();
        let before = inside.iter().rev().find(|h| h.t < u_at).copied().cloned();
        let after = inside.iter().find(|h| h.t > u_at).copied().cloned();
        // a second piece of the same circle: its centre shared, its radius equal
        let twin = |rows: &mut Vec<Row>, next: &str| {
            rows.push(Row::Eq(vec![Ref::to(name), Ref::to(next)]));
        };
        match tool {
            SkTool::Trim => match (before, after) {
                (None, None) => return Err(format!("{name} meets nothing to trim back to")),
                (Some(h0), None) => {
                    rows[k] = arc_of(p_lo, fresh(h0.at), centre);
                    settle(rows, &r_hi, &End::Gone(at_u(1.0)), &[k]);
                    rows.push(Row::Co(r_hi, Ref::to(&h0.by)));
                }
                (None, Some(h1)) => {
                    rows[k] = arc_of(fresh(h1.at), p_hi, centre);
                    settle(rows, &r_lo, &End::Gone(at_u(0.0)), &[k]);
                    rows.push(Row::Co(r_lo, Ref::to(&h1.by)));
                }
                (Some(h0), Some(h1)) => {
                    rows[k] = arc_of(p_lo, fresh(h0.at), centre);
                    let piece = arc_of(fresh(h1.at), p_hi, Pt::R(Ref::center(name)));
                    let next = insert_row(rows, k + 1, piece).remove(0);
                    let (b0, b1) = (renamed(rows, &h0.by, k + 1), renamed(rows, &h1.by, k + 1));
                    settle(rows, &r_hi, &End::Moved(n_hi(&next)), &[k, k + 1]);
                    rows.push(Row::Co(r_hi, Ref::to(&b0)));
                    rows.push(Row::Co(n_lo(&next), Ref::to(&b1)));
                    twin(rows, &next);
                }
            },
            SkTool::Split => {
                let h = inside
                    .iter()
                    .min_by(|x, y| (x.t - u_at).abs().total_cmp(&(y.t - u_at).abs()))
                    .copied()
                    .cloned()
                    .ok_or(format!("{name} meets nothing to split it at"))?;
                rows[k] = arc_of(p_lo, fresh(h.at), centre);
                let piece = arc_of(Pt::R(r_hi.clone()), p_hi, Pt::R(Ref::center(name)));
                let next = insert_row(rows, k + 1, piece).remove(0);
                // sharing the centre and the point between them, the radius is the same
                settle(rows, &r_hi, &End::Moved(n_hi(&next)), &[k, k + 1]);
            }
            _ => {
                // the nearer end runs on round the circle to the first crossing in the gap
                let beyond: Vec<&Hit> = hs
                    .iter()
                    .filter(|h| h.t > 1.0 + 1e-6 && h.t < gap - 1e-6)
                    .collect();
                if u_at > 0.5 {
                    let h = beyond
                        .iter()
                        .min_by(|x, y| x.t.total_cmp(&y.t))
                        .ok_or(format!("nothing beyond {name}'s end to extend it to"))?;
                    rows[k] = arc_of(p_lo, fresh(h.at), centre);
                    settle(rows, &r_hi, &End::Gone(at_u(1.0)), &[k]);
                    rows.push(Row::Co(r_hi, Ref::to(&h.by)));
                } else {
                    let h = beyond
                        .iter()
                        .max_by(|x, y| x.t.total_cmp(&y.t))
                        .ok_or(format!("nothing beyond {name}'s start to extend it to"))?;
                    rows[k] = arc_of(fresh(h.at), p_hi, centre);
                    settle(rows, &r_lo, &End::Gone(at_u(0.0)), &[k]);
                    rows.push(Row::Co(r_lo, Ref::to(&h.by)));
                }
            }
        }
        Ok(())
    }
}
