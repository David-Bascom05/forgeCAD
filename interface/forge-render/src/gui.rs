//! Chrome and viewport in one frame: the shell over the part's picture, the live worker behind
//! them. The host (a window, or `Headless` here) gives input and a target. Nothing here runs
//! unless the host asks for a frame, and the host asks only when something changed.

use crate::camera::Camera;
use crate::nav::Nav;
use crate::render::{self, Entity, Mark, Offscreen, Overlay, Renderer, part_info};
use crate::scene::{Motion, Placement, Scene};
use crate::shell::settings::KeyCmd;
use crate::shell::sketching::{SkTool, SketchFor, SketchMode};
use crate::shell::{Action, Shell};
use crate::viewcube;
use crate::viewer::now_ms;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, MouseButton, WindowEvent};

#[path = "gui_agent.rs"]
pub mod gui_agent;
#[path = "gui_apptools.rs"]
pub mod gui_apptools;
#[path = "gui_asm.rs"]
mod gui_asm;
#[path = "gui_asmdrag.rs"]
mod gui_asmdrag;
#[path = "gui_bendsim.rs"]
pub mod gui_bendsim;
#[path = "gui_cam.rs"]
mod gui_cam;
#[path = "gui_camsim.rs"]
pub mod gui_camsim;
#[path = "gui_docs.rs"]
pub mod gui_docs;
#[path = "gui_eda.rs"]
mod gui_eda;
#[path = "gui_env.rs"]
mod gui_env;
#[path = "gui_explode.rs"]
mod gui_explode;
#[path = "gui_fea.rs"]
mod gui_fea;
#[path = "gui_fea_assembly_view.rs"]
mod gui_fea_assembly_view;
#[path = "gui_fea_solid_view.rs"]
mod gui_fea_solid_view;
#[path = "gui_fea_view.rs"]
mod gui_fea_view;
#[path = "gui_fgmarks.rs"]
mod gui_fgmarks;
#[path = "gui_import.rs"]
mod gui_import;
#[path = "gui_inspect.rs"]
pub mod gui_inspect;
#[path = "gui_machine.rs"]
pub mod gui_machine;
#[path = "gui_markup.rs"]
pub mod gui_markup;
#[path = "gui_overlay.rs"]
mod gui_overlay;
#[path = "gui_record.rs"]
pub mod gui_record;
#[path = "gui_sheet.rs"]
mod gui_sheet;
#[path = "gui_simplify.rs"]
pub mod gui_simplify;
#[path = "gui_speech.rs"]
pub mod gui_speech;
#[path = "gui_studio.rs"]
mod gui_studio;
#[path = "gui_thermo.rs"]
mod gui_thermo;
#[path = "gui_urdf.rs"]
pub mod gui_urdf;
#[path = "gui_versions.rs"]
pub mod gui_versions;

pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// The formats a target can be: blending in sRGB, as a browser's. The viewport's picture is sampled
/// as stored.
pub const HEADLESS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// An assembly's view to make again from its renderer: its parts and scene.
pub(crate) struct Restage {
    file: Option<String>,
    name: String,
    scene: Scene,
    parts: Vec<crate::mesh::PartMesh>,
    /// Whose meshes these are, and how many (`fg::AsmMeshes::lineage`); none for others.
    lineage: Option<(u64, usize)>,
}

pub(crate) struct Loaded {
    /// Its file, if it has one.
    file: Option<String>,
    name: String,
    /// Nothing in it yet: the view holds the origin's planes whole.
    empty: bool,
    scene: Scene,
    /// Its pipelines take tens of milliseconds to make: on the build's thread, never in a frame.
    renderer: Renderer,
}

/// The part in view.
pub struct View {
    pub renderer: Renderer,
    pub scene: Scene,
    pub nav: Nav,
    target: Offscreen,
    tex: egui::TextureId,
    size: (u32, u32),
    /// Its picture is out of date.
    dirty: bool,
    pub motion: Option<Motion>,
    /// What the view's click had selected, to see a new click by.
    clicked: Vec<(u32, Entity)>,
    clicks: u32,
    /// What of the origin was drawn last: its picture changes with this.
    origin_was: Vec<(crate::origin::Item, bool)>,
    /// The view before a sketch squared it on, to go back to when the sketch closes.
    sketch_return: Option<Camera>,
}

/// A frame's times, in milliseconds.
#[derive(Clone, Copy, Debug, Default)]
pub struct Times {
    /// Of `ui`, taking in what the worker's said: a new part's mesh goes to the GPU here.
    pub events: f64,
    pub ui: f64,
    pub tess: f64,
    pub view: f64,
    pub draw: f64,
    pub view_drawn: bool,
}

pub struct FrameOut {
    pub platform: egui::PlatformOutput,
    /// What the host must do, the window's things.
    pub host: Vec<Action>,
    /// Draw again after this long; `None`: only when something happens.
    pub again_in: Option<std::time::Duration>,
    pub times: Times,
}

/// A build's word, kept for the host: its sequence number, whether its checks ran (it is the
/// last word on that text), whether it built, its measures and its issues as lines.
#[derive(Clone, Debug)]
pub struct LastBuilt {
    pub seq: u64,
    pub checked: bool,
    pub ok: bool,
    pub measure: Option<forge_lang::Measure>,
    pub issues: Vec<String>,
    /// The first error, as the Issues window lists it: the feature it is on, and its words (an
    /// invalid solid's too: an error of its own).
    pub first_error: Option<(Option<String>, String)>,
}

/// An assembly's occurrences, and each placement's mesh and solved pose.
pub type AsmPlaced = (Vec<crate::fg::Occ>, Vec<(usize, crate::scene::Rows)>);
/// A part file, and its anchors or why not.
pub(crate) type PartAnchors = (String, Result<Vec<String>, String>);

/// A selection window let go, as it's chosen from the view's ids: its box (device pixels), its
/// direction, and what the moment of release said (a tool taking edges, Ctrl, Shift).
struct WindowAsk {
    lo: (f32, f32),
    hi: (f32, f32),
    crossing: bool,
    takes_edges: bool,
    ctrl: bool,
    shift: bool,
}

/// What a selection window chose, from the view's ids: faces into (or, with Ctrl, out of) the
/// selection, or the edges for a tool that takes them (returned).
fn window_chosen(v: &mut View, ids: &crate::render::ViewIds, ask: &WindowAsk) -> Option<Vec<Entity>> {
    let seen: Vec<Entity> = ids
        .seen_in_box(ask.lo, ask.hi)
        .into_iter()
        .filter(|(_, inside, outside)| *inside > 0 && (ask.crossing || *outside == 0))
        .map(|f| f.0)
        .collect();
    let (edges, found): (Vec<Entity>, Vec<Entity>) =
        seen.into_iter().partition(|e| matches!(e, Entity::Edge(_)));
    let found: Vec<Entity> = found
        .into_iter()
        .filter(|e| matches!(e, Entity::Face(_)))
        .collect();
    if ask.takes_edges {
        return Some(edges);
    }
    if ask.ctrl {
        v.nav.selected.retain(|s| !found.contains(&s.1));
    } else {
        if !ask.shift {
            v.nav.selected.clear();
        }
        for e in found {
            if !v.nav.selected.contains(&(0, e)) {
                v.nav.selected.push((0, e));
            }
        }
    }
    None
}

pub struct Gui {
    /// When the status line last took a sync note (a collaborator's version, a refusal): a build
    /// summary does not write over it for a few seconds (it came right after and hid it).
    sync_note_at: Option<crate::plat::Instant>,
    /// A sign-in being made (shell/signin.rs): its answer, off the UI thread.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    signin_job: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    /// A photo of the view on its way back from the GPU (`gui_record.rs`).
    photo: Option<gui_record::PhotoJob>,
    /// A recording under way (`gui_record.rs`).
    recording: Option<gui_record::RecordJob>,
    /// The Render Studio's tracer and queue while its environment is open (`gui_studio.rs`).
    studio: Option<gui_studio::StudioHost>,
    pub vers: gui_versions::VersState,
    pub bend: gui_bendsim::BendView,
    /// An environment asked by name (a deep link, `--env`): entered once the document built.
    pub env_asked: Option<String>,
    /// The Machine Builder's scene (`gui_machine.rs`).
    pub mach: gui_machine::MachHost,
    pub ctx: egui::Context,
    /// The UI audit's (tests/ui_audit): when `Some`, each frame's shapes are kept here, the text
    /// and where it was clipped, for its judge to read. `None` (always, in the app) costs nothing.
    pub audit_shapes: Option<Vec<egui::epaint::ClippedShape>>,
    /// The Agent tab's backend and its turns (`gui_agent.rs`).
    pub agent: gui_agent::AgentHost,
    /// The agent's app tools' view steps and driven joints (`gui_apptools.rs`).
    pub apps: gui_apptools::AppHost,
    /// The Agent tab's speech (`gui_speech.rs`).
    pub speech: gui_speech::SpeechHost,
    egui: egui_wgpu::Renderer,
    pub shell: Shell,
    device: wgpu::Device,
    queue: wgpu::Queue,
    adapter: wgpu::AdapterInfo,
    pub view: Option<View>,
    waker: Waker,
    /// The view holds the pointer: a press began in it.
    captured: bool,
    over_view: bool,
    /// Where the pointer last was, in window pixels.
    pointer_px: Option<PhysicalPosition<f64>>,
    pixels_per_point: f32,
    /// The font atlas from before the first frame, still to go to the GPU.
    warm_textures: Option<egui::TexturesDelta>,
    /// Where the part's view is kept: none for a part with no file.
    view_file: Option<String>,
    /// The window, in device pixels.
    target_px: (u32, u32),
    /// When the right button went down in the view, for its menu to show if it stays down.
    mark_held: Option<f64>,
    /// A selection window let go whose view ids are on their way back (in a page they come in a
    /// later task: `picks` finishes it).
    window_out: Option<WindowAsk>,
    /// A message with marks, sent once the frame showing them is drawn.
    markup_job: Option<(String, Vec<String>, Vec<crate::agent::Picture>)>,
    /// File > Import's job, out (`gui_import.rs`).
    import_job: Option<Receiver<Result<crate::import::Report, String>>>,
    /// A message with marks taken, waiting on its names; an assembly's occurrences' own names,
    /// by the text they were found for, and the thread finding them.
    markup_wait: Option<Box<gui_markup::Waiting>>,
    markup_occ: Option<(u64, Arc<gui_markup::OccNames>)>,
    markup_occ_rx: Option<(u64, Receiver<gui_markup::OccNames>)>,
    /// The window's format, for a picture of it drawn again.
    format: wgpu::TextureFormat,
    /// A Forge (.fg) part, and its first view waiting for the layout.
    pub fg: Option<crate::fg::Session>,
    fea: Option<gui_fea::Session>,
    /// The last build the part's session gave: what a host (the browser page, a test) reports.
    pub last_built: Option<LastBuilt>,
    fg_view: Option<Loaded>,
    /// An assembly's parts placed anew, for the view's renderer to take (`Renderer::restage`).
    fg_restage: Option<Restage>,
    /// The Forge part's last meshes, folded and (a sheet's) flat, and its sheets' DXF.
    fg_folded: Option<crate::mesh::PartMesh>,
    fg_flat: Option<crate::mesh::PartMesh>,
    /// The Forge part's decals, set on whichever view draws it (`decal.rs`).
    pub fg_decals: crate::decal::Decals,
    /// The Forge sketch block being edited in the Sketch tab, and the way back into the file.
    fg_sketch: Option<crate::shell::fgsketch::Opened>,
    pub fg_sheets: Vec<crate::fg::SheetInfo>,
    /// Each thermoform's wall-thickness map, world triangles shown while the panel asks.
    pub fg_walls: Vec<crate::thermo_view::Gfx>,
    /// What Forge names each face and edge of the part: what a pick becomes.
    pub fg_anchors: Option<Arc<crate::fg::AnchorView>>,
    /// The last click on the part in the view with no tool waiting: when, and what Forge names
    /// it. A second on the same within half a second is a double click.
    pub view_click_last: Option<(f64, String)>,
    /// An assembly's occurrences and their placements' poses as solved.
    pub fg_asm: Option<AsmPlaced>,
    /// A part's anchors being found, for the instance chosen.
    fg_asm_anchors: Option<Receiver<PartAnchors>>,
    /// The interferences located (`AsmLocate`), found off the frame's thread, and the clash
    /// zoomed to's faces, marked.
    fg_asm_located: Option<Receiver<Result<Vec<crate::shell::fgasm::Located>, String>>>,
    fg_located_marks: Vec<Mark>,
    fg_located_box: Option<([f32; 3], [f32; 3])>,
    /// The camera to keep when an assembly's view is made again.
    fg_keep_camera: Option<Camera>,
    /// The GPU refused something: said once, and no more views are drawn.
    gpu_failed: Arc<std::sync::Mutex<Option<String>>>,
    /// The view's switches' anchors, and what they were last drawn for.
    extras: gui_overlay::Extras,
    /// An assembly's meshes' boxes, each in its part's space.
    pub fg_asm_boxes: Vec<crate::explode::Aabb>,
    /// The assembly tools' state between frames.
    asm: gui_asm::AsmHost,
    /// The settings as last saved; none: not kept (tests, shots).
    settings_was: Option<crate::shell::settings::Settings>,
    /// The background image file the view has, if one was asked for (loaded or not).
    back_image_was: Option<String>,
    /// The exploded view: its plan, and how far apart it is now.
    pub explode: gui_explode::Explode,
    /// A Forge part's solid as it was before its eye hid it.
    body_rows: Option<crate::scene::Rows>,
    /// Measure, sections and physical properties: the exact bodies, the jobs' thread.
    inspector: gui_inspect::Inspector,
    /// Simplify's jobs: its preview, OK, a derived document's link.
    simp: gui_simplify::SimplifyHost,
    /// The open tool's statement last shown as a preview.
    fg_previewed: Option<String>,
    /// A tool to open on the sketch being drawn once it's finished (New Extrude with no sketch
    /// free to extrude starts one, as Inventor's does).
    fg_then: Option<&'static str>,
    /// The Pastel setting this document's parts were last coloured by: a document switched to
    /// after the setting changed is coloured again.
    tinted_pastel: Option<bool>,
    /// The faces the browser lit and tinted when the view was last drawn.
    fg_marks_was: (Vec<u32>, Vec<crate::render::FaceColour>),
    /// The CAM op dialog's chain of edges as drawn: its text, and the view's edges it names.
    cam_chain_marks: (String, Vec<u32>),
    /// The documents open, in their tabs; which is in the window.
    docs: Vec<gui_docs::OpenDoc>,
    active: usize,
    /// What they read on disk, looked at for changes.
    watch: gui_docs::Watch,
    /// The tabs' asks, done once the frame's acts on the document they came from are.
    doc_later: Vec<crate::shell::docs::DocCmd>,
}

fn view_camera(center: [f32; 3], radius: f32, parallel: bool, size: (u32, u32)) -> Camera {
    let mut c = crate::nav::region_view(Camera::fit(center, radius), crate::nav::HOME_CORNER);
    if parallel {
        c.set_parallel(true, radius);
    }
    c.fit_to(radius * 1.1, size.0, size.1);
    c
}

/// A .dwg file, by its name.
pub fn is_dwg(path: &str) -> bool {
    forge_lang::doc_kind::doc_kind_of(path, b"") == forge_lang::doc_kind::DocKind::Dwg
}

/// A file's name, as its tab and title show it.
fn name_of(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_string()
}

impl View {
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }
}

impl Gui {
    pub fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        adapter: wgpu::AdapterInfo,
        format: wgpu::TextureFormat,
        waker: Waker,
        scale: f32,
    ) -> Gui {
        // never panic from a thread the GPU reports on: say it, and the window stays up
        let gpu_failed: Arc<std::sync::Mutex<Option<String>>> = Arc::default();
        let failed = gpu_failed.clone();
        device.on_uncaptured_error(Arc::new(move |e| {
            eprintln!("forge-app: GPU error: {e}");
            let mut f = failed.lock().expect("no panics while held");
            f.get_or_insert_with(|| e.to_string());
        }));
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::shell::theme::fonts());
        let mut egui = egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions::default());
        // a DWG document's canvas draws in egui's pass: its pipelines take egui's format
        egui.callback_resources
            .insert(crate::dwgview::gpu::Target(format));
        // the type's first layout takes 40 ms or so: before the first frame, not in it
        let mut warm_shell = Shell::default();
        let mut warm_input = egui::RawInput::default();
        warm_input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(scale);
        let warm = ctx.run_ui(warm_input, |ui| warm_shell.ui(ui));
        warm_shell.out.clear();
        Gui {
            sync_note_at: None,
            signin_job: None,
            audit_shapes: None,
            photo: None,
            recording: None,
            studio: None,
            vers: Default::default(),
            bend: Default::default(),
            env_asked: None,
            mach: Default::default(),
            agent: Default::default(),
            apps: Default::default(),
            speech: Default::default(),
            ctx,
            egui,
            shell: Shell::default(),
            device,
            queue,
            adapter,
            view: None,
            waker,
            captured: false,
            over_view: false,
            pointer_px: None,
            pixels_per_point: 1.0,
            warm_textures: Some(warm.textures_delta),
            view_file: None,
            target_px: (1, 1),
            mark_held: None,
            window_out: None,
            markup_job: None,
            import_job: None,
            markup_wait: None,
            markup_occ: None,
            markup_occ_rx: None,
            format,
            fg: None,
            fea: None,
            last_built: None,
            fg_view: None,
            fg_restage: None,
            fg_folded: None,
            fg_flat: None,
            fg_decals: Default::default(),
            fg_sketch: None,
            fg_sheets: Vec::new(),
            fg_walls: Vec::new(),
            fg_anchors: None,
            view_click_last: None,
            fg_asm: None,
            fg_asm_anchors: None,
            fg_asm_located: None,
            fg_located_marks: Vec::new(),
            fg_located_box: None,
            fg_keep_camera: None,
            gpu_failed,
            extras: Default::default(),
            fg_asm_boxes: Vec::new(),
            asm: Default::default(),
            settings_was: None,
            back_image_was: None,
            explode: Default::default(),
            body_rows: None,
            inspector: Default::default(),
            simp: Default::default(),
            fg_previewed: None,
            fg_marks_was: Default::default(),
            cam_chain_marks: Default::default(),
            fg_then: None,
            tinted_pastel: None,
            docs: Vec::new(),
            active: 0,
            watch: Default::default(),
            doc_later: Vec::new(),
        }
    }

    /// A key that means something while it's down, as the window sees it; true if it was one.
    pub fn held_key(&mut self, code: winit::keyboard::KeyCode, down: bool) -> bool {
        use winit::keyboard::KeyCode as K;
        let name = match code {
            K::F1 => "F1",
            K::F2 => "F2",
            K::F3 => "F3",
            K::F4 => "F4",
            K::F5 => "F5",
            K::F7 => "F7",
            K::F8 => "F8",
            K::F9 => "F9",
            _ => return false,
        };
        // a key the mouse table holds (Inventor's F4: the left button orbits while it's down)
        let Some(v) = &mut self.view else { return false };
        if !v.nav.mouse.held_keys().iter().any(|k| k == name) {
            return false;
        }
        v.nav.held_keys.retain(|k| k != name);
        if down {
            v.nav.held_keys.push(name.into());
        }
        true
    }

    /// A step of a held orbit, for measuring.
    pub fn turn_view(&mut self) {
        if let Some(v) = &mut self.view {
            v.nav.camera.yaw += 0.01;
            v.dirty = true;
        }
    }

    /// Opens a part in a tab of its own, or brings up the tab it's in.
    pub fn open(&mut self, path: &str) {
        // a FreeCAD document is imported, not opened: its Import dialog (as File > Import)
        if crate::import::kind_of(path) == Some(crate::import::Kind::FreeCad) {
            self.import_file(path);
            return;
        }
        self.open_document(path, true);
    }

    /// Opens a part into the active document, in the background: the window never waits on the
    /// kernel. A bench part's name opens its Forge port. False if nothing could be opened.
    fn load(&mut self, path: &str) -> bool {
        self.shell.camsim = None;
        // a DWG file: AutoCAD's layout, its own tab
        if is_dwg(path) {
            match crate::shell::dwgdoc::DwgDoc::open(path) {
                Ok(d) => self.shell.open_dwg(d),
                Err(e) => {
                    self.shell.status = e;
                    return false;
                }
            }
            return true;
        }
        // what the file is: forge_lang's one rule (its header; a part, assembly or sheet metal
        // part by what it calls), read once
        if path.ends_with(".fg")
            && let Ok(src) = forge_dirs::fs::read_to_string(path)
        {
            use forge_lang::doc_kind::DocKind as K;
            match forge_lang::doc_kind::doc_kind(&src) {
                // a footprint library has no editor yet: said, not opened as an empty part
                K::FootprintLibrary => {
                    self.shell.status = format!(
                        "{} is a footprint library: the app can't show or edit one yet. Open a board that uses it, or edit its text",
                        name_of(path)
                    );
                    return false;
                }
                K::Pcb => {
                    return match crate::shell::pcb::Editor::open(Some(path), src) {
                        Ok(e) => {
                            self.shell.pcb = Some(e);
                            self.shell.name = name_of(path);
                            self.shell.tab = 0;
                            true
                        }
                        Err(e) => {
                            self.shell.status = e;
                            false
                        }
                    };
                }
                K::Schematic | K::SymbolLibrary => {
                    return match crate::shell::electronics::Editor::open(Some(path), src) {
                        Ok(editor) => {
                            self.shell.name = name_of(path);
                            self.shell.electronics = Some(editor);
                            self.shell.tab = 0;
                            true
                        }
                        Err(msg) => {
                            self.shell.status = msg;
                            false
                        }
                    };
                }
                // a drawing opens in the Drawing environment
                K::Drawing => {
                    match crate::shell::drawing::DrawingEnv::open(path) {
                        Ok(env) => self.shell.open_drawing(env),
                        Err(e) => {
                            self.shell.status = e;
                            return false;
                        }
                    }
                    return true;
                }
                // a URDF setup: its source in the URDF environment
                K::Urdf => return self.open_urdf(path),
                // a structural study opens in its own tab, over the parts it studies (its header as
                // the study's own check reads it, as machining's is)
                K::Structural if gui_fea::is_structural(&src) => return self.open_fea(path, &src),
                // a machining document opens in the Manufacture workspace, over its part (its
                // header as the CAM language reads it: a first statement `machining`)
                K::Machining if forge_cam_lang::is_machining(&src) => return self.open_cam(path, &src),
                _ => {}
            }
        }
        if path.ends_with(".fg") {
            return self.open_fg(path);
        }
        match crate::load::bench_file(path) {
            Some(Ok(file)) => self.open_fg(&file),
            Some(Err(why)) => {
                self.shell.status = why;
                false
            }
            None => {
                self.shell.status = format!("{path}: not a Forge part (.fg), a DWG file or a bench part");
                false
            }
        }
    }

    /// A part's view and its saved orientation.
    fn show_loaded(&mut self, l: Loaded) {
        self.shell.unshown = false;
        let (scene, mut renderer) = (l.scene, l.renderer);
        let (center, radius) = scene.bounds();
        let size = self.view_px();
        eprintln!(
            "forge-app: opening {} with a view of {}x{}",
            l.name, size.0, size.1
        );
        // an empty part's view holds its planes whole
        let fit = if l.empty { radius * 1.6 } else { radius };
        let camera = view_camera(center, fit, self.shell.view.parallel, size);
        renderer.resize(size);
        self.theme_view(&mut renderer);
        let waker = self.waker.clone();
        renderer.set_pick_wake(Arc::new(move || waker()));
        let target = Offscreen::new(&self.device, size);
        let raw = raw_view(&target);
        let tex = self
            .egui
            .register_native_texture(&self.device, &raw, wgpu::FilterMode::Nearest);
        let mut nav = Nav::new(camera, size, self.pixels_per_point);
        nav.tool = self.shell.view.tool;
        if let Some(f) = &l.file {
            let path = format!("{f}.view");
            let (orient, home) = Self::load_view(&path);
            nav.orient = orient;
            nav.home_view = home;
            // it opens where Home is
            nav.camera = home.unwrap_or_else(|| {
                let mut c =
                    crate::nav::region_view_as(camera, orient.world(crate::nav::HOME_CORNER), &orient);
                c.target = camera.target;
                c
            });
            self.view_file = Some(path);
        } else {
            self.view_file = None;
        }
        self.view = Some(View {
            renderer,
            scene,
            nav,
            target,
            tex,
            size,
            dirty: true,
            motion: None,
            clicked: Vec::new(),
            clicks: 0,
            origin_was: Vec::new(),
            sketch_return: None,
        });
        self.shell.view_tex = Some(tex);
        self.shell.name = l.name;
        self.shell.status.clear();
        self.part_colours();
    }

    /// The parts' colours as the setting has them: an assembly's per occurrence's file, a part's
    /// by its own name.
    pub fn part_colours(&mut self) {
        self.tinted_pastel = Some(self.shell.view.pastel);
        if self.fg_asm.is_some() {
            self.asm_show();
            return;
        }
        let tint = crate::palette::part_colour(&self.shell.name, self.shell.view.pastel);
        if let Some(v) = &mut self.view {
            for p in &mut v.scene.placements {
                p.tint = tint;
            }
            v.renderer.set_tints(&v.scene);
            v.dirty = true;
        }
    }

    /// The settings kept between sessions (the app's own, not a test's): `settings.toml`.
    pub fn load_settings(&mut self) {
        let s = crate::shell::settings::load();
        self.shell.use_settings(s.clone());
        self.settings_was = Some(s);
        self.start_agent_bridge();
    }

    fn save_settings(&mut self) {
        if self
            .settings_was
            .as_ref()
            .is_none_or(|w| *w == self.shell.settings)
        {
            return;
        }
        self.settings_was = Some(self.shell.settings.clone());
        crate::shell::settings::save(&self.shell.settings);
    }

    fn theme_view(&self, r: &mut Renderer) {
        let t = self.shell.theme;
        r.back_colour = viewcube::rgb(t.view);
        r.look = self.shell.settings.look();
        // the document's own lights, where it has them (`lights(..)`), over the app's style
        if let Some(d) = self.shell.fg.as_ref().and_then(|f| f.lights.as_ref()) {
            r.look.lighting = crate::look::doc_lighting(d);
        }
        // the cube in the scheme's light or dark, as the view behind it is
        let [x, y, z] = if r.look.backdrop == crate::look::Backdrop::Solid {
            r.back_colour
        } else {
            r.look.top
        };
        let light = 0.2126 * x + 0.7152 * y + 0.0722 * z > 0.25;
        r.cube_palette = if light { viewcube::LIGHT } else { viewcube::DARK };
        r.style = self.shell.view.style;
        r.analysis = self
            .shell
            .inspect
            .analysis
            .map_or(crate::render::Analysis::None, |a| a.render());
    }

    /// The viewport's size in device pixels, at least one.
    fn view_px(&self) -> (u32, u32) {
        let v = self.shell.view_rect;
        let p = self.pixels_per_point;
        (
            ((v.width() * p).round() as u32).max(1),
            ((v.height() * p).round() as u32).max(1),
        )
    }

    /// What of the origin is under the pointer in the view: what's shown, any time it's the axes or
    /// the point; a plane only where the part isn't hit.
    fn origin_under(&self) -> Option<crate::origin::Item> {
        let v = self.view.as_ref()?;
        if !self.over_view {
            return None;
        }
        let shown: Vec<crate::origin::Item> = crate::origin::ITEMS
            .into_iter()
            .enumerate()
            .filter(|(k, i)| {
                // the origin's planes are always there to pick (a sketch's plane), shown or not
                self.shell.origin_shown[*k] || self.shell.origin_selected == Some(*i) || *k < 3
            })
            .map(|(_, i)| i)
            .collect();
        let (c, r) = v.scene.bounds();
        // the part under the pointer, selected or not, is what's there: a plane behind it isn't
        // (with the face under the pointer selected its hover mark wasn't there, and the plane
        // behind the face lit up instead of it)
        let empty = v.nav.hover_hit().is_none();
        crate::origin::hit(
            &shown,
            crate::origin::reach(c, r),
            &v.nav.camera,
            v.size,
            v.nav.cursor(),
            empty,
        )
    }

    /// A click in the view: what Forge names it, for the tool waiting, the sketch being started,
    /// Measure, or just shown.
    fn sync_selection(&mut self) {
        // Project Geometry takes what's clicked on the part
        if self
            .shell
            .sketch
            .as_ref()
            .is_some_and(|m| m.tool == Some(SkTool::Project))
        {
            return self.sketch_project_picks();
        }
        // in a sketch only the sketch answers the pointer; the model's for what's looked at
        if self.shell.sketch.is_some() {
            self.shell.origin_hover = None;
            if let Some(v) = &mut self.view {
                v.clicks = v.nav.clicks;
                v.nav.selected.clear();
                v.clicked.clear();
            }
            return;
        }
        let under = self.origin_under();
        self.shell.origin_hover = under;
        // Measure and a section's plane pick take the view's clicks: nothing else sees them
        if self.shell.inspect.measure.is_some() || self.shell.inspect.pick_plane.is_some() {
            if let Some(v) = &mut self.view {
                v.clicks = v.nav.clicks;
                v.clicked.clear();
                // the part under the pointer is what's there, not an origin plane behind it
                if v.nav.hover_hit().is_some() {
                    self.shell.origin_hover = None;
                }
            }
            return;
        }
        self.fg_picks(under);
    }

    /// Is the view what's under this place, with nothing of the chrome over it?
    fn view_is_at(&self, position: PhysicalPosition<f64>) -> bool {
        let p = self.pixels_per_point;
        let at = egui::pos2(position.x as f32 / p, position.y as f32 / p);
        self.shell.view_rect.contains(at)
            && !self.shell.menu_open()
            && !self.ctx.egui_is_using_pointer()
            && !self.shell.view_blocks.iter().any(|r| r.contains(at))
            && self
                .ctx
                .layer_id_at(at)
                .is_none_or(|l| l.order == egui::Order::Background)
    }

    /// What one window event means for the view, if it's the view's.
    pub fn view_event(&mut self, event: &WindowEvent) {
        // a press decides from where the pointer is now: a menu may have closed, a dialog gone, since
        // it last moved
        let marking = self.shell.agent.markup.on;
        if let WindowEvent::MouseInput {
            state: ElementState::Pressed,
            device_id,
            button,
        } = event
            && !self.captured
            && !(marking && *button == MouseButton::Left)
            && let Some(position) = self.pointer_px
        {
            let device_id = *device_id;
            let over = self.view_is_at(position);
            let was = std::mem::replace(&mut self.over_view, over);
            if over && !was {
                // marking, the view has the pointer only while this button's held
                self.captured |= marking;
                let moved = WindowEvent::CursorMoved { device_id, position };
                self.over_view = true;
                self.view_event(&moved);
            }
        }
        let over_now = match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer_px = Some(*position);
                self.view_is_at(*position)
            }
            _ => false,
        };
        // marking: the left button is the pen's and nothing is lit under it; the wheel and the
        // other buttons still move the view
        let over_now = over_now && !(marking && !self.captured);
        let Some(v) = &mut self.view else { return };
        let p = self.pixels_per_point;
        let origin = self.shell.view_rect.min;
        let to_view =
            |x: f64, y: f64| PhysicalPosition::new(x - (origin.x * p) as f64, y - (origin.y * p) as f64);
        let forward = match event {
            WindowEvent::ModifiersChanged(_) => {
                v.nav.event(event);
                return;
            }
            WindowEvent::CursorMoved { device_id, position } => {
                if self.captured || over_now {
                    self.over_view = over_now;
                    Some(WindowEvent::CursorMoved {
                        device_id: *device_id,
                        position: to_view(position.x, position.y),
                    })
                } else if std::mem::take(&mut self.over_view) {
                    Some(WindowEvent::CursorLeft {
                        device_id: *device_id,
                    })
                } else {
                    None
                }
            }
            WindowEvent::CursorLeft { .. } => {
                self.over_view = false;
                self.captured = false;
                Some(event.clone())
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state: ElementState::Pressed,
                ..
            } if marking => None,
            WindowEvent::MouseInput {
                state: ElementState::Released,
                device_id,
                ..
            } if marking && self.captured => {
                self.captured = false;
                self.over_view = false;
                if v.nav.event(event) {
                    v.dirty = true;
                }
                Some(WindowEvent::CursorLeft {
                    device_id: *device_id,
                })
            }
            WindowEvent::MouseWheel { .. }
                if marking
                    && self.pointer_px.is_some_and(|q| {
                        self.shell
                            .view_rect
                            .contains(egui::pos2(q.x as f32 / p, q.y as f32 / p))
                    }) =>
            {
                Some(event.clone())
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                ..
            } if self
                .shell
                .sketch
                .as_ref()
                .is_some_and(|m| m.tool.is_some_and(|t| t != SkTool::Project)) =>
            {
                None
            }
            WindowEvent::MouseInput { state, .. } => match state {
                ElementState::Pressed if self.over_view => {
                    self.captured = true;
                    Some(event.clone())
                }
                ElementState::Released if self.captured => {
                    self.captured = false;
                    Some(event.clone())
                }
                _ => None,
            },
            WindowEvent::MouseWheel { .. } if self.over_view => Some(event.clone()),
            _ => None,
        };
        let mut window_edges = None;
        if let Some(e) = forward {
            if v.nav.event(&e) {
                v.dirty = true;
            }
            if v.nav.home_if_asked(&v.scene) {
                v.dirty = true;
            }
            if let Some((from, to)) = v.nav.marked.take() {
                // a flick chooses from the marking menu without showing it; a click shows it
                let (items, _) = self.shell.marking_items();
                self.mark_held = None;
                match Shell::marking_flick(from, to, p) {
                    Some(k) => {
                        self.shell.marking = None;
                        self.shell.out.extend(items[k].2);
                    }
                    None => {
                        self.shell.marking = Some(egui::pos2(origin.x + from.0 / p, origin.y + from.1 / p))
                    }
                }
            }
            if let Some((a, b)) = v.nav.window.take() {
                v.dirty = true;
                // a tool's edges selection takes the window's edges, as Inventor's does
                let takes_edges = self
                    .shell
                    .fg
                    .as_ref()
                    .and_then(|p| p.tool.as_ref())
                    .and_then(|t| t.slots.get(t.active))
                    .is_some_and(|s| s.kind == crate::shell::fgtool::SlotKind::Edges);
                let ask = WindowAsk {
                    lo: (a.0.min(b.0), a.1.min(b.1)),
                    hi: (a.0.max(b.0), a.1.max(b.1)),
                    // only what can be seen: right to left what shows in it, left to right what
                    // shows in it and nowhere else
                    crossing: b.0 < a.0,
                    takes_edges,
                    ctrl: v.nav.ctrl_held(),
                    shift: v.nav.shift_held(),
                };
                let camera = v.nav.camera;
                // natively the ids are waited for; a page can't wait for the GPU, so they're asked
                // for and the window is chosen when they're back (`picks`)
                if cfg!(target_arch = "wasm32") {
                    v.renderer.view_ids_start(&mut v.scene, &camera);
                    self.window_out = Some(ask);
                } else {
                    let ids = v.renderer.view_ids(&mut v.scene, &camera);
                    window_edges = window_chosen(v, &ids, &ask);
                }
            }
            if let Some(at) = v.nav.cube_menu.take() {
                self.shell.cube_region = v.nav.cube_menu_region.take();
                self.shell.cube_menu = Some(egui::pos2(origin.x + at.0 / p, origin.y + at.1 / p));
                self.shell.cube_menu_fresh = true;
            }
        }
        if let Some(e) = window_edges {
            self.fg_window_edges(e);
        }
    }

    /// A shortcut's command: one the chrome has an action for, or done here on the view.
    pub fn key_command(&mut self, k: KeyCmd) -> Option<Action> {
        use winit::keyboard::KeyCode as K;
        let code = match k {
            KeyCmd::Undo => return Some(Action::Undo),
            KeyCmd::Redo => return Some(Action::Redo),
            KeyCmd::Open => return Some(Action::Open),
            KeyCmd::Home => return Some(Action::Home),
            KeyCmd::HomePage => {
                self.shell.home.show();
                return None;
            }
            KeyCmd::FitAll => return Some(Action::FitAll),
            KeyCmd::Measure => {
                if self.shell.fg.is_some() {
                    return Some(Action::Inspect(crate::shell::inspect::InspectCmd::Measure));
                }
                self.shell.status = "Measure: open a Forge part (.fg)".into();
                return None;
            }
            KeyCmd::Save => {
                self.fg_save();
                return None;
            }
            KeyCmd::Rename | KeyCmd::Delete | KeyCmd::Markup | KeyCmd::Photo | KeyCmd::Record => return None,
            KeyCmd::FitSelected => K::KeyF,
            KeyCmd::Section => K::KeyS,
            // an assembly's E is its Explode button: one command, one state, the button saying it
            KeyCmd::Explode if self.shell.fg.as_ref().is_some_and(|p| p.asm.is_some()) => {
                return Some(Action::Fg(crate::shell::FgCmd::Explode));
            }
            KeyCmd::Explode => K::KeyE,
            KeyCmd::Lines | KeyCmd::Ao => K::KeyL,
        };
        let v = self.view.as_mut()?;
        let changed = match k {
            KeyCmd::Lines => {
                self.shell.view.style = self.shell.view.style.next();
                self.shell.settings.style = self.shell.view.style;
                v.renderer.style = self.shell.view.style;
                true
            }
            KeyCmd::Ao => {
                // the setting Settings' "Ambient shadows" shows, for every view (it was this
                // view's own flag, the checkbox left saying on)
                let s = &mut self.shell.settings;
                s.ambient_shadows = !s.ambient_shadows;
                true
            }
            _ => v.nav.key(code, &v.scene),
        };
        v.dirty |= changed;
        None
    }

    /// Asks for what's under the cursor, and takes in the answer. True if that changed anything.
    pub fn picks(&mut self) -> bool {
        let Some(v) = &mut self.view else { return false };
        // a build landed since: what's under the cursor is asked again of what's drawn now
        let g = v.renderer.geometry();
        if g != v.nav.geometry {
            v.nav.geometry = g;
            v.nav.geometry_changed();
        }
        if !v.renderer.pick_busy()
            && let Some(px) = v.nav.take_pick()
        {
            v.renderer.pick_start(&mut v.scene, &v.nav.camera, px);
        }
        // a selection window's ids back (a page's: see `view_event`)
        if self.window_out.is_some()
            && let Some(ids) = v.renderer.view_ids_take(&v.scene)
            && let Some(ask) = self.window_out.take()
        {
            v.dirty = true;
            if let Some(e) = window_chosen(v, &ids, &ask) {
                self.fg_window_edges(e);
            }
            return true;
        }
        if let Some((px, hit, _)) = v.renderer.pick_poll(&v.scene)
            && v.nav
                .on_pick(px, hit.filter(|h| !crate::thermo_view::unpicked(h)))
        {
            v.dirty = true;
            return true;
        }
        false
    }

    pub fn pick_busy(&self) -> bool {
        self.view.as_ref().is_some_and(|v| v.renderer.pick_busy())
    }

    /// The tool calls and view changes the chrome asked for; the window's things go to the host.
    pub fn attach_pdf(&mut self, path: &str, id: &str, bytes: &[u8]) -> Result<(), String> {
        self.shell
            .electronics
            .as_mut()
            .ok_or("Select the original document and attach again.")?
            .attach(path, id, bytes)
    }

    fn apply(&mut self) -> Vec<Action> {
        if let Some(path) = self.shell.electronics.as_mut().and_then(|e| e.open_file.take()) {
            self.open_document(&path, true);
        }

        self.versions_frame();
        let mut host = Vec::new();
        for a in std::mem::take(&mut self.shell.out) {
            // Save (Ctrl+S) in the URDF environment writes a setup not yet written too, then the
            // document as ever
            if a == Action::Fg(crate::shell::FgCmd::Save)
                && self.shell.urdf_on()
                && let Some(p) = &mut self.shell.urdf
                && p.pending.is_some()
            {
                p.out.push(crate::shell::urdf::UrdfAct::Save);
            }
            let a = match a {
                Action::Key(k) => match self.key_command(k) {
                    Some(a) => a,
                    None => continue,
                },
                Action::Settings => {
                    self.shell.prefs.open = !self.shell.prefs.open;
                    continue;
                }
                Action::ShowHome => {
                    self.shell.home.show();
                    continue;
                }
                Action::Look(g) => {
                    let s = &mut self.shell.settings;
                    s.set_toggle(g, !s.toggle(g));
                    continue;
                }
                Action::EnterEnv(id) => {
                    self.env_enter(id);
                    continue;
                }
                Action::NewUrdfSetup => {
                    self.urdf_new_setup();
                    continue;
                }
                Action::ExitEnv => {
                    self.env_exit();
                    continue;
                }
                Action::Env(id, c) => {
                    self.shell.env_command(id, c);
                    continue;
                }
                Action::Capture(c) => {
                    crate::shell::capture::command_of(&mut self.shell, c);
                    continue;
                }
                a => a,
            };
            // File › Export STEP: made here, offered as a file to keep (a save dialog, a download)
            if let Action::ExportStep(ap242) = a {
                if let Some(s) = &self.fg {
                    let name = self.shell.name.clone();
                    match crate::fg::step_offer(&s.src, s.path.as_deref(), &name, ap242) {
                        Ok(o) => self.shell.offer = Some(o),
                        Err(e) => self.shell.status = format!("Not exported: {e}"),
                    }
                }
                continue;
            }
            if let Action::PartColours(on) = a {
                self.shell.view.pastel = on;
                self.part_colours();
                continue;
            }
            match a {
                Action::MachineBuilder => self.machine_toggle(),
                Action::Machine(c) => self.machine_cmd(c),
                Action::Versions(c) => {
                    use crate::shell::versions::{VersionsAct, VersionsCmd};
                    // a folder with no history can't keep a version: the panel says so and offers
                    // Turn on history (a Create there failed with its words never shown)
                    let kept = self.vers_kept();
                    if !kept && matches!(c, VersionsCmd::Create | VersionsCmd::Release) {
                        let what = if matches!(c, VersionsCmd::Create) {
                            "Create Version"
                        } else {
                            "Release"
                        };
                        self.shell.status =
                            format!("{what}: this folder keeps no history. Turn it on in Versions first");
                    }
                    let v = &mut self.shell.versions;
                    if self.shell.agent.tab != crate::shell::agent::SideTab::Versions {
                        self.shell.agent.tab = crate::shell::agent::SideTab::Versions;
                        v.out.push(VersionsAct::Load);
                    }
                    match c {
                        VersionsCmd::Show => {}
                        VersionsCmd::Create if kept => v.dialog = Some((String::new(), String::new())),
                        VersionsCmd::Release if kept => {
                            v.release = Some((String::new(), String::new(), false))
                        }
                        VersionsCmd::Create | VersionsCmd::Release => {}
                        VersionsCmd::UpdateAll => v.out.push(VersionsAct::Update(None)),
                        // the newest version against the working copy
                        VersionsCmd::CompareCurrent => {
                            if let Some(n) = v.nodes.iter().find(|n| n.n.is_some()) {
                                v.out.push(VersionsAct::Compare(n.save.clone(), "current".into()));
                            }
                        }
                    }
                    continue;
                }
                Action::NewDrawing => {
                    match self.fg.as_ref().and_then(|s| s.path.clone()) {
                        Some(model) => {
                            self.shell.new_drawing = Some(crate::shell::drawing::NewDrawing {
                                model,
                                size: 1,
                                iso: false,
                                in_file: true,
                            })
                        }
                        None => {
                            self.shell.status =
                                "New Drawing: open a saved Forge part or assembly first".into()
                        }
                    }
                    continue;
                }
                // after the rest, which are this document's
                Action::Doc(c) => {
                    self.doc_later.push(c);
                    continue;
                }
                Action::NewPcb => {
                    self.new_typed_document(crate::shell::docs::DocKind::Pcb);
                    continue;
                }
                // Manage's links; the exports go on to the host's file dialog or download
                Action::Eda(c) if self.eda(c) => continue,
                Action::Undo | Action::Redo if self.shell.pcb.is_some() => {
                    self.shell.pcb.as_mut().unwrap().step(a == Action::Redo);
                    self.sync_tab();
                    continue;
                }
                Action::FitAll | Action::Home if self.shell.pcb.is_some() => {
                    self.shell.pcb.as_mut().unwrap().fit = true;
                    continue;
                }
                Action::NewElectronics(library) => {
                    self.new_typed_document(if library {
                        crate::shell::docs::DocKind::SymbolLibrary
                    } else {
                        crate::shell::docs::DocKind::Schematic
                    });
                    continue;
                }
                Action::Undo | Action::Redo if self.shell.electronics.is_some() => {
                    let e = self.shell.electronics.as_mut().unwrap();
                    e.step(a == Action::Redo);
                    self.sync_tab();
                    continue;
                }
                Action::Fg(crate::shell::FgCmd::Save)
                    if self.shell.electronics.is_some() || self.shell.pcb.is_some() =>
                {
                    self.fg_save();
                    continue;
                }
                Action::FitAll | Action::Home if self.shell.electronics.is_some() => {
                    self.shell.electronics.as_mut().unwrap().fit = true;
                    continue;
                }
                Action::New => {
                    self.new_document();
                    continue;
                }
                // a drawing in its own tab: the tab closes
                Action::CloseDrawing if self.fg.is_none() && !self.docs.is_empty() => {
                    self.request_close(self.active);
                    continue;
                }
                Action::CloseDrawing => {
                    self.shell.drawing = None;
                    self.shell.tab = 0;
                    continue;
                }
                Action::Undo | Action::Redo if self.fea.is_some() => {
                    let command = if a == Action::Undo {
                        gui_fea_view::Action::Undo
                    } else {
                        gui_fea_view::Action::Redo
                    };
                    self.fea_action(command);
                    continue;
                }
                Action::Fg(crate::shell::FgCmd::Save) if self.fea.is_some() => {
                    self.fg_save();
                    continue;
                }
                Action::Undo | Action::Redo if self.shell.drawing.is_some() => {
                    if let Some(env) = &mut self.shell.drawing {
                        env.undo(a == Action::Redo);
                    }
                    continue;
                }
                _ => {}
            }
            if let Some(s) = &mut self.fg {
                // a Forge part's document changes only by typed ops, from its browser and dialogs
                match a {
                    Action::Undo => {
                        if let Some((label, _)) = s.undo_tag() {
                            self.shell.status = format!("Undid {label}");
                        }
                        s.undo();
                        self.fg_text();
                        continue;
                    }
                    Action::Redo => {
                        s.redo();
                        self.fg_text();
                        continue;
                    }
                    // an extrude or revolve with no sketch free to take: a sketch first, then it
                    Action::NewFeature(kind @ ("extrude" | "revolve"))
                        if self.shell.fg.as_ref().is_some_and(|p| {
                            !p.assembly && crate::shell::fg::free_sketches(&s.src, &p.sketches).is_empty()
                        }) =>
                    {
                        self.fg_then = Some(kind);
                        self.shell.sketch_pick = true;
                        self.shell.status = format!(
                            "{}: no sketch is free to take: pick a planar face or an origin plane to sketch its profile on",
                            crate::shell::panel::kind_word(kind)
                        );
                        continue;
                    }
                    Action::NewFeature(kind) => {
                        self.fg_then = None;
                        self.fg_open_tool(kind);
                        continue;
                    }
                    Action::DialogOk | Action::DialogCancel
                        if self.shell.fg.as_ref().is_some_and(|p| p.tool.is_some()) =>
                    {
                        let p = self.shell.fg.as_mut().expect("a Forge part");
                        if a == Action::DialogCancel {
                            p.tool = None;
                        } else if let Some(t) = &mut p.tool {
                            match t.text() {
                                Ok(text) => p.out.push(crate::shell::fg::FgAct::Tool(t.op(text))),
                                Err(e) => t.error = Some(e),
                            }
                        }
                        self.apply_fg();
                        continue;
                    }
                    Action::StartSketch3d => {
                        let taken: Vec<String> = self
                            .shell
                            .fg
                            .as_ref()
                            .map(|p| p.feats.iter().map(|f| f.id.clone()).collect())
                            .unwrap_or_default();
                        self.shell.space_draw = Some(crate::shell::fgspace::SpaceDraw::new(&taken));
                        continue;
                    }
                    Action::FinishSketch3d => {
                        if let Some(d) = self.shell.space_draw.take() {
                            match d.text() {
                                Some(text) => {
                                    if let Some(p) = self.shell.fg.as_mut() {
                                        p.out.push(crate::shell::fg::FgAct::Apply(
                                            forge_lang::error::Op::AddFeature { before: None, text },
                                        ));
                                    }
                                    self.shell.status = format!("3D sketch {} written", d.id);
                                    self.apply_fg();
                                }
                                None => {
                                    self.shell.status =
                                        "A 3D sketch needs a line: place two points at least".into();
                                    self.shell.space_draw = Some(d);
                                }
                            }
                        }
                        continue;
                    }
                    Action::CancelSketch3d => {
                        self.shell.space_draw = None;
                        self.shell.status.clear();
                        continue;
                    }
                    Action::StartSketch => {
                        self.shell.sketch_pick = true;
                        self.shell.status = "Pick a planar face or an origin plane to sketch on, or a sketch in the browser to edit".into();
                        continue;
                    }
                    Action::FinishSketch => {
                        self.fg_finish_sketch();
                        continue;
                    }
                    // the part's own unit, kept in its text (`# units in`): one
                    // undo step, nothing it builds changed
                    Action::SetUnits(u) if !self.shell.fg.as_ref().is_some_and(|p| p.assembly) => {
                        if s.set_units(u) {
                            self.shell.status = format!("{} is shown in {u}: saved with it", self.shell.name);
                        }
                        self.shell.units = u;
                        if let Some(m) = &mut self.shell.inspect.measure {
                            m.unit = u;
                        }
                        if let Some(t) = self.shell.fg.as_mut().and_then(|p| p.tool.as_mut()) {
                            t.set_units(u);
                        }
                        self.fg_text();
                        continue;
                    }
                    Action::Cam(c) => {
                        if let Some(w) = &mut self.shell.cam {
                            w.command(c.into());
                        }
                        continue;
                    }
                    Action::Fg(c) => {
                        self.shell.fg_command(c);
                        self.apply_fg();
                        continue;
                    }
                    Action::Inspect(c) => {
                        self.shell.inspect_command(c);
                        continue;
                    }
                    _ => {}
                }
            }
            match a {
                // nothing open to change
                Action::Undo
                | Action::Redo
                | Action::NewFeature(_)
                | Action::StartSketch
                | Action::FinishSketch
                | Action::DialogOk
                | Action::DialogCancel => {}
                // a Forge part's numbers are mm in its text: the unit is how they're shown
                Action::SetUnits(u) => {
                    self.shell.units = u;
                    if let Some(m) = &mut self.shell.inspect.measure {
                        m.unit = u;
                    }
                }
                Action::LookAt => {
                    let plane = self.shell.sketch.as_ref().map(|m| m.plane);
                    if let (Some(plane), Some(v)) = (plane, &mut self.view) {
                        look_at(v, plane);
                    }
                }
                Action::FitAll
                | Action::Home
                | Action::SetHome
                | Action::SetHomeAt(_)
                | Action::SetFaceAs(..)
                | Action::ResetOrientation
                | Action::Parallel(_)
                | Action::VisualStyle(_)
                | Action::Section
                | Action::Tool(_) => {
                    self.apply_view(a);
                }
                Action::SketchTool(t) => {
                    if let Some(m) = &mut self.shell.sketch {
                        m.set_tool(Some(t));
                    }
                }
                Action::CancelSketch => {
                    self.shell.sketch = None;
                    self.shell.tab = 0;
                    self.shell.status.clear();
                }
                Action::CancelPick => {
                    self.shell.sketch_pick = false;
                    self.shell.status.clear();
                }
                Action::Deselect => {
                    self.shell.origin_selected = None;
                    if let Some(v) = &mut self.view {
                        v.nav.selected.clear();
                        v.clicked.clear();
                        v.dirty = true;
                    }
                }
                Action::Fg(_) | Action::Inspect(_) => {}
                Action::Sheet(c) if c != crate::shell::sheet::SheetCmd::NewPart => self.sheet_cmd(c),
                other => host.push(other),
            }
        }
        host
    }

    /// Home and the cube's names, beside the part in `PART.fg.view`: they're no part of what builds.
    fn save_view(&self) {
        let (Some(path), Some(v)) = (&self.view_file, &self.view) else {
            return;
        };
        let mut out = format!("orient {}\n", v.nav.orient.words());
        if let Some(h) = &v.nav.home_view {
            out.push_str(&format!(
                "home {} {} {} {} {} {} {} {} {}\n",
                h.target[0], h.target[1], h.target[2], h.yaw, h.pitch, h.roll, h.dist, h.fovy, h.parallel
            ));
        }
        if let Err(why) = forge_dirs::fs::write(path, out) {
            eprintln!("forge-app: can't keep the view beside the part: {why}");
        }
    }

    /// What's kept beside the part, if anything is: a file it can't read is one it doesn't have.
    fn load_view(path: &str) -> (crate::viewcube::Orient, Option<Camera>) {
        let mut orient = crate::viewcube::Orient::default();
        let mut home = None;
        for line in forge_dirs::fs::read_to_string(path).unwrap_or_default().lines() {
            match line.split_once(' ') {
                Some(("orient", w)) => orient = crate::viewcube::Orient::from_words(w).unwrap_or(orient),
                Some(("home", w)) => {
                    let words: Vec<&str> = w.split(' ').collect();
                    let nums: Vec<f32> = words.iter().take(8).filter_map(|t| t.parse().ok()).collect();
                    if let ([x, y, z, yaw, pitch, roll, dist, fovy], Some(par)) = (&nums[..], words.get(8)) {
                        home = Some(Camera {
                            target: [*x, *y, *z],
                            yaw: *yaw,
                            pitch: *pitch,
                            roll: *roll,
                            dist: *dist,
                            fovy: *fovy,
                            parallel: *par == "true",
                        });
                    }
                }
                _ => {}
            }
        }
        (orient, home)
    }

    fn apply_view(&mut self, a: Action) {
        if let Action::Tool(t) = a {
            self.shell.view.tool = t;
        }
        if let Action::Parallel(on) = a {
            self.shell.view.parallel = on;
        }
        let Some(v) = &mut self.view else { return };
        match a {
            Action::FitAll => v.nav.fit_all(&v.scene),
            Action::Home => v.nav.home(&v.scene),
            Action::SetHome => {
                v.nav.home_view = Some(v.nav.camera);
            }
            Action::SetHomeAt(r) => {
                let (c, radius) = v.scene.bounds();
                let mut to = crate::nav::region_view_as(v.nav.camera, r, &v.nav.orient);
                to.target = c;
                to.fit_to(radius * 1.1, v.size.0, v.size.1);
                v.nav.home_view = Some(to);
            }
            Action::SetFaceAs(face, name) => {
                v.nav.set_face_as(face, name);
            }
            Action::ResetOrientation => {
                v.nav.orient = Default::default();
            }
            Action::Parallel(on) => v.nav.set_parallel(on, &v.scene),
            Action::VisualStyle(style) => {
                v.renderer.style = style;
                self.shell.view.style = style;
                self.shell.settings.style = style;
            }
            Action::Section => {
                v.nav.key(winit::keyboard::KeyCode::KeyS, &v.scene);
            }
            Action::Tool(t) => v.nav.tool = t,
            _ => {}
        }
        v.dirty = true;
        if matches!(
            a,
            Action::SetHome | Action::SetHomeAt(_) | Action::SetFaceAs(..) | Action::ResetOrientation
        ) {
            self.save_view();
        }
    }

    /// One whole frame into `target`, `size` device pixels.
    pub fn frame(&mut self, raw: egui::RawInput, target: &wgpu::TextureView, size: (u32, u32)) -> FrameOut {
        let t0 = now_ms();
        let mut times = Times::default();
        self.target_px = size;
        self.signin_poll();
        if let Some(why) = self.gpu_failed.lock().expect("no panics while held").as_ref() {
            self.shell.status = format!("GPU error: {}", why.lines().next().unwrap_or(""));
            self.view = None;
            self.shell.view_tex = None;
        }
        self.watch_frame();
        self.take_fg();
        self.cam_host();
        self.fea_host();
        self.take_agent();
        self.take_speech();
        self.take_extras(false);
        self.import_frame();
        times.events = now_ms() - t0;
        let mut animating = self.camsim_tick();
        if let Some(v) = &mut self.view {
            if self.shell.sketch.is_none() {
                sketch_closed(v, self.shell.view.parallel);
            }
            let was = v.nav.camera;
            if v.nav.tick(now_ms()) {
                v.dirty = true;
                animating = true;
            } else if v.nav.camera != was {
                // a view change's last step (the camera put at its end) is drawn too: a slow frame
                // can take a change from its start to its end in one tick, and the picture stayed
                // where it began
                v.dirty = true;
            }
            if let Some(t) = v.nav.explode_tick(now_ms()) {
                v.scene.set_explode(t);
                v.dirty = true;
                animating = true;
            }
            let place = v.nav.cube_place();
            self.shell.cube_labels = viewcube::labels(&v.nav.camera, &place, v.nav.cube_hover, &v.nav.orient);
            self.shell.cube_place = Some(place);
        }
        self.sync_selection();
        if let Some(v) = &self.view {
            self.shell.camera = Some((v.nav.camera, v.size));
        }
        self.sync_tab();
        self.mode_view_frame();
        let shell = &mut self.shell;
        let mut fea_action = None;
        let fea = &mut self.fea;
        let mut output = self.ctx.run_ui(raw, |ui| {
            shell.ui(ui);
            if let Some(session) = fea.as_mut() {
                // the ribbon's study commands, pressed in the view drawn now
                let mut keys = Vec::new();
                shell.out.retain(|a| match a {
                    Action::Fea(key) => {
                        keys.push(*key);
                        false
                    }
                    _ => true,
                });
                shell.fea_tools.kind = if session.is_solid_assembly() || session.is_assembly() {
                    crate::shell::fea_ribbon::Kind::Assembly
                } else if session.is_solid() {
                    crate::shell::fea_ribbon::Kind::Solid
                } else {
                    crate::shell::fea_ribbon::Kind::Shell
                };
                gui_fea_view::press(ui.ctx(), shell.fea_tools.kind, keys);
                // egui may run this closure twice in a frame (a discard pass), the second with
                // the input already taken: a press is in the first pass's answer, kept
                let shown = if session.is_solid_assembly() {
                    gui_fea_assembly_view::solids::show(ui, shell.view_rect, session, &mut shell.places)
                } else if session.is_assembly() {
                    gui_fea_assembly_view::show(ui, shell.view_rect, session, &mut shell.places)
                } else if session.is_solid() {
                    gui_fea_solid_view::show(ui, shell.view_rect, session, &mut shell.places)
                } else {
                    gui_fea_view::show(ui, shell.view_rect, session, &mut shell.places)
                };
                if shown.is_some() {
                    fea_action = shown;
                }
                shell.fea_tools.state = gui_fea_view::reported(ui.ctx());
            }
        });
        // a sketch drag holds the press: no selection window comes of it
        if self.shell.sketch.as_ref().is_some_and(|m| m.drag.is_some())
            && let Some(v) = &mut self.view
        {
            v.nav.grab();
        }
        if let Some(a) = &mut self.audit_shapes {
            a.clone_from(&output.shapes);
        }
        self.asm_drag_cursor(&mut output.platform_output);
        self.sync_selection();
        self.pixels_per_point = output.pixels_per_point;
        if let Some(action) = fea_action {
            self.fea_action(action);
        }
        let host = self.apply();
        self.apply_fg();
        self.agent_acts();
        self.markup_names();
        self.markup_ready();
        self.speech_acts();
        self.app_calls();
        self.docs_asked();
        self.open_asked();
        self.drawing_wrote();
        self.sync_tab();
        self.save_settings();
        self.inspect_tick();
        // an answer came: drawn again, so the panel lays out what it says
        if self.simplify_tick() {
            animating = true;
        }
        self.sheet_frame();
        self.env_frame();
        self.bendsim_frame();
        self.machine_frame();
        self.mode_view_frame();
        self.fg_hole_guess();
        self.fg_preview();
        if self.explode_tick() {
            animating = true;
        }
        if self.urdf_tick() {
            animating = true;
        }
        self.body_eye();
        times.ui = now_ms() - t0;

        self.ask_extras();
        self.fg_dim_sync();
        self.fg_decal_sync();
        // a sketch for a tool to take, given up (Esc): no tool after the next one
        if self.fg_then.is_some() && !self.shell.sketch_pick && self.shell.sketch.is_none() {
            self.fg_then = None;
        }
        if (self.extras_changed() | self.fg_marks_changed())
            && let Some(v) = &mut self.view
        {
            v.dirty = true;
        }
        let drawn = self.shell.origin_drawn();
        if let Some(v) = &mut self.view
            && v.origin_was != drawn
        {
            v.origin_was = drawn;
            v.dirty = true;
        }
        if let Some(v) = &self.view {
            self.shell.part_middle = v.scene.bounds().0;
            let (at, p) = (self.shell.view_rect.min, self.pixels_per_point);
            let on_screen = |q: (f32, f32)| at + egui::vec2(q.0, q.1) / p;
            let free = self
                .shell
                .fg
                .as_ref()
                .and_then(|p| p.asm.as_ref())
                .is_some_and(|a| matches!(a.tool, Some(crate::shell::asmtools::AsmTool::Free(_))));
            self.shell.window_box = v
                .nav
                .window_box()
                .filter(|_| !free)
                .map(|(a, b)| (on_screen(a), on_screen(b)));
            // held still, the menu shows; a flick needn't wait for it
            match v.nav.marking_from() {
                Some(from) => {
                    let t = now_ms();
                    let since = *self.mark_held.get_or_insert(t);
                    if t - since > MARK_SHOW_MS && self.shell.marking.is_none() {
                        self.shell.marking = Some(on_screen(from));
                    }
                }
                None => self.mark_held = None,
            }
        }
        let want_view = self.view_px();
        if let Some(v) = &mut self.view {
            if want_view != v.size {
                eprintln!(
                    "forge-app: view {}x{} in a window of {}x{}",
                    want_view.0, want_view.1, size.0, size.1
                );
                v.size = want_view;
                v.renderer.resize(want_view);
                v.target = Offscreen::new(&self.device, want_view);
                let raw = raw_view(&v.target);
                self.egui.update_egui_texture_from_wgpu_texture(
                    &self.device,
                    &raw,
                    wgpu::FilterMode::Nearest,
                    v.tex,
                );
                v.nav.size = want_view;
                v.dirty = true;
            }
            v.nav.scale = self.pixels_per_point;
            if v.renderer.line_scale != self.pixels_per_point {
                v.renderer.line_scale = self.pixels_per_point;
                v.dirty = true;
            }
        }
        if let Some(mut v) = self.view.take() {
            let was = (
                v.renderer.back_colour,
                v.renderer.look.clone(),
                v.renderer.analysis,
            );
            self.theme_view(&mut v.renderer);
            v.dirty |= was
                != (
                    v.renderer.back_colour,
                    v.renderer.look.clone(),
                    v.renderer.analysis,
                );
            // the background's picture, read when its file changes
            let s = &self.shell.settings;
            let want =
                (s.backdrop == crate::look::Backdrop::Image && !s.image.is_empty()).then(|| s.image.clone());
            if want != self.back_image_was {
                let img = want.as_deref().and_then(crate::look::read_image);
                if want.is_some() && img.is_none() {
                    self.shell.status = format!("Background image: can't read {}", s.image);
                }
                v.renderer
                    .set_background_image(img.as_ref().map(|(w, h, b)| (*w, *h, &b[..])));
                self.back_image_was = want;
                v.dirty = true;
            }
            // the mouse table Settings has in force
            if v.nav.mouse != self.shell.prefs.mouse {
                v.nav.mouse = self.shell.prefs.mouse.clone();
                v.nav.held_keys.clear();
            }
            self.view = Some(v);
        }
        let t1 = now_ms();
        self.inspect_section();
        let (extra, extra_behind) = if self.view.as_ref().is_some_and(|v| v.dirty) {
            self.overlay_world()
        } else {
            (Vec::new(), Vec::new())
        };
        let measuring = self.measure_view_marks();
        if let Some(v) = &mut self.view
            && v.dirty
        {
            let mut world = extra;
            let (c, r) = v.scene.bounds();
            for (item, strong) in &v.origin_was {
                crate::origin::tris(
                    *item,
                    crate::origin::reach(c, r),
                    &v.nav.camera,
                    v.size,
                    *strong,
                    &mut world,
                );
            }
            // a subassembly's origin, at its pose, as far as its parts reach
            if let Some(a) = self.shell.fg.as_ref().and_then(|p| p.asm.as_ref()) {
                for (sub, k) in &a.sub_origins {
                    let Some(pose) = a.pose_of(sub) else { continue };
                    let rows = crate::fg::rows_of(&pose);
                    let at = [rows[0][3], rows[1][3], rows[2][3]];
                    let far = (0..a.occ.len())
                        .filter(|&o| crate::shell::fgasm::under(&a.occ[o].path, sub))
                        .filter_map(|o| self.fg_asm.as_ref()?.0.get(o)?.placement)
                        .filter_map(|pl| self.fg_asm.as_ref()?.1.get(pl))
                        .map(|(_, q)| {
                            let d = [q[0][3] - at[0], q[1][3] - at[1], q[2][3] - at[2]];
                            (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
                        })
                        .fold(20.0f32, f32::max);
                    let mut local = vec![];
                    crate::origin::tris(
                        crate::origin::ITEMS[*k],
                        far * 0.6,
                        &v.nav.camera,
                        v.size,
                        false,
                        &mut local,
                    );
                    for w in &mut local {
                        let p = w.at;
                        w.at = [0, 1, 2]
                            .map(|i| rows[i][0] * p[0] + rows[i][1] * p[1] + rows[i][2] * p[2] + rows[i][3]);
                    }
                    world.extend(local);
                }
            }
            // what the bend simulation sees through, outlined
            if self.bend.showing() {
                world.extend(self.bend.outline_tris(&v.nav.camera, v.size));
            }
            // the simulation draws the part itself, in each setup's frame (turned over, in soft
            // jaws): the document's own model, in its own frame, would float in the wrong place
            let simulating = self.shell.camsim.is_some() && self.shell.tab == crate::shell::CAM_TAB;
            v.scene.hidden = simulating;
            let solid = match self.shell.camsim.as_deref_mut() {
                Some(st) if simulating => gui_camsim::geometry(st, &v.nav.camera, v.size, &mut world),
                _ => vec![],
            };
            let mut behind = extra_behind;
            // the CAM op dialog's chain of edges, where it was picked (the part is the
            // simulation's while it shows, so its marks would not be seen)
            if let (Some(st), Some(w)) = (self.shell.camsim.as_deref(), self.shell.cam.as_mut())
                && simulating
                && let Some((setup, lines)) = w.chain_lines()
            {
                let c = self.shell.theme.accent;
                let c = [c.r(), c.g(), c.b()].map(|x| x as f32 / 255.0);
                let eye = gui_camsim::eye_of(&v.nav.camera, v.size);
                gui_camsim::part_lines(
                    st,
                    &eye,
                    &setup,
                    lines,
                    [c[0], c[1], c[2], 1.0],
                    &mut world,
                    &mut behind,
                );
            }
            let marks = {
                let quiet = self
                    .shell
                    .sketch
                    .as_ref()
                    .is_some_and(|m| m.tool != Some(SkTool::Project));
                // measuring: what's picked and what a click would pick, as Measure takes them
                let mut m: Vec<Mark> = match measuring {
                    Some(ms) if self.shell.sketch.is_none() => ms,
                    _ => v
                        .nav
                        .marks()
                        .into_iter()
                        // what's selected drawn in the chosen colour (it wasn't drawn at all:
                        // a face clicked showed nothing once the pointer left it)
                        .filter(|_| !quiet)
                        .collect(),
                };
                m.extend(self.fg_located_marks.iter().copied());
                if let (Some(p), Some(g)) = (self.shell.fg.as_ref(), self.fg_walls.first()) {
                    m.extend(crate::thermo_view::marks(&p.thermo, g));
                }
                // the CAM op dialog's chain of edges, picked in the view: drawn chosen
                let chain = self
                    .shell
                    .cam
                    .as_ref()
                    .and_then(|w| w.op_dlg.as_ref())
                    .map(|d| d.get("chain").to_string())
                    .unwrap_or_default();
                if chain != self.cam_chain_marks.0 {
                    let handles = crate::shell::cam::chain_handles(&chain);
                    let mut edges = vec![];
                    if let (false, Some(body), Some(an)) = (
                        handles.is_empty(),
                        self.inspector.data.as_ref().and_then(|d| d.bodies.first()),
                        self.fg_anchors.as_ref(),
                    ) {
                        let hs = forge_agent::select::handles(body);
                        for (name, h) in &hs {
                            if handles.contains(h)
                                && let Some(k) = an.edge_names.iter().position(|n| n == name)
                            {
                                edges.push(k as u32);
                            }
                        }
                    }
                    self.cam_chain_marks = (chain, edges);
                }
                m.extend(self.cam_chain_marks.1.iter().map(|&e| Mark {
                    placement: 0,
                    entity: Entity::Edge(e),
                    selected: true,
                    second: false,
                    warn: false,
                }));
                // the browser's chosen row: the faces it made
                m.extend(self.fg_marks_was.0.iter().map(|&f| Mark {
                    placement: 0,
                    entity: Entity::Face(f),
                    selected: true,
                    second: false,
                    warn: false,
                }));
                // the border of each face the view could not draw, in the warning colour, so its
                // gap reads as "not drawn", not as a hole in the part (the Issues window says so)
                if let Some(p) = &self.shell.fg {
                    m.extend(
                        p.undrawn
                            .faces
                            .iter()
                            .flat_map(|f| f.edges.iter())
                            .take(192)
                            .map(|&e| Mark {
                                placement: 0,
                                entity: Entity::Edge(e),
                                selected: false,
                                second: false,
                                warn: true,
                            }),
                    );
                }
                // the bend simulation's bodies are not the design's: none of its marks
                if self.bend.showing() {
                    m.clear();
                }
                m
            };
            // the build's flags on the faces of what they're of; Compare's colours over them
            let flagged;
            let studio_lit;
            let colours: &[crate::render::FaceColour] = if self.bend.showing() {
                &[]
            } else if self.shell.env == Some(crate::shell::env::EnvId::RenderStudio) {
                // the Studio's chosen parts in the selection's colour, the row under the pointer
                // fainter (its occurrences pre-lit, as the browser's are)
                studio_lit = gui_studio::lit(
                    &self.shell.studio,
                    &v.scene,
                    &v.renderer.cpu_parts,
                    self.shell.theme.selection,
                );
                &studio_lit
            } else if self.vers.colours.is_empty() {
                flagged = self.fg_marks_was.1.clone();
                &flagged
            } else {
                &self.vers.colours
            };
            let overlay = Overlay {
                hud: None,
                cube: Some((v.nav.cube_place(), v.nav.cube_hover)),
                face_colours: colours,
                face_ghosts: if self.bend.showing() {
                    &self.bend.ghosts
                } else {
                    &self.vers.ghosts
                },
                marks: &marks,
                world: &world,
                behind: &behind,
                solid: &solid,
            };
            // a wall or draft map shows its colours as the legend has them: no occlusion over it
            let ao = v.renderer.ao;
            if self.shell.fg.as_ref().is_some_and(|p| {
                p.thermo.analysis != crate::shell::thermo_ui::Analysis::None && !self.fg_walls.is_empty()
            }) || (self.shell.camsim.is_some() && self.shell.tab == crate::shell::CAM_TAB)
            {
                // and a simulation: its light is baked in, its depth has no normals to occlude by
                v.renderer.ao = false;
            }
            let (key, map) = gui_overlay::map_of(&self.fg_walls, self.shell.fg.as_ref());
            v.renderer.set_map(key, map);
            // the part's decals (the same again costs a compare): none on its flat pattern, an
            // assembly's view or the bend simulation's bodies
            let no_decals = crate::decal::Decals::default();
            let flat = self.shell.fg.as_ref().is_some_and(|p| p.flat);
            let decals = if flat || self.fg_asm.is_some() || self.bend.showing() {
                &no_decals
            } else {
                &self.fg_decals
            };
            let part = v.scene.placements.first().map_or(0, |p| p.part);
            v.renderer.set_decals(part, decals);
            v.renderer
                .frame(&v.target.view, &mut v.scene, &v.nav.camera, overlay);
            v.renderer.ao = ao;
            v.dirty = false;
            times.view_drawn = true;
        }
        let studio_busy = self.studio_frame();
        self.capture_tick();
        times.view = now_ms() - t1;

        let t2 = now_ms();
        let prims = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        times.tess = now_ms() - t2;
        let t3 = now_ms();
        if let Some(mut w) = self.warm_textures.take() {
            for (id, deltas) in &w.set {
                for d in deltas.iter() {
                    self.egui.update_texture(&self.device, &self.queue, *id, d);
                }
            }
            w.clear();
        }
        for (id, deltas) in &output.textures_delta.set {
            for d in deltas.iter() {
                self.egui.update_texture(&self.device, &self.queue, *id, d);
            }
        }
        let sd = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [size.0, size.1],
            pixels_per_point: output.pixels_per_point,
        };
        let mut enc = self.device.create_command_encoder(&Default::default());
        let more = self
            .egui
            .update_buffers(&self.device, &self.queue, &mut enc, &prims, &sd);
        {
            let mut pass = enc
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("window"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: target,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime();
            self.egui.render(&mut pass, &prims, &sd);
        }
        self.queue.submit(more.into_iter().chain([enc.finish()]));
        if let Some(job) = self.markup_job.take() {
            self.markup_send(job, &prims, &sd);
        }
        if !self.apps.window_shots.is_empty() {
            self.window_shot(&prims, &sd);
        }
        for id in &output.textures_delta.free {
            self.egui.free_texture(id);
        }
        output.textures_delta.clear();
        times.draw = now_ms() - t3;

        let delay = output
            .viewport_output
            .values()
            .next()
            .map(|v| v.repaint_delay)
            .unwrap_or(std::time::Duration::MAX);
        let again_in = if animating
            || studio_busy
            || self.capture_busy()
            || self.mark_held.is_some()
            || self.view.as_ref().is_some_and(|v| v.dirty)
        {
            Some(std::time::Duration::ZERO)
        } else if delay == std::time::Duration::MAX {
            None
        } else {
            Some(delay)
        };
        // the sketches of the forge-lang runs this frame made on this thread (a tool's quick run,
        // and in a page with one thread every build): freed between frames, none in use then
        crate::plat::release_sketches();
        FrameOut {
            platform: output.platform_output,
            host,
            again_in,
            times,
        }
    }

    pub fn device(&self) -> wgpu::Device {
        self.device.clone()
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    pub fn view_dirty(&self) -> bool {
        self.view.as_ref().is_some_and(|v| v.dirty)
    }

    /// Is the Forge part's build still out? Only tests and shots need to ask.
    pub fn loading(&self) -> bool {
        self.fg.as_ref().is_some_and(|s| s.done != s.seq) || self.fea.as_ref().is_some_and(|s| s.pending)
    }
}

fn raw_view(t: &Offscreen) -> wgpu::TextureView {
    t.texture.create_view(&wgpu::TextureViewDescriptor {
        format: Some(wgpu::TextureFormat::Rgba8Unorm),
        ..Default::default()
    })
}

/// Square on to a plane, as if drawing on a sheet, by a parallel lens: what lies on the plane, or
/// parallel to it, shows its true shape at one scale across the whole frame (a hole is a circle,
/// its bore unseen, wherever it sits). The view it came from is kept, to go back to when the
/// sketch closes (`sketch_closed`).
fn look_at(v: &mut View, plane: forge_math::Frame) {
    let z: forge_math::Vec3 = plane.z().into();
    let from = v.nav.heading_to();
    v.sketch_return.get_or_insert(from);
    let mut to = crate::nav::sheet_view(from, [z.x as f32, z.y as f32, z.z as f32], &v.nav.orient);
    to.set_parallel(true, v.scene.bounds().1);
    v.nav.go_to(to);
    v.dirty = true;
}

/// No sketch open any more: back to the view from before it, by the projection now chosen.
fn sketch_closed(v: &mut View, parallel: bool) {
    let Some(mut back) = v.sketch_return.take() else {
        return;
    };
    back.set_parallel(parallel, v.scene.bounds().1);
    v.nav.go_to(back);
    v.dirty = true;
}

/// How long the right button stays down before its menu shows, in ms.
const MARK_SHOW_MS: f64 = 220.0;

/// A pick on placement `pl` of the posed view, as the document's model names it: an occurrence
/// of its own bodies (`#root`, a body component) is the model's faces where it is posed; a call
/// of a component or a part file is not this document's model to change.
fn posed_name(
    occ: &[crate::fg::Occ],
    data: Option<&crate::gui::gui_inspect::InspectData>,
    anchors: Option<&crate::fg::AnchorView>,
    pl: usize,
    e: Entity,
) -> Result<String, crate::shell::fgtool::ToolError> {
    use crate::shell::fgtool::ToolError;
    let what = match e {
        Entity::Face(_) => "face",
        Entity::Edge(_) => "edge",
        Entity::Vertex(_) => "vertex",
    };
    let unnamed = ToolError::NoStableName { what };
    let o = occ
        .iter()
        .find(|o| o.placement == Some(pl))
        .ok_or(unnamed.clone())?;
    if !o.file.starts_with('#') || o.file.contains('(') || o.file.contains('/') {
        return Err(ToolError::NotOwnModel {
            occurrence: o.path.clone(),
        });
    }
    // its faces are the model's: named by the model's anchors, by name
    let name = (|| {
        let d = data?;
        let &(mesh, _) = d.placed.get(pl)?;
        let b = d.bodies.get(mesh)?;
        let a = anchors?;
        match e {
            Entity::Face(f) if (f as usize) < b.faces.len() => {
                a.by_face.get(&b.face(forge_topo::FaceId(f)).name)
            }
            Entity::Edge(x) if (x as usize) < b.edges.len() => {
                a.by_edge.get(&b.edge(forge_topo::EdgeId(x)).name)
            }
            _ => None,
        }
        .cloned()
    })();
    name.ok_or(unnamed)
}

/// A picture read back from the target.
pub struct Pixels {
    width: usize,
    bytes: Vec<u8>,
}

impl Pixels {
    pub fn at(&self, x: usize, y: usize) -> [u8; 3] {
        let k = (y * self.width + x) * 3;
        [self.bytes[k], self.bytes[k + 1], self.bytes[k + 2]]
    }
}

/// The app with no window: input by hand, a texture for a target. What `--shot`, `--bench` and the
/// tests run. Clicks go by the shell's own names for what it drew.
#[cfg(not(target_arch = "wasm32"))]
impl Drop for Headless {
    fn drop(&mut self) {
        crate::fg::stop_builders();
    }
}

/// A file dropped on the headless window: its path, read when asked.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
struct PathDrop(std::path::PathBuf);

#[cfg(not(target_arch = "wasm32"))]
impl egui::DroppedFile for PathDrop {
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub struct Headless {
    pub gui: Gui,
    size: (f32, f32),
    scale: f32,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    device: wgpu::Device,
    queue: wgpu::Queue,
    time: f64,
    pending: Vec<egui::Event>,
    /// Files dragged over the window, and dropped on it, for the next frame.
    hovering: Vec<egui::HoveredFile>,
    dropping: Vec<egui::DroppedFileHandle>,
    pointer: egui::Pos2,
    /// Each step's frame on the UI thread (ms, the GPU's wait after it left out), while `Some`:
    /// the big-model bench's (research/big-render).
    pub frame_log: Option<Vec<[f64; 5]>>,
}

/// Asks egui for a discard pass at the end of every pass that saw a pointer button go down or come
/// up: the second pass runs with the input taken, as a layout change in a click's frame makes it run.
#[cfg(not(target_arch = "wasm32"))]
struct DiscardOnRelease;

#[cfg(not(target_arch = "wasm32"))]
impl egui::Plugin for DiscardOnRelease {
    fn debug_name(&self) -> &'static str {
        "discard on release"
    }

    fn on_end_pass(&mut self, ui: &mut egui::Ui) {
        if ui.input(|i| i.pointer.any_pressed() || i.pointer.any_released()) {
            ui.ctx().request_discard("a test's discard pass on a click");
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Headless {
    /// From now on every click's frame runs twice, the second pass with no input: a test's
    /// presses must survive it (they do in a real frame whose layout changed).
    pub fn discard_on_release(&mut self) {
        self.gui.ctx.add_plugin(DiscardOnRelease);
    }

    pub fn new(size: (f32, f32), scale: f32) -> Result<Headless, String> {
        // One headless GPU set-up at a time in a process: the instance, adapter and device
        // together. Tests make one each, at once. On lavapipe (CI's software Vulkan),
        // forge-render's test binaries died of SIGSEGV within 2 s of start, before any test
        // reported: fg_gaps (#79's gpu job), asm_tools (#80), fg (#87). Only the instance was
        // made one at a time then (`render::native_instance`), while adapters and devices were
        // made at once. It costs a test the few ms of its own set-up.
        static SETUP: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let held = SETUP.lock().unwrap_or_else(|e| e.into_inner());
        let instance = render::native_instance();
        let (device, queue, adapter) = render::block_on(render::open_device(&instance, None))?;
        drop(held);
        let px = ((size.0 * scale).round() as u32, (size.1 * scale).round() as u32);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("window"),
            size: wgpu::Extent3d {
                width: px.0,
                height: px.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HEADLESS_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let gui = Gui::new(
            device.clone(),
            queue.clone(),
            adapter.get_info(),
            HEADLESS_FORMAT,
            Arc::new(|| {}),
            scale,
        );
        Ok(Headless {
            gui,
            size,
            scale,
            texture,
            view,
            device,
            queue,
            time: 0.0,
            pending: Vec::new(),
            hovering: Vec::new(),
            dropping: Vec::new(),
            pointer: egui::Pos2::ZERO,
            frame_log: None,
        })
    }

    fn px(&self) -> (u32, u32) {
        (
            (self.size.0 * self.scale).round() as u32,
            (self.size.1 * self.scale).round() as u32,
        )
    }

    /// The whole window as last drawn, as a PNG: what a person would see.
    pub fn png(&self) -> Result<Vec<u8>, String> {
        let (w, h) = self.px();
        let row = (w * 4).div_ceil(256) * 256;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("window out"),
            size: u64::from(row) * u64::from(h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([enc.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let data = buffer
            .slice(..)
            .get_mapped_range()
            .map_err(|e| format!("{e:?}"))?;
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h {
            let line = &data[(y * row) as usize..][..(w * 4) as usize];
            for px in line.as_chunks::<4>().0 {
                rgb.extend_from_slice(&px[..3]);
            }
        }
        crate::agent::apptools::png(w, h, &rgb)
    }

    /// One frame with what's been queued; waits for the GPU, so a time is a real one.
    pub fn step(&mut self) -> FrameOut {
        self.gui.ctx.set_pixels_per_point(self.scale);
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(self.size.0, self.size.1),
            )),
            time: Some(self.time),
            focused: true,
            events: std::mem::take(&mut self.pending),
            // held over the window every frame until dropped (as a drag is)
            hovered_files: self.hovering.clone(),
            dropped_files: std::mem::take(&mut self.dropping),
            ..Default::default()
        };
        self.time += 1.0 / 60.0;
        let view = self.view.clone();
        let px = self.px();
        let t = crate::viewer::now_ms();
        let out = self.gui.frame(raw, &view, px);
        self.gui.picks();
        if let Some(log) = &mut self.frame_log {
            let m = &out.times;
            log.push([crate::viewer::now_ms() - t, m.ui, m.tess, m.view, m.draw]);
        }
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        self.gui.picks();
        out
    }

    /// Frames until the view's part is in and the worker has said what it is.
    pub fn settle(&mut self) {
        for _ in 0..20_000 {
            self.step();
            let fg_built = self.gui.fg.as_ref().is_some_and(|s| s.seq > 0 && s.done == s.seq);
            let drawn =
                self.gui.shell.drawing.as_ref().is_some_and(|d| !d.busy) || self.gui.shell.dwgdoc.is_some();
            if fg_built || drawn {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    pub fn move_to(&mut self, x: f32, y: f32) {
        let p = egui::pos2(x, y);
        self.pointer = p;
        self.pending.push(egui::Event::PointerMoved(p));
        let px = PhysicalPosition::new((x * self.scale) as f64, (y * self.scale) as f64);
        self.gui.view_event(&WindowEvent::CursorMoved {
            device_id: winit::event::DeviceId::dummy(),
            position: px,
        });
    }

    pub fn button(&mut self, down: bool) {
        self.pending.push(egui::Event::PointerButton {
            pos: self.pointer,
            button: egui::PointerButton::Primary,
            pressed: down,
            modifiers: Default::default(),
        });
        self.gui.view_event(&WindowEvent::MouseInput {
            device_id: winit::event::DeviceId::dummy(),
            state: if down {
                ElementState::Pressed
            } else {
                ElementState::Released
            },
            button: MouseButton::Left,
        });
    }

    /// A right click, or the right button pressed here and let go there.
    pub fn right_drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.move_to(from.0, from.1);
        self.step();
        self.other_button(true);
        self.step();
        self.move_to(to.0, to.1);
        self.step();
        self.other_button(false);
        self.step();
    }

    /// The right button, held or let go, where the pointer is.
    pub fn other_button_for_test(&mut self, down: bool) {
        self.other_button(down);
    }

    fn other_button(&mut self, down: bool) {
        self.pending.push(egui::Event::PointerButton {
            pos: self.pointer,
            button: egui::PointerButton::Secondary,
            pressed: down,
            modifiers: Default::default(),
        });
        self.gui.view_event(&WindowEvent::MouseInput {
            device_id: winit::event::DeviceId::dummy(),
            state: if down {
                ElementState::Pressed
            } else {
                ElementState::Released
            },
            button: MouseButton::Right,
        });
    }

    /// Shift held down (true) or let go, for the view: a click with it adds to the selection.
    pub fn shift(&mut self, on: bool) {
        let m = if on {
            winit::keyboard::ModifiersState::SHIFT
        } else {
            winit::keyboard::ModifiersState::empty()
        };
        self.gui.view_event(&WindowEvent::ModifiersChanged(m.into()));
    }

    /// A left click here.
    pub fn click_at(&mut self, x: f32, y: f32) {
        self.move_to(x, y);
        self.step();
        self.button(true);
        self.step();
        self.button(false);
        self.step();
    }

    /// A right click where the pointer is, with no move first.
    pub fn right_click_here(&mut self) {
        self.other_button(true);
        self.step();
        self.other_button(false);
        self.step();
    }

    /// A key press and release.
    pub fn key(&mut self, key: egui::Key) {
        self.key_with(key, Default::default());
    }

    /// A key going down, or coming up, alone: a key held over frames.
    pub fn key_event(&mut self, key: egui::Key, modifiers: egui::Modifiers, pressed: bool) {
        self.pending.push(egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        });
    }

    pub fn key_with(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
        for pressed in [true, false] {
            self.pending.push(egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            });
        }
    }

    /// The wheel turned at the pointer by this many points (down negative), as a scroll.
    pub fn wheel(&mut self, dy: f32) {
        self.pending.push(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, dy),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: Default::default(),
        });
    }

    pub fn text(&mut self, s: &str) {
        self.pending.push(egui::Event::Text(s.to_string()));
    }

    /// Ctrl+C and Ctrl+X, as the window turns them into egui's own events.
    pub fn copy(&mut self) {
        self.pending.push(egui::Event::Copy);
    }

    /// Files held over the window at the pointer from the next frame until dropped (as a drag
    /// from outside); none: `hover_files(&[])`.
    pub fn hover_files(&mut self, paths: &[&std::path::Path]) {
        self.hovering = paths
            .iter()
            .map(|p| egui::HoveredFile {
                path: Some(p.to_path_buf()),
                ..Default::default()
            })
            .collect();
    }

    /// Files dropped on the window at the pointer, in the next frame.
    pub fn drop_files(&mut self, paths: &[&std::path::Path]) {
        self.hovering.clear();
        self.dropping = paths
            .iter()
            .map(|p| -> egui::DroppedFileHandle { Arc::new(PathDrop(p.to_path_buf())) })
            .collect();
    }

    pub fn cut(&mut self) {
        self.pending.push(egui::Event::Cut);
    }

    /// Where `name` is drawn, a few frames given for it to be: a panel just opened is named once
    /// it's laid out and seen, not on egui's unseen sizing pass.
    pub fn placed(&mut self, name: &str) -> Option<egui::Rect> {
        for _ in 0..4 {
            if let Some(r) = self.gui.shell.place(name) {
                return Some(r);
            }
            self.step();
        }
        self.gui.shell.place(name)
    }

    /// Frames until this holds, or a good while.
    pub fn until(&mut self, what: impl Fn(&Gui) -> bool) -> bool {
        // by the clock, not a count of frames: a build on its worker thread starved by a busy
        // machine takes longer in time, not in frames
        let end = std::time::Instant::now() + std::time::Duration::from_secs(90);
        while std::time::Instant::now() < end {
            self.step();
            if what(&self.gui) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        false
    }

    /// Frames until the part's worker has answered everything asked of it, and the answers are
    /// taken: what a dialog's preview or an edit sent comes back before a test looks.
    pub fn settle_worker(&mut self) -> bool {
        self.until(|g| g.fg.as_ref().is_none_or(|s| s.done == s.seq))
    }

    /// Frames until what's under the pointer is known for the part as it is now: the Forge
    /// worker's builds (a dialog's preview too) back and whole, the view still, and the pick for
    /// this very pixel read. A click after it lands on what a person sees, however slow the
    /// machine.
    pub fn settle_hover(&mut self) -> bool {
        self.until(|g| {
            g.fg.as_ref()
                .is_none_or(|s| s.done == s.seq && s.whole >= s.changed)
                && g.view
                    .as_ref()
                    .is_some_and(|v| !v.nav.moving() && !v.nav.pick_pending() && !v.renderer.pick_busy())
        })
    }

    /// A right click on what's drawn under `at`, then a click on its menu's `item`.
    pub fn menu_item(&mut self, at: &str, item: &str) -> bool {
        let Some(r) = self.gui.shell.place(at) else {
            return false;
        };
        self.move_to(r.center().x, r.center().y);
        self.step();
        self.right_click_here();
        self.step();
        let hit = self.click(item);
        self.step();
        hit
    }

    /// Queues a click at the middle of what the shell last drew under this name.
    /// A click on what's noted as `name` as the page's `app_click` gives it: the press and the
    /// release in one frame, carrying their place, with no hover first, then the pointer gone.
    pub fn tap(&mut self, name: &str) -> bool {
        let Some(r) = self.placed(name) else {
            return false;
        };
        for pressed in [true, false] {
            self.pending.push(egui::Event::PointerButton {
                pos: r.center(),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            });
        }
        self.pending.push(egui::Event::PointerGone);
        self.step();
        true
    }

    pub fn click(&mut self, name: &str) -> bool {
        let Some(r) = self.placed(name) else {
            return false;
        };
        self.move_to(r.center().x, r.center().y);
        // egui takes hover first, as a real pointer gives it
        self.step();
        self.button(true);
        self.step();
        self.button(false);
        true
    }

    /// The frame as PPM bytes.
    /// What's on the target now, to read pixels of.
    pub fn gui_pixels(&self) -> Pixels {
        let ppm = self.ppm();
        // P6, width and height, 255, then the bytes
        let mut parts = ppm.splitn(4, |b| *b == b'\n');
        let _ = parts.next();
        let dims = parts.next().unwrap_or_default();
        let width = String::from_utf8_lossy(dims)
            .split(' ')
            .next()
            .and_then(|w| w.parse().ok())
            .unwrap_or(1);
        let _ = parts.next();
        Pixels {
            width,
            bytes: parts.next().unwrap_or_default().to_vec(),
        }
    }

    pub fn ppm(&self) -> Vec<u8> {
        let (w, h) = self.px();
        let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut e = self.device.create_command_encoder(&Default::default());
        e.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([e.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let v = buffer.slice(..).get_mapped_range().expect("mapped");
        let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
        for y in 0..h as usize {
            for x in 0..w as usize {
                let k = y * row as usize + x * 4;
                out.extend_from_slice(&v[k..k + 3]);
            }
        }
        out
    }
}

impl Gui {
    /// An edge of the part picked for the CAM op dialog's chain, named as `query` describes it
    /// (`circle r=20 len=125.664 axis +z at 0,0,12`): as a click on it in the view does (a
    /// script's pick, the web page's `pick-edge`). Says what was done.
    pub fn cam_pick_edge(&mut self, describe: &str) -> Result<String, String> {
        let body = self
            .inspector
            .data
            .as_ref()
            .and_then(|d| d.bodies.first())
            .ok_or("no part in the view")?;
        let e = body
            .edge_ids()
            .map(forge_agent::select::Ent::Edge)
            .find(|&e| forge_agent::select::describe(body, e) == describe)
            .ok_or_else(|| format!("no edge of the part is `{describe}`"))?;
        let name = forge_agent::select::name(body, e);
        let handle = forge_agent::select::handles(body)
            .get(&name)
            .cloned()
            .ok_or("the edge has no handle")?;
        let w = self.shell.cam.as_mut().ok_or("no machining document open")?;
        if w.op_dlg.is_none() {
            return Err("no op dialog".into());
        }
        let said = w.pick_edge(&handle);
        self.shell.status = said.clone();
        Ok(said)
    }

    /// Why the open part's last build may not be exported, or None: a build that failed, or a
    /// part that is no valid solid (its measure's check problems), writes no file and says no
    /// "Wrote"/"Exported" (research/kernel-audit/export-integrity.md).
    pub(crate) fn export_refused(&self) -> Option<String> {
        refused_of(self.last_built.as_ref())
    }

    /// `export_refused`, and when it refuses, the Issues window opened on the failed feature's
    /// error (or the invalid solid's), its fixes as buttons there: the refusal is shown, not
    /// only said.
    pub fn export_gate(&mut self) -> Option<String> {
        let why = self.export_refused()?;
        self.show_refusal();
        if let Some(d) = refused_detail(self.last_built.as_ref()) {
            self.shell.status_detail = Some((why.clone(), d));
        }
        Some(why)
    }

    /// The Issues window up, for a refused export.
    pub fn show_refusal(&mut self) {
        if let Some(fg) = &mut self.shell.fg {
            fg.issues_list = true;
        }
    }

    /// What the host's export said (File > Export STL/3MF/OBJ, run off the window's thread): in
    /// the status bar, and a refusal ("Not exported: ..") shown with the Issues window.
    pub fn export_said(&mut self, said: String) {
        if said.starts_with("Not exported") {
            self.show_refusal();
            // said once, the build's sentence; the exporter's whole chain on hover
            let short = self.export_refused().unwrap_or_else(|| said.clone());
            self.shell.status_detail = Some((short.clone(), said));
            self.shell.status = short;
            return;
        }
        self.shell.status = said;
    }
}

/// `Gui::export_refused` of a build's word: one sentence, said once ("Not exported: round
/// didn't build. The round shrinks to nothing ..; see Issues."); its whole chain is
/// `refused_detail`'s.
fn refused_of(b: Option<&LastBuilt>) -> Option<String> {
    let b = b?;
    let invalid = b.measure.as_ref().is_some_and(|m| m.problems > 0);
    if b.ok && !invalid {
        return None;
    }
    let (feature, text) = b.first_error.clone().unwrap_or((None, String::new()));
    let what = match (&feature, invalid && b.ok) {
        (Some(f), false) => format!("{f} didn't build"),
        (None, false) => "the part didn't build".to_string(),
        (Some(f), true) => format!("{f} isn't a valid solid"),
        (None, true) => "the part isn't a valid solid".to_string(),
    };
    let why = plain_reason(&text, feature.as_deref());
    Some(if why.is_empty() {
        format!("Not exported: {what}; see Issues.")
    } else {
        format!("Not exported: {what}. {why}; see Issues.")
    })
}

/// A refusal's whole chain of reasons, for the status line's hover.
fn refused_detail(b: Option<&LastBuilt>) -> Option<String> {
    b?.first_error.as_ref().map(|(_, t)| t.clone())
}

/// An error's words with the chain before them taken off: the feature's own name, "the kernel
/// refused it", and the one-word kinds ("fillet: tangency: "); where it is (" (at @e..") left to
/// the Issues window; the first letter capitalised, no closing full stop.
pub(crate) fn plain_reason(text: &str, feature: Option<&str>) -> String {
    let mut t = text.trim();
    if let Some(f) = feature {
        t = t.strip_prefix(&format!("{f}: ")).unwrap_or(t);
    }
    t = t.strip_prefix("the kernel refused it: ").unwrap_or(t);
    while let Some((head, rest)) = t.split_once(": ") {
        if !head.is_empty() && head.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
            t = rest;
        } else {
            break;
        }
    }
    let t = t.split(" (at @").next().unwrap_or(t);
    // the first clause: what follows (how to fix it, where) is the Issues window's and the hover's
    let t = t.split(": ").next().unwrap_or(t);
    let t = t.split("; ").next().unwrap_or(t);
    let t = t.trim_end_matches('.');
    let mut c = t.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

impl Gui {
    /// Opens a Forge (.fg) part: its worker builds it at once, and keeps its stages warm after.
    fn open_fg(&mut self, path: &str) -> bool {
        let gpu = crate::fg::gpu_of(&self.device, &self.queue, &self.adapter);
        let waker = self.waker.clone();
        let waker: Arc<dyn Fn() + Send + Sync> = Arc::new(move || waker());
        match crate::fg::Session::open(path, Some(gpu), waker) {
            Ok(s) => {
                let name = name_of(path);
                // the part's own unit where its text says one, else the app's
                self.shell.units = crate::shell::fg::units_of(&s.src).unwrap_or(self.shell.settings.length);
                if let Some(m) = &mut self.shell.inspect.measure {
                    m.unit = self.shell.units;
                }
                self.shell.fg = Some(crate::shell::fg::FgPanel {
                    file: name.clone(),
                    path: path.to_string(),
                    assembly: crate::fg::is_assembly(&s.src),
                    source: s.src.clone(),
                    ..Default::default()
                });
                // a file holding components opens on Assemble, a part on 3D Model; both are there
                self.shell.tab = if crate::fg::is_assembly(&s.src) {
                    crate::shell::ASM_TAB
                } else {
                    0
                };
                self.fg = Some(s);
                self.fg_view = None;
                self.fg_restage = None;
                self.fg_folded = None;
                self.fg_flat = None;
                self.fg_sheets.clear();
                self.fg_asm = None;
                self.explode = Default::default();
                self.fg_keep_camera = None;
                self.view = None;
                self.shell.view_tex = None;
                self.shell.sketch = None;
                self.shell.sheet = crate::shell::sheet::SheetUi::new();
                if self.shell.tab > 4 {
                    self.shell.tab = 0;
                }
                self.shell.name = name.clone();
                self.shell.status = format!("Opening {name}");
                true
            }
            Err(why) => {
                // a served project with no sign-in for its server (or one it no longer takes):
                // the Sign in window, the part opened once signed in
                #[cfg(not(target_arch = "wasm32"))]
                if forge_remote::wants_sign_in(&why)
                    && self.shell.signin.is_none()
                    && let Some(f) = crate::shell::signin::SignInForm::for_part(path, &why)
                {
                    self.shell.status = format!("Sign in to {} to open {}", f.remote, name_of(path));
                    self.shell.signin = Some(f);
                    return false;
                }
                self.shell.status = why;
                false
            }
        }
    }

    /// A sign-in the Sign in window sent: made off the UI thread; once made, the part it was for
    /// opens (or syncs again).
    fn signin_poll(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some(f) = &mut self.shell.signin
                && f.submitted
                && self.signin_job.is_none()
            {
                f.submitted = false;
                let form = f.clone();
                let (tx, rx) = std::sync::mpsc::channel();
                let waker = self.waker.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(crate::shell::signin::run(&form));
                    waker();
                });
                self.signin_job = Some(rx);
            }
            let Some(rx) = &self.signin_job else { return };
            let Ok(got) = rx.try_recv() else { return };
            self.signin_job = None;
            match got {
                Ok(()) => {
                    // Home's servers and account as remotes.toml has them now
                    self.shell.home.servers = None;
                    self.shell.home.account.reload();
                    let f = self.shell.signin.take();
                    let remote = f.as_ref().map(|f| f.remote.clone()).unwrap_or_default();
                    self.shell.status = format!("Signed in to {remote}");
                    self.sync_note_at = Some(crate::plat::Instant::now());
                    if let Some(path) = f.and_then(|f| f.retry) {
                        match &mut self.fg {
                            Some(s) if s.path.as_deref() == Some(path.as_str()) => {
                                if let Err(why) = s.resync() {
                                    self.shell.status = why;
                                }
                            }
                            _ => self.shell.open_paths.push(path),
                        }
                    }
                }
                Err(why) => {
                    if let Some(f) = &mut self.shell.signin {
                        f.busy = false;
                        f.error = Some(why);
                    }
                }
            }
        }
    }

    /// The shell's text and dirty mark, after the session's text changed.
    fn fg_text(&mut self) {
        if let (Some(s), Some(p)) = (&self.fg, &mut self.shell.fg) {
            p.source = s.src.clone();
            p.dirty = s.dirty();
        }
    }

    /// What the Forge worker has built: the browser's rows, the part's mesh.
    fn take_fg(&mut self) {
        // a part's anchors, found off the frame's thread
        if let Some(r) = &self.fg_asm_anchors
            && let Ok(got) = r.try_recv()
        {
            self.fg_asm_anchors = None;
            if let Some(a) = self.shell.fg.as_mut().and_then(|p| p.asm.as_mut()) {
                a.anchors = Some(got);
            }
        }
        if let Some(r) = &self.fg_asm_located
            && let Ok(got) = r.try_recv()
        {
            self.fg_asm_located = None;
            let first = got.as_ref().is_ok_and(|f| !f.is_empty());
            if let Some(a) = self.shell.fg.as_mut().and_then(|p| p.asm.as_mut()) {
                a.located = Some(Some(got));
            }
            // Locate goes to the first clash
            if first {
                self.asm_zoom(0);
            }
        }
        let mut asm_moved = false;
        let Some(s) = &mut self.fg else { return };
        let mut changed = false;
        let mut decals_new = false;
        let flat_shown = self.shell.fg.as_ref().is_some_and(|p| p.flat);
        let mut inspect = None;
        let mut posed = None;
        // the anchors a selection was of, and those of the body now
        let mut renamed: Option<(Arc<crate::fg::AnchorView>, Arc<crate::fg::AnchorView>)> = None;
        let msgs = s.poll();
        // a SERVED part: collaborators' text, and what the link has to say
        // (said whether or not a link is live: a pause's reason most of all)
        if let Some(n) = s.sync_note.take() {
            self.shell.status = n;
            self.sync_note_at = Some(crate::plat::Instant::now());
        }
        if std::mem::take(&mut s.sync_changed)
            && let Some(p) = &mut self.shell.fg
        {
            p.source = s.src.clone();
            p.dirty = s.dirty();
        }
        if let Some(p) = &mut self.shell.fg
            && p.sync_paused != s.sync_paused
        {
            p.sync_paused = s.sync_paused.clone();
        }
        // a served part's people, state and refusal list (collab.rs); the feature this user has
        // open, said to the others once per change
        if let Some(p) = &mut self.shell.fg {
            if s.sync.is_some() {
                let c = p.collab.get_or_insert_with(Default::default);
                c.offline = s.offline();
                // offline, who is in the part is not known: no bubbles rather than stale ones
                c.people = if c.offline { vec![] } else { s.people.clone() };
                c.waiting = s.waiting();
                c.released = s.released.clone();
                c.refused = s
                    .refused
                    .iter()
                    .map(|r| crate::shell::collab::RefusedRow {
                        id: r.id,
                        what: match &r.edit {
                            forge_sync::Edit::One(op) => crate::shell::fg::op_label(op),
                            forge_sync::Edit::Batch(ops) => match ops.first() {
                                Some(op) => {
                                    format!("{} (and {} more)", crate::shell::fg::op_label(op), ops.len() - 1)
                                }
                                None => "An empty edit".into(),
                            },
                        },
                        why: crate::shell::collab::refusal_words(&r.refusal.text()),
                    })
                    .collect();
                if c.said_feature.as_ref() != Some(&p.selected) {
                    c.said_feature = Some(p.selected.clone());
                    s.set_presence(p.selected.clone());
                }
            } else {
                p.collab = None;
            }
        }
        for m in msgs {
            let mut b = match m {
                crate::fg::Msg::Built(b) => *b,
                crate::fg::Msg::Posed { poses, .. } => {
                    posed = poses.or(posed);
                    continue;
                }
                crate::fg::Msg::Warm(d) => {
                    // the faces as they are: the live set's start, not shown
                    if let Some(r) = self
                        .view
                        .as_mut()
                        .map(|v| &mut v.renderer)
                        .or(self.fg_view.as_mut().map(|l| &mut l.renderer))
                    {
                        r.live_apply(0, &d);
                        r.live_show(false);
                    }
                    continue;
                }
                // an older shape's, a newer one's faces already on screen
                crate::fg::Msg::Final { seq, .. } if seq != s.changed => continue,
                crate::fg::Msg::Final {
                    mesh, flat, undrawn, ..
                } => {
                    // what of it couldn't be drawn: the Issues window's and the outline's
                    if let Some(p) = &mut self.shell.fg {
                        p.undrawn = undrawn;
                    }
                    self.fg_folded = Some(mesh);
                    self.fg_flat = flat;
                    if let Some(v) = &mut self.view {
                        v.renderer.live_show(false);
                    }
                    changed = true;
                    continue;
                }
            };
            if b.asm.is_none() {
                self.extras.frames.remove(gui_overlay::SELF);
                self.extras.asked.remove(gui_overlay::SELF);
            }
            self.last_built = Some(LastBuilt {
                seq: b.seq,
                checked: b.checked && !b.preview,
                ok: b.ok,
                measure: b.measure.clone(),
                issues: b
                    .issues
                    .iter()
                    .map(|i| format!("{:?}: {}", i.severity, i.text))
                    .collect(),
                first_error: b
                    .issues
                    .iter()
                    .find(|i| i.severity == crate::shell::fg::Severity::Error && i.asm.is_none())
                    .map(|i| (i.feature.clone(), i.text.clone())),
            });
            let refused = refused_of(self.last_built.as_ref());
            if let Some(p) = &mut self.shell.fg {
                p.summary = b.summary(crate::shell::ux::System::of_doc(self.shell.units));
                // a part that gained a component is an assembly now (and back)
                p.assembly = b.asm.is_some();
                p.feats = b.feats;
                p.params = b.params;
                p.configs = b.configs;
                p.issues = b.issues;
                if let Some(u) = &b.undrawn {
                    p.undrawn = u.clone();
                }
                if let Some(c) = b.cutlist {
                    p.cutlist = c;
                }
                p.cutlist_refused = refused.clone();
                if p.selected.as_ref().is_some_and(|k| {
                    !p.feats.iter().any(|f| {
                        f.id == *k || f.id.starts_with(&format!("{k}.")) || f.id.starts_with(&format!("{k}["))
                    })
                }) {
                    p.selected = None;
                }
                // the edit that asked for this build says what it did first, then the build: on
                // every build of that edit (its number was kept when it was sent)
                let status = match &p.said {
                    Some((w, Some(at))) if *at == b.seq && b.checked && !b.preview => {
                        format!("{w}: done · {}", p.summary)
                    }
                    Some((w, Some(at))) if *at == b.seq => format!("{w} · {}", p.summary),
                    _ => {
                        p.said = None;
                        p.summary.clone()
                    }
                };
                // (a sync note just said stays readable: the summary is in the panel too)
                if !self
                    .sync_note_at
                    .is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(5))
                {
                    self.shell.status = status;
                }
            }
            // every mesh so far, moved out rather than copied (a big import's are tens of MB)
            let restaged = b.asm.as_mut().and_then(|a| a.restage.take());
            if let Some(a) = &b.asm
                && let Some(p) = &mut self.shell.fg
            {
                let ap = p.asm.get_or_insert_with(Default::default);
                ap.body_chains = a.body_chains.clone();
                ap.set_harnesses(a.harnesses.clone(), a.harness_placed.clone(), &p.issues);
                ap.set_doc_feats(p.feats.clone());
                let dir = s
                    .path
                    .as_deref()
                    .and_then(|f| forge_dirs::fs::canonicalize(f).ok())
                    .and_then(|f| f.parent().map(|d| d.to_path_buf()));
                let flags = crate::shell::fgasm::issue_flags(&p.issues);
                ap.set_structure(
                    a.occ
                        .iter()
                        .map(|o| crate::shell::fgasm::OccRow {
                            path: o.path.clone(),
                            file: o.file.clone(),
                            drawn: o.placement.is_some(),
                            tooling: o.tooling.is_some(),
                            restricted: s
                                .restricted
                                .iter()
                                .find(|l| {
                                    o.file == **l
                                        || o.file == format!("?{l}")
                                        || o.file.ends_with(&format!("/{l}"))
                                })
                                .map(|l| {
                                    crate::shell::fgasm::restricted_hint(
                                        s.restricted_at.get(l).map(String::as_str),
                                    )
                                }),
                        })
                        .collect(),
                    dir,
                    a.insts.clone(),
                    a.links.clone(),
                    flags,
                );
                ap.poses = a.poses.clone();
                ap.link_at = a.link_at.clone();
                ap.grounded = a.grounded.clone();
                ap.joints = a.joints.clone();
                ap.mobility = a.mobility;
                ap.bom = a.bom.clone();
                ap.bom_lines = a.bom_lines.clone();
                if ap.bom_spec != a.bom_spec {
                    // the document's own changed: the dialog shows it
                    ap.bom_edit = None;
                }
                ap.bom_spec = a.bom_spec.clone();
                ap.explode_views = a.explodes.clone();
                if ap
                    .explode_view
                    .as_ref()
                    .is_some_and(|n| !a.explodes.iter().any(|v| &v.name == n))
                {
                    ap.explode_view = None;
                }
                ap.expects = a.expects.clone();
                p.thermo.asm_files = a.thermo_files.clone();
                if a.overlap.is_some() {
                    ap.overlap = a.overlap;
                    ap.checking = false;
                }
                // a rebuild may have moved them: located again on asking
                if !matches!(ap.located, Some(None)) {
                    ap.located = None;
                    self.fg_located_marks.clear();
                    self.fg_located_box = None;
                }
                let tm = &a.timings;
                ap.timings = format!(
                    "load {:.0} ms, solve {:.0} ms{}, {} parts meshed ({} new) in {:.0} ms",
                    tm.load_ms,
                    tm.solve_ms,
                    if a.overlap.is_some() {
                        format!(", overlap {:.0} ms", tm.overlap_ms)
                    } else {
                        String::new()
                    },
                    a.parts,
                    a.meshed,
                    b.mesh_ms
                );
                // an assembly's own line says it all: no part summary ("nothing built") above it
                p.summary.clear();
                self.shell.status = format!(
                    "{} · {} · DOF {}{}",
                    crate::shell::fg::plural(ap.occ.len(), "occurrence"),
                    crate::shell::fg::plural(ap.bom.len(), "part"),
                    ap.mobility,
                    crate::shell::harness_ui::status(&ap.harnesses, &p.issues)
                );
                self.fg_asm = Some((a.occ.clone(), a.placed.clone()));
                self.fg_asm_boxes = a.boxes.clone();
                self.explode.stale();
                Self::urdf_solved(&mut self.shell.urdf);
                asm_moved = true;
                // which part is placed where changed: the view made again, the camera kept
                if let Some(all) = restaged {
                    let lineage = (!all.is_empty()).then_some(a.lineage);
                    let parts: Vec<crate::mesh::PartMesh> = if all.is_empty() {
                        vec![crate::mesh::PartMesh::empty()]
                    } else {
                        all
                    };
                    let placements: Vec<Placement> = if a.placed.is_empty() {
                        vec![Placement::at(0, [0.0; 3])]
                    } else {
                        a.placed
                            .iter()
                            .map(|(m, rows)| Placement {
                                part: *m as u32,
                                rows: *rows,
                                tint: crate::fg::PART_TINT,
                            })
                            .collect()
                    };
                    let mut scene = Scene::new(&part_info(&parts), placements);
                    scene.set_explode(0.0);
                    scene.set_part_boxes(a.boxes.clone());
                    if let Some(v) = &self.view {
                        self.fg_keep_camera = Some(v.nav.camera);
                    }
                    // the view's renderer takes them when the view is made again (no pipelines
                    // made in a frame); one made only if there is no view to take
                    self.fg_view = None;
                    self.fg_restage = Some(Restage {
                        file: s.path.clone(),
                        name: name_of(s.path.as_deref().unwrap_or("part.fg")),
                        scene,
                        parts,
                        lineage,
                    });
                }
            }
            if let Some((renderer, scene)) = b
                .view
                .map(|v| crate::fg::view_on(v, &self.device, &self.queue, &self.adapter))
            {
                if let Some(v) = &self.view
                    && b.asm.is_some()
                {
                    self.fg_keep_camera = Some(v.nav.camera);
                }
                self.fg_restage = None;
                self.fg_view = Some(Loaded {
                    file: s.path.clone(),
                    name: name_of(s.path.as_deref().unwrap_or("part.fg")),
                    empty: b.measure.is_none(),
                    scene,
                    renderer,
                });
            }
            if let Some(p) = &mut self.shell.fg {
                p.sheets = b
                    .sheets
                    .iter()
                    .map(|s| crate::shell::fg::SheetRow {
                        id: s.id.clone(),
                        bends: s.bends,
                        refused: s.dxf.as_ref().err().cloned(),
                        facts: s.facts.clone(),
                        lists: s.lists.clone(),
                    })
                    .collect();
            }
            self.shell.sheet.flats = b.sheets.iter().filter_map(|s| s.view.clone()).collect();
            self.fg_sheets = b.sheets;
            if b.inspect.is_some() {
                inspect = b.inspect;
            }
            let (rows, walls): (Vec<_>, Vec<_>) = b.thermos.into_iter().unzip();
            if let Some(p) = &mut self.shell.fg {
                p.thermos = rows;
                if let Some(c) = b.campaths {
                    p.campaths = c;
                }
                if let Some(l) = b.looks {
                    p.looks = l;
                }
                if let Some(l) = b.lights {
                    p.lights = l;
                }
            }
            // the last forming's meshes and maps let go off the window's thread: freeing them
            // here held up a frame (a fifth of a second on the cup)
            let old = std::mem::replace(&mut self.fg_walls, walls);
            if !old.is_empty() {
                crate::plat::spawn("fg-walls-free", move || drop(old));
            }
            if let Some(a) = b.anchors {
                if let Some(p) = &mut self.shell.fg {
                    p.sketches = a.sketches.clone();
                }
                self.shell.sheet.edges = a.sheet_edges.iter().map(|e| e.0.clone()).collect();
                let old = self.fg_anchors.replace(a.clone());
                // the first body before this one: what's selected is of it
                if let Some(old) = old {
                    renamed = Some((renamed.map_or(old, |r: (Arc<crate::fg::AnchorView>, _)| r.0), a));
                }
            }
            if let Some(d) = &b.delta
                && let Some(v) = &mut self.view
            {
                let part = v.scene.placements[0].part;
                v.renderer.live_apply(part, d);
                if !flat_shown {
                    v.renderer.live_show(true);
                    v.scene.set_part(part, d.center, d.radius, vec![d.chord]);
                    v.dirty = true;
                }
            }
            if let Some(d) = b.decals {
                // set on the view, which draws again: the mesh may be the one shown
                decals_new |= d.key != self.fg_decals.key;
                self.fg_decals = d;
            }
            if let Some(m) = b.mesh {
                self.fg_folded = Some(m);
                self.fg_flat = b.flat;
                changed = true;
            }
        }
        if let Some((old, new)) = renamed
            && self.fg_asm.is_none()
        {
            self.reselect(&old, &new);
        }
        self.inspect_built(inspect);
        if let Some(p) = posed {
            asm_moved |= self.asm_posed(&p);
        }
        if changed {
            self.fg_show();
        } else if decals_new {
            self.fg_decals_apply();
        }
        self.fg_text();
        // the view takes its size from the layout
        if self.shell.view_rect.area() > 0.0
            && let Some(r) = self.fg_restage.take()
        {
            let renderer = match self.view.take() {
                Some(v) => {
                    let mut renderer = v.renderer;
                    renderer.restage(&r.parts, &r.scene, r.lineage);
                    renderer
                }
                None => {
                    let mut renderer = Renderer::new(
                        self.device.clone(),
                        self.queue.clone(),
                        self.adapter.clone(),
                        render::OFFSCREEN,
                        (16, 16),
                        &r.parts,
                        &r.scene,
                    );
                    renderer.set_lineage(r.lineage);
                    renderer
                }
            };
            self.fg_view = Some(Loaded {
                file: r.file,
                name: r.name,
                empty: false,
                scene: r.scene,
                renderer,
            });
        }
        if self.shell.view_rect.area() > 0.0
            && let Some(l) = self.fg_view.take()
        {
            let status = std::mem::take(&mut self.shell.status);
            self.show_loaded(l);
            self.shell.status = status;
            if let (Some(c), Some(v)) = (self.fg_keep_camera.take(), &mut self.view) {
                v.nav.camera = c;
            }
            asm_moved = true;
        }
        if asm_moved {
            self.asm_show();
        }
    }

    /// A part rebuilt: what's selected (in the view, and Measure's picks) is of the body before,
    /// its faces and edges numbered as that one's were. Each is found again by its Forge name in
    /// the new body, or dropped: never taken for whatever face now has its old number.
    fn reselect(&mut self, old: &crate::fg::AnchorView, new: &crate::fg::AnchorView) {
        let again = |e: Entity| crate::fg::same_entity(e, old, new);
        if let Some(v) = &mut self.view {
            let before = v.nav.selected.clone();
            v.nav.selected = before
                .iter()
                .filter_map(|&(pl, e)| again(e).map(|e| (pl, e)))
                .collect();
            v.nav.last_click = v.nav.last_click.and_then(|(pl, e)| again(e).map(|e| (pl, e)));
            if v.nav.selected != before {
                v.dirty = true;
            }
        }
        if let Some(m) = &mut self.shell.inspect.measure {
            use crate::shell::inspect::MPick;
            let before = m.picks.len();
            m.picks = std::mem::take(&mut m.picks)
                .into_iter()
                .filter_map(|p| match p {
                    MPick::Ent(pl, e) => again(e).map(|e| MPick::Ent(pl, e)),
                    p => Some(p),
                })
                .collect();
            if m.picks.len() != before {
                m.names.truncate(m.picks.len());
            }
            m.hover = None;
        }
    }

    /// What the Forge browser and dialogs ask: typed ops, through forge-lang; saving.
    fn apply_fg(&mut self) {
        self.thermo_host();
        let acts = self
            .shell
            .fg
            .as_mut()
            .map(|p| std::mem::take(&mut p.out))
            .unwrap_or_default();
        for a in acts {
            match a {
                crate::shell::fg::FgAct::Apply(op) => {
                    let _ = self.fg_apply(op);
                }
                crate::shell::fg::FgAct::Save => self.fg_save(),
                crate::shell::fg::FgAct::Release(reason) => {
                    if let Some(s) = &mut self.fg
                        && s.release(&reason)
                    {
                        self.shell.status = "Release asked for: the server builds and signs it".into();
                        self.sync_note_at = Some(crate::plat::Instant::now());
                    }
                }
                crate::shell::fg::FgAct::DismissRefused(id) => {
                    if let Some(s) = &mut self.fg {
                        s.dismiss_refused(id);
                    }
                }
                // after the rest, which are this document's
                crate::shell::fg::FgAct::OpenFile(path) => {
                    // a hosted part shared as geometry only is not opened (nor its source shown)
                    if self.fg.as_ref().is_some_and(|s| s.is_restricted(&path)) {
                        self.shell.status = crate::shell::fgasm::restricted_why(&path);
                        self.sync_note_at = Some(crate::plat::Instant::now());
                    } else {
                        self.shell.open_paths.push(path)
                    }
                }
                crate::shell::fg::FgAct::Tool(op) => {
                    if self.fg_apply(op).is_ok()
                        && let Some(p) = &mut self.shell.fg
                        && let Some(t) = p.tool.take()
                        && t.again
                    {
                        self.fg_open_tool(t.kind);
                    }
                }
                crate::shell::fg::FgAct::Refuse(e) => self.fg_refuse(e),
                crate::shell::fg::FgAct::AsmShow => self.asm_show(),
                crate::shell::fg::FgAct::Locate(c, r) => {
                    if let Some(v) = &mut self.view {
                        v.nav.fit_sphere(c.map(|x| x as f32), r as f32);
                        v.mark_dirty();
                    }
                }
                crate::shell::fg::FgAct::AsmCheck => {
                    if let Some(s) = &mut self.fg {
                        s.check_overlap();
                    }
                }
                crate::shell::fg::FgAct::AsmAnchors(file) => self.asm_anchors(file),
                crate::shell::fg::FgAct::AsmLocate => self.asm_locate(),
                crate::shell::fg::FgAct::AsmZoom(k) => self.asm_zoom(k),
                a @ (crate::shell::fg::FgAct::AsmOps(_)
                | crate::shell::fg::FgAct::Ops(_)
                | crate::shell::fg::FgAct::AsmPreview(_)
                | crate::shell::fg::FgAct::AsmPlace { .. }
                | crate::shell::fg::FgAct::AsmBrowse
                | crate::shell::fg::FgAct::AsmStandardPart
                | crate::shell::fg::FgAct::AsmPattern { .. }
                | crate::shell::fg::FgAct::AsmApplyMoves
                | crate::shell::fg::FgAct::AsmMirror { .. }
                | crate::shell::fg::FgAct::AsmSnaps(_)) => self.asm_act(a),
                crate::shell::fg::FgAct::EditSketch(id) => self.fg_edit_sketch(&id),
                crate::shell::fg::FgAct::EditFeature(id) => self.fg_edit_feature(&id),
                crate::shell::fg::FgAct::DimPreview(ops) => {
                    if let Some(s) = &mut self.fg {
                        s.preview(Some(&ops));
                    }
                }
                crate::shell::fg::FgAct::DimCancel => {
                    if let Some(s) = &mut self.fg
                        && s.previewing
                    {
                        s.preview(None);
                    }
                }
                crate::shell::fg::FgAct::DimCommit(ops) => {
                    let Some(s) = &mut self.fg else { continue };
                    let label = ops.last().map(crate::shell::fg::op_label).unwrap_or_default();
                    self.shell.status = match s.apply_all(ops) {
                        Ok(()) => label,
                        Err(e) => {
                            if s.previewing {
                                s.preview(None);
                            }
                            format!("{label} refused: {}", e.text())
                        }
                    };
                    self.fg_text();
                }
                crate::shell::fg::FgAct::Rollback(at) => {
                    let Some(s) = &mut self.fg else { continue };
                    s.set_until(at.clone());
                    self.shell.status = match &at {
                        Some(id) => format!("Rolled back to {id}: what follows is not built"),
                        None => "End of Part at the end".into(),
                    };
                    if let Some(p) = &mut self.shell.fg {
                        p.rollback = at;
                    }
                }
                crate::shell::fg::FgAct::Refactor(r) => {
                    let Some(s) = &mut self.fg else { continue };
                    self.shell.status = match s.refactor(&r) {
                        Ok(files) if files.is_empty() => "Done: one undo step".into(),
                        Ok(files) => format!("Wrote {}", files.join(", ")),
                        Err(e) => e.text(),
                    };
                }
            }
        }
    }

    /// Applies a typed op to the Forge part, as the browser does: refused with its typed error, or
    /// applied and rebuilt.
    pub fn fg_apply(&mut self, op: forge_lang::error::Op) -> Result<(), String> {
        let Some(s) = &mut self.fg else {
            return Err("no Forge part open".into());
        };
        let label = crate::shell::fg::op_label(&op);
        let got = s.apply(op);
        let p = self.shell.fg.as_mut();
        match got {
            Ok(reach) => {
                self.shell.status = match reach {
                    Some(r) => format!(
                        "{label}: {} value{} in {}{}",
                        r.values,
                        if r.values == 1 { "" } else { "s" },
                        r.features.join(", "),
                        if r.structural {
                            " (structural: re-runs)"
                        } else {
                            ""
                        }
                    ),
                    None => label,
                };
                if let Some(p) = p {
                    p.refused = None;
                    p.said = Some((self.shell.status.clone(), None));
                }
                self.fg_text();
                // the build this edit asked for: its number, now it's sent
                let seq = self.fg.as_ref().map(|s| s.seq);
                if let Some((_, at)) = self.shell.fg.as_mut().and_then(|p| p.said.as_mut()) {
                    *at = seq;
                }
                Ok(())
            }
            Err(e) => {
                // typed for the agent and the tests; in words for a person (no error code)
                let why = format!("{}: {}", e.kind(), e.text());
                if let Some(p) = p {
                    p.refused = Some(why.clone());
                }
                self.shell.status = format!("{label} refused: {}", e.text());
                Err(why)
            }
        }
    }

    /// An assembly's placements as the panel wants them: hidden ones out of sight, the chosen
    /// and the highlighted tinted.
    pub fn asm_show(&mut self) {
        let (Some((occ, placed)), Some(a)) =
            (&self.fg_asm, self.shell.fg.as_ref().and_then(|p| p.asm.as_ref()))
        else {
            return;
        };
        const NOWHERE: crate::scene::Rows = [[0.0; 4]; 3];
        let target = match &mut self.view {
            Some(v) => Some((&mut v.scene, &mut v.renderer, &mut v.dirty)),
            None => None,
        };
        let Some((scene, renderer, dirty)) = target else {
            return;
        };
        if scene.placements.len() != placed.len() {
            return;
        }
        let (shown, picked) = (a.shown_mask(), a.picked_mask());
        let pastel = self.shell.view.pastel;
        let flagged = !a.highlight.is_empty();
        // the two parts the relationship under the pointer ties
        let tied: Vec<usize> = a.hover_link.map(|l| a.tied(l)).unwrap_or_default();
        for (i, o) in occ.iter().enumerate() {
            // a thermoformed occurrence's mould: tooling, with it only when its row's eye says
            if let Some(m) = o.tooling {
                let on = shown.get(i).copied().unwrap_or(true) && a.tooling.contains(&o.path);
                let rows = if on { placed[m].1 } else { NOWHERE };
                if scene.rows_of(m) != rows {
                    scene.set_rows(m, &rows);
                }
                scene.placements[m].tint = crate::fg::TOOL_TINT;
            }
            let Some(k) = o.placement else { continue };
            let top = o.path.split('.').next().unwrap_or(&o.path);
            let rows = if !shown.get(i).copied().unwrap_or(true) {
                NOWHERE
            } else if let Some(m) = a.moved.get(top) {
                gui_asm::moved_rows(m, &placed[k].1)
            } else {
                placed[k].1
            };
            if scene.rows_of(k) != rows {
                scene.set_rows(k, &rows);
            }
            scene.placements[k].tint = if picked.get(i).copied().unwrap_or(false) {
                crate::fg::PICKED_TINT
            } else if tied.contains(&i) {
                crate::shell::asmglyph::TIED_TINT
            } else if flagged && a.flagged(&o.path) {
                crate::fg::CLASH_TINT
            } else if a.dimmed(i) {
                crate::shell::asmglyph::DIM_TINT
            } else {
                crate::palette::part_colour(&o.file, pastel)
            };
        }
        // the harnesses' wires and sleeves: their eyes, each wire its colour, the selected rows lit
        let lit = a.harness_lit();
        for &(h, piece, m) in &a.harness_placed {
            let Some(ho) = a.harnesses.get(h) else { continue };
            let (shown, tint) = match piece {
                crate::fg::HarnessPiece::Wire(w) => {
                    let wo = &ho.wires[w];
                    let c = forge_lang::harness::rgb(&wo.colour, &wo.name);
                    (true, [c[0], c[1], c[2], 0.0])
                }
                crate::fg::HarnessPiece::Sleeve(sg) => (
                    !a.sleeve_hidden(&ho.id, &ho.segments[sg].name),
                    crate::fg::HARNESS_TINT,
                ),
                crate::fg::HarnessPiece::Stripe(w, k) => {
                    let wo = &ho.wires[w];
                    let codes = forge_lang::harness::colour_codes(&wo.colour);
                    let c = forge_lang::harness::rgb(codes.get(k + 1).map_or("", |s| s.as_str()), &wo.name);
                    (true, [c[0], c[1], c[2], 0.0])
                }
                crate::fg::HarnessPiece::Ties => (true, crate::fg::TIE_TINT),
                crate::fg::HarnessPiece::Clips => (true, crate::fg::CLIP_TINT),
            };
            let rows = if a.harness_hidden.contains(&ho.id) || !shown {
                NOWHERE
            } else {
                placed[m].1
            };
            if scene.rows_of(m) != rows {
                scene.set_rows(m, &rows);
            }
            let lit_piece = match piece {
                crate::fg::HarnessPiece::Stripe(w, _) => crate::fg::HarnessPiece::Wire(w),
                p => p,
            };
            scene.placements[m].tint = if lit.contains(&(h, lit_piece)) {
                crate::fg::PICKED_TINT
            } else {
                tint
            };
        }
        renderer.set_tints(scene);
        *dirty = true;
    }

    /// A part file's anchors, found on a thread: the instance chosen shows them.
    /// Each interference's place and faces, by the query the CLI and the agent ask.
    fn asm_locate(&mut self) {
        let Some(s) = &self.fg else { return };
        let (src, path) = (s.src.clone(), s.path.clone());
        let dir = path
            .as_deref()
            .and_then(|p| std::path::Path::new(p).parent().map(|d| d.to_path_buf()));
        let data = self.inspector.data.clone();
        let (send, recv) = channel();
        self.fg_asm_located = Some(recv);
        let waker = self.waker.clone();
        crate::plat::spawn("forge-job", move || {
            let _ = send.send(locate(&src, dir, data.as_deref()));
            waker();
        });
    }

    /// The view fitted round located clash `k`, its faces marked: each part's in its colour.
    fn asm_zoom(&mut self, k: usize) {
        let Some(Some(Ok(found))) = self
            .shell
            .fg
            .as_ref()
            .and_then(|p| p.asm.as_ref())
            .and_then(|a| a.located.clone())
        else {
            return;
        };
        let Some(c) = found.get(k) else { return };
        self.fg_located_marks = c
            .marks
            .iter()
            .map(|&(placement, f, second)| Mark {
                placement,
                entity: Entity::Face(f),
                selected: true,
                second,
                warn: false,
            })
            .collect();
        let centre = c.centre.map(|x| x as f32);
        self.fg_located_box = Some((c.lo.map(|x| x as f32), c.hi.map(|x| x as f32)));
        let r = (0..3)
            .map(|i| (c.hi[i] - c.lo[i]) * (c.hi[i] - c.lo[i]))
            .sum::<f64>()
            .sqrt() as f32
            / 2.0;
        if let Some(v) = &mut self.view {
            // looking across the clash's thinnest way, from the side of the model it is on
            let k = (0..3)
                .min_by(|&i, &j| (c.hi[i] - c.lo[i]).total_cmp(&(c.hi[j] - c.lo[j])))
                .unwrap_or(2);
            let (mid, _) = v.scene.bounds();
            // a three-quarter view from that side, the clash's box drawn through the parts
            let mut side = [1i8, -1, 1];
            side[k] = if (c.centre[k] as f32) < mid[k] { -1 } else { 1 };
            v.nav.camera = crate::nav::region_view_as(v.nav.camera, side, &v.nav.orient);
            v.nav.fit_sphere(centre, (r * 1.3).max(2.0));
            v.mark_dirty();
        }
    }

    fn asm_anchors(&mut self, file: String) {
        let dir = self
            .fg
            .as_ref()
            .and_then(|s| s.path.as_deref())
            .and_then(|p| std::path::Path::new(p).parent().map(|d| d.to_path_buf()));
        let (send, recv) = channel();
        self.fg_asm_anchors = Some(recv);
        let waker = self.waker.clone();
        crate::plat::spawn("forge-job", move || {
            let path = dir
                .as_ref()
                .map(|d| d.join(&file))
                .filter(|p| forge_dirs::fs::exists(p))
                .unwrap_or_else(|| std::path::PathBuf::from(&file));
            let got = forge_dirs::fs::read_to_string(&path)
                .map_err(|e| format!("{}: {e}", path.display()))
                .map(|text| {
                    let opts = forge_lang::Options {
                        anchors: true,
                        dir: path.parent().map(|d| d.to_path_buf()),
                        ..forge_lang::Options::default()
                    };
                    let (run, _) = forge_lang::run(&text, opts, Default::default());
                    let mut out: Vec<String> = vec![];
                    if let Some(a) = &run.anchors {
                        let mut faces: Vec<String> = a.faces.values().cloned().collect();
                        faces.sort();
                        faces.dedup();
                        out.extend(faces);
                        for s in &a.sketches {
                            out.extend(s.points.iter().cloned());
                            out.extend(s.lines.iter().cloned());
                            out.extend(s.closed.iter().cloned());
                        }
                    }
                    out
                });
            let _ = send.send((file, got));
            waker();
        });
    }

    /// What the open tool would make, built and shown; nothing once it's closed or can't be
    /// written yet.
    fn fg_preview(&mut self) {
        let want = self
            .shell
            .fg
            .as_ref()
            .and_then(|p| p.tool.as_ref())
            .and_then(|t| t.text().ok());
        let Some(s) = &mut self.fg else { return };
        let Some(text) = want else {
            // only a preview this made is this one's to end: an assembly's dialogs have their own
            if self.fg_previewed.take().is_some() && s.previewing {
                s.preview(None);
            }
            if let Some(t) = self.shell.fg.as_mut().and_then(|p| p.tool.as_mut()) {
                t.note = None;
            }
            return;
        };
        if self.fg_previewed.as_deref() == Some(text.as_str()) {
            // what it made fails in the kernel: the part as it was back, to pick on, and why
            let built = s.previewing && s.done == s.seq;
            if built
                && let Some(p) = &mut self.shell.fg
                && let Some(t) = &mut p.tool
                && let Some(i) = p.issues.iter().find(|i| {
                    i.severity == crate::shell::fg::Severity::Error
                        // its own statement, or one it writes after it (a tapped hole's thread)
                        && i.feature.as_deref().is_some_and(|f| {
                            f == t.name || f.strip_prefix(t.name.as_str()).is_some_and(|r| r.starts_with('_'))
                        })
                })
            {
                // a rib finds its side by itself: refused on the one it started on, the other
                // is tried once for its path before it's said
                let path = t.slots.first().map(|x| x.picks.join(", ")).unwrap_or_default();
                if t.kind == "rib" && t.side_tried.as_deref() != Some(path.as_str()) {
                    t.side_tried = Some(path);
                    if let Some(f) = t.flags.iter_mut().find(|f| f.0 == "flip") {
                        f.1 = !f.1;
                    }
                    return;
                }
                t.note = Some(format!("{}: {}", i.kind, i.text));
                s.preview(None);
            }
            return;
        }
        let op = match self.shell.fg.as_ref().and_then(|p| p.tool.as_ref()) {
            Some(t) => t.op(text.clone()),
            None => return,
        };
        // what wouldn't check is said, and the part shown as it is
        let ops = [op];
        let note = match forge_lang::edit::apply_all_checked(&s.src, &ops) {
            Ok(_) => {
                s.preview(Some(&ops));
                None
            }
            Err(e) => {
                s.preview(None);
                Some(e.text())
            }
        };
        if let Some(t) = self.shell.fg.as_mut().and_then(|p| p.tool.as_mut()) {
            t.note = note;
        }
        self.fg_previewed = Some(text);
        self.fg_text();
    }

    /// A tool's form for a ribbon kind; one with no Forge form is refused, typed.
    pub fn fg_open_tool(&mut self, kind: &'static str) {
        let Some(p) = &mut self.shell.fg else { return };
        // the names the text has now: the browser's rows are the last build's, which an undo
        // or an edit not yet built is ahead of
        let src = self.fg.as_ref().map(|s| s.src.as_str());
        let taken = match src.map(forge_lang::syntax::parse) {
            Some(Ok(prog)) => {
                let mut t = Vec::new();
                statement_names(&prog, &mut t);
                t
            }
            _ => {
                let mut t = crate::shell::fg::statements(&p.feats);
                t.extend(
                    p.params
                        .iter()
                        .filter_map(|x| x.key.owner.first().map(|s| s.name.clone())),
                );
                t
            }
        };
        let dir = self
            .fg
            .as_ref()
            .and_then(|s| s.path.as_deref())
            .and_then(|f| std::path::Path::new(f).parent().map(|d| d.to_path_buf()));
        match crate::shell::fgtool::FgTool::new(kind, &taken) {
            Some(mut t) => {
                crate::shell::fgdialog::offer_lists(&mut t, dir.as_deref());
                t.set_units(self.shell.units);
                p.tool = Some(t);
                p.refused = None;
                self.shell.status = format!("{}: pick what it takes", crate::shell::panel::kind_word(kind));
            }
            None => self.fg_refuse(crate::shell::fgtool::ToolError::NoForgeForm {
                tool: kind,
                why: "no Forge form in the app yet".into(),
            }),
        }
    }

    /// A browser row's Edit Feature: a sheet metal feature's dialog, or the tool's that writes
    /// its kind, filled from its statement; what no dialog can hold is refused in the status bar.
    pub fn fg_edit_feature(&mut self, id: &str) {
        let Some(p) = &mut self.shell.fg else { return };
        // an occurrence of a component of this file: its args, not the definition
        if let Some(e) = crate::shell::occedit::OccEdit::open(&p.source, id) {
            self.shell.status = format!("Edit Occurrence {id}: {}", e.call());
            p.occ_edit = Some(e);
            return;
        }
        // a weldment's members statement or one member: its own editor (section, corners, cut,
        // end treatments)
        if let Some(w) = crate::shell::weld_ui::WeldEdit::open(&p.feats, id) {
            if p.tool.is_some() {
                self.shell.status = "Finish or cancel the dialog that's open first".into();
                return;
            }
            self.shell.status = format!(
                "Edit Structural Members {}",
                w.member_id().unwrap_or(w.frame.clone())
            );
            p.weld_edit = Some(w);
            return;
        }
        let Some(kind) = p.feats.iter().find(|f| f.id == id).map(|f| f.kind.clone()) else {
            return;
        };
        if kind == "sketch" {
            self.fg_edit_sketch(id);
            return;
        }
        if kind == "sketch3d" {
            self.shell.status = format!(
                "{id} is a 3D sketch: its rows are changed in the part's .fg text (or by the agent); 3D Sketch draws a new one"
            );
            return;
        }
        // a camera path is played and recorded in Capture: its settings, the path chosen
        // a document's lights are set in Render Studio's Lighting, its looks in its Looks
        if kind == "lights" || kind == "look" {
            if kind == "look" {
                self.shell.studio.look_sel = Some(id.to_string());
            }
            self.shell.out.push(crate::shell::Action::EnterEnv(
                crate::shell::env::EnvId::RenderStudio,
            ));
            return;
        }
        if kind == "camera_path" {
            let c = &mut self.shell.capture;
            (c.settings_open, c.strip, c.preview_t, c.preview_seek) = (true, true, 0.0, true);
            c.path = Some(id.to_string());
            return;
        }
        if crate::shell::sheet::is_sheet_kind(&kind) {
            self.shell.sheet.edit_req = Some(id.into());
            return;
        }
        if p.tool.is_some() {
            self.shell.status = "Finish or cancel the dialog that's open first".into();
            return;
        }
        let dir = self
            .fg
            .as_ref()
            .and_then(|s| s.path.as_deref())
            .and_then(|f| std::path::Path::new(f).parent().map(|d| d.to_path_buf()));
        match crate::shell::fgtool::FgTool::edit(id, &p.source) {
            Ok(mut t) => {
                crate::shell::fgdialog::offer_lists(&mut t, dir.as_deref());
                t.set_units(self.shell.units);
                self.shell.status = format!("Edit {}: {}", crate::shell::fgdialog::title(t.kind), t.prompt());
                p.tool = Some(t);
                p.refused = None;
            }
            Err(e) => self.fg_refuse(e),
        }
    }

    /// Something asked of a Forge part that can't be: said in the status bar.
    pub fn fg_refuse(&mut self, e: crate::shell::fgtool::ToolError) {
        let why = format!("{}: {}", e.kind(), e.text());
        if let Some(p) = &mut self.shell.fg {
            p.refused = Some(why);
        }
        self.shell.status = e.text();
    }

    /// Clicks on the part with Project Geometry on: each edge or face picked (a click's one, or all
    /// a window took) becomes a `project` row, by the anchor Forge names it by.
    fn sketch_project_picks(&mut self) {
        let Some(v) = &mut self.view else { return };
        if v.nav.clicks == v.clicks && v.nav.selected == v.clicked {
            return;
        }
        v.clicks = v.nav.clicks;
        let picked: Vec<Entity> = v.nav.selected.iter().map(|x| x.1).collect();
        v.nav.selected.clear();
        v.clicked.clear();
        v.dirty = true;
        if picked.is_empty() {
            return;
        }
        let body = self
            .inspector
            .data
            .as_ref()
            .and_then(|d| d.bodies.first().cloned());
        let got =
            crate::shell::sketching::project_picks(self.fg_anchors.as_deref(), body.as_deref(), &picked);
        if let Some(m) = &mut self.shell.sketch
            && !m.project(got)
            && let Some(e) = &m.error
        {
            self.shell.status = e.clone();
        }
    }

    /// A click in the view on a Forge part: what Forge names it, for the tool waiting, the sketch
    /// being started, or just shown.
    fn fg_picks(&mut self, under: Option<crate::origin::Item>) {
        use crate::origin::Item;
        use crate::shell::fgtool::{SlotKind as K, ToolError};
        if self.fg_asm.is_some() {
            self.asm_drag_frame();
        }
        if self.fg_asm.is_some() && self.asm_tools_frame() {
            return;
        }
        // a sketch goes on a planar face: a click that caught one of its edges or corners (a slot's
        // rim, an emboss's letters) means the planar face it was on, the one turned to the eye
        if self.shell.sketch_pick
            && self.fg_asm.is_none()
            && let Some(v) = &self.view
            && v.nav.clicks != v.clicks
            && let Some(&(pl, e)) = v.nav.selected.last()
            && !matches!(e, Entity::Face(_))
            && let Some(a) = self.fg_anchors.as_deref()
            && let Some(f) = self.face_at(pl, e, v.nav.last_click_at, |f| {
                a.faces
                    .get(f as usize)
                    .and_then(|n| n.as_ref())
                    .is_some_and(|n| a.planes.contains_key(&format!("{n}.plane")))
            })
            && let Some(v) = &mut self.view
            && let Some(s) = v.nav.selected.last_mut()
        {
            s.1 = f;
        }
        // the weldment item a new click is on (a member, an end cap..), by the face it hit or
        // the face nearest it of the edge it hit: a double click on one opens its editor
        let weld_hit = if self.view.as_ref().is_some_and(|v| v.nav.clicks != v.clicks) {
            self.weld_item_clicked()
        } else {
            None
        };
        let Some(v) = &mut self.view else { return };
        if v.nav.clicks == v.clicks {
            return;
        }
        v.clicks = v.nav.clicks;
        // a 3D Model tool waiting, in the posed view: a pick on this document's own bodies is
        // named as the model names it
        let waiting = self.shell.sketch_pick || self.shell.fg.as_ref().is_some_and(|p| p.tool.is_some());
        let mut posed: Option<Result<String, ToolError>> = None;
        if let Some((occ, _)) = &self.fg_asm
            && waiting
            && let Some(&(pl, e)) = v.nav.selected.last()
        {
            posed = Some(posed_name(
                occ,
                self.inspector.data.as_deref(),
                self.fg_anchors.as_deref(),
                pl as usize,
                e,
            ));
        }
        // an assembly: a click chooses the occurrence under it
        if let Some((occ, _)) = &self.fg_asm
            && posed.is_none()
        {
            let at = v.nav.selected.last().map(|x| x.0 as usize);
            let k = at.and_then(|p| occ.iter().position(|o| o.placement == Some(p)));
            v.nav.selected.clear();
            v.clicked.clear();
            if let Some(a) = self.shell.fg.as_mut().and_then(|p| p.asm.as_mut()) {
                a.reveal_occ(k);
                a.anchors = None;
            }
            self.asm_show();
            return;
        }
        let ent = v.nav.selected.last().map(|x| x.1);
        let a = self.fg_anchors.clone();
        let named = |list: Option<&Vec<Option<String>>>, k: u32, what: &'static str| {
            list.and_then(|l| l.get(k as usize).cloned().flatten())
                .ok_or(ToolError::NoStableName { what })
        };
        let origin = under.and_then(|i| match i {
            Item::XyPlane => Some(("origin plane", "xy")),
            Item::XzPlane => Some(("origin plane", "xz")),
            Item::YzPlane => Some(("origin plane", "yz")),
            Item::XAxis => Some(("origin axis", "X")),
            Item::YAxis => Some(("origin axis", "Y")),
            Item::ZAxis => Some(("origin axis", "Z")),
            Item::Center => None,
        });
        let was_posed = posed.is_some();
        let (what, text, edge): (&'static str, Result<String, ToolError>, Option<u32>) = match (ent, posed) {
            // the posed view's pick, named through the model (its edges' indices are the model's
            // no more: no sheet edge by index)
            // not this document's to change, whatever was under the pointer
            (_, Some(Err(e @ ToolError::NotOwnModel { .. }))) => ("face", Err(e), None),
            (Some(Entity::Edge(_)), Some(t)) => ("edge", t, None),
            (Some(_), Some(t)) => ("face", t, None),
            (ent, _) => match ent {
                Some(Entity::Face(f)) => ("face", named(a.as_ref().map(|a| &a.faces), f, "face"), None),
                Some(Entity::Edge(e)) => ("edge", named(a.as_ref().map(|a| &a.edges), e, "edge"), Some(e)),
                Some(Entity::Vertex(_)) => ("vertex", Err(ToolError::NoStableName { what: "vertex" }), None),
                None => match origin {
                    Some((w, o)) => (w, Ok(o.to_string()), None),
                    None => return,
                },
            },
        };
        if self.shell.sketch_pick {
            match (what, &text) {
                ("face" | "origin plane", Ok(t)) => {
                    let frame = if what == "origin plane" {
                        match forge_lang::builtins::constant(t) {
                            Some(forge_lang::eval::Value::Plane(p)) => Some(p.frame),
                            _ => None,
                        }
                    } else {
                        a.as_ref()
                            .and_then(|a| a.planes.get(&format!("{t}.plane")).copied())
                    };
                    match frame {
                        Some(plane) => {
                            let mut m = SketchMode::new(SketchFor::New, t.clone(), plane, Vec::new());
                            m.units = "mm";
                            self.shell.sketch = Some(m);
                            self.shell.sketch_pick = false;
                            self.shell.tab = 1;
                            self.shell.status.clear();
                            v.nav.selected.clear();
                            v.clicked.clear();
                            look_at(v, plane);
                        }
                        None => self.shell.status = format!("{t} is not a plane to sketch on"),
                    }
                }
                (_, Err(e)) => self.shell.status = e.text(),
                _ => {
                    self.shell.status =
                        format!("a sketch goes on a planar face or an origin plane, not a {what}")
                }
            }
            return;
        }
        if let Some(d) = &mut self.shell.sheet.dlg {
            let sheet_edge = edge.and_then(|k| {
                a.as_ref()?
                    .sheet_edges
                    .iter()
                    .find(|s| s.1.contains(&(k as usize)))
                    .map(|s| s.0.clone())
            });
            let got = match (sheet_edge, &text) {
                (Some(e), _) => d.pick_for_slot("sheet edge", &e),
                (None, Ok(t)) => d.pick_for_slot(what, t),
                (None, Err(e)) => Err(e.text()),
            };
            d.take(got);
            v.nav.selected.clear();
            v.clicked.clear();
            v.dirty = true;
            return;
        }
        // an op dialog of the Manufacture workspace takes the pick as its geometry
        if let Some(w) = &mut self.shell.cam
            && w.op_dlg.is_some()
        {
            // an edge of the part joins the op's chain, by its handle (as `query` lists it)
            let handle = edge.and_then(|k| {
                let body = self.inspector.data.as_ref()?.bodies.first()?.clone();
                let e = forge_agent::select::Ent::Edge(forge_topo::EdgeId(k));
                forge_agent::select::handles(&body)
                    .get(&forge_agent::select::name(&body, e))
                    .cloned()
            });
            self.shell.status = match (&handle, &text) {
                (Some(h), _) => w.pick_edge(h),
                _ => match &text {
                    Ok(t) => w.pick(t),
                    Err(e) => e.text(),
                },
            };
            v.nav.selected.clear();
            v.clicked.clear();
            v.dirty = true;
            return;
        }
        // more than one picked (posed views aside): each named, for the Agent tab
        let all: Vec<String> = if !was_posed && v.nav.selected.len() > 1 {
            let mut names: Vec<String> = Vec::new();
            for &(_, e) in &v.nav.selected {
                let n = match e {
                    Entity::Face(f) => named(a.as_ref().map(|a| &a.faces), f, "face").ok(),
                    Entity::Edge(k) => named(a.as_ref().map(|a| &a.edges), k, "edge").ok(),
                    _ => None,
                };
                if let Some(n) = n
                    && !names.contains(&n)
                {
                    names.push(n);
                }
            }
            names
        } else {
            Vec::new()
        };
        let Some(p) = &mut self.shell.fg else { return };
        p.picked_all = all;
        let Some(tool) = &mut p.tool else {
            self.shell.status = match &text {
                // in words, as the Agent tab's chip says it: "end face of extrude1"
                Ok(a) => format!("Picked: {}", crate::shell::agent::describe_lower(a)),
                Err(e) => format!("Picked: {}", e.text()),
            };
            p.picked = Some(text);
            // a double click on a weldment's member, end cap, corner plate or end trim opens its
            // editor, as a double click on its row in the browser does
            let now = self.ctx.input(|i| i.time);
            let double = matches!((&self.view_click_last, &weld_hit), (Some((t0, n0)), Some(n)) if now - t0 < 0.5 && n0 == n);
            self.view_click_last = if double {
                None
            } else {
                weld_hit.clone().map(|n| (now, n))
            };
            if double && let Some(id) = weld_hit {
                self.fg_edit_feature(&id);
            }
            return;
        };
        let Some(slot) = tool.slots.get(tool.active) else {
            return;
        };
        let (label, kind) = (slot.label, slot.kind);
        let got = match (kind, what) {
            (K::Edges | K::Edge, "edge")
            | (K::Faces | K::Face, "face")
            | (K::Plane, "face" | "origin plane") => text,
            (K::Dir, "face") => text.map(|t| format!("{t}.normal")),
            (K::Axis, "face") => text.map(|t| format!("{t}.axis")),
            (K::EdgeOrFace, "edge" | "face") => text,
            // a revolve's axis: a cylinder's, a straight edge's line, or the origin's
            (K::RevAxis, "face") => text.map(|t| format!("{t}.axis")),
            (K::RevAxis, "edge") => match edge.map(|k| gui_fgmarks::straight(self.fg_folded.as_ref(), k)) {
                Some(true) => text.map(|t| format!("axis({t}.start, {t}.end)")),
                _ => Err(ToolError::WrongPick {
                    slot: label,
                    what: "curved edge",
                }),
            },
            (K::RevAxis, "origin axis") => text,
            (K::UpTo, "face" | "origin plane") => text,
            (K::TrimTo, "face" | "origin plane") => text,
            (K::SheetEdge, "edge") => {
                let k = edge.expect("an edge") as usize;
                a.as_ref()
                    .and_then(|a| {
                        a.sheet_edges
                            .iter()
                            .find(|s| s.1.contains(&k))
                            .map(|s| s.0.clone())
                    })
                    .ok_or(ToolError::NoStableName { what: "sheet edge" })
            }
            _ => Err(ToolError::WrongPick { slot: label, what }),
        };
        tool.take(got);
        v.nav.selected.clear();
        v.clicked.clear();
        v.dirty = true;
    }

    /// The weldment item (`fr[2]`, `foot`) the last click in the view was on: the feature whose
    /// faces hold the face it hit, or of an edge's faces the one nearest the click.
    fn weld_item_clicked(&self) -> Option<String> {
        let v = self.view.as_ref()?;
        let &(pl, e) = v.nav.selected.last()?;
        let Some(Entity::Face(f)) = self.face_at(pl, e, v.nav.last_click_at, |_| true) else {
            return None;
        };
        let a = self.fg_anchors.as_deref()?;
        let feats = &self.shell.fg.as_ref()?.feats;
        let mut on: Vec<&String> = a
            .role_faces
            .iter()
            .filter(|(k, faces)| k.ends_with(".faces") && faces.contains(&f))
            .map(|(k, _)| k)
            .collect();
        on.sort();
        on.into_iter()
            .find_map(|k| crate::shell::weld_ui::weld_item(feats, k))
    }

    /// A Forge sketch block opened in the Sketch tab: its rows on its own plane, the part kept in
    /// view. One the sketcher can't hold all of opens to be looked at, saying what.
    fn fg_edit_sketch(&mut self, id: &str) {
        let Some(s) = &self.fg else { return };
        let dir = s
            .path
            .as_ref()
            .and_then(|p| std::path::Path::new(p).parent().map(|d| d.to_path_buf()));
        let o = match crate::shell::fgsketch::open(&s.src, id, dir) {
            Ok(o) => o,
            Err(e) => return self.fg_refuse(e),
        };
        let plane = self
            .fg_anchors
            .as_ref()
            .and_then(|a| a.planes.get(&format!("{id}.plane")).copied())
            .or_else(|| {
                let p = self.shell.fg.as_ref()?;
                p.feats.iter().find(|f| f.id == id)?.frame
            });
        let Some(plane) = plane else {
            self.shell.status = format!("{id} has no plane yet: fix what the issues list says first");
            return;
        };
        let mut m = SketchMode::new(
            SketchFor::Forge(id.to_string()),
            id.to_string(),
            plane,
            o.rows.clone(),
        );
        m.units = "mm";
        m.set_params(o.params.clone());
        if !o.sources.is_empty() {
            m.take_sources(o.sources.clone());
        }
        self.shell.status = match &o.read_only {
            Some(why) => format!("{id} opens read-only: {why}"),
            None => format!("Editing {id}"),
        };
        self.fg_sketch = Some(o);
        self.shell.sketch = Some(m);
        self.shell.sketch_pick = false;
        self.shell.tab = 1;
        if let Some(v) = &mut self.view {
            v.nav.selected.clear();
            v.clicked.clear();
            look_at(v, plane);
        }
    }

    /// An edited Forge sketch put back in its place, one undo step; refused, the sketch stays
    /// open to be changed.
    fn fg_finish_edit(&mut self, m: SketchMode) {
        let Some(o) = self.fg_sketch.take() else { return };
        if let Some(why) = &o.read_only {
            self.shell.status = format!("{} is read-only here: {why}", o.id);
            return;
        }
        let got = o.write_back(&m.rows, m.kept()).map_err(|e| e.text());
        let got = got.and_then(|ops| {
            if ops.is_empty() {
                return Ok(());
            }
            let s = self.fg.as_mut().ok_or("no Forge part open")?;
            s.apply_all(ops).map_err(|e| {
                let fixes: Vec<String> = e.fixes().iter().map(crate::shell::fg::op_label).collect();
                let fix = if fixes.is_empty() {
                    String::new()
                } else {
                    format!(" (fix: {})", fixes.join(", "))
                };
                format!("{}{fix}", e.text())
            })
        });
        match got {
            Ok(()) => {
                self.shell.status = format!("Edited {}", o.id);
                self.fg_text();
                if let Some(kind) = self.fg_then.take() {
                    self.fg_open_tool(kind);
                    if let Some(t) = self.shell.fg.as_mut().and_then(|p| p.tool.as_mut()) {
                        t.take(Ok(o.id.clone()));
                    }
                }
            }
            Err(why) => {
                self.shell.status = format!("Edit {} refused: {why}", o.id);
                if let Some(p) = self.shell.fg.as_mut() {
                    p.refused = Some(why);
                }
                self.fg_sketch = Some(o);
                self.shell.sketch = Some(m);
                self.shell.tab = 1;
            }
        }
    }

    /// The sketch drawn on a Forge part, written as a Forge sketch block and added.
    fn fg_finish_sketch(&mut self) {
        let Some(m) = self.shell.sketch.take() else { return };
        self.shell.tab = 0;
        if matches!(m.edit, SketchFor::Forge(_)) {
            return self.fg_finish_edit(m);
        }
        if m.rows.is_empty() {
            return;
        }
        let taken = self
            .shell
            .fg
            .as_ref()
            .map(|p| crate::shell::fg::statements(&p.feats))
            .unwrap_or_default();
        let name = (1..)
            .map(|k| format!("sk{k}"))
            .find(|n| !taken.contains(n))
            .expect("a free name");
        match crate::shell::fgsketch::block(&name, &m.head, &m.rows) {
            Ok(text) => {
                let added = self
                    .fg_apply(forge_lang::error::Op::AddFeature { before: None, text })
                    .is_ok();
                // a tool waiting for this sketch takes it
                if added && let Some(kind) = self.fg_then.take() {
                    self.fg_open_tool(kind);
                    if let Some(t) = self.shell.fg.as_mut().and_then(|p| p.tool.as_mut()) {
                        t.take(Ok(name.clone()));
                    }
                }
                // text placed in the sketch goes on to Emboss, as Inventor's does
                else if added && let Some((at, words)) = m.more.texts.first().cloned() {
                    self.fg_open_tool("emboss");
                    if let Some(t) = self.shell.fg.as_mut().and_then(|p| p.tool.as_mut()) {
                        t.slots[0].picks = vec![name.clone()];
                        t.slots[1].picks = vec![format!("{name}.{at}")];
                        if let Some(w) = t.words.iter_mut().find(|w| w.0 == "text") {
                            w.1 = words;
                        }
                        t.active = 1;
                    }
                }
            }
            Err(e) => {
                self.fg_refuse(e);
                // the drawing stays, to be changed
                self.shell.sketch = Some(m);
                self.shell.tab = 1;
            }
        }
    }

    /// The Forge part's decals on the view that draws it: none on its flat pattern, or on an
    /// assembly's view (its parts' decals are their own documents').
    pub(crate) fn fg_decals_apply(&mut self) {
        let flat = self.shell.fg.as_ref().is_some_and(|p| p.flat);
        let none = crate::decal::Decals::default();
        let d = if flat || self.fg_asm.is_some() {
            &none
        } else {
            &self.fg_decals
        };
        if let Some(l) = &mut self.fg_view {
            l.renderer.set_decals(0, d);
        }
        if let Some(v) = &mut self.view {
            let part = v.scene.placements.first().map_or(0, |p| p.part);
            v.renderer.set_decals(part, d);
            v.dirty = true;
        }
    }

    /// The Forge part's folded mesh, or its sheet's flat one when that's asked for.
    fn fg_show(&mut self) {
        let flat = self.shell.fg.as_ref().is_some_and(|p| p.flat);
        let Some(m) = (if flat { self.fg_flat.as_ref() } else { None }).or(self.fg_folded.as_ref()) else {
            return;
        };
        let thermo = if flat { None } else { self.thermo_compose(m) };
        let m = thermo.as_ref().unwrap_or(m);
        let chords: Vec<f32> = m.lods.iter().map(|x| x.chord).collect();
        if let Some(r) = &mut self.fg_restage {
            r.parts = vec![m.clone()];
            r.lineage = None;
            r.scene.set_part(0, m.center, m.radius, chords);
        } else if let Some(l) = &mut self.fg_view {
            l.renderer.set_parts(std::slice::from_ref(m));
            l.scene.set_part(0, m.center, m.radius, chords);
            l.scene.set_part_box(0, crate::explode::mesh_box(m));
        } else if let Some(v) = &mut self.view {
            let part = v.scene.placements[0].part;
            v.renderer.set_parts(std::slice::from_ref(m));
            v.scene.set_part(part, m.center, m.radius, chords);
            v.scene.set_part_box(part, crate::explode::mesh_box(m));
            v.dirty = true;
        }
        self.fg_decals_apply();
    }

    /// Writes the Forge part's text to its file.
    pub fn fg_save(&mut self) {
        if let Some(path) = self.fea.as_ref().map(|s| s.path.clone()) {
            self.fea_save_to(&path);
            return;
        }
        let path = self
            .shell
            .pcb
            .as_ref()
            .map(|e| e.path.clone())
            .or_else(|| self.shell.electronics.as_ref().map(|e| e.path.clone()));
        if let Some(path) = path {
            if let Some(path) = path {
                self.save_as(&path);
            } else {
                self.shell.out.push(Action::SaveAs);
            }
            return;
        }
        let Some(s) = &mut self.fg else { return };
        // an untitled one: the host asks where
        if s.path.is_none() {
            self.shell.out.push(Action::SaveAs);
            return;
        }
        let saved = s.save();
        let path = s.path.clone().unwrap_or_default();
        self.shell.status = match &saved {
            Ok(()) => format!("Saved {path}"),
            Err(why) => why.clone(),
        };
        if saved.is_ok() {
            // Home's thumbnail, drawn off the UI thread from the text just written
            crate::home_thumb::after_save(&path, &s.src);
            self.shell.home.docs.rescan();
        }
        if saved.is_ok() && !(cfg!(target_arch = "wasm32") && s.served()) {
            self.versions_saved(&path, None);
        }
        self.fg_text();
        // the assemblies and drawings open that use it, at once
        self.check_files();
    }
}

/// The names a program's statements give, in loops and branches too (a sketch's rows and a
/// function's body are their own).
fn statement_names(prog: &[forge_lang::syntax::Stmt], out: &mut Vec<String>) {
    use forge_lang::syntax::StmtKind as K;
    for st in prog {
        match &st.kind {
            K::Assign { name, .. } | K::Block { name, .. } | K::Fn { name, .. } => out.push(name.clone()),
            K::Param { owner, .. } => out.extend(owner.first().map(|s| s.name.clone())),
            K::For { body, .. } => statement_names(body, out),
            K::If { then, other, .. } => {
                statement_names(then, out);
                statement_names(other.as_deref().unwrap_or_default(), out);
            }
            _ => {}
        }
    }
}

/// Each interference's place and faces by the query the CLI and the agent ask, and its faces in
/// the view's own bodies (`data`'s placements, named by occurrence) for marking.
fn locate(
    src: &str,
    dir: Option<std::path::PathBuf>,
    data: Option<&crate::gui::gui_inspect::InspectData>,
) -> Result<Vec<crate::shell::fgasm::Located>, String> {
    use forge_agent::json::Json;
    let a = forge_lang::query::ask(src, dir, None, "interference");
    if !a.ok {
        return Err(a.text);
    }
    let v3 = |j: &Json, k: &str| -> [f64; 3] {
        match j.get(k) {
            Some(Json::Arr(x)) if x.len() == 3 => [0, 1, 2].map(|i| x[i].num().unwrap_or(0.0)),
            _ => [0.0; 3],
        }
    };
    let names = |j: &Json, k: &str| -> Vec<String> {
        match j.get(k) {
            Some(Json::Arr(x)) => x.iter().filter_map(|n| n.str().map(String::from)).collect(),
            _ => vec![],
        }
    };
    let Some(Json::Arr(list)) = a.json.get("interferences") else {
        return Ok(vec![]);
    };
    let mut out = Vec::new();
    for j in list {
        let (pa, pb) = (
            j.get("a").and_then(Json::str).unwrap_or("").to_string(),
            j.get("b").and_then(Json::str).unwrap_or("").to_string(),
        );
        let mut marks = Vec::new();
        if let Some(d) = data {
            let at = |p: &str| -> Vec<usize> { (0..d.names.len()).filter(|&i| d.names[i] == p).collect() };
            for x in at(&pa) {
                for y in at(&pb) {
                    let ((bx, fx), (by, fy)) = (d.placed[x], d.placed[y]);
                    if let Ok(Some(c)) = forge_lang::query::clash_at(&d.bodies[bx], &fx, &d.bodies[by], &fy) {
                        marks.extend(c.faces_a.iter().map(|f| (x as u32, f.0, false)));
                        marks.extend(c.faces_b.iter().map(|f| (y as u32, f.0, true)));
                    }
                }
            }
        }
        out.push(crate::shell::fgasm::Located {
            volume: j.get("volume").and_then(Json::num).unwrap_or(0.0),
            centre: v3(j, "centre"),
            lo: v3(j, "min"),
            hi: v3(j, "max"),
            faces_a: names(j, "faces_a"),
            faces_b: names(j, "faces_b"),
            a: pa,
            b: pb,
            marks,
        });
    }
    Ok(out)
}
