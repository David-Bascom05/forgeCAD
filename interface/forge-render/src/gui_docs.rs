//! The open documents: each its own view, camera, build and undo; one active. The active one's
//! state is in `Gui`'s and `Shell`'s fields; an idle one's waits in its `DocState`.

use super::*;
use crate::shell::docs::{DocKind, ShellDoc, per_doc};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

per_doc!(
    #[derive(Default)]
    Gui,
    GuiDoc,
    [
        view: Option<View>,
        vers: gui_versions::VersState,
        bend: super::gui_bendsim::BendView,
        back_image_was: Option<String>,
        view_file: Option<String>,
        fg: Option<crate::fg::Session>,
        fea: Option<super::gui_fea::Session>,
        last_built: Option<crate::gui::LastBuilt>,
        fg_view: Option<Loaded>,
        fg_restage: Option<crate::gui::Restage>,
        fg_folded: Option<crate::mesh::PartMesh>,
        fg_flat: Option<crate::mesh::PartMesh>,
        fg_decals: crate::decal::Decals,
        fg_sketch: Option<crate::shell::fgsketch::Opened>,
        fg_sheets: Vec<crate::fg::SheetInfo>,
        fg_walls: Vec<crate::thermo_view::Gfx>,
        fg_anchors: Option<Arc<crate::fg::AnchorView>>,
        fg_asm: Option<AsmPlaced>,
        fg_asm_anchors: Option<Receiver<PartAnchors>>,
        fg_asm_located: Option<Receiver<Result<Vec<crate::shell::fgasm::Located>, String>>>,
        fg_located_marks: Vec<Mark>,
        fg_located_box: Option<([f32; 3], [f32; 3])>,
        fg_keep_camera: Option<Camera>,
        extras: gui_overlay::Extras,
        fg_asm_boxes: Vec<crate::explode::Aabb>,
        asm: gui_asm::AsmHost,
        explode: gui_explode::Explode,
        body_rows: Option<crate::scene::Rows>,
        inspector: gui_inspect::Inspector,
        simp: gui_simplify::SimplifyHost,
        fg_previewed: Option<String>,
        fg_marks_was: (Vec<u32>, Vec<crate::render::FaceColour>),
        cam_chain_marks: (String, Vec<u32>),
        fg_then: Option<&'static str>,
        view_click_last: Option<(f64, String)>,
        tinted_pastel: Option<bool>,
    ],
    app [
        ctx, egui, shell, device, queue, adapter, waker, captured, over_view, pointer_px,
        pixels_per_point, warm_textures, target_px, mark_held, gpu_failed, settings_was, docs,
        active, watch, doc_later, agent, apps, markup_job, format, markup_wait, markup_occ, markup_occ_rx,
        speech, env_asked, studio, mach, window_out, photo, recording, sync_note_at, signin_job,
        audit_shapes, import_job,
    ]
);

/// An idle document's state, as the active one's is in `Gui` and `Shell`.
#[derive(Default)]
pub struct DocState {
    pub gui: GuiDoc,
    pub shell: ShellDoc,
}

impl Gui {
    /// The active document out to `d`, and `d`'s in.
    pub fn swap_state(&mut self, d: &mut DocState) {
        // what the window's own hosts put in the active document's view goes back first: the
        // Studio's looks, the Machine Builder's scene (research/ui-audit/state-hunt.md)
        self.studio_close();
        self.machine_give_back();
        self.swap_doc(&mut d.gui);
        self.shell.swap_doc(&mut d.shell);
    }
}

/// A document open in a tab: a file, or one inside a file.
pub struct OpenDoc {
    /// Its file as opened; none for an untitled one.
    pub path: Option<String>,
    /// A document within the file (a drawing block in a .fg); none: the file itself.
    pub sub: Option<String>,
    pub title: String,
    pub dirty: bool,
    pub kind: crate::shell::docs::DocKind,
    /// When it was last brought up, to let the least lately used's GPU picture go first.
    used: u64,
    /// Its GPU picture was let go: made again when it comes up.
    evicted: bool,
    /// None while it's the active one: its state is in the `Gui`'s and `Shell`'s fields.
    state: Option<Box<DocState>>,
}

impl OpenDoc {
    fn new(path: Option<String>, sub: Option<String>) -> OpenDoc {
        let title = path.as_deref().map(name_of).unwrap_or_else(|| "Untitled".into());
        OpenDoc {
            path,
            sub,
            title,
            dirty: false,
            kind: DocKind::Part,
            used: 0,
            evicted: false,
            state: None,
        }
    }

    /// Its GPU picture is kept: it's up, or idle and not let go.
    pub fn resident(&self) -> bool {
        self.state.as_ref().is_none_or(|s| {
            s.gui.view.is_some() || s.gui.fea.as_ref().is_some_and(super::gui_fea::Session::resident)
        })
    }

    /// The same file (and sub-document) as this path names.
    fn is(&self, path: &str, sub: Option<&str>) -> bool {
        let canon = |p: &str| forge_dirs::fs::canonicalize(p).unwrap_or_else(|_| p.into());
        let study_path = |p: &str| {
            let p = Path::new(p);
            let dir = p
                .parent()
                .filter(|d| !d.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let dir = forge_dirs::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
            dir.join(p.file_name().unwrap_or_default())
        };
        self.sub.as_deref() == sub
            && self.path.as_deref().is_some_and(|p| {
                p == path
                    || if self.kind == DocKind::Structural {
                        // A study alias is a different document base even if it points
                        // at the same text. Relative CAD references follow that base.
                        study_path(p) == study_path(path)
                    } else {
                        canon(p) == canon(path)
                    }
            })
    }
}

/// How many documents keep their GPU picture (renderer, meshes' buffers, target) at once; past
/// it the least lately used idle Forge document lets its go, made again from the build's warm
/// stages when it comes up.
pub const RESIDENT_VIEWS: usize = 6;

impl Gui {
    /// The open documents, in their tabs' order.
    pub fn documents(&self) -> &[OpenDoc] {
        &self.docs
    }

    /// Which of them is in the window.
    pub fn active_document(&self) -> usize {
        self.active
    }

    /// Opens a file in a tab of its own (or finds the tab it's already in), and brings it to the
    /// window if `activate`; the tab's index. What the agent calls for a file it made.
    pub fn open_document(&mut self, path: &str, activate: bool) -> Option<usize> {
        // a bench part's name is its Forge port's file: the tab it's in, if it's open
        let bench = match crate::load::bench_file(path) {
            Some(Ok(file)) if !forge_dirs::fs::exists(std::path::Path::new(path)) => Some(file),
            _ => None,
        };
        let path = bench.as_deref().unwrap_or(path);
        // another system's model (STEP, IGES, Parasolid, BREP): a part beside it that imports it
        let made = if is_model_file(path) {
            match model_part(path) {
                Ok(p) => Some(p),
                Err(why) => {
                    self.shell.status = format!("Not opened: {why}");
                    return None;
                }
            }
        } else {
            None
        };
        let model = path;
        let path = made.as_deref().unwrap_or(path);
        let at = self.open_in(path, None, activate)?;
        if made.is_some() {
            // what happened, first: the model is read by a part made beside it
            let name = |p: &str| {
                Path::new(p)
                    .file_name()
                    .map_or(p.to_string(), |n| n.to_string_lossy().into_owned())
            };
            let said = format!(
                "Opened {} as {}, a new part that imports it (save to keep the part)",
                name(model),
                name(path)
            );
            // kept in front of the first build's summary, as an edit's reply is
            let seq = self.fg.as_ref().map(|s| s.seq);
            if let Some(p) = self.shell.fg.as_mut() {
                p.said = Some((said.clone(), seq));
            }
            self.shell.status = said;
        }
        // a .fg's drawing blocks: a tab each beside its model, Onshape's way
        if path.ends_with(".fg")
            && let Ok(src) = forge_dirs::fs::read_to_string(path)
            && !forge_lang::drawing::is_drawing(&src)
        {
            for b in forge_lang::drawing::block::blocks(&src) {
                self.open_in(path, Some(&b.name), false);
            }
        }
        Some(at)
    }

    /// A drawing block `name` of the .fg at `path` in its tab (or the tab it's in), brought up.
    pub fn open_drawing_block(&mut self, path: &str, name: &str) -> Option<usize> {
        self.open_in(path, Some(name), true)
    }

    fn open_in(&mut self, path: &str, sub: Option<&str>, activate: bool) -> Option<usize> {
        if let Some(i) = self.docs.iter().position(|d| d.is(path, sub)) {
            if activate {
                self.activate(i);
                // a document already open gets its tab, out of Home
                self.shell.home.shown = false;
            }
            // opened again after it changed on disk: what's on disk now
            self.check_files();
            return Some(i);
        }
        let was = self.active;
        let fresh = self.docs.is_empty();
        if !fresh {
            self.sync_tab();
            let mut st = Box::<DocState>::default();
            self.swap_state(&mut st);
            self.docs[self.active].state = Some(st);
            self.after_switch();
        }
        self.docs
            .push(OpenDoc::new(Some(path.to_string()), sub.map(str::to_string)));
        self.active = self.docs.len() - 1;
        let loaded = match sub {
            Some(name) => match crate::shell::drawing::DrawingEnv::open_block(path, name) {
                Ok(env) => {
                    self.shell.open_drawing(env);
                    true
                }
                Err(e) => {
                    self.shell.status = e;
                    false
                }
            },
            None => self.load(path),
        };
        if !loaded {
            // nothing opened: the tab goes, the one before comes back, saying why
            let why = std::mem::take(&mut self.shell.status);
            self.docs.pop();
            if fresh {
                let mut blank = DocState::default();
                self.swap_state(&mut blank);
                self.docs.clear();
                self.active = 0;
            } else {
                let mut st = self.docs[was].state.take().expect("an idle document's state");
                self.swap_state(&mut st);
                self.active = was;
                self.after_switch();
            }
            self.shell.status = why;
            self.sync_tab();
            return None;
        }
        self.came_up();
        self.sync_tab();
        // Home's Recent has it first; opening it leaves Home
        if sub.is_none() {
            self.shell.home_opened(path);
        }
        if activate {
            self.shell.home.shown = false;
        }
        let opened = self.active;
        if !activate {
            self.activate(was);
        }
        Some(opened)
    }

    /// File > New: an untitled Forge part in a tab of its own, saved where asked on its first
    /// Save.
    pub fn new_document(&mut self) -> usize {
        self.new_typed_document(DocKind::Part)
    }
    pub(super) fn new_typed_document(&mut self, kind: DocKind) -> usize {
        self.shell.home.shown = false;
        if !self.docs.is_empty() {
            self.sync_tab();
            let mut st = Box::<DocState>::default();
            self.swap_state(&mut st);
            self.docs[self.active].state = Some(st);
            self.after_switch();
        }
        let n = 1 + self.docs.iter().filter(|d| d.path.is_none()).count();
        let prefix = match kind {
            DocKind::Pcb => "Board",
            DocKind::SymbolLibrary => "Symbols",
            DocKind::Schematic => "Schematic",
            _ => "Part",
        };
        let name = format!("{prefix}{n}.fg");
        let mut d = OpenDoc::new(None, None);
        d.title = name.clone();
        self.docs.push(d);
        self.active = self.docs.len() - 1;
        if kind == DocKind::Pcb {
            self.shell.pcb = Some(
                crate::shell::pcb::Editor::open(None, crate::shell::pcb::NEW_BOARD.into()).expect("new PCB"),
            );
            self.shell.name = name;
            self.shell.tab = 0;
            self.sync_tab();
            return self.active;
        }
        if matches!(kind, DocKind::SymbolLibrary | DocKind::Schematic) {
            let src = if kind == DocKind::SymbolLibrary {
                "symbol_library\n"
            } else {
                forge_lang::schematic::NEW_SCHEMATIC
            };
            self.shell.electronics = Some(
                crate::shell::electronics::Editor::open(None, src.into()).expect("new electronics document"),
            );
            self.shell.name = name;
            self.shell.tab = 0;
            self.sync_tab();
            return self.active;
        }
        let gpu = crate::fg::gpu_of(&self.device, &self.queue, &self.adapter);
        let waker = self.waker.clone();
        let waker: Arc<dyn Fn() + Send + Sync> = Arc::new(move || waker());
        let s = crate::fg::Session::new(None, String::new(), Some(gpu), waker);
        self.shell.fg = Some(crate::shell::fg::FgPanel {
            file: name.clone(),
            ..Default::default()
        });
        self.fg = Some(s);
        self.shell.name = name;
        self.sync_tab();
        self.active
    }

    /// Where the host's dialog said an untitled document goes: written there, its tab named so.
    pub fn save_as(&mut self, path: &str) {
        self.shell.home_opened(path);
        let saved = if let Some(e) = &mut self.shell.pcb {
            Some(e.save(path))
        } else {
            self.shell.electronics.as_mut().map(|e| e.save(path))
        };
        if let Some(saved) = saved {
            match saved {
                Ok(()) => {
                    self.shell.name = name_of(path);
                    self.docs[self.active].path = Some(path.into());
                    self.shell.status = format!("Saved {path}");
                    self.sync_tab();
                    self.versions_saved(path, None);
                }
                Err(why) => self.shell.status = why,
            }
            return;
        }
        if let Some(d) = &mut self.shell.dwgdoc {
            d.save_as(path);
            self.shell.name = d.name.clone();
            if let Some(o) = self.docs.get_mut(self.active) {
                o.path = d.path.clone();
            }
            self.sync_tab();
            return;
        }
        if self.fea.is_some() {
            self.fea_save_to(path);
            self.sync_tab();
            return;
        }
        let Some(s) = &mut self.fg else { return };
        s.path = Some(path.to_string());
        let name = name_of(path);
        self.shell.name = name.clone();
        if let Some(p) = &mut self.shell.fg {
            p.file = name;
        }
        if let Some(d) = self.docs.get_mut(self.active) {
            d.path = Some(path.to_string());
        }
        self.fg_save();
    }

    /// Brings this tab's document to the window: its own view, camera, browser and undo, as left.
    pub fn activate(&mut self, i: usize) {
        if i == self.active || i >= self.docs.len() {
            return;
        }
        self.sync_tab();
        let mut st = self.docs[i].state.take().expect("an idle document's state");
        self.swap_state(&mut st);
        self.docs[self.active].state = Some(st);
        self.active = i;
        self.after_switch();
        self.came_up();
        self.sync_tab();
        if self.fea.is_some() {
            (self.waker)();
        }
    }

    /// The active document marked as used now; its picture made again if it was let go; others'
    /// let go past the cap.
    fn came_up(&mut self) {
        let now = self.docs.iter().map(|d| d.used).max().unwrap_or(0) + 1;
        let gpu = crate::fg::gpu_of(&self.device, &self.queue, &self.adapter);
        let d = &mut self.docs[self.active];
        d.used = now;
        if std::mem::take(&mut d.evicted)
            && let Some(s) = &mut self.fg
        {
            s.regpu(gpu);
        }
        loop {
            let idle: Vec<usize> = (0..self.docs.len())
                .filter(|&i| {
                    i != self.active
                        && self.docs[i].state.as_ref().is_some_and(|s| {
                            (s.gui.view.is_some() && s.gui.fg.is_some())
                                || s.gui.fea.as_ref().is_some_and(super::gui_fea::Session::resident)
                        })
                })
                .collect();
            if idle.len() < RESIDENT_VIEWS {
                return;
            }
            let Some(&i) = idle.iter().min_by_key(|&&i| self.docs[i].used) else {
                return;
            };
            let d = &mut self.docs[i];
            d.evicted = true;
            let st = d.state.as_mut().expect("an idle document's state");
            if let Some(session) = &mut st.gui.fea {
                session.evict();
            }
            st.gui.fg_view = None;
            st.shell.view_tex = None;
            if let Some(v) = st.gui.view.take() {
                st.gui.fg_keep_camera = Some(v.nav.camera);
                self.egui.free_texture(&v.tex);
            }
        }
    }

    /// What was mid-gesture in the window is for the document that went.
    fn after_switch(&mut self) {
        let s = &mut self.shell;
        s.marking = None;
        s.window_box = None;
        s.cube_menu = None;
        s.close_ask = None;
        self.captured = false;
        self.mark_held = None;
        if let Some(v) = &mut self.view {
            v.dirty = true;
        }
        // Pastel changed while this document was away: its parts as the setting has them now
        if self.view.is_some() && self.tinted_pastel.is_some_and(|p| p != self.shell.view.pastel) {
            self.part_colours();
        }
    }

    /// Closes a tab, asking first (in the window) if it has changes not saved.
    pub fn request_close(&mut self, i: usize) {
        if i >= self.docs.len() {
            return;
        }
        if i == self.active {
            self.sync_tab();
        }
        if self.docs[i].dirty {
            self.activate(i);
            self.shell.close_ask = Some(self.active);
        } else {
            self.close_document(i, false);
        }
    }

    /// Closes a tab, saving it first if `save`; its neighbour comes up if it was the active one.
    pub fn close_document(&mut self, i: usize, save: bool) {
        if i >= self.docs.len() {
            return;
        }
        self.shell.close_ask = None;
        if i != self.active {
            if save {
                self.activate(i);
                return self.close_document(self.active, true);
            }
            let gone = self.docs.remove(i);
            if i < self.active {
                self.active -= 1;
            }
            if let Some(st) = gone.state {
                self.drop_state(*st);
            }
            self.sync_tab();
            return;
        }
        if save {
            self.fg_save();
            if let Some(session) = self.fea.as_mut().filter(|s| s.saving()) {
                session.close_when_saved();
            }
            if self.fg.as_ref().is_some_and(|s| s.dirty())
                || self.fea.as_ref().is_some_and(|s| s.dirty())
                || self.shell.pcb.as_ref().is_some_and(|e| e.dirty())
                || self.shell.electronics.as_ref().is_some_and(|e| e.dirty())
            {
                return;
            }
        }
        let mut gone = DocState::default();
        if self.docs.len() == 1 {
            self.swap_state(&mut gone);
            self.docs.clear();
            self.active = 0;
            self.after_switch();
        } else {
            let next = if i + 1 < self.docs.len() { i + 1 } else { i - 1 };
            self.activate(next);
            gone = *self.docs.remove(i).state.expect("an idle document's state");
            if i < self.active {
                self.active -= 1;
            }
        }
        self.drop_state(gone);
        self.sync_tab();
    }

    /// A closed document's GPU picture goes with it.
    fn drop_state(&mut self, st: DocState) {
        if let Some(v) = &st.gui.view {
            self.egui.free_texture(&v.tex);
        }
    }

    /// Acknowledge exactly one structural save, including when its tab is idle.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn store_study_result(&mut self, ticket: u32, error: Option<&str>) {
        for i in 0..self.docs.len() {
            let active = i == self.active;
            let session = if active {
                self.fea.as_mut()
            } else {
                self.docs[i].state.as_mut().and_then(|s| s.gui.fea.as_mut())
            };
            let Some(session) = session else { continue };
            let Some((saved, close)) = session.save_completed(ticket, error) else {
                continue;
            };
            let path = session.path.clone();
            let dirty = session.dirty();
            let status = session.status().to_owned();
            if active {
                self.fea_sync();
            } else if let Some(state) = &mut self.docs[i].state {
                state.shell.status = status;
            }
            self.docs[i].dirty = dirty;
            if saved {
                let status = self.shell.status.clone();
                self.versions_saved(&path, None);
                if !active {
                    self.shell.status = status;
                }
            }
            if close {
                self.close_document(i, false);
            } else {
                self.sync_tab();
            }
            return;
        }
    }

    /// A tab dragged to another place in the strip.
    pub fn move_document(&mut self, from: usize, to: usize) {
        if from >= self.docs.len() || to >= self.docs.len() || from == to {
            return;
        }
        let d = self.docs.remove(from);
        self.docs.insert(to, d);
        self.active = match self.active {
            a if a == from => to,
            a if from < a && a <= to => a - 1,
            a if to <= a && a < from => a + 1,
            a => a,
        };
        self.shell.close_ask = None;
        self.sync_tab();
    }

    /// The active tab's name and unsaved mark as its document has them; the strip's tabs.
    pub(super) fn sync_tab(&mut self) {
        if let Some(d) = self.docs.get_mut(self.active) {
            if d.path.is_none() && self.fg.as_ref().is_some_and(|s| s.path.is_none()) {
                // an untitled one keeps the name it was given
                self.shell.name.clone_from(&d.title);
            } else if !self.shell.name.is_empty() {
                d.title = self.shell.name.clone();
            }
            d.dirty = self.fg.as_ref().is_some_and(|s| s.dirty())
                || self.shell.pcb.as_ref().is_some_and(|e| e.dirty())
                || self.shell.electronics.as_ref().is_some_and(|e| e.dirty())
                || self.fea.as_ref().is_some_and(|s| s.dirty());
            d.kind = if self.shell.pcb.is_some() {
                DocKind::Pcb
            } else if let Some(e) = &self.shell.electronics {
                if e.library() {
                    DocKind::SymbolLibrary
                } else {
                    DocKind::Schematic
                }
            } else if self.shell.dwgdoc.is_some() {
                DocKind::Dwg
            } else if self.shell.drawing.is_some() {
                DocKind::Drawing
            } else if self.shell.urdf.is_some() {
                DocKind::Urdf
            } else if self.shell.cam.is_some() {
                DocKind::Machining
            } else if self.fea.is_some() {
                DocKind::Structural
            } else if self.shell.fg.as_ref().is_some_and(|p| p.assembly) {
                DocKind::Assembly
            } else if !self.fg_sheets.is_empty() {
                DocKind::SheetMetal
            } else {
                DocKind::Part
            };
            if let Some(p) = self.fg.as_ref().and_then(|s| s.path.clone()) {
                d.path = Some(p);
            }
            if let Some(s) = &self.fea {
                d.path = Some(s.path.clone());
            }
        }
        self.shell.doc_tabs = self
            .docs
            .iter()
            .map(|d| crate::shell::docs::DocTab {
                title: d.title.clone(),
                dirty: d.dirty,
                kind: d.kind,
                path: d.path.clone(),
            })
            .collect();
        self.shell.active_doc = self.active;
    }

    /// The strip's and the keys' asks.
    pub(super) fn doc_cmd(&mut self, c: crate::shell::docs::DocCmd) {
        use crate::shell::docs::DocCmd;
        let n = self.docs.len();
        match c {
            DocCmd::Switch(i) => self.activate(i),
            DocCmd::Next if n > 1 => self.activate((self.active + 1) % n),
            DocCmd::Prev if n > 1 => self.activate((self.active + n - 1) % n),
            DocCmd::Next | DocCmd::Prev => {}
            DocCmd::Close(i) => self.request_close(i),
            DocCmd::CloseActive => self.request_close(self.active),
            DocCmd::CloseNow(i, save) => self.close_document(i, save),
            DocCmd::Move(a, b) => self.move_document(a, b),
        }
    }

    /// The tabs' and keys' asks of this frame.
    pub(super) fn docs_asked(&mut self) {
        for c in std::mem::take(&mut self.doc_later) {
            self.doc_cmd(c);
        }
    }

    /// A file moved (Rename or Move): its tab now names the new place, the open document too.
    pub(super) fn moved_file(&mut self, from: &str, to: &str) {
        let Some(i) = self.docs.iter().position(|d| d.is(from, None)) else {
            return;
        };
        self.docs[i].path = Some(to.to_string());
        if i == self.active {
            if let Some(s) = &mut self.fg {
                s.path = Some(to.to_string());
            }
            let name = name_of(to);
            self.shell.name = name.clone();
            if let Some(p) = &mut self.shell.fg {
                p.file = name;
                p.path = to.to_string();
            }
            self.sync_tab();
        }
    }

    /// The tab of a file that's gone (a made file the agent's Undo moved aside): closed, not
    /// saved.
    pub(super) fn close_file(&mut self, path: &str) {
        if let Some(i) = self.docs.iter().position(|d| d.is(path, None)) {
            self.close_document(i, false);
        }
    }

    /// Files the chrome asked to open (a new drawing, a part from its assembly): each in its tab.
    pub(super) fn open_asked(&mut self) {
        for (from, to) in std::mem::take(&mut self.shell.moved_paths) {
            self.moved_file(&from, &to);
        }
        for p in std::mem::take(&mut self.shell.open_paths) {
            self.open_document(&p, true);
        }
        for (p, b) in std::mem::take(&mut self.shell.open_blocks) {
            self.open_drawing_block(&p, &b);
        }
    }
}

/// A file as last seen: its length, when it was written, and its content's hash (two writes in
/// one tick of the file clock, the same length, still differ); None: not there.
type Seen = Option<(u64, std::time::SystemTime, u128)>;

/// Past this a file is told apart by its length and time alone.
const HASH_MAX: u64 = 16 << 20;

/// O_NOFOLLOW and O_NONBLOCK (the values differ by platform): a name that is a link is not
/// opened, and a pipe swapped in after the check does not hold the open.
#[cfg(unix)]
const NOFOLLOW: i32 = if cfg!(any(target_os = "macos", target_os = "ios", target_os = "freebsd")) {
    0x100 | 0x4
} else if cfg!(any(target_arch = "aarch64", target_arch = "arm")) {
    0o100000 | 0o4000
} else {
    0o400000 | 0o4000
};

/// A regular file's text, never more than `max` bytes of it; nothing for a link, a device, a
/// folder, or a file swapped in between the look and the open.
fn read_file(p: &Path, max: u64) -> Option<Vec<u8>> {
    use std::io::Read;
    let checked = forge_dirs::fs::symlink_metadata(p).ok()?;
    if !checked.is_file() {
        return None;
    }
    let mut o = forge_dirs::fs::OpenOptions::new();
    o.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut o, NOFOLLOW);
    let f = o.open(p).ok()?;
    let held = f.metadata().ok()?;
    if !held.is_file() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (held.dev(), held.ino()) != (checked.dev(), checked.ino()) {
            return None;
        }
    }
    let mut b = vec![];
    f.take(max).read_to_end(&mut b).ok()?;
    Some(b)
}

fn look(p: &Path) -> Seen {
    let m = forge_dirs::fs::symlink_metadata(p).ok()?;
    if !m.is_file() {
        return None;
    }
    let hash = read_file(p, HASH_MAX).map_or(0, |b| crate::cache::hash(&[&b]));
    Some((m.len(), m.modified().ok()?, hash))
}

/// What `import()` reads beside a part: another system's model file, or a closed mesh, by its
/// extension.
pub const MODEL_EXTS: &[&str] = &[
    "step", "stp", "brep", "igs", "iges", "x_t", "x_b", "xmt_txt", "xmt_bin", "stl", "3mf", "obj",
];

pub(crate) fn is_model_file(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|x| x.to_str())
        .is_some_and(|x| MODEL_EXTS.contains(&x.to_ascii_lowercase().as_str()))
}

/// The part that opens a model file: `STEM.fg` beside it, `body = import("FILE")`, as
/// `forgecad import` writes. One that already imports it is opened again; a name taken by another
/// file takes the next (`STEM_2.fg`). Written through `files`, so nothing is ever written over.
pub(crate) fn model_part(path: &str) -> Result<String, String> {
    let p = Path::new(path);
    // a model that isn't there: said by its own name, before any part is made for it
    if !forge_dirs::fs::is_file(p) {
        let name = p
            .file_name()
            .map_or(path.into(), |n| n.to_string_lossy().into_owned());
        return Err(format!("{name}: no such file"));
    }
    let dir = p
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let file = p
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("the file has no name")?;
    if file.contains(['"', '\\', '|']) {
        return Err(format!("{file}: a name a part can quote is needed"));
    }
    let stem: String = file
        .split('.')
        .next()
        .unwrap_or("part")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let stem = if stem.is_empty() { "part".to_string() } else { stem };
    let text = format!("# {file}, opened\nbody = import(\"{file}\")\n");
    let mut t = forge_lang::files::DiskTree::new(dir);
    for n in 1..100 {
        let name = if n == 1 {
            format!("{stem}.fg")
        } else {
            format!("{stem}_{n}.fg")
        };
        let at = dir.join(&name);
        // one that imports this file already: open it again
        if let Ok(old) = forge_dirs::fs::read_to_string(&at)
            && old.contains(&format!("import(\"{file}\")"))
        {
            return Ok(at.to_string_lossy().into_owned());
        }
        match forge_lang::files::plan_write(&t, vec![(name.clone(), text.clone().into_bytes())]) {
            Ok(plan) => {
                forge_lang::files::apply(&mut t, &plan).map_err(|e| e.text())?;
                return Ok(at.to_string_lossy().into_owned());
            }
            Err(forge_lang::files::FileError::Exists { .. }) => continue,
            Err(e) => return Err(e.text()),
        }
    }
    Err(format!("{stem}.fg and the next 98 names are taken"))
}

/// The folder a document's reads are watched inside, and the Files dialogs' project: the
/// repository it's in (the nearest folder up with a `.git`), in the page its project
/// (`/project/NAME`), else its own folder.
pub(crate) fn root_of(path: &str) -> Option<PathBuf> {
    let dir = folder_of(path)?;
    let repo = dir
        .ancestors()
        .find(|a| {
            let git = a.join(".git");
            if forge_dirs::fs::is_file(git.join("HEAD")) {
                return true;
            }
            // A linked worktree points at its recorded git directory. An empty marker in a
            // parent must not expand this document's watcher to neighboring projects.
            read_file(&git, 8192)
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .is_some_and(|line| {
                    line.trim_end_matches(['\r', '\n'])
                        .strip_prefix("gitdir: ")
                        .is_some_and(|target| {
                            !target.is_empty() && forge_dirs::fs::is_file(a.join(target).join("HEAD"))
                        })
                })
        })
        .map(Path::to_path_buf);
    // in the page, a project is a folder of `/project` (its history needn't have begun)
    let page = || {
        cfg!(target_arch = "wasm32")
            .then(|| {
                dir.ancestors()
                    .find(|a| a.parent() == Some(Path::new("/project")))
            })
            .flatten()
            .map(Path::to_path_buf)
    };
    Some(repo.or_else(page).unwrap_or(dir))
}

/// The .fg files in a folder (not below it): where an agent's new part shows up.
fn fg_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = forge_dirs::fs::read_dir(dir) else {
        return vec![];
    };
    let mut out: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "fg") && forge_dirs::fs::is_file(p))
        .collect();
    out.sort();
    out
}

fn folder_of(path: &str) -> Option<PathBuf> {
    forge_dirs::fs::canonicalize(path)
        .ok()?
        .parent()
        .map(Path::to_path_buf)
}

/// What's watched: each open document's file and what its last build read, and the folders
/// the documents are in.
#[derive(Clone, Default)]
struct Watched {
    files: Vec<PathBuf>,
    dirs: Vec<PathBuf>,
    structural: Vec<(String, Arc<forge_lang::deps::Deps>)>,
}

impl PartialEq for Watched {
    fn eq(&self, other: &Self) -> bool {
        self.files == other.files
            && self.dirs == other.dirs
            && self.structural.len() == other.structural.len()
            && self.structural.iter().zip(&other.structural).all(
                |((path, deps), (other_path, other_deps))| {
                    path == other_path && (Arc::ptr_eq(deps, other_deps) || deps == other_deps)
                },
            )
    }
}

/// Observe the study alias as well as what its current target holds.
#[derive(Clone, PartialEq)]
struct StructuralSight {
    target: Option<PathBuf>,
    file: Seen,
    inputs_current: bool,
}

/// What it all looked like: each file, each folder's .fg files, and structural bindings.
#[derive(Clone, Default, PartialEq)]
struct Sight {
    files: HashMap<PathBuf, Seen>,
    dirs: HashMap<PathBuf, Vec<PathBuf>>,
    structural: HashMap<String, StructuralSight>,
}

fn sight(w: &Watched) -> Sight {
    Sight {
        files: w.files.iter().map(|p| (p.clone(), look(p))).collect(),
        dirs: w.dirs.iter().map(|d| (d.clone(), fg_in(d))).collect(),
        structural: w
            .structural
            .iter()
            .map(|(path, dependencies)| {
                let target = forge_dirs::fs::canonicalize(path).ok();
                let file = target.as_deref().and_then(look);
                (
                    path.clone(),
                    StructuralSight {
                        target,
                        file,
                        // A native study's primary CAD input may itself be an alias or
                        // an absolute path elsewhere. Use the same binding and content
                        // rules as the worker rather than the CAD tabs' project watcher.
                        inputs_current: dependencies.current(),
                    },
                )
            })
            .collect(),
    }
}

/// What the open documents read on disk, as last looked at; a thread that wakes the window when
/// any of it changes.
#[derive(Default)]
pub struct Watch {
    seen: Sight,
    /// What's watched, shared with the thread.
    watched: Arc<std::sync::Mutex<Watched>>,
    /// The thread saw a change since the last look.
    changed: Arc<std::sync::atomic::AtomicBool>,
    started: bool,
    /// An agent's turn is going on: a new .fg in an open document's folder opens in a tab.
    pub agent: bool,
}

impl Watch {
    /// The thread, once: it looks every half second and wakes the window on a change.
    fn start(&mut self, waker: Waker) {
        if self.started {
            return;
        }
        self.started = true;
        // the browser's files change only through the app (or the server's API: see `storage`)
        #[cfg(target_arch = "wasm32")]
        let _ = waker;
        #[cfg(not(target_arch = "wasm32"))]
        let (watched, changed) = (self.watched.clone(), self.changed.clone());
        #[cfg(not(target_arch = "wasm32"))]
        let _ = std::thread::Builder::new()
            .name("forge-watch".into())
            .spawn(move || {
                let mut was: Option<(Watched, Sight)> = None;
                loop {
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    let w = watched.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    let now = sight(&w);
                    if was.as_ref().is_some_and(|(ww, s)| *ww == w && *s != now) {
                        changed.store(true, std::sync::atomic::Ordering::Relaxed);
                        waker();
                    }
                    was = Some((w, now));
                }
            });
    }
}

impl Gui {
    /// An agent's turn began or ended: while it goes on, a .fg it makes beside an open document
    /// opens in a tab of its own and comes up.
    pub fn agent_turn(&mut self, on: bool) {
        if on {
            // what's there already is not new
            self.check_files();
        }
        self.watch.agent = on;
    }

    /// A document's own file and what its last build read.
    fn reads_of(&self, i: usize) -> Vec<PathBuf> {
        let pcb = if i == self.active {
            self.shell.pcb.as_ref()
        } else {
            self.docs[i].state.as_ref().and_then(|s| s.shell.pcb.as_ref())
        };
        if let Some(p) = pcb {
            return p.dependencies();
        }
        let elec = if i == self.active {
            self.shell.electronics.as_ref()
        } else {
            self.docs[i]
                .state
                .as_ref()
                .and_then(|s| s.shell.electronics.as_ref())
        };
        if let Some(e) = elec {
            return e.dependencies();
        }
        let (fg, dwg) = if i == self.active {
            (self.fg.as_ref(), self.shell.drawing.as_ref())
        } else {
            let Some(st) = self.docs[i].state.as_ref() else {
                return vec![];
            };
            (st.gui.fg.as_ref(), st.shell.drawing.as_ref())
        };
        let mut out: Vec<PathBuf> = vec![];
        if let Some(s) = fg {
            out.extend(crate::plat::lock(&s.deps).iter().cloned());
        }
        if let Some(d) = dwg {
            out.extend(crate::plat::lock(&d.deps).iter().cloned());
        }
        out
    }

    /// Each document's own file and the dependencies that its build may watch.
    pub fn watched_files(&self) -> Vec<PathBuf> {
        let watched = self.watched();
        let mut files = watched.files;
        for (path, deps) in watched.structural {
            files.push(PathBuf::from(path));
            files.extend(deps.paths().map(Path::to_path_buf));
        }
        files.sort();
        files.dedup();
        files
    }

    fn watched(&self) -> Watched {
        let mut files: Vec<PathBuf> = vec![];
        let mut dirs: Vec<PathBuf> = vec![];
        let mut structural = vec![];
        for (i, d) in self.docs.iter().enumerate() {
            let Some(p) = d.path.as_deref() else { continue };
            let fea = if i == self.active {
                self.fea.as_ref()
            } else {
                d.state.as_ref().and_then(|s| s.gui.fea.as_ref())
            };
            if let Some(session) = fea {
                dirs.extend(folder_of(p));
                structural.push((session.path.clone(), session.dependencies.clone()));
                continue;
            }
            let Ok(own) = forge_dirs::fs::canonicalize(p) else {
                continue;
            };
            files.push(own);
            dirs.extend(folder_of(p));
            // what it read, only inside its root
            if let Some(root) = root_of(p) {
                files.extend(self.reads_of(i).into_iter().filter(|r| r.starts_with(&root)));
            }
        }
        files.sort();
        files.dedup();
        dirs.sort();
        dirs.dedup();
        Watched {
            files,
            dirs,
            structural,
        }
    }

    /// The frame's look at the disk: when the thread saw something change, or what's watched did.
    pub(super) fn watch_frame(&mut self) {
        let w = self.watched();
        let moved = {
            let mut shared = self.watch.watched.lock().unwrap_or_else(|e| e.into_inner());
            let moved = *shared != w;
            *shared = w;
            moved
        };
        if !self.docs.is_empty() {
            self.watch.start(self.waker.clone());
        }
        if self
            .watch
            .changed
            .swap(false, std::sync::atomic::Ordering::Relaxed)
            || moved
        {
            self.check_files();
        }
    }

    /// Looks at what the open documents read: a document changed on disk (and not here) reads
    /// it again; one whose parts, models or imports changed builds again; a new .fg made in an
    /// agent's turn opens. The file watch calls this; so do saves, at once.
    pub fn check_files(&mut self) {
        let w = self.watched();
        let now = sight(&w);
        let was = std::mem::replace(&mut self.watch.seen, now.clone());
        // a file newly watched (a build read it first now) is what it is, not a change
        let changed: Vec<PathBuf> = now
            .files
            .iter()
            .filter(|(p, s)| was.files.get(*p).is_some_and(|old| old != *s))
            .map(|(p, _)| p.clone())
            .collect();
        // new in a folder looked in before: made since
        let mut made: Vec<PathBuf> = now
            .dirs
            .iter()
            .filter_map(|(d, list)| Some((list, was.dirs.get(d)?)))
            .flat_map(|(list, old)| {
                list.iter()
                    .filter(|p| !old.contains(p))
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .collect();
        made.sort();
        for p in &changed {
            self.file_changed(p);
        }
        for i in 0..self.docs.len() {
            let fea = if i == self.active {
                self.fea.as_mut()
            } else {
                self.docs[i].state.as_mut().and_then(|s| s.gui.fea.as_mut())
            };
            let Some(session) = fea else { continue };
            let Some(new) = now.structural.get(&session.path) else {
                continue;
            };
            if was
                .structural
                .get(&session.path)
                .is_some_and(|old| old.target != new.target || old.file != new.file)
            {
                let text = new
                    .target
                    .as_deref()
                    .and_then(|p| read_file(p, forge_lang::asm::LIMIT))
                    .and_then(|utf8| String::from_utf8(utf8).ok());
                session.file_changed(new.target.clone(), text.as_deref());
            }
            if !new.inputs_current && !session.dependencies.is_empty() {
                session.dependencies = Default::default();
                session.rebuild();
            }
        }
        if self.watch.agent {
            for p in made {
                let p = p.to_string_lossy().into_owned();
                // the agent's tab says what it wrote; the watch opens it if the tab didn't
                if !self.docs.iter().any(|d| d.is(&p, None)) {
                    self.open_document(&p, true);
                }
            }
        }
    }

    /// The drawing up wrote its file (a drawing block's edit writes its .fg): every other tab of
    /// that file reads it again now, not when the watch next looks.
    pub(super) fn drawing_wrote(&mut self) {
        let Some(d) = self.shell.drawing.as_mut().filter(|d| d.wrote) else {
            return;
        };
        d.wrote = false;
        if let Ok(p) = forge_dirs::fs::canonicalize(&d.path) {
            self.file_changed(&p);
        }
    }

    /// One file changed on disk: the document it is made again from it, and those that read it
    /// built again.
    fn file_changed(&mut self, file: &Path) {
        let text = read_file(file, forge_lang::asm::LIMIT).and_then(|b| String::from_utf8(b).ok());
        for i in 0..self.docs.len() {
            let Some(path) = self.docs[i].path.clone() else {
                continue;
            };
            let own = forge_dirs::fs::canonicalize(&path).is_ok_and(|p| p == file);
            // in an agent's turn its own writes come through its tab, as one labelled undo step
            if own && self.watch.agent {
                continue;
            }
            let inside = root_of(&path).is_some_and(|r| file.starts_with(r));
            let reads = !own && inside && self.reads_of(i).iter().any(|r| r == file);
            if own || reads {
                let pcb = if i == self.active {
                    self.shell.pcb.as_mut()
                } else {
                    self.docs[i].state.as_mut().and_then(|s| s.shell.pcb.as_mut())
                };
                if let Some(p) = pcb {
                    p.reload(own, text.as_deref());
                    continue;
                }
                let e = if i == self.active {
                    self.shell.electronics.as_mut()
                } else {
                    self.docs[i]
                        .state
                        .as_mut()
                        .and_then(|s| s.shell.electronics.as_mut())
                };
                if let Some(e) = e {
                    e.reload(own, text.as_deref());
                    continue;
                }
            }
            let name = self.docs[i].title.clone();
            let (session, drawing, status) = self.doc_parts(i);
            if own {
                let Some(text) = &text else { continue };
                if let Some(s) = session {
                    if s.saved == *text {
                        continue;
                    }
                    // a drawing block written from its tab: into the unsaved text, Save writes both
                    if s.dirty()
                        && let Some(m) = forge_lang::drawing::block::merge(&s.saved, &s.src, text)
                    {
                        s.merged(text.clone(), m);
                        *status = format!("{name}: the drawing's edit is in your unsaved changes");
                    } else if s.dirty() {
                        *status = format!(
                            "{name} changed on disk: your changes here are kept, Save writes over it"
                        );
                    } else {
                        s.reload(text.clone());
                        *status = format!("{name} changed on disk: read again");
                    }
                } else if let Some(d) = drawing
                    && d.src != *text
                {
                    d.reload(text.clone());
                }
            } else if reads {
                if let Some(s) = session {
                    s.rebuild();
                } else if let Some(d) = drawing {
                    d.reload(d.src.clone());
                }
            }
        }
    }

    /// A document's build, drawing and status line, active or idle.
    pub(super) fn doc_parts(
        &mut self,
        i: usize,
    ) -> (
        Option<&mut crate::fg::Session>,
        Option<&mut crate::shell::drawing::DrawingEnv>,
        &mut String,
    ) {
        if i == self.active {
            return (
                self.fg.as_mut(),
                self.shell.drawing.as_mut(),
                &mut self.shell.status,
            );
        }
        let st = self.docs[i].state.as_mut().expect("an idle document's state");
        (
            st.gui.fg.as_mut(),
            st.shell.drawing.as_mut(),
            &mut st.shell.status,
        )
    }
}

#[cfg(all(test, unix))]
mod structural_watch_tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn structural_watch_clone_shares_snapshots_and_compares_replacements_by_value() {
        let path = "study.fg".to_owned();
        let original = Watched {
            structural: vec![(path.clone(), Arc::default())],
            ..Default::default()
        };
        let mut revised = original.clone();
        assert!(Arc::ptr_eq(&original.structural[0].1, &revised.structural[0].1));
        assert!(original == revised);
        revised.structural[0].1 = Arc::default();
        assert!(!Arc::ptr_eq(&original.structural[0].1, &revised.structural[0].1));
        assert!(original == revised);
        revised.structural[0].0 = "other-study.fg".to_owned();
        assert!(original != revised);
    }

    #[test]
    fn document_watch_root_requires_a_real_repository_or_linked_worktree() {
        let base = forge_dirs::temp_dir().join(format!("forge-watch-root-{}", forge_dirs::process_id()));
        let project = base.join("project");
        let child = project.join("models");
        let external = base.join("worktree-metadata");
        std::fs::create_dir_all(&child).unwrap();
        std::fs::create_dir_all(&external).unwrap();
        let doc = child.join("study.fg");
        std::fs::write(&doc, "structural").unwrap();
        let marker = project.join(".git");
        std::fs::write(&marker, "").unwrap();
        assert_eq!(root_of(doc.to_str().unwrap()).unwrap(), child);
        std::fs::write(&marker, "gitdir: ../worktree-metadata\n").unwrap();
        assert_eq!(root_of(doc.to_str().unwrap()).unwrap(), child);
        std::fs::write(external.join("HEAD"), "ref: refs/heads/topic\n").unwrap();
        assert_eq!(root_of(doc.to_str().unwrap()).unwrap(), project);
        std::fs::remove_file(&marker).unwrap();
        std::fs::create_dir(&marker).unwrap();
        assert_eq!(root_of(doc.to_str().unwrap()).unwrap(), child);
        std::fs::write(marker.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        assert_eq!(root_of(doc.to_str().unwrap()).unwrap(), project);
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn structural_watch_follows_a_link_to_a_changed_external_source() {
        let base =
            forge_dirs::temp_dir().join(format!("forge-structural-watch-{}", forge_dirs::process_id()));
        let project = base.join("project");
        let external = base.join("external");
        forge_dirs::fs::create_dir_all(&project).unwrap();
        forge_dirs::fs::create_dir_all(&external).unwrap();
        let study = project.join("study.fg");
        let alias = project.join("source.fg");
        let part = external.join("source.fg");
        forge_dirs::fs::write(&study, "structural\n").unwrap();
        let changed = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let write = |text: &str| {
            forge_dirs::fs::write(&part, text).unwrap();
            forge_dirs::fs::File::options()
                .write(true)
                .open(&part)
                .unwrap()
                .set_modified(changed)
                .unwrap();
        };
        write("shared x = 1\n");
        std::os::unix::fs::symlink(&part, &alias).unwrap();
        // Both an authored external path and an alias must be watched using the
        // preview loader's semantics, even when the write preserves size and time.
        let watch = forge_lang::deps::watch();
        for source in [&alias, &part] {
            forge_lang::deps::read_source(source).unwrap();
        }
        let dependencies = watch.done();
        let study = study.to_str().unwrap().to_owned();
        let w = Watched {
            structural: vec![(study.clone(), Arc::new(dependencies))],
            ..Default::default()
        };
        let baseline = sight(&w);
        assert!(baseline.structural[&study].inputs_current);
        write("shared x = 2\n");
        let revised = sight(&w);
        assert!(!revised.structural[&study].inputs_current);
        assert!(baseline != revised);
        forge_dirs::fs::remove_dir_all(base).unwrap();
    }
}
