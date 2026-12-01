//! Manage's and File's asks of a schematic or board (`shell::eda::Cmd`): its exports, its source
//! schematic and its blank as a 3D part. The exports' bytes are made here, the same for the
//! desktop's file dialog, a page's download and a test's path.
use super::*;
use crate::shell::eda::Cmd;
use std::sync::Arc;

impl Gui {
    /// What an export writes: its file name, its bytes, and the words for the status bar after it
    /// ("Wrote fan-controller-fabrication.zip: 23 files: …").
    pub fn eda_export(&self, cmd: Cmd) -> Result<(String, Vec<u8>, String), String> {
        let stem = self.shell.name.trim_end_matches(".fg").to_owned();
        match cmd {
            Cmd::ExportFabrication => {
                let e = self.shell.pcb.as_ref().ok_or("Open a board first")?;
                let (zip, said) = e.fabrication_zip()?;
                Ok((format!("{stem}-fabrication.zip"), zip, said))
            }
            Cmd::ExportPdf => {
                let e = self.shell.electronics.as_ref().ok_or("Open a schematic first")?;
                let pdf = e.pdf()?;
                Ok((format!("{stem}.pdf"), pdf, "every sheet".into()))
            }
            _ => Err("not an export".into()),
        }
    }

    /// An export written where asked (the desktop's dialog, a test), said in the status bar.
    pub fn eda_export_to(&mut self, cmd: Cmd, path: &str) {
        self.shell.status = match self.eda_export(cmd) {
            Ok((_, bytes, said)) => match forge_dirs::fs::write(path, &bytes) {
                Ok(()) => format!("Wrote {path}: {said}"),
                Err(e) => format!("Not exported: can't write {path}: {e}"),
            },
            Err(e) => format!("Not exported: {e}"),
        };
    }

    /// Manage's links, done here; the exports go to the host for its file dialog or download.
    pub(super) fn eda(&mut self, cmd: Cmd) -> bool {
        match cmd {
            Cmd::OpenSchematic => {
                match self.shell.pcb.as_ref().and_then(|e| e.schematic_path()) {
                    Some(p) if forge_dirs::fs::read_to_string(&p).is_ok() => {
                        self.open_document(&p, true);
                    }
                    Some(p) => {
                        self.shell.status = format!("Can't open the board's schematic: {p} isn't there")
                    }
                    None => self.shell.status = "This board names no schematic".into(),
                }
                true
            }
            Cmd::BoardPart => {
                if let Some(e) = &self.shell.pcb {
                    let board = self.shell.name.clone();
                    let text = e.blank_part(&board);
                    let name = format!("{}-blank.fg", board.trim_end_matches(".fg"));
                    let t = e.thickness_mm();
                    self.new_part_from(name, text);
                    self.shell.status = format!(
                        "{board}'s blank as a part: its outline × {t:.3} mm. Components aren't modelled (footprints carry no 3D bodies). Save it to keep it"
                    );
                }
                true
            }
            Cmd::ExportFabrication | Cmd::ExportPdf => false,
        }
    }

    /// An untitled Forge part holding this text, in a document tab of its own.
    pub fn new_part_from(&mut self, name: String, text: String) -> usize {
        let at = self.new_typed_document(crate::shell::docs::DocKind::Part);
        let gpu = crate::fg::gpu_of(&self.device, &self.queue, &self.adapter);
        let waker = self.waker.clone();
        let waker: Arc<dyn Fn() + Send + Sync> = Arc::new(move || waker());
        self.fg = Some(crate::fg::Session::new(None, text, Some(gpu), waker));
        self.shell.fg = Some(crate::shell::fg::FgPanel {
            file: name.clone(),
            ..Default::default()
        });
        self.shell.name.clone_from(&name);
        self.docs[at].title = name;
        self.sync_tab();
        at
    }
}
