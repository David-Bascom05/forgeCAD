//! Separation certificate for pairs of boundary Tri6 patches with no common corner.
//! A shared topological corner or edge is exempt: this audit does not certify
//! absence of secondary contact between adjacent patches or within one patch.
use super::TetFace;
use forge_math::Vec3;

type Controls = [Vec3; 6];
const MAX_DEPTH: usize = 24;

#[derive(Clone, Copy)]
struct Bounds {
    lo: Vec3,
    hi: Vec3,
}
impl Bounds {
    fn empty() -> Self {
        Self {
            lo: Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY),
            hi: Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY),
        }
    }
    fn point(&mut self, p: Vec3) {
        self.lo = Vec3::new(self.lo.x.min(p.x), self.lo.y.min(p.y), self.lo.z.min(p.z));
        self.hi = Vec3::new(self.hi.x.max(p.x), self.hi.y.max(p.y), self.hi.z.max(p.z));
    }
    fn hull(points: &Controls) -> Self {
        let mut b = Self::empty();
        for &p in points {
            b.point(p);
        }
        b
    }
    fn join(&mut self, b: Self) {
        self.point(b.lo);
        self.point(b.hi);
    }
    fn apart(&self, b: &Self, g: f64) -> bool {
        (0..3).any(|k| self.lo[k] - b.hi[k] > g || b.lo[k] - self.hi[k] > g)
    }
    fn span(&self) -> f64 {
        let s = self.hi - self.lo;
        s.x.max(s.y).max(s.z)
    }
}
fn midpoint(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(a.x.midpoint(b.x), a.y.midpoint(b.y), a.z.midpoint(b.z))
}
fn bezier(x: Controls) -> Controls {
    let [a, b, c, ab, bc, ca] = x;
    [
        a,
        b,
        c,
        ab + (ab - midpoint(a, b)),
        bc + (bc - midpoint(b, c)),
        ca + (ca - midpoint(c, a)),
    ]
}
/// De Casteljau subdivision. Each child control is a convex combination of the
/// parent controls, so inherited coordinate uncertainty grows only additively.
fn children([a, b, c, d, e, f]: Controls) -> [Controls; 4] {
    let ad = midpoint(a, d);
    let db = midpoint(d, b);
    let be = midpoint(b, e);
    let ec = midpoint(e, c);
    let cf = midpoint(c, f);
    let fa = midpoint(f, a);
    let ab = midpoint(ad, db);
    let bc = midpoint(be, ec);
    let ca = midpoint(cf, fa);
    // Polar form F((a+b)/2,(a+c)/2), and its cyclic permutations.
    let i = midpoint(midpoint(a, d), midpoint(f, e));
    let j = midpoint(midpoint(b, e), midpoint(d, f));
    let k = midpoint(midpoint(c, f), midpoint(e, d));
    [
        [a, ab, ca, ad, i, fa],
        [ab, b, bc, db, be, j],
        [ca, bc, c, k, ec, cf],
        [ab, bc, ca, j, k, i],
    ]
}
fn max_component(v: Vec3) -> f64 {
    v.x.abs().max(v.y.abs()).max(v.z.abs())
}
/// The vector only chooses a trial direction. All proofs use projections of all
/// six controls, so even a poorly conditioned cross product cannot certify contact away.
fn separates(a: &Controls, b: &Controls, axis: Vec3, margin: f64) -> bool {
    let m = max_component(axis);
    if !(m > 0. && m.is_finite()) {
        return false;
    }
    let axis = axis / m;
    let origin = a[0];
    let range = |p: &Controls| {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for &v in p {
            let t = (v - origin).dot(axis);
            if !t.is_finite() {
                return (f64::NEG_INFINITY, f64::INFINITY);
            }
            lo = lo.min(t);
            hi = hi.max(t);
        }
        (lo, hi)
    };
    let (alo, ahi) = range(a);
    let (blo, bhi) = range(b);
    alo - bhi > margin || blo - ahi > margin
}
fn directions(x: &Controls) -> [Vec3; 3] {
    let edge = |a: Vec3, b: Vec3| {
        let v = b - a;
        let m = max_component(v);
        if m > 0. { v / m } else { v }
    };
    [edge(x[0], x[1]), edge(x[1], x[2]), edge(x[2], x[0])]
}
fn prove(a: &Controls, b: &Controls, margin: f64, depth: usize, work: &mut usize) -> bool {
    if *work == 0 {
        return false;
    }
    *work -= 1;
    let aa = Bounds::hull(a);
    let bb = Bounds::hull(b);
    if aa.apart(&bb, margin) {
        return true;
    }
    let ea = directions(a);
    let eb = directions(b);
    let na = ea[0].cross(ea[1]);
    let nb = eb[0].cross(eb[1]);
    let sep = |axis| separates(a, b, axis, margin);
    if sep(na)
        || sep(nb)
        || ea.iter().any(|x| sep(na.cross(*x)))
        || eb.iter().any(|x| sep(nb.cross(*x)))
        || ea.iter().any(|x| eb.iter().any(|y| sep(x.cross(*y))))
    {
        return true;
    }
    if depth == MAX_DEPTH {
        return false;
    }
    if aa.span() >= bb.span() {
        children(*a).iter().all(|x| prove(x, b, margin, depth + 1, work))
    } else {
        children(*b).iter().all(|x| prove(a, x, margin, depth + 1, work))
    }
}
struct Item {
    id: usize,
    ctrl: Controls,
    bounds: Bounds,
}
struct Node {
    bounds: Bounds,
    range: std::ops::Range<usize>,
    children: Option<[usize; 2]>,
}
fn build(items: &mut [Item], offset: usize, nodes: &mut Vec<Node>) -> usize {
    let mut bounds = Bounds::empty();
    let mut centers = Bounds::empty();
    for i in items.iter() {
        bounds.join(i.bounds);
        centers.point(midpoint(i.bounds.lo, i.bounds.hi));
    }
    let id = nodes.len();
    nodes.push(Node {
        bounds,
        range: offset..offset + items.len(),
        children: None,
    });
    if items.len() > 8 {
        let spread = centers.hi - centers.lo;
        let axis = if spread.x >= spread.y && spread.x >= spread.z {
            0
        } else if spread.y >= spread.z {
            1
        } else {
            2
        };
        let half = items.len() / 2;
        items.select_nth_unstable_by(half, |a, b| {
            a.bounds.lo[axis]
                .midpoint(a.bounds.hi[axis])
                .total_cmp(&b.bounds.lo[axis].midpoint(b.bounds.hi[axis]))
                .then(a.id.cmp(&b.id))
        });
        let (l, r) = items.split_at_mut(half);
        let li = build(l, offset, nodes);
        let ri = build(r, offset + half, nodes);
        nodes[id].children = Some([li, ri]);
    }
    id
}

/// Reject contact or unresolved separation between disjoint-topology exterior
/// Tri6 facets. Supply the exterior returned by `inspect_tets`. Adjacent facets
/// retain the separate local Jacobian and matching-node checks from that inspection.
pub fn check_surface_clearance(points: &[Vec3], faces: &[TetFace]) -> Result<(), String> {
    if faces.is_empty() {
        return Ok(());
    }
    if faces.len() > 200_000 {
        return Err("curved surface clearance exceeds the boundary facet budget".into());
    }
    let mut magnitude = 0.0_f64;
    let mut items = Vec::with_capacity(faces.len());
    for (id, f) in faces.iter().enumerate() {
        let mut p = [Vec3::ZERO; 6];
        for (out, &n) in p.iter_mut().zip(&f.nodes) {
            *out = *points
                .get(n)
                .ok_or("invalid Tri6 node in curved surface clearance")?;
            if !out.is_finite() {
                return Err("nonfinite curved boundary coordinate".into());
            }
            magnitude = magnitude.max(max_component(*out));
        }
        let ctrl = bezier(p);
        items.push(Item {
            id,
            bounds: Bounds::hull(&ctrl),
            ctrl,
        });
    }
    if magnitude > f64::MAX / 128. {
        return Err("curved boundary coordinate scale exceeds the clearance range".into());
    }
    // Per coordinate: original controls are bounded by 3M; conversion costs <8uM,
    // and each level adds at most two midpoint roundings (<8uM). Projecting a
    // difference onto an axis with components <=1 adds <64uM and magnifies
    // coordinate errors by <=6. 4096 eps M covers 24 levels and subnormal rounding.
    let margin = 4096. * f64::EPSILON * magnitude + 4096. * f64::from_bits(1);
    let mut nodes = Vec::new();
    let root = build(&mut items, 0, &mut nodes);
    let mut stack = vec![(root, root)];
    let mut work = 8_000_000usize;
    let mut visits = 0usize;
    while let Some((a, b)) = stack.pop() {
        visits += 1;
        if visits > 16_000_000 {
            return Err("curved surface clearance exhausted its spatial search budget".into());
        }
        let (x, y) = (&nodes[a], &nodes[b]);
        if x.bounds.apart(&y.bounds, margin) {
            continue;
        }
        if a == b
            && let Some([l, r]) = x.children
        {
            stack.extend([(l, l), (l, r), (r, r)]);
            continue;
        }
        if let Some([l, r]) = x.children
            && (y.children.is_none() || x.range.len() >= y.range.len())
        {
            stack.extend([(l, b), (r, b)]);
            continue;
        }
        if let Some([l, r]) = y.children {
            stack.extend([(a, l), (a, r)]);
            continue;
        }
        for i in x.range.clone() {
            for j in y.range.clone() {
                if a == b && i >= j {
                    continue;
                }
                let (s, t) = (&items[i], &items[j]);
                if s.bounds.apart(&t.bounds, margin) {
                    continue;
                }
                if faces[s.id].nodes[..3]
                    .iter()
                    .any(|v| faces[t.id].nodes[..3].contains(v))
                {
                    continue;
                }
                if !prove(&s.ctrl, &t.ctrl, margin, 0, &mut work) {
                    return Err(format!(
                        "could not certify curved surface clearance between exterior facets {} and {} (Tet10 {} and {})",
                        s.id + 1,
                        t.id + 1,
                        faces[s.id].cell + 1,
                        faces[t.id].cell + 1
                    ));
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EDGES, Mesh, inspect_tets};

    fn facing(gap: f64) -> Mesh {
        let mut mesh = Mesh {
            points: vec![],
            cells: vec![],
            loaded: vec![],
            fixed: vec![],
        };
        for side in [0, 1] {
            let z = gap * side as f64;
            let k = if side == 0 { 1. } else { -1. };
            let mut c = [
                Vec3::new(0., 0., z),
                Vec3::new(1., 0., z),
                Vec3::new(0., 1., z),
                Vec3::new(0., 0., z - k),
            ];
            if side == 0 {
                c.swap(1, 2);
            }
            let base = mesh.points.len();
            mesh.points.extend(c);
            for (a, b) in EDGES {
                let mut m = midpoint(c[a], c[b]);
                if a < 3 && b < 3 {
                    m.z += 0.075 * k;
                }
                mesh.points.push(m);
            }
            mesh.cells.push(std::array::from_fn(|i| i + base));
        }
        mesh
    }

    #[test]
    fn rejects_contact_between_locally_certified_curved_elements() {
        for (gap, clear) in [(0.1, false), (0.2, false), (0.201, true), (0.5, true)] {
            let m = facing(gap);
            let inspection = inspect_tets(&m).unwrap();
            assert_eq!(
                check_surface_clearance(&m.points, &inspection.boundary).is_ok(),
                clear,
                "gap {gap}"
            );
        }
    }
}
