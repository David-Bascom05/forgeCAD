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

/// Delete's confirmation: what goes, the documents that use it, and how it is done.
pub struct Confirm {
    pub path: String,
    /// Each use as Where used (Files) words it: the sentence ("frame.fg, line 3: placed as
    /// base") and the Forge text it is (`base = part("plate.fg", ..)`), shown under it.
    pub lines: Vec<(String, String)>,
    /// The files that use it, each once.
    pub users: Vec<String>,
    /// Why it can't be deleted, if it can't.
    pub refused: Option<String>,
    pub how: How,
}

/// Where a confirmed delete is applied.
pub enum How {
    /// On this computer: the plan over the project at `root`.
    Local {
        root: String,
        plan: Plan,
    },
    /// On a server: its plan's preview, sent back to apply.
    Server {
        server: String,
        preview: String,
    },
    None,
}

/// A use said as a sentence: the file, the line, and what it does with the file
/// ("frame.fg, line 3: placed as base"). Ported from PR C's `use_sentence` in
/// `interface/forge-render/src/shell/files_ui.rs` (claude/repo-review-mbdrlj-gaps-files,
/// 602c355b), word for word, taking the use's fields (a server's plan sends them as JSON). Once C
/// lands on main the two become one: Home calls C's.
pub fn use_sentence(file: &str, line: u32, kind: &str, call: &str, text: &str) -> String {
    // the name it is bound to, where the line binds one (`peg = part(..)`)
    let name = text
        .split_once('=')
        .map(|(l, _)| l.trim())
        .filter(|l| !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || c == '_'));
    let what = match (kind, name) {
        ("part", Some(n)) => format!("placed as {n}"),
        ("part", None) => "placed".to_string(),
        ("subassembly", Some(n)) => format!("placed as the subassembly {n}"),
        ("subassembly", None) => "placed as a subassembly".to_string(),
        ("use", Some(n)) => format!("its values and functions used as {n}"),
        ("use", None) => "its values and functions used".to_string(),
        ("drawing", _) => "drawn".to_string(),
        ("in_context", _) => "a plane taken from it".to_string(),
        ("source", _) => "the robot's source".to_string(),
        (_, Some(n)) => format!("read by {call} as {n}"),
        (_, None) if !call.is_empty() => format!("read by {call}"),
        (_, None) => "read".to_string(),
    };
    format!("{file}, line {line}: {what}")
}

impl Confirm {
    /// The files that use what goes (each named once).
    pub fn users(&self) -> Vec<String> {
        self.users.clone()
    }

    fn local(path: String, root: String, plan: Result<Plan, String>) -> Confirm {
        match plan {
            Ok(p) => {
                let lines = p
                    .warnings
                    .iter()
                    .map(|u| {
                        (
                            use_sentence(&u.file, u.line, u.kind.word(), &u.call, &u.text),
                            u.text.clone(),
                        )
                    })
                    .collect();
                let mut users: Vec<String> = p.warnings.iter().map(|u| u.file.clone()).collect();
                users.dedup();
                Confirm {
                    path,
                    lines,
                    users,
                    refused: None,
                    how: How::Local { root, plan: p },
                }
            }
            Err(why) => Confirm {
                path,
                lines: vec![],
                users: vec![],
                refused: Some(why),
                how: How::None,
            },
        }
    }
}

/// A server file operation's answer, from its worker thread.
pub enum ServerReply {
    /// A delete's plan: its confirmation.
    Confirm(Box<Confirm>),
    Done(String),
    Failed(String),
}

/// A JSON value as text.
pub fn json_text(j: &forge_agent::json::Json) -> String {
    let mut s = String::new();
    j.write(&mut s);
    s
}

/// `POST path` on the server `name` with a JSON body: its answer, or the refusal in its words.
#[cfg(not(target_arch = "wasm32"))]
pub fn server_post(name: &str, path: &str, body: &str) -> Result<forge_agent::json::Json, String> {
    use forge_agent::json::Json;
    let r = forge_remote::user_remotes()
        .into_iter()
        .find(|r| r.name == name)
        .filter(|r| r.signed_in())
        .ok_or_else(|| format!("You are signed out of {name}. Sign in to change its files."))?;
    crate::tls::install();
    let (st, text) = forge_remote::http_send(&r.remote(), "POST", path, Some(body))
        .map_err(|_| format!("{name} is offline: it could not be reached. Try again when it is back."))?;
    let j = Json::parse(&text).unwrap_or(Json::Null);
    if st != 200 {
        return Err(j.get("error").and_then(Json::str).map_or_else(
            || format!("{name} answered {st}. Try again, and if it goes on, ask its owner."),
            str::to_string,
        ));
    }
    Ok(j)
}

#[cfg(target_arch = "wasm32")]
pub fn server_post(name: &str, _path: &str, _body: &str) -> Result<forge_agent::json::Json, String> {
    Err(format!(
        "In a page, {name}'s files are changed from its console for now."
    ))
}

/// Plan, then apply, an ask on a server: its words when done.
fn server_op(name: &str, ask: forge_agent::json::Json, done: String) -> ServerReply {
    let run = || -> Result<(), String> {
        let plan = server_post(name, "/api/files/plan", &json_text(&ask))?;
        server_post(
            name,
            "/api/files/apply",
            &format!("{{\"plan\":{}}}", json_text(&plan)),
        )?;
        Ok(())
    };
    match run() {
        Ok(()) => ServerReply::Done(done),
        Err(why) => ServerReply::Failed(why),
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

/// "plate copy.fg", "plate copy 2.fg": the first not among `taken`.
fn free_copy(name: &str, taken: &[String]) -> String {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) => (s.to_string(), format!(".{e}")),
        None => (name.to_string(), String::new()),
    };
    (1..1000)
        .map(|n| {
            if n == 1 {
                format!("{stem} copy{ext}")
            } else {
                format!("{stem} copy {n}{ext}")
            }
        })
        .find(|n| !taken.contains(n))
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
        if d.server_job.is_some() {
            return Some("Wait for the last change to finish.".into());
        }
        let chosen = self.docs_chosen();
        if let Place::Server(name) = &d.place
            && !d.everywhere
        {
            if cfg!(target_arch = "wasm32") {
                return Some(SERVER_OPS_WHY.into());
            }
            let editor = |r: Option<&str>| matches!(r, Some("editor" | "admin"));
            let here = d.dir.as_deref().filter(|x| !x.is_empty()).unwrap_or(name);
            let as_role = |r: Option<&str>, none: &str| r.map_or(none.to_string(), |r| format!("a {r}"));
            return match op {
                "new_folder" if !editor(d.dir_role.as_deref()) => Some(format!(
                    "You can't add folders to {here}: you're {}.",
                    as_role(d.dir_role.as_deref(), "not an editor there")
                )),
                "new_folder" => None,
                _ => match chosen {
                    None => Some("Choose a document in the list first.".into()),
                    Some(e) if e.dir && op == "copy" => {
                        Some("Copy takes a document, not a folder. Choose a document.".into())
                    }
                    Some(e) if !editor(e.badges.role.as_deref()) => Some(format!(
                        "You can't change {}: you're {}.",
                        e.name,
                        as_role(e.badges.role.as_deref(), "not an editor of it")
                    )),
                    Some(_) if op == "copy" && !editor(d.dir_role.as_deref()) => Some(format!(
                        "You can't add files to {here}: you're not an editor there."
                    )),
                    Some(_) => None,
                },
            };
        }
        if let Some(server) = chosen.as_ref().and_then(|e| e.badges.server.clone()) {
            return Some(if cfg!(target_arch = "wasm32") {
                SERVER_OPS_WHY.into()
            } else {
                format!("It is on {server}: change it from {server}'s place.")
            });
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
        if let Some(server) = e.badges.server.clone() {
            let taken: Vec<String> = self.home.docs.entries.iter().map(|x| x.name.clone()).collect();
            // a server keeps names of letters, digits, '-', '_' and '.': "frame-copy.fg"
            let to_name = free_copy(&e.name, &taken).replace(' ', "-");
            let to = match e.path.rsplit_once('/') {
                Some((d, _)) => format!("{d}/{to_name}"),
                None => to_name.clone(),
            };
            let ask = forge_agent::json::Json::obj(vec![
                ("op", "copy".into()),
                ("from", e.path.as_str().into()),
                ("to", to.as_str().into()),
            ]);
            let said = format!("Copied {} to {to_name}.", e.name);
            self.server_spawn(move || server_op(&server, ask, said));
            return;
        }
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
        if let Some(server) = e.badges.server.clone() {
            // the server plans it: the confirmation comes with its users
            let ask = json_text(&forge_agent::json::Json::obj(vec![
                ("op", "remove".into()),
                ("path", e.path.as_str().into()),
            ]));
            let path = e.path.clone();
            self.server_spawn(move || match server_post(&server, "/api/files/plan", &ask) {
                Ok(p) => {
                    use forge_agent::json::Json;
                    let ws: Vec<Json> = match p.get("warnings") {
                        Some(Json::Arr(v)) => v.clone(),
                        _ => vec![],
                    };
                    let f = |w: &Json, k: &str| w.get(k).and_then(Json::str).unwrap_or("").to_string();
                    let lines = ws
                        .iter()
                        .map(|w| {
                            (
                                use_sentence(
                                    &f(w, "file"),
                                    w.get("line").and_then(Json::num).unwrap_or(0.0) as u32,
                                    &f(w, "kind"),
                                    &f(w, "call"),
                                    &f(w, "text"),
                                ),
                                f(w, "text"),
                            )
                        })
                        .collect();
                    let mut users: Vec<String> = ws.iter().map(|w| f(w, "file")).collect();
                    users.dedup();
                    ServerReply::Confirm(Box::new(Confirm {
                        path,
                        lines,
                        users,
                        refused: None,
                        how: How::Server {
                            server,
                            preview: json_text(&p),
                        },
                    }))
                }
                Err(why) => ServerReply::Failed(why),
            });
            return;
        }
        let place = self.home.docs.place.clone();
        let Some(root) = root_for(&place, &e.path) else {
            return;
        };
        let Some(r) = rel(&root, &e.path) else { return };
        let plan = files::plan_remove(&DiskTree::new(&root), &r).map_err(|e| worded(&e));
        self.home.docs.confirm = Some(Confirm::local(e.path, root, plan));
    }

    /// A server file operation on a worker thread; its answer is taken in `docs_server_poll`.
    fn server_spawn(&mut self, f: impl FnOnce() -> ServerReply + Send + 'static) {
        let (tx, rx) = std::sync::mpsc::channel();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = std::thread::Builder::new()
                .name("home-files".into())
                .spawn(move || {
                    let _ = tx.send(f());
                });
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = tx.send(f());
        }
        self.home.docs.server_job = Some(rx);
    }

    /// A server file operation's answer: its confirmation, or what was done, or why not.
    pub(super) fn docs_server_poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.home.docs.server_job else {
            return;
        };
        match rx.try_recv() {
            Ok(r) => {
                self.home.docs.server_job = None;
                match r {
                    ServerReply::Confirm(c) => self.home.docs.confirm = Some(*c),
                    ServerReply::Done(said) => {
                        self.status = said;
                        self.home.docs.rescan();
                    }
                    ServerReply::Failed(why) => self.status = why,
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(30))
            }
            Err(_) => self.home.docs.server_job = None,
        }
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
        let lines = c.lines.clone();
        let refused = c.refused.clone();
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
                    // as Files' Where used says them: the sentence, the Forge text under it
                    for (k, (sentence, text)) in lines.iter().enumerate() {
                        let r = ui.label(RichText::new(sentence).font(theme::body()).color(t.ink));
                        places.push((format!("docs:confirm:use:{k}"), r.rect));
                        let r = ui.add(
                            egui::Label::new(RichText::new(text).font(theme::code()).color(t.ink2))
                                .truncate(),
                        );
                        r.on_hover_text(text);
                        ui.add_space(2.0);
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
            self.home.docs.selected = None;
            match c.how {
                How::Local { root, plan } => {
                    self.status = match files::apply(&mut DiskTree::new(&root), &plan) {
                        Ok(()) => format!("Deleted {name}."),
                        Err(why) => format!("{name} was not deleted: {}", worded(&why)),
                    };
                    self.home.docs.rescan();
                }
                How::Server { server, preview } => {
                    let said = format!("Deleted {name}.");
                    self.server_spawn(move || {
                        match server_post(&server, "/api/files/apply", &format!("{{\"plan\":{preview}}}")) {
                            Ok(_) => ServerReply::Done(said),
                            Err(why) => ServerReply::Failed(format!("{name} was not deleted: {why}")),
                        }
                    });
                }
                How::None => {}
            }
        } else if close {
            self.home.docs.confirm = None;
        }
    }

    /// New folder's dialog: a name, Make, Cancel; a refusal stays under the field.
    fn docs_folder_dialog(&mut self, ctx: &egui::Context) {
        let Some((mut name, why)) = self.home.docs.new_folder.clone() else {
            return;
        };
        let (root, dir) = match (self.home.docs.place.clone(), self.home.docs.dir.clone()) {
            (Place::Folder(root), Some(dir)) => (Some(root), dir),
            (Place::Server(name), Some(dir)) => (None, if dir.is_empty() { name } else { dir }),
            _ => {
                self.home.docs.new_folder = None;
                return;
            }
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
        if make
            && !name.trim().is_empty()
            && root.is_none()
            && let Place::Server(server) = self.home.docs.place.clone()
        {
            let rel_dir = self.home.docs.dir.clone().unwrap_or_default();
            let path = if rel_dir.is_empty() {
                name.trim().to_string()
            } else {
                format!("{rel_dir}/{}", name.trim())
            };
            let ask = forge_agent::json::Json::obj(vec![
                ("op", "new_folder".into()),
                ("path", path.as_str().into()),
            ]);
            let said = format!("Made the folder {}.", name.trim());
            self.home.docs.new_folder = None;
            self.server_spawn(move || server_op(&server, ask, said));
            return;
        }
        let Some(root) = root else {
            self.home.docs.new_folder = Some((name, why));
            return;
        };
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
