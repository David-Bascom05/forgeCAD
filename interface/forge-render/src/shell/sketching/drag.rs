//! Dragging sketch geometry with the solver: a point, a line by its body (both ends carried
//! together), a circle by its rim (its radius). Each frame solves a copy of the sketch as it stood
//! at the press with the grip held at the pointer (`forge_sketch::Sketch::drag_all`), so what is
//! drawn is what the constraints allow. Letting go writes the solved places back into the rows as
//! their numbers: only free points' starting guesses and undimensioned sizes change, so Finish
//! Sketch's write-back edits just those values in place. A point the constraints hold doesn't
//! move, and the status line says so.

use super::SketchMode;
use super::rows::{Pt, Row, V};
use forge_math::Point2;
use forge_sketch::{Entity, EntityId};

type P = (f64, f64);

/// Points held at targets.
type Held = Vec<(EntityId, Point2)>;

fn len(v: P) -> f64 {
    (v.0 * v.0 + v.1 * v.1).sqrt()
}

/// What is held.
#[derive(Clone, Debug, PartialEq)]
pub enum Grip {
    /// A point by its name (`p2`, `l1.b`, `c1` a circle's centre, `a1.c`, `s1.2`).
    Point(String),
    /// A line by its body.
    Line(String),
    /// A circle by its rim.
    Rim(String),
}

/// A drag under way.
#[derive(Clone, Debug)]
pub struct Drag {
    pub grip: Grip,
    /// Where it was pressed, on the plane.
    from: P,
    /// The sketch as it stood at the press.
    start: forge_sketch::Sketch,
    /// Whether the pointer has gone anywhere yet.
    pub moved: bool,
    /// Said while the grip can't follow the pointer.
    pub held: bool,
}

fn short(v: f64) -> V {
    V::of(&forge_agent::short((v * 100.0).round() / 100.0))
}

impl SketchMode {
    /// The solver's point a point name stands for.
    fn point_id(&self, name: &str) -> Option<EntityId> {
        let s = self.solved.as_ref()?;
        let g = &s.solved;
        let (base, part) = name.split_once('.').unwrap_or((name, ""));
        let e = s.names.iter().find(|n| n.0 == base)?.1;
        Some(match (g.entity(e)?, part) {
            (Entity::Point { .. }, "") => e,
            (Entity::Line { a, .. } | Entity::Arc { start: a, .. }, "a") => a,
            (Entity::Line { b, .. } | Entity::Arc { end: b, .. }, "b") => b,
            (
                Entity::Circle { center, .. } | Entity::Arc { center, .. } | Entity::Ellipse { center, .. },
                "" | "c",
            ) => center,
            (Entity::Ellipse { major, .. }, "m") => major,
            (Entity::Spline { .. }, k) => *g.spline_points(e)?.get(k.parse::<usize>().ok()?)?,
            _ => return None,
        })
    }

    fn entity_id(&self, name: &str) -> Option<EntityId> {
        let s = self.solved.as_ref()?;
        s.names.iter().find(|n| n.0 == name).map(|n| n.1)
    }

    /// What a press here would take hold of: the nearest point within reach, else a line's body
    /// or a circle's rim. Projected geometry is the part's, never dragged.
    pub fn grip_at(&self, at: P, reach: f64) -> Option<Grip> {
        let mine = |n: &str| !n.starts_with('j') && !n.starts_with('#');
        let near = self
            .points()
            .into_iter()
            .filter(|(n, _)| mine(n))
            .map(|(n, p)| (len((p.0 - at.0, p.1 - at.1)), n))
            .filter(|c| c.0 < reach)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, n)) = near {
            return Some(Grip::Point(n));
        }
        let e = self.entity_near(at, reach, "lc").filter(|n| mine(n))?;
        Some(if e.starts_with('l') {
            Grip::Line(e)
        } else {
            Grip::Rim(e)
        })
    }

    /// Takes hold of what's under the pointer. False: nothing there to drag.
    pub fn drag_begin(&mut self, at: P, reach: f64) -> bool {
        let Some(grip) = self.grip_at(at, reach) else {
            return false;
        };
        let Some(s) = &self.solved else { return false };
        self.drag = Some(Drag {
            grip,
            from: at,
            start: s.solved.clone(),
            moved: false,
            held: false,
        });
        true
    }

    /// Moves the grip to follow the pointer, the rest solving round it.
    pub fn drag_to(&mut self, at: P) {
        let Some(d) = self.drag.clone() else { return };
        let delta = (at.0 - d.from.0, at.1 - d.from.1);
        if !d.moved && len(delta) < 1e-9 {
            return;
        }
        let mut q = d.start.clone();
        let shift = |p: EntityId| {
            let o = d.start.point(p);
            Point2::new(o.x + delta.0, o.y + delta.1)
        };
        let (points, radius, want): (Held, Option<(EntityId, f64)>, Held) = match &d.grip {
            Grip::Point(n) => {
                let Some(p) = self.point_id(n) else { return };
                let t = vec![(p, shift(p))];
                (t.clone(), None, t)
            }
            Grip::Line(n) => {
                let Some(Entity::Line { a, b }) = self.entity_id(n).and_then(|e| d.start.entity(e)) else {
                    return;
                };
                let t = vec![(a, shift(a)), (b, shift(b))];
                (t.clone(), None, t)
            }
            Grip::Rim(n) => {
                let Some(e) = self.entity_id(n) else { return };
                let Some(Entity::Circle { center, .. }) = d.start.entity(e) else {
                    return;
                };
                let c = d.start.point(center);
                (vec![], Some((e, len((at.0 - c.x, at.1 - c.y)).max(1e-6))), vec![])
            }
        };
        if q.drag_all(&points, radius).is_err() {
            return;
        }
        let missed = want.iter().any(|(p, t)| q.point(*p).distance(*t) > 1e-6)
            || radius.is_some_and(|(e, r)| (q.radius(e) - r).abs() > 1e-6);
        if let Some(s) = &mut self.solved {
            s.solved = q;
        }
        if let Some(dd) = &mut self.drag {
            dd.moved = true;
            dd.held = missed;
        }
    }

    /// Lets go: the rows take the places the drag solved to. True if anything changed; a drag
    /// that went nowhere, or rows that no longer solve as dragged, change nothing.
    pub fn drag_end(&mut self) -> bool {
        let Some(d) = self.drag.take() else { return false };
        if !d.moved {
            return false;
        }
        let mut rows = self.rows.clone();
        self.settle_rows(&mut rows);
        if rows == self.rows {
            self.solved = None;
            self.solve();
            return false;
        }
        match self.build(&rows) {
            Ok(s) => {
                let was = (std::mem::replace(&mut self.rows, rows), self.opened_at.clone());
                self.remember(was.0, was.1);
                self.solved = Some(s);
                self.error = None;
                true
            }
            Err(e) => {
                self.solved = None;
                self.solve();
                self.error = Some(e);
                false
            }
        }
    }

    /// Lets go without keeping anything (Esc): the sketch as it was.
    pub fn drag_cancel(&mut self) {
        if self.drag.take().is_some_and(|d| d.moved) {
            self.solved = None;
            self.solve();
        }
    }

    /// Each row's numbers set to where the solve has its geometry: a free point's place, a
    /// rectangle's corner and size, a circle's radius. Values that didn't move keep their text.
    fn settle_rows(&self, rows: &mut [Row]) {
        let Some(s) = &self.solved else { return };
        let names = super::trim::made_names(rows);
        let at = |n: &str| self.point_id(n).map(|p| s.solved.point(p));
        let set = |v: &mut V, x: f64| {
            if v.num().is_some_and(|o| (o - x).abs() > 1e-6) {
                *v = short(x);
            }
        };
        let put = |p: &mut Pt, q: Option<Point2>| {
            if let (Pt::At(x, y), Some(q)) = (p, q) {
                set(x, q.x);
                set(y, q.y);
            }
        };
        for (k, r) in rows.iter_mut().enumerate() {
            let made = &names[k];
            let row = match r {
                Row::Cons(inner) => inner.as_mut(),
                r => r,
            };
            match row {
                Row::Pt(p) => put(p, made.first().and_then(|n| at(n))),
                Row::Line(a, b) => {
                    let n = &made[0];
                    put(a, at(&format!("{n}.a")));
                    put(b, at(&format!("{n}.b")));
                }
                Row::Circle(c, r) => {
                    let n = &made[0];
                    put(c, at(n));
                    if let Some(e) = self.entity_id(n) {
                        set(r, s.solved.radius(e));
                    }
                }
                Row::Arc(c, a, b, _) => {
                    let n = &made[0];
                    put(c, at(&format!("{n}.c")));
                    put(a, at(&format!("{n}.a")));
                    put(b, at(&format!("{n}.b")));
                }
                Row::Ellipse(c, m, _) => {
                    let n = &made[0];
                    put(c, at(&format!("{n}.c")));
                    put(m, at(&format!("{n}.m")));
                }
                Row::Spline(ps, _) | Row::BSpline(_, ps, _) => {
                    let n = &made[0];
                    for (i, p) in ps.iter_mut().enumerate() {
                        put(p, at(&format!("{n}.{i}")));
                    }
                }
                Row::Poly(ps, open) => {
                    let last = ps.len() - 1;
                    for (i, p) in ps.iter_mut().enumerate() {
                        let q = if *open && i == last {
                            at(&format!("{}.b", made[i - 1]))
                        } else {
                            at(&format!("{}.a", made[i]))
                        };
                        put(p, q);
                    }
                }
                Row::Rect(x, y, w, h) => {
                    if let (Some(p0), Some(p1), Some(p2)) = (
                        at(&format!("{}.a", made[0])),
                        at(&format!("{}.b", made[0])),
                        at(&format!("{}.b", made[1])),
                    ) {
                        set(x, p0.x);
                        set(y, p0.y);
                        set(w, p1.x - p0.x);
                        set(h, p2.y - p1.y);
                    }
                }
                _ => {}
            }
        }
    }

    /// The status line's words for a drag under way.
    pub fn drag_words(&self) -> Option<String> {
        let d = self.drag.as_ref().filter(|d| d.moved)?;
        let what = match &d.grip {
            Grip::Point(n) | Grip::Line(n) | Grip::Rim(n) => n.clone(),
        };
        let free = self.solved.as_ref().map(|s| super::rows::freedom(s).0);
        let dof = match free {
            Some(0) => "fully constrained".to_string(),
            Some(1) => "1 degree of freedom".to_string(),
            Some(n) => format!("{n} degrees of freedom"),
            None => String::new(),
        };
        Some(if d.held {
            format!("Dragging {what}: held by its constraints · {dof}")
        } else {
            format!("Dragging {what} · {dof}")
        })
    }
}
