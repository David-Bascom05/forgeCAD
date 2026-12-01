//! Measured values: numbers read off the part as it stands where they are written, so a param
//! can follow the geometry (`param gap.w = base.end.distance(lid.start)`).
//!
//! On a face, edge or vertex selection of the part built so far: `A.distance(B)`, `A.angle(B)`,
//! `.radius` (one round face or edge), `.area` (faces, summed) and `.length` (edges, summed). They
//! were unknown members before. Checking (no kernel) gives an unknown value.

use crate::builtins::Args;
use crate::error::Error;
use crate::eval::{Eval, R, Value};
use crate::syntax::{Arg, Span};
use crate::values::{Dim, Num};
use forge_agent::select::Ent;
use forge_topo::{Body, Name};

/// The members and methods that measure.
pub const WORDS: &[&str] = &["distance", "angle", "radius", "area", "length"];

/// `A.distance(B)` or `A.angle(B)` (`A` a selection, `B` given as `to` or first).
pub fn between(
    ev: &mut Eval,
    name: &'static str,
    this: Value,
    at: Span,
    args: &[Arg],
    span: Span,
) -> R<Value> {
    ev.measured_now = true;
    let a = Args::bind(ev, name, &["to"], args, span)?;
    let other = a.req("to")?;
    if a.poisoned() || !ev.b.building {
        return Ok(Value::Unresolved);
    }
    let Some(body) = ev.b.body().cloned() else {
        return Ok(Value::Unresolved);
    };
    let (x, y) = (ent_of(&body, this, at)?, ent_of(&body, other, a.span("to"))?);
    let none = |what: &'static str| Error::Measure { span, what };
    let mut cache = forge_agent::facemesh::Cache::default();
    let mesh = forge_agent::facemesh::join(&cache.faces(&body));
    let got = forge_agent::measure::between(&body, &mesh, x, y);
    let pick = |k: &str| got.iter().find(|g| g.0 == k).map(|g| g.1);
    if name == "angle" {
        let deg = pick("angle").ok_or(none("an angle needs two flat faces or straight edges"))?;
        Ok(num(deg.to_radians(), Dim::Angle))
    } else {
        Ok(num(
            pick("distance").ok_or(none("no distance between them"))?,
            Dim::Length,
        ))
    }
}

/// A round face's or edge's radius.
pub fn radius(ev: &mut Eval, this: Value, span: Span) -> R<Value> {
    ev.measured_now = true;
    let Some(body) = ev.b.body().filter(|_| ev.b.building) else {
        return Ok(Value::Unresolved);
    };
    if matches!(&this, Value::Faces(f) if f.names.is_empty()) {
        return Ok(Value::Unresolved);
    }
    let e = ent_of(body, this, span)?;
    let r = forge_agent::select::radius(body, e).ok_or(Error::Measure {
        span,
        what: "the reference is not round",
    })?;
    Ok(num(r, Dim::Length))
}

/// The summed area of faces `names`.
pub fn area(ev: &mut Eval, names: &[Name], span: Span) -> R<Value> {
    ev.measured_now = true;
    let Some(body) = ev.b.body().filter(|_| ev.b.building && !names.is_empty()) else {
        return Ok(Value::Unresolved);
    };
    let mut sum = 0.0;
    for &n in names {
        let f = body.face_by_name(n).ok_or(Error::Measure {
            span,
            what: "a face is not on the part here",
        })?;
        sum += forge_topo::mass::face_area(body, f).map_err(|_| Error::Measure {
            span,
            what: "a face's area could not be found",
        })?;
    }
    Ok(num(sum, Dim::Area))
}

/// The summed length of edges `names`.
pub fn length(ev: &mut Eval, names: &[Name], span: Span) -> R<Value> {
    ev.measured_now = true;
    let Some(body) = ev.b.body().filter(|_| ev.b.building && !names.is_empty()) else {
        return Ok(Value::Unresolved);
    };
    let mut sum = 0.0;
    for &n in names {
        let e = body.edge_by_name(n).ok_or(Error::Measure {
            span,
            what: "an edge is not on the part here",
        })?;
        sum += forge_agent::select::length(body, e);
    }
    Ok(num(sum, Dim::Length))
}

fn num(v: f64, dim: Dim) -> Value {
    Value::Num(Num::konst(v, dim))
}

/// One face, edge or vertex of `body` that a selection names.
fn ent_of(body: &Body, v: Value, span: Span) -> R<Ent> {
    let one = |names: &[Name]| -> R<Name> {
        match names {
            [n] => Ok(*n),
            _ => Err(Error::Measure {
                span,
                what: "a reference measured is one face, edge or vertex",
            }),
        }
    };
    let gone = Error::Measure {
        span,
        what: "the reference is not on the part here",
    };
    match v {
        Value::Faces(f) => body.face_by_name(one(&f.names)?).map(Ent::Face).ok_or(gone),
        Value::Edges(e) => body.edge_by_name(one(&e)?).map(Ent::Edge).ok_or(gone),
        Value::Verts(vs) => {
            let n = one(&vs)?;
            body.vertex_ids()
                .find(|&x| body.vertex(x).name == n)
                .map(Ent::Vert)
                .ok_or(gone)
        }
        o => Err(Error::WrongType {
            span,
            what: "a face, edge or vertex of the part",
            want: crate::values::Ty::Faces,
            found: o.ty(),
        }),
    }
}
