//! Sketches: Forge's entities and constraints laid on forge-sketch, solved by its solver. The
//! helpers (hull, slot, rect, poly, path) add the entities and constraints their meaning needs
//! (tangency held by the solver, not written as numbers), with exact starting positions.

use crate::error::{EntKind, Error};
use crate::syntax::Span;
use forge_math::{Frame, Point2, Point3, Vec2};
use forge_ops::Profile;
use forge_sketch::{Constraint, ConstraintId, Entity, EntityId, Sketch};
use std::rc::Rc;

pub struct Sk {
    pub id: String,
    pub span: Span,
    pub frame: Frame,
    pub s: Sketch,
    /// Each entity's name path (for its faces' stable names) and the span that made it.
    pub ents: Vec<(EntityId, String, Span)>,
    pub cons: Vec<(ConstraintId, Span)>,
    /// `pt` and `near` points, in order: what `.points` gives.
    pub points: Vec<EntityId>,
    pub solved: bool,
    pub dof: usize,
    /// (u32, beside the two flags: with `text_segs` boxed, `Sk` stays the size it is without
    /// text, and so does every sketch's allocation)
    anon: u32,
    /// The block's names and what they were bound to.
    pub named: Vec<(String, crate::eval::Value)>,
    /// Its place in the history.
    pub idx: usize,
    /// Params its rows read, and whether the solver moves anything (a free point): then they
    /// are all observed, structural params.
    pub params: crate::values::Keys,
    pub free: bool,
    /// The numbers that placed and sized entities, by role ("x", "y" of a point or a circle's
    /// written centre, "r"), with where they came from: what fixes that move or resize set.
    pub nums: Vec<(EntityId, &'static str, crate::values::Num)>,
    /// The solve `finish` came to (its regions worked out once, for this run and the next).
    done: Done,
    /// A text's segments, in the order made: each with the place of its character in the
    /// string and its part of the glyph (a composite's component), for its regions.
    /// None until a text is made, and boxed (one word, not a Vec's three): a sketch without
    /// text is as large as before texts were kept, so its allocation, and the heap's work around
    /// it on every part, is unchanged (bracket app/edit +0.4%/+0.2% instructions otherwise).
    #[allow(clippy::box_collection)]
    text_segs: Option<Box<Vec<(EntityId, usize, usize)>>>,
}

/// `Sk`'s solve: no part of what a sketch is (equal and printed as nothing).
#[derive(Clone, Default)]
struct Done(Option<Rc<Solved>>);

impl PartialEq for Done {
    fn eq(&self, _: &Done) -> bool {
        true
    }
}

impl std::fmt::Debug for Done {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("..")
    }
}

type R<T> = Result<T, Error>;

/// A sketch's solve, kept for the next run (`Sk::finish`): the sketch as handed to the solver,
/// as it came back, and what the solve found.
pub struct Solved {
    input: Sketch,
    out: Sketch,
    status: forge_sketch::Status,
    residual: f64,
    /// The freedom left: worked out only for a run with checks (its rank costs more than the
    /// solve), then kept for the runs after.
    dof: std::cell::Cell<Option<usize>>,
    conflicting: Vec<ConstraintId>,
    /// `forge_sketch::profiles` of `out`, worked out the first time a profile is asked for.
    regions: std::cell::OnceCell<Result<Vec<Profile>, forge_sketch::ExtractError>>,
}

/// One item of a hull: a point (r = 0) or a disc, in counter-clockwise order.
#[derive(Clone, Copy, Debug)]
pub struct Item {
    pub center: Point2,
    pub r: f64,
    pub ent: Option<EntityId>,
}

/// Where a 2D point comes from: coordinates (a new fixed point) or an existing point.
#[derive(Clone, Copy, Debug)]
pub enum P2 {
    At(Point2),
    Ent(EntityId),
}

impl Sk {
    pub fn new(id: String, span: Span, frame: Frame) -> Sk {
        Sk {
            id,
            span,
            frame,
            s: Sketch::new(frame),
            ents: vec![],
            cons: vec![],
            points: vec![],
            solved: false,
            dof: 0,
            anon: 0,
            named: vec![],
            idx: 0,
            params: Default::default(),
            free: false,
            nums: vec![],
            done: Done::default(),
            text_segs: None,
        }
    }

    /// Records an entity made directly on the solver sketch, under its name (or anonymous).
    pub fn name(&mut self, e: EntityId, name: Option<&str>, span: Span) {
        self.named(e, name, span)
    }

    fn named(&mut self, e: EntityId, name: Option<&str>, span: Span) {
        let n = match name {
            Some(n) => n.to_string(),
            None => {
                self.anon += 1;
                format!("~{}", self.anon)
            }
        };
        self.ents.push((e, n, span));
    }

    fn con(&mut self, c: Constraint, span: Span) -> R<ConstraintId> {
        let id = self.s.add_constraint(c).map_err(|error| Error::SketchKernel {
            span,
            sketch: self.id.clone(),
            error,
        })?;
        self.cons.push((id, span));
        Ok(id)
    }

    fn kerr(&self, span: Span) -> impl Fn(forge_sketch::SketchError) -> Error + '_ {
        move |error| Error::SketchKernel {
            span,
            sketch: self.id.clone(),
            error,
        }
    }

    pub fn kind(&self, e: EntityId) -> EntKind {
        match self.s.entity(e) {
            Some(Entity::Point { .. }) => EntKind::Point,
            Some(Entity::Line { .. }) => EntKind::Line,
            Some(Entity::Circle { .. }) => EntKind::Circle,
            Some(Entity::Arc { .. }) => EntKind::Arc,
            _ => EntKind::Spline,
        }
    }

    pub fn pos(&self, e: EntityId) -> Point2 {
        self.s.point(e)
    }

    pub fn world(&self, p: Point2) -> Point3 {
        self.frame.plane_point(p)
    }

    /// A point: fixed where it is given, or free (a starting guess).
    pub fn point(&mut self, p: Point2, fixed: bool, name: Option<&str>, span: Span) -> R<EntityId> {
        let e = self.s.add_point(p);
        self.free |= !fixed;
        if fixed {
            self.con(Constraint::Fixed(e), span)?;
        }
        self.named(e, name, span);
        Ok(e)
    }

    pub fn p2(&mut self, p: P2, span: Span) -> R<EntityId> {
        match p {
            P2::Ent(e) => Ok(e),
            P2::At(xy) => self.point(xy, true, None, span),
        }
    }

    pub fn line(
        &mut self,
        a: EntityId,
        b: EntityId,
        cons: bool,
        name: Option<&str>,
        span: Span,
    ) -> R<EntityId> {
        let l = self.s.add_line(a, b).map_err(self.kerr(span))?;
        self.construct(&[l], cons, span)?;
        self.named(l, name, span);
        Ok(l)
    }

    /// Marks curves construction (`construction: true`): solved with the rest, but no side of any
    /// region. A shape (rect, slot, poly, hull) passes every segment it made. Off, nothing changes.
    pub fn construct(&mut self, ids: &[EntityId], on: bool, span: Span) -> R<()> {
        if on {
            for &id in ids {
                self.s.set_construction(id, true).map_err(self.kerr(span))?;
            }
        }
        Ok(())
    }

    pub fn circle(&mut self, c: EntityId, r: f64, name: Option<&str>, span: Span) -> R<EntityId> {
        let e = self.s.add_circle(c, r).map_err(self.kerr(span))?;
        self.con(Constraint::Radius(e, r), span)?;
        self.named(e, name, span);
        Ok(e)
    }

    /// A whole ellipse: its centre, one end of its major axis, its semi-minor axis.
    pub fn ellipse(
        &mut self,
        c: EntityId,
        m: EntityId,
        b: f64,
        name: Option<&str>,
        span: Span,
    ) -> R<EntityId> {
        let e = self.s.add_ellipse(c, m, b).map_err(self.kerr(span))?;
        self.con(Constraint::EllipseMinor(e, b), span)?;
        self.named(e, name, span);
        Ok(e)
    }

    /// An arc of the ellipse `ellipse(c, m, b)` from `a` to `b2`, its ends held on it,
    /// counter-clockwise when `ccw`.
    #[allow(clippy::too_many_arguments)]
    pub fn ellipse_arc(
        &mut self,
        c: EntityId,
        m: EntityId,
        b: f64,
        from: EntityId,
        to: EntityId,
        ccw: bool,
        name: Option<&str>,
        span: Span,
    ) -> R<EntityId> {
        let e = self
            .s
            .add_ellipse_arc(c, m, b, from, to, ccw)
            .map_err(self.kerr(span))?;
        self.con(Constraint::EllipseMinor(e, b), span)?;
        self.named(e, name, span);
        Ok(e)
    }

    /// A closed curve with no corners (a whole ellipse, a closed spline): a profile by itself.
    pub fn closed_curve(&self, e: EntityId) -> bool {
        matches!(self.s.entity(e), Some(Entity::Ellipse { ends: None, .. }))
    }

    pub fn arc(
        &mut self,
        c: EntityId,
        a: EntityId,
        b: EntityId,
        ccw: bool,
        name: Option<&str>,
        span: Span,
    ) -> R<EntityId> {
        let e = self.s.add_arc(c, a, b, ccw).map_err(self.kerr(span))?;
        self.named(e, name, span);
        Ok(e)
    }

    pub fn spline(&mut self, pts: &[EntityId], closed: bool, name: Option<&str>, span: Span) -> R<EntityId> {
        let e = self.s.add_spline(pts, closed).map_err(self.kerr(span))?;
        self.named(e, name, span);
        Ok(e)
    }

    /// A B-spline on control vertices: cubic, or of the degree its few points allow (closed, it
    /// wraps, and takes two more points than its degree).
    pub fn bspline(&mut self, pts: &[EntityId], closed: bool, name: Option<&str>, span: Span) -> R<EntityId> {
        let degree = 3.min(pts.len().saturating_sub(1 + usize::from(closed))).max(1);
        let e = self
            .s
            .add_bspline(degree, pts, None, None, closed)
            .map_err(self.kerr(span))?;
        self.named(e, name, span);
        Ok(e)
    }

    /// An open through-spline's slopes at its start and end, as given.
    pub fn slopes(&mut self, e: EntityId, from: Option<Vec2>, to: Option<Vec2>, span: Span) -> R<()> {
        self.s.set_spline_slopes(e, from, to).map_err(self.kerr(span))
    }

    /// A B-spline on control vertices of the degree given, open, on these knots and weights
    /// (uniform clamped knots and weights 1 where not given).
    pub fn bspline_on(
        &mut self,
        pts: &[EntityId],
        degree: usize,
        knots: Option<Vec<f64>>,
        weights: Option<Vec<f64>>,
        name: Option<&str>,
        span: Span,
    ) -> R<EntityId> {
        let e = self
            .s
            .add_bspline(degree, pts, knots, weights, false)
            .map_err(self.kerr(span))?;
        self.named(e, name, span);
        Ok(e)
    }

    /// Segment names inside a helper: `outline.3`.
    fn sub(name: Option<&str>, k: usize) -> Option<String> {
        name.map(|n| format!("{n}.{k}"))
    }

    pub fn polygon(&mut self, pts: &[P2], closed: bool, name: Option<&str>, span: Span) -> R<Vec<EntityId>> {
        let ids: Vec<EntityId> = pts.iter().map(|&p| self.p2(p, span)).collect::<R<_>>()?;
        let n = ids.len();
        let m = if closed { n } else { n - 1 };
        let mut segs = Vec::with_capacity(m);
        for k in 0..m {
            let nm = Self::sub(name, k);
            segs.push(self.line(ids[k], ids[(k + 1) % n], false, nm.as_deref(), span)?);
        }
        Ok(segs)
    }

    pub fn rect(
        &mut self,
        corner: Point2,
        w: f64,
        h: f64,
        name: Option<&str>,
        span: Span,
    ) -> R<Vec<EntityId>> {
        let (x, y) = (corner.x, corner.y);
        let pts = [
            P2::At(Point2::new(x, y)),
            P2::At(Point2::new(x + w, y)),
            P2::At(Point2::new(x + w, y + h)),
            P2::At(Point2::new(x, y + h)),
        ];
        self.polygon(&pts, true, name, span)
    }

    /// The convex outline round points and discs in counter-clockwise order: a line tangent to
    /// each disc it touches, an arc round each disc. The solver holds the tangency.
    pub fn hull(&mut self, items: &[Item], name: Option<&str>, span: Span) -> R<Vec<EntityId>> {
        let n = items.len();
        if n < 2 {
            return Err(Error::BadValue {
                span,
                what: "the number of hull items",
                value: n as f64,
            });
        }
        // where each tangent leaves item i and arrives at item i+1
        let mut leave = vec![Point2::new(0.0, 0.0); n];
        let mut arrive = vec![Point2::new(0.0, 0.0); n];
        for i in 0..n {
            let (a, b) = (items[i], items[(i + 1) % n]);
            let d = b.center - a.center;
            let len = d.length();
            let k = (a.r - b.r) / len.max(1e-300);
            if len < 1e-9 || k.abs() >= 1.0 {
                return Err(Error::BadValue {
                    span,
                    what: "a hull item's distance to the next (one disc inside another)",
                    value: len,
                });
            }
            let u = Vec2::new(d.x / len, d.y / len);
            let right = Vec2::new(u.y, -u.x);
            let nrm = Vec2::new(
                u.x * k + right.x * (1.0 - k * k).sqrt(),
                u.y * k + right.y * (1.0 - k * k).sqrt(),
            );
            leave[i] = a.center + nrm * a.r;
            arrive[(i + 1) % n] = b.center + nrm * b.r;
        }
        let mut ins = vec![];
        let mut outs = vec![];
        let mut arcs: Vec<Option<EntityId>> = vec![];
        let mut segs = vec![];
        for (i, it) in items.iter().enumerate() {
            let c = match it.ent {
                Some(e) => e,
                None => self.point(it.center, true, None, span)?,
            };
            if it.r > 0.0 {
                let pi = self.point(arrive[i], false, None, span)?;
                let po = self.point(leave[i], false, None, span)?;
                let nm = Self::sub(name, 2 * i);
                let a = self.arc(c, pi, po, true, nm.as_deref(), span)?;
                self.con(Constraint::Radius(a, it.r), span)?;
                ins.push(pi);
                outs.push(po);
                arcs.push(Some(a));
                segs.push(a);
            } else {
                ins.push(c);
                outs.push(c);
                arcs.push(None);
            }
        }
        let mut lines = vec![];
        for i in 0..n {
            let j = (i + 1) % n;
            let nm = Self::sub(name, 2 * i + 1);
            let l = self.line(outs[i], ins[j], false, nm.as_deref(), span)?;
            if let Some(a) = arcs[i] {
                self.con(Constraint::Tangent(l, a), span)?;
            }
            if let Some(a) = arcs[j] {
                self.con(Constraint::Tangent(l, a), span)?;
            }
            lines.push(l);
        }
        // in order round the outline: arc i (if any), then the line leaving it
        let mut out = vec![];
        for i in 0..n {
            if let Some(a) = arcs[i] {
                out.push(a);
            }
            out.push(lines[i]);
        }
        let _ = segs;
        Ok(out)
    }

    /// The direction a chain leaves its last segment at its end.
    fn heading(&self, seg: EntityId) -> Option<Vec2> {
        match self.s.entity(seg)? {
            Entity::Line { a, b } => (self.pos(b) - self.pos(a)).normalize(),
            Entity::Arc { center, end, ccw, .. } => {
                let r = self.pos(end) - self.pos(center);
                let t = Vec2::new(-r.y, r.x);
                (if ccw { t } else { -t }).normalize()
            }
            Entity::Spline { .. } => {
                let pts = self.s.spline_points(seg)?;
                let k = pts.len();
                (self.pos(pts[k - 1]) - self.pos(pts[k - 2])).normalize()
            }
            _ => None,
        }
    }

    /// An arc leaving `from` (the end of `prev`) tangent to it, ending at `to`.
    pub fn tangent_arc(
        &mut self,
        prev: EntityId,
        from: EntityId,
        to: EntityId,
        name: Option<&str>,
        span: Span,
    ) -> R<EntityId> {
        let t = self.heading(prev).ok_or(Error::WrongEntity {
            span,
            want: EntKind::Line,
            found: self.kind(prev),
        })?;
        let (p, q) = (self.pos(from), self.pos(to));
        let n = Vec2::new(-t.y, t.x);
        let pq = p - q;
        let den = 2.0 * n.dot(pq);
        if den.abs() < 1e-12 {
            return Err(Error::BadValue {
                span,
                what: "a tangent arc to a point straight ahead",
                value: 0.0,
            });
        }
        let s = -pq.length_sq() / den;
        let c = self.point(p + n * s, false, None, span)?;
        let a = self.arc(c, from, to, s > 0.0, name, span)?;
        self.tangent(prev, a, span)?;
        Ok(a)
    }

    /// Tangency between two curves; a spline end takes it as its end slope.
    pub fn tangent(&mut self, a: EntityId, b: EntityId, span: Span) -> R<()> {
        match (self.kind(a), self.kind(b)) {
            (EntKind::Spline, _) => {
                if let Some(c) = self.s.tangent_spline(a, b).map_err(self.kerr(span))? {
                    self.cons.push((c, span));
                }
            }
            (_, EntKind::Spline) => {
                if let Some(c) = self.s.tangent_spline(b, a).map_err(self.kerr(span))? {
                    self.cons.push((c, span));
                }
            }
            _ => {
                self.con(Constraint::Tangent(a, b), span)?;
            }
        }
        Ok(())
    }

    pub fn constrain(&mut self, c: Constraint, span: Span) -> R<()> {
        self.con(c, span).map(|_| ())
    }

    /// Solves; conflicting rows are an error, freedom left is reported. `was` is this sketch's
    /// solve in the run before: taken as it is when the sketch is bit for bit what it solved
    /// then (an edit elsewhere), so only a sketch that changed is solved again. What it solved
    /// comes back with the outcome, for the next run. The freedom left (`dof`, an
    /// UnderConstrained warning) is a check: without `checks` it is left 0 and not worked out.
    pub fn finish(&mut self, was: Option<Rc<Solved>>, checks: bool) -> (Rc<Solved>, R<()>) {
        let done = match was {
            Some(w) if w.input.same_bits(&self.s) => {
                self.s = w.out.clone();
                w
            }
            _ => {
                let input = self.s.clone();
                let rep = self.s.solve();
                // freedom and conflicts only: the per-entity ranks `analyze` also works out cost
                // more than the solve, and nothing here reads them
                let (dof, conflicting) = if checks {
                    let (dof, c) = self.s.freedom();
                    (Some(dof), c)
                } else {
                    (None, self.s.conflicting())
                };
                Rc::new(Solved {
                    input,
                    out: self.s.clone(),
                    status: rep.status,
                    residual: rep.max_residual,
                    dof: std::cell::Cell::new(dof),
                    conflicting,
                    regions: std::cell::OnceCell::new(),
                })
            }
        };
        // a solve kept from a run without checks: its freedom now (`out` is the sketch solved)
        if checks && done.dof.get().is_none() {
            done.dof.set(Some(done.out.freedom().0));
        }
        let r = self.outcome(&done);
        self.done = Done(Some(done.clone()));
        (done, r)
    }

    fn outcome(&mut self, done: &Solved) -> R<()> {
        if !done.conflicting.is_empty() {
            let rows = done
                .conflicting
                .iter()
                .filter_map(|c| self.cons.iter().find(|x| x.0 == *c).map(|x| x.1))
                .collect();
            return Err(Error::SketchConflict {
                span: self.span,
                sketch: self.id.clone(),
                rows,
            });
        }
        if done.status != forge_sketch::Status::Solved {
            return Err(Error::SketchNotSolved {
                span: self.span,
                sketch: self.id.clone(),
                residual: done.residual,
            });
        }
        self.dof = done.dof.get().unwrap_or(0);
        self.solved = true;
        Ok(())
    }

    /// The stable id an entity's faces are named from: a hash of the sketch's id and the
    /// entity's name path, so adding entities elsewhere renames nothing.
    pub fn seg_id(&self, e: EntityId) -> u64 {
        let name = self.ents.iter().find(|x| x.0 == e).map_or("?", |x| x.1.as_str());
        self.seg_id_of(name)
    }

    /// `seg_id` for every entity at once: a lookup built once (`seg_id` searches the entities,
    /// and a profile of every segment of a large sketch was quadratic).
    fn seg_ids(&self) -> impl Fn(EntityId) -> u64 + '_ {
        // (a small sketch searches, as `seg_id` does: the map costs more than it saves there)
        let mut by: std::collections::HashMap<EntityId, &str> = std::collections::HashMap::new();
        if self.ents.len() > 64 {
            for x in &self.ents {
                by.entry(x.0).or_insert(x.1.as_str());
            }
        }
        move |e| {
            let name = if by.is_empty() {
                self.ents.iter().find(|x| x.0 == e).map_or("?", |x| x.1.as_str())
            } else {
                by.get(&e).copied().unwrap_or("?")
            };
            self.seg_id_of(name)
        }
    }

    fn seg_id_of(&self, name: &str) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for b in self.id.bytes().chain(*b"/").chain(name.bytes()) {
            h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
        }
        // clear of the bits a profile uses for pieces of a kinked curve
        (h >> 24) & 0xff_ffff_ffff
    }

    /// The region whose outside runs through one of `through` (any one if None and there is one).
    /// The sketch's regions, as `forge_sketch::profiles` finds them: those of the solve it came
    /// to while it is still that sketch, worked out once there (a sketch an edit left as it was
    /// keeps its solve, and so its regions); else afresh.
    fn regions(&self, span: Span) -> R<std::borrow::Cow<'_, [Profile]>> {
        let err = |error| Error::SketchProfile {
            span,
            sketch: self.id.clone(),
            error,
        };
        match &self.done.0 {
            Some(d) if d.out.same_bits(&self.s) => {
                match d.regions.get_or_init(|| forge_sketch::profiles(&d.out)) {
                    Ok(ps) => Ok(std::borrow::Cow::Borrowed(&ps[..])),
                    Err(e) => Err(err(e.clone())),
                }
            }
            _ => Ok(std::borrow::Cow::Owned(
                forge_sketch::profiles(&self.s).map_err(err)?,
            )),
        }
    }

    pub fn profile(&self, through: Option<&[EntityId]>, span: Span) -> R<Profile> {
        let ps = self.regions(span)?;
        const PIECE: u64 = 0xffff << 48;
        let mut p = match through {
            None if ps.len() == 1 => ps[0].clone(),
            None => {
                return Err(Error::Regions {
                    span,
                    sketch: self.id.clone(),
                    count: ps.len(),
                });
            }
            Some(ids) => ps
                .iter()
                .find(|p| {
                    p.loops[0]
                        .segments
                        .iter()
                        .any(|g| ids.iter().any(|e| e.0 == g.1 & !PIECE))
                })
                .ok_or_else(|| Error::Regions {
                    span,
                    sketch: self.id.clone(),
                    count: 0,
                })?
                .clone(),
        };
        let seg_id = self.seg_ids();
        for l in &mut p.loops {
            for g in &mut l.segments {
                let (piece, e) = (g.1 & PIECE, EntityId(g.1 & !PIECE));
                g.1 = piece | seg_id(e);
            }
        }
        Ok(p)
    }

    /// The face of the sketch's arrangement round a point (`S.region(at:)`): crossing curves cut
    /// where they meet, its segments named as `profile` names them (a piece of a cut curve by
    /// the curve and its piece). With it, the entities that bound it.
    pub fn region(&self, at: Point2, span: Span) -> R<(Profile, Vec<EntityId>)> {
        const PIECE: u64 = 0xffff << 48;
        let solved = match &self.done.0 {
            Some(d) if d.out.same_bits(&self.s) => &d.out,
            _ => &self.s,
        };
        let mut p = forge_sketch::region_at(solved, &|_| true, at).map_err(|error| Error::SketchRegion {
            span,
            sketch: self.id.clone(),
            error,
        })?;
        let seg_id = self.seg_ids();
        let mut ids = vec![];
        for l in &mut p.loops {
            for g in &mut l.segments {
                let (piece, e) = (g.1 & PIECE, EntityId(g.1 & !PIECE));
                if !ids.contains(&e) {
                    ids.push(e);
                }
                g.1 = piece | seg_id(e);
            }
        }
        Ok((p, ids))
    }

    /// Every region of the sketch, its segments named as `profile` names them.
    pub fn profiles(&self, span: Span) -> R<Vec<Profile>> {
        let ps = self.regions(span)?.into_owned();
        const PIECE: u64 = 0xffff << 48;
        let seg_id = self.seg_ids();
        Ok(ps
            .into_iter()
            .map(|mut p| {
                for l in &mut p.loops {
                    for g in &mut l.segments {
                        let (piece, e) = (g.1 & PIECE, EntityId(g.1 & !PIECE));
                        g.1 = piece | seg_id(e);
                    }
                }
                p
            })
            .collect())
    }

    /// The regions only the entities `ids` bound (a text's glyphs, whatever else the sketch
    /// draws), their segments named as `profile` names them.
    pub fn profiles_among(&self, ids: &[EntityId], span: Span) -> R<Vec<Profile>> {
        let mut keep = ids.to_vec();
        keep.sort_unstable();
        let solved = match &self.done.0 {
            Some(d) if d.out.same_bits(&self.s) => &d.out,
            _ => &self.s,
        };
        let ps =
            forge_sketch::profiles_among(solved, &|e| keep.binary_search(&e).is_ok()).map_err(|error| {
                Error::SketchProfile {
                    span,
                    sketch: self.id.clone(),
                    error,
                }
            })?;
        const PIECE: u64 = 0xffff << 48;
        Ok(ps
            .into_iter()
            .map(|mut p| {
                for l in &mut p.loops {
                    for g in &mut l.segments {
                        let (piece, e) = (g.1 & PIECE, EntityId(g.1 & !PIECE));
                        g.1 = piece | self.seg_id(e);
                    }
                }
                p
            })
            .collect())
    }

    /// The regions of a list of loops: each loop's segments a group per part of its glyph (a
    /// text's; anything else one part), each element's parts overlapping as they will and the
    /// elements kept apart (`forge_sketch::profiles_in_groups`), named as `profile` names them.
    /// Two characters meeting is `Text GlyphsMeet`, naming them.
    pub fn profiles_grouped<'a>(
        &self,
        elements: impl Iterator<Item = &'a [EntityId]>,
        span: Span,
    ) -> R<Vec<Profile>> {
        let text = self.text_segs();
        let part = |e: EntityId| {
            text.binary_search_by_key(&e, |t| t.0)
                .map_or((usize::MAX, 0), |k| (text[k].1, text[k].2))
        };
        let mut groups: Vec<(usize, Vec<EntityId>)> = Vec::new();
        let mut ordinary = Vec::new();
        for (k, el) in elements.enumerate() {
            let first = groups.len();
            for &e in el.iter() {
                let (character, p) = part(e);
                if character == usize::MAX {
                    ordinary.push(e);
                    continue;
                }
                match groups[first..].iter_mut().find(|g| part(g.1[0]).1 == p) {
                    Some(g) => g.1.push(e),
                    None => groups.push((k, vec![e])),
                }
            }
        }
        if groups.is_empty() {
            return self.profiles_among(&ordinary, span);
        }
        if !ordinary.is_empty() {
            // All ordinary contours form one region set so an inner contour remains a hole.
            groups.push((usize::MAX, ordinary));
        }
        let solved = match &self.done.0 {
            Some(d) if d.out.same_bits(&self.s) => &d.out,
            _ => &self.s,
        };
        let ps = forge_sketch::profiles_in_groups(solved, &groups).map_err(|error| match error {
            forge_sketch::ExtractError::Meet { a, b } => {
                const PIECE: u64 = 0xffff << 48;
                let (ca, cb) = (part(EntityId(a.0 & !PIECE)).0, part(EntityId(b.0 & !PIECE)).0);
                if ca == usize::MAX || cb == usize::MAX {
                    return Error::SketchProfile {
                        span,
                        sketch: self.id.clone(),
                        error,
                    };
                }
                crate::feat_error::FeatError::Text {
                    span,
                    problem: crate::feat_error::TextProblem::GlyphsMeet {
                        a: ca.min(cb),
                        b: ca.max(cb),
                    },
                }
                .into()
            }
            error => Error::SketchProfile {
                span,
                sketch: self.id.clone(),
                error,
            },
        })?;
        const PIECE: u64 = 0xffff << 48;
        Ok(ps
            .into_iter()
            .map(|(_, mut p)| {
                for l in &mut p.loops {
                    for g in &mut l.segments {
                        let (piece, e) = (g.1 & PIECE, EntityId(g.1 & !PIECE));
                        g.1 = piece | self.seg_id(e);
                    }
                }
                p
            })
            .collect())
    }

    /// A text's segments, in the order made: each with the place of its character in the string
    /// and its part of the glyph. Empty for a sketch with no text.
    pub fn text_segs(&self) -> &[(EntityId, usize, usize)] {
        self.text_segs.as_deref().map_or(&[], Vec::as_slice)
    }

    /// Records a text's segment (`text_segs`).
    pub fn push_text_seg(&mut self, seg: (EntityId, usize, usize)) {
        self.text_segs.get_or_insert_default().push(seg);
    }

    /// What the solved sketch is as forge-model keeps it.
    pub fn model(&self) -> forge_model::Sketch {
        forge_model::Sketch {
            plane: self.frame,
            on: None,
            at: None,
            solved: self.s.clone(),
            names: self
                .ents
                .iter()
                .filter(|e| !e.1.starts_with('~'))
                .map(|e| (e.1.clone(), e.0))
                .collect(),
            note: Default::default(),
        }
    }
}

impl std::fmt::Debug for Sk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Sk({})", self.id)
    }
}

// a sheet cutout's closed curves taken whole: its own module, so its code and the generics it
// instantiates stay out of the evaluator's codegen units
#[path = "sketch_whole.rs"]
mod whole;

/// Frees the sketches forge-lang's runs on this thread kept (`forge_keep`). A sketch with a named
/// entity is an `Rc` cycle (its `named` holds `Value::Ent`s of itself), so a run never frees one
/// itself (the speed gate's builds do what they did); every host that runs forge-lang must call
/// this between runs, never during one, on the thread that ran them, or each run keeps its
/// sketches for good (5.5 KB a run of a small part natively, ~30 KB an edit in the browser; the
/// hosted server's load soak: 38 KB an op). The one copy: forge-render, `forgecad serve` and
/// forge-sync all call it. About 5,500 instructions a run of a small one-sketch part.
#[inline(never)]
pub fn release_sketches() {
    for x in forge_keep::take_all() {
        if let Ok(sk) = x.downcast::<std::cell::RefCell<Sk>>() {
            let named = std::mem::take(&mut sk.borrow_mut().named);
            drop(named);
        }
    }
}

/// Releases this thread's kept sketches when dropped (`release_sketches`): held by a thread that
/// runs forge-lang for its whole life (a worker, a server's actor), so its end frees what its
/// last runs kept too (the kept list is a thread-local with no destructor: a thread's end alone
/// frees nothing).
#[must_use = "it releases when dropped"]
pub struct ReleaseOnDrop;

impl Drop for ReleaseOnDrop {
    fn drop(&mut self) {
        release_sketches();
    }
}

#[cfg(test)]
mod release {
    use crate::eval::{Eval, Value};

    /// The hosts' release between builds.
    fn release() {
        super::release_sketches();
    }

    /// A sketch's named entities read through it for as long as its run's values are used
    /// (`plan.outline`, `plan.bore`, a text's loops), and it is freed once let go: a sketch with
    /// a named entity is an `Rc` cycle, which outlived its evaluation (every run and edit of a
    /// part kept its sketches). A run frees none itself; it keeps each (`forge_keep`).
    #[test]
    fn kept_sketches_are_freed_when_let_go_and_read_till_then() {
        let src = "sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (60, 30))
  bore = circle((15, 15), 3)
  word = text(\"AB\", at: (30, 10), size: 8)
}
base = extrude(plan.outline, 6)
";
        release();
        let prog = crate::syntax::parse(src).expect("parses");
        let mut ev = Eval::new(src, Default::default(), true, Default::default());
        ev.run(&prog);
        assert!(ev.errors.is_empty(), "{:?}", ev.errors);
        let Some((_, Value::Sketch(sk))) = ev.top_level().into_iter().find(|(n, _)| n == "plan") else {
            panic!("no sketch plan");
        };
        for name in ["outline", "bore", "word"] {
            let v = sk
                .borrow()
                .named
                .iter()
                .find(|x| x.0 == name)
                .map(|x| x.1.clone());
            let ents: Vec<_> = match v {
                Some(Value::Ent(e)) => vec![e],
                Some(Value::List(xs)) => xs
                    .iter()
                    .map(|x| match x {
                        Value::Ent(e) => e.clone(),
                        _ => panic!("{name}: not entities"),
                    })
                    .collect(),
                _ => panic!("{name}: not kept"),
            };
            assert!(
                !ents.is_empty() && ents.iter().all(|e| std::rc::Rc::ptr_eq(&e.sk, &sk)),
                "{name}"
            );
        }
        let gone = std::rc::Rc::downgrade(&sk);
        drop(sk);
        drop(ev);
        // the cycle: kept till let go
        assert!(
            gone.upgrade().is_some(),
            "freed with no release: the cycle is gone?"
        );
        release();
        assert!(gone.upgrade().is_none(), "let go, the sketch was not freed");
    }
}
