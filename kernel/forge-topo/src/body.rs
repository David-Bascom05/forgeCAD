use crate::name::Name;
use crate::small::Small;
use forge_geom::{Curve, CurveGeom, Surface, SurfaceGeom};
use forge_math::{Box3, Interval, Point2, Point3, UnitVec3};

macro_rules! id_type {
    ($name:ident) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub u32);
        impl $name {
            pub fn index(self) -> usize {
                self.0 as usize
            }
        }
    };
}
id_type!(VertexId);
id_type!(EdgeId);
id_type!(CoedgeId);
id_type!(LoopId);
id_type!(FaceId);
id_type!(ShellId);

#[derive(Clone, Debug, PartialEq)]
pub struct Vertex {
    pub point: Point3,
    pub name: Name,
    /// The radius of the ball every curve ending at the vertex meets: LINEAR, or more where a
    /// boolean could not settle the vertex within LINEAR of all of them. Each face through the
    /// vertex then lies within this and the tolerance of the face's edges at the vertex
    /// (`Edge::tol`): the bound `check::vertices_off_planes` asks of planes in debug builds. Not
    /// within this alone: a vertex settled on an edge whose curve is itself near the edge's
    /// tolerance off its face can sit up to both off it (research/booleans/drift.md §5).
    pub tol: f64,
}

/// A bounded piece of a curve. `start` is at `range.lo` and `end` at
/// `range.hi`: an edge always runs the way its curve's parameter increases.
/// A closed edge (a full circle) has start == end.
#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub curve: Curve,
    pub range: Interval,
    pub start: VertexId,
    pub end: VertexId,
    /// The two uses of this edge, one by each face it bounds (both by the same
    /// face for a seam).
    pub coedges: Small<CoedgeId, 2>,
    pub name: Name,
    /// How far the edge may lie from its faces: `tol::LINEAR`, or more on an edge read from a
    /// file, the deviation measured there, or on an edge a boolean imprinted on a face of the
    /// other body that it strays from further (`forge_bool`'s `imprint_tols`). Pieces of an edge
    /// inherit it.
    pub tol: f64,
    /// False once no face uses the edge (after an in-place edit).
    pub alive: bool,
    /// A box holding the edge, worked out on first use.
    pub bbox: Cached<Box3>,
}

/// A face's corners at a vertex it meets more than once: each coedge leaving the vertex with the
/// arriving one that closes its corner (`Body::fans`).
type Corners = (FaceId, Vec<(CoedgeId, CoedgeId)>);

/// One use of an edge by a loop. `forward` means the loop walks the edge from
/// start to end.
#[derive(Clone, Debug, PartialEq)]
pub struct Coedge {
    pub edge: EdgeId,
    pub forward: bool,
    pub lp: LoopId,
}

/// A closed chain of coedges bounding a face. Walking it with the face's
/// outward normal pointing at you, the face is on the left. A loop's coedges are numbered
/// consecutively, so it holds only the first and the count.
#[derive(Clone, Debug, PartialEq)]
pub struct Loop {
    first: u32,
    len: u32,
    pub face: FaceId,
}

impl Loop {
    pub fn coedges(&self) -> Coedges {
        Coedges {
            at: self.first,
            end: self.first + self.len,
        }
    }
    /// The loop's first coedge's index and its count (as stored: `check` tests them).
    pub fn span(&self) -> (u32, u32) {
        (self.first, self.len)
    }
    /// The loop's `i`th coedge.
    pub fn coedge(&self, i: usize) -> CoedgeId {
        assert!(i < self.len as usize);
        CoedgeId(self.first + i as u32)
    }
}

/// A loop's coedges, in order.
#[derive(Clone, Copy, Debug)]
pub struct Coedges {
    at: u32,
    end: u32,
}

impl Iterator for Coedges {
    type Item = CoedgeId;
    fn next(&mut self) -> Option<CoedgeId> {
        (self.at < self.end).then(|| {
            self.at += 1;
            CoedgeId(self.at - 1)
        })
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        let n = (self.end - self.at) as usize;
        (n, Some(n))
    }
}

impl ExactSizeIterator for Coedges {}

impl DoubleEndedIterator for Coedges {
    fn next_back(&mut self) -> Option<CoedgeId> {
        (self.at < self.end).then(|| {
            self.end -= 1;
            CoedgeId(self.end)
        })
    }
}

/// A bounded region of a surface. `same_sense` says whether the face's outward
/// normal (away from the solid's material) is the surface's natural normal.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub surface: Surface,
    pub same_sense: bool,
    pub loops: Small<LoopId, 2>,
    pub shell: ShellId,
    pub name: Name,
    /// A box holding the face, worked out on first use.
    pub bbox: Cached<Box3>,
    /// A point-in-face index, kept by whoever built it (the booleans) across edits that leave
    /// the face alone or only add loops to it; compaction drops it (coedge ids change there).
    pub query: Cached<FaceQuery>,
    /// False once the face is removed by an in-place edit.
    pub alive: bool,
}

/// A face's point-in-face index, of a type its builder knows (forge-bool's `FaceInfo`): named so
/// that the translation can hold it as an opaque value.
#[derive(Clone)]
pub struct FaceQuery(pub std::sync::Arc<dyn std::any::Any + Send + Sync>);

/// Data derived from an entity and kept with it so it is worked out once.
/// It takes no part in equality.
#[derive(Clone)]
pub struct Cached<T>(std::sync::OnceLock<T>);

impl<T> Default for Cached<T> {
    fn default() -> Self {
        Cached(std::sync::OnceLock::new())
    }
}

impl<T> Cached<T> {
    /// Its value, `f`'s the first time, for a fill that spends nothing of the work budget (of
    /// closed forms only, or of other caches' values: `may_spend` false; checked in debug builds).
    /// A fill that may spend goes through `get_or_init_uncounted`.
    pub fn get_or_init(&self, f: impl FnOnce() -> T) -> &T {
        self.0.get_or_init(|| {
            #[cfg(debug_assertions)]
            let was = forge_geom::budget::spent();
            let v = f();
            #[cfg(debug_assertions)]
            debug_assert_eq!(
                forge_geom::budget::spent(),
                was,
                "a plain cache fill spent the budget"
            );
            v
        })
    }

    /// Its value, `f`'s the first time: a fill that may spend (it evaluates a procedural curve or
    /// surface), not counted in the work budget (`forge_geom::budget::uncounted`), so what an op
    /// spends is the same whichever asked first, and a fill is never cut short (a value kept half
    /// made).
    pub fn get_or_init_uncounted(&self, f: impl FnOnce() -> T) -> &T {
        self.0.get_or_init(|| forge_geom::budget::uncounted(f))
    }

    /// `get_or_init_uncounted` where the fill `may_spend` (asked only when there is no value yet),
    /// else `get_or_init`.
    #[inline]
    pub fn get_or_init_if(&self, may_spend: impl FnOnce() -> bool, f: impl FnOnce() -> T) -> &T {
        if let Some(v) = self.0.get() {
            return v;
        }
        if may_spend() {
            self.get_or_init_uncounted(f)
        } else {
            self.get_or_init(f)
        }
    }
    pub fn get(&self) -> Option<&T> {
        self.0.get()
    }
    pub fn set(&self, v: T) {
        let _ = self.0.set(v);
    }
    pub fn get_mut(&mut self) -> Option<&mut T> {
        self.0.get_mut()
    }
    pub fn clear(&mut self) {
        self.0.take();
    }
}

impl<T> PartialEq for Cached<T> {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl<T> std::fmt::Debug for Cached<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Cached")
    }
}

/// A connected, closed set of faces: the boundary between material and space.
#[derive(Clone, Debug, PartialEq)]
pub struct Shell {
    pub faces: Vec<FaceId>,
}

/// Names of faces and edges merged into another (alias, the name it went to), so a reference to
/// a merged piece still finds the whole; the face or edge each piece a boolean split off came
/// from (piece, whole), so pieces joined again take the whole's name; and edges between faces on
/// one surface that a feature made on purpose (a split face), which unifying leaves.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Joins {
    pub aliases: Vec<(Name, Name)>,
    pub pieces: Vec<(Name, Name)>,
    pub kept: Vec<Name>,
}

impl Joins {
    pub fn extend(&mut self, other: &Joins) {
        self.aliases.extend_from_slice(&other.aliases);
        self.pieces.extend_from_slice(&other.pieces);
        self.kept.extend_from_slice(&other.kept);
    }

    /// Every name passed through `rename`.
    pub fn renamed(&self, rename: impl Fn(Name) -> Name) -> Joins {
        Joins {
            aliases: self
                .aliases
                .iter()
                .map(|&(x, y)| (rename(x), rename(y)))
                .collect(),
            pieces: self.pieces.iter().map(|&(x, y)| (rename(x), rename(y))).collect(),
            kept: self.kept.iter().map(|&n| rename(n)).collect(),
        }
    }
}

/// A solid: one or more closed shells (an outer skin, plus inner ones for voids).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Body {
    /// Faces (and edges) removed by in-place edits and not yet compacted away.
    pub dead: usize,
    /// What `forge_bool::unify` must know beyond the entities: merged names and kept edges.
    pub joins: Joins,
    pub vertices: Vec<Vertex>,
    pub edges: Vec<Edge>,
    pub coedges: Vec<Coedge>,
    pub loops: Vec<Loop>,
    pub faces: Vec<Face>,
    pub shells: Vec<Shell>,
    /// Built on first use, kept up to date from then on.
    pub hulls: Cached<FaceHulls>,
    /// The full names of edges a split left in several pieces, sorted: so the one piece left
    /// of such an edge gets its whole name back (`sole_survivors`).
    pub split: Vec<Name>,
    /// Read from a file, whose edges may meet only within their tolerance: only such a body may be
    /// meshed with a boundary that crosses itself (`tessellate_tolerant`). Ours never.
    pub from_file: bool,
    /// The file places its parts as an assembly, which is not read: each solid is here once, where it
    /// stands in its own part. Said in the check, as it can be wrong with nothing else to show for it.
    pub unplaced: bool,
    /// What could not be checked of a file's body as read, in plain words: its integrals and mesh
    /// disagree, or one of them cannot be worked out. Imported all the same and said in the check.
    pub unverified: Option<String>,
    /// What of the file was not read into this body, in plain words: solids the reader refused.
    pub left_out: Option<String>,
    /// At least every vertex's `tol` (0 when none was ever more than `LINEAR`): what a point's
    /// nearness to the boundary must look past (forge-bool's point_in_face, CacheOK G9). Kept by
    /// `add_tolerant_vertex` and `grow_vertex_tol`: a vertex's `tol` is raised through those only.
    /// (Kept as an f32 rounded up, so the body grows by nothing: read it with `vertex_tol()`.)
    pub vertex_tol: f32,
}

/// Boxes over runs of face ids (a chunk of 16 faces, a block of 16 chunks), each the hull of
/// its live faces' boxes: worked out on first use, dropped when a face in the run comes or goes.
#[derive(Clone)]
pub struct FaceHulls {
    chunks: Vec<Cached<Chunk>>,
    blocks: Vec<Cached<Box3>>,
}

#[derive(Clone)]
struct Chunk {
    hull: Box3,
    /// Bit i: face 16c + i is alive.
    live: u16,
    boxes: [Box3; RUN],
}

const RUN: usize = 16;

/// Room an arena is given when it is copied whole (a clone, a compaction): the edit that follows
/// (a boolean adds tens of entities) then grows it in place. Without it every arena of a copied
/// body was exactly full, and the edit's first new edge or face copied it all again.
pub fn room(n: usize) -> usize {
    n + n / 4 + 8
}

/// `v` copied into a list with room to grow.
fn roomy<T: Clone>(v: &[T]) -> Vec<T> {
    let mut out = Vec::with_capacity(room(v.len()));
    out.extend_from_slice(v);
    out
}

impl Body {
    /// A clone whose arenas have room to grow (`room`): for a copy an in-place edit comes to next
    /// (a part's solids, copied for the next feature), so its first new edge or face does not copy
    /// the arena again.
    pub fn clone_roomy(&self) -> Body {
        Body {
            dead: self.dead,
            joins: self.joins.clone(),
            vertices: roomy(&self.vertices),
            edges: roomy(&self.edges),
            coedges: roomy(&self.coedges),
            loops: roomy(&self.loops),
            faces: roomy(&self.faces),
            shells: self.shells.clone(),
            hulls: self.hulls.clone(),
            split: self.split.clone(),
            from_file: self.from_file,
            unplaced: self.unplaced,
            unverified: self.unverified.clone(),
            left_out: self.left_out.clone(),
            vertex_tol: self.vertex_tol,
        }
    }
}

impl Body {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn vertex(&self, id: VertexId) -> &Vertex {
        &self.vertices[id.index()]
    }
    pub fn edge(&self, id: EdgeId) -> &Edge {
        &self.edges[id.index()]
    }
    pub fn coedge(&self, id: CoedgeId) -> &Coedge {
        &self.coedges[id.index()]
    }
    pub fn lp(&self, id: LoopId) -> &Loop {
        &self.loops[id.index()]
    }
    pub fn face(&self, id: FaceId) -> &Face {
        &self.faces[id.index()]
    }
    pub fn shell(&self, id: ShellId) -> &Shell {
        &self.shells[id.index()]
    }

    pub fn vertex_ids(&self) -> impl Iterator<Item = VertexId> + '_ {
        (0..self.vertices.len() as u32).map(VertexId)
    }
    pub fn edge_ids(&self) -> impl Iterator<Item = EdgeId> + '_ {
        (0..self.edges.len() as u32)
            .map(EdgeId)
            .filter(|e| self.edges[e.index()].alive)
    }
    pub fn face_ids(&self) -> impl Iterator<Item = FaceId> + '_ {
        (0..self.faces.len() as u32)
            .map(FaceId)
            .filter(|f| self.faces[f.index()].alive)
    }
    pub fn loop_ids(&self) -> impl Iterator<Item = LoopId> + '_ {
        (0..self.loops.len() as u32)
            .map(LoopId)
            .filter(|l| self.faces[self.loops[l.index()].face.index()].alive)
    }

    /// Drops what is cached of a face whose loops changed: its box, its queries and its run's hulls.
    pub fn face_changed(&mut self, f: FaceId) {
        let face = &mut self.faces[f.index()];
        face.bbox.clear();
        face.query.clear();
        if let Some(h) = self.hulls.get_mut() {
            h.chunks[f.index() / RUN].clear();
            h.blocks[f.index() / (RUN * RUN)].clear();
        }
    }

    /// Coedge `c` is no longer a use of its edge; an edge left with none dies.
    fn drop_use(&mut self, c: CoedgeId) {
        let e = self.coedges[c.index()].edge;
        self.edges[e.index()].coedges.retain(|&x| x != c);
        if self.edges[e.index()].coedges.is_empty() {
            self.edges[e.index()].alive = false;
        }
    }

    /// Removes a face (and its loops) in place. Edges left with no uses die
    /// with it; vertices are left for `compact` to drop.
    pub fn kill_face(&mut self, f: FaceId) {
        if !self.faces[f.index()].alive {
            return;
        }
        self.faces[f.index()].alive = false;
        self.dead += 1;
        if let Some(h) = self.hulls.get_mut() {
            h.chunks[f.index() / RUN].clear();
            h.blocks[f.index() / (RUN * RUN)].clear();
        }
        // shell face lists go stale here; compact() regroups shells
        for li in 0..self.faces[f.index()].loops.len() {
            let l = self.faces[f.index()].loops[li];
            for c in self.loops[l.index()].coedges() {
                self.drop_use(c);
            }
        }
    }

    /// Regroups live faces into shells by connectivity (after an in-place edit
    /// joins or separates pieces).
    pub fn rebuild_shells(&mut self) {
        let group = self.connected();
        self.shells.clear();
        let mut shell_of: Vec<Option<ShellId>> = vec![None; self.faces.len()];
        for f in 0..self.faces.len() {
            if !self.faces[f].alive {
                continue;
            }
            let s = match shell_of[group[f]] {
                Some(s) => s,
                None => {
                    self.shells.push(Shell { faces: Vec::new() });
                    let s = ShellId(self.shells.len() as u32 - 1);
                    shell_of[group[f]] = Some(s);
                    s
                }
            };
            self.faces[f].shell = s;
            self.shells[s.index()].faces.push(FaceId(f as u32));
        }
    }

    /// For each face, the lowest face index connected to it through live edges.
    fn connected(&self) -> Vec<usize> {
        let n = self.faces.len();
        let mut parent: Vec<usize> = (0..n).collect();
        fn find(p: &mut [usize], mut i: usize) -> usize {
            while p[i] != i {
                p[i] = p[p[i]];
                i = p[i];
            }
            i
        }
        for e in &self.edges {
            if !e.alive {
                continue;
            }
            for w in e.coedges.windows(2) {
                let (a, b) = (self.coedge_face(w[0]).index(), self.coedge_face(w[1]).index());
                let (x, y) = (find(&mut parent, a), find(&mut parent, b));
                if x != y {
                    parent[x.max(y)] = x.min(y);
                }
            }
        }
        (0..n).map(|f| find(&mut parent, f)).collect()
    }

    /// A copy holding only live entities, densely numbered, with shells
    /// regrouped by connectivity.
    pub fn compact(&self) -> Body {
        self.compact_by(&self.connected())
    }

    /// `compact` of a body no longer needed: the arenas' lists are reused, not copied.
    pub fn into_compact(self) -> Body {
        let group = self.connected();
        self.compact_owned(|f, _| group[f], group.len())
    }

    /// `into_compact` with faces and edges in order of name: what is made from this body
    /// does not follow the order things happened to be made in, to the bit.
    pub fn into_canonical(self) -> Body {
        let mut b = if self.dead > 0 { self.into_compact() } else { self };
        // (name, index) sorted, and each index's place: nothing to do if already in order
        fn order(names: impl Iterator<Item = Name>, keys: &mut Vec<(Name, u32)>, map: &mut Vec<u32>) -> bool {
            keys.clear();
            keys.extend(names.zip(0u32..));
            if keys.is_sorted_by_key(|k| k.0) {
                return false;
            }
            keys.sort_unstable();
            map.clear();
            map.resize(keys.len(), 0);
            for (to, k) in keys.iter().enumerate() {
                map[k.1 as usize] = to as u32;
            }
            true
        }
        // moved, not copied: a surface or a curve costs something to clone
        fn permute<T>(v: &mut [T], map: &mut [u32]) {
            for i in 0..v.len() {
                while map[i] as usize != i {
                    let to = map[i] as usize;
                    v.swap(i, to);
                    map.swap(i, to);
                }
            }
        }
        let (mut keys, mut map) = (Vec::new(), Vec::new());
        if order(b.edges.iter().map(|e| e.name), &mut keys, &mut map) {
            for c in &mut b.coedges {
                c.edge = EdgeId(map[c.edge.index()]);
            }
            permute(&mut b.edges, &mut map);
            // an index over a face's edges knows them by id
            for f in &mut b.faces {
                f.query.clear();
            }
        }
        if order(b.faces.iter().map(|f| f.name), &mut keys, &mut map) {
            for l in &mut b.loops {
                l.face = FaceId(map[l.face.index()]);
            }
            for s in &mut b.shells {
                for f in &mut s.faces {
                    *f = FaceId(map[f.index()]);
                }
                s.faces.sort_unstable();
            }
            permute(&mut b.faces, &mut map);
            b.hulls = Cached::default();
        }
        b
    }

    /// `into_compact`, each face kept in its shell, for edits that join faces of one shell but
    /// never part or join shells.
    pub fn compact_in_shells(self) -> Body {
        let n = self.shells.len();
        self.compact_owned(|_, s| s, n)
    }

    /// The live entities densely numbered, faces with one `group` value (of `groups`, from a
    /// face's index and its shell's) in one shell, made from this body's own lists.
    fn compact_owned(mut self, group: impl Fn(usize, usize) -> usize, groups: usize) -> Body {
        const NONE: u32 = u32::MAX;
        let mut vmap = vec![NONE; self.vertices.len()];
        let mut emap = vec![NONE; self.edges.len()];
        let mut smap = vec![NONE; groups];
        let mut out = Body {
            dead: 0,
            joins: std::mem::take(&mut self.joins),
            vertices: Vec::with_capacity(self.vertices.len()),
            edges: Vec::with_capacity(self.edges.len()),
            coedges: Vec::with_capacity(self.coedges.len()),
            loops: Vec::with_capacity(self.loops.len()),
            faces: Vec::with_capacity(self.faces.len()),
            shells: Vec::new(),
            hulls: Cached::default(),
            split: std::mem::take(&mut self.split),
            from_file: self.from_file,
            unplaced: self.unplaced,
            vertex_tol: self.vertex_tol,
            unverified: self.unverified.take(),
            left_out: self.left_out.take(),
        };
        for (i, mut face) in std::mem::take(&mut self.faces).into_iter().enumerate() {
            if !face.alive {
                continue;
            }
            let nf = FaceId(out.faces.len() as u32);
            let g = group(i, face.shell.index());
            if smap[g] == NONE {
                smap[g] = out.shells.len() as u32;
                out.shells.push(Shell { faces: Vec::new() });
            }
            out.shells[smap[g] as usize].faces.push(nf);
            face.shell = ShellId(smap[g]);
            face.query = Cached::default();
            for l in face.loops.iter_mut() {
                let cs = self.loops[l.index()].coedges();
                let nl = LoopId(out.loops.len() as u32);
                let first = out.coedges.len() as u32;
                for c in cs {
                    let Coedge { edge, forward, .. } = self.coedges[c.index()];
                    let oe = edge.index();
                    if emap[oe] == NONE {
                        emap[oe] = out.edges.len() as u32;
                        let x = &mut self.edges[oe];
                        let mut vert = |v: VertexId| {
                            if vmap[v.index()] == NONE {
                                vmap[v.index()] = out.vertices.len() as u32;
                                let w = &self.vertices[v.index()];
                                out.vertices.push(Vertex {
                                    tol: w.tol.max(forge_math::tol::LINEAR),
                                    ..w.clone()
                                });
                            }
                            VertexId(vmap[v.index()])
                        };
                        let (start, end) = (vert(x.start), vert(x.end));
                        out.edges.push(Edge {
                            curve: x.curve.clone(),
                            range: x.range,
                            start,
                            end,
                            tol: x.tol,
                            coedges: Small::default(),
                            name: x.name,
                            alive: true,
                            bbox: Cached::default(),
                        });
                    }
                    let nc = CoedgeId(out.coedges.len() as u32);
                    out.coedges.push(Coedge {
                        edge: EdgeId(emap[oe]),
                        forward,
                        lp: nl,
                    });
                    out.edges[emap[oe] as usize].coedges.push(nc);
                }
                out.loops.push(Loop {
                    first,
                    len: cs.len() as u32,
                    face: nf,
                });
                *l = nl;
            }
            out.faces.push(face);
        }
        out
    }

    /// A compacted copy, faces with one `group` value in one shell.
    fn compact_by(&self, group: &[usize]) -> Body {
        let mut out = Body::new();
        out.from_file = self.from_file;
        out.unplaced = self.unplaced;
        out.unverified = self.unverified.clone();
        out.left_out = self.left_out.clone();
        out.vertex_tol = self.vertex_tol;
        out.joins = self.joins.clone();
        out.vertices.reserve(self.vertices.len());
        out.edges.reserve(self.edges.len());
        out.coedges.reserve(self.coedges.len());
        out.loops.reserve(self.loops.len());
        out.faces.reserve(self.faces.len());
        let mut uses = Vec::new();
        let mut vmap: Vec<Option<VertexId>> = vec![None; self.vertices.len()];
        let mut emap: Vec<Option<EdgeId>> = vec![None; self.edges.len()];
        let mut smap: Vec<Option<ShellId>> = vec![None; self.faces.len().max(self.shells.len())];
        for f in self.face_ids() {
            let face = self.face(f);
            let shell = *smap[group[f.index()]].get_or_insert_with(|| out.add_shell());
            let nf = out.add_face(shell, face.surface.clone(), face.same_sense, face.name);
            if let Some(b) = face.bbox.get() {
                out.faces[nf.index()].bbox.set(*b);
            }
            for &l in &face.loops {
                uses.clear();
                for c in self.lp(l).coedges() {
                    let co = self.coedge(c);
                    let e = match emap[co.edge.index()] {
                        Some(e) => e,
                        None => {
                            let edge = self.edge(co.edge);
                            let mut vert = |v: VertexId| {
                                *vmap[v.index()].get_or_insert_with(|| {
                                    let x = self.vertex(v);
                                    out.add_tolerant_vertex(x.point, x.tol, x.name)
                                })
                            };
                            let (a, b) = (vert(edge.start), vert(edge.end));
                            let e = out.add_edge(edge.curve.clone(), edge.range, a, b, edge.name);
                            out.edges[e.index()].tol = edge.tol;
                            emap[co.edge.index()] = Some(e);
                            e
                        }
                    };
                    uses.push((e, co.forward));
                }
                out.add_loop(nf, &uses);
            }
        }
        out.split = self.split.clone();
        out
    }

    /// Notes that edge `whole` (a whole's name, not a piece's) was split into several pieces.
    pub fn note_split(&mut self, whole: Name) {
        if let Err(k) = self.split.binary_search(&whole) {
            self.split.insert(k, whole);
        }
    }

    /// The whole edge `n` is a piece of, if a split left it in several pieces.
    pub fn split_whole(&self, n: Name) -> Option<Name> {
        let k = self.split.partition_point(|x| x.whole() < n.whole());
        self.split.get(k).copied().filter(|x| x.whole() == n.whole())
    }

    /// The one piece left of an edge a split had left in several takes the edge's name back,
    /// so the name does not depend on whether the edge was ever split; wholes with nothing
    /// left are forgotten. `only`: the wholes to look at (sorted).
    pub fn sole_survivors(&mut self, only: &[Name]) {
        let look: Vec<usize> = only
            .iter()
            .filter_map(|w| self.split.binary_search(w).ok())
            .collect();
        if look.is_empty() {
            return;
        }
        // per whole looked at: how many live edges are pieces of it (counted to two: the scan
        // stops once every whole has two), and the last one
        let wholes: Vec<u64> = look.iter().map(|&k| self.split[k].whole().0).collect();
        let mut left: Vec<(u32, Option<EdgeId>)> = vec![(0, None); look.len()];
        let mut open = look.len();
        // newest first: a recent split's pieces are found soonest
        for (i, edge) in self.edges.iter().enumerate().rev() {
            let w = edge.name.whole().0;
            if edge.alive
                && let Some(j) = wholes.iter().position(|&x| x == w)
            {
                left[j] = (left[j].0 + 1, Some(EdgeId(i as u32)));
                if left[j].0 == 2 {
                    open -= 1;
                    if open == 0 {
                        return;
                    }
                }
            }
        }
        for (j, &(n, e)) in left.iter().enumerate() {
            if let (1, Some(e)) = (n, e) {
                self.edges[e.index()].name = self.split[look[j]];
            }
        }
        let gone: Vec<Name> = (0..look.len())
            .filter(|&j| left[j].0 == 0)
            .map(|j| self.split[look[j]])
            .collect();
        self.split.retain(|w| !gone.contains(w));
    }

    /// Adds `other`'s entities after this body's, renumbered, its shells kept apart.
    /// Room in every arena for `others` all appended, made at once: appending them one by one
    /// then grows nothing (so no copy depends on whether the allocator can grow a block in place).
    #[inline]
    pub fn reserve_appends<'a>(&mut self, others: impl Iterator<Item = &'a Body>) {
        let mut n = [0usize; 6];
        for o in others {
            n[0] += o.vertices.len();
            n[1] += o.edges.len();
            n[2] += o.coedges.len();
            n[3] += o.loops.len();
            n[4] += o.faces.len();
            n[5] += o.shells.len();
        }
        self.vertices.reserve_exact(n[0]);
        self.edges.reserve_exact(n[1]);
        self.coedges.reserve_exact(n[2]);
        self.loops.reserve_exact(n[3]);
        self.faces.reserve_exact(n[4]);
        self.shells.reserve_exact(n[5]);
    }

    pub fn append(&mut self, other: &Body) {
        self.from_file |= other.from_file;
        self.unplaced |= other.unplaced;
        // its tolerant vertices come too: the bound over every vertex's tolerance with them
        self.note_vertex_tol(other.vertex_tol());
        let join = |a: &mut Option<String>, b: &Option<String>| {
            if let Some(b) = b {
                *a = Some(a.take().map_or_else(|| b.clone(), |a| format!("{a}; {b}")));
            }
        };
        join(&mut self.unverified, &other.unverified);
        join(&mut self.left_out, &other.left_out);
        for &w in &other.split {
            self.note_split(w);
        }
        let n = |x: usize| x as u32;
        let (v, e, c, l, f, s) = (
            n(self.vertices.len()),
            n(self.edges.len()),
            n(self.coedges.len()),
            n(self.loops.len()),
            n(self.faces.len()),
            n(self.shells.len()),
        );
        self.vertices.extend(other.vertices.iter().cloned());
        self.edges.extend(other.edges.iter().map(|x| Edge {
            start: VertexId(x.start.0 + v),
            end: VertexId(x.end.0 + v),
            coedges: x.coedges.iter().map(|k| CoedgeId(k.0 + c)).collect(),
            ..x.clone()
        }));
        self.coedges.extend(other.coedges.iter().map(|x| Coedge {
            edge: EdgeId(x.edge.0 + e),
            forward: x.forward,
            lp: LoopId(x.lp.0 + l),
        }));
        self.loops.extend(other.loops.iter().map(|x| Loop {
            first: x.first + c,
            len: x.len,
            face: FaceId(x.face.0 + f),
        }));
        self.faces.extend(other.faces.iter().map(|x| Face {
            surface: x.surface.clone(),
            same_sense: x.same_sense,
            loops: x.loops.iter().map(|k| LoopId(k.0 + l)).collect(),
            shell: ShellId(x.shell.0 + s),
            name: x.name,
            bbox: x.bbox.clone(),
            query: Cached::default(),
            alive: x.alive,
        }));
        self.shells.extend(other.shells.iter().map(|x| Shell {
            faces: x.faces.iter().map(|k| FaceId(k.0 + f)).collect(),
        }));
        self.dead += other.dead;
        self.joins.extend(&other.joins);
    }

    pub fn add_vertex(&mut self, point: Point3, name: Name) -> VertexId {
        self.add_tolerant_vertex(point, forge_math::tol::LINEAR, name)
    }

    /// A vertex with its own tolerance (at least LINEAR).
    /// Vertex `v`'s tolerance raised to at least `tol`, the body's bound with it.
    pub fn grow_vertex_tol(&mut self, v: VertexId, tol: f64) {
        let x = &mut self.vertices[v.index()];
        x.tol = x.tol.max(tol);
        let t = x.tol;
        self.bound_vertex_tol(t);
    }

    /// The bound raised to at least `tol`, for a writer that raised vertices' tolerances in place
    /// itself (a scale): `grow_vertex_tol` does both for one vertex.
    pub fn note_vertex_tol(&mut self, tol: f64) {
        if tol > forge_math::tol::LINEAR {
            self.bound_vertex_tol(tol);
        }
    }

    /// The bound at least `tol` (an f32 at or above it).
    fn bound_vertex_tol(&mut self, tol: f64) {
        if tol > f64::from(self.vertex_tol) {
            let mut b = tol as f32;
            if f64::from(b) < tol {
                b = b.next_up();
            }
            self.vertex_tol = b;
        }
    }

    /// At least every vertex's tolerance (0 when none was raised past `LINEAR`).
    pub fn vertex_tol(&self) -> f64 {
        f64::from(self.vertex_tol)
    }

    pub fn add_tolerant_vertex(&mut self, point: Point3, tol: f64, name: Name) -> VertexId {
        let tol = tol.max(forge_math::tol::LINEAR);
        // (the bound is read as at least LINEAR: only a tolerant vertex moves it)
        if tol > forge_math::tol::LINEAR {
            self.bound_vertex_tol(tol);
        }
        self.vertices.push(Vertex { point, name, tol });
        VertexId(self.vertices.len() as u32 - 1)
    }

    pub fn add_edge(
        &mut self,
        curve: Curve,
        range: Interval,
        start: VertexId,
        end: VertexId,
        name: Name,
    ) -> EdgeId {
        self.edges.push(Edge {
            curve,
            range,
            start,
            end,
            coedges: Small::default(),
            name,
            tol: forge_math::tol::LINEAR,
            alive: true,
            bbox: Cached::default(),
        });
        EdgeId(self.edges.len() as u32 - 1)
    }

    pub fn add_shell(&mut self) -> ShellId {
        self.shells.push(Shell { faces: Vec::new() });
        ShellId(self.shells.len() as u32 - 1)
    }

    pub fn add_face(&mut self, shell: ShellId, surface: Surface, same_sense: bool, name: Name) -> FaceId {
        let id = FaceId(self.faces.len() as u32);
        self.faces.push(Face {
            surface,
            same_sense,
            loops: Small::default(),
            shell,
            name,
            bbox: Cached::default(),
            query: Cached::default(),
            alive: true,
        });
        self.shells[shell.index()].faces.push(id);
        // the new face is the last: so are its chunk and block
        // (closures, not `Cached::default`: Aeneas takes no fn item as a value, and the translation
        // of add_face in verify/aeneas/forge-topo-body needs this form; the gate shows no cost)
        #[allow(clippy::redundant_closure)]
        if let Some(h) = self.hulls.get_mut() {
            h.chunks.resize_with(id.index() / RUN + 1, || Cached::default());
            h.blocks
                .resize_with(id.index() / (RUN * RUN) + 1, || Cached::default());
            h.chunks[id.index() / RUN].clear();
            h.blocks[id.index() / (RUN * RUN)].clear();
        }
        id
    }

    /// Loop `lp` (or, with None, a new loop of face `f` the caller puts on it) made of coedges
    /// `cs`, each now in some loop being remade or this one, as a new run of coedges: each edge's
    /// use moves to the copy. The old run stays in the arena until compaction.
    pub fn relink_loop(&mut self, lp: Option<LoopId>, f: FaceId, cs: &[CoedgeId]) -> LoopId {
        let l = lp.unwrap_or_else(|| {
            self.loops.push(Loop {
                first: 0,
                len: 0,
                face: f,
            });
            LoopId(self.loops.len() as u32 - 1)
        });
        let first = self.coedges.len() as u32;
        for &c in cs {
            let n = CoedgeId(self.coedges.len() as u32);
            let Coedge { edge, forward, .. } = self.coedges[c.index()];
            self.coedges.push(Coedge { edge, forward, lp: l });
            for x in self.edges[edge.index()].coedges.iter_mut() {
                if *x == c {
                    *x = n;
                }
            }
        }
        self.loops[l.index()] = Loop {
            first,
            len: cs.len() as u32,
            face: f,
        };
        l
    }

    /// Keeps only the coedges of loop `lp` that `keep` says, in order, in place: those after a
    /// dropped one move down its run (their edges told), the dropped ones leave their edges.
    pub fn retain_loop(&mut self, lp: LoopId, keep: impl Fn(&Body, CoedgeId) -> bool) {
        let Loop { first, len, .. } = self.loops[lp.index()];
        let mut to = first;
        for at in first..first + len {
            let c = CoedgeId(at);
            let e = self.coedges[at as usize].edge.index();
            if !keep(self, c) {
                self.edges[e].coedges.retain(|&x| x != c);
                continue;
            }
            if to != at {
                self.coedges[to as usize] = self.coedges[at as usize].clone();
                for x in self.edges[e].coedges.iter_mut() {
                    if *x == c {
                        *x = CoedgeId(to);
                    }
                }
            }
            to += 1;
        }
        self.loops[lp.index()].len = to - first;
    }

    /// Adds a loop to `face` made of the given (edge, forward) uses, in order.
    /// Takes loop `lp` off face `f`: its edges lose those uses (an edge left unused dies);
    /// the loop and its coedges stay in the arenas until compaction.
    pub fn remove_loop(&mut self, f: FaceId, lp: LoopId) {
        self.faces[f.index()].loops.retain(|&l| l != lp);
        for c in self.loops[lp.index()].coedges() {
            let edge = &mut self.edges[self.coedges[c.index()].edge.index()];
            edge.coedges.retain(|&x| x != c);
            if edge.coedges.is_empty() {
                edge.alive = false;
            }
        }
    }

    /// Replaces loop `old` of face `f` by a new one of `uses`, in its place among the face's loops.
    pub fn replace_loop(&mut self, f: FaceId, old: LoopId, uses: &[(EdgeId, bool)]) -> LoopId {
        let at = self
            .face(f)
            .loops
            .iter()
            .position(|&x| x == old)
            .expect("its face's loop");
        self.remove_loop(f, old);
        let nl = self.add_loop(f, uses);
        self.faces[f.index()].loops[at..].rotate_right(1);
        nl
    }

    pub fn add_loop(&mut self, face: FaceId, uses: &[(EdgeId, bool)]) -> LoopId {
        let lp = LoopId(self.loops.len() as u32);
        let first = self.coedges.len() as u32;
        for &(edge, forward) in uses {
            let c = CoedgeId(self.coedges.len() as u32);
            self.coedges.push(Coedge { edge, forward, lp });
            self.edges[edge.index()].coedges.push(c);
            self.edges[edge.index()].alive = true;
        }
        self.loops.push(Loop {
            first,
            len: uses.len() as u32,
            face,
        });
        self.faces[face.index()].loops.push(lp);
        lp
    }

    pub fn coedge_start(&self, c: CoedgeId) -> VertexId {
        let co = self.coedge(c);
        let e = self.edge(co.edge);
        if co.forward { e.start } else { e.end }
    }
    pub fn coedge_end(&self, c: CoedgeId) -> VertexId {
        let co = self.coedge(c);
        let e = self.edge(co.edge);
        if co.forward { e.end } else { e.start }
    }
    pub fn coedge_face(&self, c: CoedgeId) -> FaceId {
        self.lp(self.coedge(c).lp).face
    }

    /// The live coedges leaving each vertex.
    pub fn leaving(&self) -> Vec<Vec<CoedgeId>> {
        let mut out = vec![Vec::new(); self.vertices.len()];
        // the edges' own coedges are the live ones (a loop taken off a face drops its own)
        for e in self.edge_ids() {
            for &c in &self.edge(e).coedges {
                out[self.coedge_start(c).index()].push(c);
            }
        }
        out
    }

    /// The fans of faces round a vertex that coedges `from` (all leaving it) lie in: from one
    /// leaving it, back to the one arriving that closes its corner of the face, then across to
    /// that one's partner, which leaves it again. A closed 2-manifold has one fan at every vertex.
    /// A face that meets the vertex once closes the corner with the coedge before in its loop; one
    /// that meets it more than once (a hole's loop touching the outer loop there) has its corners
    /// closed by the order its edges leave the vertex in (`corners`), its loops' order saying
    /// nothing of which edges bound one corner. `prev` caches each coedge's predecessor in its loop
    /// (filled a loop at a time, as loops are reached).
    pub fn fans(&self, from: &[CoedgeId], prev: &mut Vec<CoedgeId>) -> Vec<Vec<CoedgeId>> {
        let fans = self.fans_by(from, prev, None);
        if fans.len() < 2 {
            return fans;
        }
        // (only where loop order leaves more than one fan: a face meeting the vertex twice)
        let v = self.coedge_start(from[0]);
        let mut closes = Vec::new();
        for f in fans.iter().flatten().map(|&c| self.coedge_face(c)) {
            if !closes
                .iter()
                .any(|x: &(FaceId, Vec<(CoedgeId, CoedgeId)>)| x.0 == f)
            {
                closes.push((f, self.corners(f, v)));
            }
        }
        if closes.iter().all(|x| x.1.is_empty()) {
            return fans;
        }
        // the corners are geometry: walk by them only where they close each leaving coedge with
        // a distinct use arriving at v, so the walk permutes the coedges leaving v (one fan by
        // them is then one disc); else loop order's fans stand
        let before = |c: CoedgeId| {
            let f = self.coedge_face(c);
            closes
                .iter()
                .filter(|x| x.0 == f)
                .flat_map(|x| x.1.iter())
                .find(|x| x.0 == c)
                .map_or_else(
                    || {
                        let lp = self.lp(self.coedge(c).lp);
                        let n = lp.coedges().len();
                        let i = (c.0 - lp.coedge(0).0) as usize;
                        lp.coedge((i + n - 1) % n)
                    },
                    |x| x.1,
                )
        };
        let mut into: Vec<CoedgeId> = from.iter().map(|&c| before(c)).collect();
        let arrive = into.iter().all(|&a| {
            a.index() < self.coedges.len()
                && self.coedge_end(a) == v
                && self.edge(self.coedge(a).edge).coedges.contains(&a)
        });
        into.sort_unstable();
        if !arrive || into.windows(2).any(|w| w[0] == w[1]) {
            return fans;
        }
        self.fans_by(from, prev, Some(&closes))
    }

    fn fans_by(
        &self,
        from: &[CoedgeId],
        prev: &mut Vec<CoedgeId>,
        closes: Option<&[Corners]>,
    ) -> Vec<Vec<CoedgeId>> {
        const NONE: CoedgeId = CoedgeId(u32::MAX);
        prev.resize(self.coedges.len(), NONE);
        let mut before = |c: CoedgeId| {
            if let Some(closes) = closes {
                let f = self.coedge_face(c);
                if let Some(&(_, into)) = closes
                    .iter()
                    .filter(|x| x.0 == f)
                    .flat_map(|x| x.1.iter())
                    .find(|x| x.0 == c)
                {
                    return into;
                }
            }
            if prev[c.index()] == NONE {
                let lp = self.lp(self.coedge(c).lp);
                let n = lp.coedges().len();
                for (i, x) in lp.coedges().enumerate() {
                    prev[x.index()] = lp.coedge((i + n - 1) % n);
                }
            }
            prev[c.index()]
        };
        let mut seen: Vec<CoedgeId> = Vec::new();
        let mut fans = Vec::new();
        for &c0 in from {
            if seen.contains(&c0) {
                continue;
            }
            let mut fan = Vec::new();
            let mut c = c0;
            while !seen.contains(&c) {
                seen.push(c);
                fan.push(c);
                match self.partner(before(c)) {
                    Some(n) => c = n,
                    None => break,
                }
            }
            fans.push(fan);
        }
        fans
    }

    /// The corners of face `f` at vertex `v`, where it meets `v` more than once: each coedge
    /// leaving `v` with the arriving one that closes its corner (empty where `f` meets `v` once, or
    /// has no normal there). The face lies to the left of each leaving edge, seen from outside, so
    /// a corner runs counterclockwise from a leaving edge to the next arriving one. Edges are
    /// ordered as they stand a vertex tolerance out along each (to second order: a line and a circle
    /// tangent to it leave in one direction and part by their curvature).
    pub(crate) fn corners(&self, f: FaceId, v: VertexId) -> Vec<(CoedgeId, CoedgeId)> {
        let at = self.vertex(v);
        let uses: Vec<CoedgeId> = self
            .face(f)
            .loops
            .iter()
            .flat_map(|&l| self.lp(l).coedges())
            .filter(|&c| self.coedge_start(c) == v || self.coedge_end(c) == v)
            .collect();
        if uses.iter().filter(|&&c| self.coedge_start(c) == v).count() < 2 {
            return Vec::new();
        }
        let surface = &self.face(f).surface;
        let Some(n) = self.face_normal(f, surface.project(at.point)) else {
            return Vec::new();
        };
        let e1 = n.any_perpendicular();
        let e2 = n.cross(e1);
        let reach = at.tol.max(forge_math::tol::LINEAR);
        // the angle round n of the point `reach` out along the coedge's edge from v
        let angle = |c: CoedgeId, leaving: bool| {
            let co = self.coedge(c);
            let edge = self.edge(co.edge);
            // the edge's end at v: its start when the coedge leaves v forward or arrives backward
            let at_start = leaving == co.forward;
            let (t, sign) = if at_start {
                (edge.range.lo, 1.0)
            } else {
                (edge.range.hi, -1.0)
            };
            let d = edge.curve.deriv(t);
            let dt = sign * reach / d.d1.length().max(f64::MIN_POSITIVE);
            let off = d.d1 * dt + d.d2 * (0.5 * dt * dt);
            forge_math::dmath::atan2(e2.dot(off), e1.dot(off))
        };
        let arriving: Vec<(CoedgeId, f64)> = uses
            .iter()
            .filter(|&&c| self.coedge_end(c) == v)
            .map(|&c| (c, angle(c, false)))
            .collect();
        let tau = forge_math::dmath::TAU;
        uses.iter()
            .filter(|&&c| self.coedge_start(c) == v)
            .filter_map(|&c| {
                let a = angle(c, true);
                // the other use of its own edge (a seam's) leaves the same way: it closes the
                // corner only after a whole turn, never before another edge
                let own = self.coedge(c).edge;
                arriving
                    .iter()
                    .map(|&(x, b)| {
                        (
                            x,
                            if self.coedge(x).edge == own {
                                tau
                            } else {
                                (b - a).rem_euclid(tau)
                            },
                        )
                    })
                    .filter(|x| x.0 != c)
                    .min_by(|x, y| x.1.total_cmp(&y.1))
                    .map(|x| (c, x.0))
            })
            .collect()
    }

    /// The other use of the same edge.
    pub fn partner(&self, c: CoedgeId) -> Option<CoedgeId> {
        let e = self.edge(self.coedge(c).edge);
        e.coedges.iter().copied().find(|&o| o != c)
    }

    /// The face's outward normal at its point `p`: `face_normal` there, and at a ball's pole,
    /// where the chart is singular (du = 0) but the sphere is not, its geometric normal
    /// (p - c) / r. None only where the surface itself has no tangent plane (a cone's apex).
    pub fn face_normal_at(&self, f: FaceId, p: Point3) -> Option<UnitVec3> {
        self.face_normal(f, self.face(f).surface.project(p))
            .or_else(|| self.pole_normal(f, p))
    }

    /// A ball's geometric normal at `p` (where its chart, not it, is singular); None off a ball.
    #[cold]
    #[inline(never)]
    fn pole_normal(&self, f: FaceId, p: Point3) -> Option<UnitVec3> {
        let face = self.face(f);
        let Surface::Sphere(s) = &face.surface else {
            return None;
        };
        let n = (p - s.frame.origin).normalize()?;
        Some(if face.same_sense { n } else { -n })
    }

    /// The face's outward normal at surface parameters `uv`.
    pub fn face_normal(&self, f: FaceId, uv: Point2) -> Option<UnitVec3> {
        let face = self.face(f);
        let n = face.surface.normal(uv)?;
        Some(if face.same_sense { n } else { -n })
    }

    /// Points along an edge, `n + 1` of them, evenly spaced in parameter.
    pub fn edge_points(&self, e: EdgeId, n: usize) -> Vec<Point3> {
        self.edge_samples(e, n).collect()
    }

    pub(crate) fn edge_samples(&self, e: EdgeId, n: usize) -> impl Iterator<Item = Point3> {
        let edge = self.edge(e);
        (0..=n).map(move |i| {
            let t = edge.range.lo + edge.range.width() * (i as f64 / n as f64);
            edge.curve.eval(t.min(edge.range.hi))
        })
    }

    /// A box holding face `f`, from its edges alone. A face on a plane,
    /// cylinder or cone lies in the hull of its boundary (through any point of
    /// it runs a straight line of the surface that meets the boundary on both
    /// sides); spheres, tori and surfaces defined by construction can bulge past
    /// their edges, so their whole surface box is added. Cached on the face.
    /// A box holding edge `e` (cached on the edge).
    pub fn edge_box(&self, e: EdgeId) -> Box3 {
        match self.edge(e).bbox.get() {
            Some(b) => *b,
            None => self.edge_box_fill(e),
        }
    }

    /// `edge_box` the first time: `uncounted` only where it may spend.
    #[inline(never)]
    fn edge_box_fill(&self, e: EdgeId) -> Box3 {
        let edge = self.edge(e);
        *edge
            .bbox
            .get_or_init_if(|| edge.curve.may_spend(), || edge.curve.bbox(edge.range))
    }

    fn hulls(&self) -> &FaceHulls {
        self.hulls.get_or_init(|| FaceHulls {
            chunks: (0..self.faces.len().div_ceil(RUN))
                .map(|_| Cached::default())
                .collect(),
            blocks: (0..self.faces.len().div_ceil(RUN * RUN))
                .map(|_| Cached::default())
                .collect(),
        })
    }

    fn chunk(&self, c: usize) -> &Chunk {
        self.hulls().chunks[c].get_or_init(|| {
            let mut ch = Chunk {
                hull: Box3::EMPTY,
                live: 0,
                boxes: [Box3::EMPTY; RUN],
            };
            for i in 0..RUN.min(self.faces.len() - c * RUN) {
                let f = FaceId((c * RUN + i) as u32);
                if self.face(f).alive {
                    ch.boxes[i] = self.face_box(f);
                    ch.hull = ch.hull.hull(&ch.boxes[i]);
                    ch.live |= 1 << i;
                }
            }
            ch
        })
    }

    fn block_box(&self, k: usize) -> Box3 {
        let h = self.hulls();
        *h.blocks[k].get_or_init(|| {
            (k * RUN..(k * RUN + RUN).min(h.chunks.len()))
                .fold(Box3::EMPTY, |b, c| b.hull(&self.chunk(c).hull))
        })
    }

    /// A box holding every live face.
    pub fn faces_box(&self) -> Box3 {
        (0..self.hulls().blocks.len()).fold(Box3::EMPTY, |b, k| b.hull(&self.block_box(k)))
    }

    /// `face_box` of a live face, empty for a removed one, as kept with the hulls.
    pub fn live_face_box(&self, f: FaceId) -> Box3 {
        self.chunk(f.index() / RUN).boxes[f.index() % RUN]
    }

    /// The live faces whose boxes `hit` accepts, in id order. A run of faces is passed over when
    /// `hit` refuses the hull of their boxes, so `hit` must accept every box holding one it accepts.
    pub fn faces_where<'a>(
        &'a self,
        hit: impl Fn(&Box3) -> bool + Copy + 'a,
    ) -> impl Iterator<Item = FaceId> + 'a {
        let h = self.hulls();
        (0..h.blocks.len())
            .filter(move |&k| hit(&self.block_box(k)))
            .flat_map(move |k| k * RUN..(k * RUN + RUN).min(h.chunks.len()))
            .map(move |c| (c, self.chunk(c)))
            .filter(move |(_, ch)| hit(&ch.hull))
            .flat_map(move |(c, ch)| {
                (0..RUN)
                    .filter(move |&i| ch.live >> i & 1 == 1 && hit(&ch.boxes[i]))
                    .map(move |i| FaceId((c * RUN + i) as u32))
            })
    }

    pub fn face_box(&self, f: FaceId) -> Box3 {
        match self.face(f).bbox.get() {
            Some(b) => *b,
            None => self.face_box_fill(f),
        }
    }

    /// `face_box` the first time: `uncounted` only where it may spend.
    #[inline(never)]
    fn face_box_fill(&self, f: FaceId) -> Box3 {
        *self.face(f).bbox.get_or_init_if(
            || self.face_box_may_spend(f),
            || self.face_box_with(f, |e| self.edge_box(e)),
        )
    }

    /// Whether `face_box_with` may spend: a procedural surface's box, or a torus's (its loops drawn:
    /// their edges evaluated). Else it is its edges' boxes (their own fills) and a closed form.
    fn face_box_may_spend(&self, f: FaceId) -> bool {
        match &self.face(f).surface {
            Surface::Procedural(_) => true,
            Surface::Torus(_) => self.face_may_spend(f),
            _ => false,
        }
    }

    /// Whether working a face out may spend an op's work budget: its surface or one of its edges'
    /// curves is procedural (`Surface::may_spend`, `Curve::may_spend`). A fill of a cache of the
    /// face's that is not is `Cached::get_or_init`; else `get_or_init_uncounted`.
    pub fn face_may_spend(&self, f: FaceId) -> bool {
        let face = self.face(f);
        face.surface.may_spend()
            || face.loops.iter().any(|&l| {
                self.lp(l)
                    .coedges()
                    .any(|c| self.edge(self.coedge(c).edge).curve.may_spend())
            })
    }

    /// `face_box`, the same box, worked out with nothing kept: neither the face's box nor any
    /// edge's is stored, so a body only looked at stays as it was, caches and all.
    pub fn face_box_unkept(&self, f: FaceId) -> Box3 {
        match self.face(f).bbox.get() {
            Some(b) => *b,
            None => self.face_box_with(f, |e| {
                let edge = self.edge(e);
                edge.bbox
                    .get()
                    .copied()
                    .unwrap_or_else(|| edge.curve.bbox(edge.range))
            }),
        }
    }

    // (inlined into each caller: `face_box`'s cached path is as it was before it was split out)
    #[inline(always)]
    fn face_box_with(&self, f: FaceId, edge_box: impl Fn(EdgeId) -> Box3) -> Box3 {
        let face = self.face(f);
        let mut b = Box3::EMPTY;
        for &l in &face.loops {
            for c in self.lp(l).coedges() {
                b = b.hull(&edge_box(self.coedge(c).edge));
            }
        }
        match &face.surface {
            Surface::Sphere(sp) => b = b.hull(&Box3::from_point(sp.frame.origin).grow(sp.radius)),
            Surface::Torus(t) => {
                // within the minor radius of the centre circle's arc over the u the face's
                // loops span (unwrapped, so a face across the seam spans past it), padded for
                // an edge bulging past its samples
                let mut su = Interval::EMPTY;
                for l in crate::uv::face_uv_loops(self, f) {
                    for p in &l.points {
                        su.include(p.x);
                    }
                }
                let tau = 2.0 * forge_math::dmath::PI;
                if t.is_spindle() {
                    // only the part of the tube off the axis: between the poles, u all round
                    // for want of knowing better
                    use forge_geom::SurfaceGeom;
                    let v = t.pole_v();
                    let uv = forge_math::Box2 {
                        u: Interval::new(0.0, tau),
                        v: Interval::new(-v, v),
                    };
                    return b.hull(&t.bbox(uv)).grow(forge_math::tol::LINEAR);
                }
                let whole = Box3::from_point(t.frame.origin).grow(t.major + t.minor);
                b = b.hull(&if su.is_empty() || su.width() >= 0.9 * tau {
                    whole
                } else {
                    let arc = forge_geom::Circle {
                        frame: t.frame,
                        radius: t.major,
                    };
                    let pad = 0.01 * (1.0 + su.width());
                    arc.bbox(Interval::new(su.lo - pad, su.hi + pad)).grow(t.minor)
                });
            }
            // straight across in v, a point of the face lies between two boundary points at
            // its u: in the hull of its edges' boxes (research/thread-math)
            Surface::Procedural(pr) if pr.v_degree() == Some(1) && !b.is_empty() => {}
            Surface::Procedural(pr) => b = b.hull(&crate::uv::procedural_box(self, f, pr)),
            _ => {}
        }
        b.grow(forge_math::tol::LINEAR)
    }

    pub fn face_by_name(&self, name: Name) -> Option<FaceId> {
        self.by_name(name, |n| self.face_ids().find(|&f| self.face(f).name == n))
    }
    pub fn edge_by_name(&self, name: Name) -> Option<EdgeId> {
        self.by_name(name, |n| self.edge_ids().find(|&e| self.edge(e).name == n))
    }

    /// `find` of `name`, else of the names it went to, in turn.
    fn by_name<T>(&self, mut name: Name, find: impl Fn(Name) -> Option<T>) -> Option<T> {
        for _ in 0..=self.joins.aliases.len() {
            if let Some(x) = find(name) {
                return Some(x);
            }
            name = self.alias(name)?;
        }
        None
    }

    /// The name a merged entity's `name` went to.
    pub fn alias(&self, name: Name) -> Option<Name> {
        self.joins.aliases.iter().rev().find(|a| a.0 == name).map(|a| a.1)
    }
}

/// A body's entities in the order they are made, its loops not yet linked to their edges: what
/// a boolean can read of a tool without building the Body (`forge_ops::extrude_unlinked`).
#[derive(Clone, Debug, Default)]
pub struct Unlinked {
    pub vertices: Vec<(Point3, Name)>,
    pub edges: Vec<(Curve, Interval, VertexId, VertexId, Name)>,
    pub faces: Vec<(Surface, bool, Name)>,
    /// Each loop's face and the end of its uses in `uses` (they start at the previous loop's end).
    pub loops: Vec<(FaceId, u32)>,
    pub uses: Vec<(EdgeId, bool)>,
    /// Each face's last loop and how many it has.
    pub face_loops: Vec<(u32, u32)>,
}

impl Unlinked {
    pub fn add_vertex(&mut self, p: Point3, name: Name) -> VertexId {
        self.vertices.push((p, name));
        VertexId(self.vertices.len() as u32 - 1)
    }
    pub fn add_edge(
        &mut self,
        curve: Curve,
        range: Interval,
        start: VertexId,
        end: VertexId,
        name: Name,
    ) -> EdgeId {
        self.edges.push((curve, range, start, end, name));
        EdgeId(self.edges.len() as u32 - 1)
    }
    pub fn add_face(&mut self, surface: Surface, same_sense: bool, name: Name) -> FaceId {
        self.faces.push((surface, same_sense, name));
        self.face_loops.push((0, 0));
        FaceId(self.faces.len() as u32 - 1)
    }
    pub fn add_loop(&mut self, face: FaceId, uses: &[(EdgeId, bool)]) {
        self.uses.extend_from_slice(uses);
        self.loops.push((face, self.uses.len() as u32));
        let fl = &mut self.face_loops[face.index()];
        *fl = (self.loops.len() as u32 - 1, fl.1 + 1);
    }

    /// Face `f`'s uses when it has one loop.
    pub fn lone_loop(&self, f: FaceId) -> Option<&[(EdgeId, bool)]> {
        let (l, n) = self.face_loops[f.index()];
        let at = if l == 0 { 0 } else { self.loops[l as usize - 1].1 };
        (n == 1).then(|| &self.uses[at as usize..self.loops[l as usize].1 as usize])
    }

    pub fn into_body(self) -> Body {
        let mut body = Body::new();
        body.vertices.reserve_exact(self.vertices.len());
        body.edges.reserve_exact(self.edges.len());
        body.faces.reserve_exact(self.faces.len());
        body.loops.reserve_exact(self.loops.len());
        body.coedges.reserve_exact(self.uses.len());
        let shell = body.add_shell();
        for (p, name) in self.vertices {
            body.add_vertex(p, name);
        }
        for (curve, range, start, end, name) in self.edges {
            body.add_edge(curve, range, start, end, name);
        }
        for (surface, same_sense, name) in self.faces {
            body.add_face(shell, surface, same_sense, name);
        }
        let mut at = 0;
        for (f, end) in self.loops {
            body.add_loop(f, &self.uses[at..end as usize]);
            at = end as usize;
        }
        body
    }
}

#[cfg(test)]
mod append_tests {
    use super::*;

    /// A body taken into another brings its tolerant vertices' bound: every vertex stays within
    /// `vertex_tol` (what point_in_face looks as far as).
    #[test]
    fn appending_keeps_the_vertex_tolerance_bound() {
        let mut a = Body::new();
        a.add_vertex(Point3::ORIGIN, Name::feature(1));
        let mut b = Body::new();
        b.add_tolerant_vertex(Point3::new(1.0, 0.0, 0.0), 0.02, Name::feature(2));
        a.append(&b);
        assert!(
            a.vertices.iter().all(|v| v.tol <= a.vertex_tol()),
            "{}",
            a.vertex_tol()
        );
        assert!(a.vertex_tol() >= 0.02);
    }
}
