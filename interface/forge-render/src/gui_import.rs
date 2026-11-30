//! File > Import's host side: a picked file's dialog put up, its import run in the background
//! (`plat::spawn`: a thread natively, a Web Worker in the threaded page, at once in the page with
//! none), its report shown, and its part files opened as any part is.

use super::Gui;
use crate::shell::import_ui::{ImportDlg, Stage};

impl Gui {
    /// A file picked for File > Import, natively: read, and its dialog up, its part files going to
    /// its own folder unless another is chosen.
    pub fn import_file(&mut self, path: &str) {
        let p = std::path::Path::new(path);
        let data = match forge_lang::deps::read_plain(p, crate::import::MAX_BYTES) {
            Ok(d) => d,
            Err(_) => {
                self.shell.status = format!(
                    "{}: not read (a plain file of at most {} MiB is needed)",
                    crate::import::base_name(path),
                    crate::import::MAX_BYTES >> 20
                );
                return;
            }
        };
        let dir = p
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .map_or_else(|| ".".to_string(), |d| d.display().to_string());
        self.import_bytes(path, data, dir, cfg!(target_arch = "wasm32"));
    }

    /// A file's bytes for File > Import (a page's picker hands them over): its dialog, its part
    /// files going to `dir` (`fixed`: no other folder can be chosen).
    pub fn import_bytes(&mut self, name: &str, data: Vec<u8>, dir: String, fixed: bool) {
        if self
            .shell
            .import
            .as_ref()
            .is_some_and(|d| matches!(d.stage, Stage::Asked | Stage::Running))
        {
            self.shell.status = "An import is running: its report comes up when it's done".into();
            return;
        }
        match ImportDlg::new(name, data, dir, fixed) {
            Ok(d) => {
                self.shell.status = format!("Import {}: choose what to bring in", d.file);
                self.shell.import = Some(d);
            }
            Err(why) => self.shell.status = why,
        }
    }

    /// The Import dialog's Choose…'s answer: its part files go here.
    pub fn import_folder(&mut self, dir: &str) {
        if let Some(d) = &mut self.shell.import
            && d.stage == Stage::Choose
        {
            d.dir = dir.to_string();
            d.look_in_folder();
        }
    }

    /// Each frame, before the window's drawn: an import asked for started (once its loading state
    /// has been drawn), one done taken in, its report shown and its part files opened.
    pub(super) fn import_frame(&mut self) {
        let Some(d) = &mut self.shell.import else {
            self.import_job = None;
            return;
        };
        if d.stage == Stage::Asked && !d.hold && (d.loading_drawn > 0 || d.hidden) {
            let job = d.job();
            d.stage = Stage::Running;
            let (tx, rx) = std::sync::mpsc::channel();
            self.import_job = Some(rx);
            let waker = self.waker.clone();
            crate::plat::spawn("forge-import", move || {
                let _ = tx.send(crate::import::run(&job));
                waker();
            });
        }
        let Some(got) = self.import_job.as_ref().and_then(|rx| rx.try_recv().ok()) else {
            return;
        };
        self.import_job = None;
        let Some(d) = &mut self.shell.import else { return };
        let open: Vec<String> = match &got {
            Ok(r) if d.open_after => r.parts.clone(),
            _ => Vec::new(),
        };
        self.shell.status = match &got {
            Ok(r) => r.summary.clone(),
            Err(e) => format!("Not imported: {e}"),
        };
        d.stage = Stage::Done(got);
        d.hidden = false;
        let said = self.shell.status.clone();
        // each part file in a tab of its own, as File > Open opens one; the first comes up
        for (k, p) in open.iter().enumerate() {
            self.open_document(p, k == 0);
        }
        // the report's words stay over whatever opening the parts said
        if !open.is_empty() && self.shell.status.is_empty() {
            self.shell.status = said;
        }
    }
}
