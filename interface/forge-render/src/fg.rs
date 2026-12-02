//! Forge (.fg) parts in the app: the source, typed edits applied through forge-lang, and a worker
//! that keeps the build's stages from run to run (as `fg serve` does), so a rebuild starts at the
//! first feature that changed and an unchanged one costs milliseconds.

use crate::live::Mesher;
use crate::livegpu::Delta;
use crate::mesh::PartMesh;
use crate::plat::Instant;
use crate::render::{self, Entity, Renderer, part_info};
use crate::scene::{Placement, Scene};
use crate::shell::fg::{DimRow, FeatRow, From, Issue, ParamRow, Severity, Status};
use crate::tess;
use forge_lang::build::Cache;
use forge_lang::edit::{self, Reach};
use forge_lang::error::{Error, Op, Warning};
use forge_lang::eval::Value;
use forge_lang::values::{Dim, Src};
use forge_lang::{Measure, Options, Run, Timings};
use forge_math::ipow::Powi as _;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

/// What the worker makes a part's view with: natively, and in the single-threaded browser build,
/// the GPU itself. In the threaded browser build the worker runs on another thread, where the
/// page's WebGPU objects can't go: there it is a mark that a view is wanted, and the worker hands
/// back the view's parts and scene for the host to put on the GPU (`view_on`).
#[cfg(not(all(target_arch = "wasm32", target_feature = "atomics")))]
pub type Gpu = (wgpu::Device, wgpu::Queue, wgpu::AdapterInfo);
#[cfg(all(target_arch = "wasm32", target_feature = "atomics"))]
#[derive(Clone, Copy)]
pub struct Gpu;

/// A view as the worker makes it: a renderer, or (threaded browser build) what to make one of.
#[cfg(not(all(target_arch = "wasm32", target_feature = "atomics")))]
pub type ViewMade = (Renderer, Scene);
#[cfg(all(target_arch = "wasm32", target_feature = "atomics"))]
pub struct ViewMade(Vec<PartMesh>, Scene);

/// The GPU as the host hands it to a session.
pub fn gpu_of(device: &wgpu::Device, queue: &wgpu::Queue, adapter: &wgpu::AdapterInfo) -> Gpu {
    #[cfg(not(all(target_arch = "wasm32", target_feature = "atomics")))]
    {
        (device.clone(), queue.clone(), adapter.clone())
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "atomics"))]
    {
        let _ = (device, queue, adapter);
        Gpu
    }
}

/// A view of these parts in this scene, on the GPU the session was given.
fn make_view(gpu: Gpu, parts: Vec<PartMesh>, scene: Scene) -> ViewMade {
    #[cfg(not(all(target_arch = "wasm32", target_feature = "atomics")))]
    {
        let (device, queue, adapter) = gpu;
        let r = Renderer::new(
            device,
            queue,
            adapter,
            render::OFFSCREEN,
            (16, 16),
            &parts,
            &scene,
        );
        (r, scene)
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "atomics"))]
    {
        let _ = gpu;
        ViewMade(parts, scene)
    }
}

/// The worker's view on the host's GPU.
pub fn view_on(
    v: ViewMade,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    adapter: &wgpu::AdapterInfo,
) -> (Renderer, Scene) {
    #[cfg(not(all(target_arch = "wasm32", target_feature = "atomics")))]
    {
        let _ = (device, queue, adapter);
        v
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "atomics"))]
    {
        let ViewMade(parts, scene) = v;
        let r = Renderer::new(
            device.clone(),
            queue.clone(),
            adapter.clone(),
            render::OFFSCREEN,
            (16, 16),
            &parts,
            &scene,
        );
        (r, scene)
    }
}

/// A text to build: its sequence number, the text, and whether an assembly runs its checks (the
/// overlap check and its expects).
pub type Job = (u64, String, bool);

// plain data, so the shell has it for the browser too
pub use crate::shell::asmdrag::Drive;

/// What the worker is given: a text to build, or drives set straight in the kept solve.
#[derive(Clone)]
enum Work {
    Text(Job),
    Drive(u64, Vec<Drive>),
}

/// The browser's end of part, shared with the build thread: the statement builds stop after.
type Until = Arc<std::sync::Mutex<Option<String>>>;

/// A placement's rows from a pose: the frame's axes as columns, its origin last.
pub fn rows_of(f: &forge_math::Frame) -> crate::scene::Rows {
    let (x, y, z, o) = (f.x().get(), f.y().get(), f.z().get(), f.origin);
    [
        [x.x as f32, y.x as f32, z.x as f32, o.x as f32],
        [x.y as f32, y.y as f32, z.y as f32, o.y as f32],
        [x.z as f32, y.z as f32, z.z as f32, o.z as f32],
    ]
}

/// One part occurrence of an assembly: its path, part file, and its placement (none when the
/// part has no solid to draw).
#[derive(Clone, Debug, PartialEq)]
pub struct Occ {
    pub path: String,
    pub file: String,
    pub placement: Option<usize>,
    /// Its part's thermoform moulds, placed with it, drawn when their row's eye says.
    pub tooling: Option<usize>,
    /// Its part's own material (the part document's `props(material:)`), for its look.
    pub material: Option<String>,
}

/// An assembly's solve for the screen and the panel. Each distinct part is meshed once (by its
/// content) and drawn at every occurrence.
#[derive(Clone, Debug, Default)]
pub struct AsmView {
    pub occ: Vec<Occ>,
    /// Each placement's mesh (an index into the meshes so far) and pose.
    pub placed: Vec<(usize, crate::scene::Rows)>,
    /// Meshes new since the last build, by index.
    pub meshes: Vec<(usize, PartMesh)>,
    /// Which meshes are placed where changed: every mesh so far, for the host to make the view
    /// again (the worker holds no GPU after the first: a device kept on a thread outlives the
    /// driver at exit).
    pub restage: Option<Vec<PartMesh>>,
    /// Whose meshes `restage` holds, and how many (`AsmMeshes::lineage`).
    pub lineage: (u64, usize),
    pub joints: Vec<forge_lang::asm::JointOut>,
    pub mobility: usize,
    pub bom: Vec<(String, usize)>,
    /// The BOM's lines, flat and top level, and the columns and level the document asks for.
    pub bom_lines: std::sync::Arc<[Vec<forge_lang::bom::Line>; 2]>,
    pub bom_spec: forge_lang::bom::Spec,
    pub explodes: Vec<forge_lang::explode::View>,
    pub expects: Vec<forge_lang::asm::ExpectOut>,
    /// The overlap check's counts, when it ran: interferences, intended contacts.
    pub overlap: Option<(usize, usize)>,
    pub timings: forge_lang::asm::AsmTimings,
    /// Distinct parts and how many were meshed this time.
    pub parts: usize,
    pub meshed: usize,
    /// Each mesh's box in its own space, by index.
    pub boxes: Vec<crate::explode::Aabb>,
    /// The grounded top-level instances.
    pub grounded: Vec<String>,
    /// Every occurrence and link through subassemblies, as the documents write them.
    pub insts: Vec<forge_lang::asm::InstOut>,
    pub links: Vec<forge_lang::asm::LinkOut>,
    /// Where each link's two ends are in the world, solved.
    pub link_at: Vec<[Option<forge_math::Frame>; 2]>,
    /// Each top-level instance's pose: where a subassembly's origin is.
    pub poses: Vec<(String, forge_math::Frame)>,
    pub inspect: Arc<crate::gui::gui_inspect::InspectData>,
    /// The part files with a thermoform, as the occurrences name them.
    pub thermo_files: Vec<String>,
    /// Each body of the file and the features that made it (a body component's tree).
    pub body_chains: Vec<(String, Vec<String>)>,
    /// The wire harnesses, routed (tubes in the world).
    pub harnesses: Vec<forge_lang::harness::HarnessOut>,
    /// Each harness piece's placement: (harness, piece, placement).
    pub harness_placed: Vec<(usize, HarnessPiece, usize)>,
}

/// What one build gave: the panel's data, and the mesh when the part's shape changed.
pub struct Built {
    pub seq: u64,
    pub ok: bool,
    pub feats: Vec<FeatRow>,
    pub params: Vec<ParamRow>,
    /// The part family's table, if it has one.
    pub configs: Option<Box<forge_lang::configs::Table>>,
    pub issues: Vec<Issue>,
    pub measure: Option<Measure>,
    pub timings: Timings,
    pub rebuilt: usize,
    pub reused: usize,
    /// The part's new mesh; none when the part is the one already shown, or didn't build.
    pub mesh: Option<PartMesh>,
    /// What of `mesh` the view could not draw (Some with every mesh replaced, None otherwise).
    pub undrawn: Option<crate::shell::fg::Undrawn>,
    /// The faces the build changed, for the screen at once (the whole mesh follows).
    pub delta: Option<Delta>,
    /// When `mesh` is new: the flat pattern of the part's first sheet; none without one.
    pub flat: Option<PartMesh>,
    /// Each sheet metal part: its id, how many bends, and its flat pattern as DXF.
    pub sheets: Vec<SheetInfo>,
    /// Each thermoform's panel row and its wall-thickness map (world triangles).
    pub thermos: Vec<(crate::shell::thermo::ThermoRow, crate::thermo_view::Gfx)>,
    /// The document's camera paths, when this build read them (None: unchanged).
    pub campaths: Option<Vec<forge_lang::campath::CamPath>>,
    /// The document's looks on faces (`look(..)`), when this build read them.
    pub looks: Option<Vec<forge_lang::look::LookOut>>,
    /// The document's lights, when this build read them (the outer None: unchanged).
    pub lights: Option<Option<forge_lang::lights::DocLights>>,
    /// The first build's renderer and scene: pipelines are dear, made here and never in a frame.
    pub view: Option<ViewMade>,
    /// What Forge names each face and edge, when the text changed since the last.
    pub anchors: Option<Arc<AnchorView>>,
    /// An assembly's solve: occurrences, poses, joints, BOM, checks.
    pub asm: Option<AsmView>,
    /// The worker's time for it: the build, and the mesh.
    pub build_ms: f64,
    pub mesh_ms: f64,
    /// The weldments' cut list, when this build has one to say (none: the last one stands).
    pub cutlist: Option<crate::shell::weld_ui::CutList>,
    /// The exact bodies and iProperties behind it, for Measure and the physical properties.
    pub inspect: Option<Arc<crate::gui::gui_inspect::InspectData>>,
    /// The last build's mesh of the same file (nothing it read has changed), shown while this
    /// one builds: the build it stands for is still to come.
    pub preview: bool,
    /// The checks ran (measures, expects, a thermoform's walls); else they follow in another.
    pub checked: bool,
    /// The part's decals as the view draws them (`decal.rs`); none: the last ones stand.
    pub decals: Option<crate::decal::Decals>,
}

impl Built {
    /// The status line's words for the build: the short state first (valid, the volume in
    /// `sys`'s units, the faces), the details after, so a narrow status bar's cut takes those.
    pub fn summary(&self, sys: crate::shell::ux::System) -> String {
        if self.preview {
            return "opening: the last build on screen while it builds".into();
        }
        if !self.checked {
            return "built; checking".into();
        }
        let mut s = match &self.measure {
            Some(m) => format!(
                "{} · {} · {} faces · ",
                if m.problems == 0 {
                    "valid"
                } else {
                    "Not a valid solid"
                },
                crate::shell::ux::show(m.volume, crate::shell::ux::Qty::Volume, sys),
                m.faces
            ),
            None if self.ok => "nothing built · ".into(),
            None => "not built · ".into(),
        };
        s.push_str(&format!(
            "rebuilt {}, reused {} · {:.1} ms",
            self.rebuilt,
            self.reused,
            self.build_ms + self.mesh_ms
        ));
        s
    }
}

/// Each face and edge of the part (in the mesh's entity order, which is the body's) as Forge
/// names it, if anything does; the planes a sketch on one is drawn in; the sketches.
#[derive(Clone, Debug, Default)]
pub struct AnchorView {
    pub faces: Vec<Option<String>>,
    pub edges: Vec<Option<String>>,
    /// Each face's and edge's own name in the body (the kernel's, which a rebuild keeps for the
    /// same face whatever number it gets): what a selection is found again by.
    pub face_names: Vec<forge_topo::Name>,
    pub edge_names: Vec<forge_topo::Name>,
    /// How many faces each face anchor names.
    pub sizes: HashMap<String, usize>,
    pub planes: HashMap<String, forge_math::Frame>,
    pub sketches: Vec<forge_lang::anchors::SketchRefs>,
    /// Sheet edges a flange can stand on, with the part's edges (by index) each is.
    pub sheet_edges: Vec<(String, Vec<usize>)>,
    /// Each face and edge anchored, by its name: an occurrence of this document's own bodies in
    /// the posed view is named through these (its faces are the model's).
    pub by_face: HashMap<forge_topo::Name, String>,
    pub by_edge: HashMap<forge_topo::Name, String>,
    /// The faces (by index) of each feature's role anchors, by their text (`boss.faces`,
    /// `boss.end`): what a browser row lights, and where its number's arrow stands.
    pub role_faces: HashMap<String, Vec<u32>>,
}

/// An entity of the body `old` names, in the body `new` names: the one face or edge with the same
/// name in both (the kernel's own, kept for the same face across a rebuild), else none (gone, or
/// the name isn't one face's alone; a vertex isn't kept).
pub fn same_entity(e: Entity, old: &AnchorView, new: &AnchorView) -> Option<Entity> {
    fn one(list: &[forge_topo::Name], name: &forge_topo::Name) -> Option<u32> {
        let mut at = list
            .iter()
            .enumerate()
            .filter(|(_, n)| *n == name)
            .map(|(k, _)| k);
        match (at.next(), at.next()) {
            (Some(k), None) => Some(k as u32),
            _ => None,
        }
    }
    let (was, now, k) = match e {
        Entity::Face(k) => (&old.face_names, &new.face_names, k),
        Entity::Edge(k) => (&old.edge_names, &new.edge_names, k),
        Entity::Vertex(_) => return None,
    };
    let name = was.get(k as usize)?;
    one(was, name).filter(|&j| j == k)?;
    let j = one(now, name)?;
    Some(match e {
        Entity::Face(_) => Entity::Face(j),
        _ => Entity::Edge(j),
    })
}

impl AnchorView {
    fn of(a: &forge_lang::anchors::Anchors, body: Option<&forge_topo::Body>) -> AnchorView {
        let Some(b) = body else {
            return AnchorView {
                sketches: a.sketches.clone(),
                planes: a.planes.clone(),
                ..AnchorView::default()
            };
        };
        let edge_names: Vec<forge_topo::Name> = b.edge_ids().map(|e| b.edge(e).name).collect();
        let face_names: Vec<forge_topo::Name> = b.face_ids().map(|f| b.face(f).name).collect();
        let mut at: HashMap<forge_topo::Name, Vec<u32>> = HashMap::new();
        for (k, n) in face_names.iter().enumerate() {
            at.entry(*n).or_default().push(k as u32);
        }
        let role_faces = a
            .role_faces
            .iter()
            .map(|(id, ns)| {
                let mut ks: Vec<u32> = ns
                    .iter()
                    .flat_map(|n| at.get(n).into_iter().flatten().copied())
                    .collect();
                ks.sort_unstable();
                ks.dedup();
                (id.clone(), ks)
            })
            .collect();
        AnchorView {
            role_faces,
            by_face: a.faces.clone(),
            by_edge: a.edges.clone(),
            faces: b
                .face_ids()
                .map(|f| a.faces.get(&b.face(f).name).cloned())
                .collect(),
            edges: edge_names.iter().map(|n| a.edges.get(n).cloned()).collect(),
            face_names,
            edge_names: edge_names.clone(),
            sizes: a.sizes.clone(),
            planes: a.planes.clone(),
            sketches: a.sketches.clone(),
            sheet_edges: a
                .sheet_edges
                .iter()
                .map(|s| {
                    let idx = edge_names
                        .iter()
                        .enumerate()
                        .filter(|(_, n)| s.names.contains(n))
                        .map(|(k, _)| k)
                        .collect();
                    (s.text.clone(), idx)
                })
                .collect(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct SheetInfo {
    pub id: String,
    pub bends: usize,
    pub dxf: Result<String, String>,
    /// What forge-lang reports of it (thickness, radius, rule, bends, reliefs, corners, and
    /// whatever later lanes add), as scalar facts and lists of one-line records.
    pub facts: Vec<(String, String)>,
    pub lists: Vec<(String, Vec<String>)>,
    /// Its flat pattern as drawing data, the drawing's part note, and what the flat view draws.
    pub pattern: Option<Arc<forge_sheet::Pattern>>,
    pub note: String,
    pub view: Option<crate::shell::sheet::FlatView>,
}

/// What the flat view draws of a sheet: its contours as polylines, its bends by the feature that
/// made each, its tools' centres, its box.
fn flat_view(s: &forge_lang::sheet::SheetOut, p: &forge_sheet::Pattern) -> crate::shell::sheet::FlatView {
    use crate::shell::sheet::{FlatBend, FlatView};
    use forge_sheet::Curve2;
    let pt = |q: forge_math::Point2| [q.x, q.y];
    let outline: Vec<Vec<[f64; 2]>> = p
        .contours
        .iter()
        .map(|c| {
            let mut line = vec![];
            for cv in c {
                match cv {
                    Curve2::Arc {
                        c, r, start, sweep, ..
                    } => {
                        let n = ((sweep.abs() / 0.15).ceil() as usize).max(2);
                        for i in 0..=n {
                            let a = start + sweep * i as f64 / n as f64;
                            let (sn, cs) = forge_math::dmath::sin_cos(a);
                            line.push([c.x + r * cs, c.y + r * sn]);
                        }
                    }
                    Curve2::Spline { points, .. } => line.extend(points.iter().map(|q| pt(*q))),
                    Curve2::Line { a, b } => {
                        line.push(pt(*a));
                        line.push(pt(*b));
                    }
                }
            }
            line
        })
        .collect();
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for q in outline.iter().flatten() {
        lo = [lo[0].min(q[0]), lo[1].min(q[1])];
        hi = [hi[0].max(q[0]), hi[1].max(q[1])];
    }
    if lo[0] > hi[0] {
        (lo, hi) = ([0.0; 2], [0.0; 2]);
    }
    FlatView {
        sheet: s.id.clone(),
        frame: Some(s.sheet.frame),
        outline,
        bends: p
            .bends
            .iter()
            .map(|b| FlatBend {
                a: pt(b.a),
                b: pt(b.b),
                angle: b.angle.to_degrees(),
                radius: b.radius,
                allowance: b.allowance,
                feature: s
                    .joints
                    .iter()
                    .find(|j| j.0 == b.joint)
                    .map_or_else(|| format!("bend {}", b.joint.0), |j| j.1.clone()),
            })
            .collect(),
        tools: p
            .hits
            .iter()
            .map(|h| (pt(h.at), h.tool.clone()))
            .chain(p.forms.iter().map(|f| (pt(f.at), f.tool.clone())))
            .collect(),
        lo,
        hi,
    }
}

/// A JSON value in a line: numbers rounded, records as `k v, ..`.
pub fn json_line(j: &forge_agent::json::Json) -> String {
    use forge_agent::json::Json;
    match j {
        Json::Null => "-".into(),
        Json::Bool(b) => b.to_string(),
        Json::Num(n) => crate::shell::fg::short(*n),
        Json::Str(s) => s.clone(),
        Json::Arr(xs) => xs.iter().map(json_line).collect::<Vec<_>>().join(" "),
        Json::Obj(fs) => fs
            .iter()
            .map(|(k, v)| format!("{k} {}", json_line(v)))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// A sheet's report as facts and lists, by its shape alone: new fields show without code here.
/// A report's scalar facts, and its lists of one-line records.
type Report = (Vec<(String, String)>, Vec<(String, Vec<String>)>);

fn sheet_report(j: &forge_agent::json::Json) -> Report {
    use forge_agent::json::Json;
    let (mut facts, mut lists) = (vec![], vec![]);
    if let Json::Obj(fs) = j {
        for (k, v) in fs {
            match v {
                Json::Arr(xs) if xs.iter().any(|x| matches!(x, Json::Obj(_))) || xs.is_empty() => {
                    lists.push((k.clone(), xs.iter().map(json_line).collect()))
                }
                _ if k != "id" => facts.push((k.clone(), json_line(v))),
                _ => {}
            }
        }
    }
    (facts, lists)
}

/// The first sheet's flat solid (several sheets: each one's DXF, the first one shown).
/// Each thermoform of a run as the app shows it: its row and what the view draws of it.
pub fn thermo_views(run: &Run) -> Vec<(crate::shell::thermo::ThermoRow, crate::thermo_view::Gfx)> {
    run.thermos
        .iter()
        .map(|o| {
            let m = forge_thermo::placeholder().material(&o.material).cloned();
            let draft = m.map_or(3.0, |m| {
                let d = if o.tool == forge_thermo::Tool::Male {
                    m.draft_male
                } else {
                    m.draft_female
                };
                d.to_degrees() as f32
            });
            crate::thermo_view::view(o, &run.solids, draft)
        })
        .collect()
}

fn flat_body(run: &Run) -> Option<forge_topo::Body> {
    run.sheets
        .iter()
        .find_map(|s| forge_sheet::build(&s.sheet, forge_sheet::Map::Flat).ok())
}

fn shown(v: f64, d: Dim) -> f64 {
    if d == Dim::Angle { v.to_degrees() } else { v }
}

fn line_of(src: &str, at: u32) -> usize {
    src[..(at as usize).min(src.len())].matches('\n').count() + 1
}

/// The browser's rows with the decals, looks, camera paths and lights among them, each where its
/// statement is (they make nothing the kernel builds, so they are not among the run's features),
/// among the document's own rows (a component's rows follow those).
fn with_extras(mut feats: Vec<FeatRow>, run: &Run, src: &str) -> Vec<FeatRow> {
    let mut own = run.feats.len().min(feats.len());
    let row =
        |id: &str, kind: &str, lo: u32, status: Status, reads: &[forge_lang::error::ParamKey]| FeatRow {
            id: id.to_string(),
            kind: kind.into(),
            line: line_of(src, lo),
            status,
            dims: vec![],
            reads: reads.to_vec(),
            frame: None,
        };
    let mut extras: Vec<FeatRow> = vec![];
    for d in &run.decals {
        let gone = run.body.is_some() && d.faces.is_empty();
        let status = if gone { Status::NotBuilt } else { Status::Ok };
        extras.push(row(&d.id, "decal", d.span.lo, status, &d.reads));
    }
    for l in &run.looks {
        let gone = run.body.is_some() && l.faces.is_empty();
        let status = if gone { Status::NotBuilt } else { Status::Ok };
        extras.push(row(&l.id, "look", l.span.lo, status, &l.reads));
    }
    for p in &run.campaths {
        extras.push(row(&p.id, "camera_path", p.span.lo, Status::Ok, &p.reads));
    }
    if let Some(l) = &run.lights {
        extras.push(row(&l.id, "lights", l.span.lo, Status::Ok, &l.reads));
    }
    extras.sort_by_key(|r| r.line);
    for r in extras {
        let at = feats[..own].iter().position(|f| f.line > r.line).unwrap_or(own);
        feats.insert(at, r);
        own += 1;
    }
    feats
}

/// The run as the panel's rows.
pub fn rows(run: &Run, src: &str) -> (Vec<FeatRow>, Vec<ParamRow>, Vec<Issue>) {
    let uses = forge_lang::report::uses(run);
    // a component's features after the document's, by their definition ids (`peg.shank`): its
    // browser rows fall under the component's own, and once however many calls it has
    let mut seen = std::collections::HashSet::new();
    let feats = run
        .feats
        .iter()
        .chain(run.components.iter().flat_map(|c| &c.feats))
        .filter(|f| seen.insert(f.id.clone()))
        .map(|f| FeatRow {
            id: f.id.clone(),
            kind: f.kind.to_string(),
            line: line_of(src, f.span.lo),
            status: match f.status {
                forge_lang::eval::Status::Ok => Status::Ok,
                forge_lang::eval::Status::Failed => Status::Failed,
                forge_lang::eval::Status::NotBuilt => Status::NotBuilt,
            },
            dims: f
                .dims
                .iter()
                .map(|d| DimRow {
                    what: d.what.to_string(),
                    value: shown(d.num.v, d.num.dim),
                    dim: d.num.dim,
                    from: match &d.num.src {
                        Src::Const => From::Const,
                        Src::Driving(p) => From::Driving((**p).clone()),
                        Src::Driven(ps) => From::Driven(ps.iter().map(|k| (**k).clone()).collect()),
                    },
                })
                .collect(),
            reads: f.reads.iter().map(|k| (**k).clone()).collect(),
            frame: f.frame,
        })
        .collect();
    let feats = with_extras(feats, run, src);
    let mut seen = std::collections::HashSet::new();
    let params = run
        .shared
        .iter()
        .chain(&run.locals)
        .chain(run.components.iter().flat_map(|c| &c.locals))
        .filter(|p| seen.insert(p.key.clone()))
        .map(|p| ParamRow {
            key: p.key.clone(),
            value: match &p.value {
                Value::Num(n) => Some((shown(n.v, n.dim), n.dim)),
                _ => None,
            },
            text: src
                .get(p.rhs.lo as usize..p.rhs.hi as usize)
                .unwrap_or("")
                .to_string(),
            links: p.links.iter().cloned().collect(),
            used_by: uses.get(&p.key).cloned().unwrap_or_else(|| {
                // what isn't a number (a section's designation) drives no dimension: the
                // statements that read it
                let mut by: Vec<String> = Vec::new();
                if !p.key.owner.is_empty() || !matches!(p.value, Value::Str(_)) {
                    return by;
                }
                let word = |t: &str| {
                    t.split(|c: char| !(c.is_alphanumeric() || c == '_'))
                        .any(|w| w == p.key.name)
                };
                for f in &run.feats {
                    let s = crate::shell::fg::statement_of(&f.id).to_string();
                    if by.contains(&s) {
                        continue;
                    }
                    let reads = f.reads.iter().any(|k| **k == p.key)
                        || crate::shell::sheet::call_args(src, &s)
                            .is_some_and(|(_, args)| args.iter().any(|a| word(&a.1)));
                    if reads {
                        by.push(s);
                    }
                }
                by
            }),
            structural: run.observed.contains(&p.key),
            measured: run.measured.contains(&p.key),
            line: line_of(src, p.span.lo),
        })
        .collect();
    // the feature an issue is in: its own span's, else its statement's
    let feature_at = |span: Option<forge_lang::syntax::Span>| {
        let s = span?;
        let inside = |o: forge_lang::syntax::Span| o.lo <= s.lo && s.hi <= o.hi;
        let comp = run.components.iter().flat_map(|c| &c.feats);
        comp.clone()
            .find(|f| inside(f.span))
            .or_else(|| run.feats.iter().find(|f| inside(f.span)))
            .or_else(|| run.feats.iter().find(|f| inside(f.stmt)))
            .map(|f| f.id.clone())
    };
    let issue = |e: &Error, severity: Severity| {
        let (line, col) = e.span().map_or((0, 0), |s| {
            let (l, c, ..) = s.lines(src);
            (l, c)
        });
        let feature = match e {
            Error::Build { id, .. } => Some(id.clone()),
            _ => feature_at(e.span()),
        };
        Issue {
            severity,
            kind: e.kind().to_string(),
            text: e.text(),
            line,
            col,
            fixes: e.fixes(),
            feature,
            asm: match e {
                Error::Asm(n) => Some(n.issue.clone()),
                _ => None,
            },
            stale: false,
            detail: e.detail(),
        }
    };
    let mut issues: Vec<Issue> = run.errors.iter().map(|e| issue(e, Severity::Error)).collect();
    // a part that built but is no valid solid is a failed build: an error, on the feature that
    // made the body, which every export refuses (research/kernel-audit/export-integrity.md)
    if let Some(m) = run.measure.as_ref().filter(|m| m.problems > 0) {
        let first = m.invalid.first();
        let feat = first.and_then(|p| run.feats.iter().find(|f| f.id == p.body));
        let (line, col) = feat.map_or((0, 0), |f| {
            let (l, c, ..) = f.span.lines(src);
            (l, c)
        });
        let text = first.map_or_else(
            || "The part isn't a valid solid; it won't export".to_string(),
            |p| invalid_words(p, m.problems),
        );
        issues.push(Issue {
            severity: Severity::Error,
            kind: "InvalidSolid".into(),
            text,
            line,
            col,
            fixes: vec![],
            feature: feat.map(|f| f.id.clone()),
            asm: None,
            stale: false,
            detail: None,
        });
    }
    for w in &run.warnings {
        let (kind, span, text) = match w {
            Warning::Lint(e) => {
                issues.push(issue(e, Severity::Lint));
                continue;
            }
            Warning::Sheet(n) => {
                let (line, col, ..) = n.span.lines(src);
                issues.push(Issue {
                    severity: if n.severity() == "violation" {
                        Severity::Violation
                    } else {
                        Severity::Warning
                    },
                    kind: n.kind().into(),
                    text: n.text(),
                    line,
                    col,
                    fixes: n.fixes.clone(),
                    feature: Some(n.id.clone()),
                    asm: None,
                    stale: false,
                    detail: None,
                });
                continue;
            }
            Warning::Thermo(n) => {
                let (line, col, ..) = n.span.lines(src);
                issues.push(Issue {
                    severity: if n.severity() == "violation" {
                        Severity::Violation
                    } else {
                        Severity::Warning
                    },
                    kind: n.kind().into(),
                    text: n.text(),
                    line,
                    col,
                    fixes: n.fixes.clone(),
                    feature: Some(n.id.clone()),
                    asm: None,
                    stale: false,
                    detail: None,
                });
                continue;
            }
            Warning::Decal(n) => {
                let (line, col, ..) = n.span.lines(src);
                issues.push(Issue {
                    severity: Severity::Warning,
                    kind: n.issue.kind().into(),
                    text: n.issue.words().into(),
                    line,
                    col,
                    fixes: n.fixes.clone(),
                    feature: Some(n.id.clone()),
                    asm: None,
                    stale: false,
                    detail: None,
                });
                continue;
            }
            Warning::Asm(n) => {
                let (line, col, ..) = n.span.lines(src);
                issues.push(Issue {
                    severity: Severity::Warning,
                    kind: n.kind().into(),
                    text: n.text(),
                    line,
                    col,
                    fixes: n.fixes(),
                    feature: feature_at(Some(n.span)),
                    asm: Some(n.issue.clone()),
                    stale: false,
                    detail: n.issue.detail(),
                });
                continue;
            }
            Warning::UnderConstrained { span, sketch, dof } => (
                "UnderConstrained",
                *span,
                format!("sketch {sketch} can still move ({dof} degrees of freedom)"),
            ),
            Warning::UnusedParam { span, param } => ("UnusedParam", *span, format!("nothing reads {param}")),
            Warning::NoEffect { span, id } => ("NoEffect", *span, format!("{id} changed nothing")),
        };
        let (line, col, ..) = span.lines(src);
        issues.push(Issue {
            severity: Severity::Warning,
            kind: kind.into(),
            text,
            line,
            col,
            fixes: vec![],
            feature: feature_at(Some(span)),
            asm: None,
            stale: false,
            detail: None,
        });
    }
    (feats, params, issues)
}

/// What the worker sends: a build (its rows, and a delta of the faces it changed), the faces of
/// the first build for the GPU's live set, or the whole mesh once nothing newer waits.
pub enum Msg {
    Built(Box<Built>),
    Warm(Delta),
    Final {
        seq: u64,
        mesh: PartMesh,
        flat: Option<PartMesh>,
        mesh_ms: f64,
        /// What of the part the mesh could not draw (said in Issues, outlined in the view).
        undrawn: crate::shell::fg::Undrawn,
    },
    /// Drives set in the kept solve: each occurrence's pose (the last build's order), or None
    /// when they need a build; and the solve's time.
    Posed {
        seq: u64,
        poses: Option<Vec<forge_math::Frame>>,
        ms: f64,
    },
}

fn whole(
    body: &forge_topo::Body,
    flat: Option<&forge_topo::Body>,
) -> (PartMesh, Option<PartMesh>, crate::shell::fg::Undrawn) {
    let (mesh, undrawn) = match tess::build_part_reporting(body) {
        Ok((m, left)) => {
            // drawn without the faces that cannot be meshed: said, face by face (Issues), and
            // their border outlined in the view
            for l in &left {
                eprintln!("forge-app: face {} left out of the drawing: {}", l.face, l.why);
            }
            let u = undrawn_of(body, &left);
            (m, u)
        }
        Err(e) => {
            eprintln!("forge-app: can't mesh it: {e:?}");
            let none = crate::shell::fg::Undrawn {
                faces: Vec::new(),
                none_drawn: true,
            };
            (PartMesh::empty(), none)
        }
    };
    let flat = flat.map(|b| tess::build_part(b).unwrap_or_else(|_| PartMesh::empty()));
    (mesh, flat, undrawn)
}

/// The faces a part's drawing left out, for the Issues window and the view: each one's border
/// (the B-rep edges the faces beside it draw, outlined) and where it is (Show). Ids are those the
/// mesher gave, of the body as it numbers its live faces (compacted, as the mesher meshed it).
pub fn undrawn_of(body: &forge_topo::Body, left: &[tess::LeftOut]) -> crate::shell::fg::Undrawn {
    use forge_topo::FaceId;
    let compacted;
    let body = if body.dead > 0 {
        compacted = body.compact();
        &compacted
    } else {
        body
    };
    let faces = left
        .iter()
        .map(|l| {
            let f = FaceId(l.face);
            let mut edges: Vec<u32> = body
                .face(f)
                .loops
                .iter()
                .flat_map(|&lp| body.lp(lp).coedges())
                .map(|c| body.coedge(c).edge.0)
                .collect();
            edges.sort_unstable();
            edges.dedup();
            let b = body.face_box(f);
            let (x, y, z) = (b.x, b.y, b.z);
            let center = [x.mid(), y.mid(), z.mid()];
            let radius = ((x.hi - x.lo).ipow(2) + (y.hi - y.lo).ipow(2) + (z.hi - z.lo).ipow(2)).sqrt() / 2.0;
            crate::shell::fg::UndrawnFace {
                face: l.face,
                why: l.why.clone(),
                edges,
                center,
                radius: if radius.is_finite() { radius } else { 1.0 },
            }
        })
        .collect();
    crate::shell::fg::Undrawn {
        faces,
        none_drawn: false,
    }
}

type Whole = (u64, forge_topo::Body, Option<forge_topo::Body>);

#[cfg(not(target_arch = "wasm32"))]
/// The whole meshes, on a thread of their own so a build never waits on one: the latest only.
fn mesh_whole(bodies: Receiver<Whole>, out: Sender<Msg>, waker: Arc<dyn Fn() + Send + Sync>) {
    while let Ok(mut w) = bodies.recv() {
        while let Ok(n) = bodies.try_recv() {
            w = n;
        }
        let t = Instant::now();
        let (mesh, flat, undrawn) = whole(&w.1, w.2.as_ref());
        let mesh_ms = t.elapsed().as_secs_f64() * 1e3;
        if out
            .send(Msg::Final {
                seq: w.0,
                mesh,
                flat,
                mesh_ms,
                undrawn,
            })
            .is_err()
        {
            return;
        }
        waker();
    }
}

/// The worker: owns the stage cache (it is not `Send`: it never leaves this thread) and builds
/// the latest text it was given. A changed part goes to the screen first as the faces that changed
/// (meshed once per face, as a drag's), then whole.
/// Where a part's last screen mesh is kept: its file, text and the meshing code.
fn shown_key(file: &str, src: &str) -> u128 {
    forge_lang::store::key("app-part-mesh", |h| {
        h.str(file);
        h.str(src);
        h.str(env!("FORGE_KERNEL_HASH"));
        h.str(&tess::ladder_key());
    })
}

/// The part's mesh (and flat pattern's) as last shown, if nothing it was built from changed.
fn shown_before(file: &str, src: &str) -> Option<(PartMesh, Option<PartMesh>)> {
    let b = forge_lang::kept::fetch("app-part-mesh", shown_key(file, src))?;
    let mut i = forge_lang::store::In(&b);
    let mesh = PartMesh::from_bytes(i.bytes()?)?;
    let flat = if i.bool()? {
        Some(PartMesh::from_bytes(i.bytes()?)?)
    } else {
        None
    };
    Some((mesh, flat))
}

fn keep_shown(
    file: &str,
    src: &str,
    from: &forge_lang::deps::Deps,
    mesh: &PartMesh,
    flat: Option<&PartMesh>,
) {
    let mut o = forge_lang::store::Out::default();
    o.bytes(&mesh.to_bytes());
    o.bool(flat.is_some());
    if let Some(f) = flat {
        o.bytes(&f.to_bytes());
    }
    forge_lang::kept::keep("app-part-mesh", shown_key(file, src), from, &o.0);
}

/// Every document's build thread, by the thread that opened it (the app's), with its stop flag:
/// a closed document's finishes the build it's in, then ends; on exit each is stopped and waited
/// for before the GPU device goes.
type Builder = (
    std::thread::ThreadId,
    Arc<AtomicBool>,
    std::thread::JoinHandle<()>,
);
static BUILDERS: std::sync::Mutex<Vec<Builder>> = std::sync::Mutex::new(Vec::new());

/// File > Export STL / 3MF / OBJ: the part's text built afresh (an assembly with its parts' bodies)
/// and its mesh at the default tolerances, as the file `name` (its stem names the objects): the
/// file's bytes, and what to say in the status bar.
pub fn mesh_file(
    src: &str,
    part: Option<&str>,
    name: &str,
    f: forge_lang::meshfile::Format,
) -> Result<(Vec<u8>, String), String> {
    use forge_lang::meshfile;
    let dir = part.and_then(|p| std::path::Path::new(p).parent().map(std::path::Path::to_path_buf));
    let opts = forge_lang::Options {
        dir: dir.clone(),
        render: true,
        ..forge_lang::Options::default()
    };
    let (run, _) = forge_lang::run(src, opts, Cache::default());
    let stem = std::path::Path::new(part.unwrap_or(name))
        .file_stem()
        .map_or_else(|| "part".into(), |s| s.to_string_lossy().into_owned());
    let e = meshfile::export(&run, &stem, dir.as_deref(), &meshfile::Options::new(f))?;
    let said = if e.watertight() && e.manifold() {
        format!(
            "Exported {name}: {} objects, {} triangles, watertight and manifold",
            e.checks.len(),
            e.triangles()
        )
    } else {
        format!(
            "Exported {name}: {} triangles, but not closed and manifold: check it before printing",
            e.triangles()
        )
    };
    Ok((e.bytes, said))
}

/// `mesh_file`, written to `out`; what to say in the status bar.
/// File › Export STEP: the part (or assembly) as STEP in `schema`, as one file to keep. A part
/// with flat patterns is several files, handed over as one zip. What to say when it's taken.
pub fn step_offer(
    src: &str,
    part: Option<&str>,
    name: &str,
    ap242: bool,
) -> Result<crate::shell::offer::Offer, String> {
    let dir = part.and_then(|p| std::path::Path::new(p).parent().map(std::path::Path::to_path_buf));
    let opts = forge_lang::Options {
        dir: dir.clone(),
        ..forge_lang::Options::default()
    };
    let (run, _) = forge_lang::run(src, opts, Cache::default());
    let stem = std::path::Path::new(part.unwrap_or(name))
        .file_stem()
        .map_or_else(|| "part".into(), |s| s.to_string_lossy().into_owned());
    let schema = if ap242 {
        forge_step::Schema::Ap242
    } else {
        forge_step::Schema::Ap214
    };
    let files = forge_lang::export::step_as(&run, &stem, schema)?;
    let (name, kind, ext, bytes) = match files.as_slice() {
        [one] => (
            format!("{stem}.step"),
            "STEP",
            "step",
            one.text.clone().into_bytes(),
        ),
        many => {
            let members: Vec<(String, Vec<u8>)> = many
                .iter()
                .map(|f| (format!("{stem}{}.step", f.suffix), f.text.clone().into_bytes()))
                .collect();
            let refs: Vec<(&str, &[u8])> = members.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
            let zip = forge_mesh::zip::write(&refs).map_err(|e| format!("{e:?}"))?;
            (format!("{stem}-step.zip"), "Zip archive", "zip", zip)
        }
    };
    Ok(crate::shell::offer::Offer {
        name,
        kind,
        ext,
        bytes,
        dir,
        print: false,
    })
}

pub fn export_mesh(
    src: &str,
    part: Option<&str>,
    out: &std::path::Path,
    f: forge_lang::meshfile::Format,
) -> Result<String, String> {
    let name = out
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    // refused (no file) when the build failed or the part is no valid solid (meshfile::export)
    let (bytes, said) = mesh_file(src, part, &name, f)?;
    forge_dirs::fs::write_atomic(out, &bytes).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(said)
}

/// How many sketches a build worker kept after its last step (`forge_keep::kept` on its thread):
/// none, as each step frees what its runs made. What the tests hold bounded.
pub static WORKER_KEPT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Stops the build threads this thread's documents started, and waits for each.
pub fn stop_builders() {
    let me = std::thread::current().id();
    let mine: Vec<Builder> = {
        let mut b = BUILDERS.lock().unwrap_or_else(|e| e.into_inner());
        let (mine, rest) = std::mem::take(&mut *b).into_iter().partition(|x| x.0 == me);
        *b = rest;
        mine
    };
    for (_, stop, _) in &mine {
        stop.store(true, Ordering::SeqCst);
    }
    for (_, _, h) in mine {
        let _ = h.join();
    }
}

/// This thread's documents' build threads still running.
pub fn builders_running() -> usize {
    let me = std::thread::current().id();
    let mut b = BUILDERS.lock().unwrap_or_else(|e| e.into_inner());
    b.retain(|x| !x.2.is_finished());
    b.iter().filter(|x| x.0 == me).count()
}

/// What a build read, for the host's watch; a build that read nothing (all of it warm) leaves
/// the last list. Only what forge-lang's loaders let through and read (or found missing):
/// never a path they refused.
fn note_deps(deps: &Reads, read: &forge_lang::deps::Deps) {
    let files: Vec<std::path::PathBuf> = read
        .0
        .iter()
        .filter(|(_, seen)| !matches!(seen, forge_lang::deps::Seen::There))
        .map(|(p, _)| p.clone())
        .collect();
    if !files.is_empty() {
        *deps.lock().unwrap_or_else(|e| e.into_inner()) = files;
    }
}

/// The files a session's last build read: its parts, subassemblies, libraries, fonts, imports.
pub type Reads = Arc<std::sync::Mutex<Vec<std::path::PathBuf>>>;

/// The worker's state from build to build: owns the stage cache (it is not `Send`: it never
/// leaves the thread that made it) and builds the latest text it was given. A changed part goes to
/// the screen first as the faces that changed (meshed once per face, as a drag's), then whole.
struct Worker {
    dir: Option<std::path::PathBuf>,
    file: Option<String>,
    deps: Reads,
    /// A new GPU picture, when one's asked for.
    gpus: Receiver<Gpu>,
    out: Sender<Msg>,
    gpu: Option<Gpu>,
    waker: Arc<dyn Fn() + Send + Sync>,
    stop: Arc<AtomicBool>,
    /// The browser's end of part (what a build stops after: `Options::until`).
    until: Until,
    cache: Cache,
    mesher: Mesher,
    /// An assembly's meshes by part content, and the placements' meshes last shown.
    asm_meshes: AsmMeshes,
    asm_shape: Option<Vec<usize>>,
    shown_ids: Option<(Vec<String>, u64)>,
    /// The text the last anchors were found for: unchanged text, unchanged anchors.
    anchored: Option<String>,
    /// The body on screen, for Measure.
    last_body: Option<Arc<forge_topo::Body>>,
    /// Natively the whole meshes' thread; in the browser they're made in the step.
    #[cfg(not(target_arch = "wasm32"))]
    to_mesh: Sender<Whole>,
    /// A drive sent after a text, kept till that text is built.
    next: Option<Work>,
    /// An assembly whose shape was sent (`Built { checked: false }`): its seq, so the run of the
    /// same job that follows is the one with the overlap check and the expects.
    asm_shaped: Option<u64>,
    /// That checks run, waiting behind a drive that holds `next`.
    asm_checks: Option<Job>,
    /// The last checked assembly build's issue rows: what its checks found stays listed, marked
    /// stale, while the next build's checks run.
    asm_checked_rows: Vec<Issue>,
}

impl Worker {
    fn new(
        (dir, file, deps): (Option<std::path::PathBuf>, Option<String>, Reads),
        gpus: Receiver<Gpu>,
        out: Sender<Msg>,
        gpu: Option<Gpu>,
        (waker, stop, until): (Arc<dyn Fn() + Send + Sync>, Arc<AtomicBool>, Until),
        #[cfg(not(target_arch = "wasm32"))] to_mesh: Sender<Whole>,
    ) -> Worker {
        // a thermoform's forming and simulated part go to disk behind the edit, not before it shows
        forge_lang::thermo_kept::write_behind(true);
        Worker {
            dir,
            file,
            deps,
            gpus,
            out,
            gpu,
            waker,
            stop,
            until,
            cache: Cache::default(),
            mesher: Mesher::default(),
            asm_meshes: AsmMeshes::default(),
            asm_shape: None,
            shown_ids: None,
            anchored: None,
            last_body: None,
            #[cfg(not(target_arch = "wasm32"))]
            to_mesh,
            next: None,
            asm_shaped: None,
            asm_checks: None,
            asm_checked_rows: vec![],
        }
    }

    fn send(&self, m: Msg) -> bool {
        let ok = self.out.send(m).is_ok();
        (self.waker)();
        ok
    }

    /// A body to mesh whole: natively on the mesher's thread (the latest only), in the browser
    /// at once.
    fn mesh_whole(&self, w: Whole) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.to_mesh.send(w).is_ok()
        }
        #[cfg(target_arch = "wasm32")]
        {
            let t = Instant::now();
            let (mesh, flat, undrawn) = whole(&w.1, w.2.as_ref());
            let mesh_ms = t.elapsed().as_secs_f64() * 1e3;
            self.send(Msg::Final {
                seq: w.0,
                mesh,
                flat,
                mesh_ms,
                undrawn,
            })
        }
    }

    /// One batch of work: `first` and whatever else waits in `jobs`. False once the session is
    /// gone (its results have nowhere to go, or it was stopped).
    fn step(&mut self, first: Work, jobs: &Receiver<Work>) -> bool {
        let go_on = self.step_work(first, jobs);
        // the sketches this step's runs made: freed now (each with a named entity is an Rc cycle,
        // and a run lets none go: every edit kept its sketches, without bound)
        crate::plat::release_sketches();
        WORKER_KEPT.store(forge_keep::kept(), std::sync::atomic::Ordering::Relaxed);
        go_on
    }

    fn step_work(&mut self, first: Work, jobs: &Receiver<Work>) -> bool {
        let mut all = vec![first];
        all.extend(jobs.try_iter());
        // only the latest text matters, and the latest drive after it
        let text = all.iter().rposition(|w| matches!(w, Work::Text(_)));
        let drive = all
            .iter()
            .rposition(|w| matches!(w, Work::Drive(..)))
            .filter(|&d| text.is_none_or(|t| d > t));
        if let Some(d) = drive {
            if text.is_some() {
                self.next = Some(all[d].clone());
            } else if let Work::Drive(seq, drives) = &all[d] {
                let t = Instant::now();
                let poses = self.cache.asm.as_mut().and_then(|a| a.drive(drives));
                let ms = t.elapsed().as_secs_f64() * 1e3;
                if !self.send(Msg::Posed { seq: *seq, poses, ms }) {
                    return false;
                }
                // an assembly's checks that waited behind this drive
                if self.next.is_none() {
                    self.next = self.asm_checks.take().map(Work::Text);
                }
                return true;
            }
        }
        // a new view asked for: everything goes to it whole, as at first
        if let Ok(g) = self.gpus.try_recv() {
            self.gpu = Some(g);
            self.asm_shape = None;
            self.shown_ids = None;
        }
        let Some(Work::Text(job)) = text.map(|t| all.swap_remove(t)) else {
            return true;
        };
        let t = Instant::now();
        let upto = self.until.lock().unwrap_or_else(|e| e.into_inner()).clone();
        // what the anchors were found for: the text, and where the part was rolled back to
        let anchor_key = match &upto {
            Some(u) => format!("{u}\u{0}{}", job.1),
            None => job.1.clone(),
        };
        if is_assembly(&job.1) {
            // the document's own model named too: picks in the posed view feed 3D Model's tools
            let want = self.anchored.as_deref() != Some(job.1.as_str());
            // the overlap check and the expects are the slow part of a big assembly: on request,
            // and then shape first (the posed parts on screen, `checked: false`), the checks in
            // the step after, on the warm cache; a newer text in between replaces both
            let checks = job.2 && self.asm_shaped == Some(job.0);
            if self.asm_checks.as_ref().is_some_and(|c| c.0 != job.0) {
                self.asm_checks = None;
            }
            let opts = Options {
                anchors: want,
                dir: self.dir.clone(),
                render: true,
                overlap: checks,
                expects: checks,
                ..Options::default()
            };
            let watch = forge_lang::deps::watch();
            let (run, c) = forge_lang::run(&job.1, opts, std::mem::take(&mut self.cache));
            note_deps(&self.deps, &watch.done());
            self.cache = c;
            if self.stop.load(Ordering::SeqCst) {
                return false;
            }
            let build_ms = t.elapsed().as_secs_f64() * 1e3;
            let t = Instant::now();
            let anchors = run
                .anchors
                .as_ref()
                .map(|a| Arc::new(AnchorView::of(a, run.body.as_ref())));
            if anchors.is_some() {
                self.anchored = Some(job.1.clone());
            }
            let (asm, view) = asm_view(&run, &mut self.asm_meshes, &mut self.gpu, &mut self.asm_shape);
            let mesh_ms = t.elapsed().as_secs_f64() * 1e3;
            let (feats, params, mut issues) = rows(&run, &job.1);
            if checks || !job.2 {
                // what the checks found now (or none asked for): the rows to keep for next time
                self.asm_checked_rows = if checks { issues.clone() } else { vec![] };
            } else {
                // the shape alone: the last checks' findings stay, marked stale, till these
                // checks are done (a clash never seems to vanish and come back)
                let kept: Vec<Issue> = self
                    .asm_checked_rows
                    .iter()
                    .filter(|r| !issues.iter().any(|i| i.kind == r.kind && i.text == r.text))
                    .map(|r| Issue {
                        stale: true,
                        ..r.clone()
                    })
                    .collect();
                issues.extend(kept);
            }
            let built = Built {
                seq: job.0,
                ok: run.ok(),
                feats,
                params,
                configs: run.props.configs.clone(),
                issues,
                measure: run.measure.clone(),
                timings: run.timings.clone(),
                rebuilt: run.rebuilt,
                reused: run.reused,
                mesh: None,
                undrawn: None,
                flat: None,
                delta: None,
                sheets: vec![],
                thermos: vec![],
                campaths: Some(run.campaths.clone()),
                looks: Some(run.looks.clone()),
                lights: Some(run.lights.as_deref().cloned()),
                view,
                anchors,
                inspect: asm.as_ref().map(|a| a.inspect.clone()),
                preview: false,
                checked: checks || !job.2,
                cutlist: None,
                decals: None,
                asm,
                build_ms,
                mesh_ms,
            };
            if !self.send(Msg::Built(Box::new(built))) {
                return false;
            }
            if job.2 && !checks {
                // the checks next: after a drive that waits in `next`, else at once
                self.asm_shaped = Some(job.0);
                if self.next.is_none() {
                    self.next = Some(Work::Text(job));
                } else {
                    self.asm_checks = Some(job);
                }
            } else {
                self.asm_shaped = None;
            }
            return true;
        }
        // opening: the mesh last shown of this very self.file and all it read, at once
        let place = self
            .file
            .as_deref()
            .and_then(|f| forge_dirs::fs::canonicalize(f).ok())
            .map(|p| p.to_string_lossy().to_string());
        let opening = self.gpu.is_some();
        let before = if opening {
            // (what of it couldn't be drawn comes with the first build, which meshes it again)
            place
                .as_deref()
                .and_then(|p| shown_before(p, &job.1))
                .map(|(m, f)| (m, f, crate::shell::fg::Undrawn::default()))
        } else {
            None
        };
        // opening with nothing kept: the part as built without its checks first (a thermoform's
        // forming, the measures), on screen while they run; its mesh is the first build's too
        // when that build is the same stage (meshed once: a face that can't mesh is slow to fail)
        let mut quick_mesh: Option<(u64, PartMesh, Option<PartMesh>, crate::shell::fg::Undrawn)> = None;
        let before = before.or_else(|| {
            if !opening {
                return None;
            }
            let quick = Options {
                checks: false,
                dir: self.dir.clone(),
                until: upto.clone(),
                ..Options::default()
            };
            let (shape, c) = forge_lang::run(&job.1, quick, std::mem::take(&mut self.cache));
            self.cache = c;
            let b = shape.body.as_ref()?;
            let (mesh, flat, undrawn) = whole(b, flat_body(&shape).as_ref());
            if shape.stage != 0 {
                quick_mesh = Some((shape.stage, mesh.clone(), flat.clone(), undrawn.clone()));
            }
            Some((mesh, flat, undrawn))
        });
        if opening && let Some((mesh, flat, undrawn)) = before {
            let quick = Options {
                build: false,
                dir: self.dir.clone(),
                ..Options::default()
            };
            let (checked, _) = forge_lang::run(&job.1, quick, Default::default());
            let (feats, params, issues) = rows(&checked, &job.1);
            let view = self.gpu.take().map(|gpu| {
                let parts = vec![mesh.clone()];
                let mut scene = Scene::new(&part_info(&parts), vec![Placement::at(0, [0.0; 3])]);
                // the part's own box, so framing fits the part, not the sphere round it (a slender
                // shaft filled a third of that sphere's cube)
                scene.set_part_boxes(parts.iter().map(crate::explode::mesh_box).collect());
                scene.set_explode(0.0);
                make_view(gpu, parts, scene)
            });
            let shown = Built {
                seq: job.0,
                ok: true,
                feats,
                params,
                configs: checked.props.configs.clone(),
                issues,
                measure: None,
                timings: checked.timings.clone(),
                rebuilt: 0,
                reused: 0,
                mesh: Some(mesh),
                undrawn: Some(undrawn),
                flat,
                delta: None,
                sheets: vec![],
                thermos: vec![],
                campaths: None,
                looks: None,
                lights: None,
                view,
                anchors: None,
                asm: None,
                build_ms: t.elapsed().as_secs_f64() * 1e3,
                mesh_ms: 0.0,
                inspect: None,
                preview: true,
                checked: false,
                cutlist: None,
                decals: None,
            };
            if !self.send(Msg::Built(Box::new(shown))) {
                return false;
            }
        }
        // the shape first, on screen as soon as it is built; then the checks (measures, expects,
        // a thermoform's walls) with every stage reused, unless a newer text is waiting
        let mut checks = false;
        // what the shape's build rebuilt, which the checks' build (all reused) reports for it
        let mut shaped: Option<(usize, usize)> = None;
        // an opened part's faces for the GPU's live set, meshed after its checks: the check's
        // word waits on no mesh (a face that can't mesh is slow to fail), and a newer text pays
        // for it first, its delta only what changed
        let mut warm: Option<Arc<forge_topo::Body>> = None;
        loop {
            let t = if checks { Instant::now() } else { t };
            let opening = opening && !checks;
            let want = self.anchored.as_deref() != Some(anchor_key.as_str());
            let opts = Options {
                anchors: want,
                dir: self.dir.clone(),
                checks,
                until: upto.clone(),
                ..Options::default()
            };
            let watch = forge_lang::deps::watch();
            let (run, c) = forge_lang::run(&job.1, opts, std::mem::take(&mut self.cache));
            let all = watch.done();
            note_deps(&self.deps, &all);
            let read = opening.then_some(all);
            let anchors = run
                .anchors
                .as_ref()
                .map(|a| Arc::new(AnchorView::of(a, run.body.as_ref())));
            if anchors.is_some() {
                self.anchored = Some(anchor_key.clone());
            }
            self.cache = c;
            if self.stop.load(Ordering::SeqCst) {
                return false;
            }
            let build_ms = t.elapsed().as_secs_f64() * 1e3;
            let t = Instant::now();
            let ids: Vec<String> = run.feats.iter().map(|f| f.id.clone()).collect();
            // the very stage on screen, and the same features: nothing to show again (a kept stage
            // served for an edit taken back is another stage than the one shown)
            let now = (ids, run.stage);
            let same = run.stage != 0 && self.shown_ids.as_ref() == Some(&now);
            let changed = run.body.as_ref().filter(|_| !same);
            if changed.is_some() {
                self.shown_ids = Some(now);
            }
            if let Some(b) = changed {
                self.last_body = Some(Arc::new(b.clone()));
            }
            // the first build comes whole (after a preview too, which it replaces)
            let first = opening;
            let (mut mesh, mut flat, mut delta) = (None, None, None);
            let mut undrawn = None;
            match changed {
                Some(b) if first => {
                    let (m, f, u) = match quick_mesh.take() {
                        Some((stage, m, f, u)) if stage == run.stage => (m, f, u),
                        _ => whole(b, flat_body(&run).as_ref()),
                    };
                    undrawn = Some(u);
                    if let (Some(place), Some(read)) = (&place, &read) {
                        keep_shown(place, &job.1, read, &m, f.as_ref());
                    }
                    (mesh, flat) = (Some(m), f);
                }
                Some(b) => {
                    if let Some(w) = warm.take()
                        && !{
                            let d = self.mesher.delta(&w);
                            self.send(Msg::Warm(d))
                        }
                    {
                        return false;
                    }
                    delta = Some(self.mesher.delta(b));
                }
                None => {}
            }
            let sheets = run
                .sheets
                .iter()
                .map(|s| {
                    let (facts, lists) = sheet_report(&s.json());
                    let pattern = s.pattern().map(Arc::new);
                    let note = s.note();
                    SheetInfo {
                        id: s.id.clone(),
                        bends: s.layout.as_ref().map_or(0, |l| l.bends.len()),
                        dxf: pattern
                            .as_ref()
                            .map(|p| forge_sheet::dxf_noted(p, &note))
                            .map_err(|e| forge_lang::error::words(&e)),
                        view: pattern.as_ref().ok().map(|p| flat_view(s, p)),
                        pattern: pattern.ok(),
                        note,
                        facts,
                        lists,
                    }
                })
                .collect();
            let mesh_ms = t.elapsed().as_secs_f64() * 1e3;
            let view = self.gpu.take().map(|gpu| {
                let parts = vec![mesh.clone().unwrap_or_else(PartMesh::empty)];
                let mut scene = Scene::new(&part_info(&parts), vec![Placement::at(0, [0.0; 3])]);
                scene.set_part_boxes(parts.iter().map(crate::explode::mesh_box).collect());
                scene.set_explode(0.0);
                make_view(gpu, parts, scene)
            });
            let (feats, params, issues) = rows(&run, &job.1);
            let built = Built {
                seq: job.0,
                ok: run.ok(),
                feats,
                params,
                configs: run.props.configs.clone(),
                issues,
                measure: run.measure.clone(),
                timings: run.timings.clone(),
                rebuilt: shaped.map_or(run.rebuilt, |x| x.0),
                reused: shaped.map_or(run.reused, |x| x.1),
                mesh,
                undrawn,
                flat,
                delta,
                sheets,
                thermos: thermo_views(&run),
                campaths: Some(run.campaths.clone()),
                looks: Some(run.looks.clone()),
                lights: Some(run.lights.as_deref().cloned()),
                view,
                anchors,
                asm: None,
                build_ms,
                mesh_ms,
                inspect: Some(Arc::new(crate::gui::gui_inspect::InspectData {
                    bodies: self.last_body.iter().cloned().collect(),
                    placed: vec![(0, forge_math::Frame::WORLD)],
                    names: vec![],
                    props: run.props.clone(),
                    physical: run.physical.clone(),
                    asm: None,
                })),
                preview: false,
                checked: checks,
                cutlist: Some(crate::shell::weld_ui::CutList::of(&run.welds)),
                decals: Some({
                    // the looks under the decals: their appearances from the project's library,
                    // then ForgeCAD's (read only when the part has a look)
                    let list = if run.looks.is_empty() {
                        crate::decal::of_run(&run.decals)
                    } else {
                        let (lib, _) = crate::studio::appearance::Appearances::load(self.dir.as_deref());
                        crate::decal::of_run_all(&run.looks, &run.decals, &lib)
                    };
                    crate::decal::Decals {
                        key: if list.is_empty() {
                            0
                        } else {
                            crate::decal::key_of(&list)
                        },
                        list,
                        outs: run.decals.clone(),
                    }
                }),
            };
            if !self.send(Msg::Built(Box::new(built))) {
                return false;
            }
            if let Some(b) = changed {
                if first {
                    // the GPU's live set starts as the whole part, so later deltas carry only changes
                    warm = self.last_body.clone();
                } else if !self.mesh_whole((job.0, b.clone(), flat_body(&run))) {
                    return false;
                }
            }
            // something newer sent (a text, a drive): it goes first, the checks wait for it
            let newer = if checks { None } else { jobs.try_recv().ok() };
            if checks || newer.is_some() {
                if let Some(w) = warm.take()
                    && !{
                        let d = self.mesher.delta(&w);
                        self.send(Msg::Warm(d))
                    }
                {
                    return false;
                }
                self.next = newer.or(self.next.take());
                break;
            }
            checks = true;
            shaped = Some((run.rebuilt, run.reused));
        }
        true
    }
}

/// The threaded browser build's worker thread: as natively, the whole meshes made in the step.
#[cfg(all(target_arch = "wasm32", target_feature = "atomics"))]
fn work_threaded(
    (dir, file, deps): (Option<std::path::PathBuf>, Option<String>, Reads),
    (jobs, gpus): (Receiver<Work>, Receiver<Gpu>),
    out: Sender<Msg>,
    gpu: Option<Gpu>,
    (waker, stop, until): (Arc<dyn Fn() + Send + Sync>, Arc<AtomicBool>, Until),
) {
    let mut w = Worker::new((dir, file, deps), gpus, out, gpu, (waker, stop.clone(), until));
    loop {
        let first = match w.next.take() {
            Some(x) => x,
            // a Web Worker may wait (the page's thread never does); with no timeout, which reads
            // std's clock (none in a browser): the session's end drops the sender, ending this
            None => match jobs.recv() {
                _ if stop.load(Ordering::SeqCst) => break,
                Ok(x) => x,
                Err(_) => break,
            },
        };
        if !w.step(first, &jobs) {
            break;
        }
    }
}

/// The worker's thread: waits for work, a stop seen within a tenth of a second; on a stop the
/// whole meshes' thread is waited for (no more GPU work after).
#[cfg(not(target_arch = "wasm32"))]
fn work(
    (dir, file, deps): (Option<std::path::PathBuf>, Option<String>, Reads),
    (jobs, gpus): (Receiver<Work>, Receiver<Gpu>),
    out: Sender<Msg>,
    gpu: Option<Gpu>,
    (waker, stop, until): (Arc<dyn Fn() + Send + Sync>, Arc<AtomicBool>, Until),
) {
    let (to_mesh, bodies) = channel::<Whole>();
    let mesher_thread = {
        let (out, waker) = (out.clone(), waker.clone());
        std::thread::Builder::new()
            .name("forge-fg-mesh".into())
            .spawn(move || mesh_whole(bodies, out, waker))
            .expect("a thread")
    };
    let mut w = Worker::new(
        (dir, file, deps),
        gpus,
        out,
        gpu,
        (waker, stop.clone(), until),
        to_mesh,
    );
    loop {
        let first = match w.next.take() {
            Some(x) => x,
            None => match jobs.recv_timeout(std::time::Duration::from_millis(100)) {
                _ if stop.load(Ordering::SeqCst) => break,
                Ok(x) => x,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => break,
            },
        };
        if !w.step(first, &jobs) {
            break;
        }
    }
    drop(w);
    let _ = mesher_thread.join();
}

// plain text, so the shell has it for the browser too
pub use crate::shell::fg::is_assembly;

/// An assembly's part meshes so far: one per distinct body (by content), in the order made.
#[derive(Default)]
pub struct AsmMeshes {
    /// Which these are, among all made in this run (0 until asked: `lineage`): `all` only
    /// grows, so a renderer holding the first so many of them needs only the rest.
    id: u64,
    by_key: HashMap<u64, usize>,
    pub all: Vec<PartMesh>,
    /// Each mesh's exact body.
    pub bodies: Vec<Arc<forge_topo::Body>>,
    /// Each mesh's box in its part's space: what the exploded view keeps apart.
    pub boxes: Vec<crate::explode::Aabb>,
}

impl AsmMeshes {
    /// These meshes, and how many there are now.
    pub fn lineage(&mut self) -> (u64, usize) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        if self.id == 0 {
            self.id = NEXT.fetch_add(1, Ordering::Relaxed);
        }
        (self.id, self.all.len())
    }
}

/// A harness's piece in the view: a wire's tube, or a covered segment's sleeve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HarnessPiece {
    Wire(usize),
    Sleeve(usize),
    /// All of a harness's cable ties, and all its clips.
    Ties,
    Clips,
    /// A wire's tracer stripe (its first or second).
    Stripe(usize, usize),
}

/// What a dropped or failed connection says on the status line.
fn closed_words(why: &str) -> String {
    match why.strip_prefix("can't connect: ") {
        Some(rest) => format!("Can't connect to the server (trying again): {rest}"),
        None => format!("Server: {why} (reconnecting)"),
    }
}

/// Refused edits kept for the refusal list (the oldest go first past this).
pub const REFUSED_KEPT: usize = 100;

/// Sides of a wire's tube.
const WIRE_SIDES: usize = 10;

/// A wire tube's content: its centreline and radius.
fn wire_key(pts: &[forge_math::Point3], r: f64) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    r.to_bits().hash(&mut h);
    for p in pts {
        [p.x, p.y, p.z].map(f64::to_bits).hash(&mut h);
    }
    h.finish() | 1 << 63
}

/// A body's content, cheaply: every vertex's place and every face's name.
fn body_key(b: &forge_topo::Body) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for f in b.face_ids() {
        b.face(f).name.hash(&mut h);
    }
    for v in &b.vertices {
        v.point.x.to_bits().hash(&mut h);
        v.point.y.to_bits().hash(&mut h);
        v.point.z.to_bits().hash(&mut h);
    }
    h.finish()
}

/// The assembly's view: each distinct part meshed once (new ones on threads), each occurrence
/// a placement of its part's mesh. A new renderer and scene when which meshes are placed where
/// changed; else only poses move.
fn asm_view(
    run: &Run,
    meshes: &mut AsmMeshes,
    gpu: &mut Option<Gpu>,
    shape: &mut Option<Vec<usize>>,
) -> (Option<AsmView>, Option<ViewMade>) {
    let Some(out) = &run.asm else {
        // a failed assembly: the view stays as it was, its errors in the panel
        return (None, None);
    };
    // each distinct body: an index into the meshes, meshing the new ones (the parts', then the
    // moulds of the thermoformed ones)
    let mut bodies: Vec<Arc<forge_topo::Body>> = out.parts.clone();
    let tool_of: Vec<Option<usize>> = out
        .occ_tooling
        .iter()
        .map(|t| {
            t.as_ref()
                .map(|b| match bodies.iter().position(|x| Arc::ptr_eq(x, b)) {
                    Some(k) => k,
                    None => {
                        bodies.push(b.clone());
                        bodies.len() - 1
                    }
                })
        })
        .collect();
    // the harnesses' covered segments' sleeves, each placed where it is (made in the world)
    let mut tubes: Vec<(usize, usize, usize)> = vec![];
    for (h, ho) in out.harnesses.iter().enumerate() {
        for (sg, ts) in ho.tubes.iter().enumerate() {
            for b in ts {
                bodies.push(b.clone());
                tubes.push((h, sg, bodies.len() - 1));
            }
        }
    }
    let keys: Vec<u64> = bodies.iter().map(|b| body_key(b)).collect();
    let mut fresh: Vec<(u64, usize)> = vec![];
    for (k, key) in keys.iter().enumerate() {
        if !meshes.by_key.contains_key(key) && !fresh.iter().any(|f| f.0 == *key) {
            fresh.push((*key, k));
        }
    }
    let made: Vec<PartMesh> = crate::plat::par_map(&fresh, 4, |&(_, k)| {
        tess::build_part_coarse(&bodies[k]).unwrap_or_else(|_| PartMesh::empty())
    });
    let mut new_meshes = vec![];
    for ((key, k), m) in fresh.iter().zip(made) {
        meshes.bodies.push(bodies[*k].clone());
        meshes.by_key.insert(*key, meshes.all.len());
        new_meshes.push((meshes.all.len(), m.clone()));
        meshes.boxes.push(crate::explode::mesh_box(&m));
        meshes.all.push(m);
    }
    let mut occ = vec![];
    let mut placed = vec![];
    let mut exact = vec![];
    for (i, ((path, file, pose), part)) in out.occurrences.iter().zip(&out.occ_part).enumerate() {
        let placement = part.map(|k| {
            exact.push((meshes.by_key[&keys[k]], *pose, path.clone()));
            placed.push((meshes.by_key[&keys[k]], rows_of(pose)));
            placed.len() - 1
        });
        let tooling = tool_of.get(i).copied().flatten().map(|k| {
            placed.push((meshes.by_key[&keys[k]], rows_of(pose)));
            placed.len() - 1
        });
        occ.push(Occ {
            path: path.clone(),
            file: file.clone(),
            placement,
            tooling,
            material: out.part_docs.get(file).and_then(|d| d.props.material.clone()),
        });
    }
    let mut harness_placed = vec![];
    for (h, sg, k) in tubes {
        placed.push((meshes.by_key[&keys[k]], rows_of(&forge_math::Frame::WORLD)));
        harness_placed.push((h, HarnessPiece::Sleeve(sg), placed.len() - 1));
    }
    // and every wire its own tube, meshed straight from its centreline; the ties and clips
    let mut mesh_once = |key: u64, make: &dyn Fn() -> forge_harness::wires::TubeMesh| -> usize {
        match meshes.by_key.get(&key) {
            Some(&m) => m,
            None => {
                let part = crate::tess::tube_part(&make());
                let m = meshes.all.len();
                meshes.bodies.push(Arc::new(forge_topo::Body::default()));
                meshes.by_key.insert(key, m);
                new_meshes.push((m, part.clone()));
                meshes.boxes.push(crate::explode::mesh_box(&part));
                meshes.all.push(part);
                m
            }
        }
    };
    for (h, ho) in out.harnesses.iter().enumerate() {
        let extras = [
            (
                HarnessPiece::Ties,
                ho.ties
                    .iter()
                    .map(|t| [t.at.x, t.at.y, t.at.z, t.d])
                    .collect::<Vec<_>>(),
            ),
            (
                HarnessPiece::Clips,
                ho.clips.iter().map(|c| [c.at.x, c.at.y, c.at.z, c.d]).collect(),
            ),
        ];
        for (piece, sig) in extras {
            if sig.is_empty() {
                continue;
            }
            let key = {
                use std::hash::{Hash, Hasher};
                let mut hh = std::collections::hash_map::DefaultHasher::new();
                (piece == HarnessPiece::Ties).hash(&mut hh);
                for v in sig.iter().flatten() {
                    v.to_bits().hash(&mut hh);
                }
                hh.finish()
            };
            let m = match piece {
                HarnessPiece::Ties => mesh_once(key, &|| forge_harness::wires::ties_mesh(&ho.ties)),
                _ => mesh_once(key, &|| {
                    forge_harness::wires::merge(
                        ho.clips.iter().map(forge_harness::wires::clip_mesh).collect(),
                    )
                }),
            };
            placed.push((m, rows_of(&forge_math::Frame::WORLD)));
            harness_placed.push((h, piece, placed.len() - 1));
        }
    }
    for (h, ho) in out.harnesses.iter().enumerate() {
        for (w, path) in ho.paths.iter().enumerate() {
            let Some((pts, r)) = path else { continue };
            let m = mesh_once(wire_key(pts, *r), &|| {
                forge_harness::wires::tube_mesh(pts, *r, WIRE_SIDES)
            });
            placed.push((m, rows_of(&forge_math::Frame::WORLD)));
            harness_placed.push((h, HarnessPiece::Wire(w), placed.len() - 1));
            // its tracers: helical bands, the second opposite the first, a turn every 12 ODs
            let stripes = forge_lang::harness::colour_codes(&ho.wires[w].colour)
                .len()
                .saturating_sub(1);
            for k in 0..stripes.min(2) {
                let phase = k as f64 * std::f64::consts::PI;
                let pitch = 24.0 * *r;
                let key = wire_key(pts, *r + 1000.0 * (k + 1) as f64);
                let m = mesh_once(key, &|| {
                    forge_harness::wires::stripe_mesh(pts, *r, phase, 0.45, pitch)
                });
                placed.push((m, rows_of(&forge_math::Frame::WORLD)));
                harness_placed.push((h, HarnessPiece::Stripe(w, k), placed.len() - 1));
            }
        }
    }
    let now: Vec<usize> = placed.iter().map(|p| p.0).collect();
    let restage = shape.as_ref() != Some(&now) || gpu.is_some();
    let all = (restage && gpu.is_none()).then(|| meshes.all.clone());
    let view = if restage && let Some(gpu) = gpu.take() {
        *shape = Some(now);
        let parts: Vec<PartMesh> = if meshes.all.is_empty() {
            vec![PartMesh::empty()]
        } else {
            meshes.all.clone()
        };
        let placements: Vec<Placement> = if placed.is_empty() {
            vec![Placement::at(0, [0.0; 3])]
        } else {
            placed
                .iter()
                .map(|(m, rows)| Placement {
                    part: *m as u32,
                    rows: *rows,
                    tint: PART_TINT,
                })
                .collect()
        };
        let mut scene = Scene::new(&part_info(&parts), placements);
        scene.set_explode(0.0);
        scene.set_part_boxes(meshes.boxes.clone());
        #[allow(unused_mut)]
        let mut made = make_view(gpu, parts, scene);
        // the renderer holds the first so many of these meshes, all of them then
        #[cfg(not(all(target_arch = "wasm32", target_feature = "atomics")))]
        if !meshes.all.is_empty() {
            made.0.set_lineage(Some(meshes.lineage()));
        }
        Some(made)
    } else {
        if restage {
            *shape = Some(now);
        }
        None
    };
    let parts = meshes.all.len();
    let meshed = new_meshes.len();
    let asm = AsmView {
        body_chains: run.body_chains.clone(),
        occ,
        placed,
        meshes: new_meshes,
        restage: all,
        lineage: meshes.lineage(),
        joints: out.joints.clone(),
        mobility: out.mobility,
        bom: out.bom.clone(),
        bom_lines: std::sync::Arc::new([
            forge_lang::bom::lines(out, forge_lang::bom::Level::Flat),
            forge_lang::bom::lines(out, forge_lang::bom::Level::Top),
        ]),
        bom_spec: out.more.bom_spec.clone(),
        explodes: out.more.explodes.clone(),
        expects: out.expects.clone(),
        overlap: out.overlap.as_ref().map(|_| (out.interferences, out.intended)),
        timings: out.timings.clone(),
        parts,
        meshed,
        boxes: meshes.boxes.clone(),
        grounded: out.grounded.clone(),
        insts: out.insts.clone(),
        links: out.links.clone(),
        link_at: out.link_at.clone(),
        poses: out.poses.clone(),
        harnesses: out.harnesses.clone(),
        harness_placed,
        thermo_files: out
            .part_docs
            .iter()
            .filter(|d| !d.1.thermos.is_empty())
            .map(|d| d.0.clone())
            .collect(),
        inspect: Arc::new(crate::gui::gui_inspect::InspectData {
            bodies: meshes.bodies.clone(),
            placed: exact.iter().map(|e| (e.0, e.1)).collect(),
            names: exact.into_iter().map(|e| e.2).collect(),
            props: run.props.clone(),
            physical: None,
            asm: Some(Arc::new(forge_lang::asm::AsmOut {
                occurrences: out.occurrences.clone(),
                occ_body: out.occ_body.clone(),
                part_docs: out.part_docs.clone(),
                ..Default::default()
            })),
        }),
    };
    (Some(asm), view)
}

/// A part's colour in an assembly, and a selected one's.
pub const PART_TINT: [f32; 4] = crate::palette::GREY;
/// A harness's tubes: a wire bundle's dark sleeve.
pub const HARNESS_TINT: [f32; 4] = [0.22, 0.23, 0.26, 0.0];
/// Cable ties (black nylon) and clips (grey nylon).
pub const TIE_TINT: [f32; 4] = [0.07, 0.07, 0.08, 0.0];
pub const CLIP_TINT: [f32; 4] = [0.40, 0.42, 0.45, 0.0];
pub const PICKED_TINT: [f32; 4] = [0.95, 0.55, 0.15, 0.0];
pub const CLASH_TINT: [f32; 4] = [0.90, 0.20, 0.20, 0.0];
/// A mould's colour among the parts: tooling.
pub const TOOL_TINT: [f32; 4] = [0.55, 0.58, 0.62, 0.0];

/// A .fg part open in the app.
pub struct Session {
    pub path: Option<String>,
    pub src: String,
    /// What the file holds.
    pub saved: String,
    undo: Vec<String>,
    redo: Vec<String>,
    /// Steps made from outside (the Agent tab): the undo depth each made, its label and key.
    tags: Vec<(usize, String, u64)>,
    jobs: Sender<Work>,
    /// A new GPU picture asked for: the old one was let go to save memory.
    gpus: Sender<Gpu>,
    /// What its last build read of the disk.
    pub deps: Reads,
    built: Receiver<Msg>,
    /// The last text sent to the worker, and the last one back.
    pub seq: u64,
    pub done: u64,
    sent_at: Vec<(u64, Instant)>,
    /// From sending a text to its build being back, the last time.
    pub round_ms: f64,
    /// The ops applied, in order.
    pub ops: Vec<Op>,
    /// An assembly runs its overlap check (asked for once, kept: after a drag it re-tests only
    /// what moved).
    pub overlap: bool,
    /// The last build's times: forge-lang's (its stages), and meshing for the screen.
    pub timings: Timings,
    pub build_ms: f64,
    pub mesh_ms: f64,
    /// The last build that changed the part's shape.
    pub changed: u64,
    /// The last build whose whole mesh came, and that mesh's time.
    pub whole: u64,
    pub whole_ms: f64,
    /// What's built is a dialog's preview, not the file.
    pub previewing: bool,
    /// Tells its build thread to stop: set when the document closes.
    stop: Arc<AtomicBool>,
    /// The browser's end of part: the statement builds stop after (None: the whole part).
    until: Until,
    /// In the single-threaded browser build, the worker itself and its queue: stepped by `poll`.
    #[cfg(all(target_arch = "wasm32", not(target_feature = "atomics")))]
    worker: Box<(Worker, Receiver<Work>)>,
    /// A SERVED part's link to the server (None: LOCAL, today's path exactly).
    pub sync: Option<Box<dyn crate::sync_link::Link>>,
    /// Builds of the server's own text: (this session's build seq, the server's seq), for the
    /// body hash each reports.
    sync_builds: Vec<(u64, u64)>,
    /// Something the link has to say (a refused op, a divergence): the app shows it.
    pub sync_note: Option<String>,
    /// The text changed from the server since the app last looked.
    pub sync_changed: bool,
    /// The link's first snapshot has been taken in.
    sync_seen: bool,
    /// Revision paired with the text most recently received by the editor.
    sync_base: u64,
    /// The link's last note, kept (the GUI takes `sync_note` for its status line; a test or the
    /// page's state reads this).
    pub sync_said: Option<String>,
    /// Who else is in this served part and what each has open: (account, feature or "").
    pub people: Vec<(String, String)>,
    /// Edits the server refused, kept for the user until dismissed (the refusal list).
    pub refused: Vec<forge_sync::RefusedEdit>,
    /// The last release of this part: (revision, signed tag, who released it).
    pub released: Option<(String, String, String)>,
    /// A served assembly's parts this user may not open (as the assembly writes them): the
    /// server sent each as built geometry; shown in full, never opened or edited.
    pub restricted: Vec<String>,
    /// Where each restricted part's restriction sits (a folder), when the server said.
    pub restricted_at: std::collections::HashMap<String, String>,
    /// Part files asked of the server already, and the answers still to come.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    parts_asked: std::collections::HashSet<String>,
    part_rx: Vec<Receiver<crate::sync_link::Fetched>>,
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    part_waker: Arc<dyn Fn() + Send + Sync>,
    /// A SERVED part's file on disk: kept at the server's text, watched for hand edits.
    #[cfg(not(target_arch = "wasm32"))]
    sync_file: Option<crate::sync_link::SyncFile>,
    /// A link waiting for the server's text to be seen to match the file's and the editor's (the
    /// first open since the project was served): it attaches then, or syncing pauses.
    sync_wait: Option<Box<dyn crate::sync_link::Link>>,
    /// Why this served part is not syncing (a hand edit, a refused Hello): shown for as long as
    /// it holds, whatever else the status line says.
    pub sync_paused: Option<String>,
}

impl Drop for Session {
    fn drop(&mut self) {
        // A queued edit may be newer than the last frame's sync poll.
        #[cfg(not(target_arch = "wasm32"))]
        if let (Some(file), Some(link)) = (&mut self.sync_file, &self.sync) {
            file.keep_pending(link.saved());
        }
        // its thread finishes the build it's in, does no GPU work after, and ends
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Session {
    /// A session on this text; the first build starts at once.
    pub fn new(
        path: Option<String>,
        src: String,
        gpu: Option<Gpu>,
        waker: Arc<dyn Fn() + Send + Sync>,
    ) -> Session {
        let part_waker = waker.clone();
        let (jobs, rx) = channel();
        let (gpus, gpu_rx) = channel();
        let deps = Reads::default();
        let (tx, built) = channel();
        // fonts and imported files are found beside the part
        let dir = path
            .as_deref()
            .and_then(|p| std::path::Path::new(p).parent().map(|d| d.to_path_buf()));
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let until = Arc::new(std::sync::Mutex::new(None));
        let upto = until.clone();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let h = std::thread::Builder::new()
                .name("forge-fg".into())
                .spawn({
                    let (file, deps) = (path.clone(), deps.clone());
                    move || work((dir, file, deps), (rx, gpu_rx), tx, gpu, (waker, flag, upto))
                })
                .expect("a thread");
            let mut b = BUILDERS.lock().unwrap_or_else(|e| e.into_inner());
            b.retain(|x| !x.2.is_finished());
            b.push((std::thread::current().id(), stop.clone(), h));
        }
        // the threaded browser build: the worker on a thread of its own (a Web Worker on the page's
        // memory), as natively
        #[cfg(all(target_arch = "wasm32", target_feature = "atomics"))]
        {
            let (file, deps) = (path.clone(), deps.clone());
            crate::plat::spawn("forge-fg", move || {
                work_threaded((dir, file, deps), (rx, gpu_rx), tx, gpu, (waker, flag, upto))
            });
        }
        // the browser's one thread: the worker steps when the host polls (see `poll`)
        #[cfg(all(target_arch = "wasm32", not(target_feature = "atomics")))]
        let worker = Box::new((
            Worker::new(
                (dir, path.clone(), deps.clone()),
                gpu_rx,
                tx,
                gpu,
                (waker, flag, upto),
            ),
            rx,
        ));
        // the undo depth kept with the file, when its log ends on what the file holds
        let (undo, redo) = path
            .as_deref()
            .and_then(|p| forge_lang::undo::history(std::path::Path::new(p), &src))
            .unwrap_or_default();
        let mut s = Session {
            path,
            saved: src.clone(),
            src,
            undo,
            redo,
            tags: vec![],
            jobs,
            gpus,
            deps,
            built,
            seq: 0,
            done: 0,
            sent_at: vec![],
            round_ms: 0.0,
            ops: vec![],
            overlap: false,
            timings: Timings::default(),
            build_ms: 0.0,
            mesh_ms: 0.0,
            whole: 0,
            whole_ms: 0.0,
            changed: 0,
            previewing: false,
            stop,
            until,
            #[cfg(all(target_arch = "wasm32", not(target_feature = "atomics")))]
            worker,
            sync: None,
            sync_builds: vec![],
            sync_note: None,
            people: vec![],
            restricted: vec![],
            restricted_at: Default::default(),
            parts_asked: Default::default(),
            part_rx: vec![],
            part_waker,
            refused: vec![],
            released: None,
            sync_changed: false,
            sync_seen: false,
            sync_base: 0,
            sync_said: None,
            #[cfg(not(target_arch = "wasm32"))]
            sync_file: None,
            sync_wait: None,
            sync_paused: None,
        };
        s.rebuild();
        s
    }

    pub fn open(path: &str, gpu: Option<Gpu>, waker: Arc<dyn Fn() + Send + Sync>) -> Result<Session, String> {
        let src = forge_dirs::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        // a hand edit since the app last wrote the file (an editor, a git checkout): this
        // document is not synced (nothing is sent from a text the server does not have, and the
        // edit is never written over); DESIGN.md §15.4, merge in phase 4. Looked at before the
        // link starts, so a paused part never sends its kept ops.
        #[cfg(not(target_arch = "wasm32"))]
        let file = crate::sync_link::SyncFile::open(std::path::Path::new(path), &src);
        #[cfg(not(target_arch = "wasm32"))]
        let paused = file.as_ref().and_then(|f| f.paused.clone());
        #[cfg(target_arch = "wasm32")]
        let paused: Option<String> = None;
        // the client kept when the app last closed (its unacked ops), when the file is the one
        // it was kept with
        #[cfg(not(target_arch = "wasm32"))]
        let kept = file.as_ref().and_then(|f| f.kept_client());
        #[cfg(target_arch = "wasm32")]
        let kept: Option<String> = None;
        // LOCAL or SERVED: looked at once, here (a broken remote.toml is said, never ignored)
        let link = match paused {
            Some(_) => None,
            None => crate::sync_link::open(path, waker.clone(), kept).transpose()?,
        };
        let mut s = Session::new(Some(path.to_string()), src, gpu, waker);
        if let Some(why) = paused {
            s.sync_note = Some(why.clone());
            s.sync_paused = Some(why);
        } else if link.is_some() {
            #[cfg(not(target_arch = "wasm32"))]
            let verified = file.as_ref().is_none_or(|f| f.verified());
            #[cfg(target_arch = "wasm32")]
            let verified = true;
            #[cfg(not(target_arch = "wasm32"))]
            {
                s.sync_file = file;
            }
            if verified {
                s.attach(link);
            } else {
                // the first open since the project was served: attached once the texts match
                s.sync_wait = link;
            }
        }
        Ok(s)
    }

    /// A SERVED part: linked, or waiting to attach (its first open, until the texts are seen
    /// to match).
    pub fn served(&self) -> bool {
        self.sync.is_some() || self.sync_wait.is_some()
    }

    /// Syncs a paused served part again (after a sign-in): its link opened afresh, attached once
    /// the server's text is seen to match the file's.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn resync(&mut self) -> Result<(), String> {
        let Some(path) = self.path.clone() else {
            return Ok(());
        };
        let Some(link) = crate::sync_link::open(&path, self.part_waker.clone(), None).transpose()? else {
            return Ok(());
        };
        self.sync_file = crate::sync_link::SyncFile::open(std::path::Path::new(&path), &self.src);
        if let Some(why) = self.sync_file.as_ref().and_then(|f| f.paused.clone()) {
            // a hand edit still holds the part LOCAL
            self.sync_file = None;
            return Err(why);
        }
        self.sync_paused = None;
        self.sync = None;
        self.sync_wait = Some(link);
        self.sync_note = Some("Syncing with the server".into());
        Ok(())
    }

    /// True while a served part's connection is down: edits are taken and wait to be sent.
    pub fn offline(&self) -> bool {
        self.sync.as_ref().is_some_and(|l| !l.connected())
    }

    /// Edits made here that the server has not acknowledged yet.
    pub fn waiting(&self) -> usize {
        self.sync.as_ref().map_or(0, |l| l.pending())
    }

    /// Tells the others which feature this user has open (presence bubbles); nothing on a
    /// LOCAL part.
    pub fn set_presence(&self, feature: Option<String>) {
        if let Some(l) = &self.sync {
            l.presence(feature);
        }
    }

    /// A served assembly's parts that this clone lacks: asked of the server (once each), and
    /// the part rebuilt when one comes (research/hosted/DESIGN.md §17.10, hidden parts).
    fn sync_parts(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = &self.path
            && let Some(rx) = crate::sync_link::fetch_missing(
                path,
                &self.src,
                &mut self.parts_asked,
                self.part_waker.clone(),
            )
        {
            self.part_rx.push(rx);
        }
        let mut got = vec![];
        self.part_rx.retain(|rx| {
            loop {
                match rx.try_recv() {
                    Ok(f) => got.push(f),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break true,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break false,
                }
            }
        });
        if got.is_empty() {
            return;
        }
        for (lit, r) in got {
            match r {
                Ok((can_open, at)) => {
                    if !can_open && !self.restricted.contains(&lit) {
                        if let Some(at) = at {
                            self.restricted_at.insert(lit.clone(), at);
                        }
                        self.restricted.push(lit);
                    }
                }
                Err(why) => {
                    self.sync_note = Some(format!("Can't show {lit}: {why}"));
                    self.sync_said = self.sync_note.clone();
                }
            }
        }
        self.rebuild();
    }

    /// True if `file` (a path the app would open) is a part this user may not open: shared as
    /// built geometry only.
    pub fn is_restricted(&self, file: &str) -> bool {
        let dir = self
            .path
            .as_deref()
            .and_then(|p| std::path::Path::new(p).parent());
        self.restricted
            .iter()
            .any(|lit| dir.is_some_and(|d| d.join(lit) == std::path::Path::new(file)) || lit == file)
    }

    /// Takes a refused edit off the refusal list (None: all of them).
    pub fn dismiss_refused(&mut self, id: Option<u64>) {
        match id {
            Some(id) => self.refused.retain(|r| r.id != id),
            None => self.refused.clear(),
        }
    }

    /// Asks the server to release this part (editors only): a revision and a tag signed with
    /// the server's key. False on a LOCAL part.
    pub fn release(&mut self, reason: &str) -> bool {
        let Some(l) = &self.sync else { return false };
        l.release(reason);
        self.sync_note = Some("Release asked for: the server builds and signs it".into());
        self.sync_said = self.sync_note.clone();
        true
    }

    /// The link takes the document over: the server's history is the undo from now on (the
    /// file's own log is not used).
    fn attach(&mut self, link: Option<Box<dyn crate::sync_link::Link>>) {
        self.sync = link;
        self.undo.clear();
        self.redo.clear();
    }

    /// The link let go: the document stays open, LOCAL, with `why` said (and kept on screen).
    fn pause_sync(&mut self, why: String) {
        self.sync = None;
        self.sync_wait = None;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.sync_file = None;
        }
        self.sync_note = Some(why.clone());
        self.sync_paused = Some(why);
    }

    /// Paused for a hand edit: the file's text, the one kept, is what the editor shows from now
    /// on (a Save then writes it, never the server's text over it).
    #[cfg(not(target_arch = "wasm32"))]
    fn pause_for_hand_edit(&mut self, why: String) {
        self.pause_sync(why);
        if let Some(path) = &self.path
            && let Ok(disk) = forge_dirs::fs::read_to_string(path)
            && disk != self.src
        {
            self.src = disk.clone();
            self.saved = disk;
            self.previewing = false;
            self.sync_changed = true;
            self.rebuild();
        }
    }

    /// A link waiting to attach (see `sync_wait`): its news, and the check once it is ready.
    fn sync_wait_poll(&mut self) {
        let Some(l) = &self.sync_wait else { return };
        for e in l.poll() {
            match e {
                forge_sync::Event::Stopped(why) => {
                    return self.pause_sync(format!("Not synced: the server refused this part: {why}"));
                }
                forge_sync::Event::Closed(why) => self.sync_note = Some(closed_words(&why)),
                forge_sync::Event::Said(why) => self.sync_note = Some(format!("Server: {why}")),
                _ => {}
            }
        }
        if !l.ready() {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        let checked = match &mut self.sync_file {
            Some(f) => f.verify(&l.text(), &self.src),
            None => Ok(()),
        };
        #[cfg(target_arch = "wasm32")]
        let checked: Result<(), String> = Ok(());
        match checked {
            Ok(()) => {
                let l = self.sync_wait.take();
                self.attach(l);
                self.sync_note = Some("Syncing with the server".into());
            }
            Err(why) => self.pause_sync(why),
        }
    }

    /// A SERVED part: the link's news since the last poll (text from collaborators, refusals,
    /// divergences), and the body hashes of builds of the server's text.
    fn sync_poll(&mut self, got: &[Msg]) {
        if self.sync_wait.is_some() {
            return self.sync_wait_poll();
        }
        if self.sync.is_none() {
            return;
        }
        // a served assembly's parts not in this clone: built geometry from the server
        self.sync_parts();
        let Some(l) = &self.sync else { return };
        for e in l.poll() {
            match e {
                forge_sync::Event::Changed => {}
                forge_sync::Event::Refused { refusal, .. } => {
                    self.sync_note = Some(format!("Not shared: {}", refusal.text()));
                }
                forge_sync::Event::TextDiverged { .. } => {
                    self.sync_note = Some("Your copy differed from the server's: reloaded it".to_string());
                }
                forge_sync::Event::BuildDiverged { by, .. } => {
                    self.sync_note = Some(format!(
                        "{by}'s build of this part came out different from yours: reported to the server"
                    ));
                }
                forge_sync::Event::Versioned { name, .. } => {
                    self.sync_note = Some(format!("Version {name} written"));
                }
                forge_sync::Event::Closed(why) => self.sync_note = Some(closed_words(&why)),
                forge_sync::Event::Said(why) => self.sync_note = Some(format!("Server: {why}")),
                // refused for good (a bad token, another kernel, a quarantined document): edits
                // would only queue; syncing pauses and says why
                forge_sync::Event::Stopped(why) => {
                    return self.pause_sync(format!("Not synced: the server refused this part: {why}"));
                }
                forge_sync::Event::Rtt(_) => {}
                // the others: this account's own entries are not bubbles
                forge_sync::Event::Presence(people) => {
                    let you = l.you();
                    self.people = people.into_iter().filter(|(n, _)| *n != you).collect();
                }
                forge_sync::Event::Released { rev, tag, by } => {
                    self.sync_note = Some(format!("Released as revision {rev} by {by}"));
                    self.released = Some((rev, tag, by));
                }
            }
        }
        // the refusal list: kept until the user dismisses each (bounded, oldest dropped)
        if let Some(l) = &self.sync {
            self.refused.extend(l.take_refused());
            let over = self.refused.len().saturating_sub(REFUSED_KEPT);
            self.refused.drain(..over);
        }
        if self.sync_note.is_some() {
            self.sync_said = self.sync_note.clone();
        }
        // the file on disk: written with the server's text, and watched for hand edits; the
        // unacked ops kept beside it, for the next open
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(f) = &mut self.sync_file {
            f.keep_pending(l.saved());
            if let Err(why) = f.tick(l.ready() && l.pending() == 0, || l.text()) {
                return self.pause_for_hand_edit(why);
            }
        }
        let Some(l) = &self.sync else { return };
        let (base, text) = l.snapshot();
        self.sync_base = base;
        if l.ready() && text == self.src && !self.sync_seen {
            // the server's first word, the same text as the file's: build it as the server's (its
            // hash is then reported; the build before the link was ready had no seq)
            self.sync_seen = true;
            self.rebuild();
            return;
        }
        if l.ready() && text != self.src {
            self.sync_seen = true;
            // a collaborator's op (or one of ours refused): the server's text, not an undo step
            self.src = text;
            self.saved = self.src.clone();
            self.previewing = false;
            self.sync_changed = true;
            self.rebuild();
        }
        for m in got {
            if let Msg::Built(b) = m
                && b.ok
                && let Some(k) = self.sync_builds.iter().position(|x| x.0 == b.seq)
            {
                let server_seq = self.sync_builds[k].1;
                self.sync_builds.drain(..=k);
                // a part's body, or an assembly's placed parts (forge_sync::run_hash's rule)
                let hash = b.inspect.as_ref().and_then(|i| {
                    if i.asm.is_some() {
                        let placed = i
                            .placed
                            .iter()
                            .filter_map(|(k, f)| Some((&**i.bodies.get(*k)?, f)));
                        Some(forge_sync::hash_placed(placed))
                    } else {
                        i.bodies.first().map(|b| forge_sync::hash_body(b))
                    }
                });
                if let Some(h) = hash
                    && let Some(l) = &self.sync
                {
                    l.built(server_seq, h);
                }
            }
        }
    }

    /// Its view made again from scratch, on this GPU: after it was let go while the tab was idle.
    pub fn regpu(&mut self, gpu: Gpu) -> u64 {
        let _ = self.gpus.send(gpu);
        self.rebuild()
    }

    /// An assembly's overlap check, from now on.
    pub fn check_overlap(&mut self) -> u64 {
        self.overlap = true;
        self.rebuild()
    }

    /// Builds the text as it stands (through the warm stages).
    pub fn rebuild(&mut self) -> u64 {
        self.seq += 1;
        self.sent_at.push((self.seq, Instant::now()));
        if let Some(l) = &self.sync
            && l.pending() == 0
            && l.ready()
            && !self.previewing
            && self.until().is_none()
            && let (server_seq, server_text) = l.snapshot()
            && server_text == self.src
        {
            // a build of exactly the server's text at its seq, whole (not rolled back by an end
            // of part, not a preview): its hash is reported (clients review M3; an assembly's
            // sibling parts are read from this disk and can still lag the server's)
            self.sync_builds.push((self.seq, server_seq));
            if self.sync_builds.len() > 64 {
                self.sync_builds.remove(0);
            }
        }
        let _ = self
            .jobs
            .send(Work::Text((self.seq, self.src.clone(), self.overlap)));
        self.seq
    }

    /// Joint values set straight in the assembly's kept solve (a drag's): the poses come back as
    /// `Msg::Posed`, the text and what's built from it unchanged.
    pub fn drive(&mut self, drives: Vec<Drive>) -> u64 {
        self.seq += 1;
        self.sent_at.push((self.seq, Instant::now()));
        // what's on screen is no longer the file's
        self.previewing = true;
        let _ = self.jobs.send(Work::Drive(self.seq, drives));
        self.seq
    }

    /// What the worker has finished.
    pub fn poll(&mut self) -> Vec<Msg> {
        #[cfg(all(target_arch = "wasm32", not(target_feature = "atomics")))]
        {
            let (w, jobs) = &mut *self.worker;
            if let Some(first) = w.next.take().or_else(|| jobs.try_recv().ok()) {
                w.step(first, jobs);
            }
        }
        let got: Vec<Msg> = self.built.try_iter().collect();
        if self.sync.is_some() || self.sync_wait.is_some() {
            self.sync_poll(&got);
        }
        for m in &got {
            match m {
                Msg::Built(b) => {
                    // a preview is on screen, its build still to come
                    // done once checked: the shape alone, or a preview, has its checks to come
                    if !b.preview && b.checked {
                        self.done = b.seq;
                    }
                    if b.delta.is_some() || b.mesh.is_some() {
                        self.changed = b.seq;
                    }
                    // the first build comes whole
                    if b.mesh.is_some() {
                        self.whole = b.seq;
                    }
                    self.timings = b.timings.clone();
                    (self.build_ms, self.mesh_ms) = (b.build_ms, b.mesh_ms);
                    if let Some(&(_, t)) = self.sent_at.iter().find(|s| s.0 == b.seq) {
                        self.round_ms = t.elapsed().as_secs_f64() * 1e3;
                    }
                    self.sent_at.retain(|s| s.0 > b.seq);
                }
                Msg::Final { seq, mesh_ms, .. } => {
                    self.whole = *seq;
                    self.whole_ms = *mesh_ms;
                }
                Msg::Posed { seq, ms, .. } => {
                    self.done = *seq;
                    self.build_ms = *ms;
                    if let Some(&(_, t)) = self.sent_at.iter().find(|s| s.0 == *seq) {
                        self.round_ms = t.elapsed().as_secs_f64() * 1e3;
                    }
                    self.sent_at.retain(|s| s.0 > *seq);
                }
                Msg::Warm(_) => {}
            }
        }
        got
    }

    /// A refactor between this file and others (Make / Extract / Inline Component): all or
    /// nothing, the files it makes written beside this one, one undo step for this file's text.
    pub fn refactor(&mut self, r: &forge_lang::refactor::Refactor) -> Result<Vec<String>, Error> {
        // beside the file only (an untitled one is refused, never the cwd), read inside the project
        let w = forge_lang::refactor::run_on_disk(
            self.path.as_deref().map(std::path::Path::new),
            None,
            &self.src,
            r,
        )?;
        self.set_text(w.doc);
        Ok(w.files.into_iter().map(|f| f.0).collect())
    }

    /// Applies a typed op through forge-lang: refused, with its typed error, if the result
    /// wouldn't check; else the new text builds.
    pub fn apply(&mut self, op: Op) -> Result<Option<Reach>, Error> {
        let dir = self
            .path
            .as_deref()
            .and_then(|f| forge_dirs::fs::canonicalize(f).ok())
            .and_then(|f| f.parent().map(|d| d.to_path_buf()));
        let (text, reach) = edit::apply_checked_in(&self.src, &op, dir)?;
        if self.sync.is_some() {
            let shared: forge_sync::Edit = op.clone().into();
            if self.unshareable(&shared) {
                return Ok(None);
            }
            if let Some(l) = &self.sync {
                l.local_on(self.sync_base, &self.src, shared, text.clone())?;
            }
        }
        self.take_text(text);
        self.ops.push(op);
        Ok(reach)
    }

    /// A SERVED part shares an edit whole or not at all, and the server reads none past the
    /// protocol's caps (256 ops, 512 KiB: `forge_sync::check_edit`). Such an edit is not made,
    /// and said (sent, it would stop syncing, and be sent again on every reconnect).
    fn unshareable(&mut self, edit: &forge_sync::Edit) -> bool {
        match forge_sync::check_edit(edit) {
            Ok(()) => false,
            Err(r) => {
                self.sync_note = Some(format!("Not made: {}", r.text()));
                true
            }
        }
    }

    /// Several ops as one edit, one undo step: refused whole if the result wouldn't check.
    pub fn apply_all(&mut self, ops: Vec<Op>) -> Result<(), Error> {
        self.apply_all_with(ops, &edit::At::default())
    }

    /// `apply_all`, checked where the document is (its folder): what reads a file beside it (a
    /// DXF in a sketch) is read in the check too.
    pub fn apply_all_here(&mut self, ops: Vec<Op>) -> Result<(), Error> {
        let at = edit::At {
            dir: self
                .path
                .as_deref()
                .and_then(|p| std::path::Path::new(p).parent().map(std::path::Path::to_path_buf)),
            ..edit::At::default()
        };
        self.apply_all_with(ops, &at)
    }

    fn apply_all_with(&mut self, ops: Vec<Op>, at: &edit::At) -> Result<(), Error> {
        let text = edit::apply_all_checked_at(&self.src, &ops, at)?;
        if self.sync.is_some() {
            // one edit: one op id, one log record, committed whole or refused whole (M5)
            let shared = match ops.as_slice() {
                [] => return Ok(()),
                [op] => forge_sync::Edit::One(op.clone()),
                _ => forge_sync::Edit::Batch(ops.clone()),
            };
            if self.unshareable(&shared) {
                return Ok(());
            }
            if let Some(l) = &self.sync {
                l.local_on(self.sync_base, &self.src, shared, text.clone())?;
            }
        }
        self.take_text(text);
        self.ops.extend(ops);
        Ok(())
    }

    /// A dialog's preview: these ops' text built in the file's place, the file's text kept (an
    /// op that doesn't apply previews the file as it is); None builds the file's own again.
    pub fn preview(&mut self, ops: Option<&[Op]>) -> u64 {
        let text = ops.and_then(|o| edit::apply_all_checked(&self.src, o).ok());
        self.previewing = text.is_some();
        self.seq += 1;
        self.sent_at.push((self.seq, Instant::now()));
        let _ = self.jobs.send(Work::Text((
            self.seq,
            text.unwrap_or_else(|| self.src.clone()),
            self.overlap,
        )));
        self.seq
    }

    /// A text that is not a typed op's (a refactor, units, a reload, a merge): in a SERVED part
    /// only typed ops are shared in phase 1 (DESIGN.md §15.4: hand edits become ops or SetText
    /// in phase 4), so it is refused there and said.
    fn set_text(&mut self, text: String) {
        if self.sync.is_some() {
            if text != self.src {
                self.sync_note =
                    Some("Not made: in a served project only typed edits are shared for now".into());
            }
            return;
        }
        self.take_text(text);
    }

    fn take_text(&mut self, text: String) {
        self.previewing = false;
        let old = std::mem::replace(&mut self.src, text);
        self.undo.push(old);
        self.redo.clear();
        self.tags.retain(|t| t.0 < self.undo.len());
        self.rebuild();
    }

    /// Text from outside the app's own edits, as one labelled undo step: a later text under the
    /// same key, with nothing done between, joins that step. `on_disk`: the file holds it.
    pub fn external(&mut self, text: String, label: &str, key: u64, on_disk: bool) {
        if on_disk {
            self.saved = text.clone();
        }
        if text == self.src {
            return;
        }
        let joins = self
            .tags
            .last()
            .is_some_and(|t| t.2 == key && t.0 == self.undo.len() && self.redo.is_empty());
        if joins {
            self.previewing = false;
            self.src = text;
            self.rebuild();
        } else {
            self.set_text(text);
            self.tags.push((self.undo.len(), label.to_string(), key));
        }
    }

    /// The label and key of the step Undo would take back, if it came from outside.
    pub fn undo_tag(&self) -> Option<(&str, u64)> {
        let t = self.tags.iter().rev().find(|t| t.0 == self.undo.len())?;
        Some((&t.1, t.2))
    }

    pub fn undo(&mut self) -> bool {
        if let Some(l) = &self.sync {
            // hosted undo: the inverse of this user's last op, others' edits kept
            return match l.undo() {
                None => false,
                Some(Ok(())) => {
                    (self.sync_base, self.src) = l.snapshot();
                    self.rebuild();
                    true
                }
                Some(Err(why)) => {
                    // (a barrier's reason says "Can't undo" itself)
                    self.sync_note = Some(if why.starts_with("Can't undo") {
                        why
                    } else {
                        format!("Undo: {why}")
                    });
                    false
                }
            };
        }
        let Some(prev) = self.undo.pop() else { return false };
        self.redo.push(std::mem::replace(&mut self.src, prev));
        self.rebuild();
        true
    }

    pub fn redo(&mut self) -> bool {
        if self.sync.is_some() {
            return false;
        }
        let Some(next) = self.redo.pop() else { return false };
        self.undo.push(std::mem::replace(&mut self.src, next));
        self.rebuild();
        true
    }

    pub fn dirty(&self) -> bool {
        self.src != self.saved
    }

    /// The file's text as it is on disk now, read again: an undo step back to what was here.
    pub fn reload(&mut self, text: String) {
        self.saved = text.clone();
        self.set_text(text);
    }

    /// The file changed on disk to `disk` while this has unsaved text, and `text` is this text
    /// with the disk's change in it (a drawing tab's edit of its block): one undo step, still
    /// unsaved; Save writes both.
    pub fn merged(&mut self, disk: String, text: String) {
        self.saved = disk;
        if text != self.src {
            self.set_text(text);
        }
    }

    pub fn save(&mut self) -> Result<(), String> {
        // The browser storage backend can PUT directly into the hosted project directory.
        // Only the sync server may persist the acknowledged document there.
        #[cfg(target_arch = "wasm32")]
        if self.served() {
            if !self
                .sync
                .as_ref()
                .is_some_and(|link| link.ready() && link.pending() == 0 && link.snapshot().1 == self.src)
            {
                return Err("Waiting for the server to confirm these edits.".into());
            }
            self.saved = self.src.clone();
            return Ok(());
        }
        let path = self.path.as_ref().ok_or("no file to save to")?;
        forge_dirs::fs::write(path, &self.src).map_err(|e| format!("{path}: {e}"))?;
        self.saved = self.src.clone();
        // a served part: the app's own write, not a hand edit (the server's text replaces it once
        // nothing is pending)
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(f) = &mut self.sync_file {
            f.wrote(&self.src);
        }
        // the undo depth kept with it (`F.fg.log`): for the next
        // time it opens, and `fg edit F Undo`
        forge_lang::undo::keep(std::path::Path::new(path), &self.undo, &self.src, &self.redo)
            .map_err(|e| format!("{path}.log: {e}"))?;
        Ok(())
    }

    /// The part shown in `unit`, kept in its text (`# units in`): one undo step, false if it
    /// already said so.
    pub fn set_units(&mut self, unit: &str) -> bool {
        let text = crate::shell::fg::with_units(&self.src, unit);
        if text == self.src {
            return false;
        }
        self.set_text(text);
        true
    }

    /// How many steps Undo and Redo can take.
    pub fn depth(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }

    /// The end of part: builds stop after the statement binding `id` (None: the whole part).
    pub fn set_until(&mut self, id: Option<String>) -> u64 {
        *crate::plat::lock(&self.until) = id;
        self.rebuild()
    }

    pub fn until(&self) -> Option<String> {
        crate::plat::lock(&self.until).clone()
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn closing_before_the_next_poll_keeps_the_offline_edit() {
    use crate::sync_link::SyncFile;
    let dir = std::env::temp_dir().join(format!("forge-close-pending-{}", std::process::id()));
    std::fs::create_dir_all(dir.join(".forgecad")).unwrap();
    std::fs::write(dir.join(".forgecad/remote.toml"), "remote = \"lab\"\n").unwrap();
    let path = dir.join("part.fg");
    let src = "shared w = 40\n";
    std::fs::write(&path, src).unwrap();
    let mut file = SyncFile::open(&path, src).unwrap();
    file.verify(src, src).unwrap();
    let remote = forge_remote::Remote {
        name: "offline".into(),
        url: "ws://127.0.0.1:1/sync".into(),
        token: "test-token".into(),
        ca: None,
    };
    let link = forge_remote::Session::start(&remote, "part.fg", None).unwrap();
    link.local(
        Op::Rename {
            from: "w".into(),
            to: "width".into(),
        },
        "shared width = 40\n".into(),
    )
    .unwrap();
    let pending = link.saved();
    let mut editor = Session::new(
        Some(path.to_string_lossy().into_owned()),
        src.into(),
        None,
        Arc::new(|| {}),
    );
    editor.sync_file = Some(file);
    editor.sync = Some(Box::new(link));
    drop(editor);
    let reopened = SyncFile::open(&path, src).unwrap();
    assert_eq!(reopened.kept_client().as_deref(), Some(pending.as_str()));
    drop(reopened);
    std::fs::remove_dir_all(dir).unwrap();
}

/// An invalid solid's first check problem in plain words, the check's kind left to the issue's
/// chip: "A face of plate lies on the wrong side of its boundary (where plate meets round); it
/// won't export. No automatic fix: edit round or plate."
fn invalid_words(p: &forge_lang::validity::Invalid, problems: usize) -> String {
    let body = p.body.as_str();
    // "a face lies ..", "an edge has .." said of the body: "A face of plate lies .."
    let reason = p.reason.as_str();
    let said = ["a face's ", "a face ", "an edge ", "a corner "]
        .iter()
        .find_map(|lead| {
            reason.strip_prefix(lead).map(|rest| {
                let noun = lead.trim_end().trim_end_matches("'s");
                format!("{noun} of {body} {rest}")
            })
        })
        .unwrap_or_else(|| format!("{reason} (in {body})"));
    // where: the features whose faces meet there ("the edge between a face made by plate and a
    // face made by round": where plate meets round)
    let mut made: Vec<String> = vec![];
    for a in &p.at {
        for part in a.split("made by ").skip(1) {
            let f: String = part
                .chars()
                .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '[' | ']'))
                .collect();
            if !f.is_empty() && !made.contains(&f) {
                made.push(f);
            }
        }
    }
    let at = match made.as_slice() {
        [a, b, ..] => format!(" (where {a} meets {b})"),
        [a] if a != body => format!(" (at {a})"),
        _ => String::new(),
    };
    let more = if problems > 1 {
        format!(
            ", and {} more problem{}",
            problems - 1,
            if problems == 2 { "" } else { "s" }
        )
    } else {
        String::new()
    };
    let mut fix: Vec<String> = made.iter().rev().cloned().collect();
    if !fix.contains(&body.to_string()) {
        fix.push(body.to_string());
    }
    let mut c = said.chars();
    let said: String = c
        .next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default();
    format!(
        "{said}{at}{more}; it won't export. No automatic fix: edit {}",
        fix.join(" or ")
    )
}

#[cfg(test)]
mod undrawn_tests {
    use super::*;

    /// A face the mesher fails on (its outline turned the wrong way) is left out, and `whole`
    /// says which, with the border edges the view outlines: B-rep ids the mesh draws, so the
    /// outline finds their segments.
    #[test]
    fn a_face_left_out_comes_with_its_border_and_place() {
        let body = crate::load::body("crank").expect("the crank bench part");
        let (_, _, none) = whole(&body, None);
        assert_eq!(
            none,
            crate::shell::fg::Undrawn::default(),
            "a part that meshes leaves nothing out"
        );
        let bad = body
            .face_ids()
            .find(|&f| matches!(body.face(f).surface, forge_geom::Surface::Plane(_)))
            .expect("a cap");
        let mut broken = body.clone();
        let c = broken.lp(body.face(bad).loops[0]).coedges().next().unwrap();
        broken.coedges[c.index()].forward ^= true;
        let (mesh, _, u) = whole(&broken, None);
        assert!(!u.none_drawn);
        assert_eq!(u.faces.len(), 1, "{u:?}");
        let f = &u.faces[0];
        assert_eq!(f.face, bad.0);
        assert!(!f.why.is_empty());
        assert!(!f.edges.is_empty());
        let drawn: Vec<u32> = mesh.lods[0].edges.iter().map(|e| e.edge).collect();
        assert!(
            f.edges.iter().all(|e| drawn.contains(e)),
            "{:?} in {drawn:?}",
            f.edges
        );
        // its place is its own face's box: the middle inside it, and no bigger than the part
        let b = body.face_box(bad);
        assert!(b.x.lo <= f.center[0] && f.center[0] <= b.x.hi, "{:?}", f.center);
        assert!(
            f.radius > 0.0 && (f.radius as f32) < mesh.radius * 2.0,
            "{}",
            f.radius
        );
    }
}
