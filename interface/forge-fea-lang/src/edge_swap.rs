//! Revision-pinned swaps and conforming bisections of planar shell interior edges.
use crate::{Preview, scalar, shell, string};
use forge_geom::Curve;
use forge_lang::syntax::ExprKind;
use forge_math::{
    Frame, Point2, Point3, Vec3,
    hash::{Hash128, hash128},
    predicates::orient2d,
};
use forge_mesh::Triangulation;
use forge_topo::{Body, FaceId};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

#[derive(Debug)]
pub struct EdgeSwap {
    /// One-based solver element and node IDs.
    pub neighbor: usize,
    pub old_nodes: [u32; 2],
    pub new_nodes: [u32; 2],
}

#[derive(Debug)]
pub struct EdgeSplit {
    /// One-based solver element and node IDs.
    pub neighbor: usize,
    pub old_nodes: [u32; 2],
    pub new_node: u32,
    pub world_midpoint: Point3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellEdgeEdit {
    Swap,
    Split,
}

impl ShellEdgeEdit {
    pub fn name(self) -> &'static str {
        match self {
            Self::Swap => "swap",
            Self::Split => "split",
        }
    }
}

#[derive(Debug)]
pub struct EdgeSwapState {
    pub(crate) reference: Option<shell::FlatReference>,
    pub(crate) source: u128,
    /// Exact plane coordinates used by the mesher and acceptance tests.
    pub(crate) points: Vec<Point2>,
    geometry: EditGeometry,
    incidence: OnceLock<Incidence>,
}

pub(crate) struct Record {
    operation: ShellEdgeEdit,
    revision: u128,
    element: usize,
    edge: usize,
}

pub(crate) fn read(value: Option<&ExprKind>, mixed: bool) -> Result<Vec<Record>, String> {
    let Some(value) = value else { return Ok(Vec::new()) };
    let ExprKind::List(entries) = value else {
        return Err("edge edit history requires a list".into());
    };
    let expected = if mixed {
        "edge_edits entries require (operation, revision, element, local_edge)"
    } else {
        "edge_swaps entries require (revision, element, local_edge)"
    };
    let index = |v: &ExprKind, max: u32| -> Result<usize, String> {
        let n = scalar(v)?;
        if n.fract() != 0. || n < 1. || n > f64::from(max) {
            return Err(format!("edge edit index must be an integer from 1 to {max}"));
        }
        Ok(n as usize)
    };
    entries
        .iter()
        .map(|item| {
            let ExprKind::Tuple(v) = &item.kind else {
                return Err(expected.into());
            };
            let (operation, fields) = if mixed {
                let Some((kind, tail)) = v.split_first() else {
                    return Err("expected edge edit operation".into());
                };
                let op = match string(&kind.kind)?.as_str() {
                    "swap" => ShellEdgeEdit::Swap,
                    "split" => ShellEdgeEdit::Split,
                    _ => return Err("expected edge edit operation swap or split".into()),
                };
                (op, tail)
            } else {
                (ShellEdgeEdit::Swap, v.as_slice())
            };
            let [guard, element, edge] = fields else {
                return Err(expected.into());
            };
            let s = string(&guard.kind)?;
            if s.len() != 32 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("edge edit revision must be 32 hexadecimal digits".into());
            }
            Ok(Record {
                operation,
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

#[derive(Clone, Copy, Debug)]
pub(crate) struct EditGeometry {
    pub frame: Frame,
    pub depth: f64,
    pub size: f64,
    pub minimum: f64,
}

impl EditGeometry {
    fn world(self, p: Point2) -> Point3 {
        self.frame.point_to_world(Point3::new(p.x, p.y, self.depth))
    }
}

fn point_key(p: Point3) -> [u64; 3] {
    [p.x, p.y, p.z].map(|v| if v == 0. { 0 } else { v.to_bits() })
}

#[derive(Debug)]
struct Incidence {
    // The base mesh is packed. Only vertices touched by a saved edit need mutable lists.
    offsets: Vec<usize>,
    cells: Vec<usize>,
    changed: BTreeMap<u32, Vec<usize>>,
    rims: BTreeSet<[u32; 2]>,
    world_nodes: OnceLock<BTreeSet<[u64; 3]>>,
}

fn undirected(a: u32, b: u32) -> [u32; 2] {
    [a.min(b), a.max(b)]
}

impl Incidence {
    fn new<'a>(n: usize, tris: &[[u32; 3]], loops: impl Iterator<Item = &'a [u32]>) -> Self {
        let mut offsets = vec![0; n + 1];
        for tri in tris {
            for &vertex in tri {
                offsets[vertex as usize] += 1;
            }
        }
        // Start at each list's exclusive end. Filling backwards leaves its start
        // in offsets and preserves the incident cells' original order.
        let mut total = 0;
        for end in &mut offsets {
            total += *end;
            *end = total;
        }
        let mut cells = vec![0; total];
        for (cell, tri) in tris.iter().enumerate().rev() {
            for &vertex in tri {
                let end = &mut offsets[vertex as usize];
                *end -= 1;
                cells[*end] = cell;
            }
        }
        let mut rims = BTreeSet::new();
        for lp in loops {
            for (&a, &b) in lp.iter().zip(lp.iter().cycle().skip(1)) {
                rims.insert(undirected(a, b));
            }
        }
        Self {
            offsets,
            cells,
            changed: BTreeMap::new(),
            rims,
            world_nodes: OnceLock::new(),
        }
    }
    fn base_star<'a>(offsets: &[usize], cells: &'a [usize], vertex: u32) -> &'a [usize] {
        let i = vertex as usize;
        match offsets.get(i..).and_then(|s| s.get(..2)) {
            Some(range) => &cells[range[0]..range[1]],
            // A midpoint appended by a previous edit has no incident cells in the base.
            None => &[],
        }
    }

    fn star(&self, vertex: u32) -> &[usize] {
        self.changed.get(&vertex).map_or_else(
            || Self::base_star(&self.offsets, &self.cells, vertex),
            Vec::as_slice,
        )
    }

    fn star_mut(&mut self, vertex: u32) -> &mut Vec<usize> {
        self.changed
            .entry(vertex)
            .or_insert_with(|| Self::base_star(&self.offsets, &self.cells, vertex).to_vec())
    }

    fn replace(&mut self, tris: &mut [[u32; 3]], cell: usize, new: [u32; 3]) {
        for &v in &tris[cell] {
            self.star_mut(v).retain(|&id| id != cell);
        }
        tris[cell] = new;
        for v in new {
            self.star_mut(v).push(cell);
        }
    }
}

struct Candidate {
    info: EdgeSwap,
    cells: [[u32; 3]; 2],
}

fn incident(
    tris: &[[u32; 3]],
    inc: &Incidence,
    element: usize,
    edge: usize,
) -> Result<(usize, [u32; 4]), String> {
    let i = element
        .checked_sub(1)
        .and_then(|i| tris.get(i))
        .ok_or("edge edit element is outside the mesh")?;
    if !(1..=3).contains(&edge) {
        return Err("edge edit local edge must be 1, 2 or 3".into());
    }
    let (u, v, a) = (i[edge - 1], i[edge % 3], i[(edge + 1) % 3]);
    if inc.rims.contains(&undirected(u, v)) {
        return Err("edge edit refused on a protected CAD rim".into());
    }
    let mut neighbors = inc
        .star(u)
        .iter()
        .copied()
        .filter(|&c| c != element - 1 && tris[c].contains(&v));
    let j = neighbors.next().ok_or("edge edit needs two incident triangles")?;
    if neighbors.next().is_some() {
        return Err("edge edit needs exactly two incident triangles".into());
    }
    let other = tris[j];
    let k = (0..3)
        .find(|&k| other[k] == v && other[(k + 1) % 3] == u)
        .ok_or("edge edit neighbors have inconsistent orientation")?;
    let b = other[(k + 2) % 3];
    Ok((j, [u, v, a, b]))
}

struct Bisection {
    info: EdgeSplit,
    midpoint: Point2,
    cells: [[u32; 3]; 4],
}

fn check_placed_bisection(
    [u, v, a, b, m]: [Point3; 5],
    geometry: EditGeometry,
    space: &str,
) -> Result<(), String> {
    // Compare endpoint-relative differences: another absolute rounded midpoint
    // could hide a half-ULP displacement at a large translation.
    let chord = v - u;
    let residual = ((m - u) - chord * 0.5).length();
    if !residual.is_finite() || residual > 1e-10 * chord.length() {
        return Err(format!(
            "edge split midpoint cannot be represented on the original {space}-space edge"
        ));
    }
    let normal = geometry.frame.z().get();
    for [x, y, z] in [[u, v, a], [v, u, b]] {
        let area = (y - x).cross(z - x).dot(normal);
        if !area.is_finite() || area <= 0. {
            return Err(format!(
                "edge split has a degenerate parent in {space} coordinates"
            ));
        }
    }
    let limit = geometry.size * (1. + 1e-10);
    for [x, y, z] in [[u, m, a], [v, m, b], [m, v, a], [m, u, b]] {
        let lengths = [(y - x).length_sq(), (z - y).length_sq(), (x - z).length_sq()];
        if lengths.iter().any(|&d| !d.is_finite() || d > limit * limit) {
            return Err(format!("edge split would exceed size_mm in {space} coordinates"));
        }
        let area = (y - x).cross(z - x).dot(normal);
        let q = 2. * 3_f64.sqrt() * area / lengths.iter().sum::<f64>();
        if !q.is_finite() || q <= 0. || q < geometry.minimum {
            return Err(format!(
                "edge split would invert or violate the minimum quality in {space} coordinates"
            ));
        }
    }
    Ok(())
}

fn bisection(
    points: &[Point2],
    tris: &[[u32; 3]],
    inc: &Incidence,
    geometry: EditGeometry,
    element: usize,
    edge: usize,
) -> Result<Bisection, String> {
    let (j, [u, v, a, b]) = incident(tris, inc, element, edge)?;
    let mid = u32::try_from(points.len())
        .ok()
        .filter(|&n| n < u32::MAX)
        .ok_or("edge split exceeds node ID range")?;
    if tris.len() > u32::MAX as usize - 2 {
        return Err("edge split exceeds element ID range".into());
    }
    let left = points[u as usize];
    let right = points[v as usize];
    let midpoint = Point2::new(left.x.midpoint(right.x), left.y.midpoint(right.y));
    let world_midpoint = geometry.world(midpoint);
    let key = point_key(world_midpoint);
    let known = inc
        .world_nodes
        .get_or_init(|| points.iter().map(|&p| point_key(geometry.world(p))).collect());
    if known.contains(&key) {
        return Err("edge split midpoint coincides with an existing world-space node".into());
    }
    let world = [left, right, points[a as usize], points[b as usize], midpoint].map(|p| geometry.world(p));
    check_placed_bisection(world, geometry, "world")?;
    let mut solver = world;
    let mut scratch = String::with_capacity(32);
    for p in &mut solver {
        *p = crate::ccx::solver_point(&mut scratch, *p)?;
    }
    if world != solver {
        check_placed_bisection(solver, geometry, "solver")?;
    }
    let cells = [[u, mid, a], [v, mid, b], [mid, v, a], [mid, u, b]];
    for tri in cells {
        let p = tri.map(|n| if n == mid { midpoint } else { points[n as usize] });
        let sign = orient2d(p[0], p[1], p[2]);
        if !sign.is_finite() || sign <= 0. {
            return Err("edge split would collapse or invert a child triangle".into());
        }
        for k in 0..3 {
            if p[k].distance(p[(k + 1) % 3]) > geometry.size * (1. + 1e-10) {
                return Err("edge split would exceed size_mm".into());
            }
        }
        let q = shell::quality(p);
        if !q.is_finite() || q <= 0. || q < geometry.minimum {
            return Err("edge split would violate the minimum triangle quality".into());
        }
    }
    Ok(Bisection {
        info: EdgeSplit {
            neighbor: j + 1,
            old_nodes: [u + 1, v + 1],
            new_node: mid + 1,
            world_midpoint,
        },
        midpoint,
        cells,
    })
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
    let (j, [u, v, a, b]) = incident(tris, inc, element, edge)?;
    let i = &tris[element - 1];
    let other = tris[j];
    if a == b || inc.star(a).iter().any(|&cell| tris[cell].contains(&b)) {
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

impl Record {
    fn next_revision(&self) -> u128 {
        let mut h = Hash128::new();
        if self.operation == ShellEdgeEdit::Split {
            h.str("split");
        }
        h.u128(self.revision);
        h.word(self.element as u64);
        h.word(self.edge as u64);
        h.finish()
    }
}

struct PreparedPatch {
    neighbor: usize,
    replacements: [[u32; 3]; 2],
    split: Option<(Point2, Point3, [[u32; 3]; 2])>,
}

impl PreparedPatch {
    fn new(
        operation: ShellEdgeEdit,
        points: &[Point2],
        tris: &[[u32; 3]],
        inc: &Incidence,
        geometry: EditGeometry,
        element: usize,
        edge: usize,
    ) -> Result<Self, String> {
        match operation {
            ShellEdgeEdit::Swap => {
                let op = candidate(points, tris, inc, geometry.size, geometry.minimum, element, edge)?;
                Ok(Self {
                    neighbor: op.info.neighbor - 1,
                    replacements: op.cells,
                    split: None,
                })
            }
            ShellEdgeEdit::Split => {
                let op = bisection(points, tris, inc, geometry, element, edge)?;
                let [a, b, c, d] = op.cells;
                Ok(Self {
                    neighbor: op.info.neighbor - 1,
                    replacements: [a, b],
                    split: Some((op.midpoint, op.info.world_midpoint, [c, d])),
                })
            }
        }
    }

    /// What the edit did, in the words a mesh control's status uses (one-based node ids).
    fn detail(&self, operation: ShellEdgeEdit, tri: [u32; 3], points: usize) -> String {
        let element_edge = |tri: [u32; 3]| {
            let [a, b] = self.replacements;
            let shared: Vec<u32> = a.iter().copied().filter(|n| b.contains(n)).collect();
            (tri, shared)
        };
        match operation {
            ShellEdgeEdit::Swap => {
                let (tri, shared) = element_edge(tri);
                let old: Vec<u32> = tri.iter().copied().filter(|n| !shared.contains(n)).collect();
                match (shared.as_slice(), old.as_slice()) {
                    ([x, y], [_]) => format!("diagonal swapped to {}–{}", x + 1, y + 1),
                    _ => "diagonal swapped".into(),
                }
            }
            ShellEdgeEdit::Split => format!("split at new node {}", points + 1),
        }
    }

    fn commit(&self, cell: usize, points: &mut Vec<Point2>, tris: &mut Vec<[u32; 3]>, inc: &mut Incidence) {
        inc.replace(tris, cell, self.replacements[0]);
        inc.replace(tris, self.neighbor, self.replacements[1]);
        if let Some((mid, world, extra)) = self.split {
            if let Some(known) = inc.world_nodes.get_mut() {
                known.insert(point_key(world));
            }
            points.push(mid);
            for tri in extra {
                for v in tri {
                    inc.star_mut(v).push(tris.len());
                }
                tris.push(tri);
            }
        }
    }
}

impl EdgeSwapState {
    /// Mesh controls changed the mesh after the revision-pinned history: rebuild incidence from
    /// the mesh as it now is.
    pub(crate) fn invalidate(&mut self) {
        self.incidence = OnceLock::new();
    }
}

pub(crate) fn replay(
    seed: Hash128,
    mesh: &mut Triangulation,
    loops: &[Vec<u32>],
    records: &[Record],
    geometry: EditGeometry,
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
                "stale edge {} {}: the CAD or preceding mesh topology changed",
                record.operation.name(),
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
        let patch = PreparedPatch::new(
            record.operation,
            &mesh.points,
            &mesh.triangles,
            inc,
            geometry,
            record.element,
            record.edge,
        )?;
        patch.commit(record.element - 1, &mut mesh.points, &mut mesh.triangles, inc);
        revision = Some(record.next_revision());
    }
    Ok(preview.then(|| EdgeSwapState {
        reference: None,
        source: 0,
        points: Vec::new(),
        geometry,
        incidence: incidence.map(OnceLock::from).unwrap_or_default(),
    }))
}

/// Apply one swap or split at a mesh control's edge (triangle `element`, local edge 1-3), with the
/// same checks as an edit made in the editor. Says which nodes it joined or added.
pub(crate) fn apply_once(
    mesh: &mut Triangulation,
    loops: &[Vec<u32>],
    geometry: EditGeometry,
    operation: ShellEdgeEdit,
    element: usize,
    edge: usize,
) -> Result<String, String> {
    let mut inc = Incidence::new(
        mesh.points.len(),
        &mesh.triangles,
        loops.iter().map(Vec::as_slice),
    );
    let patch = PreparedPatch::new(
        operation,
        &mesh.points,
        &mesh.triangles,
        &inc,
        geometry,
        element,
        edge,
    )?;
    let detail = patch.detail(operation, mesh.triangles[element - 1], mesh.points.len());
    patch.commit(element - 1, &mut mesh.points, &mut mesh.triangles, &mut inc);
    Ok(detail)
}

/// The lowest-numbered triangle holding the edge of `element`'s local `edge`, and that edge's
/// local number in it: an edge is acted on from there however it was picked, so an edit made
/// in the editor and the same edit replayed from text give the same numbering.
pub(crate) fn canonical(
    tris: &[[u32; 3]],
    element: usize,
    edge: usize,
) -> Result<(usize, usize), &'static str> {
    let tri = element
        .checked_sub(1)
        .and_then(|i| tris.get(i))
        .ok_or("edge edit element is outside the mesh")?;
    if !(1..=3).contains(&edge) {
        return Err("edge edit local edge must be 1, 2 or 3");
    }
    let (u, v) = (tri[edge - 1], tri[edge % 3]);
    tris.iter()
        .enumerate()
        .find_map(|(c, t)| {
            (1..=3)
                .find(|&e| {
                    let (a, b) = (t[e - 1], t[e % 3]);
                    (a, b) == (u, v) || (a, b) == (v, u)
                })
                .map(|e| (c + 1, e))
        })
        .ok_or("edge edit element is outside the mesh")
}

impl Preview {
    fn edit_state(&self) -> Result<(&EdgeSwapState, &Incidence), String> {
        let state = self
            .edge_swap_state
            .as_ref()
            .ok_or("edge edits require a planar shell; folded and curved patches are unsupported")?;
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
        Ok((state, inc))
    }

    /// Bisect both incident triangles at the edge midpoint, with one shared new node.
    pub fn edge_split(&self, element_id: usize, edge: usize) -> Result<EdgeSplit, String> {
        let (state, inc) = self.edit_state()?;
        bisection(
            &state.points,
            &self.mesh.triangles,
            inc,
            state.geometry,
            element_id,
            edge,
        )
        .map(|op| op.info)
    }

    /// Whether a collapse control at this edge's midpoint would apply, replayed exactly as the
    /// study will replay it (after the study's locks) on a copy of this mesh: the control to
    /// write and what it would do, or why it would not attach.
    pub fn edge_collapse(
        &self,
        element_id: usize,
        edge: usize,
    ) -> Result<(crate::mesh_control::Control, String), String> {
        use crate::mesh_control::{Control, Kind, Outcome};
        let (state, _) = self.edit_state()?;
        let tri = self
            .mesh
            .triangles
            .get(element_id.wrapping_sub(1))
            .ok_or_else(|| format!("element {element_id} is not in the mesh"))?;
        if !(1..=3).contains(&edge) {
            return Err(format!("edge {edge} is not 1, 2 or 3"));
        }
        let (a, b) = (
            self.mesh.points[tri[edge - 1] as usize],
            self.mesh.points[tri[edge % 3] as usize],
        );
        let control = Control {
            kind: Kind::Collapse,
            at: Point3::new((a.x + b.x) / 2., (a.y + b.y) / 2., (a.z + b.z) / 2.),
        };
        let mut controls: Vec<Control> = self
            .controls
            .iter()
            .map(|s| s.control)
            .filter(|c| matches!(c.kind, Kind::Lock { .. }))
            .collect();
        controls.push(control);
        let mut mesh = Triangulation {
            points: state.points.clone(),
            triangles: self.mesh.triangles.clone(),
        };
        let loops: Vec<Vec<u32>> = self
            .mesh
            .sets
            .iter()
            .take(self.mesh.loops)
            .map(|(_, l)| l.clone())
            .collect();
        let mut planar = crate::mesh_control::Planar {
            mesh: &mut mesh,
            loops: &loops,
            geometry: state.geometry,
        };
        match crate::mesh_control::replay_planar(&mut planar, &controls, &Default::default())
            .pop()
            .map(|s| s.outcome)
        {
            Some(Outcome::Applied(detail)) => Ok((control, detail)),
            Some(Outcome::NotAttached(why)) => Err(why),
            None => Err("nothing replayed".into()),
        }
    }

    /// Inspect an edge by one-based solver indices; edges follow the cell winding.
    pub fn edge_swap(&self, element_id: usize, edge: usize) -> Result<EdgeSwap, String> {
        let (state, inc) = self.edit_state()?;
        candidate(
            &state.points,
            &self.mesh.triangles,
            inc,
            self.size_mm,
            state.geometry.minimum,
            element_id,
            edge,
        )
        .map(|c| c.info)
    }
}

/// Apply a guarded interior mesh edit to a standalone planar preview. The CAD
/// dependencies are revalidated before publishing, and the supplied recipe must
/// match the displayed source. The caller owns any on-disk recipe write.
pub fn apply_edge_edit(
    preview: &mut Preview,
    source: &str,
    operation: ShellEdgeEdit,
    element: usize,
    edge: usize,
) -> Result<String, String> {
    // act from the lowest-numbered triangle holding the edge, as replay from the text does
    let (element, edge) = canonical(&preview.mesh.triangles, element, edge)?;
    let (state, inc) = preview.edit_state()?;
    let reference = state
        .reference
        .as_ref()
        .ok_or("missing planar CAD measurements")?;
    let edited = append_edit(source, preview, element, edge, operation)?;
    let patch = PreparedPatch::new(
        operation,
        &state.points,
        &preview.mesh.triangles,
        inc,
        state.geometry,
        element,
        edge,
    )?;
    let cell = element - 1;
    let current = &preview.mesh.triangles;
    // Stage only the two replacements and optional appended triangles. Scan in
    // cold element order, including the appended cells last, for bitwise area
    // accumulation and first-element quality ties.
    let replaced = current.iter().enumerate().map(|(i, &tri)| {
        if i == cell {
            patch.replacements[0]
        } else if i == patch.neighbor {
            patch.replacements[1]
        } else {
            tri
        }
    });
    let additions = patch
        .split
        .as_ref()
        .map(|(_, _, extra)| extra.as_slice())
        .unwrap_or_default();
    let elements = current.len() + additions.len();
    let nodes = state.points.len() + usize::from(patch.split.is_some());
    let mut qualities = Vec::with_capacity(elements);
    let metrics = shell::FlatMetrics::scan(
        replaced.chain(additions.iter().copied()),
        |i| {
            if i as usize == state.points.len() {
                patch.split.as_ref().expect("new midpoint").0
            } else {
                state.points[i as usize]
            }
        },
        Some(&mut qualities),
    )?;
    let issue = metrics.accept_edit(reference, state.geometry.size, state.geometry.minimum)?;
    // the status replay from the text gives this control, so the live report matches a fresh one
    let status = crate::mesh_control::Status {
        index: preview.controls.len() + 1,
        control: edit_control(preview, element, edge, operation)?,
        outcome: crate::mesh_control::Outcome::Applied(patch.detail(
            operation,
            preview.mesh.triangles[element - 1],
            state.points.len(),
        )),
    };
    let mut controls = preview.controls.clone();
    controls.push(status);
    let report = reference.report(
        &preview.sheet,
        preview.mesh.material[2],
        [preview.mesh.loops, nodes, elements],
        &metrics,
        &controls,
    );
    forge_lang::deps::merge(&preview.dependencies);
    if !preview.dependencies.current() {
        return Err("stale CAD dependencies for edge edit; rebuild the preview".into());
    }
    let state = preview
        .edge_swap_state
        .as_mut()
        .expect("validated planar preview");
    let inc = state.incidence.get_mut().expect("validated incidence");
    patch.commit(cell, &mut state.points, &mut preview.mesh.triangles, inc);
    if let Some((_, world, _)) = patch.split {
        preview.mesh.points.push(world);
    }
    state.source = hash128(edited.as_bytes());
    preview.qualities = qualities;
    preview.minimum_quality = metrics.min_quality;
    preview.worst_element = metrics.worst_element;
    preview.quality_issue = issue;
    preview.report = report;
    preview.controls = controls;
    preview.patches[0].elements.end = elements;
    Ok(edited)
}

/// Author a guarded edit against this exact displayed source. Undo restores the previous source.
pub fn append_edge_swap(
    source: &str,
    preview: &Preview,
    element_id: usize,
    edge: usize,
) -> Result<String, String> {
    preview.edge_swap(element_id, edge)?;
    append_edit(source, preview, element_id, edge, ShellEdgeEdit::Swap)
}

pub fn append_edge_split(
    source: &str,
    preview: &Preview,
    element_id: usize,
    edge: usize,
) -> Result<String, String> {
    preview.edge_split(element_id, edge)?;
    append_edit(source, preview, element_id, edge, ShellEdgeEdit::Split)
}

fn append_edit(
    source: &str,
    preview: &Preview,
    element_id: usize,
    edge: usize,
    op: ShellEdgeEdit,
) -> Result<String, String> {
    let state = preview.edge_swap_state.as_ref().expect("accepted planar edit");
    if state.source != hash128(source.as_bytes()) {
        return Err("edge edit preview is stale for this study source".into());
    }
    // written as a mesh control at the edge's own midpoint in the part frame: it reattaches by
    // place after a CAD change, and replays to exactly this edit on the same mesh
    crate::mesh_control::append(source, &edit_control(preview, element_id, edge, op)?)
}

/// The mesh control an edge edit is written as: the edge's own midpoint in the part frame.
fn edit_control(
    preview: &Preview,
    element: usize,
    edge: usize,
    op: ShellEdgeEdit,
) -> Result<crate::mesh_control::Control, String> {
    let (cell, edge) = canonical(&preview.mesh.triangles, element, edge)?;
    let tri = preview.mesh.triangles[cell - 1];
    let (a, b) = (
        preview.mesh.points[tri[edge - 1] as usize],
        preview.mesh.points[tri[edge % 3] as usize],
    );
    let at = Point3::new((a.x + b.x) / 2., (a.y + b.y) / 2., (a.z + b.z) / 2.);
    let kind = match op {
        ShellEdgeEdit::Swap => crate::mesh_control::Kind::Swap,
        ShellEdgeEdit::Split => crate::mesh_control::Kind::Split,
    };
    Ok(crate::mesh_control::Control { kind, at })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fields;
    use forge_lang::syntax;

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
    fn bisection_checks_incidence_and_world_geometry() {
        let geometry = EditGeometry {
            frame: Frame::WORLD,
            depth: 0.,
            size: 2.,
            minimum: 0.,
        };
        let split = |points: &[Point2], cells: &[[u32; 3]], rims: &[Vec<u32>], geo| {
            let inc = Incidence::new(points.len(), cells, rims.iter().map(Vec::as_slice));
            bisection(points, cells, &inc, geo, 1, 1).map(|s| s.info)
        };
        assert_eq!(split(&square(), &CELLS, &[], geometry).unwrap().new_node, 5);
        for (cells, rims, reason) in [
            (vec![CELLS[0]], vec![], "two incident"),
            (vec![CELLS[0], CELLS[1], CELLS[1]], vec![], "exactly two"),
            (vec![CELLS[0], [0, 1, 3]], vec![], "orientation"),
            (CELLS.to_vec(), vec![vec![0, 1, 3]], "protected"),
        ] {
            assert!(
                split(&square(), &cells, &rims, geometry)
                    .unwrap_err()
                    .contains(reason)
            );
        }
        assert!(
            split(
                &square(),
                &CELLS,
                &[],
                EditGeometry {
                    minimum: 0.99,
                    ..geometry
                }
            )
            .unwrap_err()
            .contains("quality")
        );
        assert!(
            split(
                &square(),
                &CELLS,
                &[],
                EditGeometry {
                    size: 0.99,
                    ..geometry
                }
            )
            .unwrap_err()
            .contains("size_mm")
        );
        let coordinate = (1_u64 << 52) as f64;
        let at = Point3::new(coordinate, coordinate, 0.);
        let translated = EditGeometry {
            frame: Frame::WORLD.with_origin(at),
            ..geometry
        };
        assert!(
            split(&square(), &CELLS, &[], translated)
                .unwrap_err()
                .contains("coincides")
        );
        // The diagonal (0,0)→(1,2) has distinct endpoints and a distinct
        // rounded world midpoint (0,1), almost half a millimetre off its line.
        let skew = [
            Point2::new(0., 0.),
            Point2::new(1., 2.),
            Point2::new(-2., 1.),
            Point2::new(3., -1.),
        ];
        assert!(
            split(
                &skew,
                &CELLS,
                &[],
                EditGeometry {
                    size: 8.,
                    ..translated
                }
            )
            .unwrap_err()
            .contains("represented")
        );
        // Deck formatting can collapse distinct world coordinates even when
        // the binary midpoint lies exactly on the original edge.
        let bits = 0x3f202e85be180b74u64;
        let x = f64::from_bits(bits);
        let y = f64::from_bits(bits + 4);
        let thin = [
            Point2::new(x, 0.),
            Point2::new(y, 0.),
            Point2::new(x, y - x),
            Point2::new(y, x - y),
        ];
        assert!(
            split(&thin, &CELLS, &[], geometry)
                .unwrap_err()
                .contains("solver")
        );
        let mut points = square().to_vec();
        points.push(Point2::new(0.5, 0.5));
        assert!(
            split(&points, &CELLS, &[], geometry)
                .unwrap_err()
                .contains("coincides")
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
                read(fields(&prog).unwrap().get("edge_swaps").copied(), false).is_err(),
                "{rhs}"
            );
        }
    }

    #[test]
    fn packed_and_edited_stars_match_a_full_triangle_scan() {
        const N: usize = 64;
        let mut points = vec![Point2::new(0., 0.)];
        for i in 0..N {
            let theta = std::f64::consts::TAU * i as f64 / N as f64;
            let (sin, cos) = forge_math::dmath::sin_cos(theta);
            points.push(Point2::new(cos, sin));
        }
        // An isolated base node immediately before the first appended midpoint
        // exercises both an empty packed range and a node absent from the base.
        points.push(Point2::new(10., 10.));
        let base = Triangulation {
            points,
            triangles: (0..N)
                .map(|i| [0, (1 + i) as u32, (1 + (i + 1) % N) as u32])
                .collect(),
        };
        let geometry = EditGeometry {
            frame: Frame::WORLD,
            depth: 0.,
            size: 2.,
            minimum: 0.,
        };
        let seed = Hash128::new();
        let original = Incidence::new(base.points.len(), &base.triangles, std::iter::empty());
        let scan = |mesh: &Triangulation, node: u32| {
            mesh.triangles
                .iter()
                .enumerate()
                .filter_map(|(i, t)| t.contains(&node).then_some(i))
                .collect::<Vec<_>>()
        };
        for node in 0..base.points.len() as u32 {
            assert_eq!(original.star(node), scan(&base, node));
        }
        assert_eq!(original.star(0).len(), N);
        let mut revision = mesh_revision(seed, &base.points, &base.triangles, std::iter::empty());
        let mut records = Vec::new();
        for (operation, element, edge) in [
            (ShellEdgeEdit::Split, 1, 1),
            (ShellEdgeEdit::Swap, N / 2, 1),
            // This split queries a new node and a cell appended by the first split.
            (ShellEdgeEdit::Split, N + 1, 1),
        ] {
            records.push(Record {
                revision,
                operation,
                element,
                edge,
            });
            let mut mesh = base.clone();
            let state = replay(seed, &mut mesh, &[], &records, geometry, true)
                .unwrap()
                .unwrap();
            revision = records.last().unwrap().next_revision();
            let index = state.incidence.get().unwrap();
            for node in 0..mesh.points.len() as u32 {
                let expected = scan(&mesh, node);
                let mut actual = index.star(node).to_vec();
                actual.sort_unstable();
                assert_eq!(actual, expected, "incident elements of node {node}");
            }
            if records.len() == 1 {
                // The first cell is removed and reinserted; the last cell no
                // longer touches the hub, and the second appended child does.
                let expected: Vec<_> = (1..N - 1).chain([0, N + 1]).collect();
                assert_eq!(index.star(0), expected);
            }
            // These outer ring nodes are remote from all three edits.
            for node in [12, 48] {
                assert_eq!(index.star(node), original.star(node));
            }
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
                operation: ShellEdgeEdit::Swap,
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
        let geometry = EditGeometry {
            frame: Frame::WORLD,
            depth: 0.,
            size: 2.,
            minimum: 0.,
        };
        let initial = mesh.clone();
        replay(seed, &mut mesh, &[], &records, geometry, false).unwrap();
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
            replay(seed, &mut mesh, &[], &records[1..], geometry, false)
                .unwrap_err()
                .contains("stale edge swap 1")
        );
    }
}
