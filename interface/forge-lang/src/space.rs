//! Sketches in space: `sketch NAME(on: space) { .. }`. Points, lines, arcs and splines in the
//! part's frame, held by constraints in three dimensions (forge-sketch's `space` solver), for the
//! paths no plane holds: a pipe run swept along, a space frame's members.
//!
//! The words a space sketch takes (`pt3`, `near3`, `along`, `on`, and `line`, `arc`, `spline`
//! and the constraints in their 3D sense) are its own: they mean this only inside one, and are
//! no built-in names outside (a part's own `along = ..` stays its own).

use crate::error::{EntKind, Error};
use crate::eval::{Eval, Value};
use crate::syntax::{Arg, Span, Stmt};
use crate::values::{Dim, Ty};
use forge_math::{Point3, Vec3};
use forge_sketch::space::{Con3, Ent3, Id, Space, Status};
use std::cell::RefCell;
use std::rc::Rc;

type R<T> = Result<T, Error>;

/// The words a space sketch takes as its own.
pub const NAMES: &[&str] = &[
    "pt3",
    "near3",
    "line",
    "arc",
    "spline",
    "along",
    "on",
    "coincident",
    "parallel",
    "perpendicular",
    "distance",
    "angle",
    "equal",
    "tangent",
    "fix",
];

/// A space sketch as it is built: its solver, each entity's name, and the block's names.
#[derive(Debug)]
pub struct Sp {
    pub id: String,
    pub span: Span,
    pub s: Space,
    pub ents: Vec<(Id, String)>,
    pub named: Vec<(String, Value)>,
    pub dof: usize,
}

/// A space sketch, or one of its entities.
#[derive(Clone, Debug)]
pub enum SpaceVal {
    Sketch(Rc<RefCell<Sp>>),
    Ent(Rc<RefCell<Sp>>, Id),
}

impl SpaceVal {
    pub fn ty(&self) -> Ty {
        match self {
            SpaceVal::Sketch(_) => Ty::Sketch,
            SpaceVal::Ent(..) => Ty::Entity,
        }
    }
}

fn ent(sp: &Rc<RefCell<Sp>>, id: Id) -> Value {
    Value::Space(Rc::new(SpaceVal::Ent(sp.clone(), id)))
}

fn kind(e: &Ent3) -> EntKind {
    match e {
        Ent3::Point { .. } => EntKind::Point,
        Ent3::Line { .. } => EntKind::Line,
        Ent3::Arc { .. } => EntKind::Arc,
        Ent3::Spline { .. } => EntKind::Spline,
    }
}

/// Whether `on:` names the space (the word itself, `space`).
pub fn is_space(args: &[Arg]) -> bool {
    args.iter().any(|a| {
        a.name.as_ref().is_some_and(|(n, _)| n == "on")
            && matches!(&a.value.kind, crate::syntax::ExprKind::Name(n) if n == "space")
    })
}

/// `sketch NAME(on: space) { .. }`: its rows evaluated, solved, bound.
pub fn block(ev: &mut Eval, s: &Stmt, args: &[Arg], body: &[Stmt]) -> R<Value> {
    let id = ev.take_id("sketch", s.span)?;
    if let Some(a) = args
        .iter()
        .find(|a| a.name.as_ref().is_some_and(|(n, _)| n != "on"))
    {
        return Err(Error::UnknownArg {
            span: a.value.span,
            func: "sketch",
            arg: a.name.as_ref().map_or(String::new(), |n| n.0.clone()),
        });
    }
    let sp = Rc::new(RefCell::new(Sp {
        id: id.clone(),
        span: s.span,
        s: Space::new(),
        ents: vec![],
        named: vec![],
        dof: 0,
    }));
    let named = ev.in_space(sp.clone(), body)?;
    sp.borrow_mut().named = named;
    let r = sp.borrow_mut().s.solve();
    if r.status != Status::Solved {
        return Err(Error::SketchNotSolved {
            span: s.span,
            sketch: id,
            residual: r.max_residual,
        });
    }
    let dof = sp.borrow().s.dof();
    sp.borrow_mut().dof = dof;
    if dof > 0 {
        ev.warnings.push(crate::error::Warning::UnderConstrained {
            span: s.span,
            sketch: id.clone(),
            dof,
        });
    }
    // in the history like a sketch: nothing in the kernel, its place and name in the browser
    let model = forge_model::Sketch {
        plane: forge_math::Frame::WORLD,
        on: None,
        at: None,
        solved: forge_sketch::Sketch::new(forge_math::Frame::WORLD),
        names: vec![],
        note: Default::default(),
    };
    ev.push_feature(
        &id,
        "sketch3d",
        forge_model::Feature::Sketch(Box::new(model)),
        s.span,
        vec![],
    )?;
    Ok(Value::Space(Rc::new(SpaceVal::Sketch(sp))))
}

fn len_of(ev: &Eval, v: &Value, span: Span, what: &'static str) -> R<f64> {
    let _ = ev;
    match v {
        Value::Num(n) => Ok(n.v),
        o => Err(Error::WrongType {
            span,
            what,
            want: Ty::Num,
            found: o.ty(),
        }),
    }
}

/// A point the row names: one of this sketch's, a point of the part (`base.end.center`), or
/// `(x, y, z)` (fixed there).
fn point_arg(ev: &mut Eval, sp: &Rc<RefCell<Sp>>, v: Value, span: Span) -> R<Id> {
    match v {
        Value::Space(sv) => match &*sv {
            SpaceVal::Ent(o, id) if Rc::ptr_eq(o, sp) => match o.borrow().s.entity(*id) {
                Some(Ent3::Point { .. }) => Ok(*id),
                Some(e) => Err(Error::WrongEntity {
                    span,
                    want: EntKind::Point,
                    found: kind(e),
                }),
                None => Err(Error::WrongType {
                    span,
                    what: "a point of this sketch",
                    want: Ty::Entity,
                    found: Ty::Entity,
                }),
            },
            o => Err(Error::WrongType {
                span,
                what: "a point of this sketch",
                want: Ty::Entity,
                found: o.ty(),
            }),
        },
        Value::Tuple(t) if t.len() == 3 => {
            let xs = t
                .iter()
                .map(|x| len_of(ev, x, span, "a coordinate"))
                .collect::<R<Vec<f64>>>()?;
            let p = Point3::new(xs[0], xs[1], xs[2]);
            fixed(sp, p, span)
        }
        other => {
            let p = crate::builtins::point_of(ev, other, span)?;
            fixed(sp, p, span)
        }
    }
}

fn fixed(sp: &Rc<RefCell<Sp>>, p: Point3, span: Span) -> R<Id> {
    let mut s = sp.borrow_mut();
    let id = s.s.add_point(p);
    s.s.add_constraint(Con3::Fixed(id, p)).map_err(|_| bad(span))?;
    Ok(id)
}

fn bad(span: Span) -> Error {
    Error::BadValue {
        span,
        what: "a space sketch's row",
        value: f64::NAN,
    }
}

/// An entity of this sketch the row names, of a kind.
fn ent_arg(sp: &Rc<RefCell<Sp>>, v: &Value, want: EntKind, span: Span) -> R<Id> {
    if let Value::Space(sv) = v
        && let SpaceVal::Ent(o, id) = &**sv
        && Rc::ptr_eq(o, sp)
    {
        let k = o.borrow().s.entity(*id).map(kind);
        return match k {
            Some(k) if k == want => Ok(*id),
            Some(k) => Err(Error::WrongEntity { span, want, found: k }),
            None => Err(bad(span)),
        };
    }
    Err(Error::WrongType {
        span,
        what: "an entity of this sketch",
        want: Ty::Entity,
        found: v.ty(),
    })
}

/// A direction: `X`, `Y`, `Z`, a line's `.dir`, an axis, or `(x, y, z)`.
fn dir_arg(ev: &mut Eval, v: Value, span: Span) -> R<Vec3> {
    match v {
        Value::Dir(d) | Value::WorldDir(d) => Ok(d),
        Value::Axis(_, d) => Ok(d.get()),
        Value::Line(_, d, _) => Ok(d.get()),
        Value::Tuple(t) if t.len() == 3 => {
            let xs = t
                .iter()
                .map(|x| len_of(ev, x, span, "a direction"))
                .collect::<R<Vec<f64>>>()?;
            Ok(Vec3::new(xs[0], xs[1], xs[2]))
        }
        o => Err(Error::WrongType {
            span,
            what: "a direction",
            want: Ty::Dir,
            found: o.ty(),
        }),
    }
}

/// A row of a space sketch, inside one. None: not one of its words.
pub fn call(ev: &mut Eval, sp: Rc<RefCell<Sp>>, name: &str, args: &[Arg], span: Span) -> Option<R<Value>> {
    if !NAMES.contains(&name) {
        return None;
    }
    Some(row(ev, sp, name, args, span))
}

fn row(ev: &mut Eval, sp: Rc<RefCell<Sp>>, name: &str, args: &[Arg], span: Span) -> R<Value> {
    use crate::builtins::Args;
    let name: &'static str = NAMES.iter().find(|n| **n == name).copied().unwrap_or("fix");
    let nm = ev.ent_name.as_ref().map(|n| n.0.clone());
    let named = |sp: &Rc<RefCell<Sp>>, id: Id| {
        if let Some(n) = &nm {
            sp.borrow_mut().ents.push((id, n.clone()));
        }
        ent(sp, id)
    };
    let con = |sp: &Rc<RefCell<Sp>>, c: Con3| -> R<Value> {
        sp.borrow_mut().s.add_constraint(c).map_err(|_| bad(span))?;
        Ok(Value::Unresolved)
    };
    match name {
        "pt3" | "near3" => {
            let (x, y, z) = match args {
                [one] if one.name.is_none() => {
                    let v = ev.expr(&one.value)?;
                    let p = crate::builtins::point_of(ev, v, one.value.span)?;
                    (p.x, p.y, p.z)
                }
                _ => {
                    let a = Args::bind(ev, name, &["x", "y", "z"], args, span)?;
                    (
                        a.req_num("x", crate::builtins::LEN)?.v,
                        a.req_num("y", crate::builtins::LEN)?.v,
                        a.req_num("z", crate::builtins::LEN)?.v,
                    )
                }
            };
            let p = Point3::new(x, y, z);
            let id = if name == "pt3" {
                fixed(&sp, p, span)?
            } else {
                sp.borrow_mut().s.add_point(p)
            };
            Ok(named(&sp, id))
        }
        "line" => {
            let a = Args::bind(ev, name, &["a", "b", "construction"], args, span)?;
            let p = point_arg(ev, &sp, a.req("a")?, a.span("a"))?;
            let q = point_arg(ev, &sp, a.req("b")?, a.span("b"))?;
            let cons = a.flag("construction")?;
            let id = sp.borrow_mut().s.add_line(p, q).map_err(|_| bad(span))?;
            sp.borrow_mut()
                .s
                .set_construction(id, cons)
                .map_err(|_| bad(span))?;
            Ok(named(&sp, id))
        }
        "arc" => {
            let a = Args::bind(
                ev,
                name,
                &["center", "from", "to", "normal", "construction"],
                args,
                span,
            )?;
            let c = point_arg(ev, &sp, a.req("center")?, a.span("center"))?;
            let f = point_arg(ev, &sp, a.req("from")?, a.span("from"))?;
            let t = point_arg(ev, &sp, a.req("to")?, a.span("to"))?;
            let n = match a.opt("normal") {
                Some(v) => dir_arg(ev, v, a.span("normal"))?,
                None => {
                    // square to the three as written
                    let s = sp.borrow();
                    let (pc, pf, pt) = (s.s.point(c), s.s.point(f), s.s.point(t));
                    (pf - pc).cross(pt - pc)
                }
            };
            let cons = a.flag("construction")?;
            let id = sp
                .borrow_mut()
                .s
                .add_arc(c, f, t, n)
                .map_err(|_| bad(a.span("normal")))?;
            sp.borrow_mut()
                .s
                .set_construction(id, cons)
                .map_err(|_| bad(span))?;
            Ok(named(&sp, id))
        }
        "spline" => {
            let a = Args::bind(ev, name, &["points", "construction"], args, span)?;
            let Value::List(xs) = a.req("points")? else {
                return Err(Error::WrongType {
                    span: a.span("points"),
                    what: "points",
                    want: Ty::List,
                    found: a.req("points")?.ty(),
                });
            };
            let ids = xs
                .iter()
                .map(|x| point_arg(ev, &sp, x.clone(), a.span("points")))
                .collect::<R<Vec<Id>>>()?;
            let cons = a.flag("construction")?;
            let id = sp
                .borrow_mut()
                .s
                .add_spline(&ids)
                .map_err(|_| bad(a.span("points")))?;
            sp.borrow_mut()
                .s
                .set_construction(id, cons)
                .map_err(|_| bad(span))?;
            Ok(named(&sp, id))
        }
        "along" => {
            let a = Args::bind(ev, name, &["line", "dir"], args, span)?;
            let l = ent_arg(&sp, &a.req("line")?, EntKind::Line, a.span("line"))?;
            let d = dir_arg(ev, a.req("dir")?, a.span("dir"))?;
            con(&sp, Con3::Along(l, d))
        }
        "on" => {
            let a = Args::bind(ev, name, &["point", "of"], args, span)?;
            let p = point_arg(ev, &sp, a.req("point")?, a.span("point"))?;
            let of = a.req("of")?;
            if let Ok(l) = ent_arg(&sp, &of, EntKind::Line, a.span("of")) {
                return con(&sp, Con3::OnLine(p, l));
            }
            let f = crate::builtins::plane_of(ev, of, a.span("of"), "of")?;
            con(&sp, Con3::OnPlane(p, f.origin, f.z().get()))
        }
        "coincident" => {
            let a = Args::bind(ev, name, &["a", "b"], args, span)?;
            let p = point_arg(ev, &sp, a.req("a")?, a.span("a"))?;
            let b = a.req("b")?;
            if let Ok(l) = ent_arg(&sp, &b, EntKind::Line, a.span("b")) {
                return con(&sp, Con3::OnLine(p, l));
            }
            let q = point_arg(ev, &sp, b, a.span("b"))?;
            con(&sp, Con3::Coincident(p, q))
        }
        "parallel" | "perpendicular" | "equal" | "tangent" => {
            let a = Args::bind(ev, name, &["a", "b"], args, span)?;
            let (va, vb) = (a.req("a")?, a.req("b")?);
            let l = ent_arg(
                &sp,
                &va,
                if name == "equal" && ent_arg(&sp, &va, EntKind::Arc, span).is_ok() {
                    EntKind::Arc
                } else {
                    EntKind::Line
                },
                a.span("a"),
            )?;
            let want_b = match name {
                "tangent" => EntKind::Arc,
                "equal" => sp.borrow().s.entity(l).map_or(EntKind::Line, kind),
                _ => EntKind::Line,
            };
            let m = ent_arg(&sp, &vb, want_b, a.span("b"))?;
            con(
                &sp,
                match name {
                    "parallel" => Con3::Parallel(l, m),
                    "perpendicular" => Con3::Perpendicular(l, m),
                    "equal" => Con3::Equal(l, m),
                    _ => Con3::Tangent(l, m),
                },
            )
        }
        "distance" => {
            // distance(p, q, d) between points; distance(l, d) a line's length
            let a = Args::bind(ev, name, &["a", "b", "c"], args, span)?;
            match a.opt("c") {
                Some(_) => {
                    let p = point_arg(ev, &sp, a.req("a")?, a.span("a"))?;
                    let q = point_arg(ev, &sp, a.req("b")?, a.span("b"))?;
                    let d = a.req_num("c", crate::builtins::LEN)?.v;
                    con(&sp, Con3::Distance(p, q, d))
                }
                None => {
                    let l = ent_arg(&sp, &a.req("a")?, EntKind::Line, a.span("a"))?;
                    let d = a.req_num("b", crate::builtins::LEN)?.v;
                    con(&sp, Con3::Length(l, d))
                }
            }
        }
        "angle" => {
            let a = Args::bind(ev, name, &["a", "b", "c"], args, span)?;
            let l = ent_arg(&sp, &a.req("a")?, EntKind::Line, a.span("a"))?;
            let m = ent_arg(&sp, &a.req("b")?, EntKind::Line, a.span("b"))?;
            let v = a.req_num("c", crate::builtins::ANG)?.v;
            con(&sp, Con3::Angle(l, m, v))
        }
        _ => {
            // fix(p): where it is now
            let a = Args::bind(ev, name, &["p"], args, span)?;
            let p = point_arg(ev, &sp, a.req("p")?, a.span("p"))?;
            let at = sp.borrow().s.point(p);
            con(&sp, Con3::Fixed(p, at))
        }
    }
}

/// `S.name` of a space sketch, `l.a`, `l.dir`, `p.x` of its entities.
pub fn member(v: &SpaceVal, name: &str, span: Span) -> R<Value> {
    let unknown = || Error::UnknownMember {
        span,
        ty: v.ty(),
        member: name.into(),
    };
    match v {
        SpaceVal::Sketch(sp) => sp
            .borrow()
            .named
            .iter()
            .find(|n| n.0 == name)
            .map(|n| n.1.clone())
            .ok_or_else(unknown),
        SpaceVal::Ent(sp, id) => {
            let s = sp.borrow();
            match (s.s.entity(*id), name) {
                (Some(Ent3::Point { .. }), "x" | "y" | "z") => {
                    let p = s.s.point(*id);
                    let v = match name {
                        "x" => p.x,
                        "y" => p.y,
                        _ => p.z,
                    };
                    Ok(Value::Num(crate::values::Num::konst(v, Dim::Length)))
                }
                (Some(Ent3::Line { a, .. }), "a") => Ok(ent(sp, *a)),
                (Some(Ent3::Line { b, .. }), "b") => Ok(ent(sp, *b)),
                (Some(Ent3::Arc { a, .. }), "a") => Ok(ent(sp, *a)),
                (Some(Ent3::Arc { b, .. }), "b") => Ok(ent(sp, *b)),
                (Some(Ent3::Arc { c, .. }), "center") => Ok(ent(sp, *c)),
                (Some(Ent3::Line { a, b }), "dir") => {
                    let (p, q) = (s.s.point(*a), s.s.point(*b));
                    Ok(Value::Dir(
                        (q - p).normalize().map_or(Vec3::new(0.0, 0.0, 1.0), |u| u.get()),
                    ))
                }
                _ => Err(unknown()),
            }
        }
    }
}

/// A space sketch's entity as the world point it is (a part's anchors take it).
pub fn point(v: &SpaceVal) -> Option<Point3> {
    match v {
        SpaceVal::Ent(sp, id) => match sp.borrow().s.entity(*id) {
            Some(Ent3::Point { .. }) => Some(sp.borrow().s.point(*id)),
            _ => None,
        },
        _ => None,
    }
}

/// The path pieces of space-sketch curves (in order), as sweep takes them: each a piece and its
/// ends. None: not a space sketch's curve.
pub fn path_piece(v: &SpaceVal) -> Option<(forge_ops::sweep::PathSeg, Point3, Point3)> {
    use forge_ops::sweep::PathSeg;
    let SpaceVal::Ent(sp, id) = v else { return None };
    let s = sp.borrow();
    match s.s.entity(*id)? {
        Ent3::Line { a, b } => {
            let (p, q) = (s.s.point(*a), s.s.point(*b));
            Some((PathSeg::Line { a: p, b: q }, p, q))
        }
        Ent3::Arc { a, b, .. } => {
            let (c, r, n, sweep) = s.s.arc(*id)?;
            let (p, q) = (s.s.point(*a), s.s.point(*b));
            let z = n.normalize()?;
            let frame = forge_math::Frame::from_zx(c, z, p - c)?;
            let circle = forge_geom::Circle { frame, radius: r };
            Some((
                PathSeg::Arc {
                    circle,
                    start: 0.0,
                    sweep,
                },
                p,
                q,
            ))
        }
        Ent3::Spline { .. } | Ent3::Point { .. } => None,
    }
}

/// What a UI shows of a sketch in space and picks from it: its lines (axes, paths), arcs and
/// splines (paths), named points, each as a polyline in the world.
pub fn refs(id: &str, sp: &Rc<RefCell<Sp>>) -> crate::anchors::SketchRefs {
    let s = sp.borrow();
    let mut r = crate::anchors::SketchRefs {
        id: id.to_string(),
        ..Default::default()
    };
    let w = |p: Point3| [p.x, p.y, p.z];
    for (name, v) in &s.named {
        let Value::Space(sv) = v else { continue };
        let SpaceVal::Ent(_, e) = &**sv else { continue };
        let text = format!("{id}.{name}");
        let Some(ent) = s.s.entity(*e) else { continue };
        let line: Vec<[f64; 3]> = match ent {
            Ent3::Point { .. } => {
                r.points.push(text.clone());
                vec![w(s.s.point(*e))]
            }
            Ent3::Line { a, b } => {
                r.lines.push(text.clone());
                vec![w(s.s.point(*a)), w(s.s.point(*b))]
            }
            Ent3::Arc { .. } => {
                r.curves.push(text.clone());
                let Some((c, rad, n, sweep)) = s.s.arc(*e) else {
                    continue;
                };
                let Ent3::Arc { a, .. } = ent else { continue };
                let (Some(z), Some(x)) = (n.normalize(), Some(s.s.point(*a) - c)) else {
                    continue;
                };
                let Some(f) = forge_math::Frame::from_zx(c, z, x) else {
                    continue;
                };
                let k = 32;
                (0..=k)
                    .map(|i| {
                        let t = sweep * i as f64 / k as f64;
                        let (sn, cs) = forge_math::dmath::sin_cos(t);
                        w(f.plane_point(forge_math::Point2::new(rad * cs, rad * sn)))
                    })
                    .collect()
            }
            Ent3::Spline { pts } => {
                r.curves.push(text.clone());
                pts.iter().map(|p| w(s.s.point(*p))).collect()
            }
        };
        r.shapes.push((text, line));
    }
    r
}
