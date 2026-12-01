//! Structural study text and its revision-bound preview, owned by the document tab.
use super::gui_fea_assembly_view::solids as solid_assembly;
use super::{Gui, LastBuilt, Waker, gui_fea_assembly_view, gui_fea_solid_view, gui_fea_view, name_of};
use forge_fea_lang::solid::{calculix::Comparison, results::Results};
use forge_fea_lang::{AssemblyCache, AssemblyPreview, Preview};
use forge_lang::deps::{self, Deps};
#[cfg(not(target_arch = "wasm32"))]
use std::io::Write as _;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    sync::atomic::{AtomicU32, Ordering},
    sync::mpsc::{self, Receiver, TryRecvError},
};

pub(super) fn is_structural(source: &str) -> bool {
    use forge_lang::syntax::{self, Expr, ExprKind, StmtKind};
    if !source.contains("structural") {
        return false;
    }
    if let Ok(program) = syntax::parse(source) {
        return matches!(
            program.first().map(|s| &s.kind),
            Some(StmtKind::Expr(Expr { kind: ExprKind::Name(name), .. })) if name == "structural"
        );
    }
    // Keep a recognisable structural document in its own tab after a syntax error.
    source
        .lines()
        .map(|line| line.split_once('#').map_or(line, |(code, _)| code))
        .flat_map(|line| line.split(';'))
        .map(str::trim)
        .find(|line| !line.is_empty())
        == Some("structural")
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Mode {
    #[default]
    Shell,
    Assembly,
    SolidAssembly,
    Solid,
}
impl Mode {
    fn from_source(source: &str) -> Option<Self> {
        use forge_lang::syntax::{self, StmtKind};
        let program = syntax::parse(source).ok()?;
        let has = |field: &str| {
            program
                .iter()
                .any(|stmt| matches!(&stmt.kind, StmtKind::Assign { name, .. } if name == field))
        };
        Some(if has("assembly") && has("solid_studies") {
            Self::SolidAssembly
        } else if has("assembly") {
            Self::Assembly
        } else if has("domain") {
            Self::Solid
        } else {
            Self::Shell
        })
    }

    fn preparing(self) -> &'static str {
        match self {
            Self::SolidAssembly => "Preparing solid assembly meshes",
            Self::Assembly => "Preparing assembly shell meshes",
            Self::Shell => "Preparing shell mesh",
            Self::Solid => "Preparing solid mesh",
        }
    }
}

enum Prepared {
    Shell(Box<Preview>),
    Assembly(AssemblyPreview),
    SolidAssembly(Box<solid_assembly::Document>),
    Solid(Box<gui_fea_solid_view::Document>),
    Retry,
}

struct Completed {
    revision: u64,
    result: Result<Prepared, String>,
    dependencies: Deps,
    cache: Option<AssemblyCache>,
}

#[derive(Default)]
#[cfg_attr(not(any(test, target_arch = "wasm32")), allow(dead_code))]
enum Persistence {
    #[default]
    Idle,
    Saving {
        ticket: u32,
        undo: Vec<String>,
        redo: Vec<String>,
        close: bool,
    },
    Conflict(String),
}

fn next_save_ticket() -> u32 {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    if cfg!(target_arch = "wasm32") {
        NEXT.fetch_add(1, Ordering::Relaxed)
    } else {
        0
    }
}

pub(crate) struct Session {
    pub(super) path: String,
    pub(super) source: String,
    pub(super) preview: Option<Preview>,
    pub(super) solid: Option<gui_fea_solid_view::Document>,
    pub(super) solid_assembly: Option<solid_assembly::Document>,
    pub(super) solid_assembly_inspector: solid_assembly::SolidInspector,
    pub(super) solid_inspector: gui_fea_solid_view::Inspector,
    pub(super) assembly_preview: Option<AssemblyPreview>,
    pub(super) assembly_issues: Vec<String>,
    pub(super) status: String,
    pub(super) error: Option<String>,
    pub(super) pending: bool,
    pub(super) revision: u64,
    pub(super) shell_jobs_started: u64,
    pub(super) inspector: gui_fea_view::Inspector,
    pub(super) assembly_inspector: gui_fea_assembly_view::Inspector,
    pub(super) dependencies: Arc<Deps>,
    split_origin: Option<(usize, usize)>,
    announced: String,
    saved: String,
    saved_target: Option<PathBuf>,
    persistence: Persistence,
    undo: Vec<String>,
    redo: Vec<String>,
    job: Option<(u64, Receiver<Completed>)>,
    /// A running solve of the solid study, by revision.
    solve: Option<(u64, Receiver<Result<Results, String>>)>,
    /// The solved fields of the solid study, by the revision they are for, and how long it took.
    pub(super) results: Option<(u64, Arc<Results>, f64)>,
    pub(super) solving: bool,
    /// A running CalculiX comparison, by revision, and the last one's answer.
    compare: Option<(u64, Receiver<Result<Comparison, String>>)>,
    pub(super) comparison: Option<(u64, Comparison)>,
    pub(super) comparing: bool,
    /// Whether a CalculiX program can be run here (never in the browser).
    pub(super) calculix: bool,
    mode: Mode,
    assembly_cache: Option<AssemblyCache>,
}

impl Session {
    fn new(path: &str, text: &str) -> Self {
        let (undo, redo) = forge_lang::undo::history(Path::new(path), text).unwrap_or_default();
        let mode = Mode::from_source(text).unwrap_or_default();
        Self {
            path: path.into(),
            source: text.into(),
            preview: None,
            solid: None,
            solid_assembly: None,
            solid_assembly_inspector: Default::default(),
            solid_inspector: Default::default(),
            assembly_preview: None,
            assembly_issues: Vec::new(),
            status: mode.preparing().into(),
            error: None,
            pending: true,
            revision: 1,
            shell_jobs_started: 0,
            inspector: Default::default(),
            assembly_inspector: Default::default(),
            dependencies: Default::default(),
            split_origin: None,
            announced: String::new(),
            saved: text.into(),
            saved_target: forge_dirs::fs::canonicalize(path).ok(),
            persistence: Default::default(),
            undo,
            redo,
            job: None,
            solve: None,
            results: None,
            solving: false,
            compare: None,
            comparison: None,
            comparing: false,
            calculix: forge_fea_lang::solid::calculix::program().is_some(),
            mode,
            assembly_cache: None,
        }
    }

    pub(super) fn is_solid_assembly(&self) -> bool {
        self.mode == Mode::SolidAssembly
    }

    pub(super) fn is_assembly(&self) -> bool {
        self.mode == Mode::Assembly
    }

    pub(super) fn is_solid(&self) -> bool {
        self.mode == Mode::Solid
    }

    pub(super) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub(super) fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub(super) fn dirty(&self) -> bool {
        self.source != self.saved || !matches!(self.persistence, Persistence::Idle)
    }

    pub(super) fn status(&self) -> &str {
        match &self.persistence {
            Persistence::Idle => &self.status,
            Persistence::Saving { .. } => "Saving structural study…",
            Persistence::Conflict(why) => why,
        }
    }

    pub(super) fn saving(&self) -> bool {
        matches!(self.persistence, Persistence::Saving { .. })
    }

    pub(super) fn close_when_saved(&mut self) {
        if let Persistence::Saving { close, .. } = &mut self.persistence {
            *close = true;
        }
    }

    pub(super) fn resident(&self) -> bool {
        self.preview.is_some()
            || self.solid_assembly.is_some()
            || self.solid.is_some()
            || self.assembly_preview.is_some()
            || self.assembly_cache.is_some()
            || self.job.is_some()
    }

    pub(super) fn evict(&mut self) {
        self.job = None;
        self.inspector = Default::default();
        self.solid_assembly_inspector = Default::default();
        self.solid_inspector = Default::default();
        self.assembly_inspector = Default::default();
        self.assembly_cache = None;
        if self.error.is_none() {
            self.rebuild();
        }
    }

    pub(super) fn rebuild(&mut self) {
        self.split_origin = None;
        self.preview = None;
        self.solid = None;
        self.solid_assembly = None;
        self.solid_assembly_inspector = Default::default();
        self.assembly_preview = None;
        self.assembly_issues.clear();
        if let Some(mode) = Mode::from_source(&self.source) {
            if mode != Mode::Assembly {
                self.assembly_cache = None;
            }
            self.mode = mode;
        }
        self.error = None;
        self.pending = true;
        self.revision += 1;
        self.status = self.mode.preparing().into();
    }

    fn failed(&mut self, why: String) {
        self.preview = None;
        self.solid = None;
        self.solid_assembly = None;
        self.solid_assembly_inspector = Default::default();
        self.assembly_preview = None;
        self.assembly_issues.clear();
        self.pending = false;
        self.status.clone_from(&why);
        self.error = Some(why);
    }

    pub(super) fn file_changed(&mut self, target: Option<PathBuf>, text: Option<&str>) {
        let Some(text) = text else {
            self.revision += 1;
            self.failed(format!("{} could not be read", self.path));
            self.dependencies = Arc::default();
            return;
        };
        if text == self.saved && target == self.saved_target && self.error.is_none() {
            return;
        }
        if self.dirty() {
            if self.error.is_some() && !self.pending {
                self.rebuild();
            }
            self.status = format!("{} changed on disk. Use Save As to keep your draft.", self.path);
            return;
        }
        self.saved_target = target;
        self.saved = text.into();
        self.edit(text.into());
        if !self.pending {
            self.rebuild();
        }
    }

    fn record_edit(&mut self, text: String) {
        self.undo.push(std::mem::replace(&mut self.source, text));
        self.redo.clear();
    }

    fn edit(&mut self, text: String) {
        if text != self.source {
            self.record_edit(text);
            self.rebuild();
        }
    }

    fn undo(&mut self) {
        if let Some(text) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.source, text));
            self.rebuild();
        }
    }

    fn redo(&mut self) {
        if let Some(text) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.source, text));
            self.rebuild();
        }
    }

    fn save(&mut self, path: &str) -> Result<(), String> {
        if self.saving() {
            return Err("A save is waiting for project storage".into());
        }
        let target = forge_dirs::fs::canonicalize(path).ok();
        let current = path == self.path || (target.is_some() && target == self.saved_target);
        let destination = if current {
            if let Persistence::Conflict(why) = &self.persistence {
                return Err(why.clone());
            }
            let stale = || format!("{} changed on disk. Use Save As to keep your draft.", self.path);
            let target = target
                .filter(|t| Some(t) == self.saved_target.as_ref())
                .ok_or_else(stale)?;
            if !forge_dirs::fs::read_to_string(&target).is_ok_and(|text| text == self.saved)
                || forge_dirs::fs::canonicalize(&self.path).as_ref().ok() != Some(&target)
            {
                return Err(stale());
            }
            target
        } else {
            if forge_dirs::fs::exists(path) {
                return Err(format!("{path} already exists. Choose a new path for Save As."));
            }
            PathBuf::from(path)
        };
        let ticket = next_save_ticket();
        #[cfg(target_arch = "wasm32")]
        crate::webapp::submit_study_write(&destination, self.source.as_bytes(), ticket);
        #[cfg(not(target_arch = "wasm32"))]
        if current {
            forge_dirs::fs::write(destination, &self.source).map_err(|why| format!("{path}: {why}"))?;
        } else {
            let mut copy = forge_dirs::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(destination)
                .map_err(|why| format!("{path}: {why}"))?;
            copy.write_all(self.source.as_bytes())
                .and_then(|()| copy.flush())
                .map_err(|why| format!("{path}: {why}"))?;
        }
        self.saved.clone_from(&self.source);
        if self.path != path {
            self.path = path.into();
            self.saved_target = forge_dirs::fs::canonicalize(path).ok();
            self.dependencies = Arc::default();
            self.rebuild();
        }
        if ticket != 0 {
            self.persistence = Persistence::Saving {
                ticket,
                undo: self.undo.clone(),
                redo: self.redo.clone(),
                close: false,
            };
        } else {
            self.persistence = Persistence::Idle;
            forge_lang::undo::keep(Path::new(path), &self.undo, &self.source, &self.redo)
                .map_err(|why| format!("Saved {path} · undo history: {why}"))?;
        }
        Ok(())
    }

    #[cfg(any(test, target_arch = "wasm32"))]
    pub(super) fn save_completed(&mut self, ticket: u32, error: Option<&str>) -> Option<(bool, bool)> {
        if !matches!(self.persistence, Persistence::Saving { ticket: pending, .. } if pending == ticket) {
            return None;
        }
        let Persistence::Saving {
            undo, redo, close, ..
        } = std::mem::take(&mut self.persistence)
        else {
            unreachable!("checked for pending save")
        };
        if let Some(why) = error {
            self.persistence = Persistence::Conflict(format!(
                "Could not save {}: {why}. Use Save As to keep your draft.",
                self.path
            ));
            return Some((false, false));
        }
        self.saved_target = forge_dirs::fs::canonicalize(&self.path).ok();
        self.status = match forge_lang::undo::keep(Path::new(&self.path), &undo, &self.saved, &redo) {
            Ok(()) if self.dirty() => format!("Saved {} · newer edits unsaved", self.path),
            Ok(()) => format!("Saved {}", self.path),
            Err(why) => format!("Saved {} · undo history: {why}", self.path),
        };
        Some((true, close && !self.dirty()))
    }

    fn clean_study_current(&mut self) -> bool {
        // Drafts are intentionally prepared from their unsaved text. A clean
        // study must still name the file and bytes opened by this tab.
        if self.dirty() {
            return true;
        }
        let target = forge_dirs::fs::canonicalize(&self.path).ok();
        let text = target
            .as_deref()
            .and_then(|p| forge_dirs::fs::read_to_string(p).ok());
        if target == self.saved_target && text.as_deref() == Some(&self.saved) {
            return true;
        }
        self.file_changed(target, text.as_deref());
        false
    }

    fn publish_shell(&mut self, preview: Preview) {
        self.status = preview.quality_issue.clone().unwrap_or_else(|| {
            format!(
                "Shell mesh ready · {} elements",
                super::gui_fea_view::grouped(preview.mesh.triangles.len())
            )
        });
        self.pending = false;
        self.preview = Some(preview);
    }

    fn edit_edge(
        &mut self,
        revision: u64,
        operation: forge_fea_lang::ShellEdgeEdit,
        element: usize,
        edge: usize,
    ) {
        if revision != self.revision || self.pending || self.error.is_some() || !self.clean_study_current() {
            return;
        }
        let Some(mut preview) = self.preview.take() else {
            return;
        };
        // The kernel checks the CAD bindings and bytes immediately before committing.
        // The document owns the authored path, which can also change during that preparation.
        let result = forge_fea_lang::apply_edge_edit(&mut preview, &self.source, operation, element, edge);
        if !self.clean_study_current() {
            return;
        }
        match result {
            Ok(text) => {
                self.record_edit(text);
                self.revision += 1;
                self.publish_shell(preview);
            }
            Err(_) if !preview.dependencies.current() => self.rebuild(),
            Err(why) => {
                self.preview = Some(preview);
                self.status = why;
            }
        }
    }

    /// Start solving the solid study at this revision, in the background.
    fn start_solve(&mut self, wake: &Waker) {
        let Some(doc) = self.solid.as_ref() else { return };
        let p = &doc.preview;
        let mesh = forge_fea_lang::solid::results::Mesh {
            points: p.domain.mesh.points.clone(),
            cells: p.domain.mesh.cells.clone(),
            fixed: p.domain.mesh.fixed.clone(),
            loaded: p.domain.mesh.loaded.clone(),
        };
        let study = p.study.clone();
        let restraints = p.domain.restraints.clone();
        let (tx, rx) = mpsc::channel();
        self.solve = Some((self.revision, rx));
        self.solving = true;
        self.status = "Solving…".into();
        let wake = wake.clone();
        crate::plat::spawn("forge-fea-solve", move || {
            let start = crate::plat::Instant::now();
            let result = forge_fea_lang::solid::results::solve_mesh(&study, &mesh, restraints.as_ref()).map(
                |mut r| {
                    r.seconds = start.elapsed().as_secs_f64();
                    r
                },
            );
            let _ = tx.send(result);
            wake();
        });
    }

    fn poll_solve(&mut self) {
        let Some((asked, rx)) = &self.solve else { return };
        let asked = *asked;
        let outcome = match rx.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Some(Err("The solve ended without a result".into())),
        };
        self.solve = None;
        self.solving = false;
        if asked != self.revision {
            return;
        }
        match outcome {
            Some(Ok(r)) => {
                let seconds = r.seconds;
                self.status = format!("Solved in {seconds:.1} s");
                self.results = Some((asked, Arc::new(r), seconds));
            }
            Some(Err(why)) => self.status = format!("Solve failed · {why}"),
            None => {}
        }
    }

    /// Run CalculiX on the solid study's deck, in the background, and compare with the results
    /// of this revision.
    fn start_compare(&mut self, wake: &Waker) {
        let Some(doc) = self.solid.as_ref() else { return };
        let Some((_, ours, _)) = self.results.as_ref().filter(|r| r.0 == self.revision) else {
            return;
        };
        let ours = ours.clone();
        let p = &doc.preview;
        let mesh = forge_fea_lang::solid::results::Mesh {
            points: p.domain.mesh.points.clone(),
            cells: p.domain.mesh.cells.clone(),
            fixed: p.domain.mesh.fixed.clone(),
            loaded: p.domain.mesh.loaded.clone(),
        };
        let study = p.study.clone();
        let restraints = p.domain.restraints.clone();
        let (tx, rx) = mpsc::channel();
        self.compare = Some((self.revision, rx));
        self.comparing = true;
        self.status = "Running CalculiX…".into();
        let wake = wake.clone();
        crate::plat::spawn("forge-fea-calculix", move || {
            let _ = tx.send(forge_fea_lang::solid::calculix::run(
                &study,
                &mesh,
                restraints.as_ref(),
                &ours,
            ));
            wake();
        });
    }

    /// Write the current results as `STEM_report.md` beside the study (in the browser, also
    /// offered as a download); its path.
    fn save_report(&mut self) -> Result<String, String> {
        let doc = self.solid.as_ref().ok_or("No solid study")?;
        let (_, r, _) = self
            .results
            .as_ref()
            .filter(|r| r.0 == self.revision)
            .ok_or("Solve first")?;
        let study = Path::new(&self.path);
        let stem = study
            .file_stem()
            .map_or_else(|| "study".into(), |s| s.to_string_lossy().into_owned());
        let title = study
            .file_name()
            .map_or_else(|| self.path.clone(), |s| s.to_string_lossy().into_owned());
        let calculix = self
            .comparison
            .as_ref()
            .filter(|c| c.0 == self.revision)
            .map(|c| &c.1);
        let text = forge_fea_lang::solid::results::report(
            &title,
            &doc.preview.study,
            &doc.preview.domain.mesh,
            r,
            calculix,
        );
        let path = study.with_file_name(format!("{stem}_report.md"));
        forge_dirs::fs::write(&path, &text).map_err(|why| format!("{}: {why}", path.display()))?;
        #[cfg(target_arch = "wasm32")]
        crate::webapp::download(&format!("{stem}_report.md"), text.as_bytes());
        Ok(path.display().to_string())
    }

    fn poll_compare(&mut self) {
        let Some((asked, rx)) = &self.compare else { return };
        let asked = *asked;
        let outcome = match rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("CalculiX ended without a result".into()),
        };
        self.compare = None;
        self.comparing = false;
        if asked != self.revision {
            return;
        }
        match outcome {
            Ok(c) => {
                self.status = format!("CalculiX finished in {:.1} s", c.seconds);
                self.comparison = Some((asked, c));
            }
            Err(why) => self.status = format!("CalculiX comparison failed · {why}"),
        }
    }

    fn poll(&mut self, wake: &Waker) {
        self.poll_solve();
        self.poll_compare();
        if let Some((asked, job)) = &self.job {
            match job.try_recv() {
                Ok(done) => {
                    self.job = None;
                    // A superseded assembly still returns its reusable definition
                    // cache. The next update revalidates every candidate against
                    // the latest authored inputs; its earlier scene is discarded.
                    if self.is_assembly() {
                        self.assembly_cache = done.cache;
                    }
                    if self.pending && self.revision == done.revision {
                        // Includes files first discovered by this job, before the tab could watch
                        // them. A pending result may never publish against different CAD bytes.
                        if !matches!(&done.result, Ok(Prepared::Retry))
                            && done.dependencies.current()
                            && self.clean_study_current()
                        {
                            self.dependencies = Arc::new(done.dependencies);
                            match done.result {
                                Ok(Prepared::Shell(preview)) => self.publish_shell(*preview),
                                Ok(Prepared::Solid(doc)) => {
                                    let count = doc.preview.domain.mesh.cells.len();
                                    self.status = match self.split_origin.take() {
                                        Some((id, before)) => {
                                            format!("Split Tet10 {} · {before} → {count} elements", id + 1)
                                        }
                                        None => format!(
                                            "Solid mesh ready · {} Tet10 elements",
                                            super::gui_fea_view::grouped(count)
                                        ),
                                    };
                                    if let Some(issue) = &doc.preview.quality_issue {
                                        self.status.push_str(&format!(" · {issue}"));
                                    }
                                    self.pending = false;
                                    self.solid = Some(*doc);
                                }
                                Ok(Prepared::SolidAssembly(doc)) => {
                                    self.assembly_issues = doc
                                        .scene
                                        .definitions
                                        .iter()
                                        .filter_map(|d| {
                                            d.preview
                                                .quality_issue
                                                .as_ref()
                                                .map(|issue| format!("{} · {issue}", d.label))
                                        })
                                        .collect();
                                    self.status = format!(
                                        "Solid assembly ready · {} occurrences · {} definitions",
                                        doc.scene.occurrences.len(),
                                        doc.scene.definitions.len()
                                    );
                                    self.solid_assembly = Some(*doc);
                                    self.pending = false;
                                }
                                Ok(Prepared::Assembly(preview)) => {
                                    self.assembly_issues = preview
                                        .definitions
                                        .iter()
                                        .filter_map(|definition| {
                                            let reason = definition.preview.quality_issue.as_ref()?;
                                            Some(format!(
                                                "{} · {} · Open the shell study to inspect the worst element and adjust mesh controls.",
                                                definition.label, reason
                                            ))
                                        })
                                        .collect();
                                    self.status = format!(
                                        "Assigned shell geometry · {} assigned · {} unassigned · {} reference · {} suppressed",
                                        preview.occurrences.len(),
                                        preview.unassigned,
                                        preview.reference,
                                        preview.suppressed,
                                    );
                                    self.pending = false;
                                    if !self.assembly_issues.is_empty() {
                                        self.status.push_str(&format!(
                                            " · {} definitions below the quality threshold",
                                            self.assembly_issues.len()
                                        ));
                                    }
                                    self.assembly_preview = Some(preview);
                                }
                                Ok(Prepared::Retry) => unreachable!("retry handled before publication"),
                                Err(why) => self.failed(why),
                            }
                            self.revision += 1;
                        }
                    }
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    let asked = *asked;
                    self.job = None;
                    if self.pending && self.revision == asked {
                        self.failed("The mesh job ended without a result".into());
                        self.revision += 1;
                    }
                }
            }
        }
        if !self.pending {
            return;
        }
        if self.mode == Mode::Shell {
            self.shell_jobs_started += 1;
        }
        let (tx, rx) = mpsc::channel();
        self.job = Some((self.revision, rx));
        // Resolve relative study inputs just as the CLI does, from the authored
        // path. A study symlink may live in a different directory from its target.
        let path = PathBuf::from(&self.path);
        let source = self.source.clone();
        let revision = self.revision;
        let wake = wake.clone();
        let mode = self.mode;
        let mut cache = self
            .is_assembly()
            .then(|| self.assembly_cache.take().unwrap_or_default());
        crate::plat::spawn("forge-fea-preview", move || {
            let watch = deps::watch();
            let result = if let Some(cache) = cache.as_mut() {
                cache
                    .update_current(&path, &source)
                    .map(|preview| preview.map_or(Prepared::Retry, Prepared::Assembly))
            } else if mode == Mode::SolidAssembly {
                forge_fea_lang::assembly::solid_scene(&path, &source)
                    .and_then(solid_assembly::Document::new)
                    .map(Box::new)
                    .map(Prepared::SolidAssembly)
            } else if mode == Mode::Solid {
                forge_fea_lang::solid::prepare(&path, &source)
                    .and_then(gui_fea_solid_view::Document::new)
                    .map(Box::new)
                    .map(Prepared::Solid)
            } else {
                forge_fea_lang::preview(&path, &source)
                    .map(Box::new)
                    .map(Prepared::Shell)
            };
            let dependencies = watch.done();
            let _ = tx.send(Completed {
                revision,
                result,
                dependencies,
                cache,
            });
            wake();
        });
    }
}

impl Gui {
    pub(super) fn open_fea(&mut self, path: &str, text: &str) -> bool {
        let session = Session::new(path, text);
        self.shell.status.clone_from(&session.status);
        self.fea = Some(session);
        self.shell.fea_open = true;
        self.shell.name = name_of(path);
        (self.waker)();
        true
    }

    pub(super) fn fea_host(&mut self) {
        let Some(session) = &mut self.fea else { return };
        session.poll(&self.waker);
        self.fea_sync();
    }

    pub(super) fn fea_sync(&mut self) {
        let Some(session) = &mut self.fea else { return };
        if session.status() != session.announced {
            session.announced = session.status().to_owned();
            self.shell.status.clone_from(&session.announced);
        }
        if self
            .last_built
            .as_ref()
            .is_none_or(|build| build.seq != session.revision)
        {
            let quality = session
                .preview
                .as_ref()
                .and_then(|p| p.quality_issue.as_ref())
                .or_else(|| session.solid.as_ref()?.preview.quality_issue.as_ref());
            self.last_built = Some(LastBuilt {
                seq: session.revision,
                checked: !session.pending,
                ok: ((session.preview.is_some() || session.solid.is_some()) && quality.is_none())
                    || ((session.assembly_preview.is_some() || session.solid_assembly.is_some())
                        && session.assembly_issues.is_empty()),
                measure: None,
                issues: session
                    .error
                    .iter()
                    .chain(quality)
                    .chain(&session.assembly_issues)
                    .cloned()
                    .collect(),
                first_error: None,
            });
            // the study's first issue, as the Issues window lists it (a study has no features)
            if let Some(b) = &mut self.last_built
                && !b.ok
            {
                b.first_error = b.issues.first().map(|t| (None, t.clone()));
            }
        }
    }

    pub(super) fn fea_action(&mut self, action: gui_fea_view::Action) {
        use gui_fea_view::Action;
        let Some(session) = &mut self.fea else { return };
        match action {
            Action::SetHoleSize(value) => match forge_fea_lang::set_hole_size(&session.source, value) {
                Ok(text) => session.edit(text),
                Err(why) => session.status = why,
            },
            Action::SolidSize(field, value, revision) => {
                if session.revision == revision && session.solid.is_some() && session.clean_study_current() {
                    match forge_fea_lang::solid::set_size(&session.source, field, value) {
                        Ok(text) => session.edit(text),
                        Err(why) => session.status = why,
                    }
                }
            }
            Action::SolidCase(name, revision) => {
                if session.revision == revision && session.solid.is_some() && session.clean_study_current() {
                    match forge_fea_lang::solid::set_active_case(&session.source, &name) {
                        Ok(text) => session.edit(text),
                        Err(why) => session.status = why,
                    }
                }
            }
            Action::SplitTet(cell, revision) => {
                if session.revision == revision
                    && session.clean_study_current()
                    && let Some(doc) = session.solid.as_ref()
                {
                    if !doc.preview.dependencies.current() {
                        session.rebuild();
                    } else {
                        let before = doc.preview.domain.mesh.cells.len();
                        match forge_fea_lang::solid_edit::append_split(
                            &session.source,
                            &doc.preview.domain.mesh,
                            cell,
                        ) {
                            Ok(text) => {
                                session.edit(text);
                                session.split_origin = Some((cell, before));
                            }
                            Err(why) => session.status = why,
                        }
                    }
                }
            }
            Action::EditEdge {
                operation,
                revision,
                element,
                edge,
            } => session.edit_edge(revision, operation, element, edge),
            Action::AddControl(control, revision) => {
                if session.revision == revision && session.clean_study_current() {
                    match forge_fea_lang::mesh_control::append(&session.source, &control) {
                        Ok(text) => session.edit(text),
                        Err(why) => session.status = why,
                    }
                }
            }
            Action::Solve(revision) => {
                if session.revision == revision && !session.solving && session.solid.is_some() {
                    session.start_solve(&self.waker);
                }
            }
            Action::CompareCalculix(revision) => {
                if session.revision == revision && !session.comparing && session.calculix {
                    session.start_compare(&self.waker);
                }
            }
            Action::SaveReport(revision) => {
                if session.revision == revision {
                    session.status = match session.save_report() {
                        Ok(path) => format!("Saved report {path}"),
                        Err(why) => format!("Report not saved · {why}"),
                    };
                }
            }
            Action::RemoveControl(index, revision) => {
                if session.revision == revision && session.clean_study_current() {
                    match forge_fea_lang::mesh_control::remove(&session.source, index) {
                        Ok(text) => session.edit(text),
                        Err(why) => session.status = why,
                    }
                }
            }
            Action::Undo => session.undo(),
            Action::Redo => session.redo(),
            Action::Save => {
                let path = session.path.clone();
                self.fea_save_to(&path);
            }
            Action::OpenDocument(path) => {
                self.open_document(&path, true);
            }
        }
        self.fea_sync();
        (self.waker)();
    }

    pub(super) fn fea_save_to(&mut self, path: &str) {
        let Some(session) = &mut self.fea else { return };
        match session.save(path) {
            Ok(()) => {
                self.shell.name = name_of(path);
                if !session.saving() {
                    session.status = format!("Saved {path}");
                    self.versions_saved(path, None);
                }
            }
            Err(why) => session.status = why,
        }
        self.fea_sync();
        self.check_files();
        (self.waker)();
    }

    /// Read-only inspector state for the browser's normal UI test surface.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn fea_state(&self) -> forge_agent::json::Json {
        match self.fea.as_ref() {
            Some(session) if session.is_solid_assembly() => solid_assembly::ui_state(session),
            Some(session) if session.is_assembly() => gui_fea_assembly_view::ui_state(session),
            Some(session) if session.is_solid() => gui_fea_solid_view::ui_state(session),
            Some(session) => gui_fea_view::ui_state(session),
            None => forge_agent::json::Json::Null,
        }
    }

    /// The largest nodal von Mises stress of the solid study's current results, MPa.
    pub fn fea_solid_max_von_mises(&self) -> Option<f64> {
        let session = self.fea.as_ref()?;
        let (revision, r, _) = session.results.as_ref()?;
        (*revision == session.revision).then(|| r.von_mises.iter().fold(0., |m: f64, &v| m.max(v)))
    }

    /// The CalculiX comparison of the solid study's current results, if one has run.
    pub fn fea_solid_calculix(&self) -> Option<&Comparison> {
        let session = self.fea.as_ref()?;
        let (revision, c) = session.comparison.as_ref()?;
        (*revision == session.revision).then_some(c)
    }

    /// Fingerprint of the FE geometry published in the current editor tab.
    pub fn fea_mesh_signature(&self) -> Option<String> {
        let session = self.fea.as_ref().filter(|s| !s.pending && s.error.is_none())?;
        if let Some(doc) = &session.solid_assembly {
            Some(doc.scene.signature())
        } else if session.is_assembly() {
            session.assembly_preview.as_ref().map(AssemblyPreview::signature)
        } else if let Some(doc) = &session.solid {
            Some(doc.preview.signature())
        } else {
            session.preview.as_ref().map(Preview::signature)
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn fea_document(&self) -> Option<(&str, bool)> {
        self.fea.as_ref().map(|s| (s.path.as_str(), s.dirty()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_structural_headers_using_the_forge_grammar() {
        for text in [
            "structural#comment\npart = \"plate.fg\"",
            "structural; part = \"plate.fg\"",
            "# study\n\nstructural\npart = \"plate.fg\"",
        ] {
            assert!(forge_fea_lang::fields(&forge_lang::syntax::parse(text).unwrap()).is_ok());
            assert!(is_structural(text));
        }
        assert!(is_structural("structural\npart = \"unfinished"));
        assert!(!is_structural("structural = 2"));
        assert!(!is_structural("# structural\npart = \"plate.fg\""));
    }

    #[test]
    fn save_preserves_both_a_stale_draft_and_the_newer_file() {
        let dir = forge_dirs::temp_dir().join(format!("forge-fea-save-{}", forge_dirs::process_id()));
        forge_dirs::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("study.fg");
        let output = dir.join("draft.fg");
        let input = input.to_str().unwrap();
        let output = output.to_str().unwrap();
        forge_dirs::fs::write(input, "structural\nsize_mm = 1\n").unwrap();
        let mut session = Session::new(input, "structural\nsize_mm = 1\n");
        session.edit("structural\nsize_mm = 2\n".into());
        forge_dirs::fs::write(input, "structural\nsize_mm = 3\n").unwrap();
        assert!(session.save(input).unwrap_err().contains("changed on disk"));
        assert!(session.dirty());
        assert_eq!(
            forge_dirs::fs::read_to_string(input).unwrap(),
            "structural\nsize_mm = 3\n"
        );
        session.save(output).unwrap();
        assert!(!session.dirty());
        assert_eq!(
            forge_dirs::fs::read_to_string(output).unwrap(),
            "structural\nsize_mm = 2\n"
        );
        forge_dirs::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn failed_project_write_keeps_the_exact_draft_dirty_and_old_replies_are_ignored() {
        let dir = forge_dirs::temp_dir().join(format!("forge-fea-project-save-{}", forge_dirs::process_id()));
        forge_dirs::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("study.fg");
        let output = dir.join("copy.fg");
        let input = input.to_str().unwrap();
        let output = output.to_str().unwrap();
        let base = "structural\nsize_mm = 1\n";
        let attempted = "structural\nsize_mm = 2\n";
        let latest = "structural\nsize_mm = 3\n";
        forge_dirs::fs::write(input, base).unwrap();
        let mut session = Session::new(input, base);
        session.edit(attempted.into());
        // A browser has submitted this snapshot to storage. Its virtual file
        // must remain the last known stored copy until the reply comes back.
        session.saved = attempted.into();
        session.persistence = Persistence::Saving {
            ticket: 7,
            undo: session.undo.clone(),
            redo: session.redo.clone(),
            close: false,
        };
        session.close_when_saved();
        assert!(session.dirty());
        assert!(session.status().starts_with("Saving"));
        assert_eq!(session.save_completed(6, None), None);
        assert!(session.saving());
        session.edit(latest.into());
        assert_eq!(session.save_completed(7, Some("StaleBase")), Some((false, false)));
        assert_eq!(session.save_completed(7, None), None);
        assert!(session.dirty());
        assert!(session.status().contains("StaleBase") && session.status().contains("Save As"));
        assert!(session.save(input).is_err());
        assert_eq!(forge_dirs::fs::read_to_string(input).unwrap(), base);
        session.save(output).unwrap();
        assert_eq!(forge_dirs::fs::read_to_string(output).unwrap(), latest);
        assert!(!session.dirty());
        forge_dirs::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn restored_study_rebuilds_the_dirty_draft_without_loading_disk_text() {
        let mut session = Session::new("study.fg", "structural\nsize_mm = 1\n");
        let draft = "structural\nsize_mm = 2\n";
        session.edit(draft.into());
        session.file_changed(None, None);
        let lost_revision = session.revision;
        assert!(!session.pending);
        assert!(session.error.is_some());
        session.file_changed(Some(PathBuf::from("study.fg")), Some("structural\nsize_mm = 3\n"));
        assert!(session.pending && session.revision > lost_revision);
        assert!(session.error.is_none() && session.dirty());
        assert_eq!(session.source, draft);
    }

    #[test]
    fn retained_shell_publication_rejects_old_jobs_revisions_and_changed_parts() {
        use forge_fea_lang::ShellEdgeEdit::Split;
        let dir =
            forge_dirs::temp_dir().join(format!("forge-fea-retained-edit-{}", forge_dirs::process_id()));
        forge_dirs::fs::create_dir_all(&dir).unwrap();
        let study = dir.join("study.fg");
        let part = dir.join("shell_plate.fg");
        let source = include_str!("../../../examples/structural/shell_plate_study.fg");
        let cad = include_str!("../../../examples/structural/shell_plate.fg");
        forge_dirs::fs::write(&study, source).unwrap();
        forge_dirs::fs::write(&part, cad).unwrap();
        let mut session = Session::new(study.to_str().unwrap(), source);
        session.publish_shell(forge_fea_lang::preview(&study, source).unwrap());
        let old = session.revision;
        let (tx, rx) = mpsc::channel();
        session.job = Some((old, rx));
        session.edit_edge(old, Split, 167, 1);
        assert_eq!(session.revision, old + 1);
        let edited = session.source.clone();
        assert_ne!(edited, source);
        assert!(
            tx.send(Completed {
                revision: old,
                result: Err("obsolete preparation".into()),
                dependencies: Deps::default(),
                cache: None
            })
            .is_ok()
        );
        let wake: Waker = Arc::new(|| {});
        session.poll(&wake);
        session.edit_edge(old, Split, 167, 1);
        assert_eq!(session.undo, [source]);
        assert_eq!(session.source, edited);
        assert_eq!(
            session.preview.as_ref().unwrap().signature(),
            forge_fea_lang::preview(&study, &edited).unwrap().signature()
        );
        assert!(session.error.is_none() && !session.pending);
        forge_dirs::fs::write(&part, cad.replace("shared width = 60", "shared width = 64")).unwrap();
        session.edit_edge(session.revision, Split, 167, 1);
        assert!(session.preview.is_none() && session.pending);
        assert_eq!(session.source, edited);
        assert_eq!(session.undo, [source]);
        forge_dirs::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn mixed_assembly_generation_retries_even_with_current_dependencies() {
        let mut session = Session::new("study.fg", "structural; assembly = \"assembly.fg\"");
        session.edit("structural; assembly = \"new-assembly.fg\"".into());
        let revision = session.revision;
        let snapshot = session.dependencies.clone();
        let (send, receive) = mpsc::channel();
        assert!(
            send.send(Completed {
                revision,
                result: Ok(Prepared::Retry),
                dependencies: Deps::default(),
                cache: Some(AssemblyCache::default()),
            })
            .is_ok()
        );
        session.job = Some((revision, receive));
        let waker: Waker = Arc::new(|| {});
        session.poll(&waker);
        assert!(session.pending && session.job.is_some());
        assert!(session.error.is_none() && session.assembly_preview.is_none());
        assert!(Arc::ptr_eq(&snapshot, &session.dependencies));
    }

    #[test]
    fn obsolete_assembly_work_can_return_its_cache_but_cannot_replace_the_current_error() {
        let mut session = Session::new("study.fg", "structural; assembly = \"assembly.fg\"");
        assert!(session.is_assembly());
        let revision = session.revision;
        let (send, receive) = mpsc::channel();
        assert!(
            send.send(Completed {
                revision,
                result: Err("obsolete job".into()),
                dependencies: Deps::default(),
                cache: Some(AssemblyCache::default()),
            })
            .is_ok()
        );
        session.job = Some((revision, receive));
        session.file_changed(None, None);
        let waker: Waker = std::sync::Arc::new(|| {});
        session.poll(&waker);
        assert_eq!(session.error.as_deref(), Some("study.fg could not be read"));
        assert!(session.assembly_preview.is_none() && !session.pending);
        assert!(session.assembly_cache.is_some() && session.resident());
        session.evict();
        assert!(!session.resident() && !session.pending);
    }

    #[cfg(unix)]
    #[test]
    fn study_alias_uses_its_own_directory_and_save_refuses_retargeting() {
        let dir = forge_dirs::temp_dir().join(format!("forge-fea-alias-{}", forge_dirs::process_id()));
        let authors = dir.join("authors");
        let targets = dir.join("targets");
        forge_dirs::fs::create_dir_all(&authors).unwrap();
        forge_dirs::fs::create_dir_all(&targets).unwrap();
        let input = authors.join("study.fg");
        let old = targets.join("old.fg");
        let new = targets.join("new.fg");
        let source = "structural\npart = \"part.fg\"\nsheet = \"plate\"\nsize_mm = 2\nyoung_mpa = 210000\npoisson = 0.3\n";
        let part = "sketch plan(on: xy) { outline = rect(corner: (0, 0), size: (10, 10)) }\nplate = sheet(plan, t: 2, r: 2, bend: kfactor(ratio(0.4)))\n";
        forge_dirs::fs::write(&old, source).unwrap();
        forge_dirs::fs::write(&new, source).unwrap();
        forge_dirs::fs::write(authors.join("part.fg"), part).unwrap();
        std::os::unix::fs::symlink(&old, &input).unwrap();
        let input_str = input.to_str().unwrap();
        let mut session = Session::new(input_str, source);
        let waker: Waker = std::sync::Arc::new(|| {});
        session.poll(&waker);
        let (_, rx) = session.job.take().unwrap();
        let result = rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        let Prepared::Shell(preview) = result.result.unwrap() else {
            panic!("wrong preparation mode");
        };
        assert_eq!(preview.part, authors.join("part.fg"));
        session.edit(source.replace("size_mm = 2", "size_mm = 1"));
        forge_dirs::fs::remove_file(&input).unwrap();
        std::os::unix::fs::symlink(&new, &input).unwrap();
        assert!(session.save(input_str).unwrap_err().contains("changed on disk"));
        assert_eq!(forge_dirs::fs::read_to_string(old).unwrap(), source);
        assert_eq!(forge_dirs::fs::read_to_string(new).unwrap(), source);
        assert!(session.dirty());
        forge_dirs::fs::remove_dir_all(dir).unwrap();
    }
}
