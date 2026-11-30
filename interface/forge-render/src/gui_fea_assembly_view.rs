//! Instance-aware assembly inspection. Local S3 connectivity is shared; only the
//! active occurrence's visible triangle blocks are transformed into screen space.
use super::{
    gui_fea::Session,
    gui_fea_view::{
        Action, BACKGROUND, SELECTION, Scan, View, control, note, raster_size, rim_membership,
        visible_samples,
    },
};
#[path = "gui_fea_solid_assembly.rs"]
pub(super) mod solids;

use egui::{Color32, ColorImage, Pos2, Rect, Sense, Stroke, Ui, Vec2};
#[cfg(target_arch = "wasm32")]
use forge_agent::json::Json;
use forge_fea_lang::{AssemblyPreview, PlacedSheet, Preview};
use forge_math::{Frame, Point3};
use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{Arc, Weak},
};

// Sheets generally occupy a two-dimensional domain, including when folded.
const LEAF_TARGET: usize = 8;

// Check time between small resumable batches, without reading the clock per
// triangle or pixel. The count also bounds work on hosts with a coarse clock.
fn work_slice(mut now: impl FnMut() -> f64, mut batch: impl FnMut() -> bool) -> bool {
    let deadline = now() + 8.;
    for _ in 0..256 {
        if batch() {
            return true;
        }
        if now() >= deadline {
            break;
        }
    }
    false
}

#[derive(Clone, Copy)]
struct Bounds {
    lo: [f64; 3],
    hi: [f64; 3],
}
impl Default for Bounds {
    fn default() -> Self {
        Self {
            lo: [f64::INFINITY; 3],
            hi: [f64::NEG_INFINITY; 3],
        }
    }
}
impl Bounds {
    fn add(&mut self, p: [f64; 3]) {
        for (k, &v) in p.iter().enumerate() {
            self.lo[k] = self.lo[k].min(v);
            self.hi[k] = self.hi[k].max(v);
        }
    }
    fn include(&mut self, b: Self) {
        self.add(b.lo);
        self.add(b.hi);
    }
    fn tight_projection(self, frame: Frame, view: View) -> Self {
        let mut b = Self::default();
        for x in [self.lo[0], self.hi[0]] {
            for y in [self.lo[1], self.hi[1]] {
                for z in [self.lo[2], self.hi[2]] {
                    b.add(view.project(frame.point_to_world(Point3::new(x, y, z))));
                }
            }
        }
        b
    }
    fn for_culling(self, frame: Frame, mut b: Self) -> Self {
        // Outward allowance for the rounded rigid transform and view projection.
        // These bounds can remove work; the final pick uses the actual triangles.
        let scale = self
            .lo
            .iter()
            .chain(&self.hi)
            .chain(&b.lo)
            .chain(&b.hi)
            .fold(frame.origin.to_vec().abs_max().max(1.), |s, n| s.max(n.abs()));
        let pad = 64. * f64::EPSILON * scale;
        for k in 0..3 {
            b.lo[k] -= pad;
            b.hi[k] += pad;
        }
        b
    }
    fn midpoint(self) -> [f64; 3] {
        std::array::from_fn(|k| self.lo[k] * 0.5 + self.hi[k] * 0.5)
    }
    fn center(self) -> [f64; 2] {
        [
            self.lo[0] + 0.5 * (self.hi[0] - self.lo[0]),
            self.lo[1] + 0.5 * (self.hi[1] - self.lo[1]),
        ]
    }
    fn scale(self, size: [usize; 2]) -> f64 {
        0.92 * (size[0] as f64 / (self.hi[0] - self.lo[0]).max(1e-12))
            .min(size[1] as f64 / (self.hi[1] - self.lo[1]).max(1e-12))
    }
}

#[derive(Default)]
struct DefinitionBounds {
    source: Weak<Preview>,
    bounds: Bounds,
    next_triangle: usize,
    next_node: usize,
    partition: Option<Partition>,
    tree: Vec<TriangleNode>,
}

#[derive(Default)]
struct TriangleNode {
    bounds: Bounds,
    centers: Bounds,
    depth: u32,
    // The root is node zero, so zero is also available as the absent-child sentinel.
    children: [usize; 8],
    elements: Vec<u32>,
}

struct Partition {
    elements: Vec<u32>,
    cursor: usize,
    middle: [f64; 3],
}

// The spatial index and depth buffer operate on displayed facets. A volume
// face retains its incident Tet10 in the solid document for picking.
trait Surface {
    fn points(&self) -> &[Point3];
    fn triangles(&self) -> &[[u32; 3]];
}
impl Surface for forge_fea_lang::ShellMesh {
    fn points(&self) -> &[Point3] {
        &self.points
    }
    fn triangles(&self) -> &[[u32; 3]] {
        &self.triangles
    }
}
trait InstanceGeometry {
    type Surface: Surface;
    fn instances(&self) -> &[PlacedSheet];
    fn definition_count(&self) -> usize;
    fn surface(&self, id: usize) -> &Self::Surface;
    fn quality(&self, definition: usize, facet: usize) -> f64;
}
impl InstanceGeometry for AssemblyPreview {
    type Surface = forge_fea_lang::ShellMesh;
    fn instances(&self) -> &[PlacedSheet] {
        &self.occurrences
    }
    fn definition_count(&self) -> usize {
        self.definitions.len()
    }
    fn surface(&self, id: usize) -> &Self::Surface {
        &self.definitions[id].preview.mesh
    }
    fn quality(&self, id: usize, facet: usize) -> f64 {
        self.definitions[id].preview.qualities[facet]
    }
}

fn triangle_bounds(mesh: &impl Surface, element: usize) -> Bounds {
    let mut b = Bounds::default();
    for n in mesh.triangles()[element] {
        let p = mesh.points()[n as usize];
        b.add([p.x, p.y, p.z]);
    }
    b
}

impl TriangleNode {
    fn insert(&mut self, element: u32, bounds: Bounds, center: [f64; 3]) {
        self.bounds.include(bounds);
        self.centers.add(center);
        self.elements.push(element);
    }
}

impl DefinitionBounds {
    fn build_batch(&mut self, mesh: &impl Surface, budget: &mut usize) -> bool {
        if self.tree.is_empty() {
            self.tree.push(TriangleNode::default());
        }
        let end = (self.next_triangle + *budget).min(mesh.triangles().len());
        for element in self.next_triangle..end {
            let b = triangle_bounds(mesh, element);
            self.tree[0].insert(element as u32, b, b.midpoint());
        }
        *budget -= end - self.next_triangle;
        self.next_triangle = end;
        if end != mesh.triangles().len() {
            return false;
        }
        self.bounds = self.tree[0].bounds;

        // Each oversized leaf uses its own center extent. A cluster much smaller than
        // the overall sheet can therefore branch on the next level. The centers decide
        // membership only; whole triangle bounds enclose every child for rendering.
        while self.next_node < self.tree.len() && *budget > 0 {
            let node = &mut self.tree[self.next_node];
            let depth = node.depth;
            if self.partition.is_none() {
                *budget -= 1;
                if node.elements.len() <= LEAF_TARGET || node.centers.lo == node.centers.hi {
                    self.next_node += 1;
                    continue;
                }
                let mut middle = node.centers.midpoint();
                // If there is no representable interior midpoint, split equal-to-lo
                // from greater-than-lo so that a nonconstant axis still makes progress.
                for (k, value) in middle.iter_mut().enumerate() {
                    if *value >= node.centers.hi[k] {
                        *value = node.centers.lo[k];
                    }
                }
                self.partition = Some(Partition {
                    elements: std::mem::take(&mut node.elements),
                    cursor: 0,
                    middle,
                });
            }
            let split = self.partition.as_mut().unwrap();
            let stop = (split.cursor + *budget).min(split.elements.len());
            for pos in split.cursor..stop {
                let element = split.elements[pos];
                let b = triangle_bounds(mesh, element as usize);
                let center = b.midpoint();
                // Extreme geometric spacing can peel off a single outlier at
                // each level. Bound such paths with balanced stable-ID-list halves.
                let octant = if depth >= 32 {
                    usize::from(pos >= split.elements.len() / 2)
                } else {
                    (0..3).fold(0, |octant, k| {
                        octant | (usize::from(center[k] > split.middle[k]) << k)
                    })
                };
                let mut child = self.tree[self.next_node].children[octant];
                if child == 0 {
                    child = self.tree.len();
                    self.tree.push(TriangleNode {
                        depth: depth + 1,
                        ..Default::default()
                    });
                    self.tree[self.next_node].children[octant] = child;
                }
                self.tree[child].insert(element, b, center);
            }
            *budget -= stop - split.cursor;
            split.cursor = stop;
            if stop == split.elements.len() {
                self.partition = None;
                self.next_node += 1;
            }
        }
        self.next_node == self.tree.len()
    }
}

#[derive(Default)]
struct Cell {
    bounds: Bounds,
    members: Vec<usize>,
}
#[derive(Default)]
struct Index {
    frames: usize,
    definitions: Vec<DefinitionBounds>,
    next_def: usize,
    bins: std::collections::BTreeMap<[u8; 2], usize>,
    cells: Vec<Cell>,
    indexed: usize,
    highest_lower: std::collections::BTreeMap<PoseKey, f64>,
    hidden_in_stack: usize,
    placed: Vec<Bounds>,
    bounds: Bounds,
}
impl Index {
    fn reset(&mut self, s: &AssemblyPreview) {
        // A pose-only revision reuses its already indexed mesh definitions.
        let mut old: std::collections::BTreeMap<_, _> = std::mem::take(&mut self.definitions)
            .into_iter()
            .map(|entry| (entry.source.as_ptr() as usize, entry))
            .collect();
        self.definitions = s
            .definitions
            .iter()
            .map(|d| {
                old.remove(&(Arc::as_ptr(&d.preview) as usize))
                    .unwrap_or_else(|| DefinitionBounds {
                        source: Arc::downgrade(&d.preview),
                        ..Default::default()
                    })
            })
            .collect();
        self.next_def = 0;
        self.reset_poses();
    }
    fn reset_poses(&mut self) {
        self.frames = 0;
        self.placed.clear();
        self.bins.clear();
        self.cells.clear();
        self.indexed = 0;
        self.highest_lower.clear();
        self.hidden_in_stack = 0;
        self.bounds = Bounds::default();
    }
    fn tick(&mut self, s: &impl InstanceGeometry, view: View) -> bool {
        if self.next_def == s.definition_count() && self.indexed == s.instances().len() {
            return true;
        }
        self.frames += 1;
        work_slice(crate::viewer::now_ms, || self.index_batch(s, view))
    }
    fn index_batch(&mut self, s: &impl InstanceGeometry, view: View) -> bool {
        let mut budget = 1024usize;
        while self.next_def < s.definition_count() && budget > 0 {
            let mesh = s.surface(self.next_def);
            let index = &mut self.definitions[self.next_def];
            if index.build_batch(mesh, &mut budget) {
                self.next_def += 1;
                budget = budget.saturating_sub(1);
            }
        }
        if self.next_def < s.definition_count() {
            return false;
        }
        for _ in 0..128 {
            let Some(occ) = s.instances().get(self.placed.len()) else {
                break;
            };
            let local = self.definitions[occ.definition].bounds;
            let tight = local.tight_projection(occ.pose, view);
            // Fit to the actual projected extents. Culling allowances may depend
            // on a large world depth even when the screen coordinates do not.
            self.bounds.include(tight);
            let b = local.for_culling(occ.pose, tight);
            if let Some(key) = footprint(occ, view) {
                self.highest_lower
                    .entry(key)
                    .and_modify(|z| *z = z.max(b.lo[2]))
                    .or_insert(b.lo[2]);
            }
            self.placed.push(b);
        }
        if self.placed.len() != s.instances().len() {
            return false;
        }
        // Group by projected centre, but cull each group by the union of its
        // actual member extents. Large parts crossing bin edges stay visible.
        for (k, &b) in self.placed.iter().enumerate().skip(self.indexed).take(256) {
            self.indexed += 1;
            // Orthographic cardinal views depend on exactly two translation
            // coordinates. The other coordinate affects depth only. Identical
            // definition, rotation and in-plane translation therefore imply
            // identical coverage, including every opening, edge and local cell.
            // Strictly disjoint outward-rounded depth intervals establish a
            // front copy at every sample the back copy could cover.
            if footprint(&s.instances()[k], view).is_some_and(|key| self.highest_lower[&key] > b.hi[2]) {
                self.hidden_in_stack += 1;
                continue;
            }
            let c = b.center();
            let xy = [0, 1].map(|j| {
                ((c[j] - self.bounds.lo[j]) / (self.bounds.hi[j] - self.bounds.lo[j]).max(1e-12) * 64.)
                    .clamp(0., 63.) as u8
            });
            let n = *self.bins.entry(xy).or_insert_with(|| {
                self.cells.push(Cell::default());
                self.cells.len() - 1
            });
            self.cells[n].bounds.include(b);
            self.cells[n].members.push(k);
        }
        self.indexed == self.placed.len()
    }
}

// Identical world placements of the same exact mesh produce identical pixels.
// Solved occurrence order resolves coincident-depth picks, as it does for ties
// between any two local cells. Skipping subsequent identical copies preserves it.
type PoseKey = (usize, [u64; 12]);
fn footprint(occ: &PlacedSheet, view: View) -> Option<PoseKey> {
    let depth = match view {
        View::Xy => 2,
        View::Xz => 1,
        View::Yz => 0,
        View::Iso => return None,
    };
    let mut key = key(occ);
    key.1[depth] = 0;
    Some(key)
}
fn key(occ: &PlacedSheet) -> PoseKey {
    let f = occ.pose;
    let (o, x, y, z) = (f.origin, f.x().get(), f.y().get(), f.z().get());
    (
        occ.definition,
        [o.x, o.y, o.z, x.x, x.y, x.z, y.x, y.y, y.z, z.x, z.y, z.z]
            .map(|v| if v == 0. { 0 } else { v.to_bits() }),
    )
}

// Zero is background. The two 32-bit halves identify an occurrence and its
// one-based local S3 ID; no expanded global element array is allocated.
fn element_id(occ: usize, local: usize) -> u64 {
    ((occ as u64) << 32) | (local as u64 + 1)
}
fn decode(id: u64) -> (usize, usize) {
    ((id >> 32) as usize, id as u32 as usize)
}

#[derive(Clone, Copy)]
struct Camera {
    size: [usize; 2],
    center: [f64; 2],
    scale: f64,
}
impl Camera {
    fn pixel(self, p: [f64; 3]) -> [f64; 3] {
        [
            (p[0] - self.center[0]) * self.scale + self.size[0] as f64 / 2.,
            (self.center[1] - p[1]) * self.scale + self.size[1] as f64 / 2.,
            p[2],
        ]
    }
    fn screen(self, p: [f64; 3], rect: Rect) -> Pos2 {
        let q = self.pixel(p);
        Pos2::new(
            rect.left() + q[0] as f32 * rect.width() / self.size[0] as f32,
            rect.top() + q[1] as f32 * rect.height() / self.size[1] as f32,
        )
    }
    fn window(self, b: Bounds) -> Option<[usize; 4]> {
        let p = self.pixel([b.lo[0], b.hi[1], 0.]);
        let q = self.pixel([b.hi[0], b.lo[1], 0.]);
        let x = (p[0] - 0.5).ceil().max(0.);
        let y = (p[1] - 0.5).ceil().max(0.);
        let r = (q[0] - 0.5).floor().min(self.size[0] as f64 - 1.);
        let t = (q[1] - 0.5).floor().min(self.size[1] as f64 - 1.);
        (x <= r && y <= t).then_some([x as usize, y as usize, r as usize, t as usize])
    }
}

struct Picture {
    frames: usize,
    camera: Camera,
    depth: Vec<f64>,
    ids: Vec<u64>,
    image: Option<ColorImage>,
    texture: Option<egui::TextureHandle>,
    processed: usize,
    started: bool,
    cell: usize,
    member: usize,
    cell_active: bool,
    inspected: usize,
    nodes_to_visit: Vec<usize>,
    leaf: usize,
    leaf_offset: usize,
    scan: Option<Scan>,
    active: bool,
    poses: BTreeSet<(usize, [u64; 12])>,
    candidates: usize,
    projected: usize,
    samples: Vec<(usize, u64)>,
}
impl Picture {
    fn new(camera: Camera) -> Self {
        let size = camera.size;
        let n = size[0] * size[1];
        Self {
            frames: 0,
            camera,
            depth: vec![f64::NEG_INFINITY; n],
            ids: vec![0; n],
            image: Some(ColorImage::filled(size, BACKGROUND)),
            texture: None,
            processed: 0,
            started: false,
            cell: 0,
            member: 0,
            cell_active: false,
            inspected: 0,
            nodes_to_visit: Vec::new(),
            leaf: 0,
            leaf_offset: 0,
            scan: None,
            active: false,
            poses: BTreeSet::new(),
            candidates: 0,
            projected: 0,
            samples: vec![],
        }
    }
    fn visible(&self, b: Bounds) -> bool {
        let Some([x, y, r, t]) = self.camera.window(b) else {
            return false;
        };
        // If the whole small footprint already lies strictly in front of this
        // bounding box, even its nearest triangle cannot change a colour or ID.
        let area = (r - x + 1) * (t - y + 1);
        area > 128
            || (y..=t).any(|row| {
                self.depth[row * self.camera.size[0] + x..=row * self.camera.size[0] + r]
                    .iter()
                    .any(|&z| z <= b.hi[2])
            })
    }
    fn draw(&mut self, ctx: &egui::Context, s: &impl InstanceGeometry, index: &Index, view: View) {
        if self.texture.is_some() {
            return;
        }
        self.frames += 1;
        if !self.started {
            self.processed = index.hidden_in_stack;
            self.started = true;
        }
        if work_slice(crate::viewer::now_ms, || self.draw_batch(s, index, view)) {
            self.samples = visible_samples(self.camera.size, &self.ids);
            self.texture = Some(ctx.load_texture(
                "Assembly mesh elements",
                self.image.take().unwrap(),
                egui::TextureOptions::NEAREST,
            ));
            self.depth = vec![];
            self.poses.clear();
        } else {
            ctx.request_repaint();
        }
    }
    fn draw_batch(&mut self, s: &impl InstanceGeometry, index: &Index, view: View) -> bool {
        let mut budget = 32_768usize;
        while self.cell < index.cells.len() && budget > 0 {
            let cell = &index.cells[self.cell];
            if self.member == cell.members.len() {
                self.cell += 1;
                self.member = 0;
                self.cell_active = false;
                continue;
            }
            if !self.cell_active {
                budget = budget.saturating_sub(160);
                if !self.visible(cell.bounds) {
                    self.processed += cell.members.len();
                    self.cell += 1;
                    continue;
                }
                self.cell_active = true;
            }
            let occurrence = cell.members[self.member];
            let occ = &s.instances()[occurrence];
            let def = s.surface(occ.definition);
            if !self.active {
                budget = budget.saturating_sub(160);
                self.inspected += 1;
                if !self.visible(index.placed[occurrence]) || !self.poses.insert(key(occ)) {
                    self.processed += 1;
                    self.member += 1;
                    continue;
                }
                self.candidates += 1;
                self.active = true;
                self.nodes_to_visit.clear();
                self.nodes_to_visit.push(0);
                self.leaf = 0;
                self.leaf_offset = index.definitions[occ.definition].tree[0].elements.len();
            }
            let tree = &index.definitions[occ.definition].tree;
            if self.leaf_offset == tree[self.leaf].elements.len() {
                let Some(node_id) = self.nodes_to_visit.pop() else {
                    self.active = false;
                    self.processed += 1;
                    self.member += 1;
                    continue;
                };
                budget = budget.saturating_sub(210);
                let node = &tree[node_id];
                // The occurrence test already accepted the root's enclosing bounds.
                if node_id != 0 {
                    let tight = node.bounds.tight_projection(occ.pose, view);
                    if !self.visible(node.bounds.for_culling(occ.pose, tight)) {
                        continue;
                    }
                }
                if node.elements.is_empty() {
                    self.nodes_to_visit
                        .extend(node.children.iter().rev().copied().filter(|&child| child != 0));
                    continue;
                }
                self.leaf = node_id;
                self.leaf_offset = 0;
            }
            let element = tree[self.leaf].elements[self.leaf_offset] as usize;
            if self.scan.is_none() {
                budget = budget.saturating_sub(48);
                let tri = def.triangles()[element].map(|n| {
                    self.camera
                        .pixel(view.project(occ.pose.point_to_world(def.points()[n as usize])))
                });
                self.projected += 1;
                self.scan = Scan::new(tri, self.camera.size, s.quality(occ.definition, element));
                if self.scan.is_none() {
                    self.leaf_offset += 1;
                    continue;
                }
            }
            if self.scan.as_mut().unwrap().paint(
                &mut self.depth,
                &mut self.ids,
                self.image.as_mut().unwrap(),
                element_id(occurrence, element),
                &mut budget,
            ) {
                self.leaf_offset += 1;
                self.scan = None;
            }
        }
        self.processed == s.instances().len()
    }
    fn pick(&self, p: Pos2, r: Rect) -> Option<u64> {
        if self.texture.is_none() || !r.contains(p) {
            return None;
        }
        let [w, h] = self.camera.size;
        let x = ((p.x - r.left()) / r.width() * w as f32) as usize;
        let y = ((p.y - r.top()) / r.height() * h as f32) as usize;
        let id = self.ids[y.min(h - 1) * w + x.min(w - 1)];
        (id > 0).then_some(id)
    }
    fn sample(&self, avoid: Option<u64>) -> Option<(usize, u64)> {
        self.samples
            .iter()
            .find(|(_, id)| Some(*id) != avoid)
            .or(self.samples.first())
            .copied()
    }
}

struct FramedOccurrence {
    assembly: PathBuf,
    name: String,
    study: PathBuf,
    part: PathBuf,
    raster_size: [usize; 2],
}

#[derive(Default)]
pub(super) struct Inspector {
    revision: Option<u64>,
    ready: bool,
    index: Index,
    picture: Option<Picture>,
    view: View,
    center: Option<[f64; 2]>,
    zoom: f64,
    selected: Option<u64>,
    rims: Vec<String>,
    query: String,
    query_error: Option<String>,
    framed: Option<FramedOccurrence>,
    drag_origin: Option<Pos2>,
    /// Fit Assembly asked for the whole extent; until then the view opens on the first
    /// occurrence (STANDARD rule 0.3: frame the subject, not four specks in an empty view).
    whole: bool,
}
impl Inspector {
    fn sync(&mut self, rev: u64, s: Option<&AssemblyPreview>) {
        if self.revision == Some(rev) && s.is_some() == self.ready {
            return;
        }
        self.revision = Some(rev);
        self.ready = s.is_some();
        self.picture = None;
        self.selected = None;
        self.rims.clear();
        self.center = None;
        self.zoom = 1.;
        self.whole = false;
        self.drag_origin = None;
        self.query_error = None;
        if let Some(s) = s {
            self.index.reset(s);
        } else {
            self.index.reset_poses();
        }
    }
    fn frame_bounds(&mut self, occurrence: &PlacedSheet, size: [usize; 2]) {
        let b = self.index.definitions[occurrence.definition]
            .bounds
            .tight_projection(occurrence.pose, self.view);
        self.center = Some(b.center());
        self.zoom = b.scale(size) / self.index.bounds.scale(size);
    }

    fn frame(&mut self, scene: &AssemblyPreview, occurrence: &PlacedSheet, size: [usize; 2]) {
        self.frame_bounds(occurrence, size);
        let definition = &scene.definitions[occurrence.definition];
        self.framed = Some(FramedOccurrence {
            assembly: scene.assembly.clone(),
            name: occurrence.name.clone(),
            study: definition.study.clone(),
            part: definition.preview.part.clone(),
            raster_size: size,
        });
        self.query_error = None;
    }

    // Re-resolve the named occurrence on the new scene before drawing its first
    // image. Element IDs and pick buffers belong to the previous mesh revision.
    fn restore_frame(&mut self, scene: &AssemblyPreview, size: [usize; 2]) {
        let Some(framed) = &mut self.framed else {
            return;
        };
        if self.center.is_some() && framed.raster_size == size {
            return;
        }
        let occurrence = scene.occurrences.iter().find(|o| o.name == framed.name);
        if let Some(o) = occurrence
            && framed.assembly == scene.assembly
            && framed.study == scene.definitions[o.definition].study
            && framed.part == scene.definitions[o.definition].preview.part
        {
            framed.raster_size = size;
            self.frame_bounds(o, size);
        } else {
            self.framed = None;
        }
    }

    fn select(&mut self, id: Option<u64>, s: &AssemblyPreview) {
        self.selected = id;
        self.rims.clear();
        if let Some(id) = id {
            let (i, n) = decode(id);
            let occ = &s.occurrences[i];
            let p = &s.definitions[occ.definition].preview;
            self.query = occ.name.clone();
            self.query_error = None;
            self.rims = rim_membership(&p.mesh.sets, p.mesh.loops, p.mesh.triangles[n - 1]);
        }
    }
}

const VIEWS: [(&str, &str, View); 4] = [
    ("iso", "Iso", View::Iso),
    ("xy", "XY", View::Xy),
    ("xz", "XZ", View::Xz),
    ("yz", "YZ", View::Yz),
];

fn triangle(s: &AssemblyPreview, id: u64) -> [Point3; 3] {
    let (i, n) = decode(id);
    let occ = &s.occurrences[i];
    let mesh = &s.definitions[occ.definition].preview.mesh;
    mesh.triangles[n - 1].map(|node| occ.pose.point_to_world(mesh.points[node as usize]))
}
fn centroid(t: [Point3; 3]) -> [f64; 3] {
    [0, 1, 2].map(|k| t.iter().map(|p| p[k]).sum::<f64>() / 3.)
}

pub(super) fn show(
    ui: &mut Ui,
    rect: Rect,
    session: &mut Session,
    places: &mut Vec<(String, Rect)>,
) -> Option<Action> {
    if rect.width() < 10. || rect.height() < 10. {
        return None;
    }
    let status = session.status().to_owned();
    let saving = session.saving();
    let s = session
        .assembly_preview
        .as_ref()
        .filter(|_| !session.pending && session.error.is_none());
    let i = &mut session.assembly_inspector;
    i.sync(session.revision, s);
    let (canvas, panel) = if rect.width() < 480. {
        let y = rect.top() + rect.height() * 0.48;
        (
            Rect::from_min_max(rect.min, Pos2::new(rect.right(), y)),
            Rect::from_min_max(Pos2::new(rect.left(), y + 6.), rect.max),
        )
    } else {
        let x = rect.right() - super::gui_fea_view::PANEL_W;
        (
            Rect::from_min_max(rect.min, Pos2::new(x, rect.bottom())),
            Rect::from_min_max(Pos2::new(x + 6., rect.top() + 6.), rect.max - Vec2::splat(6.)),
        )
    };
    ui.painter().rect_filled(rect, 0., ui.visuals().panel_fill);
    let paint = ui.painter().with_clip_rect(canvas);
    paint.rect_filled(canvas, 0., BACKGROUND);
    note(places, "mesh", canvas);
    let response = ui.interact(
        canvas,
        ui.scope_id().with("FE assembly mesh"),
        Sense::click_and_drag(),
    );
    let size = raster_size(canvas, ui.input(|i| i.max_texture_side));
    let mut old = (i.view, i.center, i.zoom);
    let mut message = None;
    if let Some(s) = s {
        if s.occurrences.is_empty() {
            i.framed = None;
            message = Some("No assigned physical sheet occurrences".into());
        } else if !i.index.tick(s, i.view) {
            message = Some(format!(
                "Indexing mesh placements · {} / {}",
                i.index.placed.len(),
                s.occurrences.len()
            ));
            ui.ctx().request_repaint();
        } else {
            i.restore_frame(s, size);
            if i.center.is_none()
                && i.framed.is_none()
                && !i.whole
                && let Some(first) = s.occurrences.first()
            {
                i.frame_bounds(first, size);
            }
            old = (i.view, i.center, i.zoom);
            let camera = Camera {
                size,
                center: i.center.unwrap_or_else(|| i.index.bounds.center()),
                scale: i.index.bounds.scale(size) * i.zoom,
            };
            if i.picture.as_ref().is_none_or(|p| {
                p.camera.size != size || p.camera.center != camera.center || p.camera.scale != camera.scale
            }) {
                i.picture = Some(Picture::new(camera));
            }
            let pic = i.picture.as_mut().unwrap();
            pic.draw(ui.ctx(), s, &i.index, i.view);
            if response.drag_started() {
                i.drag_origin = ui.input(|q| q.pointer.press_origin());
            }
            let drag = i
                .drag_origin
                .zip(
                    response
                        .interact_pointer_pos()
                        .or_else(|| ui.input(|q| q.pointer.latest_pos())),
                )
                .map_or(Vec2::ZERO, |(a, b)| b - a);
            let image_rect = canvas.translate(drag);
            let mut selection = None;
            if let Some(texture) = &pic.texture {
                paint.image(
                    texture.id(),
                    image_rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                    Color32::WHITE,
                );
                // what the view leaves out says so (STANDARD §7)
                if s.unassigned + s.reference > 0 {
                    let mut left_out = format!("Unassigned parts aren't drawn ({})", s.unassigned);
                    if s.reference > 0 {
                        left_out.push_str(&format!(" · nor reference parts ({})", s.reference));
                    }
                    paint.text(
                        canvas.left_top() + Vec2::new(12., 10.),
                        egui::Align2::LEFT_TOP,
                        left_out,
                        crate::shell::theme::small(),
                        Color32::from_gray(200),
                    );
                }
                if response.clicked()
                    && let Some(pos) = response.interact_pointer_pos()
                {
                    selection = Some(pic.pick(pos, canvas));
                }
                if let Some((at, _)) = pic.sample(selection.unwrap_or(i.selected)) {
                    let p = Pos2::new(
                        canvas.left()
                            + (at % size[0]) as f32 * canvas.width() / size[0] as f32
                            + 0.5 * canvas.width() / size[0] as f32,
                        canvas.top() + ((at / size[0]) as f32 + 0.5) * canvas.height() / size[1] as f32,
                    );
                    note(places, "sample", Rect::from_center_size(p, Vec2::splat(2.)));
                } else {
                    message = Some("No visible element area · Fit or change view".into());
                }
                if let Some(id) = i.selected {
                    let pts = triangle(s, id).map(|p| camera.screen(i.view.project(p), image_rect));
                    for k in 0..3 {
                        paint.line_segment([pts[k], pts[(k + 1) % 3]], Stroke::new(2.5, SELECTION));
                    }
                }
            } else {
                message = Some(format!(
                    "Drawing mesh · {} / {} occurrences",
                    pic.processed,
                    s.occurrences.len()
                ));
            }
            if response.drag_stopped() {
                i.framed = None;
                i.drag_origin = None;
                i.center = Some([
                    camera.center[0] - f64::from(drag.x / canvas.width()) * size[0] as f64 / camera.scale,
                    camera.center[1] + f64::from(drag.y / canvas.height()) * size[1] as f64 / camera.scale,
                ]);
            }
            if let Some(id) = selection {
                i.select(id, s);
                ui.ctx().request_repaint();
            }
        }
    } else {
        message = Some(
            if session.pending {
                "Preparing assembly meshes…"
            } else {
                "Assembly mesh unavailable"
            }
            .into(),
        );
    }
    if let Some(msg) = message {
        paint.text(
            canvas.center(),
            egui::Align2::CENTER_CENTER,
            msg,
            egui::FontId::proportional(14.),
            Color32::WHITE,
        );
    }
    let mut action = None;
    ui.scope_builder(
        egui::UiBuilder::new()
            .id_salt("FE assembly controls")
            .max_rect(panel)
            .layout(egui::Layout::top_down(egui::Align::Min)),
        |ui| {
            ui.set_clip_rect(panel);
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.heading("Assembly mesh");
                if let Some(s) = s {
                    ui.label("Assigned geometry only. Seam and static-case checks run on deck export.");
                    let plural =
                        |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
                    ui.label(format!(
                        "{} · {}",
                        plural(s.occurrences.len(), "occurrence", "occurrences"),
                        plural(s.definitions.len(), "mesh definition", "mesh definitions")
                    ));
                    if s.unassigned + s.reference + s.suppressed > 0 {
                        ui.label(format!(
                            "Excluded · {} unassigned, {} reference, {} suppressed",
                            s.unassigned, s.reference, s.suppressed
                        ));
                    }
                    if !session.assembly_issues.is_empty() {
                        ui.collapsing("Mesh quality issues", |ui| {
                            let issues = &session.assembly_issues;
                            if issues.len() <= 8 {
                                for issue in issues {
                                    ui.label(issue);
                                }
                            } else {
                                let row = ui.text_style_height(&egui::TextStyle::Body);
                                egui::ScrollArea::both()
                                    .id_salt("assembly quality issues")
                                    .max_height(8. * (row + ui.spacing().item_spacing.y))
                                    .show_rows(ui, row, issues.len(), |ui, visible| {
                                        for issue in &issues[visible] {
                                            ui.add(egui::Label::new(issue).extend()).on_hover_text(issue);
                                        }
                                    });
                            }
                        });
                    }
                    ui.horizontal_wrapped(|ui| {
                        for (key, label, view) in VIEWS {
                            if super::gui_fea_view::toggle(ui, places, key, label, i.view == view)
                                && i.view != view
                            {
                                i.view = view;
                                i.index.reset_poses();
                                i.zoom = 1.;
                                i.center = None;
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        if control(ui, places, "out", "−", i.zoom > 0.125) {
                            i.framed = None;
                            i.zoom = (i.zoom / 1.6).max(0.125);
                        }
                        if control(ui, places, "in", "+", i.zoom < 1e9) {
                            i.framed = None;
                            i.zoom = (i.zoom * 1.6).min(1e9);
                        }
                        if control(ui, places, "fit", "Fit assembly", true) {
                            i.framed = None;
                            i.center = None;
                            i.zoom = 1.;
                            i.whole = true;
                        }
                    });
                    super::gui_fea_view::caption(ui, "Click to inspect · Drag to pan");
                    ui.separator();
                    ui.label("Occurrence path");
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut i.query)
                            .desired_width(195.)
                            .hint_text(s.occurrences.first().map_or("", |o| o.name.as_str())),
                    );
                    note(places, "occurrence", r.rect);
                    let indexed = i.index.placed.len() == s.occurrences.len();
                    let typed = !i.query.trim().is_empty();
                    if control(ui, places, "frame", "Frame occurrence", typed && indexed) {
                        match s.occurrences.iter().find(|o| o.name == i.query.trim()) {
                            Some(o) => i.frame(s, o, size),
                            None => i.query_error = Some(format!("Unknown occurrence {}", i.query)),
                        }
                    }
                    if !indexed {
                        super::gui_fea_view::caption(
                            ui,
                            "Frame is available once every occurrence is placed",
                        );
                    } else if !typed {
                        super::gui_fea_view::caption(
                            ui,
                            "Type an occurrence path, as in the hint, to frame it",
                        );
                    }
                    if let Some(e) = &i.query_error {
                        ui.colored_label(ui.visuals().error_fg_color, e);
                    }
                    if let Some(id) = i.selected {
                        let (k, n) = decode(id);
                        let occ = &s.occurrences[k];
                        let d = &s.definitions[occ.definition];
                        ui.separator();
                        let row = ui.strong(format!("{} · S3 {n}", occ.name));
                        note(places, "selected", row.rect);
                        ui.label(format!("Definition {}", d.label));
                        ui.label(format!("Quality {:.4}", d.preview.qualities[n - 1]));
                        if let Some(p) = d.preview.patches.iter().find(|p| p.elements.contains(&(n - 1))) {
                            ui.label(format!("{} {}", if p.bend { "Bend" } else { "Wall" }, p.feature));
                        }
                        let tri = triangle(s, id);
                        let [x, y, z] = centroid(tri);
                        ui.label(format!("World centroid ({x:.3}, {y:.3}, {z:.3}) mm"));
                        ui.label(format!(
                            "Edges {:.3}, {:.3}, {:.3} mm",
                            tri[0].distance(tri[1]),
                            tri[1].distance(tri[2]),
                            tri[2].distance(tri[0])
                        ));
                        ui.label(if i.rims.is_empty() {
                            "Named rims  None".to_string()
                        } else {
                            format!("Named rims  {}", i.rims.join(", "))
                        });
                        if let Some(e) = &d.preview.quality_issue {
                            ui.colored_label(ui.visuals().error_fg_color, e);
                        }
                        if control(ui, places, "open-study", "Open mesh study", true) {
                            action = Some(Action::OpenDocument(d.study.to_string_lossy().into_owned()));
                        }
                        if control(ui, places, "open-cad", "Open source CAD", true) {
                            action = Some(Action::OpenDocument(
                                d.preview.part.to_string_lossy().into_owned(),
                            ));
                        }
                    }
                }
                if control(ui, places, "save", "Save", !saving) {
                    action = Some(Action::Save);
                }
                ui.label(&status);
                if let Some(e) = session.error.as_deref()
                    && !status.contains(e)
                {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
            });
        },
    );
    if old != (i.view, i.center, i.zoom) {
        i.picture = None;
        places.retain(|(k, _)| k != "fea:sample");
        ui.ctx().request_repaint();
    }
    action
}

#[cfg(target_arch = "wasm32")]
fn numbers(v: [f64; 3]) -> Json {
    Json::Arr(v.into_iter().map(Json::Num).collect())
}
#[cfg(target_arch = "wasm32")]
fn axes(p: Frame) -> [Json; 3] {
    let o = p.origin;
    let x = p.x().get();
    let z = p.z().get();
    [
        numbers([o.x, o.y, o.z]),
        numbers([x.x, x.y, x.z]),
        numbers([z.x, z.y, z.z]),
    ]
}
#[cfg(target_arch = "wasm32")]
pub(super) fn ui_state(session: &Session) -> Json {
    let s = session
        .assembly_preview
        .as_ref()
        .filter(|_| !session.pending && session.error.is_none());
    let i = &session.assembly_inspector;
    let valid = s.is_some() && i.revision == Some(session.revision);
    let current = i.picture.as_ref().filter(|_| valid);
    let pic = current.filter(|p| p.texture.is_some());
    let sel = s.zip(i.selected.filter(|_| valid)).map(|(s, id)| {
        let (k, n) = decode(id);
        let o = &s.occurrences[k];
        (s, id, o, &s.definitions[o.definition], n)
    });
    let sample = pic.and_then(|p| p.sample(i.selected)).and_then(|(_, id)| {
        s.map(|s| {
            let (k, n) = decode(id);
            (&s.occurrences[k], n)
        })
    });
    let num = |n: usize| Json::Num(n as f64);
    let mut data = vec![
        (
            "viewport_phase",
            if pic.is_some() {
                "ready"
            } else if current.is_some() {
                "rasterizing"
            } else if valid {
                "indexing"
            } else if session.pending {
                "preparing"
            } else {
                "unavailable"
            }
            .into(),
        ),
        ("index_frames", num(if valid { i.index.frames } else { 0 })),
        (
            "indexed_definitions",
            num(if valid { i.index.next_def } else { 0 }),
        ),
        (
            "placed_occurrences",
            num(if valid { i.index.placed.len() } else { 0 }),
        ),
        (
            "indexed_occurrences",
            num(if valid { i.index.indexed } else { 0 }),
        ),
        ("spatial_cells", num(if valid { i.index.cells.len() } else { 0 })),
        ("raster_frames", num(current.map_or(0, |p| p.frames))),
        ("candidate_occurrences", num(current.map_or(0, |p| p.candidates))),
        ("visited_occurrences", num(current.map_or(0, |p| p.inspected))),
        (
            "stack_culled",
            num(if valid { i.index.hidden_in_stack } else { 0 }),
        ),
        ("processed_occurrences", num(current.map_or(0, |p| p.processed))),
        ("rasterized_elements", num(current.map_or(0, |p| p.projected))),
        ("kind", "assembly".into()),
        ("path", session.path.as_str().into()),
        ("status", session.status().into()),
        ("revision", Json::Num(session.revision as f64)),
        ("pending", session.pending.into()),
        ("dirty", session.dirty().into()),
        ("saving", session.saving().into()),
        ("error", session.error.clone().map_or(Json::Null, Json::Str)),
        ("quality_issue_count", num(session.assembly_issues.len())),
        (
            "quality_issues",
            Json::Arr(
                session
                    .assembly_issues
                    .iter()
                    .take(16)
                    .cloned()
                    .map(Json::Str)
                    .collect(),
            ),
        ),
        ("viewport_ready", pic.is_some().into()),
        // the drawn picture shows the whole assembly (Fit Assembly), not the opening frame
        (
            "whole",
            (i.whole
                && i.center.is_none()
                && pic.is_some_and(|p| p.camera.center == i.index.bounds.center()))
            .into(),
        ),
        ("definitions", s.map_or(Json::Null, |s| num(s.definitions.len()))),
        ("occurrences", s.map_or(Json::Null, |s| num(s.occurrences.len()))),
        (
            "view",
            VIEWS.iter().find(|(_, _, v)| *v == i.view).unwrap().1.into(),
        ),
        (
            "sample_occurrence",
            sample.map_or(Json::Null, |(o, _)| o.name.as_str().into()),
        ),
        ("sample_element", sample.map_or(Json::Null, |(_, n)| num(n))),
        (
            "selected_occurrence",
            sel.map_or(Json::Null, |(_, _, o, _, _)| o.name.as_str().into()),
        ),
        (
            "selected_element",
            sel.map_or(Json::Null, |(_, _, _, _, n)| num(n)),
        ),
        (
            "selected_definition",
            sel.map_or(Json::Null, |(_, _, _, d, _)| d.label.as_str().into()),
        ),
        (
            "quality",
            sel.map_or(Json::Null, |(_, _, _, d, n)| {
                Json::Num(d.preview.qualities[n - 1])
            }),
        ),
        (
            "rims",
            Json::Arr(if valid {
                i.rims.iter().cloned().map(Json::Str).collect()
            } else {
                vec![]
            }),
        ),
        (
            "selected_centroid",
            sel.map_or(Json::Null, |(s, id, _, _, _)| numbers(centroid(triangle(s, id)))),
        ),
        (
            "selected_centroid_exact",
            sel.map_or(Json::Null, |(s, id, _, _, _)| {
                Json::Arr(
                    centroid(triangle(s, id))
                        .into_iter()
                        .map(|x| Json::Str(x.to_string()))
                        .collect(),
                )
            }),
        ),
        (
            "selected_pose",
            sel.map_or(Json::Null, |(_, _, o, _, _)| {
                let [origin, x, z] = axes(o.pose);
                Json::obj(vec![("origin", origin), ("x", x), ("z", z)])
            }),
        ),
        (
            "selected_source",
            sel.map_or(Json::Null, |(_, _, _, d, _)| {
                Json::Str(d.preview.part.display().to_string())
            }),
        ),
        (
            "selected_study",
            sel.map_or(Json::Null, |(_, _, _, d, _)| {
                Json::Str(d.study.display().to_string())
            }),
        ),
    ];
    if let Some(s) = s {
        data.extend([
            ("remeshed", num(s.remeshed)),
            ("reused", num(s.reused)),
            ("placement_incremental", s.placement_incremental.into()),
            (
                "placement_ground_pose_update",
                s.placement_ground_pose_update.into(),
            ),
            ("placement_parts_built", num(s.placement_parts_built)),
            ("placement_partitions_solved", num(s.placement_partitions_solved)),
            ("placement_partitions_reused", num(s.placement_partitions_reused)),
            ("unassigned", num(s.unassigned)),
            ("reference", num(s.reference)),
            ("suppressed", num(s.suppressed)),
        ]);
        let placements = s
            .occurrences
            .iter()
            .take(32)
            .map(|o| {
                let [origin, x, z] = axes(o.pose);
                Json::obj(vec![
                    ("name", o.name.as_str().into()),
                    ("definition", s.definitions[o.definition].label.as_str().into()),
                    ("origin", origin),
                    ("x", x),
                    ("z", z),
                ])
            })
            .collect();
        let defs = s
            .definitions
            .iter()
            .take(512)
            .map(|d| {
                Json::obj(vec![
                    ("label", d.label.as_str().into()),
                    ("part", Json::Str(d.preview.part.display().to_string())),
                    ("study", Json::Str(d.study.display().to_string())),
                    ("elements", num(d.preview.mesh.triangles.len())),
                ])
            })
            .collect();
        data.extend([
            ("placements", Json::Arr(placements)),
            ("definition_list", Json::Arr(defs)),
        ]);
    }
    if let Some(p) = pic {
        let c = p.camera;
        data.extend([
            ("pixels_per_mm", Json::Num(c.scale)),
            ("pixels_per_mm_exact", Json::Str(c.scale.to_string())),
            (
                "center_exact",
                Json::Arr(c.center.into_iter().map(|x| Json::Str(x.to_string())).collect()),
            ),
            ("raster_size", Json::Arr(c.size.into_iter().map(num).collect())),
            ("center", Json::Arr(c.center.into_iter().map(Json::Num).collect())),
        ]);
    }
    Json::obj(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_fea_lang::{AssemblyDefinition, ShellMesh};
    use forge_math::{UnitVec3, Vec3};

    fn square() -> AssemblyPreview {
        let preview = Preview {
            part: "plate.fg".into(),
            sheet: "plate".into(),
            mesh: ShellMesh {
                points: [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)]
                    .map(|(x, y)| Point3::new(x, y, 0.))
                    .to_vec(),
                triangles: vec![[0, 1, 2], [0, 2, 3]],
                sets: vec![("OUTER".into(), vec![0, 1, 2, 3])],
                loops: 1,
                material: [2e5, 0.3, 1.],
            },
            edge_swap_state: None,
            qualities: vec![0.7, 0.7],
            minimum_quality: 0.7,
            worst_element: 1,
            quality_issue: None,
            patches: vec![],
            size_mm: 1.,
            hole_size_mm: 1.,
            hole_feature: None,
            report: String::new(),
            dependencies: Default::default(),
            controls: Vec::new(),
        };
        AssemblyPreview {
            definitions: vec![AssemblyDefinition {
                label: "plate".into(),
                study: "plate-study.fg".into(),
                preview: Arc::new(preview),
            }],
            ..Default::default()
        }
    }
    fn placement(name: &str, pose: Frame) -> PlacedSheet {
        PlacedSheet {
            name: name.into(),
            definition: 0,
            pose,
        }
    }
    fn picture(s: &AssemblyPreview, camera: Camera, view: View) -> Picture {
        let mut index = Index::default();
        index.reset(s);
        while !index.tick(s, view) {}
        let mut pic = Picture::new(camera);
        let ctx = egui::Context::default();
        for _ in 0..512 {
            pic.draw(&ctx, s, &index, view);
            if pic.texture.is_some() {
                return pic;
            }
        }
        panic!("picture did not finish");
    }
    #[test]
    fn elapsed_time_yields_and_the_next_slice_resumes() {
        let mut clock = [0., 2., 8.].into_iter();
        let mut batches = 0;
        let mut batch = || {
            batches += 1;
            batches == 3
        };
        assert!(!work_slice(|| clock.next().unwrap(), &mut batch));
        assert!(work_slice(|| 10., &mut batch));
        assert_eq!(batches, 3);
        let mut capped = 0;
        assert!(!work_slice(
            || 0.,
            || {
                capped += 1;
                false
            }
        ));
        assert_eq!(capped, 256);
    }

    #[test]
    fn framed_occurrence_follows_revisions_and_drops_obsolete_picks() {
        let mut scene = square();
        scene.assembly = "kit.fg".into();
        Arc::make_mut(&mut scene.occurrences).push(placement("front", Frame::WORLD));
        Arc::make_mut(&mut scene.occurrences).push(placement("back", Frame::WORLD));
        let size = [300, 200];
        let mut inspector = Inspector {
            view: View::Xy,
            ..Default::default()
        };
        inspector.sync(1, Some(&scene));
        while !inspector.index.tick(&scene, inspector.view) {}
        inspector.frame(&scene, &scene.occurrences[0], size);
        inspector.select(Some(element_id(0, 0)), &scene);

        inspector.sync(2, None);
        assert!(inspector.selected.is_none());
        Arc::make_mut(&mut scene.occurrences).swap(0, 1);
        Arc::make_mut(&mut scene.occurrences)[1].pose =
            Frame::from_zx(Point3::new(120., -35., 6.), UnitVec3::Z, Vec3::Y).unwrap();
        inspector.sync(2, Some(&scene));
        while !inspector.index.tick(&scene, inspector.view) {}
        inspector.restore_frame(&scene, size);
        assert_eq!(inspector.center, Some([120., -35.]));
        assert!(inspector.zoom > 10.);
        assert!(inspector.selected.is_none());
        inspector.restore_frame(&scene, [100, 400]);
        assert_eq!(inspector.framed.as_ref().unwrap().raster_size, [100, 400]);

        // Reusing the study pathname for another part is a new binding.
        let mut replacement = square().definitions.pop().unwrap();
        Arc::get_mut(&mut replacement.preview).unwrap().part = "replacement.fg".into();
        scene.definitions[0] = replacement;
        inspector.sync(3, Some(&scene));
        while !inspector.index.tick(&scene, inspector.view) {}
        inspector.restore_frame(&scene, size);
        assert!(inspector.framed.is_none());
        assert_eq!(inspector.center, None);
        assert_eq!(inspector.zoom, 1.);
    }

    #[test]
    fn transformed_front_triangle_keeps_occurrence_and_local_id() {
        let mut s = square();
        let front = Frame::from_zx(Point3::new(0., 0., 3.), UnitVec3::Z, Vec3::Y).unwrap();
        s.occurrences = vec![placement("back", Frame::WORLD), placement("front", front)].into();
        let camera = Camera {
            size: [80, 80],
            center: [0., 0.],
            scale: 20.,
        };
        let pic = picture(&s, camera, View::Xy);
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(80.));
        let id = pic.pick(Pos2::new(45., 30.), rect).unwrap();
        assert_eq!(decode(id), (1, 1));
        assert_eq!(centroid(triangle(&s, id))[2], 3.);
        let mut inspector = Inspector::default();
        inspector.select(Some(id), &s);
        assert_eq!(inspector.query, "front");
        assert_eq!(inspector.rims, ["OUTER (edge)"]);
        inspector.sync(2, None);
        assert!(inspector.selected.is_none() && inspector.rims.is_empty());
    }
    #[test]
    fn distinct_poses_and_exact_duplicates_match_unculled_depth_image_in_each_view() {
        let mut s = square();
        // Deliberately interleave distant cells in solver order. Local IDs must
        // remain original when octree traversal visits them in another order.
        let p = Arc::get_mut(&mut s.definitions[0].preview).unwrap();
        let n = 19usize;
        p.mesh.points = (0..=n)
            .flat_map(|row| {
                (0..=n).map(move |col| {
                    Point3::new(
                        col as f64 / n as f64 * 2. - 1.,
                        row as f64 / n as f64 * 2. - 1.,
                        0.,
                    )
                })
            })
            .collect();
        p.mesh.triangles.clear();
        for k in 0..n * n {
            let cell = k * 97 % (n * n);
            let a = (cell / n * (n + 1) + cell % n) as u32;
            let b = a + n as u32 + 1;
            p.mesh.triangles.extend([[a, a + 1, b], [b, a + 1, b + 1]]);
        }
        p.qualities = (0..p.mesh.triangles.len())
            .map(|k| [0.1, 0.4, 0.9][k % 3])
            .collect();
        let pose = Frame::from_zx(
            Point3::new(0.1, 0.35, 0.),
            Vec3::new(0.2, 0.2, 1.).normalize().unwrap(),
            Vec3::X,
        )
        .unwrap();
        s.occurrences = vec![
            placement("base", Frame::WORLD),
            placement("tilted", pose),
            placement("duplicate", pose),
            placement("other", Frame::WORLD.with_origin(Point3::new(-0.2, 0., 0.3))),
        ]
        .into();
        let size = [61, 61];
        for scale in [20., 0.8] {
            let camera = Camera {
                size,
                center: [0., 0.],
                scale,
            };
            for (_, _, view) in VIEWS {
                let mut index = Index::default();
                index.reset(&s);
                while !index.tick(&s, view) {}
                assert!(index.definitions[0].tree.len() > 1);
                let mut got = Picture::new(camera);
                got.processed = index.hidden_in_stack;
                while !got.draw_batch(&s, &index, view) {}
                let mut ids = vec![0; size[0] * size[1]];
                let mut depth = vec![f64::NEG_INFINITY; ids.len()];
                let mut image = ColorImage::filled(size, BACKGROUND);
                for (k, occ) in s.occurrences.iter().enumerate() {
                    let p = &s.definitions[occ.definition].preview;
                    for (j, &tri) in p.mesh.triangles.iter().enumerate() {
                        let t = tri.map(|v| {
                            camera.pixel(view.project(occ.pose.point_to_world(p.mesh.points[v as usize])))
                        });
                        if let Some(mut scan) = Scan::new(t, size, p.qualities[j]) {
                            assert!(scan.paint(
                                &mut depth,
                                &mut ids,
                                &mut image,
                                element_id(k, j),
                                &mut 10000
                            ));
                        }
                    }
                }
                assert_eq!(got.ids, ids);
                assert_eq!(got.image.unwrap().pixels, image.pixels);
                assert!(got.candidates <= 3);
                if scale < 1. && view == View::Xy {
                    assert!(got.projected < s.definitions[0].preview.mesh.triangles.len() / 2);
                    assert!(got.ids.iter().any(|&id| id != 0));
                }
            }
        }
    }
    #[test]
    fn small_and_coextensive_meshes_finish_without_subdivision() {
        let mut s = square();
        let p = Arc::get_mut(&mut s.definitions[0].preview).unwrap();
        let mut small = DefinitionBounds::default();
        assert!(small.build_batch(&p.mesh, &mut 64));
        assert_eq!(small.tree.len(), 1);
        p.mesh.triangles = vec![p.mesh.triangles[0]; 512];
        let mut same = DefinitionBounds::default();
        while !same.build_batch(&p.mesh, &mut 7) {}
        assert_eq!(same.tree.len(), 1);
        assert_eq!(same.tree[0].elements.len(), 512);
    }

    #[test]
    fn local_refinement_in_a_large_span_preserves_pixels_and_prunes_triangles() {
        let mut s = square();
        Arc::make_mut(&mut s.occurrences).push(placement("sheet", Frame::WORLD));
        let p = Arc::get_mut(&mut s.definitions[0].preview).unwrap();
        const N: usize = 128;
        p.mesh.points = (0..=N)
            .flat_map(|row| {
                (0..=N).map(move |col| Point3::new(col as f64 / N as f64, row as f64 / N as f64, 0.))
            })
            .collect();
        p.mesh.triangles.clear();
        for k in 0..N * N {
            let cell = k * 97 % (N * N);
            let a = (cell / N * (N + 1) + cell % N) as u32;
            let b = a + N as u32 + 1;
            p.mesh.triangles.extend([[a, a + 1, b], [b, a + 1, b + 1]]);
        }
        let distant = p.mesh.points.len() as u32;
        p.mesh.points.extend([
            Point3::new(2., 2., 0.),
            Point3::new(10000., 2., 0.),
            Point3::new(10000., 10000., 0.),
        ]);
        p.mesh.triangles.push([distant, distant + 1, distant + 2]);
        p.qualities = (0..p.mesh.triangles.len())
            .map(|n| [0.1, 0.4, 0.9][n % 3])
            .collect();

        let mut index = Index::default();
        index.reset(&s);
        while !index.tick(&s, View::Xy) {}
        assert!(
            index.definitions[0]
                .tree
                .iter()
                .all(|node| node.elements.len() <= LEAF_TARGET)
        );
        let size = [17, 17];
        let camera = Camera {
            size,
            center: [0.32345, 0.6525],
            scale: 0.25,
        };
        let mut got = Picture::new(camera);
        while !got.draw_batch(&s, &index, View::Xy) {}
        assert!(got.projected < 64, "projected {} cells", got.projected);

        let mut ids = vec![0; size[0] * size[1]];
        let mut depth = vec![f64::NEG_INFINITY; ids.len()];
        let mut image = ColorImage::filled(size, BACKGROUND);
        let p = &s.definitions[0].preview;
        for (n, &tri) in p.mesh.triangles.iter().enumerate() {
            let t = tri.map(|v| camera.pixel(View::Xy.project(p.mesh.points[v as usize])));
            if let Some(mut scan) = Scan::new(t, size, p.qualities[n]) {
                assert!(scan.paint(&mut depth, &mut ids, &mut image, element_id(0, n), &mut 10000));
            }
        }
        let center_pick = ids[8 * size[0] + 8];
        assert!(center_pick > 0 && center_pick <= (2 * N * N) as u64);
        assert_eq!(got.ids, ids);
        assert_eq!(got.image.unwrap().pixels, image.pixels);
    }

    #[test]
    fn xy_fit_preserves_pixels_under_a_large_depth_translation() {
        let mut s = square();
        let mut index = Index::default();
        let mut render = |s: &AssemblyPreview| {
            index.reset(s);
            while !index.tick(s, View::Xy) {}
            let size = [80, 80];
            let camera = Camera {
                size,
                center: index.bounds.center(),
                scale: index.bounds.scale(size),
            };
            (camera.scale, picture(s, camera, View::Xy).ids)
        };
        s.occurrences = vec![placement("plate", Frame::WORLD)].into();
        let baseline = render(&s);
        assert!(baseline.1.iter().any(|&id| id != 0));
        Arc::make_mut(&mut s.occurrences)[0].pose = Frame::WORLD.with_origin(Point3::new(0., 0., 1e20));
        assert_eq!(render(&s), baseline);
    }

    #[test]
    fn disjoint_depth_stack_skips_hidden_copies_without_filling_the_hole() {
        let mut s = square();
        let p = Arc::get_mut(&mut s.definitions[0].preview).unwrap();
        let inner: Vec<_> = p
            .mesh
            .points
            .iter()
            .map(|p| Point3::new(p.x * 0.3, p.y * 0.3, 0.))
            .collect();
        p.mesh.points.extend(inner);
        p.mesh.triangles.clear();
        for a in 0..4 {
            let b = (a + 1) % 4;
            p.mesh.triangles.extend([[a, b, b + 4], [a, b + 4, a + 4]]);
        }
        p.mesh.sets.push(("CUT_bore".into(), vec![4, 5, 6, 7]));
        p.mesh.loops = 2;
        p.qualities = vec![0.7; 8];
        s.occurrences = (0..50000)
            .map(|n| {
                placement(
                    &format!("plate_{n}"),
                    Frame::WORLD.with_origin(Point3::new(0., 0., n as f64)),
                )
            })
            .collect::<Vec<_>>()
            .into();
        let camera = Camera {
            size: [80, 80],
            center: [0., 0.],
            scale: 30.,
        };
        let pic = picture(&s, camera, View::Xy);
        assert_eq!(
            (pic.inspected, pic.candidates, pic.projected, pic.processed),
            (1, 1, 8, 50000)
        );
        assert_eq!(pic.ids[40 * 80 + 40], 0);
        assert_eq!(decode(pic.ids[40 * 80 + 61]).0, 49999);
    }

    #[test]
    fn stack_culling_requires_identical_footprints_and_strict_depth_separation() {
        let mut s = square();
        Arc::get_mut(&mut s.definitions[0].preview).unwrap().mesh.points[2].z = 3.;
        s.occurrences = vec![
            placement("base", Frame::WORLD),
            placement("interleaved", Frame::WORLD.with_origin(Point3::new(0., 0., 1.))),
            placement("offset", Frame::WORLD.with_origin(Point3::new(0.01, 0., 100.))),
        ]
        .into();
        let mut index = Index::default();
        index.reset(&s);
        while !index.tick(&s, View::Xy) {}
        assert_eq!(index.hidden_in_stack, 0);
        Arc::make_mut(&mut s.occurrences)[2].pose = Frame::WORLD.with_origin(Point3::new(0., 0., 100.));
        index.reset(&s);
        while !index.tick(&s, View::Xy) {}
        assert_eq!(index.hidden_in_stack, 2);
        index.reset_poses();
        while !index.tick(&s, View::Iso) {}
        assert_eq!(index.hidden_in_stack, 0);
    }
    #[test]
    fn fifty_thousand_occurrences_are_culled_before_mesh_projection() {
        let mut s = square();
        s.occurrences = (0..50000)
            .map(|n| {
                placement(
                    &format!("copy_{n}"),
                    Frame::WORLD.with_origin(Point3::new(3. * n as f64, 0., 0.)),
                )
            })
            .collect::<Vec<_>>()
            .into();
        let camera = Camera {
            size: [64, 64],
            center: [30000., 0.],
            scale: 20.,
        };
        let pic = picture(&s, camera, View::Xy);
        assert_eq!(pic.processed, 50000);
        assert!(pic.inspected < 1000, "{} visited", pic.inspected);
        assert_eq!((pic.candidates, pic.projected), (1, 2));
        assert_eq!(decode(pic.ids[32 * 64 + 32]).0, 10000);
    }
}
