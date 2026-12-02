//! The app's chrome: title bar, ribbon, tree, panel, tabs, status bar. It knows nothing of the
//! window or the kernel's worker: it reads a document and says what was asked in `Action`s, so the
//! desktop app and the browser share it. Buttons never change the document themselves: the host
//! turns an action into a tool call.

pub mod agent;
pub mod agent_settings;
pub mod asmcut;
pub mod asmdrag;
pub mod asmglyph;
pub mod asmpart;
pub mod asmreplace;
pub mod asmtools;
mod banner;
pub mod bendsim;
mod bendsim_cards;
mod bendsim_env;
pub mod cam;
pub mod capture;
pub mod collab;
pub mod content;
pub mod dialog;
pub mod docs;
pub mod drawing;
pub mod dwgcmd;
#[cfg(test)]
mod dwgcmd_tests;
pub mod dwgcmds;
pub mod dwgdoc;
mod dwgdoc_edit_ui;
mod dwgdoc_ui;
pub mod dwgprops;
pub mod dxf_ui;
pub mod eda;
pub mod electronics;
pub(crate) mod empty;
pub mod env;
pub mod fea_ribbon;
pub mod fg;
pub mod fgasm;
pub mod fgdecal;
pub mod fgdialog;
pub mod fgdim;
mod fgedit;
pub mod fgsketch;
pub mod fgsketch3d;
pub mod fgspace;
pub mod fgtool;
pub mod files_ui;
pub mod harness_look;
pub mod harness_ui;
pub mod home;
pub mod icons;
pub mod import_ui;
pub mod incontext_ui;
pub mod inspect;
pub mod lib_form;
pub mod machine;
pub mod machine_brake;
mod machine_parts;
pub mod machine_tooling;
pub mod machine_workholding;
pub mod markup;
pub mod materials;
mod measure_ui;
pub mod mode_view;
pub mod occedit;
pub mod offer;
pub mod panel;
pub mod pcb;
pub(crate) mod placed;
mod ribbon;
mod rule_policy;
pub mod settings;
pub mod sheet;
mod sheetui;
pub mod signin;
pub mod simplify;
pub mod sketching;
pub mod studio_env;
pub mod studio_model;
pub mod theme;
pub mod thermo;
pub mod thermo_material;
pub mod thermo_ui;
mod tree;
pub mod urdf;
pub mod ux;
pub mod vendorui;
pub mod versions;
mod visual_style;
pub mod voice;
pub mod weld_ui;

pub use crate::nav::NavTool;
use crate::render::VisualStyle;
use crate::shell::placed::Placed;
use egui::{Align2, Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use theme::{Theme, mono, sans, semi};

pub const TABS: [&str; 5] = ["3D Model", "Sketch", "Inspect", "View", "Manage"];
/// A sheet metal part's own tabs: shown first, Inventor's way; the flat pattern's in its place.
pub const SHEET_TAB: usize = 5;
pub const FLAT_TAB: usize = 6;
/// A Forge part's Thermoform tab: after Sketch.
pub const THERMO_TAB: usize = 7;
/// Assemble: a Forge file's, beside 3D Model, whatever the file holds (any file may hold
/// components and joints).
pub const ASM_TAB: usize = 8;
/// An assembly's Harness tab: after Assemble.
pub const HARNESS_TAB: usize = 9;
/// A part's Weldments tab: structural members, their ends and plates, the cut list.
pub const WELD_TAB: usize = 10;
/// A machining document's Manufacture tab: setups, operations, posts (`cam/`).
pub const CAM_TAB: usize = 11;

/// The narrowest the view is beside an environment's properties column; narrower, the two take
/// turns (UX-LEAD: about 320 px).
const VIEW_MIN_W: f32 = 320.0;

const TITLE_H: f32 = 36.0;
const TABS_H: f32 = 34.0;
/// A marking menu's dead zone, the ring its wedges light to, how far from it the pointer still
/// chooses, and how far a flick must go.
const DEAD_PT: f32 = 10.0;
const RING_PT: f32 = 42.0;
const WEDGE_FAR_PT: f32 = 260.0;
const FLICK_PT: f32 = 16.0;
/// One of a marking menu's: its word, its icon, what it does if it can.
pub type Mark = (&'static str, &'static str, Option<Action>);
pub type Marks = [Mark; 8];
const RIBBON_H: f32 = 104.0;
const SIDE_W: f32 = 270.0;
/// An assembly's browser: wider, for what each relationship ties.
const ASM_SIDE_W: f32 = 340.0;
const SIDE_MIN_W: f32 = 180.0;
const HEAD_H: f32 = 30.0;
const ROW_H: f32 = 26.0;
const DOCS_H: f32 = 28.0;
const STATUS_H: f32 = 24.0;

/// Where a dialog may stand: the window less its title bar, the document tabs and status bar.
pub(crate) fn dialog_area(ctx: &egui::Context) -> egui::Rect {
    let s = ctx.content_rect();
    egui::Rect::from_min_max(
        egui::pos2(s.left(), s.top() + TITLE_H),
        egui::pos2(s.right(), s.bottom() - DOCS_H - STATUS_H),
    )
}
const NAVBAR_W: f32 = 32.0;
/// Below the view cube's widget.
const NAVBAR_TOP: f32 = 176.0;
const RESIZE_EDGE: f32 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    N,
    S,
    E,
    W,
    NE,
    NW,
    SE,
    SW,
}

/// What the chrome was asked for. The host does it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// An untitled Forge part, in a tab.
    New,
    NewElectronics(bool),
    NewPcb,
    Pcb(pcb::Command),
    /// An electronics document's Manage / File asks: exports and links.
    Eda(eda::Cmd),
    /// A structural study's ribbon command, by its view key (`worst`, `iso` ..).
    Fea(&'static str),
    AttachDatasheet,
    Electronics(electronics::Tool),
    Open,
    /// File > Import…: a FreeCAD, STEP, IGES, .brep or Parasolid file picked (the host's picker),
    /// then the Import dialog.
    Import,
    /// The Import dialog's Choose…: the folder its part files go to (the host's picker).
    ImportFolder,
    Undo,
    Redo,
    FitAll,
    /// Square on to the sketch being drawn.
    LookAt,
    /// The part reads in this length unit, from now on.
    SetUnits(&'static str),
    /// Back out of picking a plane.
    CancelPick,
    /// Nothing chosen.
    Deselect,
    Home,
    SetHome,
    /// Home is this part of the cube's view.
    SetHomeAt([i8; 3]),
    /// This face of the cube takes this name.
    SetFaceAs([i8; 3], [i8; 3]),
    ResetOrientation,
    VisualStyle(VisualStyle),
    Section,
    /// Inventor grey or a pastel per part.
    PartColours(bool),
    Tool(NavTool),
    Parallel(bool),
    Minimize,
    Maximize,
    Close,
    DragWindow,
    ResizeWindow(Edge),
    /// Start Sketch: on what's chosen, or wait for a plane or a planar face to be picked.
    StartSketch,
    /// Start 3D Sketch: a chain of lines in space, drawn in the view.
    StartSketch3d,
    /// The 3D sketch drawn written as its block; or let go with nothing written.
    FinishSketch3d,
    CancelSketch3d,
    SketchTool(sketching::SkTool),
    FinishSketch,
    CancelSketch,
    /// A ribbon button: a dialog for a new feature of this kind.
    NewFeature(&'static str),
    /// A dialog ended: OK, or Cancel.
    DialogOk,
    DialogCancel,
    /// A Forge file's ribbon command.
    Fg(FgCmd),
    /// Into an environment (`env/`), from its tile, a deep link or the agent; out of the one in
    /// (its Finish); one of its own ribbon commands.
    EnterEnv(env::EnvId),
    /// A new URDF setup of the open assembly (`arm.urdf.fg`, or `arm.NAME.urdf.fg` beside
    /// another), the URDF environment entered on it; written on its first save.
    NewUrdfSetup,
    ExitEnv,
    Env(env::EnvId, u16),
    /// Photo, Record and their settings (`capture.rs`), on every environment's ribbon.
    Capture(capture::Capture),
    /// The Manufacture workspace's command.
    Cam(cam::Ask),
    /// The Manage tab's Versions group: the Versions tab, opened at what was asked.
    Versions(versions::VersionsCmd),
    /// The Machine Builder workspace (shell/machine.rs), opened or closed.
    MachineBuilder,
    /// A Machine Builder command (its ribbon groups, the environment).
    Machine(machine::MachineCmd),
    /// Measure, Section, iProperties and the centre of gravity.
    Inspect(inspect::InspectCmd),
    /// A sheet metal command, from the Sheet Metal or Flat Pattern tab.
    Sheet(sheet::SheetCmd),
    /// A drawing's ribbon command.
    Dwg(drawing::DwgCmd),
    /// A DWG document's command, from its ribbon.
    DwgDoc(dwgdoc::Cmd),
    /// File > New Drawing, from the open part or assembly; File > Close Drawing.
    NewDrawing,
    CloseDrawing,
    /// A shortcut's command (`settings::KeyCmd`), its key as set in Settings.
    Key(settings::KeyCmd),
    /// Manage > Settings.
    Settings,
    /// Home (its tab, File › Home, Ctrl+Shift+H): documents and the account over the window.
    ShowHome,
    /// The document tabs' asks.
    Doc(docs::DocCmd),
    /// Where an untitled document is to be saved: the host's file dialog, then `Gui::save_as`.
    SaveAs,
    /// File > Export STL / 3MF / OBJ: the host's file dialog, then `fg::export_mesh`.
    ExportMesh(forge_lang::meshfile::Format),
    /// File › Export STEP (AP242 when true): the part or assembly as STEP, offered to keep.
    ExportStep(bool),
    /// A ground or shadow switch of the View tab, flipped.
    Look(crate::look::Toggle),
}

/// What the ribbon asks of a Forge file: Inventor's dialogs and commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FgCmd {
    /// The Thermoform tab's.
    Thermo(thermo_ui::Cmd),
    /// The Harness tab's.
    Harness(harness_ui::Cmd),
    Parameters,
    Interference,
    Bom,
    /// Manage > In Context: a part's planes from its assemblies.
    InContext,
    /// Manage > Save As, Rename, Where Used, Pack and Go (files_ui.rs).
    Files(files_ui::FilesMode),
    /// 3D Model > Import DXF (dxf_ui.rs).
    ImportDxf,
    /// Assemble > Cut: an assembly cut's dialog.
    AsmCut,
    Explode,
    Save,
    /// The assembly's authoring tools (asmtools.rs).
    Place,
    Joint,
    Constrain,
    Pattern,
    Mirror,
    Copy,
    FreeMove,
    FreeRotate,
    /// A drag's transient pose written to the file, or dropped (asmdrag.rs).
    KeepPosition,
    ReturnToDesign,
    ContentCenter,
    /// Show All of the joints' and constraints' glyphs in the view (else only those called for).
    Relationships,
    /// The Weldments tab's Cut List panel, up or down.
    CutList,
    /// Simplify's panel (Assemble › Simplify, 3D Model › Convert), up or down.
    Simplify,
}

/// What the view shows, for the buttons that reflect it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewState {
    pub style: VisualStyle,
    pub section: bool,
    pub parallel: bool,
    pub tool: NavTool,
    pub maximized: bool,
    /// Parts in a pastel each, not Inventor's grey.
    pub pastel: bool,
}

impl Default for ViewState {
    fn default() -> ViewState {
        ViewState {
            style: VisualStyle::ShadedEdges,
            section: false,
            parallel: true,
            tool: NavTool::Select,
            maximized: false,
            pastel: false,
        }
    }
}

/// What's drawn over a Forge file's model besides it: each switched in the view's toolbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overlays {
    /// The origin's axes and centre point.
    pub axes: bool,
    /// A grid on the ground (xy).
    pub grid: bool,
    /// The origin's planes, sketch planes and work planes.
    pub planes: bool,
    /// Declared anchors: a part's own, or the chosen occurrence's in an assembly.
    pub anchors: bool,
}

pub const PART_OVERLAYS: Overlays = Overlays {
    axes: true,
    grid: true,
    planes: false,
    anchors: false,
};
pub const ASM_OVERLAYS: Overlays = Overlays {
    axes: false,
    grid: false,
    planes: false,
    anchors: false,
};

/// The toolbar's switches: their names (for places and tests) and words.
pub const OVERLAY_SWITCHES: [(&str, &str); 4] = [
    ("axes", "Axes"),
    ("grid", "Grid"),
    ("planes", "Planes"),
    ("anchors", "Anchors"),
];

impl Overlays {
    pub fn get(&self, name: &str) -> bool {
        match name {
            "axes" => self.axes,
            "grid" => self.grid,
            "planes" => self.planes,
            _ => self.anchors,
        }
    }

    pub fn flip(&mut self, name: &str) {
        let v = match name {
            "axes" => &mut self.axes,
            "grid" => &mut self.grid,
            "planes" => &mut self.planes,
            _ => &mut self.anchors,
        };
        *v = !*v;
    }
}

pub struct Shell {
    pub theme: Theme,
    pub tab: usize,
    pub name: String,
    pub status: String,
    pub fea_open: bool,
    /// The open study's kind and what its view said of each ribbon command last frame.
    pub fea_tools: fea_ribbon::Tools,
    /// A file made to keep, waiting for the host to ask where (`offer::Offer`).
    pub offer: Option<offer::Offer>,
    /// The status line's two layers: what a standing state last wrote there (`state_status`),
    /// and a command's own words over it, with when they came. An event is never written over
    /// by a state the next frame: it shows ~4 s or until the next press, then the state is back.
    status_state: String,
    status_event: Option<(String, f64)>,
    /// A link's file the page opens once the project's files are in (`?open=`): the empty view
    /// says so, with a spinner, until then.
    pub waiting: Option<String>,
    /// The status line as last drawn: cut between its parts to fit (the tests read it).
    pub status_shown: String,
    /// A status line's whole story, on its hover, while that line is the status: a refused
    /// export's said in a sentence, its full chain of reasons here.
    pub status_detail: Option<(String, String)>,
    pub view: ViewState,
    pub out: Vec<Action>,
    /// Where the viewport is, in logical pixels, snapped to device pixels.
    pub view_rect: Rect,
    /// Where each thing was drawn, last frame, by name: tests and scripts click by it.
    pub places: Vec<(String, Rect)>,
    /// The view cube's right-click menu, at this point.
    pub cube_menu: Option<egui::Pos2>,
    /// The press that opened it is still to come through the frame: it isn't a press outside it.
    pub cube_menu_fresh: bool,
    /// What part of the cube it's for.
    pub cube_region: Option<[i8; 3]>,
    /// The part's picture, drawn by the renderer this same frame.
    pub view_tex: Option<egui::TextureId>,
    /// Laid over `view_tex` when an environment draws the view itself: its view cube.
    pub view_over_tex: Option<egui::TextureId>,
    /// How much of `view_over_tex` shows (1: all): the Render Studio's fade from its raster
    /// stand-in to the traced picture.
    pub view_over_alpha: f32,
    /// The view cube's words, in the view's device pixels: real type over its picture.
    pub cube_labels: Vec<crate::viewcube::Label>,
    pub cube_place: Option<crate::viewcube::Place>,
    /// The view's camera and its size in device pixels, for what's drawn on the model.
    pub camera: Option<(crate::camera::Camera, (u32, u32))>,
    /// Which of the origin's items an assembly's Origin rows show; which is hovered or selected.
    pub origin_shown: [bool; 7],
    pub origin_hover: Option<crate::origin::Item>,
    pub origin_selected: Option<crate::origin::Item>,
    /// It built but couldn't all be drawn.
    pub unshown: bool,
    /// The length unit the part reads in.
    pub units: &'static str,
    /// The part's middle: which way a hole faces in.
    pub part_middle: [f32; 3],
    /// The marking menu's up, centred here.
    pub marking: Option<egui::Pos2>,
    /// A selection window being dragged, on screen.
    pub window_box: Option<(egui::Pos2, egui::Pos2)>,
    /// Sketch mode.
    pub sketch: Option<sketching::SketchMode>,
    /// Waiting for a plane or a face to sketch on.
    pub sketch_pick: bool,
    /// A sketch in space being drawn in the view.
    pub space_draw: Option<fgspace::SpaceDraw>,
    /// What's on the model and takes the pointer from the view.
    pub view_blocks: Vec<Rect>,
    /// A window too narrow for the view beside an environment's properties column (the view
    /// would get under `VIEW_MIN_W`): the two take turns in the view's place (UX-LEAD).
    pub props_alternate: bool,
    /// Taking turns: the column is the one shown (else the view). A new sheet in the column
    /// shows it again.
    pub column_shown: bool,
    /// The view is behind the column this frame: not drawn over, not clicked, its tools hidden.
    pub view_hidden: bool,
    /// The browser's width as dragged; None for the mode's default.
    pub side_px: Option<f32>,
    /// Place from Content Center: the standard parts library's dialog.
    pub content: content::ContentCenter,
    /// Simplify: its panel, a derived document's link, and what they ask the host.
    pub simplify: simplify::Simplify,
    /// A Forge (.fg) part is open: its browser and dialogs.
    pub fg: Option<fg::FgPanel>,
    /// The selected feature's number on the model, on a Forge part (`fgdim.rs`).
    pub fg_dim: Option<fgdim::FgDim>,
    /// The selected decal's grips on the model (`fgdecal.rs`).
    pub fg_decal: Option<fgdecal::DecalHandles>,
    /// The view's switches for parts and for assemblies: kept for the session, each kind its own.
    pub overlays: [Overlays; 2],
    pub file_menu: bool,
    /// The sheet metal environment: its tabs, dialogs and flat pattern.
    pub sheet: sheet::SheetUi,
    /// The environment the document is in (`env/`), if any.
    pub env: Option<env::EnvId>,
    /// The Render Studio's choices (`studio_env.rs`): appearances, light, camera, output.
    pub studio: studio_env::StudioUi,
    /// Photo and Record's settings and progress (`capture.rs`).
    pub capture: capture::CaptureUi,
    /// This frame, the environment draws the view itself: the view's own chrome (its toolbar,
    /// the cube's words, the navigation bar) stands down.
    pub view_owned: bool,
    style_set: Option<bool>,
    /// Measure, the section views, iProperties (`inspect.rs`).
    pub inspect: inspect::Inspect,
    /// The view's state each mode (the design, an environment) set, put away while another is
    /// shown (`mode_view.rs`).
    pub mode_views: mode_view::ModeViews,
    /// A drawing is open: the Drawing environment instead of the model's.
    pub drawing: Option<drawing::DrawingEnv>,
    /// File > New Drawing's dialog.
    pub new_drawing: Option<drawing::NewDrawing>,
    /// File > Import's dialog: the file's bodies, then its loading state, then its report.
    pub import: Option<import_ui::ImportDlg>,
    /// A DWG file is open: AutoCAD's layout instead of the model's (`dwgdoc.rs`).
    pub dwgdoc: Option<dwgdoc::DwgDoc>,
    pub pcb: Option<pcb::Editor>,
    pub electronics: Option<electronics::Editor>,
    /// a URDF setup is open: its panel beside its source (`urdf_ui.rs`).
    pub urdf: Option<urdf::UrdfPanel>,
    /// A machining document is open: the Manufacture workspace over its part (`cam/`).
    pub cam: Option<cam::CamWs>,
    /// A machining document's toolpath and stock simulation (`gui_camsim_panel.rs`).
    pub camsim: Option<Box<crate::gui_camsim_panel::CamSimUi>>,
    /// The simulation being made off the window's thread, and the workspace focus it last took.
    pub camsim_job: crate::gui_camsim_panel::SimJob,
    /// What's set in Settings, and its window.
    pub settings: settings::Settings,
    pub prefs: settings::Window,
    /// The left panel's Agent tab (`agent.rs`).
    pub agent: agent::AgentTab,
    pub versions: versions::Versions,
    /// The Machine Builder workspace, while it is open.
    pub machine: Option<machine::MachineUi>,
    /// The open documents' tabs, and which is in the window.
    pub doc_tabs: Vec<docs::DocTab>,
    pub active_doc: usize,
    /// The tab whose changes aren't saved, being closed: Save, Don't Save or Cancel.
    pub close_ask: Option<usize>,
    /// Signing in to a served project's server (signin.rs), when asked for.
    pub signin: Option<signin::SignInForm>,
    /// Files to open in tabs of their own: a new drawing, a part from its assembly.
    pub open_paths: Vec<String>,
    /// Files moved (Rename or Move), from and to: their tabs follow.
    pub moved_paths: Vec<(String, String)>,
    /// Drawing blocks of .fg files to open in tabs of their own (file, block).
    pub open_blocks: Vec<(String, String)>,
    /// How far the strip is scrolled; the tab being dragged.
    doc_scroll: f32,
    doc_drag: Option<usize>,
    /// Home: documents, account, organization, settings (`home/`).
    pub home: home::Home,
}

impl Default for Shell {
    fn default() -> Shell {
        capture::install();
        Shell {
            theme: theme::DARK,
            tab: 0,
            name: String::new(),
            waiting: None,
            status_shown: String::new(),
            status_detail: None,
            status: String::new(),
            fea_open: false,
            fea_tools: fea_ribbon::Tools::default(),
            offer: None,
            status_state: String::new(),
            status_event: None,
            view: ViewState::default(),
            out: Vec::new(),
            view_rect: Rect::ZERO,
            places: Vec::new(),
            cube_menu: None,
            cube_menu_fresh: false,
            cube_region: None,
            view_tex: None,
            view_over_tex: None,
            view_over_alpha: 1.0,
            cube_labels: Vec::new(),
            cube_place: None,
            camera: None,
            sketch: None,
            sketch_pick: false,
            space_draw: None,
            unshown: false,
            units: "mm",
            part_middle: [0.0; 3],
            marking: None,
            window_box: None,
            origin_shown: [false; 7],
            origin_hover: None,
            origin_selected: None,
            view_blocks: Vec::new(),
            props_alternate: false,
            column_shown: true,
            view_hidden: false,
            side_px: None,
            content: Default::default(),
            simplify: Default::default(),
            fg: None,
            fg_dim: None,
            fg_decal: None,
            overlays: [PART_OVERLAYS, ASM_OVERLAYS],
            file_menu: false,
            sheet: sheet::SheetUi::new(),
            env: None,
            studio: Default::default(),
            capture: Default::default(),
            view_owned: false,
            style_set: None,
            inspect: Default::default(),
            mode_views: Default::default(),
            drawing: None,
            new_drawing: None,
            import: None,
            dwgdoc: None,
            pcb: None,
            electronics: None,
            urdf: None,
            cam: None,
            camsim: None,
            camsim_job: Default::default(),
            settings: Default::default(),
            prefs: Default::default(),
            agent: Default::default(),
            versions: Default::default(),
            machine: None,
            doc_tabs: Vec::new(),
            active_doc: 0,
            close_ask: None,
            signin: None,
            open_paths: Vec::new(),
            moved_paths: Vec::new(),
            open_blocks: Vec::new(),
            doc_scroll: 0.0,
            doc_drag: None,
            home: Default::default(),
        }
    }
}

impl Shell {
    /// A Forge assembly is open (known from its text, before its first solve).
    pub fn is_asm(&self) -> bool {
        self.fg.as_ref().is_some_and(|f| f.assembly)
    }

    pub fn side_w(&self) -> f32 {
        self.side_px
            .unwrap_or(if self.is_asm() { ASM_SIDE_W } else { SIDE_W })
    }

    /// A ribbon command for a Forge file: its dialog up or down.
    pub fn fg_command(&mut self, c: FgCmd) {
        if c == FgCmd::ContentCenter {
            self.content.open = !self.content.open;
            return;
        }
        if c == FgCmd::Simplify {
            self.simplify_command();
            return;
        }
        let Some(fg) = &mut self.fg else { return };
        match c {
            FgCmd::Thermo(c) => fg.thermo_command(c),
            FgCmd::Harness(c) => fg.harness_command(c),
            FgCmd::Parameters => fg.params_open = !fg.params_open,
            FgCmd::InContext => fg.toggle_in_context(),
            FgCmd::ImportDxf => fg.toggle_dxf(),
            FgCmd::Files(m) => {
                if let Some(why) = fg.toggle_files(m) {
                    self.status = why;
                }
            }
            FgCmd::CutList => fg.cutlist_open = !fg.cutlist_open,
            FgCmd::Simplify => {}
            FgCmd::Interference => {
                if let Some(a) = &mut fg.asm {
                    a.interference = !a.interference;
                }
            }
            FgCmd::Bom => {
                if let Some(a) = &mut fg.asm {
                    a.bom_open = !a.bom_open;
                }
            }
            FgCmd::AsmCut => {
                if let Some(a) = &mut fg.asm {
                    a.cut_form = match a.cut_form {
                        Some(_) => None,
                        None => Some(Default::default()),
                    };
                }
            }
            FgCmd::Relationships => {
                if let Some(a) = &mut fg.asm {
                    a.glyphs.all = !a.glyphs.all;
                }
            }
            FgCmd::Explode => {
                if let Some(a) = &mut fg.asm {
                    a.explode_open = !a.explode_open;
                    a.explode = if a.explode_open { 1.0 } else { 0.0 };
                }
            }
            FgCmd::Save => fg.out.push(fg::FgAct::Save),
            FgCmd::KeepPosition => self.status = asmdrag::command(fg, true),
            FgCmd::ReturnToDesign => self.status = asmdrag::command(fg, false),
            FgCmd::ContentCenter => {}
            c => self.status = asmtools::command(fg, c),
        }
    }

    /// The switches for what's open.
    pub fn overlays(&self) -> Overlays {
        self.overlays[usize::from(self.is_asm())]
    }

    pub fn overlays_mut(&mut self) -> &mut Overlays {
        let k = usize::from(self.is_asm());
        &mut self.overlays[k]
    }

    /// The view's switches, top left over a Forge file's view: on ones filled.
    fn view_toolbar(&mut self, ctx: &egui::Context) {
        if self.fg.is_none() || self.view_rect.width() < 200.0 || self.view_owned {
            return;
        }
        let t = self.theme;
        let at = self.view_rect.min + vec2(10.0, 10.0);
        let o = self.overlays();
        let mut flip = None;
        let mut places = Vec::new();
        // short of the view cube: a narrow view (a small window, the properties column open)
        // shows the switches that fit left of it (all of them stay in Settings)
        let ppp = ctx.pixels_per_point();
        let limit = self.cube_place.map_or(self.view_rect.right(), |c| {
            self.view_rect.min.x + c.at.0 / ppp - 8.0
        });
        let r = egui::Area::new(egui::Id::unique("view-toolbar"))
            .fixed_pos(at)
            .order(egui::Order::Middle)
            .show_placed(ctx, &mut places, |ui, places| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (name, word) in OVERLAY_SWITCHES {
                        let on = o.get(name);
                        let g = ui.fonts_mut(|f| f.layout_no_wrap(word.to_string(), sans(12.0), t.ink));
                        if ui.cursor().min.x + g.size().x + 18.0 > limit {
                            break;
                        }
                        let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 18.0, 24.0), Sense::click());
                        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, word));
                        let p = ui.painter();
                        let fill = if on {
                            t.on
                        } else if resp.hovered() {
                            t.hover
                        } else {
                            t.surface.gamma_multiply(0.85)
                        };
                        p.rect_filled(r, 4.0, fill);
                        p.rect_stroke(r, 4.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
                        p.text(
                            r.center(),
                            Align2::CENTER_CENTER,
                            word,
                            sans(12.0),
                            if on { t.on_ink } else { t.ink2 },
                        );
                        places.push((format!("view:{name}"), r));
                        if resp.clicked() {
                            flip = Some(name);
                        }
                    }
                });
            });
        self.view_blocks.push(r.response.rect);
        self.places.extend(places);
        if let Some(name) = flip {
            self.overlays_mut().flip(name);
        }
    }

    /// A standing state's words in the status line (the sketch's degrees of freedom, an
    /// environment's summary), written each frame: they show unless a command spoke since,
    /// whose words are kept a while first (UX-LEAD: a reply is never swallowed by a state).
    pub fn state_status(&mut self, ctx: &egui::Context, state: String) {
        let now = ctx.input(|i| i.time);
        let pressed = ctx.input(|i| {
            i.pointer.any_pressed()
                || i.events
                    .iter()
                    .any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))
        });
        if self.status != self.status_state && !self.status.trim().is_empty() {
            self.status_event = Some((self.status.clone(), now));
        } else if pressed || self.status_event.as_ref().is_some_and(|(_, at)| now - at > 4.0) {
            self.status_event = None;
        }
        if self.status_event.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        self.status = self.status_event.as_ref().map_or(state, |(w, _)| w.clone());
        self.status_state = self.status.clone();
    }

    pub fn place(&self, name: &str) -> Option<Rect> {
        self.places.iter().find(|p| p.0 == name).map(|p| p.1)
    }

    fn note(&mut self, name: impl Into<String>, r: Rect) {
        self.places.push((name.into(), r));
    }

    /// A menu's up: a press anywhere else only closes it.
    pub fn menu_open(&self) -> bool {
        self.file_menu || self.cube_menu.is_some() || self.marking.is_some()
    }

    /// The marking menu for where things stand: eight places clockwise from the top, and a list
    /// under them for the rest.
    pub fn marking_items(&self) -> (Marks, Vec<Mark>) {
        const NONE: Mark = ("", "", None);
        // a Forge tool's dialog, as Inventor's: OK and Cancel under the right button too
        if self.fg.as_ref().is_some_and(|p| p.tool.is_some()) {
            return (
                [
                    ("OK", "finish", Some(Action::DialogOk)),
                    NONE,
                    NONE,
                    NONE,
                    ("Cancel", "close", Some(Action::DialogCancel)),
                    NONE,
                    NONE,
                    NONE,
                ],
                Vec::new(),
            );
        }
        if let Some(m) = &self.sketch {
            let _ = m;
            let tool = |t| self.sketch_tool(t);
            use sketching::SkTool as K;
            return (
                [
                    ("Finish Sketch", "finish", Some(Action::FinishSketch)),
                    ("Line", "line", tool(K::Line)),
                    ("Rectangle", "rectangle", tool(K::Rectangle)),
                    ("Circle", "circle", tool(K::Circle)),
                    ("Cancel", "close", Some(Action::CancelSketch)),
                    ("Arc", "arc", tool(K::Arc)),
                    ("Dimension", "dim", tool(K::Dimension)),
                    ("Look At", "lookat", Some(Action::LookAt)),
                ],
                vec![
                    ("Undo", "undo", Some(Action::Undo)),
                    ("Fit All", "fit", Some(Action::FitAll)),
                ],
            );
        }
        // a dragged pose, Inventor's: kept or returned from the view's menu
        if self
            .fg
            .as_ref()
            .and_then(|p| p.asm.as_ref())
            .is_some_and(|a| !a.posing.is_empty())
        {
            return (
                [
                    ("Keep Position", "pin", Some(Action::Fg(FgCmd::KeepPosition))),
                    ("Undo", "undo", Some(Action::Undo)),
                    NONE,
                    ("Fit All", "fit", Some(Action::FitAll)),
                    (
                        "Return to Design",
                        "home",
                        Some(Action::Fg(FgCmd::ReturnToDesign)),
                    ),
                    NONE,
                    ("Home", "home", Some(Action::Home)),
                    NONE,
                ],
                Vec::new(),
            );
        }
        (
            [
                ("Undo", "undo", Some(Action::Undo)),
                ("Start Sketch", "sketch", Some(Action::StartSketch)),
                ("Extrude", "extrude", Some(Action::NewFeature("extrude"))),
                ("Fillet", "fillet", Some(Action::NewFeature("fillet"))),
                ("Redo", "redo", Some(Action::Redo)),
                ("Hole", "hole", Some(Action::NewFeature("hole"))),
                ("Home", "home", Some(Action::Home)),
                ("Fit All", "fit", Some(Action::FitAll)),
            ],
            vec![
                ("Revolve", "revolve", Some(Action::NewFeature("revolve"))),
                ("Chamfer", "chamfer", Some(Action::NewFeature("chamfer"))),
            ],
        )
    }

    /// A flick of the right button from `from` to `to`: which of the eight, if it went far enough.
    pub fn marking_flick(from: (f32, f32), to: (f32, f32), scale: f32) -> Option<usize> {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        if (dx * dx + dy * dy).sqrt() < FLICK_PT * scale {
            return None;
        }
        let a = dx.atan2(-dy).rem_euclid(core::f32::consts::TAU);
        Some(((a / core::f32::consts::FRAC_PI_4).round() as usize) % 8)
    }

    /// The whole window.
    pub fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let t = self.theme;
        if self.style_set != Some(t.dark) {
            theme::apply(&ctx, &t);
            self.style_set = Some(t.dark);
        }
        // the tooltip's delay as Settings has it
        if ctx.global_style().interaction.tooltip_delay != self.settings.tip_delay {
            let d = self.settings.tip_delay;
            ctx.all_styles_mut(|s| s.interaction.tooltip_delay = d);
        }
        // a hover's text wraps inside the window (egui's 500 is wider than a 480 px one)
        let tip_w = (ctx.content_rect().width() - 16.0).clamp(200.0, 500.0);
        if ctx.global_style().spacing.tooltip_width != tip_w {
            ctx.all_styles_mut(|s| s.spacing.tooltip_width = tip_w);
        }
        self.places.clear();
        self.view_blocks.clear();
        self.env_sync();
        // in a page: Home's section or an invite the address asked for (not in the warm-up
        // frame a Gui draws before its first, with a shell it throws away)
        if ctx.cumulative_pass_nr() > 0 {
            self.home_page_asks();
        }
        // Settings asked for is Home's Settings page
        self.settings_route();
        // Capture's choices kept for next time (its own window changes them too)
        self.capture_keep();
        // Home's status line is its own: a document's ("valid · 14 cm³ ..") waits for it
        let home_on = self.home_active();
        // the first frame only notes where it starts: a status set before it (a refusal of the
        // file the app was opened with) is the screen's own, not one to swap away
        let (came, left) = if !self.home.started {
            self.home.started = true;
            self.home.was_on = home_on;
            (home_on, false)
        } else if home_on != self.home.was_on {
            self.home.was_on = home_on;
            // a document shown with nothing said of its own yet: what was said while it opened
            // under Home (its first build, a server's refusal) is its own, kept in place
            if home_on || !self.home.other_status.is_empty() {
                std::mem::swap(&mut self.status, &mut self.home.other_status);
            }
            (home_on, !home_on)
        } else {
            (false, false)
        };
        // Home come up: the side column folded to its tabs; with nothing open, on the Agent
        // (UX lead, H2), not Model's "No document open". A document opened before a tab was
        // chosen: its Model again.
        if came {
            self.home.side_open = false;
            if self.doc_tabs.is_empty()
                && self.fg.is_none()
                && self.agent.tab == agent::SideTab::Model
            {
                self.agent.tab = agent::SideTab::Agent;
                self.home.agent_auto = true;
            }
            self.home.tab_seen = None;
        }
        if left && self.home.agent_auto {
            self.home.agent_auto = false;
            if self.agent.tab == agent::SideTab::Agent {
                self.agent.tab = agent::SideTab::Model;
            }
        }
        // Home over everything but the title bar, the document strip and the status bar
        if home_on {
            ui.painter().rect_filled(ctx.content_rect(), 0.0, t.bg);
            self.home_ui(ui);
            // files added this frame (a drop, the picker) start at the next: drawn without waiting
            // for another event
            if self.home.docs.import.waiting() {
                ctx.request_repaint();
            }
            // File > Import's dialog over Home too: a FreeCAD file opened from Home, or a page's
            self.import_window(&ctx);
            return;
        }
        self.doc_keys(ui);
        self.voice_keys(&ctx);
        let s = ctx.content_rect();
        let p = ui.painter().clone();
        p.rect_filled(s, 0.0, t.bg);
        if self.pcb.is_some() {
            self.pcb_ui(ui);
            return;
        }
        if self.electronics.is_some() {
            self.electronics_ui(ui);
            return;
        }
        if self.fea_open {
            // a study has two tabs; any other number (a part's, left over) is the study's
            if self.tab != fea_ribbon::MANAGE_TAB {
                self.tab = fea_ribbon::STUDY_TAB;
            }
            let top = s.top() + TITLE_H + TABS_H + RIBBON_H;
            let bottom = (s.bottom() - DOCS_H - STATUS_H).max(top);
            self.view_rect = Rect::from_min_max(pos2(s.left(), top), pos2(s.right(), bottom));
            self.view_owned = true;
            self.view_hidden = false;
            self.title_bar(ui, s.width());
            self.shortcuts(&ctx);
            self.tabs_row(ui, s.width());
            self.ribbon(ui, s.width());
            self.docs_and_status(ui, s, bottom);
            self.resize_edges(ui, s);
            self.menus(&ctx);
            return;
        }
        if self.dwgdoc.is_some() {
            self.dwgdoc_ui(ui);
            return;
        }
        if self.drawing.is_some() {
            self.shortcuts(&ctx);
            self.drawing_ui(ui);
            self.new_drawing_window(&ctx);
            self.import_window(&ctx);
            self.markup_ui(ui);
            return;
        }

        let top = TITLE_H + TABS_H + RIBBON_H;
        let bottom = s.height() - DOCS_H - STATUS_H;
        let side_w = self.side_w();
        let side = Rect::from_min_max(pos2(0.0, top), pos2(side_w, bottom));
        let ppp = ctx.pixels_per_point();
        let snap = |v: f32| (v * ppp).round() / ppp;
        // an environment's docked properties take the right of the window
        let props_w = self.env_properties_width();
        // too narrow for both (a phone-wide window): the column and the view take turns in the
        // view's place, the view keeping the whole of it (framed for its own rect whichever shows)
        let room = s.width() - side_w - 1.0;
        self.props_alternate = props_w > 0.0 && room - props_w < VIEW_MIN_W;
        if !self.props_alternate {
            self.column_shown = true;
        }
        self.view_hidden = self.props_alternate && self.column_shown;
        let view_right = if self.props_alternate {
            s.width()
        } else {
            s.width() - props_w
        };
        self.view_rect = Rect::from_min_max(
            pos2(snap(side_w + 1.0), snap(top)),
            pos2(snap(view_right), snap(bottom)),
        );

        p.rect_filled(
            self.view_rect,
            0.0,
            egui::Color32::from_rgb((t.view >> 16) as u8, (t.view >> 8) as u8, t.view as u8),
        );
        if let Some(tex) = self.view_tex.filter(|_| !self.view_hidden) {
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            p.image(tex, self.view_rect, whole, Color32::WHITE);
            // what an environment lays over a picture of its own (the Render Studio's view cube)
            if let Some(over) = self.view_over_tex {
                let a = (self.view_over_alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
                p.image(over, self.view_rect, whole, Color32::from_white_alpha(a));
            }
        }
        // behind the column: nothing of the view's is drawn, and it takes no clicks
        self.view_owned = self.view_hidden;
        if !self.view_hidden {
            self.env_draw(ui);
        }
        if !self.view_owned {
            self.cube_words(ui, ppp);
        }
        self.title_bar(ui, s.width());
        self.shortcuts(&ctx);
        self.escape_one_level(&ctx);
        self.tabs_row(ui, s.width());
        self.ribbon(ui, s.width());
        self.side(ui, side);
        if props_w > 0.0 && self.view_hidden {
            // the column in the view's place, the whole of it
            let r = Rect::from_min_max(pos2(self.view_rect.left(), top), pos2(s.width(), bottom));
            self.view_blocks.push(self.view_rect);
            self.env_properties(ui, r);
        } else if props_w > 0.0 && !self.props_alternate {
            let r = Rect::from_min_max(pos2(s.width() - props_w, top), pos2(s.width(), bottom));
            self.env_properties(ui, r);
        } else if self.props_alternate {
            // the view shown: the way back to the column, named as its tab is
            self.column_chip(ui);
        }
        self.side_splitter(ui, side, s.width());
        self.view_drop_note(ui);
        self.docs_and_status(ui, s, bottom);
        if !self.view_owned {
            self.navbar(&ctx);
        }
        self.window_ui(&ctx);
        self.camsim_ui(&ctx);
        // a dialog holds its numbers while it's up; a sketch has its own
        if self.fg.as_ref().is_some_and(|p| p.tool.is_none()) && self.sketch.is_none() {
            self.fg_dim_ui(&ctx);
            self.fg_decal_ui(&ctx);
        }
        self.thermo_probes(&ctx);
        self.thermo_ui(&ctx);
        self.env_panels(&ctx);
        self.cam_ui(&ctx);
        self.harness_ui(&ctx);
        self.fg_dialog(&ctx);
        self.simplify_ui(&ctx);
        self.fg_sketches_ui(&ctx);
        self.space_ui(&ctx);
        self.occ_dialog(&ctx);
        self.asm_windows(&ctx);
        self.inspect_ui(&ctx);
        self.content_window(&ctx);
        self.fg_params_window(&ctx);
        self.fg_in_context_window(&ctx);
        self.fg_files_window(&ctx);
        self.fg_dxf_window(&ctx);
        self.fg_issues_window(&ctx);
        self.cutlist_window(&ctx);
        self.weld_edit_window(&ctx);
        self.sheet_ui(&ctx);
        self.machine_ui(&ctx);
        self.build_banner(ui);
        self.sync_banner(ui);
        self.collab_strip(ui);
        self.collab_windows(&ctx);
        self.signin_window(&ctx);
        self.view_toolbar(&ctx);
        self.sketch_ui(&ctx);
        self.mode_bar(&ctx);
        capture::panels(self, &ctx);
        self.resize_edges(ui, s);
        self.menus(&ctx);
        self.new_drawing_window(&ctx);
        self.import_window(&ctx);
        self.markup_ui(ui);
    }

    /// The cube's words, painted on its faces: each glyph's corners go through the face's own
    /// projection, so a word foreshortens with its face.
    /// Taking turns, the view shown: a chip at its bottom left back to the column, named by the
    /// column's tab ("Simulation").
    fn column_chip(&mut self, ui: &mut Ui) {
        // (words only: the arrows are not in the UI's font)
        let label = self.env_properties_label().unwrap_or_else(|| "Properties".into());
        let t = self.theme;
        let g = ui.fonts_mut(|f| f.layout_no_wrap(label.clone(), sans(13.0), t.ink));
        // the bottom left: the top is the view's own chips and its cube, which fill a narrow view
        let r = Rect::from_min_size(
            pos2(self.view_rect.left() + 8.0, self.view_rect.bottom() - 36.0),
            vec2(g.size().x + 20.0, 28.0),
        );
        let resp = ui.interact(r, ui.scope_id().with("column-chip"), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        let p = ui.painter();
        p.rect_filled(r, 6.0, if resp.hovered() { t.raised } else { t.surface });
        p.rect_stroke(r, 6.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
        p.galley(pos2(r.left() + 10.0, r.center().y - g.size().y * 0.5), g, t.ink);
        self.view_blocks.push(r);
        self.note("view:column", r);
        if resp.clicked() {
            self.column_shown = true;
        }
    }

    fn cube_words(&self, ui: &mut Ui, ppp: f32) {
        let t = self.theme;
        let (Some((camera, _)), Some(place)) = (self.camera, self.cube_place) else {
            return;
        };
        // type sharper than it shows, as the atlas holds it; the word's em is fixed on the face
        let em_pt = crate::viewcube::LABEL_EM * crate::viewcube::half_side_px(&place) / ppp;
        let size = (em_pt * 2.0).round().max(8.0);
        let per = crate::viewcube::LABEL_EM / size;
        let atlas = ui.fonts_mut(|f| f.font_image_size());
        let (uw, uh) = (atlas[0] as f32, atlas[1] as f32);
        for l in &self.cube_labels {
            if l.alpha <= 0.0 {
                continue;
            }
            let ink = if l.hovered { t.on_ink } else { t.ink };
            let g = ui.fonts_mut(|f| f.layout_no_wrap(l.text.to_string(), semi(size), ink));
            let mid = g.mesh_bounds.center();
            let colour = ink.gamma_multiply(l.alpha);
            let mut mesh = egui::Mesh::with_texture(egui::TextureId::default());
            for placed in &g.rows {
                let m = &placed.row.visuals.mesh;
                let base = mesh.vertices.len() as u32;
                for v in &m.vertices {
                    let p = v.pos + placed.pos.to_vec2();
                    let px = crate::viewcube::on_face(
                        &camera,
                        &place,
                        l,
                        (p.x - mid.x) * per,
                        (mid.y - p.y) * per,
                    );
                    mesh.vertices.push(egui::epaint::Vertex {
                        pos: self.view_rect.min + vec2(px[0], px[1]) / ppp,
                        uv: pos2(v.uv.x / uw, v.uv.y / uh),
                        color: colour,
                    });
                }
                mesh.indices.extend(m.indices.iter().map(|i| i + base));
            }
            ui.painter().add(egui::Shape::mesh(mesh));
        }
    }

    /// Draws a flat clickable square with an icon, in the title bar's or the bar's colours.
    fn icon_button(
        &mut self,
        ui: &mut Ui,
        name: &str,
        r: Rect,
        icon: &str,
        tip: &str,
        ink: Color32,
    ) -> egui::Response {
        let resp = ui
            .interact(r, ui.scope_id().with(name), Sense::click())
            .on_hover_text(tip);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
        if resp.hovered() || resp.has_focus() {
            ui.painter().rect_filled(r, 4.0, ink.gamma_multiply(0.14));
        }
        if resp.has_focus() {
            ui.painter()
                .rect_stroke(r, 4.0, Stroke::new(2.0, self.theme.focus), StrokeKind::Inside);
        }
        icons::draw(
            ui.painter(),
            pos2(r.center().x - 8.0, r.center().y - 8.0),
            16.0,
            icon,
            1.5,
            ink,
        );
        self.note(name, r);
        resp
    }

    fn title_bar(&mut self, ui: &mut Ui, w: f32) {
        let t = self.theme;
        let bar = Rect::from_min_size(pos2(0.0, 0.0), vec2(w, TITLE_H));
        let p = ui.painter().clone();
        p.rect_filled(bar, 0.0, t.bar);

        // the bar itself moves the window; a double click maximizes
        let drag = ui.interact(bar, ui.scope_id().with("title-drag"), Sense::click_and_drag());
        if drag.double_clicked() {
            self.out.push(Action::Maximize);
        } else if drag.drag_started() {
            self.out.push(Action::DragWindow);
        }

        p.text(
            pos2(12.0, TITLE_H * 0.5),
            Align2::LEFT_CENTER,
            "ForgeCAD",
            semi(13.0),
            Color32::WHITE,
        );
        let quick = [
            ("new", "new", "New", Action::New),
            ("open", "open", "Open", Action::Open),
            ("undo", "undo", "Undo", Action::Undo),
            ("redo", "redo", "Redo", Action::Redo),
        ];
        for (k, (name, icon, tip, action)) in quick.into_iter().enumerate() {
            let r = Rect::from_min_size(pos2(84.0 + k as f32 * 30.0, 3.0), vec2(30.0, 30.0));
            if self.icon_button(ui, name, r, icon, tip, Color32::WHITE).clicked() {
                self.out.push(action);
            }
        }
        // a Forge file with edits not yet written says so, as File > Save clears it
        let dirty = if self.fea_open {
            self.doc_tabs.get(self.active_doc).is_some_and(|d| d.dirty)
        } else {
            self.drawing.is_none() && self.fg.as_ref().is_some_and(|f| f.dirty)
        };
        let name = if self.home_active() {
            "Home".to_string()
        } else if dirty {
            format!("{} (unsaved)", self.name)
        } else {
            self.name.clone()
        };
        let r = p.text(
            pos2(w * 0.5, TITLE_H * 0.5),
            Align2::CENTER_CENTER,
            name,
            mono(12.0),
            Color32::WHITE,
        );
        self.note("title:name", r);

        // a page has no window of its own to minimize, maximize or close: none drawn there
        // (they were, and did nothing)
        let wins = [
            ("minimize", "minimize", "Minimize", Action::Minimize),
            ("maximize", "maximize", "Maximize", Action::Maximize),
            ("close", "close", "Close", Action::Close),
        ];
        let wins = if cfg!(target_arch = "wasm32") {
            &[][..]
        } else {
            &wins[..]
        };
        for (k, &(name, icon, tip, action)) in wins.iter().enumerate() {
            let r = Rect::from_min_size(pos2(w - 110.0 + k as f32 * 36.0, 3.0), vec2(34.0, 30.0));
            if self.icon_button(ui, name, r, icon, tip, Color32::WHITE).clicked() {
                self.out.push(action);
            }
        }
    }

    fn tabs_row(&mut self, ui: &mut Ui, w: f32) {
        let t = self.theme;
        let p = ui.painter().clone();
        let y = TITLE_H;
        p.rect_filled(Rect::from_min_size(pos2(0.0, y), vec2(w, TABS_H)), 0.0, t.surface);
        let up = CornerRadius {
            nw: 4,
            ne: 4,
            sw: 0,
            se: 0,
        };
        let file = Rect::from_min_size(pos2(8.0, y + 4.0), vec2(52.0, 30.0));
        let resp = ui.interact(file, ui.scope_id().with("file"), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "File"));
        p.rect_filled(
            file,
            up,
            if resp.hovered() {
                t.accent.gamma_multiply(1.15)
            } else {
                t.accent
            },
        );
        p.text(
            file.center(),
            Align2::CENTER_CENTER,
            "File",
            semi(13.0),
            Color32::WHITE,
        );
        self.note("file", file);
        if resp.clicked() {
            self.file_menu = !self.file_menu;
        }
        let mut x = 66.0;
        let drawing = self.drawing.is_some();
        let dwg = self.dwgdoc.is_some();
        let order: Vec<usize> = if dwg {
            (0..dwgdoc::TABS.len()).collect()
        } else if drawing {
            (0..drawing::TABS.len()).collect()
        } else {
            self.tab_order()
        };
        // each tab's name and width, then those that fit; the rest behind a "»" at the row's end
        // (a narrow window cut View, Manage and Environments off: the UI audit's 480 px pass)
        let mut entries: Vec<(usize, String, f32)> = Vec::new();
        for k in order {
            // the Model tab in an assembly too (one document); Thermoform where there is one
            if k == THERMO_TAB && !self.thermo_tab() {
                continue;
            }
            if k == HARNESS_TAB && !self.harness_tab() {
                continue;
            }
            let name: String = match k {
                k if self.fea_open => if k == fea_ribbon::MANAGE_TAB {
                    "Manage"
                } else {
                    "Structural Study"
                }
                .into(),
                k if self.pcb.is_some() => match k {
                    0 => "PCB Layout",
                    1 => "Inspect",
                    2 => "View",
                    _ => "Manage",
                }
                .into(),
                k if self.electronics.is_some() => {
                    electronics::tab_name(self.electronics.as_ref().unwrap().library(), k).to_owned()
                }
                k if dwg => dwgdoc::TABS[k].to_string(),
                k if drawing => drawing::TABS[k].to_string(),
                SHEET_TAB => "Sheet Metal".into(),
                THERMO_TAB => "Thermoform".into(),
                FLAT_TAB => "Flat Pattern".into(),
                ASM_TAB => "Assemble".into(),
                HARNESS_TAB => "Harness".into(),
                WELD_TAB => "Weldments".into(),
                CAM_TAB => "Manufacture".into(),
                k if k < TABS.len() => TABS[k].to_string(),
                k => self.env_tab_name(k).unwrap_or("?").to_string(),
            };
            let tw = ui
                .fonts_mut(|f| f.layout_no_wrap(name.clone(), sans(13.0), t.ink))
                .size()
                .x
                + 28.0;
            entries.push((k, name, tw));
        }
        const MORE_W: f32 = 34.0;
        let room = w - 8.0 - x;
        let all: f32 = entries.iter().map(|e| e.2 + 2.0).sum();
        let mut shown: Vec<usize> = (0..entries.len()).collect();
        if all > room {
            shown.clear();
            let mut used = 0.0;
            for (i, e) in entries.iter().enumerate() {
                if used + e.2 + 2.0 > room - MORE_W {
                    break;
                }
                used += e.2 + 2.0;
                shown.push(i);
            }
            // the tab that's on is always seen: in the last place that fits, if it must
            if let Some(on) = entries.iter().position(|e| e.0 == self.tab)
                && !shown.contains(&on)
            {
                while !shown.is_empty() && used + entries[on].2 + 2.0 > room - MORE_W {
                    let last = shown.pop().unwrap_or(0);
                    used -= entries[last].2 + 2.0;
                }
                shown.push(on);
            }
        }
        let hidden: Vec<usize> = (0..entries.len()).filter(|i| !shown.contains(i)).collect();
        for &i in &shown {
            let (k, name, w) = (entries[i].0, entries[i].1.as_str(), entries[i].2);
            let on = k == self.tab;
            let r = Rect::from_min_size(pos2(x, y + 4.0), vec2(w, 30.0));
            let resp = ui.interact(r, ui.scope_id().with(("tab", k)), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
            if resp.clicked() {
                self.choose_tab(k);
            }
            if on {
                p.rect_filled(r, up, t.raised);
                p.rect_stroke(r, up, Stroke::new(1.0, t.line), StrokeKind::Inside);
                p.rect_filled(Rect::from_min_size(r.min, vec2(w, 2.0)), 0.0, t.accent);
            } else if resp.hovered() {
                p.rect_filled(r, up, t.hover);
            }
            let (font, ink) = if on {
                (semi(13.0), t.ink)
            } else {
                (sans(13.0), if resp.hovered() { t.ink } else { t.ink2 })
            };
            p.text(r.center(), Align2::CENTER_CENTER, name, font, ink);
            self.note(format!("tab:{name}"), r);
            x += w + 2.0;
        }
        if hidden.is_empty() {
            return;
        }
        let more = Rect::from_min_size(pos2(x, y + 4.0), vec2(MORE_W, 30.0));
        let open_id = egui::Id::unique("tabs-more-open");
        let open = ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
        let resp = ui
            .interact(more, ui.scope_id().with("tabs-more"), Sense::click())
            .on_hover_text("More tabs");
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "More tabs"));
        if open || resp.hovered() {
            p.rect_filled(more, up, t.hover);
        }
        p.text(
            more.center(),
            Align2::CENTER_CENTER,
            "\u{00bb}",
            sans(15.0),
            t.ink,
        );
        self.note("tabs:more", more);
        if resp.clicked() {
            ui.data_mut(|d| d.insert_temp(open_id, !open));
        }
        if !open {
            return;
        }
        let at = pos2((more.right() - 180.0).max(4.0), more.bottom() + 2.0);
        let mut chose = None;
        let (placed, mut sizing) = (self.places.len(), false);
        let menu = egui::Area::new(egui::Id::unique("tabs-more-menu"))
            .fixed_pos(at)
            .order(egui::Order::Foreground)
            .fade_in(false)
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(t.raised)
                    .stroke(Stroke::new(1.0, t.line))
                    .corner_radius(6.0)
                    .inner_margin(4.0)
                    .show(ui, |ui| {
                        sizing = ui.is_sizing_pass();
                        ui.set_min_width(172.0);
                        for &i in &hidden {
                            let (k, name) = (entries[i].0, entries[i].1.as_str());
                            let b = ui.add(
                                egui::Button::new(egui::RichText::new(name).font(sans(13.0)).color(t.ink))
                                    .frame(false)
                                    .min_size(vec2(164.0, 26.0)),
                            );
                            self.places.push((format!("tab:{name}"), b.rect));
                            if b.clicked() {
                                chose = Some(k);
                            }
                        }
                    });
            });
        // egui's first, invisible frame of a new menu lays it out elsewhere: no places from it
        if sizing {
            self.places.truncate(placed);
        }
        let pressed = ui.input(|i| i.pointer.any_pressed());
        let inside = ui
            .input(|i| i.pointer.interact_pos())
            .is_some_and(|q| menu.response.rect.contains(q) || more.contains(q));
        if let Some(k) = chose {
            self.choose_tab(k);
        }
        if chose.is_some() || (pressed && !inside) || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            ui.data_mut(|d| d.insert_temp(open_id, false));
        }
    }

    /// A tab chosen: Assemble's tools on a file with no components yet make it ready to place.
    fn choose_tab(&mut self, k: usize) {
        self.tab = k;
        if k == ASM_TAB
            && let Some(f) = &mut self.fg
        {
            f.asm.get_or_insert_with(Default::default);
        }
    }

    /// The tabs shown, in order: a sheet metal part's Sheet Metal first, the flat pattern's tab
    /// alone with Inspect, View and Manage.
    /// In an environment, its own tabs then Inspect, View and Manage; else the design's, then
    /// Environments (Thermoform, Flat Pattern and the rest are entered from there).
    pub fn tab_order(&self) -> Vec<usize> {
        // a structural study: its own tab, then Manage as a part has (Save, Open, Settings)
        if self.fea_open {
            return vec![fea_ribbon::STUDY_TAB, fea_ribbon::MANAGE_TAB];
        }
        // the same tabs as a part's where they apply: Manage (Save, Open, exports, Settings) too
        if self.pcb.is_some() {
            return vec![0, 1, 2, eda::MANAGE_TAB];
        }
        if let Some(e) = &self.electronics {
            return if e.library() {
                vec![0, 1, 2, eda::MANAGE_TAB]
            } else {
                vec![0, 3, 1, 2, eda::MANAGE_TAB]
            };
        }
        if let Some(v) = self.env_tabs() {
            return v;
        }
        let fg = self.fg.is_some() && !self.is_asm();
        if self.cam.is_some() {
            vec![CAM_TAB, 2, 3, 4]
        } else if fg && self.sheet.flat_env {
            vec![FLAT_TAB, 2, 3, 4]
        } else if fg && self.sheet.env {
            vec![SHEET_TAB, 0, 1, ASM_TAB, 2, 3, 4, env::ENV_TAB]
        } else if self.fg.is_some() {
            vec![0, 1, ASM_TAB, WELD_TAB, HARNESS_TAB, 2, 3, 4, env::ENV_TAB]
        } else {
            vec![0, 1, 2, 3, 4, env::ENV_TAB]
        }
    }

    fn side(&mut self, ui: &mut Ui, side: Rect) {
        let t = self.theme;
        let p = ui.painter().clone();
        p.rect_filled(side, 0.0, t.surface);
        p.vline(side.right(), side.y_range(), Stroke::new(1.0, t.line));
        let name = self.name.trim_end_matches(".fg").to_string();
        // an assembly's name is its browser's top row
        let name = if self.is_asm() { String::new() } else { name };
        let name = if self.versions.revision.is_empty() || name.is_empty() {
            name
        } else {
            format!("{name} · Rev {}", self.versions.revision)
        };
        self.side_tabs(ui, side.top(), side.width(), &name);
        let tree = Rect::from_min_max(pos2(0.0, side.top() + HEAD_H), pos2(side.right(), side.bottom()));
        if self.agent.tab == agent::SideTab::Agent {
            self.agent_ui(ui, tree);
        } else if self.agent.tab == agent::SideTab::Versions {
            self.versions_ui(ui, tree);
        } else if self.env_browser(ui, tree) {
        } else if self.is_asm() && self.fg.as_ref().is_some_and(|f| f.asm.is_some()) {
            self.asm_tree(ui, tree);
        } else if self.fg.is_some() {
            // a derived document's source link over its tree
            let link = self.simplify_link_ui(ui, tree);
            let tree = Rect::from_min_max(pos2(tree.left(), tree.top() + link), tree.max);
            self.fg_tree(ui, tree);
        } else {
            p.text(
                pos2(tree.left() + theme::S3, tree.top() + theme::S3),
                Align2::LEFT_TOP,
                "No document open",
                theme::small(),
                t.ink2,
            );
        }
        self.agent_drag(ui);
    }

    fn docs_and_status(&mut self, ui: &mut Ui, s: Rect, bottom: f32) {
        self.close_prompt(&ui.ctx().clone());
        self.versions_dialogs(&ui.ctx().clone());
        let t = self.theme;
        let p = ui.painter().clone();
        p.rect_filled(
            Rect::from_min_size(pos2(0.0, bottom), vec2(s.width(), DOCS_H)),
            0.0,
            t.surface,
        );
        p.hline(0.0..=s.width(), bottom, Stroke::new(1.0, t.line));
        // Home's tab first, always; then the documents'
        self.doc_strip(
            ui,
            Rect::from_min_size(pos2(0.0, bottom + 1.0), vec2(s.width(), DOCS_H - 1.0)),
        );
        if self.doc_tabs.is_empty() && !self.name.is_empty() && !self.home_active() {
            let g = ui.fonts_mut(|f| f.layout_no_wrap(self.name.clone(), mono(12.0), t.ink));
            let d = Rect::from_min_size(pos2(84.0, bottom + 3.0), vec2(g.size().x + 24.0, 22.0));
            p.rect_filled(d, 3.0, t.raised);
            p.rect_stroke(d, 3.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
            p.galley(pos2(d.left() + 12.0, d.center().y - g.size().y * 0.5), g, t.ink);
        }
        let st = Rect::from_min_size(pos2(0.0, bottom + DOCS_H), vec2(s.width(), STATUS_H));
        p.rect_filled(st, 0.0, t.bar);
        let x = self.voice_status(ui, 6.0, st);
        // an environment owns the status bar too
        let env_line = if self.home_active() {
            None
        } else {
            self.env_status()
        };
        let status = shown(&self.status).to_string();
        // markup for the agent, on or off
        let mr = Rect::from_min_size(
            pos2(s.width() - 330.0, st.top() + 2.0),
            vec2(78.0, STATUS_H - 4.0),
        );
        // an import running or with a result not seen: its chip, left of Markup
        let mr_left = self.import_chip(ui, mr.left(), st);
        let full = if let Some(l) = &env_line {
            l.as_str()
        } else if self.status.is_empty() && self.unshown && !self.home_active() {
            "This part built but some of it can't be drawn: fix or delete what the tree marks"
        } else {
            &*status
        };
        // a file's path said by its name, in the shell's line or an environment's (Manufacture's
        // "Wrote …"); the whole line, paths and all, on hover. The names are kept: only folders go
        let briefed = brief(full);
        let pathed = briefed != full;
        let words = briefed.as_str();
        // a refusal's fix a click away (Manufacture: the unplaced setup's dialog): always seen,
        // right after the words, which are cut to leave it room short of Markup
        let fix = if self.tab == CAM_TAB {
            self.cam.as_ref().and_then(cam::status_fix)
        } else {
            None
        };
        let fix_g = fix.as_ref().map(|(label, _)| {
            ui.fonts_mut(|f| f.layout_no_wrap(label.to_string(), sans(12.0), Color32::WHITE))
        });
        let fix_w = fix_g.as_ref().map_or(0.0, |g| 12.0 + g.size().x + 16.0);
        // the words on one row, short of the fix and Markup (in a narrow window they ran on under
        // Markup and the issues): cut between their parts (" · "), the details last, then "…"
        let room = (mr_left - theme::S2 - fix_w - (x + 4.0)).max(0.0);
        // too little room for any of the words beside a fix (a narrow window): the fix alone, the
        // words on its hover (a lone "…" said nothing)
        let wordless = fix.is_some() && room < 60.0;
        let width = |t: &str| {
            ui.fonts_mut(|f| f.layout_no_wrap(t.to_string(), sans(12.0), Color32::WHITE))
                .size()
                .x
        };
        let parts: Vec<&str> = words.split(" \u{b7} ").collect();
        let mut fits = words.to_string();
        if width(words) > room {
            fits = String::new();
            for k in (1..parts.len()).rev() {
                let t = format!("{} \u{b7} \u{2026}", parts[..k].join(" \u{b7} "));
                if width(&t) <= room {
                    fits = t;
                    break;
                }
            }
            if fits.is_empty() {
                fits = words.to_string();
            }
        }
        if wordless {
            fits = String::new();
        }
        let mut job = egui::text::LayoutJob::simple_singleline(fits.clone(), sans(12.0), Color32::WHITE);
        job.wrap = egui::text::TextWrapping {
            max_width: room,
            max_rows: 1,
            break_anywhere: true,
            overflow_character: Some('\u{2026}'),
        };
        let g = ui.fonts_mut(|f| f.layout_job(job));
        let said = Rect::from_min_size(pos2(x + 4.0, st.center().y - g.size().y * 0.5), g.size());
        let cut = g.elided || fits != words;
        self.status_shown = if g.elided { format!("{fits} (cut)") } else { fits };
        p.galley(said.min, g, Color32::WHITE);
        // on hover: the whole line when cut, and a release refusal's detail (its rule, the syntax)
        let detail = if self.tab == CAM_TAB {
            self.cam.as_ref().and_then(cam::release_words).map(|b| b.detail)
        } else {
            None
        };
        // a refused export's whole chain of reasons, kept with the line it belongs to
        let detail = detail.or_else(|| {
            self.status_detail
                .as_ref()
                .filter(|(line, _)| *line == self.status)
                .map(|(_, d)| d.clone())
        });
        // (a line whose paths were shortened to their names: the whole, paths and all)
        let whole = if pathed { full } else { words };
        let hover = match (cut || pathed, detail) {
            (true, Some(d)) => Some(format!("{whole}\n\n{d}")),
            (false, Some(d)) => Some(d),
            (true, None) => Some(whole.to_string()),
            (false, None) => None,
        };
        if let Some(h) = &hover
            && !wordless
        {
            ui.interact(said, ui.scope_id().with("status-line"), Sense::hover())
                .on_hover_text(h);
        }
        self.note("status:said", said);
        if let (Some((label, action)), Some(g)) = (fix, fix_g) {
            // alone (no words beside it), the issues' amber warning first: it reads as the fix
            // for a problem, not a plain command
            let icon_w = if wordless { 18.0 } else { 0.0 };
            let left = if wordless { x + 4.0 } else { said.right() + 12.0 };
            let fr = Rect::from_min_size(
                pos2(left, st.top() + 2.0),
                vec2(icon_w + g.size().x + 16.0, STATUS_H - 4.0),
            );
            let mut r = ui.interact(fr, ui.scope_id().with("status-fix"), Sense::click());
            if wordless && let Some(h) = &hover {
                r = r.on_hover_text(h);
            }
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
            // an export the host has not answered: Try again's hover
            if let Some(tip) = self.cam.as_ref().and_then(cam::status_fix_tip) {
                r = r.on_hover_text(tip);
            }
            p.rect_filled(
                fr,
                3.0,
                Color32::from_white_alpha(if r.hovered() { 56 } else { 36 }),
            );
            if wordless {
                icons::draw(
                    &p,
                    pos2(fr.left() + 6.0, fr.center().y - 7.0),
                    14.0,
                    "warning",
                    1.5,
                    fg::WARN,
                );
            }
            p.galley(
                pos2(fr.left() + icon_w + 8.0, fr.center().y - g.size().y * 0.5),
                g,
                Color32::WHITE,
            );
            self.note("status:fix", fr);
            if r.clicked() {
                self.out.push(action);
            }
        }
        let m_resp = ui
            .interact(mr, ui.scope_id().with("status-markup"), Sense::click())
            .on_hover_text("Draw on the window for the agent (K)");
        m_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Markup"));
        if self.agent.markup.on || m_resp.hovered() {
            p.rect_filled(
                mr,
                3.0,
                Color32::from_white_alpha(if self.agent.markup.on { 48 } else { 28 }),
            );
        }
        icons::draw(
            &p,
            pos2(mr.left() + 4.0, mr.center().y - 7.0),
            14.0,
            "markup",
            1.4,
            Color32::WHITE,
        );
        p.text(
            pos2(mr.left() + 22.0, mr.center().y),
            Align2::LEFT_CENTER,
            "Markup",
            sans(12.0),
            Color32::WHITE,
        );
        self.note("status:markup", mr);
        if m_resp.clicked() {
            self.agent.markup.toggle();
        }
        // Home: none of a document's chips (its issues, a comparison)
        if self.home_active() {
            return;
        }
        if self.versions.comparing.is_some() {
            self.compare_status(ui, st);
            return;
        }
        // a Forge file's issues a click away (an assembly's timings on hover): its checks, a
        // shop's rules, each with its fixes, in the Issues window
        let asm = self.is_asm();
        // a drawing's chip is its sheet's units (what its dimensions are in), else the app's
        let sheet_units = self
            .drawing
            .as_ref()
            .and_then(|d| d.made.as_ref().map(|m| m.page_units(d.sheet).word()));
        let units = sheet_units.unwrap_or(self.units).to_string();
        let units_hover = match sheet_units {
            Some(u) => format!(
                "This sheet's dimensions and tables are in {}",
                if u == "in" { "inches" } else { "millimetres" }
            ),
            None => "The app's length unit: change it in Settings".to_string(),
        };
        // Manufacture: the run's refusals (red) and the ops not certified (amber), a click from
        // Simulation > Checks at the first one (UX-LEAD)
        if self.tab == CAM_TAB
            && let Some(w) = self.cam.as_mut()
        {
            let (errors, warnings) = cam::issue_counts(w);
            let text = format!(
                "{} \u{b7} {}",
                fg::plural(errors, "error"),
                fg::plural(warnings, "warning")
            );
            let g = ui.fonts_mut(|f| f.layout_no_wrap(text, sans(12.0), Color32::WHITE));
            let right = Self::units_chip(&units, &units_hover, ui, &p, st) - theme::S2;
            let r = Rect::from_min_max(
                pos2(right - g.size().x - 22.0, st.top() + 2.0),
                pos2(right, st.bottom() - 2.0),
            );
            let resp = ui
                .interact(r, ui.scope_id().with("status-cam-issues"), Sense::click())
                .on_hover_text("The refusals and the ops not certified: Simulation > Checks");
            p.rect_filled(
                r,
                theme::R1,
                Color32::from_white_alpha(if resp.hovered() { 32 } else { 14 }),
            );
            let ink = if errors > 0 {
                t.error
            } else if warnings > 0 {
                fg::WARN
            } else {
                Color32::WHITE
            };
            icons::draw(
                &p,
                pos2(r.left() + 3.0, r.center().y - 7.0),
                14.0,
                "warning",
                1.5,
                ink,
            );
            p.galley(pos2(r.left() + 20.0, r.center().y - g.size().y * 0.5), g, ink);
            self.places.push(("cam:issues".into(), r));
            if resp.clicked() {
                w.command(cam::Cmd::IssueChecks);
            }
            return;
        }
        if let Some(fg) = &mut self.fg {
            if let Some(a) = &fg.asm
                && !a.timings.is_empty()
            {
                ui.interact(said, ui.scope_id().with("status-times"), Sense::hover())
                    .on_hover_text(&a.timings);
            }
            let (errors, warnings) = fg.counts();
            let text = format!(
                "{} · {}",
                fg::plural(errors, "error"),
                fg::plural(warnings, "warning")
            );
            let g = ui.fonts_mut(|f| f.layout_no_wrap(text.clone(), sans(12.0), Color32::WHITE));
            let right = Self::units_chip(&units, &units_hover, ui, &p, st) - theme::S2;
            // an assembly's last checks still shown while the new ones run: a spinner before the
            // count, so it does not read as settled
            let checking = fg.issues.iter().any(|i| i.stale);
            let spin = if checking { 18.0 } else { 0.0 };
            let r = Rect::from_min_max(
                pos2(right - g.size().x - 22.0 - spin, st.top() + 2.0),
                pos2(right, st.bottom() - 2.0),
            );
            let mut resp = ui.interact(r, ui.scope_id().with("status-issues"), Sense::click());
            if checking {
                resp = resp.on_hover_text("Checking the assembly's overlaps since your last edit");
            }
            // a chip at rest too, so it reads as the button it is
            let lit = resp.hovered() || fg.issues_list;
            p.rect_filled(r, theme::R1, Color32::from_white_alpha(if lit { 32 } else { 14 }));
            let ink = if errors > 0 {
                t.error
            } else if warnings > 0 {
                fg::WARN
            } else {
                Color32::WHITE
            };
            icons::draw(
                &p,
                pos2(r.left() + 3.0, r.center().y - 7.0),
                14.0,
                "warning",
                1.5,
                ink,
            );
            if checking {
                let at = Rect::from_center_size(pos2(r.left() + 20.0 + 6.0, r.center().y), vec2(12.0, 12.0));
                egui::Spinner::new()
                    .size(12.0)
                    .color(Color32::WHITE)
                    .paint_at(ui, at);
            }
            p.galley(
                pos2(r.left() + 20.0 + spin, r.center().y - g.size().y * 0.5),
                g,
                Color32::WHITE,
            );
            let name = if asm { "asm:issues" } else { "fg:issues:status" };
            self.places.push((name.into(), r));
            if resp.clicked() {
                fg.issues_list = !fg.issues_list;
            }
            return;
        }
        // a board's design rules or a schematic's electrical checks: the same chip, its click
        // showing them in the properties column
        let counts = self
            .pcb
            .as_ref()
            .map(|e| e.issue_counts())
            .or_else(|| self.electronics.as_ref().map(|e| e.issue_counts()));
        if let Some((errors, warnings)) = counts {
            let text = format!(
                "{} · {}",
                fg::plural(errors, "error"),
                fg::plural(warnings, "warning")
            );
            let g = ui.fonts_mut(|f| f.layout_no_wrap(text, sans(12.0), Color32::WHITE));
            let right = Self::units_chip(&units, &units_hover, ui, &p, st) - theme::S2;
            let r = Rect::from_min_max(
                pos2(right - g.size().x - 22.0, st.top() + 2.0),
                pos2(right, st.bottom() - 2.0),
            );
            let what = if self.pcb.is_some() {
                "Show the design-rule findings"
            } else {
                "Show the electrical checks"
            };
            let resp = ui
                .interact(r, ui.scope_id().with("status-issues"), Sense::click())
                .on_hover_text(what);
            p.rect_filled(
                r,
                theme::R1,
                Color32::from_white_alpha(if resp.hovered() { 32 } else { 14 }),
            );
            let ink = if errors > 0 {
                t.error
            } else if warnings > 0 {
                fg::WARN
            } else {
                Color32::WHITE
            };
            icons::draw(
                &p,
                pos2(r.left() + 3.0, r.center().y - 7.0),
                14.0,
                "warning",
                1.5,
                ink,
            );
            p.galley(
                pos2(r.left() + 20.0, r.center().y - g.size().y * 0.5),
                g,
                Color32::WHITE,
            );
            self.places.push(("eda:issues".into(), r));
            if resp.clicked() {
                if let Some(e) = &mut self.pcb {
                    e.show_checks();
                } else if let Some(e) = &mut self.electronics {
                    e.show_checks();
                }
            }
            return;
        }
        Self::units_chip(&units, &units_hover, ui, &p, st);
    }

    /// The document's length unit at the status bar's right end, as a chip; where it starts.
    fn units_chip(units: &str, hover: &str, ui: &Ui, p: &egui::Painter, st: Rect) -> f32 {
        let g = ui.fonts_mut(|f| f.layout_no_wrap(units.to_string(), mono(11.0), Color32::WHITE));
        let pad = theme::S1 + 2.0;
        let chip = Rect::from_min_max(
            pos2(st.right() - theme::S2 - g.size().x - 2.0 * pad, st.top() + 3.0),
            pos2(st.right() - theme::S2, st.bottom() - 3.0),
        );
        p.rect_filled(chip, theme::R1, Color32::from_white_alpha(20));
        ui.interact(chip, ui.scope_id().with("units-chip"), Sense::hover())
            .on_hover_text(hover);
        p.galley(
            pos2(chip.left() + pad, chip.center().y - g.size().y * 0.5),
            g,
            Color32::WHITE,
        );
        chip.left()
    }

    /// Esc backs out one level, wherever one is: never two, and never none.
    fn escape_one_level(&mut self, ctx: &egui::Context) {
        fgasm::escape_clear(ctx);
        if !ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            return;
        }
        if self.markup_escape(ctx) || self.agent.takes_escape(ctx) {
            return;
        }
        ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if ribbon::close_drop(ctx) {
            // a ribbon dropdown shuts, and that's all
        } else if self.menu_open() {
            self.file_menu = false;
            self.cube_menu = None;
            self.marking = None;
        // Settings, the modal over everything (not while it takes a key for a command)
        } else if self.prefs.open && self.prefs.capture.is_none() {
            self.prefs.open = false;
        } else if self.import_escape() {
            // File > Import's dialog: as its ×
        } else if let Some(b) = self
            .sheet
            .bend_sim
            .as_mut()
            .filter(|b| b.pending_replace.is_some())
        {
            // the bend simulation's re-plan question: Esc is Keep mine (UX-LEAD)
            b.pending_replace = None;
        } else if let Some(w) = self.cam.as_mut().filter(|w| w.escape_level()) {
            // the Manufacture workspace: its dialog, else its floating window
            w.escape();
        } else if let Some(p) = self.fg.as_mut().filter(|p| p.renaming.is_some()) {
            p.renaming = None;
        } else if let Some(p) = self.fg.as_mut().filter(|p| p.tool.is_some()) {
            // Esc in a number a digit started puts its old value back; else the dialog closes
            if !p.tool.as_mut().is_some_and(|t| fgdialog::digit_escape(ctx, t)) {
                p.tool = None;
                self.status.clear();
            }
        // the dialogs up over the view, each as its Cancel or × (Esc closed none of them)
        } else if self.content.open {
            self.content.open = false;
        } else if self.simplify.panel.is_some() {
            self.simplify.panel = None;
        // the windows over the view that had no Esc (the UI audit): after a feature's dialog
        } else if let Some(b) = &mut self.inspect.browser {
            // the narrow browser's details step back to its list first
            if b.narrow_detail {
                b.narrow_detail = false;
            } else {
                self.inspect.browser = None;
            }
        } else if self.capture.settings_open && self.capture.strip {
            // the preview's strip steps back to the settings
            (self.capture.strip, self.capture.preview_playing) = (false, false);
        } else if self.capture.settings_open {
            self.capture.settings_open = false;
        } else if self.inspect.props.is_some() {
            self.inspect.props = None;
        } else if self.inspect.section_open {
            self.inspect.section_open = false;
        } else if let Some(a) = self
            .fg
            .as_mut()
            .and_then(|p| p.asm.as_mut())
            .filter(|a| a.explode_open)
        {
            // as its own close: the parts go back with the dialog (its button reads the dialog)
            a.explode_open = false;
            a.explode = 0.0;
        } else if self.versions.dialog.is_some() {
            self.versions.dialog = None;
        } else if self.versions.release.is_some() {
            self.versions.release = None;
        } else if self.new_drawing.is_some() {
            self.new_drawing = None;
        } else if self.sheet.vendor.dfm_open {
            // the DFM report opens over the Vendor window: it goes first
            self.sheet.vendor.dfm_open = false;
        } else if self.sheet.vendor.open {
            self.sheet.vendor.open = false;
        } else if let Some(p) = self.fg.as_mut().filter(|p| p.params_open) {
            p.params_open = false;
        } else if let Some(p) = self.fg.as_mut().filter(|p| p.weld_edit.is_some()) {
            p.weld_edit = None;
        } else if let Some(p) = self.fg.as_mut().filter(|p| p.cutlist_open) {
            p.cutlist_open = false;
        } else if let Some(a) = self
            .fg
            .as_mut()
            .and_then(|p| p.asm.as_mut())
            .filter(|a| a.bom_open)
        {
            a.bom_open = false;
        } else if let Some(p) = self.fg.as_mut().filter(|p| p.occ_edit.is_some()) {
            p.occ_edit = None;
        } else if let Some(t) = self.fg.as_ref().and_then(|p| p.asm.as_ref()?.tool.as_ref()) {
            fgasm::escape_to(ctx, t.head());
        } else if let Some(p) = self
            .fg
            .as_mut()
            .filter(|p| p.asm.as_ref().is_some_and(|a| !a.posing.is_empty()))
        {
            // a dragged pose: Return to Design
            self.status = asmdrag::command(p, false);
        } else if let Some(m) = &mut self.inspect.measure {
            // what's picked goes, then Measure
            if m.picks.is_empty() {
                self.inspect.measure = None;
            } else {
                m.restart();
            }
        } else if let Some(m) = &mut self.sketch {
            if m.drag.is_some() {
                // a drag under way lets go, nothing kept
                m.drag_cancel();
            } else if m.has_tool() {
                m.escape();
            } else if !m.more.sel.is_empty() {
                m.more.sel.clear();
            } else if m.has_changes() {
                self.out.push(Action::FinishSketch);
            } else {
                self.out.push(Action::CancelSketch);
            }
        } else if let Some(d) = &mut self.space_draw {
            // a lock goes first, then the drawing, nothing written
            if d.lock.is_some() {
                d.lock = None;
            } else {
                self.out.push(Action::CancelSketch3d);
            }
        } else if self.sketch_pick {
            self.out.push(Action::CancelPick);
        } else if self.origin_selected.is_some() {
            self.out.push(Action::Deselect);
        }
    }

    /// While a mode's waiting on something: what, and the way out, over the view.
    fn mode_bar(&mut self, ctx: &egui::Context) {
        let (text, finish, cancel) = if let Some(d) = &self.space_draw {
            (
                format!("New 3D sketch {}", d.id),
                Some(Action::FinishSketch3d),
                Action::CancelSketch3d,
            )
        } else if self.sketch_pick {
            (
                "Pick a plane, a planar face, or a sketch to edit".to_string(),
                None,
                Action::CancelPick,
            )
        } else if let Some(m) = &self.sketch {
            let what = if m.is_new() {
                "New sketch"
            } else {
                "Editing sketch"
            };
            (what.to_string(), Some(Action::FinishSketch), Action::CancelSketch)
        } else {
            return;
        };
        let t = self.theme;
        let v = self.view_rect;
        let mut out = None;
        let placed_before = self.places.len();
        let (_, sizing) = egui::Area::new(egui::Id::unique("mode-bar"))
            .pivot(Align2::CENTER_TOP)
            .fixed_pos(pos2(v.center().x, v.top() + 10.0))
            .order(egui::Order::Foreground)
            .show_sizing(ctx, |ui| {
                theme::panel_frame(&t)
                    .inner_margin(vec2(theme::S3, 6.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = theme::S1 + 2.0;
                            ui.label(egui::RichText::new(text).font(sans(13.0)).color(t.ink));
                            ui.add_space(8.0);
                            if let Some(f) = finish {
                                let r = ui.button(egui::RichText::new("Finish").font(sans(13.0)));
                                self.places.push(("mode:finish".into(), r.rect));
                                if r.clicked() {
                                    out = Some(f);
                                }
                            }
                            let r = ui.button(egui::RichText::new("Cancel").font(sans(13.0)));
                            self.places.push(("mode:cancel".into(), r.rect));
                            if r.clicked() {
                                out = Some(cancel);
                            }
                        });
                    });
            });
        // what it named unseen, sizing itself, is off
        if sizing {
            self.places.truncate(placed_before);
        }
        self.out.extend(out);
    }

    fn navbar(&mut self, ctx: &egui::Context) {
        let t = self.theme;
        let v = self.view_rect;
        let at = pos2(v.right() - NAVBAR_W - 12.0, v.top() + NAVBAR_TOP);
        let items = [
            (
                "nav:select",
                "select",
                "Select",
                Action::Tool(NavTool::Select),
                Some(NavTool::Select),
            ),
            (
                "nav:orbit",
                "orbit",
                "Orbit",
                Action::Tool(NavTool::Orbit),
                Some(NavTool::Orbit),
            ),
            (
                "nav:pan",
                "pan",
                "Pan",
                Action::Tool(NavTool::Pan),
                Some(NavTool::Pan),
            ),
            (
                "nav:zoom",
                "zoom",
                "Zoom",
                Action::Tool(NavTool::Zoom),
                Some(NavTool::Zoom),
            ),
            ("nav:fit", "fit", "Fit All", Action::FitAll, None),
        ];
        let tool = self.view.tool;
        egui::Area::new(egui::Id::unique("navbar"))
            .fixed_pos(at)
            .order(egui::Order::Middle)
            .show(ctx, |ui| {
                let (bar, _) = ui.allocate_exact_size(vec2(NAVBAR_W, 5.0 * 30.0 + 2.0), Sense::hover());
                ui.painter().rect_filled(bar, 4.0, t.surface);
                ui.painter()
                    .rect_stroke(bar, 4.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
                for (k, (name, icon, tip, action, is)) in items.into_iter().enumerate() {
                    let r = Rect::from_min_size(
                        pos2(bar.left() + 1.0, bar.top() + 1.0 + k as f32 * 30.0),
                        vec2(30.0, 30.0),
                    );
                    let on = is == Some(tool);
                    if on {
                        ui.painter().rect_filled(r.shrink(2.0), 3.0, t.on);
                    }
                    let ink = if on { t.on_ink } else { t.ink };
                    let resp = self.icon_button(ui, name, r, icon, tip, ink);
                    if resp.clicked() {
                        self.out.push(action);
                    }
                }
            });
    }

    /// With no title bar from the system, the window's edges resize it.
    /// The browser's right edge: drag to resize it, double-click for its default width.
    pub(super) fn side_splitter(&mut self, ui: &mut Ui, side: Rect, window_w: f32) {
        let r = Rect::from_min_max(
            pos2(side.right() - 3.0, side.top()),
            pos2(side.right() + 3.0, side.bottom()),
        );
        let resp = ui.interact(
            r,
            egui::Id::unique("side-splitter"),
            egui::Sense::click_and_drag(),
        );
        let live = resp.hovered() || resp.dragged();
        if live {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            ui.painter()
                .vline(side.right(), side.y_range(), Stroke::new(2.0, self.theme.accent));
        }
        if resp.dragged() {
            let max = (window_w * 0.6).max(SIDE_MIN_W);
            self.side_px = Some((side.width() + resp.drag_delta().x).clamp(SIDE_MIN_W, max));
        }
        if resp.double_clicked() {
            self.side_px = None;
        }
        self.view_blocks.push(r);
    }

    fn resize_edges(&mut self, ui: &mut Ui, s: Rect) {
        // a page's edges are the browser's: no resize cursor there for a resize that never comes
        if self.view.maximized || cfg!(target_arch = "wasm32") {
            return;
        }
        let Some(at) = ui.ctx().input(|i| i.pointer.hover_pos()) else {
            return;
        };
        let (l, r) = (at.x < RESIZE_EDGE, at.x > s.width() - RESIZE_EDGE);
        let (top, b) = (at.y < RESIZE_EDGE, at.y > s.height() - RESIZE_EDGE);
        let edge = match (top, b, l, r) {
            (true, _, true, _) => Edge::NW,
            (true, _, _, true) => Edge::NE,
            (_, true, true, _) => Edge::SW,
            (_, true, _, true) => Edge::SE,
            (true, ..) => Edge::N,
            (_, true, ..) => Edge::S,
            (_, _, true, _) => Edge::W,
            (_, _, _, true) => Edge::E,
            _ => return,
        };
        let icon = match edge {
            Edge::N | Edge::S => egui::CursorIcon::ResizeVertical,
            Edge::E | Edge::W => egui::CursorIcon::ResizeHorizontal,
            Edge::NE | Edge::SW => egui::CursorIcon::ResizeNeSw,
            Edge::NW | Edge::SE => egui::CursorIcon::ResizeNwSe,
        };
        ui.ctx().set_cursor_icon(icon);
        if ui.ctx().input(|i| i.pointer.primary_pressed()) {
            self.out.push(Action::ResizeWindow(edge));
        }
    }

    fn menus(&mut self, ctx: &egui::Context) {
        let t = self.theme;
        self.marking_menu(ctx);
        if self.file_menu {
            let at = pos2(8.0, TITLE_H + TABS_H);
            let model_open = self.fg.is_some() && self.drawing.is_none();
            let mut items = vec![
                ("Home", Some(Action::ShowHome)),
                ("New", Some(Action::New)),
                ("New PCB", Some(Action::NewPcb)),
                ("New Schematic", Some(Action::NewElectronics(false))),
                ("New Symbol Library", Some(Action::NewElectronics(true))),
                ("New Sheet Metal", Some(Action::Sheet(sheet::SheetCmd::NewPart))),
                ("Open…", Some(Action::Open)),
                ("Import…", Some(Action::Import)),
            ];
            // a Forge file is written when asked (Ctrl+S too)
            items.push((
                "Save",
                (model_open || self.fea_open || self.electronics.is_some() || self.pcb.is_some())
                    .then_some(Action::Fg(FgCmd::Save)),
            ));
            if self.fea_open || self.electronics.is_some() || self.pcb.is_some() {
                items.push(("Save As…", Some(Action::SaveAs)));
            } else if model_open {
                // a Forge file: under a new name, its references kept true (files_ui.rs)
                use files_ui::FilesMode;
                items.push(("Save As…", Some(Action::Fg(FgCmd::Files(FilesMode::SaveAs)))));
                items.push(("Pack and Go…", Some(Action::Fg(FgCmd::Files(FilesMode::Pack)))));
            }
            // a board's or schematic's own exports, in place of the part's drawing and meshes,
            // which don't apply to it (they were drawn off "for want of a part" while one was open)
            let eda = eda::active(self);
            items.extend(eda::file_items(self));
            if !eda {
                items.push(("New Drawing…", model_open.then_some(Action::NewDrawing)));
            }
            // the part's mesh for printing and viewers: natively where the file dialog says, in a
            // page to the browser's downloads
            // STEP for any CAD system: AP214, or AP242 (with its product data)
            {
                let page = cfg!(target_arch = "wasm32");
                for (label, ap242) in [
                    (if page { "Export STEP" } else { "Export STEP…" }, false),
                    (
                        if page {
                            "Export STEP AP242"
                        } else {
                            "Export STEP AP242…"
                        },
                        true,
                    ),
                ] {
                    items.push((label, model_open.then_some(Action::ExportStep(ap242))));
                }
            }
            {
                use forge_lang::meshfile::Format;
                // ("…" where a file dialog follows: in a page the file downloads at once)
                let page = cfg!(target_arch = "wasm32");
                for (label, f) in [
                    (if page { "Export STL" } else { "Export STL…" }, Format::Stl),
                    (if page { "Export 3MF" } else { "Export 3MF…" }, Format::ThreeMf),
                    (if page { "Export OBJ" } else { "Export OBJ…" }, Format::Obj),
                ]
                .into_iter()
                .filter(|_| !eda)
                {
                    items.push((label, model_open.then_some(Action::ExportMesh(f))));
                }
            }
            if self.drawing.is_some() {
                items.push(("Close Drawing", Some(Action::CloseDrawing)));
            }
            if self.dwgdoc.is_some() {
                items.push(("Save", Some(Action::DwgDoc(dwgdoc::Cmd::Run("QSAVE")))));
                items.push(("Save As…", Some(Action::DwgDoc(dwgdoc::Cmd::Run("SAVEAS")))));
            }
            // an item drawn off says why on hover (STANDARD §7)
            let why = if self.drawing.is_some() {
                "Not in a drawing: File > Close Drawing first"
            } else {
                "Open or create a part first (File > New or Open…)"
            };
            match menu_at(ctx, "file-menu", at, &t, &items, why, &mut self.places) {
                MenuResult::Chose(a) => {
                    self.out.push(a);
                    self.file_menu = false;
                }
                MenuResult::Close => self.file_menu = false,
                MenuResult::Open => {}
            }
        }
        if let Some(at) = self.cube_menu {
            let parallel = self.view.parallel;
            let region = self.cube_region;
            let mut items: Vec<(&str, Option<Action>)> = vec![("Go Home", Some(Action::Home))];
            if let Some(r) = region {
                items.push(("Set as Home", Some(Action::SetHomeAt(r))));
            }
            items.push(("Set Current View as Home", Some(Action::SetHome)));
            // a face can take a name
            if let Some(r) = region.filter(|r| r.iter().filter(|v| **v != 0).count() == 1) {
                const WORDS: [&str; 6] = [
                    "Set This Face As Front",
                    "Set This Face As Back",
                    "Set This Face As Top",
                    "Set This Face As Bottom",
                    "Set This Face As Left",
                    "Set This Face As Right",
                ];
                for (word, (_, n)) in WORDS.iter().zip(crate::viewcube::FACE_NAMES) {
                    items.push((word, Some(Action::SetFaceAs(r, n))));
                }
            }
            items.push(("Reset Orientation", Some(Action::ResetOrientation)));
            items.push((
                if parallel {
                    "\u{2713} Orthographic"
                } else {
                    "Orthographic"
                },
                Some(Action::Parallel(true)),
            ));
            items.push((
                if parallel {
                    "Perspective"
                } else {
                    "\u{2713} Perspective"
                },
                Some(Action::Parallel(false)),
            ));
            let fresh = std::mem::take(&mut self.cube_menu_fresh);
            match menu_at(ctx, "cube-menu", at, &t, &items, "", &mut self.places) {
                MenuResult::Chose(a) => {
                    self.out.push(a);
                    self.cube_menu = None;
                }
                MenuResult::Close if !fresh => self.cube_menu = None,
                MenuResult::Close | MenuResult::Open => {}
            }
        }
    }
}

impl Shell {
    /// The marking menu: eight wedges round the place it opened, each its word and icon on a chip,
    /// chosen by direction; a small dead zone in the middle; what's left over in a list below.
    fn marking_menu(&mut self, ctx: &egui::Context) {
        let Some(c) = self.marking else { return };
        let t = self.theme;
        let (items, more) = self.marking_items();
        let mut chose = None;
        let mut closing = false;
        let pointer = ctx.input(|i| i.pointer.hover_pos());
        let wedge = pointer.and_then(|p| {
            let d = p - c;
            (d.length() >= DEAD_PT && d.length() <= WEDGE_FAR_PT).then(|| {
                let a = d.x.atan2(-d.y).rem_euclid(core::f32::consts::TAU);
                ((a / core::f32::consts::FRAC_PI_4).round() as usize) % 8
            })
        });
        let wedge = wedge.filter(|k| items[*k].2.is_some());
        let placed_before = self.places.len();
        let (_, sizing) = egui::Area::new(egui::Id::unique("marking"))
            .fixed_pos(pos2(0.0, 0.0))
            .order(egui::Order::Foreground)
            .show_sizing(ctx, |ui| {
                let p = ui.painter();
                let around = |a: f32, r: f32| c + vec2(a.sin() * r, -a.cos() * r);
                // the ring, and the wedge the pointer's in
                let q = core::f32::consts::FRAC_PI_8;
                if let Some(k) = wedge {
                    let mid = k as f32 * core::f32::consts::FRAC_PI_4;
                    let mut mesh = egui::Mesh::default();
                    let ink = t.focus.gamma_multiply(0.75);
                    for s in 0..8 {
                        let (a0, a1) = (
                            mid - q + 2.0 * q * s as f32 / 8.0,
                            mid - q + 2.0 * q * (s + 1) as f32 / 8.0,
                        );
                        let base = mesh.vertices.len() as u32;
                        for pt in [
                            around(a0, DEAD_PT),
                            around(a1, DEAD_PT),
                            around(a1, RING_PT),
                            around(a0, RING_PT),
                        ] {
                            mesh.colored_vertex(pt, ink);
                        }
                        mesh.add_triangle(base, base + 1, base + 2);
                        mesh.add_triangle(base, base + 2, base + 3);
                    }
                    p.add(mesh);
                }
                p.circle_stroke(c, RING_PT, Stroke::new(1.0, t.ink2.gamma_multiply(0.5)));
                p.circle_filled(c, DEAD_PT, t.surface);
                p.circle_stroke(c, DEAD_PT, Stroke::new(1.5, t.ink2));
                for (k, (label, icon, action)) in items.iter().enumerate() {
                    if label.is_empty() {
                        continue;
                    }
                    let a = k as f32 * core::f32::consts::FRAC_PI_4;
                    let g = ui.fonts_mut(|f| f.layout_no_wrap(label.to_string(), sans(12.0), t.ink));
                    let w = g.size().x + 34.0;
                    let at = around(a, RING_PT + 8.0);
                    // standing out from the ring on its own side
                    let (sx, sy) = (a.sin(), -a.cos());
                    // top and bottom stand clear of their neighbours
                    let lift = if sx.abs() < 0.1 { 24.0 } else { 8.0 };
                    let mid = at + vec2(sx * w * 0.5, sy * lift);
                    let r = Rect::from_center_size(mid, vec2(w, 28.0));
                    let on = wedge == Some(k);
                    let p = ui.painter();
                    p.rect_filled(r, 4.0, if on { t.on } else { t.surface });
                    p.rect_stroke(
                        r,
                        4.0,
                        Stroke::new(1.0, if on { t.focus } else { t.line }),
                        StrokeKind::Inside,
                    );
                    let ink = if action.is_none() {
                        t.ink2.gamma_multiply(0.55)
                    } else if on {
                        t.on_ink
                    } else {
                        t.ink
                    };
                    icons::draw(p, r.left_top() + vec2(7.0, 6.0), 16.0, icon, 1.5, ink);
                    p.text(
                        pos2(r.left() + 28.0, r.center().y),
                        Align2::LEFT_CENTER,
                        *label,
                        sans(12.0),
                        ink,
                    );
                    self.places.push((format!("mark:{label}"), r));
                }
                // the rest
                let mut y = c.y + RING_PT + 60.0;
                for (label, icon, action) in &more {
                    let r = Rect::from_min_size(pos2(c.x - 80.0, y), vec2(160.0, 26.0));
                    let resp = ui.interact(r, ui.scope_id().with(*label), Sense::click());
                    let p = ui.painter();
                    p.rect_filled(r, 0.0, if resp.hovered() { t.on } else { t.surface });
                    p.rect_stroke(r, 0.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
                    let ink = if action.is_none() { t.ink2 } else { t.ink };
                    icons::draw(p, r.left_top() + vec2(7.0, 5.0), 16.0, icon, 1.5, ink);
                    p.text(
                        pos2(r.left() + 28.0, r.center().y),
                        Align2::LEFT_CENTER,
                        *label,
                        sans(12.0),
                        ink,
                    );
                    self.places.push((format!("mark:{label}"), r));
                    if resp.clicked() {
                        chose = *action;
                        closing = true;
                    }
                    y += 26.0;
                }
            });
        // what it named unseen, sizing itself, is off
        if sizing {
            self.places.truncate(placed_before);
        }
        let clicked = ctx.input(|i| i.pointer.primary_clicked());
        if clicked && !closing {
            match wedge {
                Some(k) => chose = items[k].2,
                None => closing = true,
            }
        }
        if let Some(a) = chose {
            self.out.push(a);
            closing = true;
        }
        if closing {
            self.marking = None;
        }
    }

    /// A selection window: solid when it takes what's wholly in it, dashed when what it crosses too.
    fn window_ui(&self, ctx: &egui::Context) {
        let Some((a, b)) = self.window_box else { return };
        let t = self.theme;
        let p = ctx
            .layer_painter(egui::LayerId::new(
                egui::Order::Middle,
                egui::Id::unique("window"),
            ))
            .with_clip_rect(self.view_rect);
        let r = Rect::from_two_pos(a, b);
        p.rect_filled(r, 0.0, t.focus.gamma_multiply(0.12));
        if b.x >= a.x {
            p.rect_stroke(r, 0.0, Stroke::new(1.5, t.focus), StrokeKind::Inside);
        } else {
            let corners = [
                r.left_top(),
                r.right_top(),
                r.right_bottom(),
                r.left_bottom(),
                r.left_top(),
            ];
            p.extend(egui::Shape::dashed_line(
                &corners,
                Stroke::new(1.5, t.focus),
                6.0,
                4.0,
            ));
        }
    }
}

enum MenuResult {
    Open,
    Close,
    Chose(Action),
}

/// A flat menu at a point; closes on Esc or a press outside it.
/// The status line as the bar draws it: each file path by its file's name ("Saved plate.fg",
/// not the folders it's in; UX-LEAD), the whole line kept for the hover.
pub fn brief(s: &str) -> String {
    s.split(' ')
        .map(|w| {
            let core = w.trim_end_matches([',', ':', ';', ')']);
            let tail = &w[core.len()..];
            let path = (core.starts_with('/') || core.starts_with("~/") || core.get(1..3) == Some(":\\"))
                && core.len() > 1
                || (core.matches('/').count() >= 1
                    && core
                        .rsplit('/')
                        .next()
                        .is_some_and(|f| f.contains('.') && !f.ends_with('.'))
                    && !core.contains("://"));
            match core.rsplit(['/', '\\']).next() {
                // a file's name has letters (not a ratio like 1/2.5)
                Some(name) if path && name.chars().any(char::is_alphabetic) => format!("{name}{tail}"),
                _ => w.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// What the status bar shows of `s`: in a page, the project's files by their path in the
/// project ("weldments/gate_frame-cutlist.csv"): where the page keeps them (`/project`) is its own
/// business.
pub fn shown(s: &str) -> std::borrow::Cow<'_, str> {
    if cfg!(target_arch = "wasm32") && s.contains("/project/") {
        s.replace("/project/", "").into()
    } else {
        s.into()
    }
}

fn menu_at(
    ctx: &egui::Context,
    id: &str,
    at: egui::Pos2,
    t: &Theme,
    items: &[(&str, Option<Action>)],
    off_why: &str,
    places: &mut Vec<(String, Rect)>,
) -> MenuResult {
    let mut out = MenuResult::Open;
    let w = 220.0;
    let inner = egui::Area::new(egui::Id::unique(id))
        .fixed_pos(at)
        .order(egui::Order::Foreground)
        .show_placed(ctx, places, |ui, places| {
            let (panel, _) =
                ui.allocate_exact_size(vec2(w, 8.0 + items.len() as f32 * ROW_H), Sense::click());
            ui.painter().rect_filled(panel, 4.0, t.surface);
            ui.painter()
                .rect_stroke(panel, 4.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
            for (k, (label, action)) in items.iter().enumerate() {
                let r = Rect::from_min_size(
                    pos2(panel.left() + 1.0, panel.top() + 4.0 + k as f32 * ROW_H),
                    vec2(w - 2.0, ROW_H),
                );
                let sense = if action.is_some() {
                    Sense::click()
                } else {
                    Sense::hover()
                };
                let mut resp = ui.interact(r, ui.scope_id().with(k), sense);
                if action.is_none() && !off_why.is_empty() {
                    resp = resp.on_hover_text(off_why);
                }
                places.push((format!("{id}:{label}"), r));
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, action.is_some(), *label));
                if (resp.hovered() || resp.has_focus()) && action.is_some() {
                    ui.painter().rect_filled(r, 0.0, t.on);
                }
                let ink = if action.is_none() {
                    t.ink2
                } else if resp.hovered() || resp.has_focus() {
                    t.on_ink
                } else {
                    t.ink
                };
                ui.painter().text(
                    pos2(r.left() + 12.0, r.center().y),
                    Align2::LEFT_CENTER,
                    *label,
                    sans(13.0),
                    ink,
                );
                if resp.clicked()
                    && let Some(a) = action
                {
                    out = MenuResult::Chose(*a);
                }
            }
        });
    // the frame a menu first shows, the press that opened it is no press outside it: when the
    // press and its release came in one frame (a tap, or a page whose frames lag the mouse) the
    // menu shut in the frame it opened, so File never opened in a browser
    let frame = ctx.cumulative_frame_nr();
    let shown = egui::Id::unique(id).with("shown");
    // (the frame it first showed in, the last): shown again the frame after, it is still open
    let opened_now = ctx.data_mut(|d| {
        let first = match d.get_temp::<(u64, u64)>(shown) {
            Some((first, last)) if last + 1 >= frame => first,
            _ => frame,
        };
        d.insert_temp(shown, (first, frame));
        first == frame
    });
    let outside = !opened_now
        && ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|p| !inner.response.rect.contains(p))
        });
    if matches!(out, MenuResult::Open) && (outside || ctx.input(|i| i.key_pressed(egui::Key::Escape))) {
        out = MenuResult::Close;
    }
    out
}

#[cfg(test)]
mod brief_tests {
    use super::brief;

    #[test]
    fn a_path_is_said_by_its_file_name() {
        assert_eq!(
            brief("Saved /tmp/fg-ui-audit-5005/sketch/run/plate.fg"),
            "Saved plate.fg"
        );
        assert_eq!(brief("Wrote out/a.nc, out/b.nc"), "Wrote a.nc, b.nc");
        assert_eq!(
            brief("Saved weldments/gate_frame-cutlist.csv"),
            "Saved gate_frame-cutlist.csv"
        );
        // not paths: units, ratios, links
        assert_eq!(brief("F 3726 mm/min · 1/2.5 turn"), "F 3726 mm/min · 1/2.5 turn");
        assert_eq!(
            brief("see https://example.com/a.html"),
            "see https://example.com/a.html"
        );
    }
}
