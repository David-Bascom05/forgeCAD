//! Persisted changes to interior diagonals of a planar shell. Node and element IDs stay fixed.
use crate::{Preview, fields, scalar, shell, string};
use forge_geom::Curve;
use forge_lang::syntax::{self, ExprKind, StmtKind, TokKind};
use forge_math::{
    Frame, Point2, Vec3,
    hash::{Hash128, hash128},
    predicates::orient2d,
};
use forge_mesh::Triangulation;
use forge_topo::{Body, FaceId};
use std::{collections::BTreeSet, sync::OnceLock};

#[derive(Debug)]
pub struct EdgeSwap {
    /// One-based solver element and node IDs.
    pub neighbor: usize,
    pub old_nodes: [u32; 2],
    pub new_nodes: [u32; 2],
}

#[derive(Debug)]
pub struct EdgeSwapState {
    seed: Hash128,
    revision: OnceLock<u128>,
    pub(crate) source: u128,
    /// Exact plane coordinates used by the mesher and acceptance tests.
    pub(crate) points: Vec<Point2>,
    minimum: f64,
    incidence: OnceLock<Incidence>,
}

pub(crate) struct Record {
    revision: u128,
    element: usize,
    edge: usize,
}

pub(crate) fn read(value: Option<&ExprKind>) -> Result<Vec<Record>, String> {
    let Some(value) = value else { return Ok(Vec::new()) };
    let ExprKind::List(entries) = value else {
        return Err("edge_swaps requires a list".into());
    };
    let index = |v: &ExprKind, max: u32| -> Result<usize, String> {
        let n = scalar(v)?;
        if n.fract() != 0. || n < 1. || n > f64::from(max) {
            return Err(format!("edge swap index must be an integer from 1 to {max}"));
        }
        Ok(n as usize)
    };
    entries
        .iter()
        .map(|item| {
            let ExprKind::Tuple(v) = &item.kind else {
                return Err("edge swap requires (revision, element, local_edge)".into());
            };
            let [guard, element, edge] = v.as_slice() else {
                return Err("edge swap requires (revision, element, local_edge)".into());
            };
            let s = string(&guard.kind)?;
            if s.len() != 32 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("edge swap revision must be 32 hexadecimal digits".into());
            }
            Ok(Record {
                revision: u128::from_str_radix(&s, 16).expect("validated hexadecimal"),
                element: index(&element.kind, u32::MAX)?,
                edge: index(&edge.kind, 3)?,
            })
        })
        .collect()
}

fn vector(h: &mut Hash128, v: Vec3) {
    h.f64(v.x);
    h.f64(v.y);
    h.f64(v.z);
}
fn frame_bits(h: &mut Hash128, frame: Frame) {
    vector(h, frame.origin.to_vec());
    for axis in [frame.x(), frame.y(), frame.z()] {
        vector(h, axis.get());
    }
}
fn nodes(h: &mut Hash128, ids: &[u32]) {
    h.word(ids.len() as u64);
    for &node in ids {
        h.word(u64::from(node));
    }
}

/// The CAD face trims, placed midsurface and ordered CDT, including every protected rim.
/// Material, analysis cases and acceptance limits do not identify a physical diagonal.
pub(crate) fn cad_seed(
    body: &Body,
    face: FaceId,
    frame: Frame,
    thickness: f64,
    identity: (&str, &str),
) -> Option<Hash128> {
    let mut h = Hash128::new();
    h.str("forgecad.shell.edge-swap/1");
    h.str(identity.0);
    h.str(identity.1);
    h.word(body.face(face).name.0);
    frame_bits(&mut h, frame);
    h.f64(thickness);
    for &lp in &body.face(face).loops {
        let chain = body.lp(lp).coedges();
        h.word(chain.count() as u64);
        for c in chain {
            let co = body.coedge(c);
            let edge = body.edge(co.edge);
            h.word(edge.name.0);
            h.word(u64::from(co.forward));
            for v in [edge.start, edge.end] {
                let v = body.vertex(v);
                h.word(v.name.0);
                vector(&mut h, v.point.to_vec());
            }
            h.f64(edge.range.lo);
            h.f64(edge.range.hi);
            match &edge.curve {
                Curve::Line(l) => {
                    h.word(0);
                    vector(&mut h, l.origin.to_vec());
                    vector(&mut h, l.dir.get());
                }
                Curve::Circle(c) => {
                    h.word(1);
                    frame_bits(&mut h, c.frame);
                    h.f64(c.radius);
                }
                _ => return None,
            }
        }
    }
    Some(h)
}

fn mesh_revision<'a>(
    mut h: Hash128,
    points: &[Point2],
    triangles: &[[u32; 3]],
    loops: impl ExactSizeIterator<Item = &'a [u32]>,
) -> u128 {
    h.word(points.len() as u64);
    for p in points {
        h.f64(p.x);
        h.f64(p.y);
    }
    h.word(triangles.len() as u64);
    for tri in triangles {
        for &id in tri {
            h.word(u64::from(id));
        }
    }
    h.word(loops.len() as u64);
    for lp in loops {
        nodes(&mut h, lp);
    }
    h.finish()
}

#[derive(Debug)]
struct Incidence {
    stars: Vec<Vec<usize>>,
    rims: BTreeSet<[u32; 2]>,
}

fn undirected(a: u32, b: u32) -> [u32; 2] {
    [a.min(b), a.max(b)]
}

impl Incidence {
    fn new<'a>(n: usize, tris: &[[u32; 3]], loops: impl Iterator<Item = &'a [u32]>) -> Self {
        let mut stars = vec![Vec::new(); n];
        for (i, t) in tris.iter().enumerate() {
            for &v in t {
                stars[v as usize].push(i);
            }
        }
        let mut rims = BTreeSet::new();
        for lp in loops {
            for (&a, &b) in lp.iter().zip(lp.iter().cycle().skip(1)) {
                rims.insert(undirected(a, b));
            }
        }
        Self { stars, rims }
    }
    fn replace(&mut self, tris: &mut [[u32; 3]], cell: usize, new: [u32; 3]) {
        for &v in &tris[cell] {
            self.stars[v as usize].retain(|&id| id != cell);
        }
        tris[cell] = new;
        for v in new {
            self.stars[v as usize].push(cell);
        }
    }
}

struct Candidate {
    info: EdgeSwap,
    cells: [[u32; 3]; 2],
}

fn candidate(
    points: &[Point2],
    tris: &[[u32; 3]],
    inc: &Incidence,
    size: f64,
    minimum: f64,
    element: usize,
    edge: usize,
) -> Result<Candidate, String> {
    let i = element
        .checked_sub(1)
        .and_then(|i| tris.get(i))
        .ok_or("edge swap element is outside the mesh")?;
    if !(1..=3).contains(&edge) {
        return Err("edge swap local edge must be 1, 2 or 3".into());
    }
    let (u, v, a) = (i[edge - 1], i[edge % 3], i[(edge + 1) % 3]);
    if inc.rims.contains(&undirected(u, v)) {
        return Err("edge swap refused on a protected CAD rim".into());
    }
    let mut neighbors = inc.stars[u as usize]
        .iter()
        .copied()
        .filter(|&c| c != element - 1 && tris[c].contains(&v));
    let j = neighbors.next().ok_or("edge swap needs two incident triangles")?;
    if neighbors.next().is_some() {
        return Err("edge swap needs exactly two incident triangles".into());
    }
    let other = tris[j];
    let k = (0..3)
        .find(|&k| other[k] == v && other[(k + 1) % 3] == u)
        .ok_or("edge swap neighbors have inconsistent orientation")?;
    let b = other[(k + 2) % 3];
    if a == b || inc.stars[a as usize].iter().any(|&cell| tris[cell].contains(&b)) {
        return Err("edge swap would duplicate an existing edge".into());
    }
    let cells = [[a, u, b], [a, b, v]];
    for tri in [*i, other, cells[0], cells[1]] {
        let [p, q, r] = tri.map(|n| points[n as usize]);
        let orientation = orient2d(p, q, r);
        if !orientation.is_finite() || orientation <= 0. {
            return Err("edge swap requires a strictly convex consistently oriented quadrilateral".into());
        }
    }
    if points[a as usize].distance(points[b as usize]) > size * (1. + 1e-10) {
        return Err("edge swap would exceed size_mm".into());
    }
    for cell in cells {
        let q = shell::quality(cell.map(|id| points[id as usize]));
        if !q.is_finite() || q <= 0. || q < minimum {
            return Err("edge swap would violate the minimum triangle quality".into());
        }
    }
    Ok(Candidate {
        info: EdgeSwap {
            neighbor: j + 1,
            old_nodes: [u + 1, v + 1],
            new_nodes: [a + 1, b + 1],
        },
        cells,
    })
}

pub(crate) fn replay(
    seed: Hash128,
    mesh: &mut Triangulation,
    loops: &[Vec<u32>],
    records: &[Record],
    size: f64,
    minimum: f64,
    preview: bool,
) -> Result<Option<EdgeSwapState>, String> {
    let mut revision = (!records.is_empty()).then(|| {
        mesh_revision(
            seed,
            &mesh.points,
            &mesh.triangles,
            loops.iter().map(Vec::as_slice),
        )
    });
    let mut incidence = None;
    for (index, record) in records.iter().enumerate() {
        if Some(record.revision) != revision {
            return Err(format!(
                "stale edge swap {}: the CAD or preceding mesh topology changed",
                index + 1
            ));
        }
        let inc = incidence.get_or_insert_with(|| {
            Incidence::new(
                mesh.points.len(),
                &mesh.triangles,
                loops.iter().map(Vec::as_slice),
            )
        });
        let op = candidate(
            &mesh.points,
            &mesh.triangles,
            inc,
            size,
            minimum,
            record.element,
            record.edge,
        )?;
        inc.replace(&mut mesh.triangles, record.element - 1, op.cells[0]);
        inc.replace(&mut mesh.triangles, op.info.neighbor - 1, op.cells[1]);
        let mut h = Hash128::new();
        h.u128(record.revision);
        h.word(record.element as u64);
        h.word(record.edge as u64);
        revision = Some(h.finish());
    }
    Ok(preview.then(|| EdgeSwapState {
        seed,
        revision: revision.map(OnceLock::from).unwrap_or_default(),
        source: 0,
        points: Vec::new(),
        minimum,
        incidence: incidence.map(OnceLock::from).unwrap_or_default(),
    }))
}

impl Preview {
    /// Inspect an edge of a planar S3 by one-based solver indices; edges follow the cell winding.
    pub fn edge_swap(&self, element_id: usize, edge: usize) -> Result<EdgeSwap, String> {
        let state = self
            .edge_swap_state
            .as_ref()
            .ok_or("edge swaps require a planar shell; folded and curved patches are unsupported")?;
        let inc = state.incidence.get_or_init(|| {
            Incidence::new(
                state.points.len(),
                &self.mesh.triangles,
                self.mesh
                    .sets
                    .iter()
                    .take(self.mesh.loops)
                    .map(|(_, lp)| lp.as_slice()),
            )
        });
        candidate(
            &state.points,
            &self.mesh.triangles,
            inc,
            self.size_mm,
            state.minimum,
            element_id,
            edge,
        )
        .map(|c| c.info)
    }
}

/// Author a guarded edit against this exact displayed source. Undo restores the previous source.
pub fn append_edge_swap(
    source: &str,
    preview: &Preview,
    element_id: usize,
    edge: usize,
) -> Result<String, String> {
    preview.edge_swap(element_id, edge)?;
    let state = preview.edge_swap_state.as_ref().expect("accepted planar edit");
    if state.source != hash128(source.as_bytes()) {
        return Err("edge swap preview is stale for this study source".into());
    }
    let prog = syntax::parse(source).map_err(|e| format!("study syntax: {e:?}"))?;
    fields(&prog)?;
    let revision = state.revision.get_or_init(|| {
        mesh_revision(
            state.seed,
            &state.points,
            &preview.mesh.triangles,
            preview
                .mesh
                .sets
                .iter()
                .take(preview.mesh.loops)
                .map(|(_, lp)| lp.as_slice()),
        )
    });
    let item = format!("(\"{revision:032x}\", {element_id}, {edge})");
    let mut out = source.to_owned();
    if let Some(value) = prog.iter().find_map(|st| match &st.kind {
        StmtKind::Assign { name, value } if name == "edge_swaps" => Some(value),
        _ => None,
    }) {
        let ExprKind::List(items) = &value.kind else {
            return Err("edge_swaps requires a list".into());
        };
        if let Some(last) = items.last() {
            out.insert_str(last.span.hi as usize, &format!(", {item}"));
        } else {
            let start = value.span.lo as usize;
            let tokens = syntax::lex(&source[start..value.span.hi as usize])
                .map_err(|e| format!("edge_swaps syntax: {e:?}"))?;
            let end = tokens
                .iter()
                .find(|t| matches!(t.kind, TokKind::Op("]")))
                .ok_or("missing edge_swaps list terminator")?;
            out.insert_str(start + end.span.lo as usize, &item);
        }
    } else {
        let nl = if source
            .split_once('\n')
            .is_some_and(|(line, _)| line.ends_with('\r'))
        {
            "\r\n"
        } else {
            "\n"
        };
        if !source.ends_with('\n') {
            out.push_str(nl);
        }
        out.push_str(&format!("edge_swaps = [{item}]"));
        if source.ends_with('\n') {
            out.push_str(nl);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square() -> [Point2; 4] {
        [
            Point2::new(0., 0.),
            Point2::new(1., 1.),
            Point2::new(0., 1.),
            Point2::new(1., 0.),
        ]
    }
    const CELLS: [[u32; 3]; 2] = [[0, 1, 2], [1, 0, 3]];

    fn inspect(
        points: &[Point2],
        tris: &[[u32; 3]],
        rims: &[Vec<u32>],
        size: f64,
        quality: f64,
    ) -> Result<EdgeSwap, String> {
        let inc = Incidence::new(points.len(), tris, rims.iter().map(Vec::as_slice));
        candidate(points, tris, &inc, size, quality, 1, 1).map(|op| op.info)
    }

    #[test]
    fn recognizes_exactly_one_opposite_neighbor_and_preserves_ccw() {
        let op = inspect(&square(), &CELLS, &[], 2., 0.8).unwrap();
        assert_eq!((op.neighbor, op.old_nodes, op.new_nodes), (2, [1, 2], [3, 4]));
        for (cells, reason) in [
            (vec![CELLS[0]], "two incident"),
            (vec![CELLS[0], [0, 1, 3]], "orientation"),
            (vec![CELLS[0], CELLS[1], CELLS[1]], "exactly two"),
            (vec![CELLS[0], CELLS[1], [2, 3, 0]], "duplicate"),
        ] {
            assert!(
                inspect(&square(), &cells, &[], 2., 0.)
                    .unwrap_err()
                    .contains(reason)
            );
        }
        assert!(
            inspect(&square(), &CELLS, &[vec![0, 1, 3]], 2., 0.)
                .unwrap_err()
                .contains("protected")
        );
        for b in [Point2::new(-2., -3.), Point2::new(0., -1.)] {
            let mut p = square();
            p[3] = b;
            assert!(inspect(&p, &CELLS, &[], 10., 0.).unwrap_err().contains("convex"));
        }
        assert!(
            inspect(&square(), &CELLS, &[], 1., 0.)
                .unwrap_err()
                .contains("size_mm")
        );
        assert!(
            inspect(&square(), &CELLS, &[], 2., 0.99)
                .unwrap_err()
                .contains("quality")
        );
    }

    #[test]
    fn invalid_guard_and_indices_are_rejected_at_decode() {
        for rhs in [
            "0",
            "[(1, 2)]",
            "[(\"abc\", 1, 2)]",
            "[(\"00000000000000000000000000000000\", 0, 1)]",
            "[(\"00000000000000000000000000000000\", 1, 4)]",
            "[(\"00000000000000000000000000000000\", 1.5, 1)]",
        ] {
            let prog = syntax::parse(&format!("structural\nedge_swaps = {rhs}")).unwrap();
            assert!(
                read(fields(&prog).unwrap().get("edge_swaps").copied()).is_err(),
                "{rhs}"
            );
        }
    }

    #[test]
    fn long_ordered_history_reuses_one_incidence_and_refuses_missing_predecessor() {
        let mut mesh = Triangulation {
            points: square().into(),
            triangles: CELLS.into(),
        };
        let seed = Hash128::new();
        let mut revision = mesh_revision(seed, &mesh.points, &mesh.triangles, std::iter::empty());
        let mut records = Vec::new();
        // The new diagonal appears at local edge 3 in cell 1 after either direction of flip.
        for i in 0..5000 {
            let edge = if i == 0 { 1 } else { 3 };
            records.push(Record {
                revision,
                element: 1,
                edge,
            });
            let mut h = Hash128::new();
            h.u128(revision);
            h.word(1);
            h.word(edge as u64);
            revision = h.finish();
        }
        let initial = mesh.clone();
        replay(seed, &mut mesh, &[], &records, 2., 0., false).unwrap();
        let normalize = |tris: &[[u32; 3]]| {
            let mut t: Vec<_> = tris
                .iter()
                .map(|cell| {
                    let mut v = *cell;
                    v.sort();
                    v
                })
                .collect();
            t.sort();
            t
        };
        assert_eq!(normalize(&mesh.triangles), normalize(&initial.triangles));
        assert!(
            replay(seed, &mut mesh, &[], &records[1..], 2., 0., false)
                .unwrap_err()
                .contains("stale edge swap 1")
        );
    }
}
