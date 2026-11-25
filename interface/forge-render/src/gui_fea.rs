//! Structural study text and its revision-bound preview, owned by the document tab.
use super::{Gui, LastBuilt, Waker, gui_fea_view, name_of};
use forge_fea_lang::Preview;
use forge_lang::deps::{self, Deps};
#[cfg(not(target_arch = "wasm32"))]
use std::io::Write as _;
use std::{
    path::{Path, PathBuf},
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

struct Completed {
    revision: u64,
    result: Result<Preview, String>,
    dependencies: Deps,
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
    pub(super) status: String,
    pub(super) error: Option<String>,
    pub(super) pending: bool,
    pub(super) revision: u64,
    pub(super) inspector: gui_fea_view::Inspector,
    pub(super) dependencies: Deps,
    announced: String,
    saved: String,
    saved_target: Option<PathBuf>,
    persistence: Persistence,
    undo: Vec<String>,
    redo: Vec<String>,
    job: Option<(u64, Receiver<Completed>)>,
}

impl Session {
    fn new(path: &str, text: &str) -> Self {
        let (undo, redo) = forge_lang::undo::history(Path::new(path), text).unwrap_or_default();
        Self {
            path: path.into(),
            source: text.into(),
            preview: None,
            status: "Preparing shell mesh".into(),
            error: None,
            pending: true,
            revision: 1,
            inspector: Default::default(),
            dependencies: Default::default(),
            announced: String::new(),
            saved: text.into(),
            saved_target: forge_dirs::fs::canonicalize(path).ok(),
            persistence: Default::default(),
            undo,
            redo,
            job: None,
        }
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
        self.preview.is_some() || self.job.is_some()
    }

    pub(super) fn evict(&mut self) {
        self.job = None;
        self.inspector = Default::default();
        self.rebuild();
    }

    pub(super) fn rebuild(&mut self) {
        self.preview = None;
        self.error = None;
        self.pending = true;
        self.revision += 1;
        self.status = "Preparing shell mesh".into();
    }

    fn failed(&mut self, why: String) {
        self.preview = None;
        self.pending = false;
        self.status.clone_from(&why);
        self.error = Some(why);
    }

    pub(super) fn file_changed(&mut self, target: Option<PathBuf>, text: Option<&str>) {
        let Some(text) = text else {
            self.revision += 1;
            self.failed(format!("{} could not be read", self.path));
            self.dependencies.0.clear();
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

    fn edit(&mut self, text: String) {
        if text != self.source {
            self.undo.push(std::mem::replace(&mut self.source, text));
            self.redo.clear();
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
            self.dependencies = Deps::default();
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

    fn poll(&mut self, wake: &Waker) {
        if let Some((asked, job)) = &self.job {
            match job.try_recv() {
                Ok(done) => {
                    self.job = None;
                    if self.pending && self.revision == done.revision {
                        self.dependencies = done.dependencies;
                        // Includes files first discovered by this job, before the tab could watch
                        // them. A pending result may never publish against different CAD bytes.
                        if self.dependencies.current() && self.clean_study_current() {
                            match done.result {
                                Ok(preview) => {
                                    self.status = preview.quality_issue.clone().unwrap_or_else(|| {
                                        format!(
                                            "Shell mesh ready · {} elements",
                                            preview.mesh.triangles.len()
                                        )
                                    });
                                    self.pending = false;
                                    self.preview = Some(preview);
                                }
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
                        self.failed("The shell mesh job ended without a result".into());
                        self.revision += 1;
                    }
                }
            }
        }
        if !self.pending {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.job = Some((self.revision, rx));
        // Resolve relative study inputs just as the CLI does, from the authored
        // path. A study symlink may live in a different directory from its target.
        let path = PathBuf::from(&self.path);
        let source = self.source.clone();
        let revision = self.revision;
        let wake = wake.clone();
        crate::plat::spawn("forge-fea-preview", move || {
            let watch = deps::watch();
            let result = forge_fea_lang::preview(&path, &source);
            let dependencies = watch.done();
            let _ = tx.send(Completed {
                revision,
                result,
                dependencies,
            });
            wake();
        });
    }
}

impl Gui {
    pub(super) fn open_fea(&mut self, path: &str, text: &str) -> bool {
        self.fea = Some(Session::new(path, text));
        self.shell.fea_open = true;
        self.shell.name = name_of(path);
        self.shell.status = "Preparing shell mesh".into();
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
            let quality = session.preview.as_ref().and_then(|p| p.quality_issue.as_ref());
            self.last_built = Some(LastBuilt {
                seq: session.revision,
                checked: !session.pending,
                ok: session.preview.is_some() && quality.is_none(),
                measure: None,
                issues: session.error.iter().chain(quality).cloned().collect(),
            });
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
            Action::Undo => session.undo(),
            Action::Redo => session.redo(),
            Action::Save => {
                let path = session.path.clone();
                self.fea_save_to(&path);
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
        self.fea
            .as_ref()
            .map_or(forge_agent::json::Json::Null, gui_fea_view::ui_state)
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
        assert_eq!(result.result.unwrap().part, authors.join("part.fg"));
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
