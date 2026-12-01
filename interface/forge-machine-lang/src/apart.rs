//! Two machine bodies proven apart through travel on the makers' meshes: the exact least distance
//! between their triangles, less the sag each mesh is grown by and how far the moving one can move
//! within each piece of travel (`prove_apart_on_meshes`). Where their envelopes are too padded to
//! prove a near pair apart (the UMC-750's cradle turning 20 to 33 mm from its base), the meshes
//! can; the proof is recorded in the record with the meshes' hashes, and stands where those match
//! the shipped index (forgecad machine model apart).
use crate::HostMeshes;
use forge_machine::def::{JointType, MachineDef};
use forge_machine::kin::{self, Rigid, V3};

/// What a proof found.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshApart {
    /// The joint between the bodies, and its travel proven over.
    pub joint: String,
    pub range: [f64; 2],
    /// The least the meshes, grown by their sag, keep apart over the travel (mm), each piece's
    /// least distance less its motion bound and the two sags.
    pub least: f64,
    /// The nearest the meshes came at the pieces' middles, less the two sags (mm), and where
    /// (the joint's value).
    pub nearest: f64,
    pub at: f64,
    /// The pieces of travel it took.
    pub pieces: usize,
    /// Each body's mesh file and its hash (models::mesh_hash).
    pub hashes: Vec<(String, String)>,
    /// The sags used.
    pub sags: [f64; 2],
}

struct Body {
    tris: Vec<[V3; 3]>,
    probes: Vec<V3>,
    sag: f64,
    link: Option<usize>,
    file: String,
    hash: String,
}

fn body(def: &MachineDef, name: &str, meshes: &HostMeshes) -> Result<Body, String> {
    use forge_machine_builder::model_files::{Piece, read};
    let index = forge_machine_builder::models::shipped_index(&def.name)
        .ok_or_else(|| format!("{}: forgecad ships no model of it", def.name))?;
    let m = index
        .iter()
        .find(|m| m.body.as_deref() == Some(name))
        .ok_or_else(|| format!("{name}: no shipped model"))?;
    let sag = m.sag.ok_or_else(|| format!("{name}: no measured sag"))?;
    let bytes = meshes
        .get(&m.file)
        .ok_or_else(|| format!("{name}: its mesh ({}) is not here", m.file))?;
    let piece = Piece::join(&read(&m.file, bytes)?);
    let tris = piece
        .tri
        .iter()
        .map(|t| t.map(|i| m.place(piece.pos[i as usize])))
        .collect();
    let probes = piece
        .components()
        .iter()
        .filter_map(|c| c.pos.first().map(|p| m.place(*p)))
        .collect();
    let b = def
        .bodies
        .iter()
        .find(|b| b.name == name)
        .ok_or_else(|| format!("{name}: not a body of {}", def.name))?;
    Ok(Body {
        tris,
        probes,
        sag,
        link: def.joint_index(&b.link),
        file: m.file.clone(),
        hash: forge_machine_builder::models::mesh_hash(bytes),
    })
}

/// A bounding-volume tree over triangles (median splits on the widest axis).
struct Bvh {
    lo: Vec<V3>,
    hi: Vec<V3>,
    kids: Vec<Option<(usize, usize)>>,
    range: Vec<(usize, usize)>,
    tris: Vec<[V3; 3]>,
}

impl Bvh {
    fn new(mut tris: Vec<[V3; 3]>) -> Bvh {
        let mut b = Bvh {
            lo: vec![],
            hi: vec![],
            kids: vec![],
            range: vec![],
            tris: vec![],
        };
        let n = tris.len();
        b.build(&mut tris, 0, n);
        b.tris = tris;
        b
    }

    fn build(&mut self, t: &mut [[V3; 3]], first: usize, n: usize) -> usize {
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for tri in &t[first..first + n] {
            for p in tri {
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
        }
        let me = self.lo.len();
        self.lo.push(lo);
        self.hi.push(hi);
        self.kids.push(None);
        self.range.push((first, n));
        if n > 4 {
            let k = (0..3)
                .max_by(|&a, &b| (hi[a] - lo[a]).total_cmp(&(hi[b] - lo[b])))
                .unwrap_or(0);
            let c = |x: &[V3; 3]| x[0][k] + x[1][k] + x[2][k];
            t[first..first + n].select_nth_unstable_by(n / 2, |a, b| c(a).total_cmp(&c(b)));
            let l = self.build(t, first, n / 2);
            let r = self.build(t, first + n / 2, n - n / 2);
            self.kids[me] = Some((l, r));
        }
        me
    }
}

fn box_gap(alo: &V3, ahi: &V3, blo: &V3, bhi: &V3) -> f64 {
    let mut s = 0.0;
    for k in 0..3 {
        let d = (blo[k] - ahi[k]).max(alo[k] - bhi[k]).max(0.0);
        s += d * d;
    }
    s.sqrt()
}

/// The least distance between the two trees' triangles, exactly; or, once some pair is nearer
/// than `fail`, that pair's distance (the caller needs no more: it is short).
fn least(a: &Bvh, b: &Bvh, fail: f64) -> f64 {
    let mut best = f64::INFINITY;
    let mut stack = vec![(0usize, 0usize)];
    while let Some((x, y)) = stack.pop() {
        if best < fail {
            break;
        }
        let g = box_gap(&a.lo[x], &a.hi[x], &b.lo[y], &b.hi[y]);
        if g >= best {
            continue;
        }
        match (a.kids[x], b.kids[y]) {
            (None, None) => {
                let (fa, na) = a.range[x];
                let (fb, nb) = b.range[y];
                for s in &a.tris[fa..fa + na] {
                    for t in &b.tris[fb..fb + nb] {
                        best = best.min(tri_tri(s, t));
                    }
                }
            }
            (Some((l, r)), None) => stack.extend([(l, y), (r, y)]),
            (None, Some((l, r))) => stack.extend([(x, l), (x, r)]),
            (Some((l, r)), Some((m, n))) => {
                let wa = (0..3).map(|k| a.hi[x][k] - a.lo[x][k]).fold(0.0, f64::max);
                let wb = (0..3).map(|k| b.hi[y][k] - b.lo[y][k]).fold(0.0, f64::max);
                if wa >= wb {
                    stack.extend([(l, y), (r, y)]);
                } else {
                    stack.extend([(x, m), (x, n)]);
                }
            }
        }
    }
    best
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn lerp(a: V3, b: V3, t: f64) -> V3 {
    [
        a[0] + t * (b[0] - a[0]),
        a[1] + t * (b[1] - a[1]),
        a[2] + t * (b[2] - a[2]),
    ]
}
fn dist(a: V3, b: V3) -> f64 {
    dot(sub(a, b), sub(a, b)).sqrt()
}

/// The distance from `p` to triangle `t` (Ericson 5.1.5).
fn point_tri(p: V3, t: &[V3; 3]) -> f64 {
    let (a, b, c) = (t[0], t[1], t[2]);
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let (d1, d2) = (dot(ab, ap), dot(ac, ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return dist(p, a);
    }
    let bp = sub(p, b);
    let (d3, d4) = (dot(ab, bp), dot(ac, bp));
    if d3 >= 0.0 && d4 <= d3 {
        return dist(p, b);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return dist(p, lerp(a, b, d1 / (d1 - d3)));
    }
    let cp = sub(p, c);
    let (d5, d6) = (dot(ab, cp), dot(ac, cp));
    if d6 >= 0.0 && d5 <= d6 {
        return dist(p, c);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return dist(p, lerp(a, c, d2 / (d2 - d6)));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return dist(p, lerp(b, c, (d4 - d3) / ((d4 - d3) + (d5 - d6))));
    }
    let den = 1.0 / (va + vb + vc);
    let (v, w) = (vb * den, vc * den);
    let q = [
        a[0] + ab[0] * v + ac[0] * w,
        a[1] + ab[1] * v + ac[1] * w,
        a[2] + ab[2] * v + ac[2] * w,
    ];
    dist(p, q)
}

/// The distance between segments p0p1 and q0q1 (Ericson 5.1.9).
fn seg_seg(p0: V3, p1: V3, q0: V3, q1: V3) -> f64 {
    let (d1, d2, r) = (sub(p1, p0), sub(q1, q0), sub(p0, q0));
    let (a, e, f) = (dot(d1, d1), dot(d2, d2), dot(d2, r));
    let eps = 1e-12;
    let (s, t);
    if a <= eps && e <= eps {
        return dist(p0, q0);
    }
    if a <= eps {
        s = 0.0;
        t = (f / e).clamp(0.0, 1.0);
    } else {
        let c = dot(d1, r);
        if e <= eps {
            t = 0.0;
            s = (-c / a).clamp(0.0, 1.0);
        } else {
            let b = dot(d1, d2);
            let den = a * e - b * b;
            let s0 = if den > eps {
                ((b * f - c * e) / den).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let t0 = (b * s0 + f) / e;
            if t0 < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t0 > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            } else {
                t = t0;
                s = s0;
            }
        }
    }
    dist(lerp(p0, p1, s), lerp(q0, q1, t))
}

/// Whether segment p0p1 meets triangle t (its plane crossed inside it, or lying in it touching).
fn seg_hits_tri(p0: V3, p1: V3, t: &[V3; 3]) -> bool {
    let n = cross(sub(t[1], t[0]), sub(t[2], t[0]));
    let (d0, d1) = (dot(n, sub(p0, t[0])), dot(n, sub(p1, t[0])));
    if d0 * d1 > 0.0 || (d0 == 0.0 && d1 == 0.0) {
        // apart from the plane (or in it: then the edges' distances, below, find any touch)
        return false;
    }
    let x = lerp(p0, p1, d0 / (d0 - d1));
    point_tri(x, t) <= 1e-9
}

/// The distance between two triangles: 0 where they meet, else the least over their vertices
/// against the other's face and their edges against each other's.
fn tri_tri(s: &[V3; 3], t: &[V3; 3]) -> f64 {
    for i in 0..3 {
        if seg_hits_tri(s[i], s[(i + 1) % 3], t) || seg_hits_tri(t[i], t[(i + 1) % 3], s) {
            return 0.0;
        }
    }
    let mut d = f64::INFINITY;
    for i in 0..3 {
        d = d.min(point_tri(s[i], t)).min(point_tri(t[i], s));
        for j in 0..3 {
            d = d.min(seg_seg(s[i], s[(i + 1) % 3], t[j], t[(j + 1) % 3]));
        }
    }
    d
}

/// Bodies `a` and `b` of `def` proven apart (at least `clearance` mm, each mesh grown by its
/// sag) over the whole travel of the one joint between them (the others at their home), on the
/// meshes `meshes` supplies: the travel bisected (to `step`, degrees for a rotary, mm for a
/// linear joint) until in each piece the least distance between the meshes at its middle, less
/// how far the moving body's points can move within it (its farthest point from a rotary's axis
/// times the half angle; a linear joint's half travel) and the two sags, keeps the clearance,
/// and each body lies outside the other's envelope there. Err with where it could not.
pub fn prove_apart_on_meshes(
    def: &MachineDef,
    a: &str,
    b: &str,
    meshes: &HostMeshes,
    clearance: f64,
    step: f64,
) -> Result<MeshApart, String> {
    let (ba, bb) = (body(def, a, meshes)?, body(def, b, meshes)?);
    let name = |l: Option<usize>| l.map_or("base", |i| def.joints[i].name.as_str());
    let (Some(ca), Some(cb)) = (def.chain(name(ba.link)), def.chain(name(bb.link))) else {
        return Err("no kinematic chain".into());
    };
    let mut js: Vec<usize> = ca.iter().filter(|j| !cb.contains(j)).copied().collect();
    js.extend(cb.iter().filter(|j| !ca.contains(j)));
    let [j] = js[..] else {
        return Err(format!(
            "{a} and {b}: {} joints between them; one is proven over",
            js.len()
        ));
    };
    let jt = &def.joints[j];
    let range = jt.range.ok_or_else(|| format!("joint {}: no travel", jt.name))?;
    let home: Vec<f64> = def.joints.iter().map(|x| x.home).collect();
    // the body the joint moves, and its farthest point from the joint's axis (at home: the axis
    // is fixed while only this joint moves)
    let moving_a = ca.contains(&j);
    let mover = if moving_a { &ba } else { &bb };
    let lever = match jt.ty {
        JointType::Rotary => {
            // a rotary's pivot and axis are in the base frame at home, as the meshes are
            let (o, u) = (jt.pivot, jt.axis);
            let n = dot(u, u).sqrt();
            let u = [u[0] / n, u[1] / n, u[2] / n];
            mover
                .tris
                .iter()
                .flatten()
                .map(|p| {
                    let v = sub(*p, o);
                    let along = dot(v, u);
                    (dot(v, v) - along * along).max(0.0).sqrt()
                })
                .fold(0.0, f64::max)
        }
        JointType::Linear => 1.0,
    };
    let to_rad = |h: f64| match jt.ty {
        JointType::Rotary => h.to_radians(),
        JointType::Linear => h,
    };
    // the bodies' envelopes, for the inside test
    let solid = |n: &str| {
        def.bodies
            .iter()
            .find(|x| x.name == n)
            .and_then(|x| x.solid.clone())
    };
    let (ea, eb) = (solid(a), solid(b));
    let sags = ba.sag + bb.sag;
    // the static body's tree once, in its own frame at home
    let (stat, mov) = if moving_a { (&bb, &ba) } else { (&ba, &bb) };
    let tree = Bvh::new(stat.tris.clone());
    let mut least_all = f64::INFINITY;
    let (mut nearest, mut near_at) = (f64::INFINITY, range[0]);
    let mut pieces = 0;
    let mut stack = vec![(range[0], range[1])];
    while let Some((s, e)) = stack.pop() {
        pieces += 1;
        let (m, h) = (0.5 * (s + e), 0.5 * (e - s));
        let mut q = home.clone();
        q[j] = m;
        let pose = kin::pose(def, &q);
        let at = |l: Option<usize>| l.map_or(Rigid::ID, |i| pose[i]);
        // the moving body into the static one's frame
        let rel = at(stat.link).inverse().then(&at(mov.link));
        let moved = Bvh::new(mov.tris.iter().map(|t| t.map(|p| rel.apply(p))).collect());
        let motion = lever * to_rad(h);
        let need = clearance + motion + sags;
        let d = least(&moved, &tree, need);
        // each outside the other's envelope (its solid) at the middle
        let back = rel.inverse();
        let (e_stat, e_mov) = if moving_a { (&eb, &ea) } else { (&ea, &eb) };
        let outside =
            |probes: &[V3], f: &dyn Fn(V3) -> V3, env: &Option<std::sync::Arc<forge_machine::mesh::Tree>>| {
                env.as_ref()
                    .is_some_and(|t| probes.iter().all(|p| t.inside(f(*p)) == Some(false)))
            };
        let apart = outside(&mov.probes, &|p| rel.apply(p), e_stat)
            && outside(&stat.probes, &|p| back.apply(p), e_mov);
        if d >= need && apart {
            least_all = least_all.min(d - motion - sags);
            if d - sags < nearest {
                (nearest, near_at) = (d - sags, m);
            }
            continue;
        }
        if e - s <= step {
            return Err(format!(
                "{a} and {b}: not proven at {} {m:.2}: the meshes {d:.1} mm apart, {need:.1} needed{}",
                jt.name,
                if apart {
                    ""
                } else {
                    " (or one within the other's envelope)"
                }
            ));
        }
        stack.push((s, m));
        stack.push((m, e));
    }
    Ok(MeshApart {
        joint: jt.name.clone(),
        range,
        least: least_all,
        nearest,
        at: near_at,
        pieces,
        hashes: vec![
            (ba.file.clone(), ba.hash.clone()),
            (bb.file.clone(), bb.hash.clone()),
        ],
        sags: [ba.sag, bb.sag],
    })
}

/// The record's pairs proven `apart` on meshes (`apart_meshes`) whose proof does not stand here:
/// a cited mesh's hash not the shipped index's (the mesh re-shipped since), or not that of the
/// bytes the host supplies. Each is taken out of `def`'s `apart` (both ways), so it is checked
/// per job like any other pair, and returned, to be said.
pub fn standing(def: &mut MachineDef, meshes: &HostMeshes) -> Vec<(String, String)> {
    let index = forge_machine_builder::models::shipped_index(&def.name).unwrap_or_default();
    let holds = |f: &str, h: &str| {
        index.iter().any(|m| m.file == f && m.hash.as_deref() == Some(h))
            && meshes
                .get(f)
                .is_none_or(|b| forge_machine_builder::models::mesh_hash(b) == h)
    };
    let stale: Vec<(String, String)> = def
        .bodies
        .iter()
        .flat_map(|b| {
            b.apart_meshes
                .iter()
                .filter(|(_, fs)| !fs.iter().all(|(f, h)| holds(f, h)))
                .map(|(o, _)| (b.name.clone(), o.clone()))
        })
        .collect();
    for (a, o) in &stale {
        for b in &mut def.bodies {
            if &b.name == a {
                b.apart.retain(|x| x != o);
                b.apart_meshes.retain(|(x, _)| x != o);
            } else if &b.name == o {
                b.apart.retain(|x| x != a);
            }
        }
    }
    stale
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triangles_a_known_distance_apart_and_meeting() {
        let t = [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]];
        let up = t.map(|p| [p[0], p[1], p[2] + 5.0]);
        assert!((tri_tri(&t, &up) - 5.0).abs() < 1e-9);
        // a triangle through the other's face
        let through = [[1.0, 1.0, -1.0], [1.0, 1.0, 1.0], [2.0, 2.0, 1.0]];
        assert_eq!(tri_tri(&t, &through), 0.0);
        // edges crossing above each other, 3 apart
        let e = [[5.0, -5.0, 3.0], [5.0, 20.0, 3.0], [6.0, 20.0, 30.0]];
        assert!((tri_tri(&t, &e) - 3.0).abs() < 1e-9);
        // the trees agree with every pair
        let a = Bvh::new(vec![t]);
        let b = Bvh::new(vec![up, e]);
        assert!((least(&a, &b, 0.0) - 3.0).abs() < 1e-9);
    }
}
