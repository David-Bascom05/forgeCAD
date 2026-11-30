//! File > Import's dialog: which bodies of a FreeCAD file, where their part files go, whether
//! they open after; then the import's loading state where its report will be, then the report
//! (what came in, what stopped or was refused and why, by the FreeCAD feature at fault). The
//! import itself runs in the background (`Gui::import_frame`, `crate::import::run`).

use super::Shell;
use super::fgasm::{dialog_frame, dialog_head};
use super::theme::{self, S1, S2, S3};
use crate::import::{Job, Kind, Outcome, Report};
use egui::{RichText, pos2, vec2};
use forge_import::fcstd::BodyInfo;
use std::sync::Arc;

/// How wide the dialog is (narrower where the window is).
const W: f32 = 440.0;

/// Where the import is.
#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    /// The choices are up.
    Choose,
    /// Import was pressed: the job starts on the next frame (after its loading state is drawn).
    Asked,
    /// The job is out.
    Running,
    /// Its report, or why the file would not import.
    Done(Result<Report, String>),
}

/// One body offered: what the file says of it, whether it's ticked, and whether its part file is
/// in the folder already (Import replaces it, as `forgecad import` does).
#[derive(Clone, Debug)]
pub struct Offer {
    pub info: BodyInfo,
    pub on: bool,
    pub part: String,
    pub there: bool,
}

/// The dialog's state.
#[derive(Clone, Debug)]
pub struct ImportDlg {
    /// The file's name (`Bracket.FCStd`).
    pub file: String,
    pub kind: Kind,
    pub data: Arc<Vec<u8>>,
    pub bodies: Vec<Offer>,
    /// Where the part files go: natively the file's folder unless chosen; in a page the project.
    pub dir: String,
    /// The folder can't be changed (a page: its project's files).
    pub dir_fixed: bool,
    pub open_after: bool,
    pub stage: Stage,
    /// Tests and screenshots: the job waits to start while held (its loading state stays up).
    pub hold: bool,
    /// Closed while running: shown again with its report.
    pub hidden: bool,
    /// The keyboard has been given to Import, once.
    pub focused: bool,
    /// Frames the loading state has been drawn while Asked: the job starts after one, so even a
    /// page with no threads (whose job runs before its next frame) shows it.
    pub loading_drawn: u32,
}

impl ImportDlg {
    /// The dialog for a file: a FreeCAD file's bodies read (not translated); refused if it is not
    /// a file Import reads, or will not read.
    pub fn new(file: &str, data: Vec<u8>, dir: String, dir_fixed: bool) -> Result<ImportDlg, String> {
        let file = crate::import::base_name(file).to_string();
        let kind = crate::import::kind_of(&file).ok_or_else(|| {
            format!(
                "{file}: Import reads FreeCAD (.FCStd), STEP (.step, .stp), IGES (.iges, .igs), \
                 OpenCascade (.brep) and Parasolid (.x_t, .x_b) files"
            )
        })?;
        let mut d = ImportDlg {
            file,
            kind,
            data: Arc::new(data),
            bodies: Vec::new(),
            dir,
            dir_fixed,
            open_after: true,
            stage: Stage::Choose,
            hold: false,
            hidden: false,
            focused: false,
            loading_drawn: 0,
        };
        if kind == Kind::FreeCad {
            let infos = forge_import::fcstd::bodies(&d.data).map_err(|e| format!("{}: {e}", d.file))?;
            if infos.is_empty() {
                return Err(format!("{}: no PartDesign body or feature chain in it", d.file));
            }
            let parts = crate::import::part_names(&d.file, &infos);
            d.bodies = infos
                .into_iter()
                .zip(parts)
                .map(|(info, part)| Offer {
                    info,
                    on: true,
                    part,
                    there: false,
                })
                .collect();
            d.look_in_folder();
        }
        Ok(d)
    }

    /// Which part files are in the folder already.
    pub fn look_in_folder(&mut self) {
        let dir = std::path::Path::new(&self.dir);
        for b in &mut self.bodies {
            b.there = forge_dirs::fs::exists(dir.join(&b.part));
        }
    }

    /// The import the choices make.
    pub fn job(&self) -> Job {
        Job {
            file: self.file.clone(),
            data: self.data.clone(),
            dir: self.dir.clone().into(),
            only: (self.kind == Kind::FreeCad).then(|| {
                self.bodies
                    .iter()
                    .filter(|b| b.on)
                    .map(|b| b.info.name.clone())
                    .collect()
            }),
        }
    }

    /// What the loading state says.
    pub fn doing(&self) -> String {
        match self.kind {
            Kind::FreeCad => {
                let n = self.bodies.iter().filter(|b| b.on).count();
                format!(
                    "Translating {n} {} of {}…",
                    if n == 1 { "body" } else { "bodies" },
                    self.file
                )
            }
            Kind::Model => format!("Reading {}…", self.file),
        }
    }

    fn can_import(&self) -> bool {
        self.kind == Kind::Model || self.bodies.iter().any(|b| b.on)
    }
}

/// The folder as the dialog shows it: its name (the whole path is its hover); a page's project
/// by name.
fn folder_words(d: &ImportDlg) -> String {
    if d.dir_fixed {
        return "The project's folder".into();
    }
    let p = std::path::Path::new(&d.dir);
    match p.file_name().and_then(|n| n.to_str()) {
        Some(n) if !n.is_empty() => n.to_string(),
        _ => d.dir.clone(),
    }
}

/// A file as the report names it: its name alone where it is in the dialog's folder.
fn file_words(path: &str, dir: &str) -> String {
    let p = std::path::Path::new(path);
    if p.parent() == Some(std::path::Path::new(dir)) {
        crate::import::base_name(path).to_string()
    } else {
        path.to_string()
    }
}

impl Shell {
    /// The Import dialog, while one is up.
    pub(super) fn import_window(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.import.take() else { return };
        if d.hidden {
            self.import = Some(d);
            return;
        }
        let t = self.theme;
        let area = super::dialog_area(ctx);
        let w = W.min(area.width() - 16.0).max(240.0);
        let mut places: Vec<(String, egui::Rect)> = Vec::new();
        let (mut close, mut ok, mut choose) = (false, false, false);
        let title = format!("Import {}", d.file);
        let shown = egui::Window::new("Import")
            .id(egui::Id::unique("file-import"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .fade_in(false)
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::CENTER_TOP)
            .default_pos(pos2(area.center().x, area.top() + 150.0))
            .min_width(w)
            .max_width(w)
            .frame(dialog_frame(&t))
            .constrain_to(area)
            .show(ctx, |ui| {
                ui.set_width(w);
                close = dialog_head(ui, &t, "import", &title, "import", &mut places);
                let busy = matches!(d.stage, Stage::Asked | Stage::Running);
                if d.stage == Stage::Choose {
                    let cancel;
                    (ok, choose, cancel) = choices(ui, &t, &mut d, &mut places);
                    close |= cancel;
                } else if busy {
                    if d.stage == Stage::Asked {
                        d.loading_drawn += 1;
                    }
                    // where the report will be
                    ui.add_space(S3);
                    let r = ui.scope(|ui| super::ux::loading(ui, &t, &d.doing())).response;
                    places.push(("import:loading".into(), r.rect));
                    ui.add_space(S3);
                    ui.label(
                        RichText::new("The rest of the app stays usable meanwhile.")
                            .font(theme::caption())
                            .color(t.ink2),
                    );
                } else if let Stage::Done(r) = &d.stage
                    && report(ui, &t, r, &d, &mut places)
                {
                    close = true;
                }
            });
        if let Some(r) = shown {
            self.view_blocks.push(r.response.rect);
            places.push(("import".into(), r.response.rect));
        }
        self.places.extend(places);
        if choose {
            self.out.push(super::Action::ImportFolder);
        }
        if ok && d.can_import() {
            d.stage = Stage::Asked;
            self.status = d.doing();
            // the next frame draws the loading state; the job starts after it
            ctx.request_repaint();
        }
        if close {
            match d.stage {
                // the job goes on: its report comes up when it's done
                Stage::Asked | Stage::Running => {
                    d.hidden = true;
                    self.status = format!("{} (in the background)", d.doing());
                }
                _ => return,
            }
        }
        self.import = Some(d);
    }

    /// Esc on the Import dialog: as its ×.
    pub(super) fn import_escape(&mut self) -> bool {
        let Some(d) = &mut self.import else { return false };
        if d.hidden {
            return false;
        }
        if matches!(d.stage, Stage::Asked | Stage::Running) {
            d.hidden = true;
        } else {
            self.import = None;
        }
        true
    }
}

/// The choices: bodies, folder, open after, and Import. (Import, Choose… and Cancel pressed.)
fn choices(
    ui: &mut egui::Ui,
    t: &theme::Theme,
    d: &mut ImportDlg,
    places: &mut Vec<(String, egui::Rect)>,
) -> (bool, bool, bool) {
    let section = |ui: &mut egui::Ui, s: &str| {
        ui.add_space(S2);
        ui.label(RichText::new(s).font(theme::medium(12.0)).color(t.ink2));
    };
    match d.kind {
        Kind::FreeCad => {
            section(ui, "Bodies");
            egui::ScrollArea::vertical()
                .id_salt("import-bodies")
                .max_height(260.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for b in &mut d.bodies {
                        let mut job = egui::text::LayoutJob::default();
                        let style = |f: egui::FontId, c| egui::TextFormat::simple(f, c);
                        let label = if b.info.label.is_empty() {
                            &b.info.name
                        } else {
                            &b.info.label
                        };
                        job.append(label, 0.0, style(theme::body(), t.ink));
                        let mut more = String::new();
                        if b.info.label != b.info.name {
                            more += &format!("{} · ", b.info.name);
                        }
                        more += &format!(
                            "{} {}",
                            b.info.features,
                            if b.info.features == 1 {
                                "feature"
                            } else {
                                "features"
                            }
                        );
                        job.append(&more, 8.0, style(theme::small(), t.ink2));
                        let r = ui.checkbox(&mut b.on, job);
                        let r = if b.there {
                            r.on_hover_text(format!("{} is there already: Import replaces it", b.part))
                        } else {
                            r.on_hover_text(format!("Written as {}", b.part))
                        };
                        places.push((format!("import:body:{}", b.info.name), r.rect));
                    }
                });
            let there: Vec<&str> = d
                .bodies
                .iter()
                .filter(|b| b.on && b.there)
                .map(|b| b.part.as_str())
                .collect();
            if !there.is_empty() {
                ui.add_space(S1);
                ui.label(
                    RichText::new(format!(
                        "Replaces {} in the folder",
                        if there.len() > 2 {
                            format!("{} part files", there.len())
                        } else {
                            there.join(" and ")
                        }
                    ))
                    .font(theme::small())
                    .color(t.warn),
                );
            }
        }
        Kind::Model => {
            section(ui, "Model");
            ui.label(
                RichText::new(format!(
                    "Its solids become a part that reads the model, kept beside it in the folder: \
                     {}.fg",
                    d.file.split('.').next().unwrap_or("part")
                ))
                .font(theme::small())
                .color(t.ink),
            );
        }
    }
    section(ui, "Save part files to");
    let mut choose = false;
    ui.horizontal(|ui| {
        let words = folder_words(d);
        let room = ui.available_width() - if d.dir_fixed { 0.0 } else { 90.0 };
        let left = egui::Layout::left_to_right(egui::Align::Center);
        let r = ui
            .allocate_ui_with_layout(vec2(room.max(80.0), 22.0), left, |ui| {
                ui.set_min_width(room.max(80.0));
                ui.add(egui::Label::new(RichText::new(&words).font(theme::small()).color(t.ink)).truncate())
            })
            .inner
            .on_hover_text(&d.dir);
        places.push(("import:folder".into(), r.rect));
        if !d.dir_fixed {
            let b = ui.button(RichText::new("Choose…").font(theme::small()));
            places.push(("import:choose".into(), b.rect));
            choose = b.clicked();
        }
    });
    ui.add_space(S2);
    let r = ui.checkbox(&mut d.open_after, "Open after import");
    places.push(("import:open-after".into(), r.rect));
    ui.add_space(S3);
    let (mut ok, mut cancel) = (false, false);
    // one row high, its buttons at the right
    let row = egui::Layout::right_to_left(egui::Align::Center);
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 28.0), row, |ui| {
        let can = d.can_import();
        let b = ui.add_enabled(
            can,
            egui::Button::new(RichText::new("   Import   ").font(theme::body())),
        );
        let b = b.on_disabled_hover_text("Tick at least one body to import");
        // the dialog opens with the keyboard on Import: Enter imports, Esc cancels (STANDARD §9)
        if !d.focused {
            b.request_focus();
            d.focused = true;
        }
        places.push(("import:ok".into(), b.rect));
        ok = b.clicked();
        let c = ui.button(RichText::new("Cancel").font(theme::body()));
        places.push(("import:cancel".into(), c.rect));
        cancel = c.clicked();
    });
    (ok, choose, cancel)
}

/// The report: what came in and what did not, and Close. True when closed.
fn report(
    ui: &mut egui::Ui,
    t: &theme::Theme,
    r: &Result<Report, String>,
    d: &ImportDlg,
    places: &mut Vec<(String, egui::Rect)>,
) -> bool {
    ui.add_space(S2);
    match r {
        Err(why) => {
            ui.label(
                RichText::new("Nothing was imported")
                    .font(theme::body())
                    .color(t.ink),
            );
            ui.add_space(S1);
            let l = ui.label(RichText::new(why).font(theme::small()).color(t.error));
            places.push(("import:error".into(), l.rect));
        }
        Ok(rep) => {
            let s = ui.label(RichText::new(&rep.summary).font(theme::body()).color(t.ink));
            places.push(("import:summary".into(), s.rect));
            // the folder by its name, the whole path on hover
            let r = ui.label(
                RichText::new(if d.dir_fixed {
                    "In the project's folder".to_string()
                } else {
                    format!("In {}", folder_words(d))
                })
                .font(theme::caption())
                .color(t.ink2),
            );
            if !d.dir_fixed {
                r.on_hover_text(&rep.dir);
            }
            ui.add_space(S2);
            egui::ScrollArea::vertical()
                .id_salt("import-report")
                .max_height(320.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for (k, row) in rep.rows.iter().enumerate() {
                        let (word, colour) = match row.outcome {
                            Outcome::Translated => ("Translated", t.success),
                            Outcome::Stopped => ("Stopped", t.warn),
                            Outcome::Refused => ("Not translated", t.error),
                        };
                        let top = ui
                            .horizontal(|ui| {
                                ui.label(RichText::new(&row.title).font(theme::medium(13.0)).color(t.ink));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(RichText::new(word).font(theme::small()).color(colour));
                                });
                            })
                            .response;
                        places.push((format!("import:row:{k}"), top.rect));
                        let line = |ui: &mut egui::Ui, s: &str, c| {
                            ui.add(egui::Label::new(RichText::new(s).font(theme::small()).color(c)).wrap())
                        };
                        line(ui, &row.detail, t.ink2);
                        match &row.part {
                            Some(p) => {
                                line(ui, &format!("Part file: {}", file_words(p, &d.dir)), t.ink2);
                            }
                            None => {
                                line(ui, "No part file written", t.ink2);
                            }
                        }
                        if let Some(p) = &row.problem {
                            let colour = if row.outcome == Outcome::Stopped {
                                t.warn
                            } else {
                                t.error
                            };
                            let r = line(ui, p, colour);
                            places.push((format!("import:problem:{k}"), r.rect));
                            // the file's raw value behind it, for who wants it
                            if let Some(raw) = &row.raw {
                                r.on_hover_text(format!("In the file: {raw}"));
                            }
                        }
                        // what to do, where nothing of it was saved
                        if let Some(m) = &row.remedy {
                            line(ui, m, t.ink2);
                        }
                        for n in &row.notes {
                            line(ui, n, t.ink2);
                        }
                        ui.add_space(S2);
                    }
                });
        }
    }
    ui.add_space(S1);
    let mut closed = false;
    let row = egui::Layout::right_to_left(egui::Align::Center);
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 28.0), row, |ui| {
        let b = ui.button(RichText::new("   Close   ").font(theme::body()));
        places.push(("import:done".into(), b.rect));
        // the report takes the keyboard: Enter or Esc closes it
        if !ui.ctx().memory(|m| m.focused().is_some()) {
            b.request_focus();
        }
        closed = b.clicked();
    });
    closed
}

/// What an imported part file says of its ids' sources: the importer's comment above each
/// feature's statements, `# FreeCAD base_flange = Pad "BaseFlange", plate_outline = Sketch
/// "Plate outline"` (`id = Name "Label"`, or `id = Name` where the Label is the Name). Each id
/// and its FreeCAD Name and Label.
pub fn freecad_names(src: &str) -> std::collections::HashMap<String, (String, String)> {
    let mut out = std::collections::HashMap::new();
    let is_id = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    for line in src.lines() {
        let Some(mut rest) = line.strip_prefix("# FreeCAD ") else {
            continue;
        };
        // the body's head (`# FreeCAD body Body: Pad, Pocket`) names no ids
        if rest.starts_with("body ") {
            continue;
        }
        while let Some((id, after)) = rest.split_once(" = ") {
            if !is_id(id) {
                break;
            }
            let end = after.find([' ', ',']).unwrap_or(after.len());
            let name = &after[..end];
            if !is_id(name) {
                break;
            }
            let mut tail = &after[end..];
            let mut label = name.to_string();
            if let Some(q) = tail.strip_prefix(" \"") {
                // the closing quote: the one the next entry, or the line's end, follows
                let close = q
                    .char_indices()
                    .filter(|(_, c)| *c == '"')
                    .map(|(k, _)| k)
                    .find(|&k| {
                        let next = &q[k + 1..];
                        next.is_empty()
                            || next
                                .strip_prefix(", ")
                                .and_then(|n| n.split_once(" = "))
                                .is_some_and(|(i, _)| is_id(i))
                    });
                let Some(k) = close else { break };
                label = q[..k].to_string();
                tail = &q[k + 1..];
            }
            out.insert(id.to_string(), (name.to_string(), label));
            match tail.strip_prefix(", ") {
                Some(t) => rest = t,
                None => break,
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_importers_comments_name_each_ids_freecad_object() {
        let src = "# FreeCAD body Body: Pad, Pocket\n\
                   # FreeCAD base_flange = Pad \"BaseFlange\", plate_outline = Sketch \"Plate outline\"\n\
                   base_flange = extrude(plate_outline, d)\n\
                   # FreeCAD pad001 = Pad001, odd = Pocket \"a \"quoted\", label\"\n";
        let n = super::freecad_names(src);
        assert_eq!(n["base_flange"], ("Pad".into(), "BaseFlange".into()));
        assert_eq!(n["plate_outline"], ("Sketch".into(), "Plate outline".into()));
        assert_eq!(n["pad001"], ("Pad001".into(), "Pad001".into()));
        assert_eq!(n["odd"], ("Pocket".into(), "a \"quoted\", label".into()));
        assert_eq!(n.len(), 4);
    }
}
