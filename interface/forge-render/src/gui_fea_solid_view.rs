//! Inspect the boundary of the prepared quadratic volume mesh. Each display
//! triangle retains its owning six-node face and incident volume cell.
use super::gui_fea::Session;
use super::gui_fea_view::{
    Action, BACKGROUND, Projection, Raster, SELECTION, View, control, note, panes, raster_size,
};
use egui::{Color32, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use forge_fea_lang::solid::SolidPreview;
use forge_fea_lang::solid::results::Results;
use forge_math::Point3;
use std::collections::HashSet;

pub(super) fn draw_triangles(face: [usize; 6]) -> [[u32; 3]; 4] {
    let [a, b, c, ab, bc, ca] = face.map(|n| n as u32);
    [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]
}

pub(super) struct Document {
    pub(super) preview: SolidPreview,
    points: Vec<Point3>,
    triangles: Vec<[u32; 3]>,
    qualities: Vec<f64>,
    fixed: HashSet<usize>,
    coupled: HashSet<usize>,
    loaded: HashSet<usize>,
    loaded_faces: HashSet<[usize; 6]>,
}

fn sorted(mut nodes: [usize; 6]) -> [usize; 6] {
    nodes.sort_unstable();
    nodes
}

impl Document {
    pub(super) fn new(preview: SolidPreview) -> Result<Self, String> {
        let mesh = &preview.domain.mesh;
        let faces = &preview.inspection.boundary;
        if mesh.points.len() > u32::MAX as usize || faces.len() > u32::MAX as usize / 4 {
            return Err("Solid mesh exceeds the viewport index range".into());
        }
        let mut triangles = Vec::with_capacity(4 * faces.len());
        let mut qualities = Vec::with_capacity(4 * faces.len());
        for face in faces {
            triangles.extend(draw_triangles(face.nodes));
            qualities.extend([preview.inspection.cells[face.cell].mean_ratio; 4]);
        }
        Ok(Self {
            points: mesh.points.iter().map(|v| Point3::new(v.x, v.y, v.z)).collect(),
            fixed: mesh.fixed.iter().copied().collect(),
            coupled: preview
                .domain
                .restraints
                .as_ref()
                .into_iter()
                .flat_map(|(_, coupled)| coupled.iter().copied())
                .collect(),
            loaded: mesh.loaded.iter().flatten().copied().collect(),
            loaded_faces: mesh.loaded.iter().copied().map(sorted).collect(),
            preview,
            triangles,
            qualities,
        })
    }

    fn node_tags(&self, node: usize) -> Vec<String> {
        let mut tags = Vec::new();
        if self.fixed.contains(&node) {
            tags.push(format!("Fixed · {}", self.preview.study.fixed));
        }
        if let Some((free, _)) = &self.preview.domain.restraints {
            let axes: Vec<_> = ["X", "Y", "Z"]
                .into_iter()
                .enumerate()
                .filter_map(|(axis, label)| (free[node] & (1 << axis) == 0).then_some(label))
                .collect();
            if !axes.is_empty() {
                tags.push(format!("Restrained {}", axes.join(", ")));
            }
        }
        if self.coupled.contains(&node) {
            tags.push("Coupled Z displacement".into());
        }
        if self.loaded.contains(&node) {
            tags.push(format!("Load · {}", self.preview.study.loaded));
        }
        tags
    }

    fn face_loaded(&self, face: usize) -> bool {
        self.loaded_faces
            .contains(&sorted(self.preview.inspection.boundary[face].nodes))
    }
}

struct Isolated {
    cell: usize,
    nodes: [usize; 10],
    points: [Point3; 10],
    triangles: Vec<[u32; 3]>,
    qualities: [f64; 16],
    exterior: [Option<usize>; 4],
}

impl Isolated {
    fn new(doc: &Document, cell: usize) -> Self {
        let nodes = doc.preview.domain.mesh.cells[cell];
        let local = forge_fea_lang::solid::cell_faces(std::array::from_fn(|i| i));
        let exterior = local.map(|face| {
            let ids = sorted(face.map(|n| nodes[n]));
            doc.preview
                .inspection
                .boundary
                .iter()
                .position(|f| f.cell == cell && sorted(f.nodes) == ids)
        });
        Self {
            cell,
            nodes,
            points: nodes.map(|n| doc.points[n]),
            exterior,
            qualities: [doc.preview.inspection.cells[cell].mean_ratio; 16],
            triangles: local.into_iter().flat_map(draw_triangles).collect(),
        }
    }
}

#[derive(Default)]
pub(super) struct Inspector {
    isolated: Option<Isolated>,
    interior_face: bool,
    revision: Option<u64>,
    view: View,
    projection: Option<Projection>,
    raster: Option<Raster>,
    center: Option<[f64; 2]>,
    zoom: f64,
    drag: Option<Pos2>,
    cell: Option<usize>,
    node: Option<usize>,
    face: Option<usize>,
    node_mode: bool,
    cell_text: String,
    /// The node ID field in Nodes mode: the probed node's, or one typed.
    node_text: String,
    sizes: [String; 3],
    /// The mesh control selected in the list (one-based).
    control: Option<usize>,
    /// The size for Size this face, mm.
    face_size: String,
    /// What the view colours by, once solved.
    shown: Shown,
    /// Draw the deformed shape, magnified by `scale` (blank: automatic).
    deformed: bool,
    scale: String,
    /// What the raster and projection were made for: redraw when it changes.
    drawn: Option<(Shown, bool, u64, u64)>,
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(super) enum Shown {
    #[default]
    Quality,
    VonMises,
    Displacement,
}

impl Shown {
    fn field(self, r: &Results) -> Option<Vec<f64>> {
        match self {
            Self::Quality => None,
            Self::VonMises => Some(r.von_mises.clone()),
            Self::Displacement => Some(r.u.iter().map(|u| u.length()).collect()),
        }
    }
    fn unit(self) -> &'static str {
        match self {
            Self::Displacement => "mm",
            _ => "MPa",
        }
    }
}

/// The magnification that shows the largest displacement at a twentieth of the part's size.
fn auto_scale(doc: &Document, r: &Results) -> f64 {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in &doc.points {
        for (k, v) in [p.x, p.y, p.z].into_iter().enumerate() {
            lo[k] = lo[k].min(v);
            hi[k] = hi[k].max(v);
        }
    }
    let size = (0..3).map(|k| hi[k] - lo[k]).fold(0., f64::max);
    let umax = r.u.iter().map(|u| u.length()).fold(0., f64::max);
    if umax > 0. && size > 0. {
        0.05 * size / umax
    } else {
        1.
    }
}

use forge_fea_lang::solid::results as numbers;

// The sheet's numbers as forge_fea_lang writes them, with the superscript minus the UI font lacks
// drawn as a raised macron: "5.0 × 10¯¹⁰".
fn on_screen(text: String) -> String {
    // (the superscript minus written as its escape: it is replaced, never drawn)
    text.replace('\u{207B}', "¯")
}

/// The sheet's numbers, legend included, to 3 significant digits (the saved report keeps 4).
fn sig(v: f64) -> String {
    on_screen(numbers::sig_digits(v, 3))
}

fn sig_digits(v: f64, digits: usize) -> String {
    on_screen(numbers::sig_digits(v, digits))
}

fn sig3(v: forge_math::Vec3) -> String {
    let big = v.x.abs().max(v.y.abs()).max(v.z.abs());
    let c = |x: f64| if x.abs() <= 1e-9 * big { "0".into() } else { sig(x) };
    format!("({}, {}, {})", c(v.x), c(v.y), c(v.z))
}

impl Inspector {
    fn select_cell(&mut self, id: Option<usize>) {
        self.cell = id;
        self.interior_face = false;
        if self.isolated.take().is_some() {
            self.reset_camera();
        }
        self.face = None;
        self.node = None;
        self.cell_text = id.map(|c| (c + 1).to_string()).unwrap_or_default();
        self.node_text.clear();
    }

    fn reset_camera(&mut self) {
        self.projection = None;
        self.raster = None;
        self.center = None;
        self.zoom = 1.;
    }

    fn reset(&mut self, revision: u64, doc: &Document) {
        if self.revision == Some(revision) {
            return;
        }
        let study = &doc.preview.study;
        *self = Self {
            revision: Some(revision),
            view: self.view,
            zoom: 1.,
            sizes: [
                study.h.to_string(),
                study.local_h.to_string(),
                study.circumferential.map(|x| x.to_string()).unwrap_or_default(),
            ],
            ..Default::default()
        };
    }
}

fn canvas(
    ui: &mut Ui,
    area: Rect,
    doc: &Document,
    results: Option<&Results>,
    state: &mut Inspector,
    places: &mut Vec<(String, Rect)>,
) {
    let pointer = ui.interact(
        area,
        ui.scope_id().with("fea-solid-mesh"),
        Sense::click_and_drag(),
    );
    let paint = ui.painter().with_clip_rect(area);
    let isolate = state.isolated.as_ref();
    let (points, triangles, qualities): (&[Point3], &[[u32; 3]], &[f64]) = match isolate {
        Some(i) => (&i.points, &i.triangles, &i.qualities),
        None => (&doc.points, &doc.triangles, &doc.qualities),
    };
    // a result changes the colours (and with the deformed shape, the places): redraw
    let shown = if results.is_some() {
        state.shown
    } else {
        Shown::Quality
    };
    let scale_bits = state.scale.trim().parse::<f64>().map_or(0, f64::to_bits);
    let key = (
        shown,
        state.deformed && results.is_some(),
        scale_bits,
        results.map_or(0, |r| r.u.len() as u64),
    );
    if state.drawn != Some(key) {
        state.drawn = Some(key);
        state.projection = None;
        state.raster = None;
    }
    let global = |local: usize| isolate.map_or(local, |i| i.nodes[local]);
    let deformed: Option<Vec<Point3>> = results.filter(|_| state.deformed).map(|r| {
        let k = state
            .scale
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.)
            .unwrap_or_else(|| auto_scale(doc, r));
        points
            .iter()
            .enumerate()
            .map(|(n, p)| {
                let u = r.u[global(n)];
                Point3::new(p.x + k * u.x, p.y + k * u.y, p.z + k * u.z)
            })
            .collect()
    });
    let drawn_points: &[Point3] = deformed.as_deref().unwrap_or(points);
    let pr = state
        .projection
        .get_or_insert_with(|| Projection::new(drawn_points, state.view));
    let size = raster_size(area, ui.input(|i| i.max_texture_side));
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
    match results.and_then(|r| shown.field(r)) {
        Some(field) => {
            let (lo, hi) = field
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &v| {
                    (a.min(v), b.max(v))
                });
            let span = (hi - lo).max(f64::MIN_POSITIVE);
            let fills: Vec<Color32> = triangles
                .iter()
                .map(|t| {
                    let mean = t.iter().map(|&n| field[global(n as usize)]).sum::<f64>() / 3.;
                    super::gui_fea_view::ramp((mean - lo) / span)
                })
                .collect();
            raster.draw_filled(ui.ctx(), triangles, &fills, pr);
        }
        None => raster.draw(ui.ctx(), triangles, qualities, pr),
    }
    if pointer.drag_started() {
        state.drag = ui.input(|i| i.pointer.press_origin());
    }
    let drag = state
        .drag
        .zip(ui.input(|i| i.pointer.latest_pos()))
        .map_or(Vec2::ZERO, |(a, b)| b - a);
    let image_rect = area.translate(drag);
    if let Some(tex) = &raster.texture {
        paint.image(
            tex.id(),
            image_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
            Color32::WHITE,
        );
        if let Some((offset, _)) = raster.sample(None) {
            let p = Pos2::new(
                area.left() + ((offset % size[0]) as f32 + 0.5) * area.width() / size[0] as f32,
                area.top() + ((offset / size[0]) as f32 + 0.5) * area.height() / size[1] as f32,
            );
            note(places, "sample", Rect::from_center_size(p, Vec2::splat(2.)));
        }
        if pointer.clicked()
            && let Some(pos) = pointer.interact_pointer_pos()
        {
            let triangle = raster.pick(pos, area).map(|id| id - 1);
            let picked_face = triangle.map(|t| t / 4);
            state.face = picked_face.and_then(|face| match isolate {
                Some(i) => i.exterior[face],
                None => Some(face),
            });
            state.interior_face = picked_face.is_some() && state.face.is_none();
            state.cell = picked_face
                .map(|f| isolate.map_or_else(|| doc.preview.inspection.boundary[f].cell, |i| i.cell));
            state.cell_text = state.cell.map(|i| (i + 1).to_string()).unwrap_or_default();
            state.node = triangle.filter(|_| state.node_mode).and_then(|t| {
                triangles[t]
                    .map(|n| n as usize)
                    .into_iter()
                    .min_by(|a, b| {
                        let distance = |n: usize| raster.screen(pr.nodes[n], area).distance_sq(pos);
                        distance(*a).total_cmp(&distance(*b)).then_with(|| a.cmp(b))
                    })
                    .map(|local| isolate.map_or(local, |i| i.nodes[local]))
            });
            // a node probe on the whole mesh selects the node alone: the face it was picked
            // through says nothing of it (an isolated element stays, it is the context)
            if state.node_mode && isolate.is_none() {
                state.cell = None;
                state.face = None;
                state.interior_face = false;
                state.cell_text.clear();
            }
            state.node_text = state.node.map(|n| (n + 1).to_string()).unwrap_or_default();
        }
        if let Some(c) = state.cell {
            let nodes = doc.preview.domain.mesh.cells[c];
            let point = |local: usize| {
                raster.screen(
                    pr.nodes[if isolate.is_some() { local } else { nodes[local] }],
                    image_rect,
                )
            };
            // VTK quadratic tetrahedron edge order.
            for (i, (a, b)) in [(0, 1), (1, 2), (2, 0), (0, 3), (1, 3), (2, 3)]
                .into_iter()
                .enumerate()
            {
                let m = point(i + 4);
                for end in [a, b] {
                    paint.line_segment([point(end), m], Stroke::new(1.6, SELECTION));
                }
            }
        }
        if let Some(n) = state.node {
            let local = match isolate {
                Some(i) => i.nodes.iter().position(|id| *id == n),
                None => Some(n),
            };
            if let Some(local) = local {
                paint.circle_filled(raster.screen(pr.nodes[local], image_rect), 4., SELECTION);
            }
        }
    }
    if pointer.drag_stopped() {
        state.center = Some(raster.panned_center(drag, area));
        state.drag = None;
        ui.ctx().request_repaint();
    }
}

pub(super) fn show(
    ui: &mut Ui,
    rect: Rect,
    s: &mut Session,
    places: &mut Vec<(String, Rect)>,
) -> Option<Action> {
    if rect.width() < 10. || rect.height() < 10. {
        return None;
    }
    let (area, panel) = panes(rect);
    ui.painter().rect_filled(rect, 0., ui.visuals().panel_fill);
    ui.painter().rect_filled(area, 0., BACKGROUND);
    note(places, "mesh", area);
    let undo = s.can_undo();
    let redo = s.can_redo();
    let dirty = s.dirty();
    let saving = s.saving();
    let status = s.status().to_owned();
    let doc = s.solid.as_ref().filter(|_| !s.pending && s.error.is_none());
    let state = &mut s.solid_inspector;
    if let Some(doc) = doc {
        state.reset(s.revision, doc);
        let results = s.results.as_ref().filter(|r| r.0 == s.revision).map(|r| &*r.1);
        canvas(ui, area, doc, results, state, places);
    } else {
        ui.painter().text(
            area.center(),
            egui::Align2::CENTER_CENTER,
            if s.pending {
                "Preparing solid mesh…"
            } else {
                "Mesh unavailable"
            },
            egui::FontId::proportional(15.),
            Color32::WHITE,
        );
    }
    let mut action = None;
    ui.scope_builder(
        egui::UiBuilder::new()
            .id_salt("fea-solid-controls")
            .max_rect(panel)
            .layout(egui::Layout::top_down(egui::Align::Min)),
        |ui| {
            ui.set_clip_rect(panel);
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.heading("Solid mesh");
                if let Some(doc) = doc {
                    let p = &doc.preview;
                    let mesh = &p.domain.mesh;
                    let grouped = super::gui_fea_view::grouped;
                    ui.label(format!(
                        "{} nodes · {} Tet10 elements",
                        grouped(mesh.points.len()),
                        grouped(mesh.cells.len())
                    ));
                    ui.label(format!("{} exterior faces", grouped(p.inspection.boundary.len())));
                    // how the solve will run: the free unknowns, and the method that size takes
                    let (unknowns, tied) = match &p.domain.restraints {
                        Some((free, tied)) => (
                            free.iter().map(|m| m.count_ones() as usize).sum::<usize>(),
                            !tied.is_empty(),
                        ),
                        None => (
                            3 * (mesh.points.len() - mesh.fixed.len().min(mesh.points.len())),
                            false,
                        ),
                    };
                    let r = ui.label(format!(
                        "{} unknowns · solves {}",
                        grouped(unknowns),
                        forge_fea_lang::solve_method(unknowns, tied)
                    ));
                    note(places, "solver", r.rect);
                    // Solve (the ribbon's), then the results: what is coloured, the deformed
                    // shape, the legend and the numbers a person reads
                    if control(ui, places, "solve", "Solve", !s.solving) {
                        action = Some(Action::Solve(s.revision));
                    }
                    if s.solving {
                        ui.label("Solving…");
                    }
                    if let Some((_, r, seconds)) = s.results.as_ref().filter(|r| r.0 == s.revision) {
                        ui.separator();
                        ui.label(egui::RichText::new("Results").strong());
                        ui.horizontal_wrapped(|ui| {
                            for (key, label, shown) in [
                                ("show-quality", "Mesh quality", Shown::Quality),
                                ("show-von-mises", "Von Mises", Shown::VonMises),
                                ("show-displacement", "Displacement", Shown::Displacement),
                            ] {
                                let b = ui.selectable_label(state.shown == shown, label);
                                note(places, key, b.rect);
                                if b.clicked() {
                                    state.shown = shown;
                                }
                            }
                        });
                        if let Some(field) = state.shown.field(r) {
                            let (lo, hi) = field
                                .iter()
                                .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &v| {
                                    (a.min(v), b.max(v))
                                });
                            let unit = state.shown.unit();
                            super::gui_fea_view::legend(
                                ui,
                                places,
                                &format!("{} {unit}", sig_digits(lo, 3)),
                                &format!("{} {unit}", sig_digits(hi, 3)),
                            );
                        }
                        ui.horizontal(|ui| {
                            let b = ui.checkbox(&mut state.deformed, "Deformed shape ×");
                            note(places, "deformed", b.rect);
                            let field = ui.add_enabled(
                                state.deformed,
                                egui::TextEdit::singleline(&mut state.scale)
                                    .desired_width(70.)
                                    .hint_text(sig(auto_scale(doc, r))),
                            );
                            note(places, "deform-scale", field.rect);
                            if state.scale.trim().is_empty() {
                                super::gui_fea_view::caption(ui, "(auto)");
                            }
                        });
                        let argmax = |v: &[f64]| {
                            v.iter()
                                .enumerate()
                                .fold(
                                    (0, f64::NEG_INFINITY),
                                    |(i, m), (j, &x)| if x > m { (j, x) } else { (i, m) },
                                )
                        };
                        let (n_vm, vm) = argmax(&r.von_mises);
                        let mags: Vec<f64> = r.u.iter().map(|u| u.length()).collect();
                        let (n_u, um) = argmax(&mags);
                        let row = ui.label(format!("Max von Mises {} MPa · node {}", sig(vm), n_vm + 1));
                        note(places, "result-max-stress", row.rect);
                        ui.label(format!("Max displacement {} mm · node {}", sig(um), n_u + 1));
                        ui.label(format!("Reaction {} N", sig3(r.reaction)));
                        super::gui_fea_view::caption(
                            ui,
                            &format!(
                                "Solved in {seconds:.1} s{} · free residual {} N",
                                r.iterative
                                    .map_or(String::new(), |(it, _)| format!(" · {it} CG iterations")),
                                sig_digits(r.free_residual_n, 2)
                            ),
                        );
                    }
                    ui.horizontal_wrapped(|ui| {
                        for (key, text, v) in [
                            ("iso", "Iso", View::Iso),
                            ("xy", "XY", View::Xy),
                            ("xz", "XZ", View::Xz),
                            ("yz", "YZ", View::Yz),
                        ] {
                            if super::gui_fea_view::toggle(ui, places, key, text, state.view == v)
                                && state.view != v
                            {
                                state.view = v;
                                state.projection = None;
                                state.center = None;
                                state.zoom = 1.;
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        if control(ui, places, "out", "−", state.zoom > 0.125) {
                            state.zoom = (state.zoom / 1.6).max(0.125);
                        }
                        if control(ui, places, "in", "+", state.zoom < 1e6) {
                            state.zoom = (state.zoom * 1.6).min(1e6);
                        }
                        if control(ui, places, "fit", "Fit", true) {
                            state.zoom = 1.;
                            state.center = None;
                        }
                    });
                    ui.horizontal(|ui| {
                        for (key, label, mode) in [("elements", "Elements", false), ("nodes", "Nodes", true)]
                        {
                            let b = ui.selectable_label(state.node_mode == mode, label);
                            note(places, key, b.rect);
                            if b.clicked() {
                                state.node_mode = mode;
                                state.node = None;
                            }
                        }
                    });
                    if state.node_mode {
                        super::gui_fea_view::caption(
                            ui,
                            "Click a face to select its nearest displayed node.",
                        );
                    }
                    if state.node_mode {
                        ui.horizontal(|ui| {
                            let input = ui.add(
                                egui::TextEdit::singleline(&mut state.node_text)
                                    .desired_width(96.)
                                    .hint_text("Node ID"),
                            );
                            note(places, "node-id", input.rect);
                            let id = state
                                .node_text
                                .parse::<usize>()
                                .ok()
                                .filter(|n| (1..=mesh.points.len()).contains(n));
                            if control(ui, places, "select-node", "Select", id.is_some())
                                && let Some(n) = id
                            {
                                state.node = Some(n - 1);
                                if state.isolated.is_none() {
                                    state.cell = None;
                                    state.face = None;
                                    state.interior_face = false;
                                    state.cell_text.clear();
                                }
                            }
                            if control(ui, places, "worst", "Worst", true) {
                                state.select_cell(Some(p.inspection.worst_cell));
                            }
                        });
                    } else {
                        ui.horizontal(|ui| {
                            let input = ui.add(
                                egui::TextEdit::singleline(&mut state.cell_text)
                                    .desired_width(96.)
                                    .hint_text("Tet10 ID"),
                            );
                            note(places, "element-id", input.rect);
                            let id = state
                                .cell_text
                                .parse::<usize>()
                                .ok()
                                .filter(|n| (1..=mesh.cells.len()).contains(n));
                            if control(ui, places, "select-element", "Select", id.is_some()) {
                                state.select_cell(id.map(|v| v - 1));
                            }
                            if control(ui, places, "worst", "Worst", true) {
                                state.select_cell(Some(p.inspection.worst_cell));
                            }
                        });
                    }
                    // the probed node's values beside the picker that drives it; then the
                    // CalculiX comparison and the report
                    if let Some((_, r, _)) = s.results.as_ref().filter(|r| r.0 == s.revision) {
                        // the picked node's values: click a face in Nodes mode
                        if let Some(n) = state.node {
                            let u = r.u[n];
                            let row = ui.strong(format!("Node {} result", n + 1));
                            note(places, "probe", row.rect);
                            ui.label(format!("Von Mises {} MPa", sig(r.von_mises[n])));
                            ui.label(format!("Displacement {} mm {}", sig(u.length()), sig3(u)));
                        } else {
                            super::gui_fea_view::caption(
                                ui,
                                "Pick Nodes, then click the part to probe a node.",
                            );
                        }
                        // the same deck run by CalculiX, a separate program, and the two answers;
                        // and all of it as a report
                        ui.separator();
                        ui.horizontal_wrapped(|ui| {
                            if control(
                                ui,
                                places,
                                "compare-calculix",
                                "Compare with CalculiX",
                                s.calculix && !s.comparing,
                            ) {
                                action = Some(Action::CompareCalculix(s.revision));
                            }
                            if control(ui, places, "save-report", "Save Report", !s.comparing) {
                                action = Some(Action::SaveReport(s.revision));
                            }
                        });
                        if !s.calculix {
                            super::gui_fea_view::caption(
                                ui,
                                if cfg!(target_arch = "wasm32") {
                                    "CalculiX runs as a separate program, so only in the desktop app."
                                } else {
                                    "Install CalculiX (ccx), or set FORGE_CCX to its program, to compare."
                                },
                            );
                        } else if s.comparing {
                            ui.label("Running CalculiX…");
                        } else if let Some((_, c)) = s.comparison.as_ref().filter(|c| c.0 == s.revision) {
                            let verdict = if c.max_over_peak() < 1e-4 {
                                "Agrees"
                            } else {
                                "Differs"
                            };
                            let row = ui.strong(format!("{verdict} with CalculiX"));
                            note(places, "calculix-result", row.rect);
                            ui.label(format!(
                                "Max displacement differs by {} mm",
                                sig_digits(c.max_difference_mm, 2)
                            ));
                            ui.label(format!(
                                "{} of the peak · relative L2 {}",
                                sig_digits(c.max_over_peak(), 2),
                                sig_digits(c.relative_l2, 2)
                            ));
                            ui.label(format!(
                                "Reactions differ by {} N",
                                sig_digits((c.reaction - c.reaction_ccx).length(), 2)
                            ));
                            ui.label(
                                egui::RichText::new(format!(
                                    "Same input file as the CLI's solid export · CalculiX {:.1} s, one thread",
                                    c.seconds
                                ))
                                .small()
                                .weak(),
                            )
                            .on_hover_text("forgecad fea STUDY --solid-deck FILE.inp");
                        }
                    }
                    let isolating = state.isolated.is_some();
                    if control(
                        ui,
                        places,
                        "isolate",
                        if isolating {
                            "Show full mesh"
                        } else {
                            "Isolate selected Tet10"
                        },
                        isolating || state.cell.is_some(),
                    ) {
                        state.isolated = if isolating {
                            None
                        } else {
                            state.cell.map(|c| Isolated::new(doc, c))
                        };
                        state.interior_face = false;
                        state.face = None;
                        state.node = None;
                        state.reset_camera();
                    }
                    if let Some(i) = &state.isolated {
                        ui.label(format!("Isolated Tet10 {}", i.cell + 1));
                    }
                    if control(ui, places, "split", "Split selected Tet10", state.cell.is_some())
                        && let Some(c) = state.cell
                    {
                        action = Some(Action::SplitTet(c, s.revision));
                    }
                    if let Some(active) = &p.study.active_case {
                        ui.label("Load case");
                        ui.horizontal_wrapped(|ui| {
                            for name in &p.study.case_names {
                                let b = ui.selectable_label(name == active, name);
                                note(places, &format!("case:{name}"), b.rect);
                                if b.clicked() && name != active {
                                    action = Some(Action::SolidCase(name.clone(), s.revision));
                                }
                            }
                        });
                    }
                    for (i, field, label, key, button, value) in [
                        (0, "size_mm", "Global size (mm)", "size", "apply", Some(p.study.h)),
                        (
                            1,
                            "local_mm",
                            "Local size (mm)",
                            "local-size",
                            "apply-local",
                            p.study.refine.as_ref().map(|_| p.study.local_h),
                        ),
                        (
                            2,
                            "circumferential_mm",
                            "Circumferential size (mm)",
                            "circ-size",
                            "apply-circ",
                            p.study.circumferential,
                        ),
                    ] {
                        if let Some(value) = value {
                            ui.label(label);
                            ui.horizontal(|ui| {
                                let b = ui
                                    .add(egui::TextEdit::singleline(&mut state.sizes[i]).desired_width(78.));
                                note(places, key, b.rect);
                                let input = state.sizes[i]
                                    .parse::<f64>()
                                    .ok()
                                    .filter(|x| x.is_finite() && *x > 0. && *x != value);
                                if control(ui, places, button, "Apply", input.is_some())
                                    && let Some(x) = input
                                {
                                    action = Some(Action::SolidSize(field, x, s.revision));
                                }
                            });
                        }
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    if control(ui, places, "undo", "Undo", undo) {
                        action = Some(Action::Undo);
                    }
                    if control(ui, places, "redo", "Redo", redo) {
                        action = Some(Action::Redo);
                    }
                    if control(ui, places, "save", "Save", dirty && !saving) {
                        action = Some(Action::Save);
                    }
                });
                // a save is said in the status bar; the sheet keeps what needs attention
                if !status.starts_with("Saved ") && !status.starts_with("Solved in ") {
                    ui.label(status);
                }
                if let Some(doc) = doc {
                    let p = &doc.preview;
                    if let Some(c) = state.cell {
                        let q = &p.inspection.cells[c];
                        ui.separator();
                        let label = ui.strong(format!("Tet10 {}", c + 1));
                        note(places, "selected", label.rect);
                        ui.label(format!("Corner mean ratio {:.4}", q.mean_ratio));
                        ui.label(format!(
                            "Minimum sampled scaled Jacobian {:.4}",
                            q.min_scaled_jacobian
                        ));
                        let ids = p.domain.mesh.cells[c].map(|n| (n + 1).to_string());
                        ui.label(format!("Nodes {}", ids.join(", ")));
                        if let Some(face) = state.face {
                            if doc.face_loaded(face) {
                                ui.label(format!("Loaded face · {}", p.study.loaded));
                            } else {
                                ui.label("Exterior face");
                            }
                            // a face size, anchored at this triangle's centre on the CAD face
                            let corners = p.inspection.boundary[face].nodes;
                            let mut c = forge_math::Vec3::ZERO;
                            for &n in &corners[..3] {
                                c += doc.points[n].to_vec();
                            }
                            let at = forge_math::Point3::new(c.x / 3., c.y / 3., c.z / 3.);
                            ui.horizontal(|ui| {
                                ui.label("Face size (mm)");
                                let r = ui.add(
                                    egui::TextEdit::singleline(&mut state.face_size)
                                        .desired_width(70.)
                                        .hint_text(format!("{}", p.study.h / 2.)),
                                );
                                note(places, "face-size", r.rect);
                            });
                            let size = if state.face_size.trim().is_empty() {
                                Some(p.study.h / 2.)
                            } else {
                                state
                                    .face_size
                                    .trim()
                                    .parse::<f64>()
                                    .ok()
                                    .filter(|v| v.is_finite() && *v > 0.)
                            };
                            if control(ui, places, "size-face", "Size this face", size.is_some()) {
                                action = size.map(|size| {
                                    Action::AddControl(
                                        forge_fea_lang::mesh_control::Control {
                                            kind: forge_fea_lang::mesh_control::Kind::FaceSize { size },
                                            at,
                                        },
                                        s.revision,
                                    )
                                });
                            }
                        }
                        if state.interior_face {
                            let label = ui.label("Interior face");
                            note(places, "interior-face", label.rect);
                        }
                        if let Some(n) = state.node {
                            let v = doc.points[n];
                            let label = ui.strong(format!("Node {}", n + 1));
                            note(places, "selected-node", label.rect);
                            ui.label(format!("({:.5}, {:.5}, {:.5}) mm", v.x, v.y, v.z));
                            for tag in doc.node_tags(n) {
                                ui.label(tag);
                            }
                        }
                    }
                    ui.separator();
                    if let Some(remove) =
                        super::gui_fea_view::controls_list(ui, places, &p.domain.controls, &mut state.control)
                    {
                        action = Some(Action::RemoveControl(remove, s.revision));
                    }
                    ui.label(format!("Domain {}", p.study.domain));
                    if let Some(refine) = &p.study.refine {
                        ui.label(format!("Local refinement · {refine}"));
                    }
                    // the source part by its file name; the whole path on hover
                    let name = p.part.file_name().map_or_else(
                        || p.part.display().to_string(),
                        |n| n.to_string_lossy().into_owned(),
                    );
                    ui.label(format!("Source part · {name}"))
                        .on_hover_text(p.part.display().to_string());
                    if control(ui, places, "open-source", "Open source CAD", true) {
                        action = Some(Action::OpenDocument(p.part.display().to_string()));
                    }
                }
            });
        },
    );
    action
}

#[cfg(target_arch = "wasm32")]
pub(super) fn ui_state(s: &Session) -> forge_agent::json::Json {
    use forge_agent::json::Json;
    let d = s.solid.as_ref().filter(|_| !s.pending && s.error.is_none());
    let p = d.map(|d| &d.preview);
    let i = &s.solid_inspector;
    let valid = d.is_some() && i.revision == Some(s.revision);
    let selected = i.cell.filter(|_| valid);
    let integer = |n: Option<usize>| n.map_or(Json::Null, |n| Json::Num(n as f64));
    Json::obj(vec![
        (
            "controls",
            p.map_or(Json::Null, |p| {
                super::gui_fea_view::controls_json(&p.domain.controls)
            }),
        ),
        ("kind", "solid".into()),
        ("path", s.path.clone().into()),
        ("revision", Json::Num(s.revision as f64)),
        ("pending", s.pending.into()),
        ("dirty", s.dirty().into()),
        ("saving", s.saving().into()),
        ("status", s.status().into()),
        ("error", s.error.clone().map_or(Json::Null, Json::Str)),
        (
            "quality_issue",
            p.and_then(|p| p.quality_issue.clone())
                .map_or(Json::Null, Json::Str),
        ),
        ("nodes", integer(p.map(|p| p.domain.mesh.points.len()))),
        ("elements", integer(p.map(|p| p.domain.mesh.cells.len()))),
        ("exterior_faces", integer(p.map(|p| p.inspection.boundary.len()))),
        ("worst_element", integer(p.map(|p| p.inspection.worst_cell + 1))),
        ("selected_element", integer(selected.map(|c| c + 1))),
        ("selected_node", integer(i.node.filter(|_| valid).map(|n| n + 1))),
        (
            "selected_face_loaded",
            d.zip(i.face.filter(|_| valid))
                .map_or(Json::Null, |(d, f)| d.face_loaded(f).into()),
        ),
        (
            "part",
            p.map_or(Json::Null, |p| p.part.display().to_string().into()),
        ),
        ("size_mm", p.map_or(Json::Null, |p| Json::Num(p.study.h))),
        ("solving", s.solving.into()),
        ("comparing", s.comparing.into()),
        ("calculix", s.calculix.into()),
        (
            "max_von_mises",
            s.results
                .as_ref()
                .filter(|r| r.0 == s.revision)
                .map_or(Json::Null, |r| {
                    format!("{:?}", r.1.von_mises.iter().fold(0., |m: f64, &v| m.max(v))).into()
                }),
        ),
        ("shown", format!("{:?}", s.solid_inspector.shown).into()),
        ("deformed", s.solid_inspector.deformed.into()),
        (
            "local_mm",
            p.filter(|p| p.study.refine.is_some())
                .map_or(Json::Null, |p| Json::Num(p.study.local_h)),
        ),
        (
            "circumferential_mm",
            p.and_then(|p| p.study.circumferential)
                .map_or(Json::Null, Json::Num),
        ),
        (
            "active_case",
            p.and_then(|p| p.study.active_case.clone())
                .map_or(Json::Null, Json::Str),
        ),
        (
            "isolated_element",
            integer(i.isolated.as_ref().filter(|_| valid).map(|iso| iso.cell + 1)),
        ),
        (
            "rasterized",
            (valid && i.raster.as_ref().is_some_and(|r| r.texture.is_some())).into(),
        ),
        // what the drawn texture shows: a shot waits for this, not for the sheet
        (
            "drawn",
            i.drawn
                .filter(|_| valid && i.raster.as_ref().is_some_and(|r| r.texture.is_some()))
                .map_or(Json::Null, |(shown, deformed, _, _)| {
                    format!("{shown:?}{}", if deformed { " deformed" } else { "" }).into()
                }),
        ),
    ])
}
