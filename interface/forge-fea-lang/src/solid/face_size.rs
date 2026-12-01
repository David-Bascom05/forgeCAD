//! Face sizes on a solid, anchored by place: the CAD face nearest the point takes the size.
use super::boundary;
use crate::mesh_control::{Control, Kind};
use forge_math::{Point3, tol};
use forge_topo::{Body, FaceId};

/// Each face-size control's one-based index, its size, and the CAD face it names or why none:
/// the nearest face within half the global size `h`, refused when two are equally near.
pub(crate) type Found = (usize, f64, Result<FaceId, String>);

pub(crate) fn resolve(body: &Body, controls: &[Control], h: f64) -> Result<Vec<Found>, String> {
    let wanted: Vec<_> = controls
        .iter()
        .enumerate()
        .filter_map(|(i, c)| match c.kind {
            Kind::FaceSize { size } => Some((i + 1, c.at, size)),
            _ => None,
        })
        .collect();
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    let chord = (h * 0.05)
        .min(body.faces_box().diagonal() * 0.002)
        .max(tol::LINEAR);
    let b = boundary::prepare(body, chord)?;
    let mut out = Vec::with_capacity(wanted.len());
    for (i, at, size) in wanted {
        let mut near = std::collections::BTreeMap::<FaceId, f64>::new();
        for (t, tri) in b.triangles.iter().enumerate() {
            let face = b.original_faces[b.face_of[t].index()];
            let d = point_triangle(at, tri.map(|v| b.nodes[v as usize]));
            let e = near.entry(face).or_insert(f64::INFINITY);
            *e = e.min(d);
        }
        let mut near: Vec<(f64, FaceId)> = near.into_iter().map(|(f, d)| (d, f)).collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let found = match near.as_slice() {
            [] => Err("the part has no faces".into()),
            [(d, _), ..] if *d > 0.5 * h => Err(format!(
                "no CAD face within {} mm (nearest {} mm)",
                short(0.5 * h),
                short(*d)
            )),
            [(d0, _), (d1, _), ..] if *d1 <= d0 + 1e-9 * (1. + d0) => {
                Err("two CAD faces are equally near (an edge or corner); move the control onto one".into())
            }
            [(_, f), ..] => Ok(*f),
        };
        out.push((i, size, found));
    }
    Ok(out)
}

/// Distance from `p` to the triangle `[a, b, c]` (closest point by regions, after Ericson).
fn point_triangle(p: Point3, [a, b, c]: [Point3; 3]) -> f64 {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0. && d2 <= 0. {
        return p.distance(a);
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0. && d4 <= d3 {
        return p.distance(b);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0. && d1 >= 0. && d3 <= 0. {
        let v = d1 / (d1 - d3);
        return p.distance(a + ab * v);
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0. && d5 <= d6 {
        return p.distance(c);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0. && d2 >= 0. && d6 <= 0. {
        let w = d2 / (d2 - d6);
        return p.distance(a + ac * w);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0. && (d4 - d3) >= 0. && (d5 - d6) >= 0. {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return p.distance(b + (c - b) * w);
    }
    let denom = 1. / (va + vb + vc);
    let (v, w) = (vb * denom, vc * denom);
    p.distance(a + ab * v + ac * w)
}

fn short(v: f64) -> String {
    let s = format!("{v:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}
