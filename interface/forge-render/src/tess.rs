//! Builds a part's levels of detail from the kernel's tessellation: finer ones at a chord, the
//! farthest by clustering a coarse one (a part's topology floors its tessellation: research/render).

use crate::mesh::{ALWAYS, EdgeRange, FaceRange, Lod, PartMesh, SEGMENT, VERTEX};
use forge_geom::{CurveGeom, SurfaceGeom};
use forge_math::ipow::Powi as _;
use forge_math::{Point3, Vec3};
use forge_mesh::tessellate::tessellate_tolerant;
use forge_mesh::{Quality, TessError};
use forge_topo::{Body, EdgeId, FaceId};
use std::collections::HashMap;

/// Normals closer than this across a B-rep edge make it a tangent edge, drawn faint (3 degrees).
const TANGENT_COS: f64 = 0.99863;
/// Triangles closer than this across a mesh edge can't show a silhouette worth a line (0.1 degree).
const FLAT_COS: f64 = 0.9999985;
/// (chord mm, largest chord turn in degrees) of the tessellated levels. The coarse levels turn
/// at most 30 degrees: at 45 and 60 a small hole was an octagon or a hexagon, whose crisp edge
/// shows its corners at any size (research/ui-audit/edge-render); a large curve is held by its
/// chord, so it costs nothing there.
const CHORDS: [(f64, f64); 4] = [(0.01, 15.0), (0.05, 22.5), (0.25, 30.0), (1.0, 30.0)];
/// Each clustered level's chord is this many times the last, up to `CLUSTER_END` of the radius.
const CLUSTER_STEP: f32 = 3.0;
const CLUSTER_END: f32 = 0.5;
/// How far a vertex can move in a cluster, in cells (a cell's diagonal).
const CELL_REACH: f32 = 1.75;

/// The (chord mm, largest chord turn in degrees) of the tessellated levels, finest first.
pub fn chords() -> &'static [(f64, f64)] {
    &CHORDS
}

/// A level of one face made alone: its line segments as the whole part would draw them. Each
/// edge comes from one of its two faces only, the one whose name is lower, so it isn't drawn
/// twice whichever faces an edit re-meshes; an edge between faces meeting smoothly is faint.
pub fn keep_own_edges(body: &Body, f: FaceId, alone: &Body, lod: &Lod) -> Vec<u8> {
    let own = body.face(f).name;
    let mut out = Vec::with_capacity(lod.segments.len());
    for r in &lod.edges {
        let name = alone.edge(EdgeId(r.edge)).name;
        let (mut keep, mut tangent) = (true, false);
        if let Some(e) = body.edge_by_name(name) {
            let faces: Vec<FaceId> = body
                .edge(e)
                .coedges
                .iter()
                .map(|&c| body.coedge_face(c))
                .collect();
            if let [a, b] = faces[..] {
                let other = if a == f { b } else { a };
                keep = own.0 <= body.face(other).name.0;
                if keep {
                    let at = body
                        .edge(e)
                        .curve
                        .eval((body.edge(e).range.lo + body.edge(e).range.hi) * 0.5);
                    let up = Vec3::new(0.0, 0.0, 1.0);
                    let (x, y) = (exact_normal(body, a, at, up), exact_normal(body, b, at, up));
                    tangent = x.dot(y) > TANGENT_COS;
                }
            }
        }
        if keep {
            let (from, to) = (r.first as usize * SEGMENT, (r.first + r.count) as usize * SEGMENT);
            let at = out.len();
            out.extend_from_slice(&lod.segments[from..to]);
            for s in out[at..].as_chunks_mut::<SEGMENT>().0 {
                s[28..30].copy_from_slice(&(tangent as i16).to_le_bytes());
            }
        }
    }
    let fins = lod.fins as usize * SEGMENT;
    out.extend_from_slice(&lod.segments[fins..]);
    out
}

/// What a level's numbers depend on, for the build cache's key.
pub fn ladder_key() -> String {
    format!("{CHORDS:?}{CLUSTER_STEP}{CLUSTER_END}{CELL_REACH}{TANGENT_COS}{FLAT_COS}")
}

/// Unit normal to octahedral i16x2.
fn oct(n: Vec3) -> [i16; 2] {
    let s = n.x.abs() + n.y.abs() + n.z.abs();
    let (mut x, mut y) = (n.x / s, n.y / s);
    if n.z < 0.0 {
        (x, y) = ((1.0 - y.abs()) * x.signum(), (1.0 - x.abs()) * y.signum());
    }
    [(x * 32767.0).round() as i16, (y * 32767.0).round() as i16]
}

fn point(out: &mut Vec<u8>, p: Point3) {
    for v in [p.x, p.y, p.z] {
        out.extend_from_slice(&(v as f32).to_le_bytes());
    }
}

fn pair(out: &mut Vec<u8>, v: [i16; 2]) {
    out.extend_from_slice(&v[0].to_le_bytes());
    out.extend_from_slice(&v[1].to_le_bytes());
}

fn segment(out: &mut Vec<u8>, a: Point3, b: Point3, x: [i16; 2], y: [i16; 2]) {
    point(out, a);
    pair(out, x);
    point(out, b);
    pair(out, y);
}

/// The normal of the face's surface at a point on it; `near` is what its triangles say, used
/// where the surface has none (an apex) or projecting found another sheet.
fn exact_normal(body: &Body, f: FaceId, p: Point3, near: Vec3) -> Vec3 {
    let face = body.face(f);
    let near = near.normalize().map_or(Vec3::new(0.0, 0.0, 1.0), |u| u.get());
    match face.surface.normal(face.surface.project(p)) {
        Some(n) => {
            let n = if face.same_sense { n.get() } else { -n.get() };
            if n.dot(near) > 0.2 { n } else { near }
        }
        None => near,
    }
}

/// At most this many faces of a part are left out of its drawing (`build_lod_reporting`); past
/// that it is not drawn.
pub const MOST_LEFT_OUT: usize = 32;

/// A face a part's drawing left out: its id in the part, and why it could not be meshed.
#[derive(Clone, Debug, PartialEq)]
pub struct LeftOut {
    pub face: u32,
    pub why: String,
}

/// Meshes the body at this quality into one level of detail (`build_lod_reporting`, without
/// saying which faces were left out).
pub fn build_lod(body: &Body, q: &Quality) -> Result<Lod, TessError> {
    build_lod_reporting(body, q).map(|(l, _)| l)
}

/// Meshes the body at this quality into one level of detail, every face that can be meshed: one
/// that cannot (a file's face whose boundary crosses itself) is left out, and said, and the rest
/// meshed again, so one bad face does not blank the part. A body that meshes whole is drawn as it
/// always was. An error only where no face can be drawn, or more than `MOST_LEFT_OUT` cannot.
pub fn build_lod_reporting(body: &Body, q: &Quality) -> Result<(Lod, Vec<LeftOut>), TessError> {
    // ids index the body's arrays only once the dead are gone
    let compacted;
    let body = if body.dead > 0 {
        compacted = body.compact();
        &compacted
    } else {
        body
    };
    let mut err = match lod_whole(body, q) {
        Ok(l) => return Ok((l, Vec::new())),
        Err(e) => e,
    };
    let mut work = body.clone();
    let mut left = Vec::new();
    loop {
        let TessError::Face { face, error } = &err;
        // the failing face's index is in the live faces' order (what `compact` numbers)
        let live: Vec<FaceId> = work.face_ids().collect();
        let Some(&f) = live.get(face.index()) else {
            return Err(err);
        };
        if left.len() == MOST_LEFT_OUT || live.len() == 1 {
            return Err(err);
        }
        left.push(LeftOut {
            face: f.0,
            why: format!("{error:?}"),
        });
        work.kill_face(f);
        let (rest, ids) = compacted_with_ids(&work);
        match lod_whole(&rest, q) {
            Ok(mut l) => {
                for r in &mut l.faces {
                    r.face = ids.faces[r.face as usize];
                }
                for r in &mut l.edges {
                    r.edge = ids.edges[r.edge as usize];
                    r.start = ids.vertices[r.start as usize];
                    r.end = ids.vertices[r.end as usize];
                }
                return Ok((l, left));
            }
            Err(e) => err = e,
        }
    }
}

/// A body's live entities' ids in the body, by their ids in `body.compact()`.
struct Ids {
    faces: Vec<u32>,
    edges: Vec<u32>,
    vertices: Vec<u32>,
}

/// `body.compact()`, and its ids' in `body`: faces in order, edges and vertices in the order of
/// first use along the faces' loops, as `compact` makes them.
fn compacted_with_ids(body: &Body) -> (Body, Ids) {
    let rest = body.compact();
    let mut ids = Ids {
        faces: Vec::new(),
        edges: Vec::new(),
        vertices: Vec::new(),
    };
    let (mut edge_seen, mut vertex_seen) = (vec![false; body.edges.len()], vec![false; body.vertices.len()]);
    for f in body.face_ids() {
        ids.faces.push(f.0);
        for &l in &body.face(f).loops {
            for c in body.lp(l).coedges() {
                let e = body.coedge(c).edge;
                if std::mem::replace(&mut edge_seen[e.index()], true) {
                    continue;
                }
                for v in [body.edge(e).start, body.edge(e).end] {
                    if !std::mem::replace(&mut vertex_seen[v.index()], true) {
                        ids.vertices.push(v.0);
                    }
                }
                ids.edges.push(e.0);
            }
        }
    }
    debug_assert!(
        ids.faces.len() == rest.faces.len()
            && ids.edges.len() == rest.edges.len()
            && ids.vertices.len() == rest.vertices.len()
    );
    (rest, ids)
}

/// `build_lod` of a body with no dead entities, all its faces or none.
fn lod_whole(body: &Body, q: &Quality) -> Result<Lod, TessError> {
    let mut lod = Lod {
        chord: q.chord as f32,
        ..Lod::default()
    };
    let mut vertices = 0u32;
    let mut fins = Vec::new();
    let m = tessellate_tolerant(body, q)?;

    // triangles by face
    let nf = body.faces.len();
    let mut starts = vec![0u32; nf + 1];
    for &f in &m.face_of {
        starts[f as usize + 1] += 1;
    }
    for i in 0..nf {
        starts[i + 1] += starts[i];
    }
    let mut order = vec![0u32; m.triangles.len()];
    let mut fill = starts.clone();
    for (t, &f) in m.face_of.iter().enumerate() {
        order[fill[f as usize] as usize] = t as u32;
        fill[f as usize] += 1;
    }

    // each face's vertices its own, with its own normals
    let mut near = vec![Vec3::new(0.0, 0.0, 0.0); m.positions.len()];
    let mut normals: HashMap<(u32, u32), (u32, Vec3)> = HashMap::new();
    for f in 0..nf {
        let tris = &order[starts[f] as usize..starts[f + 1] as usize];
        if tris.is_empty() {
            continue;
        }
        for &t in tris {
            let tri = m.triangles[t as usize];
            let n = m.triangle_normal(tri);
            tri.iter().for_each(|&v| near[v as usize] += n);
        }
        let first_vertex = vertices;
        for &t in tris {
            for v in m.triangles[t as usize] {
                let (idx, _) = *normals.entry((f as u32, v)).or_insert_with(|| {
                    let p = m.positions[v as usize];
                    let n = exact_normal(body, FaceId(f as u32), p, near[v as usize]);
                    point(&mut lod.vertices, p);
                    pair(&mut lod.vertices, oct(n));
                    let i = vertices;
                    vertices += 1;
                    (i, n)
                });
                lod.indices.extend_from_slice(&idx.to_le_bytes());
            }
        }
        for &t in tris {
            for v in m.triangles[t as usize] {
                near[v as usize] = Vec3::new(0.0, 0.0, 0.0);
            }
        }
        lod.faces.push(FaceRange {
            face: f as u32,
            first_tri: starts[f],
            tris: tris.len() as u32,
            first_vertex,
            vertices: vertices - first_vertex,
        });
    }

    // the B-rep edges; a seam (one face on both sides) is no edge to see
    let mut sharp: Vec<(u32, u32)> = Vec::new();
    // longest first, so far-lines mode can draw just the start of the list
    let length = |chain: &[u32]| -> f64 {
        chain
            .windows(2)
            .map(|w| (m.positions[w[1] as usize] - m.positions[w[0] as usize]).length())
            .sum()
    };
    let mut order: Vec<usize> = (0..m.edges.len()).collect();
    order.sort_by(|&a, &b| length(&m.edges[b]).total_cmp(&length(&m.edges[a])));
    for e in order {
        let chain = &m.edges[e];
        let edge = body.edge(EdgeId(e as u32));
        let faces: Vec<u32> = edge.coedges.iter().map(|&c| body.coedge_face(c).0).collect();
        if let [a, b] = faces[..]
            && a == b
        {
            continue;
        }
        let tangent = match faces[..] {
            [a, b] => chain
                .iter()
                .all(|&v| match (normals.get(&(a, v)), normals.get(&(b, v))) {
                    (Some(x), Some(y)) => x.1.dot(y.1) > TANGENT_COS,
                    _ => false,
                }),
            _ => false,
        };
        let first = (lod.segments.len() / SEGMENT) as u32;
        for w in chain.windows(2) {
            let (a, b) = (m.positions[w[0] as usize], m.positions[w[1] as usize]);
            segment(&mut lod.segments, a, b, [ALWAYS, 0], [tangent as i16, 0]);
            if !tangent {
                sharp.push((w[0].min(w[1]), w[0].max(w[1])));
            }
        }
        let at = |v: forge_topo::VertexId| {
            let p = body.vertex(v).point;
            [p.x as f32, p.y as f32, p.z as f32]
        };
        lod.edges.push(EdgeRange {
            edge: e as u32,
            first,
            count: chain.len() as u32 - 1,
            start: edge.start.0,
            end: edge.end.0,
            start_at: at(edge.start),
            end_at: at(edge.end),
        });
    }
    sharp.sort_unstable();

    // mesh edges where the surface turns: a silhouette can run along these
    let mut sides: Vec<(u32, u32, u32)> = m
        .triangles
        .iter()
        .enumerate()
        .flat_map(|(t, &[a, b, c])| [(a, b), (b, c), (c, a)].map(|(x, y)| (x.min(y), x.max(y), t as u32)))
        .collect();
    sides.sort_unstable();
    for side in sides.chunk_by(|x, y| (x.0, x.1) == (y.0, y.1)) {
        let [p, q] = side else { continue };
        if sharp.binary_search(&(p.0, p.1)).is_ok() {
            continue;
        }
        let unit = |t: u32| m.triangle_normal(m.triangles[t as usize]).normalize();
        let (Some(a), Some(b)) = (unit(p.2), unit(q.2)) else {
            continue;
        };
        if a.get().dot(b.get()) > FLAT_COS {
            continue;
        }
        fins.push((
            m.positions[p.0 as usize],
            m.positions[p.1 as usize],
            oct(a.get()),
            oct(b.get()),
        ));
    }
    lod.fins = (lod.segments.len() / SEGMENT) as u32;
    for (a, b, x, y) in fins {
        segment(&mut lod.segments, a, b, x, y);
    }
    Ok(lod)
}

/// A mesh with no B-rep behind it (a model's fit): smooth within each of its patches (`face_of`),
/// the patches' borders drawn as edges, its faces numbered from `face` (none of them a body's).
/// Its lines are all past `fins`, so a pick never finds an edge of it.
pub fn lod_of_mesh(m: &forge_mesh::TriMesh, face: u32) -> Lod {
    let mut lod = Lod {
        chord: 0.05,
        ..Lod::default()
    };
    let patches = m.face_of.iter().copied().max().map_or(0, |x| x + 1);
    let mut vertices = 0u32;
    for patch in 0..patches {
        let tris: Vec<usize> = (0..m.triangles.len())
            .filter(|&t| m.face_of[t] == patch)
            .collect();
        if tris.is_empty() {
            continue;
        }
        let mut n: HashMap<u32, Vec3> = HashMap::new();
        for &t in &tris {
            let tri = m.triangles[t];
            let tn = m.triangle_normal(tri);
            for v in tri {
                *n.entry(v).or_insert(Vec3::new(0.0, 0.0, 0.0)) += tn;
            }
        }
        let first_vertex = vertices;
        let first_tri = (lod.indices.len() / 12) as u32;
        let mut own: HashMap<u32, u32> = HashMap::new();
        for &t in &tris {
            for v in m.triangles[t] {
                let i = *own.entry(v).or_insert_with(|| {
                    point(&mut lod.vertices, m.positions[v as usize]);
                    let u = n[&v].normalize().map_or(Vec3::new(0.0, 0.0, 1.0), |u| u.get());
                    pair(&mut lod.vertices, oct(u));
                    vertices += 1;
                    vertices - 1
                });
                lod.indices.extend_from_slice(&i.to_le_bytes());
            }
        }
        lod.faces.push(FaceRange {
            face: face + patch,
            first_tri,
            tris: tris.len() as u32,
            first_vertex,
            vertices: vertices - first_vertex,
        });
    }
    // the patches' borders always, and where the surface turns, for a silhouette
    let mut sides: Vec<(u32, u32, usize)> = m
        .triangles
        .iter()
        .enumerate()
        .flat_map(|(t, &[a, b, c])| [(a, b), (b, c), (c, a)].map(|(x, y)| (x.min(y), x.max(y), t)))
        .collect();
    sides.sort_unstable();
    for side in sides.chunk_by(|x, y| (x.0, x.1) == (y.0, y.1)) {
        let [p, q] = side else { continue };
        let (a, b) = (m.positions[p.0 as usize], m.positions[p.1 as usize]);
        if m.face_of[p.2] != m.face_of[q.2] {
            segment(&mut lod.segments, a, b, [ALWAYS, 0], [0, 0]);
            continue;
        }
        let unit = |t: usize| m.triangle_normal(m.triangles[t]).normalize();
        let (Some(x), Some(y)) = (unit(p.2), unit(q.2)) else {
            continue;
        };
        // a sliver turned over in a fit's mesh is a fold, no silhouette: no line on it
        let small = |t: usize| m.triangle_normal(m.triangles[t]).length() < 0.1;
        if x.get().dot(y.get()) > FLAT_COS || x.get().dot(y.get()) < 0.0 || small(p.2) || small(q.2) {
            continue;
        }
        segment(&mut lod.segments, a, b, oct(x.get()), oct(y.get()));
    }
    lod
}

fn vec3_at(b: &[u8], at: usize) -> [f32; 3] {
    [0, 4, 8].map(|k| f32::from_le_bytes(b[at + k..at + k + 4].try_into().expect("4 bytes")))
}

/// The vertices merged into one: their sums, and its index once it has one.
struct Cell {
    p: [f32; 3],
    n: [f32; 2],
    count: f32,
    id: u32,
}

/// `src` with vertices merged by grid cell (and which way they face, so a sharp corner stays
/// sharp): triangles that collapse go, the rest keep their face. No lines: a part this far away
/// is too small for them.
pub fn cluster(src: &Lod, center: [f32; 3], chord: f32) -> Lod {
    let cell = chord / CELL_REACH;
    let nv = src.vertices.len() / VERTEX;
    let mut sums: HashMap<(i32, i32, i32, u8), Cell> = HashMap::new();
    let mut key_of = Vec::with_capacity(nv);
    for v in 0..nv {
        let at = v * VERTEX;
        let p = vec3_at(&src.vertices, at);
        let nx = i16::from_le_bytes([src.vertices[at + 12], src.vertices[at + 13]]) as f32 / 32767.0;
        let ny = i16::from_le_bytes([src.vertices[at + 14], src.vertices[at + 15]]) as f32 / 32767.0;
        let c = |k: usize| ((p[k] - center[k]) / cell).floor() as i32;
        // the octahedral square in a 4x4 grid: about 8 facings
        let facing = (((nx + 1.0) * 1.999) as u8) * 4 + ((ny + 1.0) * 1.999) as u8;
        let key = (c(0), c(1), c(2), facing);
        let s = sums.entry(key).or_insert(Cell {
            p: [0.0; 3],
            n: [0.0; 2],
            count: 0.0,
            id: u32::MAX,
        });
        (0..3).for_each(|k| s.p[k] += p[k]);
        s.n[0] += nx;
        s.n[1] += ny;
        s.count += 1.0;
        key_of.push(key);
    }
    let mut out = Lod {
        chord,
        ..Lod::default()
    };
    let mut emitted = 0u32;
    let mut seen = std::collections::HashSet::new();
    for f in &src.faces {
        let first_tri = out.tris();
        for t in f.first_tri..f.first_tri + f.tris {
            let at = t as usize * 12;
            let v = [0, 4, 8]
                .map(|k| u32::from_le_bytes(src.indices[at + k..at + k + 4].try_into().expect("4 bytes")));
            let k = v.map(|i| key_of[i as usize]);
            if k[0] == k[1] || k[1] == k[2] || k[2] == k[0] {
                continue;
            }
            let ids = k.map(|key| {
                let s = sums.get_mut(&key).expect("every vertex has a cell");
                if s.id == u32::MAX {
                    s.id = emitted;
                    emitted += 1;
                    for a in s.p {
                        out.vertices.extend_from_slice(&(a / s.count).to_le_bytes());
                    }
                    let (x, y) = (s.n[0] / s.count, s.n[1] / s.count);
                    pair(&mut out.vertices, [(x * 32767.0) as i16, (y * 32767.0) as i16]);
                }
                s.id
            });
            // the same three corners from another face of the cell: once is enough
            let mut sorted = ids;
            let min = (0..3).min_by_key(|&i| ids[i]).expect("three");
            sorted.rotate_left(min);
            if !seen.insert(sorted) {
                continue;
            }
            ids.iter()
                .for_each(|i| out.indices.extend_from_slice(&i.to_le_bytes()));
        }
        if out.tris() > first_tri {
            out.faces
                .push(FaceRange::of(f.face, first_tri, out.tris() - first_tri));
        }
    }
    out
}

/// All of a part's levels: those the kernel can't mesh at that coarseness are left out.
pub fn build_part(body: &Body) -> Result<PartMesh, TessError> {
    build_part_from(body, 0).map(|(p, _)| p)
}

/// `build_part`, and the faces its finest level left out (`build_lod_reporting`): a part with
/// faces that cannot be meshed is drawn without them, and the view can say which and why.
pub fn build_part_reporting(body: &Body) -> Result<(PartMesh, Vec<LeftOut>), TessError> {
    build_part_from(body, 0)
}

/// A part among many (an assembly's): its finest level no finer than a 500th of its size, so a
/// big part with fine detail (threads, small holes) meshes in a moment and still looks whole at
/// any distance it's seen from with the rest.
pub fn build_part_coarse(body: &Body) -> Result<PartMesh, TessError> {
    let bb = body
        .face_ids()
        .fold(forge_math::Box3::EMPTY, |b, f| b.hull(&body.face_box(f)));
    let size = (bb.x.hi - bb.x.lo).max(bb.y.hi - bb.y.lo).max(bb.z.hi - bb.z.lo);
    let first = CHORDS
        .iter()
        .position(|c| c.0 >= size / 500.0)
        .unwrap_or(CHORDS.len() - 1);
    build_part_from(body, first).map(|(p, _)| p)
}

/// The levels from `CHORDS[first]` down, then clustered ones.
fn build_part_from(body: &Body, first: usize) -> Result<(PartMesh, Vec<LeftOut>), TessError> {
    let mut lods: Vec<Lod> = Vec::new();
    let mut left = Vec::new();
    for (i, &(chord, turn)) in CHORDS.iter().enumerate().skip(first) {
        let q = Quality {
            chord,
            max_angle: turn * core::f64::consts::PI / 180.0,
        };
        match build_lod_reporting(body, &q) {
            Ok((l, out)) => {
                if i == first {
                    left = out;
                }
                lods.push(l);
            }
            Err(e) if i == first => return Err(e),
            Err(_) => {}
        }
    }
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    let first = &lods[0];
    for at in (0..first.vertices.len()).step_by(VERTEX) {
        let p = vec3_at(&first.vertices, at);
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let center = [0, 1, 2].map(|k| (lo[k] + hi[k]) * 0.5);
    let mut radius = 0f32;
    for at in (0..first.vertices.len()).step_by(VERTEX) {
        let p = vec3_at(&first.vertices, at);
        radius = radius.max((0..3).map(|k| (p[k] - center[k]).ipow(2)).sum::<f32>());
    }
    let radius = radius.sqrt();
    loop {
        let last = lods.last().expect("the finest");
        let chord = last.chord * CLUSTER_STEP;
        if chord > radius * CLUSTER_END || lods.len() == crate::scene::LODS {
            break;
        }
        let l = cluster(last, center, chord);
        if l.tris() == 0 {
            break;
        }
        lods.push(l);
    }
    Ok((PartMesh { center, radius, lods }, left))
}

/// A wire's tube (forge-harness's mesh) as a part: one level, one face, no edges.
pub fn tube_part(m: &forge_harness::wires::TubeMesh) -> PartMesh {
    let mut lod = Lod {
        chord: 0.05,
        ..Lod::default()
    };
    for (p, n) in m.positions.iter().zip(&m.normals) {
        point(&mut lod.vertices, *p);
        pair(&mut lod.vertices, oct(*n));
    }
    for t in &m.triangles {
        for v in t {
            lod.indices.extend_from_slice(&v.to_le_bytes());
        }
    }
    lod.faces.push(FaceRange {
        face: 0,
        first_tri: 0,
        tris: m.triangles.len() as u32,
        first_vertex: 0,
        vertices: m.positions.len() as u32,
    });
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for p in &m.positions {
        for (k, v) in [p.x, p.y, p.z].into_iter().enumerate() {
            lo[k] = lo[k].min(v as f32);
            hi[k] = hi[k].max(v as f32);
        }
    }
    let center = [0, 1, 2].map(|k| (lo[k] + hi[k]) * 0.5);
    let radius = m
        .positions
        .iter()
        .map(|p| {
            [p.x, p.y, p.z]
                .iter()
                .enumerate()
                .map(|(k, v)| (*v as f32 - center[k]).ipow(2))
                .sum::<f32>()
        })
        .fold(0.0f32, f32::max)
        .sqrt();
    PartMesh {
        center,
        radius,
        lods: vec![lod],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crank() -> Body {
        crate::load::body("crank").unwrap()
    }

    #[test]
    fn every_triangle_keeps_its_face_and_every_edge_its_polyline() {
        let body = crank();
        let q = Quality::default();
        let m = forge_mesh::tessellate(&body, &q).unwrap();
        let l = build_lod(&body, &q).unwrap();
        assert_eq!(l.tris() as usize, m.triangles.len());
        let mut want = m.face_of.clone();
        want.sort_unstable();
        let mut got: Vec<u32> = (0..l.tris()).map(|t| l.face_of(t)).collect();
        got.sort_unstable();
        assert_eq!(got, want);
        // no seams on a B-rep edge list, each polyline follows on from itself
        for e in &l.edges {
            let at = |s: u32, off: usize| vec3_at(&l.segments, s as usize * SEGMENT + off);
            for s in e.first + 1..e.first + e.count {
                assert_eq!(at(s - 1, 16), at(s, 0));
            }
        }
        assert!(l.edges.len() <= body.edges.len() && !l.edges.is_empty());
        // in order along the list, and longest first
        let long = |e: &EdgeRange| {
            (e.first..e.first + e.count)
                .map(|k| {
                    let (a, b) = (
                        vec3_at(&l.segments, k as usize * SEGMENT),
                        vec3_at(&l.segments, k as usize * SEGMENT + 16),
                    );
                    ((a[0] - b[0]).ipow(2) + (a[1] - b[1]).ipow(2) + (a[2] - b[2]).ipow(2)).sqrt()
                })
                .sum::<f32>()
        };
        assert!(l.edges.windows(2).all(|w| w[0].first + w[0].count == w[1].first));
        assert!(l.edges.windows(2).all(|w| long(&w[0]) >= long(&w[1]) - 1e-3));
    }

    /// One face that cannot be meshed (an edge of its outline used the wrong way round): the part is drawn without it, every other face as before, and the
    /// left-out face named, with why.
    #[test]
    fn one_face_that_cannot_be_meshed_leaves_the_rest_drawn() {
        let body = crank();
        let q = Quality::default();
        let whole = build_lod(&body, &q).unwrap();
        // a body that meshes is drawn as it always was, nothing left out
        let (same, none) = build_lod_reporting(&body, &q).unwrap();
        assert!(none.is_empty() && same.vertices == whole.vertices && same.indices == whole.indices);
        let bad = body
            .face_ids()
            .find(|&f| matches!(body.face(f).surface, forge_geom::Surface::Plane(_)))
            .expect("a plane face");
        let mut broken = body.clone();
        // one use of an edge in the face's outline turned the wrong way: the outline is no loop
        let c = broken.lp(body.face(bad).loops[0]).coedges().next().unwrap();
        broken.coedges[c.index()].forward ^= true;
        assert!(
            forge_mesh::tessellate(&broken, &q).is_err(),
            "the broken face must not mesh"
        );
        let (l, left) = build_lod_reporting(&broken, &q).unwrap();
        assert_eq!(left.len(), 1, "{left:?}");
        assert_eq!(left[0].face, bad.0);
        assert!(!left[0].why.is_empty());
        // every other face drawn, under its own id; the bad one not
        let drawn: Vec<u32> = l.faces.iter().map(|r| r.face).collect();
        let want: Vec<u32> = body.face_ids().map(|f| f.0).filter(|&f| f != bad.0).collect();
        assert_eq!(drawn, want);
        // and its edges and vertices under their own ids too
        for e in &l.edges {
            let x = body.edge(EdgeId(e.edge));
            assert_eq!((x.start.0, x.end.0), (e.start, e.end));
        }
        let (part, left) = build_part_reporting(&broken).unwrap();
        assert_eq!(left.len(), 1);
        assert!(part.lods[0].tris() > 0);
    }

    #[test]
    fn normals_are_exact_and_face_outward() {
        let body = crank();
        let l = build_lod(&body, &Quality::default()).unwrap();
        // each vertex's normal against the triangles around it: exact normals sit within the
        // chord's turn of them, and on a curved face they differ from the facets' own
        let dec = |at: usize| {
            let (x, y) = (
                i16::from_le_bytes([l.vertices[at + 12], l.vertices[at + 13]]) as f64 / 32767.0,
                i16::from_le_bytes([l.vertices[at + 14], l.vertices[at + 15]]) as f64 / 32767.0,
            );
            let z = 1.0 - x.abs() - y.abs();
            let t = (-z).max(0.0);
            let n = Vec3::new(x - t * x.signum(), y - t * y.signum(), z);
            n.normalize().unwrap().get()
        };
        for t in 0..l.tris() as usize {
            let v = [0, 4, 8].map(|k| {
                u32::from_le_bytes(l.indices[t * 12 + k..t * 12 + k + 4].try_into().unwrap()) as usize
            });
            let p = v.map(|i| vec3_at(&l.vertices, i * VERTEX));
            let d = |a: [f32; 3], b: [f32; 3]| {
                Vec3::new((b[0] - a[0]) as f64, (b[1] - a[1]) as f64, (b[2] - a[2]) as f64)
            };
            let Some(face) = d(p[0], p[1]).cross(d(p[0], p[2])).normalize() else {
                continue;
            };
            for i in v {
                assert!(dec(i * VERTEX).dot(face.get()) > 0.5, "triangle {t}");
            }
        }
    }

    #[test]
    fn a_cylinders_normals_point_straight_out_of_its_axis() {
        let src = "sketch s(on: xy) {\n  c = circle((0, 0), 5)\n}\nrod = extrude(s, 10)\n";
        let (run, _) = forge_lang::run(src, forge_lang::Options::default(), Default::default());
        assert!(run.errors.is_empty(), "{:?}", run.errors);
        let l = build_lod(run.body.as_ref().unwrap(), &Quality::default()).unwrap();
        let mut side = 0;
        for at in (0..l.vertices.len()).step_by(VERTEX) {
            let p = vec3_at(&l.vertices, at);
            let n =
                |k: usize| i16::from_le_bytes([l.vertices[at + k], l.vertices[at + k + 1]]) as f32 / 32767.0;
            let (nx, ny) = (n(12), n(14));
            let rim = (p[0] * p[0] + p[1] * p[1]).sqrt();
            if (nx.abs() + ny.abs() - 1.0).abs() < 1e-3 && rim > 4.99 {
                // on the equator of the octahedral square, x : y is the normal's own
                let turned = (p[0] * ny - p[1] * nx).abs() / rim;
                assert!(turned < 2e-4, "{p:?} {nx} {ny}");
                side += 1;
            }
        }
        assert!(side > 20);
    }

    #[test]
    fn levels_get_coarser() {
        let m = build_part(&crank()).unwrap();
        assert!(m.lods.len() >= 4);
        for w in m.lods.windows(2) {
            assert!(w[0].chord < w[1].chord);
            assert!(w[0].tris() > w[1].tris());
        }
        assert!(m.radius > 1.0);
    }
}
