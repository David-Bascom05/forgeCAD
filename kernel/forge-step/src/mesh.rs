//! A closed, oriented triangle mesh (an STL, a 3MF or an OBJ) as a faceted solid: neighbouring
//! triangles that lie in one plane merged into one planar face, each face bounded by the edges it
//! shares with other faces, and the body made as every reader's (`finish`) and checked. Refused
//! when it isn't a solid: an edge with no neighbour (open), used twice the same way (not
//! oriented), or shared by more than two triangles (not manifold).

use crate::heal::{PEdge, PFace, Proto};
use crate::part21::Limits;
use crate::read::{Stats, finish};
use forge_geom::{Curve, Line, Plane, Surface};
use forge_math::{Frame, Interval, Point3};
use forge_topo::{Body, Name};
use std::collections::HashMap;

/// The mesh's positions and triangles (counter-clockwise seen from outside) as one solid.
pub fn solid(positions: &[Point3], triangles: &[[u32; 3]], lim: &Limits) -> Result<Body, String> {
    // one vertex per place (a mesh file repeats them per triangle)
    let key = |p: &Point3| [p.x, p.y, p.z].map(|c| (c * 1e7).round() as i64);
    let mut at: HashMap<[i64; 3], usize> = HashMap::new();
    let mut pts: Vec<Point3> = Vec::new();
    let mut idx = Vec::with_capacity(positions.len());
    for p in positions {
        let n = *at.entry(key(p)).or_insert_with(|| {
            pts.push(*p);
            pts.len() - 1
        });
        idx.push(n);
    }
    let mut tris: Vec<[usize; 3]> = Vec::with_capacity(triangles.len());
    let mut normals = Vec::with_capacity(triangles.len());
    for t in triangles {
        let v = t.map(|i| idx.get(i as usize).copied());
        let [Some(a), Some(b), Some(c)] = v else {
            return Err("a triangle names a vertex the mesh hasn't".into());
        };
        if a == b || b == c || a == c {
            continue;
        }
        let Some(n) = (pts[b] - pts[a]).cross(pts[c] - pts[a]).normalize() else {
            continue;
        };
        tris.push([a, b, c]);
        normals.push(n);
    }
    if tris.len() < 4 {
        return Err("too few triangles to close a solid".into());
    }
    // each directed edge's triangle; its reverse is the neighbour across it
    let mut by_edge: HashMap<(usize, usize), usize> = HashMap::with_capacity(tris.len() * 3);
    for (k, t) in tris.iter().enumerate() {
        for e in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            if by_edge.insert(e, k).is_some() {
                return Err("not oriented, or not manifold: an edge is used twice the same way".into());
            }
        }
    }
    let open = by_edge
        .keys()
        .filter(|(a, b)| !by_edge.contains_key(&(*b, *a)))
        .count();
    if open > 0 {
        return Err(format!("not closed: {open} edges have no neighbour"));
    }
    // coplanar neighbours as one face
    let mut uf: Vec<usize> = (0..tris.len()).collect();
    fn root(uf: &mut [usize], mut i: usize) -> usize {
        while uf[i] != i {
            uf[i] = uf[uf[i]];
            i = uf[i];
        }
        i
    }
    for (k, t) in tris.iter().enumerate() {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let u = by_edge[&(b, a)];
            let (nk, nu) = (normals[k].get(), normals[u].get());
            let off = tris[u]
                .iter()
                .map(|&v| (pts[v] - pts[t[0]]).dot(nk).abs())
                .fold(0.0, f64::max);
            if nk.dot(nu) > 1.0 - 1e-12 && off < 1e-9 {
                let (x, y) = (root(&mut uf, k), root(&mut uf, u));
                uf[x.max(y)] = x.min(y);
            }
        }
    }
    let group: Vec<usize> = (0..tris.len()).map(|k| root(&mut uf, k)).collect();
    // the faces: each group's boundary (edges whose neighbour is in another group), chained
    let mut faces_of: std::collections::BTreeMap<usize, Vec<(usize, usize)>> = Default::default();
    for (k, t) in tris.iter().enumerate() {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            if group[by_edge[&(b, a)]] != group[k] {
                faces_of.entry(group[k]).or_default().push((a, b));
            }
        }
    }
    let salt = Name::feature(1).with_str("mesh");
    let mut proto = Proto {
        salt,
        ..Proto::default()
    };
    proto.verts = pts
        .iter()
        .enumerate()
        .map(|(i, p)| (*p, salt.with_str("v").with(i as u64)))
        .collect();
    let mut edge_of: HashMap<(usize, usize), usize> = HashMap::new();
    for (g, edges) in &faces_of {
        let mut from: HashMap<usize, Vec<usize>> = HashMap::new();
        for (k, e) in edges.iter().enumerate() {
            from.entry(e.0).or_default().push(k);
        }
        let mut used = vec![false; edges.len()];
        let mut loops = Vec::new();
        for s in 0..edges.len() {
            if used[s] {
                continue;
            }
            let mut lp = Vec::new();
            let mut k = s;
            loop {
                used[k] = true;
                let (a, b) = edges[k];
                let (lo, hi) = (a.min(b), a.max(b));
                let e = *edge_of.entry((lo, hi)).or_insert_with(|| {
                    let d = pts[hi] - pts[lo];
                    let len = d.length();
                    proto.edges.push(PEdge {
                        curve: Curve::Line(Line {
                            origin: pts[lo],
                            dir: d.normalize().expect("a triangle's edge has a length"),
                        }),
                        range: Interval::new(0.0, len),
                        start: lo,
                        end: hi,
                        name: salt.with_str("e").with(proto.edges.len() as u64),
                    });
                    proto.edges.len() - 1
                });
                lp.push((e, a == lo));
                match from.get(&b).and_then(|ks| ks.iter().copied().find(|&j| !used[j])) {
                    Some(j) => k = j,
                    None => break,
                }
            }
            loops.push(lp);
        }
        let n = normals[*g];
        let frame = Frame::from_z(pts[tris[*g][0]], n);
        proto.faces.push(PFace {
            surface: Surface::Plane(Plane { frame }),
            same_sense: true,
            name: salt.with_str("f").with(proto.faces.len() as u64),
            shell: 0,
            loops,
        });
    }
    proto.shells = 1;
    let mut stats = Stats::default();
    finish(proto, 1e-6, lim, &mut stats).map(|(b, _, _)| b)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box's 12 triangles, outward.
    fn cube(s: f64) -> (Vec<Point3>, Vec<[u32; 3]>) {
        let p = |x: f64, y: f64, z: f64| Point3::new(x * s, y * s, z * s);
        let v = vec![
            p(0.0, 0.0, 0.0),
            p(1.0, 0.0, 0.0),
            p(1.0, 1.0, 0.0),
            p(0.0, 1.0, 0.0),
            p(0.0, 0.0, 1.0),
            p(1.0, 0.0, 1.0),
            p(1.0, 1.0, 1.0),
            p(0.0, 1.0, 1.0),
        ];
        let t = vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ];
        (v, t)
    }

    #[test]
    fn a_cubes_triangles_make_a_six_faced_solid() {
        let (v, t) = cube(10.0);
        let b = solid(&v, &t, &Limits::default()).unwrap();
        assert_eq!(b.faces.len(), 6);
        assert!(forge_topo::check(&b).is_empty());
        let m = forge_topo::mass::mass(&b).unwrap();
        assert!((m.volume - 1000.0).abs() < 1e-6, "{}", m.volume);
    }

    #[test]
    fn an_open_or_flipped_mesh_is_refused() {
        let (v, mut t) = cube(10.0);
        t.pop();
        assert!(
            solid(&v, &t, &Limits::default())
                .unwrap_err()
                .contains("not closed")
        );
        let (v, mut t) = cube(10.0);
        t[0] = [0, 1, 2];
        assert!(solid(&v, &t, &Limits::default()).is_err());
    }
}
