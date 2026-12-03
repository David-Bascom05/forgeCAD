//! Orthographic shell inspection. The same depth sample supplies the visible
//! colour and element ID, including where a fold obscures another sheet wall.
use super::gui_fea::Session;
use crate::shell::fea_ribbon::{Kind, RIBBON_KEYS, SOLID_KEYS, owns};
use egui::{Color32, ColorImage, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use forge_agent::json::Json;
use forge_fea_lang::{EdgeSplit, EdgeSwap, Preview};
use forge_math::Point3;
use std::collections::BTreeMap;

pub(super) enum Action {
    SetHoleSize(f64),
    SolidSize(&'static str, f64, u64),
    SplitTet(usize, u64),
    SolidCase(String, u64),
    EditEdge {
        operation: forge_fea_lang::ShellEdgeEdit,
        revision: u64,
        element: usize,
        edge: usize,
    },
    /// Write a manual mesh control into the study (and remesh), if still at this revision.
    AddControl(forge_fea_lang::mesh_control::Control, u64),
    /// Remove the one-based `mesh_controls` entry, if still at this revision.
    RemoveControl(usize, u64),
    /// Solve the solid study's active case in the background, if still at this revision.
    Solve(u64),
    /// Run CalculiX on the solid study's deck and compare its answer with the current results.
    CompareCalculix(u64),
    /// Write the solid study's results as a Markdown report beside the study.
    SaveReport(u64),
    Undo,
    Redo,
    Save,
    OpenDocument(String),
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum EdgeOperation {
    #[default]
    Swap,
    Split,
    Collapse,
    EdgeSize,
}

enum Proposal {
    Swap(EdgeSwap),
    Split(EdgeSplit),
    /// The edge's midpoint, and what the collapse will do there (replayed on a copy).
    Collapse(Point3, String),
    /// A CAD rim edge's midpoint: an edge size anchors to the CAD edge there.
    EdgeSize(Point3),
}

/// The midpoint of a mesh edge that lies on a CAD rim, or why it doesn't.
fn rim_midpoint(preview: &Preview, element: usize, edge: usize) -> Result<Point3, String> {
    let t = preview.mesh.triangles[element - 1];
    let (u, v) = (t[edge - 1], t[edge % 3]);
    let on_rim = preview.mesh.sets.iter().take(preview.mesh.loops).any(|(_, lp)| {
        lp.iter()
            .zip(lp.iter().cycle().skip(1))
            .any(|(&a, &b)| (a, b) == (u, v) || (a, b) == (v, u))
    });
    if !on_rim {
        return Err("Edge size sets a CAD edge's spacing: pick an edge on the outline or a hole".into());
    }
    let (a, b) = (preview.mesh.points[u as usize], preview.mesh.points[v as usize]);
    Ok(Point3::new((a.x + b.x) / 2., (a.y + b.y) / 2., (a.z + b.z) / 2.))
}

impl EdgeOperation {
    fn proposal(self, preview: &Preview, element: usize, edge: usize) -> Result<Proposal, String> {
        match self {
            Self::Swap => preview.edge_swap(element, edge).map(Proposal::Swap),
            Self::Split => preview.edge_split(element, edge).map(Proposal::Split),
            Self::Collapse => preview
                .edge_collapse(element, edge)
                .map(|(control, detail)| Proposal::Collapse(control.at, detail)),
            Self::EdgeSize => rim_midpoint(preview, element, edge).map(Proposal::EdgeSize),
        }
    }
    fn edit(self) -> forge_fea_lang::ShellEdgeEdit {
        match self {
            Self::Swap | Self::Collapse | Self::EdgeSize => forge_fea_lang::ShellEdgeEdit::Swap,
            Self::Split => forge_fea_lang::ShellEdgeEdit::Split,
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq)]
pub(super) enum View {
    #[default]
    Iso,
    Xy,
    Xz,
    Yz,
}

impl View {
    // Avoid presenting an edge-on line when locating a triangle on a folded wall.
    fn for_element(self, [a, b, c]: [Point3; 3]) -> Self {
        let n = (b - a).cross(c - a);
        let facing = |v: Self| match v {
            Self::Iso => (n.x + n.y + n.z).abs() / 3_f64.sqrt(),
            Self::Xy => n.z.abs(),
            Self::Xz => n.y.abs(),
            Self::Yz => n.x.abs(),
        };
        let mut best = self;
        for v in [Self::Xy, Self::Xz, Self::Yz] {
            if facing(v) > facing(best) {
                best = v;
            }
        }
        if facing(self) < 0.25 * facing(best) {
            best
        } else {
            self
        }
    }
    fn project_relative(self, point: Point3, origin: Point3) -> [f64; 3] {
        let v = point - origin;
        self.project(Point3::new(v.x, v.y, v.z))
    }
    pub(super) fn project(self, p: Point3) -> [f64; 3] {
        let (x, y, z) = (p.x, p.y, p.z);
        match self {
            Self::Xy => [x, y, z],
            Self::Xz => [x, z, -y],
            Self::Yz => [y, z, x],
            Self::Iso => [
                (y - x) * std::f64::consts::FRAC_1_SQRT_2,
                (2. * z - x - y) / 6_f64.sqrt(),
                (x + y + z) / 3_f64.sqrt(),
            ],
        }
    }
}

pub(super) struct Projection {
    pub(super) nodes: Vec<[f64; 3]>,
    min: [f64; 2],
    max: [f64; 2],
}
impl Projection {
    pub(super) fn new(mesh: &[Point3], view: View) -> Self {
        let origin = mesh.first().copied().unwrap_or(Point3::ORIGIN);
        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        let nodes = mesh
            .iter()
            .map(|p| {
                let q = view.project_relative(*p, origin);
                for k in 0..2 {
                    min[k] = min[k].min(q[k]);
                    max[k] = max[k].max(q[k]);
                }
                q
            })
            .collect();
        Self { nodes, min, max }
    }
    pub(super) fn center(&self) -> [f64; 2] {
        [
            (self.min[0] + self.max[0]) * 0.5,
            (self.min[1] + self.max[1]) * 0.5,
        ]
    }
    pub(super) fn scale(&self, size: [usize; 2]) -> f64 {
        ((size[0] as f64) / (self.max[0] - self.min[0]).max(1e-12))
            .min(size[1] as f64 / (self.max[1] - self.min[1]).max(1e-12))
            * 0.92
    }
}

pub(super) const BACKGROUND: Color32 = Color32::from_rgb(27, 35, 43);
pub(super) const SELECTION: Color32 = Color32::from_rgb(255, 222, 130);
const OLD_EDGE: Color32 = Color32::from_rgb(255, 164, 66);
const NEW_EDGE: Color32 = Color32::from_rgb(87, 220, 240);

// At most one megapixel per image. Raster work is incremental so edge-on,
// heavily overdrawn models can be interrupted by a view change between frames.
pub(super) fn raster_size(rect: Rect, max_side: usize) -> [usize; 2] {
    let w = f64::from(rect.width().max(1.));
    let h = f64::from(rect.height().max(1.));
    let scale = (1_000_000. / (w * h))
        .sqrt()
        .min(1.)
        .min(max_side.max(1) as f64 / w.max(h));
    [
        (w * scale).floor().max(1.) as usize,
        (h * scale).floor().max(1.) as usize,
    ]
}

pub(super) struct Scan {
    triangle: [[f64; 3]; 3],
    area: f64,
    lengths: [f64; 3],
    xmin: usize,
    xmax: usize,
    ymax: usize,
    x: usize,
    y: usize,
    fill: Color32,
}
fn edge(a: [f64; 3], b: [f64; 3], x: f64, y: f64) -> f64 {
    (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])
}

impl Scan {
    pub(super) fn new(t: [[f64; 3]; 3], size: [usize; 2], quality: f64) -> Option<Self> {
        let fill = if quality < 0.2 {
            Color32::from_rgb(228, 132, 82)
        } else if quality < 0.5 {
            Color32::from_rgb(172, 184, 143)
        } else {
            Color32::from_rgb(137, 181, 194)
        };
        Self::filled(t, size, fill)
    }

    /// A triangle to rasterise in one colour.
    pub(super) fn filled(t: [[f64; 3]; 3], size: [usize; 2], fill: Color32) -> Option<Self> {
        let [a, b, c] = t;
        let area = edge(a, b, c[0], c[1]);
        if !area.is_finite() || area == 0. {
            return None;
        }
        let bounds = |k: usize| {
            let min = t.iter().fold(f64::INFINITY, |v, p| v.min(p[k]));
            let max = t.iter().fold(f64::NEG_INFINITY, |v, p| v.max(p[k]));
            (
                (min - 0.5).ceil().max(0.) as usize,
                (max - 0.5).floor().clamp(-1., size[k] as f64 - 1.),
            )
        };
        let (xmin, xmax) = bounds(0);
        let (ymin, ymax) = bounds(1);
        if (xmin as f64) > xmax || (ymin as f64) > ymax {
            return None;
        }
        let lengths = [(b, c), (c, a), (a, b)].map(|(p, q)| {
            let x = p[0] - q[0];
            let y = p[1] - q[1];
            (x * x + y * y).sqrt()
        });
        Some(Self {
            triangle: t,
            area,
            lengths,
            xmin,
            xmax: xmax as usize,
            ymax: ymax as usize,
            x: xmin,
            y: ymin,
            fill,
        })
    }
    /// Continue a two-sided triangle through a bounded number of pixel tests.
    pub(super) fn paint<I: Copy + Ord>(
        &mut self,
        depth: &mut [f64],
        ids: &mut [I],
        image: &mut ColorImage,
        id: I,
        budget: &mut usize,
    ) -> bool {
        let [a, b, c] = self.triangle;
        while self.y <= self.ymax && *budget > 0 {
            let end = self.xmax.min(self.x + *budget - 1);
            *budget -= end - self.x + 1;
            let y = self.y as f64 + 0.5;
            for x in self.x..=end {
                let px = x as f64 + 0.5;
                let e = [edge(b, c, px, y), edge(c, a, px, y), edge(a, b, px, y)];
                if e.iter()
                    .any(|&d| d != 0. && d.is_sign_negative() != self.area.is_sign_negative())
                {
                    continue;
                }
                // The interpolation must preserve constant depth when a flat
                // assembly is translated far from the world origin. The result
                // is bounded by the three depths for every covered sample.
                let z = (a[2] + (e[1] / self.area) * (b[2] - a[2]) + (e[2] / self.area) * (c[2] - a[2]))
                    .clamp(a[2].min(b[2]).min(c[2]), a[2].max(b[2]).max(c[2]));
                let offset = self.y * image.size[0] + x;
                if z > depth[offset] || (z == depth[offset] && id < ids[offset]) {
                    depth[offset] = z;
                    ids[offset] = id;
                    let show_wire =
                        self.area.abs() > 8. && e.iter().zip(self.lengths).any(|(d, l)| d.abs() < 0.60 * l);
                    image.pixels[offset] = if show_wire {
                        Color32::from_rgb(52, 76, 86)
                    } else {
                        self.fill
                    };
                }
            }
            self.x = end + 1;
            if self.x > self.xmax {
                self.x = self.xmin;
                self.y += 1;
            }
        }

        self.y > self.ymax
    }
}

pub(super) fn visible_samples<I: Default + Eq + Copy>(size: [usize; 2], ids: &[I]) -> Vec<(usize, I)> {
    let mut samples = Vec::new();
    for interior in [true, false] {
        let w = size[0];
        for (i, &id) in ids.iter().enumerate() {
            if id == I::default() || samples.iter().any(|&(_, v)| v == id) {
                continue;
            }
            let x = i % w;
            let y = i / w;
            if interior
                && !(x > 1
                    && x + 2 < w
                    && y > 1
                    && y + 2 < size[1]
                    && [i - 2, i + 2, i - 2 * w, i + 2 * w].iter().all(|&j| ids[j] == id))
            {
                continue;
            }
            samples.push((i, id));
            if samples.len() == 2 {
                break;
            }
        }
        if samples.len() == 2 {
            break;
        }
    }

    samples
}
pub(super) struct Raster {
    pub(super) size: [usize; 2],
    pub(super) center: [f64; 2],
    pub(super) scale: f64,
    depth: Vec<f64>,
    ids: Vec<u32>,
    image: Option<ColorImage>,
    pub(super) texture: Option<egui::TextureHandle>,
    element: usize,
    scan: Option<Scan>,
    samples: Vec<(usize, u32)>,
}

impl Raster {
    pub(super) fn new(size: [usize; 2], center: [f64; 2], scale: f64) -> Self {
        let n = size[0] * size[1];
        Self {
            size,
            center,
            scale,
            depth: vec![f64::NEG_INFINITY; n],
            ids: vec![0; n],
            image: Some(ColorImage::filled(size, BACKGROUND)),
            texture: None,
            element: 0,
            scan: None,
            samples: Vec::new(),
        }
    }
    pub(super) fn sample(&self, selected: Option<usize>) -> Option<(usize, u32)> {
        self.samples
            .iter()
            .find(|(_, id)| Some(*id as usize) != selected)
            .or(self.samples.first())
            .copied()
    }
    fn pixel(&self, p: [f64; 3]) -> [f64; 3] {
        [
            (p[0] - self.center[0]) * self.scale + self.size[0] as f64 / 2.,
            (self.center[1] - p[1]) * self.scale + self.size[1] as f64 / 2.,
            p[2],
        ]
    }
    pub(super) fn screen(&self, p: [f64; 3], rect: Rect) -> Pos2 {
        let q = self.pixel(p);
        Pos2::new(
            rect.left() + q[0] as f32 * rect.width() / self.size[0] as f32,
            rect.top() + q[1] as f32 * rect.height() / self.size[1] as f32,
        )
    }
    pub(super) fn panned_center(&self, delta: Vec2, rect: Rect) -> [f64; 2] {
        [
            self.center[0] - f64::from(delta.x / rect.width()) * self.size[0] as f64 / self.scale,
            self.center[1] + f64::from(delta.y / rect.height()) * self.size[1] as f64 / self.scale,
        ]
    }
    pub(super) fn pick(&self, p: Pos2, rect: Rect) -> Option<usize> {
        if self.texture.is_none() || !rect.contains(p) {
            return None;
        }
        let x = (((p.x - rect.left()) / rect.width() * self.size[0] as f32) as usize).min(self.size[0] - 1);
        let y = (((p.y - rect.top()) / rect.height() * self.size[1] as f32) as usize).min(self.size[1] - 1);
        let id = self.ids[y * self.size[0] + x];
        (id > 0).then_some(id as usize)
    }
    pub(super) fn draw(
        &mut self,
        ctx: &egui::Context,
        triangles: &[[u32; 3]],
        qualities: &[f64],
        pr: &Projection,
    ) {
        self.draw_by(ctx, triangles, pr, |t, size, i| Scan::new(t, size, qualities[i]));
    }

    /// Draw with one colour per triangle (a result contour).
    pub(super) fn draw_filled(
        &mut self,
        ctx: &egui::Context,
        triangles: &[[u32; 3]],
        fills: &[Color32],
        pr: &Projection,
    ) {
        self.draw_by(ctx, triangles, pr, |t, size, i| Scan::filled(t, size, fills[i]));
    }

    fn draw_by(
        &mut self,
        ctx: &egui::Context,
        triangles: &[[u32; 3]],
        pr: &Projection,
        scan: impl Fn([[f64; 3]; 3], [usize; 2], usize) -> Option<Scan>,
    ) {
        if self.texture.is_some() {
            return;
        }
        let mut budget = 400_000usize;
        while self.element < triangles.len() && budget > 0 {
            if self.scan.is_none() {
                budget = budget.saturating_sub(24);
                let tri = triangles[self.element].map(|i| self.pixel(pr.nodes[i as usize]));
                self.scan = scan(tri, self.size, self.element);
                if self.scan.is_none() {
                    self.element += 1;
                    continue;
                }
            }
            if self.scan.as_mut().unwrap().paint(
                &mut self.depth,
                &mut self.ids,
                self.image.as_mut().unwrap(),
                self.element as u32 + 1,
                &mut budget,
            ) {
                self.element += 1;
                self.scan = None;
            }
        }
        if self.element == triangles.len() {
            let image = self.image.take().unwrap();
            self.texture = Some(ctx.load_texture("FE shell elements", image, egui::TextureOptions::NEAREST));
            self.depth = Vec::new();
            // Find a visible point comfortably inside a triangle when possible,
            // to make pointer actions reproducible across pixel densities.
            self.samples = visible_samples(self.size, &self.ids);
        } else {
            ctx.request_repaint();
        }
    }
}

#[derive(Default)]
pub(super) struct Inspector {
    revision: Option<u64>,
    have_preview: bool,
    view: View,
    projection: Option<Projection>,
    raster: Option<Raster>,
    center: Option<[f64; 2]>,
    zoom: f64,
    selected: Option<usize>,
    edge_tools_open: bool,
    operation: EdgeOperation,
    edge: Option<(usize, Result<Proposal, String>)>,
    rims: Vec<String>,
    draft: String,
    rim_bounds: Vec<(String, Json)>,
    drag_origin: Option<Pos2>,
    /// The mesh control selected in the list (one-based), marked in the view.
    control: Option<usize>,
    /// The region radius for Size, Smooth and Lock here, mm.
    radius: String,
    /// The target size for Size here, mm.
    local_size: String,
    /// The spacing for Edge size, mm.
    edge_size: String,
    /// The element number typed into Go to element.
    goto: String,
}
impl Inspector {
    fn reset(&mut self, rev: u64, preview: Option<&Preview>) {
        if self.revision != Some(rev) || self.have_preview != preview.is_some() {
            self.revision = Some(rev);
            self.have_preview = preview.is_some();
            self.projection = None;
            self.raster = None;
            self.center = None;
            self.zoom = 1.;
            self.selected = None;
            self.edge = None;
            self.rims.clear();
            self.drag_origin = None;
            self.rim_bounds.clear();
            if let Some(p) = preview {
                self.draft = p.hole_size_mm.to_string();
                for (name, ids) in &p.mesh.sets {
                    if name != "OUTER" && !name.starts_with("CUT_") {
                        continue;
                    }
                    let mut lo = [f64::INFINITY; 3];
                    let mut hi = [f64::NEG_INFINITY; 3];
                    for &i in ids {
                        let v = p.mesh.points[i as usize];
                        for k in 0..3 {
                            lo[k] = lo[k].min(v[k]);
                            hi[k] = hi[k].max(v[k]);
                        }
                    }
                    self.rim_bounds.push((
                        name.clone(),
                        Json::Arr(
                            [lo, hi]
                                .into_iter()
                                .map(|q| Json::Arr(q.into_iter().map(Json::Num).collect()))
                                .collect(),
                        ),
                    ));
                }
            }
        }
    }
    fn select(&mut self, id: Option<usize>, p: &Preview) {
        self.selected = id;
        self.edge = None;
        self.rims = id.map_or_else(Vec::new, |id| {
            rim_membership(&p.mesh.sets, p.mesh.loops, p.mesh.triangles[id - 1])
        });
    }
}

pub(super) fn rim_membership(sets: &[(String, Vec<u32>)], loops: usize, tri: [u32; 3]) -> Vec<String> {
    let mut out = Vec::new();
    let edges = [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])];
    let mut boundary = [false; 3];
    for (_, rim) in &sets[..loops] {
        for (&u, &v) in rim.iter().zip(rim.iter().cycle().skip(1)) {
            for (i, &(a, b)) in edges.iter().enumerate() {
                boundary[i] |= (u == a && v == b) || (u == b && v == a);
            }
        }
    }
    for (name, ids) in sets {
        let named = name == "OUTER" || name.starts_with("CUT_");
        if !named {
            continue;
        }
        let hits = tri.map(|v| ids.contains(&v));
        let n = hits.iter().filter(|x| **x).count();
        if n == 0 {
            continue;
        }
        let on_edge = (0..3).any(|i| boundary[i] && hits[i] && hits[(i + 1) % 3]);
        out.push(format!("{name} ({})", if on_edge { "edge" } else { "node" }));
    }
    out
}

pub(super) fn note(places: &mut Vec<(String, Rect)>, key: &str, r: Rect) {
    places.push((format!("fea:{key}"), r));
}

/// A study command. One the ribbon owns (`fea_ribbon::RIBBON_KEYS`) is not drawn here: the
/// view only reports whether it can run, and runs it when the ribbon pressed it this frame.
/// Others are buttons in the sheet, and the ribbon may press them too (Apply Mesh Size).
pub(super) fn control(
    ui: &mut Ui,
    places: &mut Vec<(String, Rect)>,
    key: &str,
    label: &str,
    enabled: bool,
) -> bool {
    report(ui, key, enabled, false);
    let pressed = pressed(ui, key) && enabled;
    if owns(kind(ui), key) {
        return pressed;
    }
    let r = ui.add_enabled(enabled, egui::Button::new(label));
    note(places, key, r.rect);
    r.clicked() || pressed
}

/// A view-direction choice (Iso, XY ..): a ribbon toggle, `on` when it is the current view.
pub(super) fn toggle(
    ui: &mut Ui,
    places: &mut Vec<(String, Rect)>,
    key: &str,
    label: &str,
    on: bool,
) -> bool {
    report(ui, key, true, on);
    if owns(kind(ui), key) {
        return pressed(ui, key);
    }
    let r = ui.selectable_label(on, label);
    note(places, key, r.rect);
    r.clicked()
}

fn press_id() -> egui::Id {
    egui::Id::unique("fea-ribbon-press")
}

fn state_id() -> egui::Id {
    egui::Id::unique("fea-ribbon-state")
}

fn kind_id() -> egui::Id {
    egui::Id::unique("fea-ribbon-kind")
}

fn kind(ui: &Ui) -> Kind {
    ui.ctx()
        .data(|d| d.get_temp::<Kind>(kind_id()))
        .unwrap_or_default()
}

/// Press ribbon commands in the study view drawn next (the host, from `Action::Fea`).
pub(super) fn press(ctx: &egui::Context, kind: Kind, keys: Vec<&'static str>) {
    ctx.data_mut(|d| {
        d.insert_temp(kind_id(), kind);
        d.insert_temp(press_id(), keys);
        d.insert_temp(state_id(), BTreeMap::<&'static str, (bool, bool)>::new());
    });
}

/// What the view said of each ribbon command this frame; presses not taken are dropped.
pub(super) fn reported(ctx: &egui::Context) -> BTreeMap<&'static str, (bool, bool)> {
    ctx.data_mut(|d| {
        d.remove_temp::<Vec<&'static str>>(press_id());
        d.remove_temp::<BTreeMap<&'static str, (bool, bool)>>(state_id())
            .unwrap_or_default()
    })
}

fn pressed(ui: &Ui, key: &str) -> bool {
    ui.ctx().data_mut(|d| {
        let keys = d.get_temp_mut_or_default::<Vec<&'static str>>(press_id());
        let at = keys.iter().position(|k| *k == key);
        at.map(|i| keys.remove(i)).is_some()
    })
}

fn report(ui: &Ui, key: &str, enabled: bool, on: bool) {
    let Some(&key) = RIBBON_KEYS
        .iter()
        .chain(SOLID_KEYS)
        .chain(&["apply"])
        .find(|k| **k == key)
    else {
        return;
    };
    ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<BTreeMap<&'static str, (bool, bool)>>(state_id())
            .insert(key, (enabled, on));
    });
}

/// The study's manual mesh controls: each one's status in words, the selected one marked in the
/// view, and Remove for it. Returns the control to remove, if asked.
pub(super) fn controls_list(
    ui: &mut Ui,
    places: &mut Vec<(String, Rect)>,
    controls: &[forge_fea_lang::mesh_control::Status],
    selected: &mut Option<usize>,
) -> Option<usize> {
    use forge_fea_lang::mesh_control::Outcome;
    if controls.is_empty() {
        return None;
    }
    if selected.is_some_and(|i| i > controls.len()) {
        *selected = None;
    }
    ui.label(egui::RichText::new("Mesh controls").strong());
    let mut remove = None;
    for s in controls {
        let kind = s.control.kind.label();
        let (state, detail, colour) = match &s.outcome {
            Outcome::Applied(d) => ("applied", d, ui.visuals().text_color()),
            Outcome::NotAttached(d) => ("not reattached", d, ui.visuals().warn_fg_color),
        };
        let r = ui
            .selectable_label(
                *selected == Some(s.index),
                egui::RichText::new(format!("{} · {kind} · {state}", s.index)).color(colour),
            )
            .on_hover_text(format!(
                "{detail}\nControls apply in this order: sizes when the mesh is made, then each \
                 edit on the mesh before it. A lock holds the controls after it."
            ));
        note(places, &format!("control-{}", s.index), r.rect);
        if r.clicked() {
            *selected = (*selected != Some(s.index)).then_some(s.index);
        }
        if *selected == Some(s.index) {
            caption(ui, detail);
            if control(ui, places, "remove-control", "Remove control", true) {
                remove = Some(s.index);
            }
        }
    }
    ui.separator();
    remove
}

/// Each control's kind, status and account, for the page state a test reads.
#[cfg(target_arch = "wasm32")]
pub(super) fn controls_json(controls: &[forge_fea_lang::mesh_control::Status]) -> Json {
    use forge_fea_lang::mesh_control::Outcome;
    Json::Arr(
        controls
            .iter()
            .map(|s| {
                let (applied, detail) = match &s.outcome {
                    Outcome::Applied(d) => (true, d),
                    Outcome::NotAttached(d) => (false, d),
                };
                Json::obj(vec![
                    ("index", Json::Num(s.index as f64)),
                    ("kind", s.control.kind.name().into()),
                    ("applied", applied.into()),
                    ("detail", detail.as_str().into()),
                ])
            })
            .collect(),
    )
}

/// The docked property sheet's width (docs/ux/STANDARD.md §1: 320–380 px).
pub(super) const PANEL_W: f32 = 340.;

/// A hint or legend at the theme's caption size (§10: nothing under 11 px).
/// Contour bands: the colour of `t` in [0, 1] in ten even bands, blue (low) to red (high).
pub(super) fn ramp(t: f64) -> Color32 {
    const STOPS: [[u8; 3]; 6] = [
        [59, 76, 192],
        [80, 150, 220],
        [110, 200, 170],
        [220, 215, 100],
        [240, 150, 70],
        [200, 50, 45],
    ];
    let t = if t.is_finite() { t.clamp(0., 1.) } else { 0. };
    // banded: each band takes the colour at its middle
    let band = ((t * 10.).floor().min(9.) + 0.5) / 10.;
    let x = band * (STOPS.len() - 1) as f64;
    let i = (x.floor() as usize).min(STOPS.len() - 2);
    let f = x - i as f64;
    let mix = |k: usize| (STOPS[i][k] as f64 * (1. - f) + STOPS[i + 1][k] as f64 * f).round() as u8;
    Color32::from_rgb(mix(0), mix(1), mix(2))
}

/// The contour legend: the band colours from low to high, with the two ends' values.
pub(super) fn legend(ui: &mut Ui, places: &mut Vec<(String, Rect)>, low: &str, high: &str) {
    ui.horizontal(|ui| {
        caption(ui, low);
        ui.add_space(6.);
        let (r, _) = ui.allocate_exact_size(Vec2::new(150., 12.), Sense::hover());
        for k in 0..10 {
            let w = r.width() / 10.;
            let band = Rect::from_min_size(
                Pos2::new(r.left() + k as f32 * w, r.top()),
                Vec2::new(w, r.height()),
            );
            ui.painter().rect_filled(band, 0., ramp((k as f64 + 0.5) / 10.));
        }
        note(places, "legend", r);
        ui.add_space(6.);
        caption(ui, high);
    });
}

/// A count with its thousands grouped: "335,565".
pub(super) fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

pub(super) fn caption(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).font(crate::shell::theme::caption()));
}

pub(super) fn panes(rect: Rect) -> (Rect, Rect) {
    let pad = 6.;
    let narrow = rect.width() < 480.;
    if narrow {
        let mid = rect.top() + rect.height() * 0.48;
        (
            Rect::from_min_max(rect.min, Pos2::new(rect.right(), mid)),
            Rect::from_min_max(Pos2::new(rect.left(), mid + pad), rect.max),
        )
    } else {
        let split = rect.right() - PANEL_W;
        (
            Rect::from_min_max(rect.min, Pos2::new(split, rect.bottom())),
            Rect::from_min_max(
                Pos2::new(split + pad, rect.top() + pad),
                rect.max - Vec2::splat(pad),
            ),
        )
    }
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
    let can_undo = session.can_undo();
    let can_redo = session.can_redo();
    let saving = session.saving();
    let status = session.status().to_owned();
    let p = session
        .preview
        .as_ref()
        .filter(|_| !session.pending && session.error.is_none());
    let state = &mut session.inspector;
    state.reset(session.revision, p);
    let bg = ui.visuals().panel_fill;
    ui.painter().rect_filled(rect, 0., bg);
    let (canvas, panel) = panes(rect);
    let mut act = None;
    let max_side = ui.input(|i| i.max_texture_side);
    let camera = (state.view, state.center, state.zoom);
    note(places, "mesh", canvas);
    let pointer = ui.interact(canvas, ui.scope_id().with("fea-mesh"), Sense::click_and_drag());
    let paint = ui.painter().with_clip_rect(canvas);
    paint.rect_filled(canvas, 0., BACKGROUND);
    if let Some(p) = p {
        let pr = state
            .projection
            .get_or_insert_with(|| Projection::new(&p.mesh.points, state.view));
        let size = raster_size(canvas, max_side);
        let center = state.center.unwrap_or_else(|| pr.center());
        let scale = pr.scale(size) * state.zoom;
        if state
            .raster
            .as_ref()
            .is_none_or(|r| r.size != size || r.center != center || r.scale != scale)
        {
            state.raster = Some(Raster::new(size, center, scale));
        }
        let raster = state.raster.as_mut().unwrap();
        raster.draw(ui.ctx(), &p.mesh.triangles, &p.qualities, pr);
        let mut selection = None;
        if pointer.drag_started() {
            state.drag_origin = ui.input(|i| i.pointer.press_origin());
        }
        let drag = state
            .drag_origin
            .zip(
                pointer
                    .interact_pointer_pos()
                    .or_else(|| ui.input(|i| i.pointer.latest_pos())),
            )
            .map_or(Vec2::ZERO, |(a, b)| b - a);
        let image_rect = canvas.translate(drag);
        if let Some(tex) = &raster.texture {
            paint.image(
                tex.id(),
                image_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                Color32::WHITE,
            );
            if raster.samples.is_empty() {
                paint.text(
                    canvas.center(),
                    egui::Align2::CENTER_CENTER,
                    "No visible element area · Fit or change view",
                    egui::FontId::proportional(14.),
                    Color32::WHITE,
                );
            }
            if pointer.clicked()
                && let Some(pos) = pointer.interact_pointer_pos()
            {
                selection = Some(raster.pick(pos, canvas));
            }
            if let Some((offset, _)) = raster.sample(selection.unwrap_or(state.selected)) {
                let pos = Pos2::new(
                    canvas.left() + ((offset % size[0]) as f32 + 0.5) * canvas.width() / size[0] as f32,
                    canvas.top() + ((offset / size[0]) as f32 + 0.5) * canvas.height() / size[1] as f32,
                );
                note(places, "sample", Rect::from_center_size(pos, Vec2::splat(2.)));
            }
            if let Some(s) = state.control.and_then(|i| p.controls.get(i - 1)) {
                let at = raster.screen(
                    state.view.project_relative(s.control.at, p.mesh.points[0]),
                    image_rect,
                );
                let colour = if s.applied() { NEW_EDGE } else { OLD_EDGE };
                paint.circle_stroke(at, 7., Stroke::new(2.5, colour));
                paint.circle_filled(at, 2.5, colour);
                note(
                    places,
                    "control-mark",
                    Rect::from_center_size(at, Vec2::splat(14.)),
                );
            }
            if let Some(id) = state.selected {
                let t = p.mesh.triangles[id - 1].map(|n| raster.screen(pr.nodes[n as usize], image_rect));
                for i in 0..3 {
                    paint.line_segment([t[i], t[(i + 1) % 3]], Stroke::new(2.5, SELECTION));
                }
                if let Some((edge, proposal)) = &state.edge {
                    let ends = [t[edge - 1], t[edge % 3]];
                    paint.line_segment(ends, Stroke::new(4., OLD_EDGE));
                    for pos in ends {
                        paint.circle_filled(pos, 4., OLD_EDGE);
                    }
                    match proposal {
                        Ok(Proposal::Swap(swap)) => {
                            let next = swap
                                .new_nodes
                                .map(|n| raster.screen(pr.nodes[n as usize - 1], image_rect));
                            paint.line_segment(next, Stroke::new(2.5, NEW_EDGE));
                        }
                        Ok(Proposal::Split(split)) => {
                            let projected = state
                                .view
                                .project_relative(split.world_midpoint, p.mesh.points[0]);
                            let midpoint = raster.screen(projected, image_rect);
                            for cell in [id, split.neighbor] {
                                let apex = p.mesh.triangles[cell - 1]
                                    .iter()
                                    .find(|&&n| !split.old_nodes.contains(&(n + 1)));
                                if let Some(&n) = apex {
                                    paint.line_segment(
                                        [midpoint, raster.screen(pr.nodes[n as usize], image_rect)],
                                        Stroke::new(2.5, NEW_EDGE),
                                    );
                                }
                            }
                            paint.circle_filled(midpoint, 4.5, NEW_EDGE);
                        }
                        Ok(Proposal::Collapse(at, _) | Proposal::EdgeSize(at)) => {
                            let projected = state.view.project_relative(*at, p.mesh.points[0]);
                            paint.circle_filled(raster.screen(projected, image_rect), 4.5, NEW_EDGE);
                        }
                        Err(_) => {}
                    }
                }
            }
        } else {
            paint.text(
                canvas.center(),
                egui::Align2::CENTER_CENTER,
                format!("Drawing mesh · {} / {}", raster.element, p.mesh.triangles.len()),
                egui::FontId::proportional(14.),
                Color32::WHITE,
            );
        }
        if pointer.drag_stopped() {
            state.drag_origin = None;
            state.center = Some(raster.panned_center(drag, canvas));
            ui.ctx().request_repaint();
        }
        if let Some(selection) = selection {
            state.select(selection, p);
            ui.ctx().request_repaint();
        }
    } else {
        paint.text(
            canvas.center(),
            egui::Align2::CENTER_CENTER,
            if session.pending {
                "Preparing shell mesh…"
            } else {
                "Mesh unavailable"
            },
            egui::FontId::proportional(15.),
            Color32::WHITE,
        );
    }
    ui.scope_builder(
        egui::UiBuilder::new()
            .id_salt("fea-controls")
            .max_rect(panel)
            .layout(egui::Layout::top_down(egui::Align::Min)),
        |ui| {
            ui.set_clip_rect(panel);
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.heading("Shell mesh");
                if let Some(p) = p {
                    ui.label(format!(
                        "{} nodes · {} S3 elements",
                        grouped(p.mesh.points.len()),
                        grouped(p.mesh.triangles.len())
                    ));
                    ui.label(format!("Sheet {}", p.sheet));
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        for (key, label, view) in [
                            ("iso", "Iso", View::Iso),
                            ("xy", "XY", View::Xy),
                            ("xz", "XZ", View::Xz),
                            ("yz", "YZ", View::Yz),
                        ] {
                            if toggle(ui, places, key, label, state.view == view) && state.view != view {
                                state.view = view;
                                state.projection = None;
                                state.center = None;
                                state.zoom = 1.;
                                state.raster = None;
                                ui.ctx().request_repaint();
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        if control(ui, places, "out", "−", state.zoom > 0.125) {
                            state.zoom = (state.zoom / 1.6).max(0.125);
                            ui.ctx().request_repaint();
                        }
                        if control(ui, places, "in", "+", state.zoom < 1e6) {
                            state.zoom = (state.zoom * 1.6).min(1e6);
                            ui.ctx().request_repaint();
                        }
                        if control(ui, places, "fit", "Fit", true) {
                            state.center = None;
                            state.zoom = 1.;
                            ui.ctx().request_repaint();
                        }
                    });
                    caption(ui, "Click to inspect · Drag to pan");
                    ui.separator();
                    ui.label(format!("Minimum quality {:.4}", p.minimum_quality));
                    ui.horizontal_wrapped(|ui| {
                        for (color, label) in [
                            (Color32::from_rgb(228, 132, 82), "Poor < 0.2"),
                            (Color32::from_rgb(172, 184, 143), "Fair 0.2–0.5"),
                            (Color32::from_rgb(137, 181, 194), "Good ≥ 0.5"),
                        ] {
                            let (r, _) = ui.allocate_exact_size(Vec2::splat(11.), Sense::hover());
                            ui.painter().rect_filled(r, 1., color);
                            caption(ui, label);
                            ui.add_space(6.);
                        }
                    });
                    if let Some(error) = &p.quality_issue {
                        ui.colored_label(ui.visuals().error_fg_color, error);
                    }
                    let mut focus = None;
                    if control(ui, places, "worst", "Locate worst element", true) {
                        focus = Some(p.worst_element);
                    }
                    ui.horizontal(|ui| {
                        ui.label("Go to element");
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut state.goto)
                                .desired_width(70.)
                                .hint_text(format!("1–{}", p.mesh.triangles.len())),
                        );
                        note(places, "goto", r.rect);
                        let id = state
                            .goto
                            .trim()
                            .parse::<usize>()
                            .ok()
                            .filter(|id| (1..=p.mesh.triangles.len()).contains(id));
                        let entered = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if (control(ui, places, "go", "Go", id.is_some()) || entered) && id.is_some() {
                            focus = id;
                        }
                    });
                    if let Some(id) = focus {
                        state.select(Some(id), p);
                        let tri = p.mesh.triangles[id - 1];
                        let view = state.view.for_element(tri.map(|n| p.mesh.points[n as usize]));
                        if state.view != view {
                            state.view = view;
                            state.projection = None;
                        }
                        let pr = state
                            .projection
                            .get_or_insert_with(|| Projection::new(&p.mesh.points, state.view));
                        let nodes = tri.map(|n| pr.nodes[n as usize]);
                        let mut c = [0.; 2];
                        let mut span = 0f64;
                        for k in 0..2 {
                            let [a, b, d] = nodes.map(|v| v[k]);
                            c[k] = (a + b + d) / 3.;
                            span = span.max(a.max(b).max(d) - a.min(b).min(d));
                        }
                        let size = raster_size(canvas, max_side);
                        state.center = Some(c);
                        state.zoom = (0.18 * (size[0].min(size[1]) as f64)
                            / (span * pr.scale(size)).max(1e-12))
                        .clamp(1., 1e6);
                        ui.ctx().request_repaint();
                    }
                    if let Some(id) = state.selected {
                        let row = ui.strong(format!("S3 element {id}"));
                        note(places, "selected", row.rect);
                        ui.label(format!("Quality {:.4}", p.qualities[id - 1]));
                        if let Some(patch) = p.patches.iter().find(|patch| patch.elements.contains(&(id - 1)))
                        {
                            ui.label(format!(
                                "{} {}",
                                if patch.bend { "Bend" } else { "Wall" },
                                patch.feature
                            ));
                        }
                        let n = p.mesh.triangles[id - 1].map(|i| p.mesh.points[i as usize]);
                        ui.label(format!(
                            "Edges {:.4}, {:.4}, {:.4} mm",
                            n[0].distance(n[1]),
                            n[1].distance(n[2]),
                            n[2].distance(n[0])
                        ));
                        ui.label(if state.rims.is_empty() {
                            "Named rims  None".to_owned()
                        } else {
                            format!("Named rims  {}", state.rims.join(", "))
                        });
                        if p.edge_swap_state.is_some() {
                            let header = ui.toggle_value(&mut state.edge_tools_open, "Edit mesh edge");
                            note(places, "edit-edge", header.rect);
                            if !state.edge_tools_open {
                                state.edge = None;
                            } else {
                                let old_operation = state.operation;
                                ui.horizontal(|ui| {
                                    for (op, label, key) in [
                                        (EdgeOperation::Swap, "Swap", "swap-mode"),
                                        (EdgeOperation::Split, "Split", "split-mode"),
                                        (EdgeOperation::Collapse, "Collapse", "collapse-mode"),
                                        (EdgeOperation::EdgeSize, "Edge size", "edge-size-mode"),
                                    ] {
                                        let r = ui.selectable_value(&mut state.operation, op, label);
                                        note(places, key, r.rect);
                                    }
                                });
                                let mut slot = state.edge.as_ref().map(|(slot, _)| *slot);
                                let nodes = p.mesh.triangles[id - 1].map(|n| n + 1);
                                ui.horizontal_wrapped(|ui| {
                                    for i in 0..3 {
                                        let label = format!("N{}–N{}", nodes[i], nodes[(i + 1) % 3]);
                                        let r = ui.selectable_value(&mut slot, Some(i + 1), label);
                                        note(places, &format!("edge-{}", i + 1), r.rect);
                                    }
                                });
                                if let Some(slot) = slot
                                    && (old_operation != state.operation
                                        || state.edge.as_ref().is_none_or(|(old, _)| *old != slot))
                                {
                                    state.edge = Some((slot, state.operation.proposal(p, id, slot)));
                                }
                                if let Some((edge, result)) = &state.edge {
                                    let button = match result {
                                        Ok(Proposal::Swap(swap)) => {
                                            let [a, b] = swap.new_nodes;
                                            ui.colored_label(
                                                NEW_EDGE,
                                                format!("New edge N{a}–N{b} · adjacent S3 {}", swap.neighbor),
                                            );
                                            Some(("swap", "Swap diagonal"))
                                        }
                                        Ok(Proposal::Split(split)) => {
                                            ui.colored_label(
                                                NEW_EDGE,
                                                format!(
                                                    "Midpoint N{} · S3 {id} and {} become four triangles",
                                                    split.new_node, split.neighbor
                                                ),
                                            );
                                            Some(("split", "Split at midpoint"))
                                        }
                                        Ok(Proposal::Collapse(_, detail)) => {
                                            ui.colored_label(NEW_EDGE, format!("Collapse: {detail}"));
                                            ui.label("Rim and locked nodes stay where they are");
                                            Some(("collapse", "Collapse edge"))
                                        }
                                        Ok(Proposal::EdgeSize(at)) => {
                                            ui.label("Spacing along this whole CAD edge (mm)");
                                            let r = ui.add(
                                                egui::TextEdit::singleline(&mut state.edge_size)
                                                    .desired_width(110.)
                                                    .hint_text(format!("now {:.3} mm", {
                                                        let t = p.mesh.triangles[id - 1];
                                                        p.mesh.points[t[*edge - 1] as usize]
                                                            .distance(p.mesh.points[t[*edge % 3] as usize])
                                                    })),
                                            );
                                            note(places, "edge-size", r.rect);
                                            let size = state
                                                .edge_size
                                                .trim()
                                                .parse::<f64>()
                                                .ok()
                                                .filter(|v| v.is_finite() && *v > 0.);
                                            if control(
                                                ui,
                                                places,
                                                "set-edge-size",
                                                "Set edge size",
                                                size.is_some(),
                                            ) {
                                                act = size.map(|size| {
                                                    Action::AddControl(
                                                        forge_fea_lang::mesh_control::Control {
                                                            kind:
                                                                forge_fea_lang::mesh_control::Kind::EdgeSize {
                                                                    size,
                                                                },
                                                            at: *at,
                                                        },
                                                        session.revision,
                                                    )
                                                });
                                            }
                                            if size.is_none() {
                                                caption(ui, "Type a spacing in mm to set this CAD edge");
                                            }
                                            None
                                        }
                                        Err(why) => {
                                            ui.label(why);
                                            None
                                        }
                                    };
                                    if let Some((key, label)) = button
                                        && control(ui, places, key, label, true)
                                    {
                                        act = Some(match result {
                                            Ok(Proposal::Collapse(at, _)) => Action::AddControl(
                                                forge_fea_lang::mesh_control::Control {
                                                    kind: forge_fea_lang::mesh_control::Kind::Collapse,
                                                    at: *at,
                                                },
                                                session.revision,
                                            ),
                                            _ => Action::EditEdge {
                                                operation: state.operation.edit(),
                                                revision: session.revision,
                                                element: id,
                                                edge: *edge,
                                            },
                                        });
                                    }
                                }
                            }
                        }
                        if p.edge_swap_state.is_some() {
                            // smooth or hold the mesh around this element, written as a control
                            let centroid = {
                                let t = p.mesh.triangles[id - 1].map(|n| p.mesh.points[n as usize]);
                                Point3::new(
                                    (t[0].x + t[1].x + t[2].x) / 3.,
                                    (t[0].y + t[1].y + t[2].y) / 3.,
                                    (t[0].z + t[1].z + t[2].z) / 3.,
                                )
                            };
                            ui.label("Region around this element · radius (mm)");
                            let r = ui.add(
                                egui::TextEdit::singleline(&mut state.radius)
                                    .desired_width(100.)
                                    .hint_text(format!("{}", p.size_mm)),
                            );
                            note(places, "region-radius", r.rect);
                            let radius = if state.radius.trim().is_empty() {
                                Some(p.size_mm)
                            } else {
                                state
                                    .radius
                                    .trim()
                                    .parse::<f64>()
                                    .ok()
                                    .filter(|v| v.is_finite() && *v > 0.)
                            };
                            ui.horizontal(|ui| {
                                ui.label("Size (mm)");
                                let r = ui.add(
                                    egui::TextEdit::singleline(&mut state.local_size)
                                        .desired_width(70.)
                                        .hint_text(format!("{}", p.size_mm / 4.)),
                                );
                                note(places, "region-size", r.rect);
                            });
                            let local = if state.local_size.trim().is_empty() {
                                Some(p.size_mm / 4.)
                            } else {
                                state
                                    .local_size
                                    .trim()
                                    .parse::<f64>()
                                    .ok()
                                    .filter(|v| v.is_finite() && *v > 0. && *v <= p.size_mm)
                            };
                            ui.horizontal(|ui| {
                                use forge_fea_lang::mesh_control::{Control, Kind};
                                let sizable = radius.is_some() && local.is_some();
                                if control(ui, places, "size-here", "Size here", sizable) {
                                    act = radius.zip(local).map(|(radius, size)| {
                                        Action::AddControl(
                                            Control {
                                                kind: Kind::Size { radius, size },
                                                at: centroid,
                                            },
                                            session.revision,
                                        )
                                    });
                                }
                                if control(ui, places, "smooth-here", "Smooth here", radius.is_some()) {
                                    act = radius.map(|radius| {
                                        Action::AddControl(
                                            Control {
                                                kind: Kind::Smooth { radius, passes: 3 },
                                                at: centroid,
                                            },
                                            session.revision,
                                        )
                                    });
                                }
                                if control(ui, places, "lock-here", "Lock here", radius.is_some()) {
                                    act = radius.map(|radius| {
                                        Action::AddControl(
                                            Control {
                                                kind: Kind::Lock { radius },
                                                at: centroid,
                                            },
                                            session.revision,
                                        )
                                    });
                                }
                            });
                        }
                    }
                    ui.separator();
                }
                if let Some(p) = p
                    && let Some(remove) = controls_list(ui, places, &p.controls, &mut state.control)
                {
                    act = Some(Action::RemoveControl(remove, session.revision));
                }
                let target = p.and_then(|p| p.hole_feature.as_deref()).unwrap_or("inner rims");
                ui.label(format!("Rim mesh size · {target} (mm)"));
                let r = ui.add(
                    egui::TextEdit::singleline(&mut state.draft)
                        .desired_width(100.)
                        .hint_text("mm"),
                );
                note(places, "size", r.rect);
                let value = state
                    .draft
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite() && *v > 0.);
                if control(
                    ui,
                    places,
                    "apply",
                    "Apply mesh size",
                    value.is_some() && !session.pending,
                ) {
                    act = value.map(Action::SetHoleSize);
                }
                ui.horizontal_wrapped(|ui| {
                    if control(ui, places, "undo", "Undo", can_undo) {
                        act = Some(Action::Undo);
                    }
                    if control(ui, places, "redo", "Redo", can_redo) {
                        act = Some(Action::Redo);
                    }
                    if control(ui, places, "save", "Save", !saving) {
                        act = Some(Action::Save);
                    }
                });
                // a save is said in the status bar; the sheet keeps what needs attention
                if !status.is_empty()
                    && !status.starts_with("Saved ")
                    && p.and_then(|p| p.quality_issue.as_deref()) != Some(status.as_str())
                {
                    ui.label(&status);
                }
                if let Some(e) = session.error.as_deref()
                    && !status.contains(e)
                {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
            });
        },
    );
    if camera != (state.view, state.center, state.zoom) {
        state.raster = None;
        places.retain(|(key, _)| key != "fea:sample");
        ui.ctx().request_repaint();
    }
    act
}

#[cfg(target_arch = "wasm32")]
pub(super) fn ui_state(s: &Session) -> Json {
    let p = s.preview.as_ref().filter(|_| !s.pending && s.error.is_none());
    let i = &s.inspector;
    let valid = p.is_some() && i.revision == Some(s.revision);
    let selected = i.selected.filter(|_| valid);
    let raster = i.raster.as_ref().filter(|r| valid && r.texture.is_some());
    let edge = i.edge.as_ref().filter(|_| selected.is_some());
    let center = raster.zip(p).and_then(|(r, p)| {
        let origin = i.view.project(*p.mesh.points.first()?);
        Some([origin[0] + r.center[0], origin[1] + r.center[1]])
    });
    let integer = |v: Option<usize>| v.map_or(Json::Null, |n| Json::Num(n as f64));
    Json::obj(vec![
        ("controls", p.map_or(Json::Null, |p| controls_json(&p.controls))),
        ("selected_control", integer(i.control.filter(|_| valid))),
        ("path", Json::Str(s.path.clone())),
        ("revision", Json::Num(s.revision as f64)),
        ("shell_jobs_started", Json::Num(s.shell_jobs_started as f64)),
        ("pending", s.pending.into()),
        ("dirty", s.dirty().into()),
        ("status", Json::Str(s.status().to_owned())),
        ("saving", s.saving().into()),
        ("error", s.error.clone().map_or(Json::Null, Json::Str)),
        ("nodes", integer(p.map(|p| p.mesh.points.len()))),
        ("elements", integer(p.map(|p| p.mesh.triangles.len()))),
        ("size_mm", p.map_or(Json::Null, |p| Json::Num(p.size_mm))),
        (
            "hole_size_mm",
            p.map_or(Json::Null, |p| Json::Num(p.hole_size_mm)),
        ),
        (
            "quality_issue",
            p.and_then(|p| p.quality_issue.clone())
                .map_or(Json::Null, Json::Str),
        ),
        (
            "rim_bounds",
            Json::Obj(if valid { i.rim_bounds.clone() } else { vec![] }),
        ),
        ("worst_element", integer(p.map(|p| p.worst_element))),
        ("selected_element", integer(selected)),
        ("edge_slot", integer(edge.map(|(slot, _)| *slot))),
        (
            "edge_rejection",
            edge.and_then(|(_, s)| s.as_ref().err())
                .map_or(Json::Null, |e| Json::Str(e.clone())),
        ),
        (
            "replacement_edge",
            match edge.and_then(|(_, s)| s.as_ref().ok()) {
                Some(Proposal::Swap(s)) => {
                    Json::Arr(s.new_nodes.into_iter().map(|n| Json::Num(n as f64)).collect())
                }
                _ => Json::Null,
            },
        ),
        (
            "split_node",
            match edge.and_then(|(_, s)| s.as_ref().ok()) {
                Some(Proposal::Split(s)) => Json::Num(s.new_node as f64),
                _ => Json::Null,
            },
        ),
        (
            "view",
            Json::Str(
                match i.view {
                    View::Xy => "XY",
                    View::Xz => "XZ",
                    View::Yz => "YZ",
                    View::Iso => "Iso",
                }
                .into(),
            ),
        ),
        (
            "center_exact",
            center.map_or(Json::Null, |c| {
                Json::Arr(c.into_iter().map(|v| Json::Str(v.to_string())).collect())
            }),
        ),
        (
            "raster_size",
            raster.map_or(Json::Null, |r| {
                Json::Arr(r.size.into_iter().map(|n| Json::Num(n as f64)).collect())
            }),
        ),
        (
            "pixels_per_mm_exact",
            raster.map_or(Json::Null, |r| Json::Str(r.scale.to_string())),
        ),
        (
            "quality",
            p.zip(selected)
                .map_or(Json::Null, |(p, n)| Json::Num(p.qualities[n - 1])),
        ),
        (
            "rims",
            Json::Arr(if valid {
                i.rims.iter().cloned().map(Json::Str).collect()
            } else {
                vec![]
            }),
        ),
        ("viewport_ready", raster.is_some().into()),
        (
            "sample_element",
            integer(raster.and_then(|r| r.sample(selected).map(|(_, v)| v as usize))),
        ),
        ("can_undo", s.can_undo().into()),
        ("can_redo", s.can_redo().into()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_monitor_stays_within_device_texture_dimension_and_pixel_budget() {
        for size in [Vec2::new(10000., 20.), Vec2::new(9000., 5000.)] {
            let [w, h] = raster_size(Rect::from_min_size(Pos2::ZERO, size), 2048);
            assert!(w <= 2048 && h <= 2048 && w * h <= 1_000_000);
        }
    }
    #[test]
    fn locate_keeps_a_visible_view_and_turns_an_edge_on_wall_into_view() {
        let wall = [Point3::ORIGIN, Point3::new(2., 0., 0.), Point3::new(1., 0., 3.)];
        assert!(View::Xy.for_element(wall) == View::Xz);
        assert!(View::Iso.for_element(wall) == View::Iso);
    }

    #[test]
    fn sample_coverage_preserves_tiny_cells_and_translated_constant_depth() {
        for (xy, z) in [
            (
                [(0.4999999, 0.4999999), (0.5000001, 0.4999999), (0.5, 0.5000001)],
                2.,
            ),
            ([(0.504, 0.518), (0.651, 0.588), (0.312, 0.208)], 1e8),
        ] {
            let mut scan = Scan::new(xy.map(|(x, y)| [x, y, z]), [1, 1], 1.).unwrap();
            let mut depth = [f64::NEG_INFINITY];
            let mut ids = [0u32];
            let mut image = ColorImage::filled([1, 1], BACKGROUND);
            assert!(scan.paint(&mut depth, &mut ids, &mut image, 1, &mut 2));
            assert_eq!((ids[0], depth[0]), (1, z));
        }
    }
    #[test]
    fn projected_depth_selects_the_front_cell_at_each_pixel() {
        // Two shells occupy the same image footprint. Their depth ordering
        // reverses across the image, so a sort by element centroid cannot pick them.
        let points = [
            (-1., -1., 0.),
            (1., -1., 0.),
            (0., 1., 0.),
            (-1., -1., -1.),
            (1., -1., 1.),
            (0., 1., 0.),
        ]
        .map(|(x, y, z)| Point3::new(x, y, z));
        let projection = Projection::new(&points, View::Xy);
        let rect = Rect::from_min_size(Pos2::new(3., 7.), Vec2::splat(64.));
        let mut r = Raster::new([64, 64], projection.center(), 24.);
        assert_eq!(r.pick(rect.center(), rect), None);
        r.draw(
            &egui::Context::default(),
            &[[0, 1, 2], [5, 4, 3]],
            &[1., 0.3],
            &projection,
        );
        for (x, id) in [(24., 1), (40., 2)] {
            assert_eq!(r.pick(rect.min + Vec2::new(x, 40.), rect), Some(id));
        }
        assert_eq!(r.pick(rect.min, rect), None);
        let (_, second) = r.sample(Some(1)).unwrap();
        assert_eq!(second, 2);
    }

    #[test]
    fn drag_preview_and_committed_world_center_agree_with_non_square_pixels() {
        let rect = Rect::from_min_size(Pos2::new(83., 37.), Vec2::new(600., 320.));
        let old = Raster::new([300, 160], [8., 17.], 5.);
        let start = rect.center();
        let stop = start + Vec2::new(31., -14.);
        let delta = stop - start;
        let new = Raster::new(old.size, old.panned_center(delta, rect), old.scale);
        let world = [13., 21., 2.];
        assert!((new.screen(world, rect) - old.screen(world, rect.translate(delta))).length() < 1e-4);
    }

    #[test]
    fn counts_group_their_thousands() {
        for (n, text) in [
            (0, "0"),
            (999, "999"),
            (1000, "1,000"),
            (78425, "78,425"),
            (335565, "335,565"),
            (1234567, "1,234,567"),
        ] {
            assert_eq!(super::grouped(n), text);
        }
    }

    #[test]
    fn grouped_cuts_report_only_physical_rim_edges() {
        let sets = vec![
            ("OUTER".into(), vec![0, 1, 2]),
            ("LOOP_1".into(), vec![3, 4, 5, 6]),
            ("LOOP_2".into(), vec![7, 8, 9, 10]),
            ("CUT_ports".into(), vec![3, 4, 5, 6, 7, 8, 9, 10]),
        ];
        assert_eq!(rim_membership(&sets, 3, [6, 7, 11]), ["CUT_ports (node)"]);
        assert_eq!(rim_membership(&sets, 3, [5, 6, 11]), ["CUT_ports (edge)"]);
        assert_eq!(
            rim_membership(&sets, 3, [3, 5, 2]),
            ["OUTER (node)", "CUT_ports (node)"]
        );
    }

    #[test]
    fn partial_mesh_image_is_unpickable_until_the_last_depth_pass() {
        let points = [
            Point3::new(-1., -1., 0.),
            Point3::new(1., -1., 0.),
            Point3::new(0., 1., 0.),
        ];
        let pr = Projection::new(&points, View::Xy);
        let elements = vec![[0, 1, 2]; 5];
        let mut r = Raster::new([512, 512], pr.center(), 250.);
        let ctx = egui::Context::default();
        r.draw(&ctx, &elements, &[1.; 5], &pr);
        assert!(r.texture.is_none());
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(512.));
        assert_eq!(r.pick(rect.center(), rect), None);
        for _ in 0..8 {
            r.draw(&ctx, &elements, &[1.; 5], &pr);
        }
        assert_eq!(r.pick(rect.center(), rect), Some(1));
    }
}
