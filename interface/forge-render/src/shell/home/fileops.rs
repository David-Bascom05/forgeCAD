//! Documents' New folder, Copy and Delete on this computer's places (research/hosted/HOME.md
//! §3.4), through the gaps worker's `forge_lang::files`: each is planned over the place's project
//! (a `DiskTree` at its root), so a delete is warned of every document that uses what goes, and
//! applied all or nothing. A server's files wait for its own plan and apply routes (§3.6).

use super::super::Shell;
use super::super::theme::{self, S1, S2};
use super::count;
use super::documents::{Entry, Place, SERVER_OPS_WHY};
use crate::shell::placed::Placed;
use egui::{Align2, Color32, RichText, vec2};
use forge_lang::files::{self, DiskTree, Plan};

/// Delete's confirmation: what goes, and the documents that use it.
pub struct Confirm {
    pub path: String,
    pub root: String,
    pub rel: String,
    pub plan: Result<Plan, String>,
}

impl Confirm {
    /// The files that use what goes (each named once).
    pub fn users(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .plan
            .as_ref()
            .map(|p| p.warnings.iter().map(|u| u.file.clone()).collect())
            .unwrap_or_default();
        v.dedup();
        v
    }
}

/// A file's project, for planning on it: the added folder it is in, else its repository or folder.
fn root_for(place: &Place, path: &str) -> Option<String> {
    if let Place::Folder(root) = place
        && std::path::Path::new(path).starts_with(root)
    {
        return Some(root.clone());
    }
    crate::home_thumb::project_of(std::path::Path::new(path)).map(|p| p.to_string_lossy().into_owned())
}

/// `path` relative to `root`, `/`-separated.
fn rel(root: &str, path: &str) -> Option<String> {
    let r = std::path::Path::new(path).strip_prefix(root).ok()?;
    Some(
        r.components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/"),
    )
}

/// The next free "plate copy.fg", "plate copy 2.fg" beside `path`.
fn copy_name(path: &str) -> String {
    let p = std::path::Path::new(path);
    let stem = p
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    let ext = p
        .extension()
        .map_or_else(String::new, |s| format!(".{}", s.to_string_lossy()));
    let dir = p.parent().unwrap_or(std::path::Path::new(""));
    (1..1000)
        .map(|n| {
            if n == 1 {
                format!("{stem} copy{ext}")
            } else {
                format!("{stem} copy {n}{ext}")
            }
        })
        .find(|n| !dir.join(n).exists())
        .unwrap_or_else(|| format!("{stem} copy{ext}"))
}

/// A file operation's refusal, as a sentence.
fn worded(e: &files::FileError) -> String {
    super::super::collab::sentence(&e.text())
}

impl Shell {
    fn docs_chosen(&self) -> Option<Entry> {
        let d = &self.home.docs;
        d.selected.and_then(|k| d.entries.get(k)).cloned()
    }

    /// Why New folder, Copy or Delete is off now, if it is.
    pub fn docs_op_why(&self, op: &str) -> Option<String> {
        let d = &self.home.docs;
        if matches!(d.place, Place::Server(_)) && !d.everywhere {
            return Some(SERVER_OPS_WHY.into());
        }
        let chosen = self.docs_chosen();
        if chosen.as_ref().is_some_and(|e| e.badges.server.is_some()) {
            return Some(SERVER_OPS_WHY.into());
        }
        match op {
            "new_folder" if !matches!(d.place, Place::Folder(_)) || d.everywhere => Some(
                "Choose a folder in Places first: Recent and a search list documents from many folders."
                    .into(),
            ),
            "new_folder" => None,
            _ => match chosen {
                None => Some("Choose a document in the list first.".into()),
                Some(e) if e.missing => Some(format!("{} was not found: there is nothing to {op}.", e.name)),
                Some(e) if e.dir && op == "copy" => {
                    Some("Copy takes a document, not a folder. Choose a document.".into())
                }
                Some(_) => None,
            },
        }
    }

    /// New folder: its name asked for in a small dialog.
    pub(super) fn docs_new_folder(&mut self) {
        self.home.docs.new_folder = Some((String::new(), None));
    }

    /// Copy: the chosen document beside itself as "… copy", its references kept true for where
    /// it is.
    pub(super) fn docs_copy(&mut self) {
        let Some(e) = self.docs_chosen() else { return };
        let place = self.home.docs.place.clone();
        let Some(root) = root_for(&place, &e.path) else {
            return;
        };
        let to_name = copy_name(&e.path);
        let to_abs = std::path::Path::new(&e.path)
            .with_file_name(&to_name)
            .to_string_lossy()
            .into_owned();
        let (Some(from), Some(to)) = (rel(&root, &e.path), rel(&root, &to_abs)) else {
            return;
        };
        let mut tree = DiskTree::new(&root);
        let done = files::plan_copy(&tree, &from, &to, &[]).and_then(|p| files::apply(&mut tree, &p));
        self.status = match done {
            Ok(()) => format!("Copied {} to {to_name}.", e.name),
            Err(why) => format!("{} was not copied: {}", e.name, worded(&why)),
        };
        self.home.docs.rescan();
    }

    /// Delete (the button or the Delete key): planned now, so the confirmation names its users.
    pub(super) fn docs_delete(&mut self) {
        let Some(e) = self.docs_chosen() else { return };
        if self.docs_op_why("delete").is_some() {
            return;
        }
        let place = self.home.docs.place.clone();
        let Some(root) = root_for(&place, &e.path) else {
            return;
        };
        let Some(r) = rel(&root, &e.path) else { return };
        let plan = files::plan_remove(&DiskTree::new(&root), &r).map_err(|e| worded(&e));
        self.home.docs.confirm = Some(Confirm {
            path: e.path,
            root,
            rel: r,
            plan,
        });
    }

    /// The Delete confirmation: Cancel first and the default; Delete (or "Delete anyway" when
    /// documents use it) a separate red button. Esc closes it.
    pub(super) fn docs_confirm(&mut self, ctx: &egui::Context) {
        self.docs_folder_dialog(ctx);
        let Some(c) = &self.home.docs.confirm else { return };
        let name = std::path::Path::new(&c.path)
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let users = c.users();
        let lines: Vec<String> = c
            .plan
            .as_ref()
            .map(|p| {
                p.warnings
                    .iter()
                    .map(|u| format!("{} line {}: {}", u.file, u.line, u.text))
                    .collect()
            })
            .unwrap_or_default();
        let refused = c.plan.as_ref().err().cloned();
        let t = self.theme;
        let (mut close, mut go) = (false, false);
        let mut places = std::mem::take(&mut self.places);
        egui::Window::new(format!("Delete {name}?"))
            .id(egui::Id::unique("home-delete"))
            .frame(super::super::fgasm::dialog_frame(&t))
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, -40.0))
            .auto_sized()
            .show_placed(ctx, &mut places, |ui, places| {
                ui.set_max_width(460.0);
                if let Some(why) = &refused {
                    ui.label(RichText::new(why).color(t.error));
                } else if users.is_empty() {
                    ui.label(
                        RichText::new(format!("{name} will be deleted. No document uses it."))
                            .font(theme::body()),
                    );
                } else {
                    ui.label(
                        RichText::new(format!(
                            "{} {name}. After the delete they point at nothing:",
                            count(users.len(), "document uses", "documents use")
                        ))
                        .font(theme::body()),
                    );
                    ui.add_space(S1);
                    for l in &lines {
                        ui.label(RichText::new(l).font(theme::code()).color(t.ink2));
                    }
                }
                ui.add_space(S2);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = S2;
                    let c = ui.button("Cancel");
                    places.push(("docs:confirm:cancel".into(), c.rect));
                    close |= c.clicked();
                    let word = if users.is_empty() {
                        "Delete"
                    } else {
                        "Delete anyway"
                    };
                    let d = ui.add_enabled(
                        refused.is_none(),
                        egui::Button::new(RichText::new(word).color(Color32::WHITE)).fill(t.error),
                    );
                    places.push(("docs:confirm:delete".into(), d.rect));
                    go |= d.clicked();
                });
            });
        self.places = places;
        if go && let Some(c) = self.home.docs.confirm.take() {
            let done = c
                .plan
                .map_err(|e| e.to_string())
                .and_then(|p| files::apply(&mut DiskTree::new(&c.root), &p).map_err(|e| worded(&e)));
            self.status = match done {
                Ok(()) => format!("Deleted {name}."),
                Err(why) => format!("{name} was not deleted: {why}"),
            };
            self.home.docs.selected = None;
            self.home.docs.rescan();
            let _ = c.rel;
        } else if close {
            self.home.docs.confirm = None;
        }
    }

    /// New folder's dialog: a name, Make, Cancel; a refusal stays under the field.
    fn docs_folder_dialog(&mut self, ctx: &egui::Context) {
        let Some((mut name, why)) = self.home.docs.new_folder.clone() else {
            return;
        };
        let (Place::Folder(root), Some(dir)) = (self.home.docs.place.clone(), self.home.docs.dir.clone())
        else {
            self.home.docs.new_folder = None;
            return;
        };
        let t = self.theme;
        let (mut close, mut make) = (false, false);
        let mut places = std::mem::take(&mut self.places);
        let here = std::path::Path::new(&dir)
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        egui::Window::new(format!("New folder in {here}"))
            .id(egui::Id::unique("home-new-folder"))
            .frame(super::super::fgasm::dialog_frame(&t))
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, -40.0))
            .auto_sized()
            .show_placed(ctx, &mut places, |ui, places| {
                ui.label(RichText::new("Name").color(t.ink2));
                let f = ui.add(egui::TextEdit::singleline(&mut name).desired_width(260.0));
                places.push(("docs:folder:name".into(), f.rect));
                if !f.has_focus() && name.is_empty() {
                    f.request_focus();
                }
                if f.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    make = true;
                }
                if let Some(w) = &why {
                    ui.label(RichText::new(w).font(theme::small()).color(t.error));
                }
                ui.add_space(S2);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = S2;
                    let m = ui.add_enabled(!name.trim().is_empty(), egui::Button::new("Make folder"));
                    places.push(("docs:folder:make".into(), m.rect));
                    make |= m.clicked();
                    let c = ui.button("Cancel");
                    places.push(("docs:folder:cancel".into(), c.rect));
                    close |= c.clicked();
                });
            });
        self.places = places;
        if close {
            self.home.docs.new_folder = None;
            return;
        }
        if make && !name.trim().is_empty() {
            let at = std::path::Path::new(&dir)
                .join(name.trim())
                .to_string_lossy()
                .into_owned();
            let done = match rel(&root, &at) {
                Some(r) => {
                    let mut tree = DiskTree::new(&root);
                    files::plan_new_folder(&tree, &r)
                        .and_then(|p| files::apply(&mut tree, &p))
                        .map_err(|e| worded(&e))
                }
                None => Err(format!("{} isn't a name a folder can have here.", name.trim())),
            };
            match done {
                Ok(()) => {
                    self.status = format!("Made the folder {}.", name.trim());
                    self.home.docs.new_folder = None;
                    self.home.docs.rescan();
                }
                Err(w) => self.home.docs.new_folder = Some((name, Some(w))),
            }
            return;
        }
        self.home.docs.new_folder = Some((name, why));
    }
}
