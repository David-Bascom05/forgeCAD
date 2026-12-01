//! Manage › Files: Save As, Rename/Move, Where Used and Pack and Go for the open Forge document,
//! on `forge_lang::files`. Every reference to and from what moves is kept true; the plan is shown,
//! a line per change, before anything is written; OK applies it all or nothing and saves it in
//! the project's history as one save. The project is the repository the document is in, else its
//! folder (`gui_docs::root_of`).

use super::fg::FgPanel;
use super::fgasm::dialog_head;
use crate::shell::placed::Placed;
use egui::{Rect, pos2};
use forge_lang::files::{self, DiskTree, FileError, PackOpts, Plan, Use};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilesMode {
    SaveAs,
    Move,
    Used,
    Pack,
}

impl FilesMode {
    pub fn title(self) -> &'static str {
        match self {
            FilesMode::SaveAs => "Save As",
            FilesMode::Move => "Rename or Move",
            FilesMode::Used => "Where Used",
            FilesMode::Pack => "Pack and Go",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            FilesMode::SaveAs => "saveas",
            FilesMode::Move => "rename",
            FilesMode::Used => "whereused",
            FilesMode::Pack => "pack",
        }
    }

    fn word(self) -> &'static str {
        match self {
            FilesMode::SaveAs => "saveas",
            FilesMode::Move => "move",
            FilesMode::Used => "used",
            FilesMode::Pack => "pack",
        }
    }
}

/// What a dialog did, for the window to follow: tabs to open, tabs whose file moved, a pack to
/// hand over.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Done {
    pub open: Vec<String>,
    pub moved: Vec<(String, String)>,
    pub said: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FilesUi {
    pub mode: FilesMode,
    pub root: PathBuf,
    /// The document, from the root.
    pub doc: String,
    /// Where it goes (Save As, Move), from the root.
    pub to: String,
    /// Save As: the users that should use the copy.
    pub retarget: Vec<String>,
    pub users: Vec<Use>,
    pub plan: Option<Result<Plan, FileError>>,
    pub pack: PackOpts,
    pub packed: Option<Result<files::Pack, FileError>>,
    /// The inputs the plan was made for: made again when they change.
    planned: (String, Vec<String>, PackOpts),
    pub note: Option<String>,
}

impl FilesUi {
    /// For the document at `path` (as opened); `None` for an untitled one.
    pub fn new(mode: FilesMode, path: &str) -> Option<FilesUi> {
        if path.is_empty() {
            return None;
        }
        let root = crate::gui::gui_docs::root_of(path)?;
        let abs = forge_dirs::fs::canonicalize(path).ok()?;
        let doc = abs.strip_prefix(&root).ok()?.to_string_lossy().replace('\\', "/");
        let to = match mode {
            FilesMode::SaveAs => {
                let (dir, name) = doc.rsplit_once('/').map_or(("", doc.as_str()), |(d, n)| (d, n));
                let stem = name.trim_end_matches(".fg");
                let n = format!("{stem}_copy.fg");
                if dir.is_empty() { n } else { format!("{dir}/{n}") }
            }
            _ => doc.clone(),
        };
        let t = DiskTree::new(&root);
        let users = files::where_used(&t, &doc);
        let mut ui = FilesUi {
            mode,
            root,
            doc,
            to,
            retarget: Vec::new(),
            users,
            plan: None,
            pack: PackOpts::default(),
            packed: None,
            planned: (String::new(), vec!["\u{0}".into()], PackOpts::default()),
            note: None,
        };
        ui.replan();
        Some(ui)
    }

    /// The plan (or pack) for what the dialog says now, made again only if that changed.
    pub fn replan(&mut self) {
        let now = (self.to.clone(), self.retarget.clone(), self.pack.clone());
        if now == self.planned {
            return;
        }
        self.planned = now;
        let t = DiskTree::new(&self.root);
        match self.mode {
            FilesMode::SaveAs => self.plan = Some(files::plan_copy(&t, &self.doc, &self.to, &self.retarget)),
            FilesMode::Move => {
                self.plan = Some(if self.to == self.doc {
                    Ok(Plan::default())
                } else {
                    files::plan_move(&t, &self.doc, &self.to)
                })
            }
            FilesMode::Pack => self.packed = Some(files::pack(&t, &self.doc, &self.pack)),
            FilesMode::Used => {}
        }
    }

    fn abs(&self, p: &str) -> PathBuf {
        self.root.join(p)
    }

    /// Carries the plan out and saves it in the history; what the window should do after.
    pub fn apply(&mut self) -> Result<Done, FileError> {
        let Some(Ok(plan)) = self.plan.clone() else {
            return Err(FileError::NotFound {
                path: self.to.clone(),
            });
        };
        let mut t = DiskTree::new(&self.root);
        let fx = files::effects(&t, &plan);
        files::apply(&mut t, &plan)?;
        // one save in the project's history, if it keeps one
        let summary = match self.mode {
            FilesMode::SaveAs => format!("Saved {} as {}", self.doc, self.to),
            _ => format!("Moved {} to {}", self.doc, self.to),
        };
        let written: Vec<PathBuf> = fx.written.iter().map(|p| self.abs(p)).collect();
        let gone: Vec<PathBuf> = fx.gone.iter().map(|p| self.abs(p)).collect();
        if let Some(h) = written.first().and_then(|w| forge_history::History::open(w)) {
            let _ = h.save_change(&written, &gone, &summary, None);
        }
        let s = |p: &Path| p.to_string_lossy().into_owned();
        let mut done = Done {
            said: summary,
            ..Done::default()
        };
        match self.mode {
            FilesMode::SaveAs => done.open.push(s(&self.abs(&self.to))),
            _ => {
                done.moved = fx
                    .moved
                    .iter()
                    .map(|(a, b)| (s(&self.abs(a)), s(&self.abs(b))))
                    .collect();
            }
        }
        Ok(done)
    }

    /// The pack as a zip to hand over.
    pub fn pack_offer(&self) -> Result<super::offer::Offer, FileError> {
        let p = match &self.packed {
            Some(Ok(p)) => p,
            Some(Err(e)) => return Err(e.clone()),
            None => {
                return Err(FileError::NotFound {
                    path: self.doc.clone(),
                });
            }
        };
        let stem = self
            .doc
            .rsplit('/')
            .next()
            .unwrap_or("pack")
            .trim_end_matches(".fg");
        Ok(super::offer::Offer {
            name: format!("{stem}-pack.zip"),
            kind: "Zip archive",
            ext: "zip",
            bytes: files::pack_zip(p)?,
            dir: self.abs(&self.doc).parent().map(Path::to_path_buf),
            print: false,
        })
    }
}

/// The steps a person reads of a plan, each a sentence and the exact text it changes (for the
/// hover; empty where the sentence says it all): what is made, moved, updated and removed.
pub fn plan_lines(p: &Plan) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for d in &p.dirs {
        out.push((format!("Make the folder {d}"), String::new()));
    }
    for (a, b) in &p.copies {
        out.push((format!("Copy {a} \u{2192} {b}"), String::new()));
    }
    for (a, b) in &p.moves {
        out.push((format!("Move {a} \u{2192} {b}"), String::new()));
    }
    for w in &p.writes {
        out.push((format!("Write {}", w.0), String::new()));
    }
    for e in &p.edits {
        let n = e.changes.len();
        let refs = format!("{n} reference{}", if n == 1 { "" } else { "s" });
        let mut news: Vec<&str> = e.changes.iter().map(|c| c.new.trim_matches('"')).collect();
        news.dedup();
        let what = match news[..] {
            [one] => format!("Update {} to use {one} ({refs})", e.file),
            _ => format!("Update {}'s {refs}", e.file),
        };
        let exact = e
            .changes
            .iter()
            .map(|c| format!("{} \u{2192} {}", c.old, c.new))
            .collect::<Vec<_>>()
            .join("\n");
        out.push((what, exact));
    }
    for r in &p.removes {
        out.push((format!("Remove {r}"), String::new()));
    }
    for w in &p.warnings {
        out.push((
            format!("{}, line {}, would still use {}", w.file, w.line, w.target),
            w.text.clone(),
        ));
    }
    out
}

/// A use said as a sentence: the file, the line, and what it does with the file
/// (`top.fg, line 4: placed as peg`).
pub fn use_sentence(u: &Use) -> String {
    use forge_lang::files::Kind;
    // the name it is bound to, where the line binds one (`peg = part(..)`)
    let name = u
        .text
        .split_once('=')
        .map(|(l, _)| l.trim())
        .filter(|l| !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || c == '_'));
    let what = match (u.kind, name) {
        (Kind::Part, Some(n)) => format!("placed as {n}"),
        (Kind::Part, None) => "placed".to_string(),
        (Kind::Subassembly, Some(n)) => format!("placed as the subassembly {n}"),
        (Kind::Subassembly, None) => "placed as a subassembly".to_string(),
        (Kind::Use, Some(n)) => format!("its values and functions used as {n}"),
        (Kind::Use, None) => "its values and functions used".to_string(),
        (Kind::Drawing, _) => "drawn".to_string(),
        (Kind::InContext, _) => "a plane taken from it".to_string(),
        (Kind::RobotSource, _) => "the robot's source".to_string(),
        (Kind::Data, Some(n)) => format!("read by {} as {n}", u.call),
        (Kind::Data, None) if !u.call.is_empty() => format!("read by {}", u.call),
        (Kind::Data, None) => "read".to_string(),
    };
    format!("{}, line {}: {what}", u.file, u.line)
}

/// Where the project is, as a person reads it: `in project NAME` in the page, else its folder.
pub fn project_place(root: &Path) -> String {
    match root.strip_prefix("/project") {
        Ok(name) if cfg!(target_arch = "wasm32") && !name.as_os_str().is_empty() => {
            format!("in project {}", name.display())
        }
        _ => format!("in {}", root.display()),
    }
}

impl FgPanel {
    /// Manage › Save As, Rename, Where Used, Pack and Go: its dialog, or closed again.
    pub fn toggle_files(&mut self, mode: FilesMode) -> Option<String> {
        if self.files.as_ref().is_some_and(|f| f.mode == mode) {
            self.files = None;
            return None;
        }
        self.files = FilesUi::new(mode, &self.path);
        self.files
            .is_none()
            .then(|| "Save the document first: it has no file yet".to_string())
    }
}

impl super::Shell {
    pub(super) fn fg_files_window(&mut self, ctx: &egui::Context) {
        use super::theme::{mono, sans};
        let Some(mut fg) = self.fg.take() else { return };
        let dirty = fg.dirty;
        let Some(mut files) = fg.files.take() else {
            self.fg = Some(fg);
            return;
        };
        let f = &mut files;
        f.replan();
        let t = self.theme;
        let v = self.view_rect;
        let mut places: Vec<(String, Rect)> = Vec::new();
        let mut close = false;
        let mut ok = false;
        let mut open_use: Option<String> = None;
        let at = pos2(v.center().x - 260.0, v.top() + 48.0);
        let m = f.mode.word();
        let shown = Self::window(f.mode.title(), "files", &t, at, 520.0).show_placed(
            ctx,
            &mut places,
            |ui, places| {
                close = dialog_head(
                    ui,
                    &t,
                    f.mode.icon(),
                    f.mode.title(),
                    &format!("files:{m}"),
                    places,
                );
                let ink2 = |s: &str| egui::RichText::new(s.to_string()).font(sans(12.0)).color(t.ink2);
                ui.label(ink2(&format!("{} {}", f.doc, project_place(&f.root))));
                let mut why: Option<String> = None;
                match f.mode {
                    FilesMode::SaveAs | FilesMode::Move => {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(if f.mode == FilesMode::SaveAs {
                                    "Save as"
                                } else {
                                    "New path"
                                })
                                .font(sans(12.0))
                                .color(t.ink),
                            );
                            let r = ui.add(
                                egui::TextEdit::singleline(&mut f.to)
                                    .font(mono(12.0))
                                    .desired_width(360.0),
                            );
                            places.push(("files:to".into(), r.rect));
                        });
                        if f.mode == FilesMode::SaveAs && !f.users.is_empty() {
                            ui.label(
                                egui::RichText::new("Use the copy in")
                                    .font(sans(12.0))
                                    .color(t.ink),
                            );
                            ui.horizontal_wrapped(|ui| {
                                let mut users: Vec<String> = f.users.iter().map(|u| u.file.clone()).collect();
                                users.dedup();
                                for u in users {
                                    let on = f.retarget.contains(&u);
                                    let r = super::fgdialog::chip(ui, &t, &u, on);
                                    if r.clicked() {
                                        if on {
                                            f.retarget.retain(|x| x != &u);
                                        } else {
                                            f.retarget.push(u.clone());
                                        }
                                    }
                                    places.push((format!("files:retarget:{u}"), r.rect));
                                }
                            });
                        }
                        if dirty {
                            why =
                                Some("Save the document first: the file is copied or moved as saved".into());
                        }
                        match &f.plan {
                            Some(Ok(p)) if p.is_empty() => why = why.or(Some("Type where it goes".into())),
                            Some(Ok(p)) => {
                                ui.add_space(4.0);
                                ui.label(
                                    egui::RichText::new("What it will do")
                                        .font(sans(12.0))
                                        .color(t.ink),
                                );
                                egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                                    for (k, (l, exact)) in plan_lines(p).iter().enumerate() {
                                        let mut r =
                                            ui.label(egui::RichText::new(l).font(sans(12.0)).color(t.ink));
                                        places.push((format!("files:line:{k}"), r.rect));
                                        if !exact.is_empty() {
                                            r = r.on_hover_text(egui::RichText::new(exact).font(mono(11.0)));
                                        }
                                        let _ = r;
                                    }
                                });
                            }
                            Some(Err(e)) => why = why.or(Some(e.text())),
                            None => {}
                        }
                    }
                    FilesMode::Used => {
                        let name = f.doc.rsplit('/').next().unwrap_or(&f.doc).to_string();
                        let mut files: Vec<&str> = f.users.iter().map(|u| u.file.as_str()).collect();
                        files.dedup();
                        let head = match files.len() {
                            0 => format!("No other file in this project uses {name}"),
                            1 => "Used by 1 file".to_string(),
                            n => format!("Used by {n} files"),
                        };
                        ui.label(egui::RichText::new(head).font(sans(13.0)).color(t.ink));
                        egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                            for (k, u) in f.users.iter().enumerate() {
                                // the sentence, the Forge text under it; a click opens the file
                                let r = ui
                                    .add(
                                        egui::Label::new(
                                            egui::RichText::new(use_sentence(u))
                                                .font(sans(12.0))
                                                .color(t.ink),
                                        )
                                        .sense(egui::Sense::click()),
                                    )
                                    .on_hover_text(format!("Open {} (line {})", u.file, u.line));
                                places.push((format!("files:use:{k}"), r.rect));
                                if r.clicked() {
                                    open_use = Some(f.root.join(&u.file).to_string_lossy().into_owned());
                                    f.note = Some(format!("Opened {}: line {}", u.file, u.line));
                                }
                                let r = ui.label(egui::RichText::new(&u.text).font(mono(11.0)).color(t.ink2));
                                places.push((format!("files:text:{k}"), r.rect));
                                ui.add_space(2.0);
                            }
                        });
                    }
                    FilesMode::Pack => {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("Options").font(sans(12.0)).color(t.ink));
                            for (word, label) in [("flatten", "One folder"), ("drawings", "With drawings")] {
                                let on = if word == "flatten" {
                                    f.pack.flatten
                                } else {
                                    f.pack.with_drawings
                                };
                                let r = super::fgdialog::chip(ui, &t, label, on).on_hover_text(
                                    if word == "flatten" {
                                        "Every file in one folder, references rewritten to match"
                                    } else {
                                        "Also the drawings of the files packed"
                                    },
                                );
                                if r.clicked() {
                                    if word == "flatten" {
                                        f.pack.flatten = !on;
                                    } else {
                                        f.pack.with_drawings = !on;
                                    }
                                }
                                places.push((format!("files:pack:{word}"), r.rect));
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("Prefix").font(sans(12.0)).color(t.ink));
                            let r = ui.add(
                                egui::TextEdit::singleline(&mut f.pack.prefix)
                                    .font(mono(12.0))
                                    .desired_width(90.0),
                            );
                            places.push(("files:pack:prefix".into(), r.rect));
                            ui.label(egui::RichText::new("Suffix").font(sans(12.0)).color(t.ink));
                            let r = ui.add(
                                egui::TextEdit::singleline(&mut f.pack.suffix)
                                    .font(mono(12.0))
                                    .desired_width(90.0),
                            );
                            places.push(("files:pack:suffix".into(), r.rect));
                        });
                        if f.pack.prefix.contains(['/', '"', '|']) || f.pack.suffix.contains(['/', '"', '|'])
                        {
                            why = Some("A prefix or suffix can't hold / \" or |".into());
                        }
                        match &f.packed {
                            Some(Ok(p)) => {
                                let bytes: usize = p.files.iter().map(|x| x.1.len()).sum();
                                let n = p.files.len();
                                ui.label(ink2(&format!(
                                    "{n} file{}, {:.1} kB",
                                    if n == 1 { "" } else { "s" },
                                    bytes as f64 / 1024.0
                                )));
                                egui::ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
                                    for (k, (n, _)) in p.files.iter().enumerate() {
                                        let r =
                                            ui.label(egui::RichText::new(n).font(mono(11.0)).color(t.ink));
                                        places.push((format!("files:packed:{k}"), r.rect));
                                    }
                                    for m in &p.missing {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "missing {} ({})",
                                                m.target,
                                                m.line_text()
                                            ))
                                            .font(mono(11.0))
                                            .color(t.warn),
                                        );
                                    }
                                });
                            }
                            Some(Err(e)) => why = Some(e.text()),
                            None => {}
                        }
                    }
                }
                ui.add_space(6.0);
                if f.mode != FilesMode::Used {
                    ui.horizontal(|ui| {
                        let label = match f.mode {
                            FilesMode::SaveAs => "Save As",
                            FilesMode::Move => "Move",
                            _ => "Pack and Go…",
                        };
                        // the dialog's own action, in the primary accent while it can be done
                        let on = why.is_none();
                        let text = egui::RichText::new(label)
                            .font(super::theme::medium(12.0))
                            .color(if on { egui::Color32::WHITE } else { t.ink2 });
                        let r = ui
                            .add_enabled(
                                on,
                                egui::Button::new(text).fill(if on { t.accent } else { t.raised }),
                            )
                            .on_disabled_hover_text(why.clone().unwrap_or_default());
                        places.push(("files:ok".into(), r.rect));
                        ok = r.clicked();
                        if Self::fg_button(ui, "Cancel", "files:cancel".into(), places) {
                            close = true;
                        }
                    });
                }
                if let Some(w) = &why {
                    let r = ui.label(egui::RichText::new(w).font(sans(12.0)).color(t.warn));
                    places.push(("files:why".into(), r.rect));
                }
                if let Some(n) = &f.note {
                    ui.label(ink2(n));
                }
            },
        );
        if let Some(r) = shown {
            self.view_blocks.push(r.response.rect);
        }
        self.places.extend(places);
        if let Some(p) = open_use {
            self.open_paths.push(p);
        }
        if ok {
            if f.mode == FilesMode::Pack {
                match f.pack_offer() {
                    Ok(o) => {
                        self.offer = Some(o);
                        close = true;
                    }
                    Err(e) => f.note = Some(e.text()),
                }
            } else {
                match f.apply() {
                    Ok(done) => {
                        self.status = done.said.clone();
                        self.open_paths.extend(done.open);
                        self.moved_paths.extend(done.moved);
                        close = true;
                    }
                    Err(e) => {
                        f.note = Some(e.text());
                        f.planned.0.push('\u{0}');
                    }
                }
            }
        }
        if !close {
            fg.files = Some(files);
        }
        self.fg = Some(fg);
    }
}
