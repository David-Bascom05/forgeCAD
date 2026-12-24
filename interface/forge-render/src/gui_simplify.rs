//! Simplify's host: the panel's preview, its OK, a derived document's link and its checks, each
//! a background job (`plat::spawn`: a thread natively, a worker in the threaded page) running
//! `forge_lang::simplify::doc`, the code `forgecad simplify` runs. The view gets the preview's
//! colours and envelope boxes, and its clicks keep or remove a face.

use super::Gui;
use crate::render::{Entity, FaceColour};
use crate::shell::simplify::{Ask, LinkView, PartBox, Previewed, Refusal, Tint};
use forge_lang::simplify::Rules;
use forge_lang::simplify::doc::{self, Relink};
use forge_math::Point3;
use forge_topo::{FaceId, Name};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

type Got<T> = Option<Receiver<T>>;
/// A derived document's source looked at: the document, and its source and whether it changed.
type Checked = (String, Result<(PathBuf, bool), String>);

/// What the host has in flight, and what it last asked.
#[derive(Default)]
pub struct SimplifyHost {
    /// The source, rules and source text the last preview was asked for.
    asked: Option<(String, Rules, u64)>,
    preview: Got<Result<Previewed, String>>,
    ok: Got<Result<PathBuf, String>>,
    relink: Got<(String, Result<String, String>)>,
    check: Got<Checked>,
    /// The document and saved text the link view was read from.
    link_of: Option<(String, u64)>,
    /// When the source was last looked at.
    checked_at: f64,
    clicks: u32,
}

/// How often a derived document's source is looked at again while it's open.
const CHECK_EVERY_MS: f64 = if crate::plat::INLINE_JOBS {
    // a page with one thread builds the source between frames: less often
    15000.0
} else {
    4000.0
};

fn hash(s: &str) -> u64 {
    forge_math::hash::hash128(s.as_bytes()) as u64
}

/// The preview of `source` by `rules`, as `simplify preview` makes it, with the parts' boxes.
pub fn previewed(source: &Path, rules: &Rules) -> Result<Previewed, String> {
    let (src, model) = doc::preview(source, rules, None)?;
    let report = doc::preview_report(&src, &model).to_string();
    let parts = src
        .parts()
        .map(|(id, frame, b)| {
            let corners = [0, 1, 2, 3, 4, 5, 6, 7].map(|i| {
                let p = Point3::new(
                    if i & 1 == 0 { b.x.lo } else { b.x.hi },
                    if i & 2 == 0 { b.y.lo } else { b.y.hi },
                    if i & 4 == 0 { b.z.lo } else { b.z.hi },
                );
                let w = frame.point_to_world(p);
                [w.x, w.y, w.z]
            });
            let d = forge_math::Vec3::new(b.x.width(), b.y.width(), b.z.width()).length();
            PartBox {
                id: id.to_string(),
                corners,
                diagonal: d,
                cylinder: None,
            }
        })
        .collect::<Vec<PartBox>>();
    // a cylinder envelope as the engine made it: its cylindrical face's axis and radius, its ends
    // where the body's vertices reach along that axis
    let mut parts = parts;
    for b in &mut parts {
        let Some(diameter) = model
            .changes
            .iter()
            .find(|c| *c.part == *b.id && c.action == "envelope cylinder")
            .and_then(|c| c.size)
        else {
            continue;
        };
        // its own body, or the merged one it is now part of
        let Some((_, body)) = model
            .parts
            .iter()
            .find(|(id, _)| *id == b.id)
            .or_else(|| model.parts.iter().find(|(id, _)| id == "merged"))
        else {
            continue;
        };
        b.cylinder = body.face_ids().find_map(|f| {
            let forge_geom::Surface::Cylinder(c) = &body.face(f).surface else {
                return None;
            };
            if (2.0 * c.radius - diameter).abs() > 1e-6 {
                return None;
            }
            let (o, z) = (c.frame.origin, c.frame.z().get());
            // the vertices on this cylinder, along its axis: its two ends
            let along: Vec<f64> = body
                .vertex_ids()
                .map(|v| body.vertex(v).point - o)
                .filter(|d| {
                    let a = d.dot(z);
                    ((d.length_sq() - a * a).max(0.0).sqrt() - c.radius).abs() < 1e-6
                })
                .map(|d| d.dot(z))
                .collect();
            let lo = along.iter().copied().fold(f64::MAX, f64::min);
            let hi = along.iter().copied().fold(f64::MIN, f64::max);
            let end = |t: f64| {
                let p = o + z * t;
                [p.x, p.y, p.z]
            };
            (lo < hi).then(|| (end(lo), end(hi), c.radius))
        });
    }
    Ok(Previewed {
        faces_before: src.faces().count(),
        faces_in: src
            .faces()
            .map(|(part, name, _)| (part.to_string(), name))
            .collect(),
        states: src.states.clone(),
        chosen: src.chosen.clone(),
        faces_after: model.parts.iter().map(|(_, b)| b.face_ids().count()).sum(),
        changes: model.changes,
        parts,
        report,
    })
}

/// Where OK writes: the name in the source's folder.
pub fn output_path(source: &str, name: &str) -> PathBuf {
    Path::new(source)
        .parent()
        .map_or_else(|| PathBuf::from(name), |d| d.join(name))
}

impl Gui {
    /// Each frame: the link of the document in view, the panel's preview, its clicks, its asks.
    /// True when an answer came this frame: the panel needs another frame to lay it out.
    pub(super) fn simplify_tick(&mut self) -> bool {
        self.simplify_link();
        self.simplify_preview();
        self.simplify_clicks();
        self.simplify_asks();
        self.simplify_answers()
    }

    /// The open document's link, read again whenever its saved text changes; its source looked at
    /// now and then (a build of it: in the background).
    fn simplify_link(&mut self) {
        // nothing hashed or copied per frame for a document that isn't a derived one (its first
        // line says so): only its length marks a change
        let key = self.fg.as_ref().and_then(|s| {
            let derived = s.saved.starts_with(doc::HEADER);
            Some((
                s.path.clone()?,
                if derived {
                    hash(&s.saved)
                } else {
                    s.saved.len() as u64
                },
            ))
        });
        if key != self.simp.link_of {
            self.simp.link_of = key;
            let doc = self
                .fg
                .as_ref()
                .and_then(|s| Some((s.path.clone()?, s.saved.clone())));
            self.shell.simplify.link = doc.and_then(|(path, saved)| {
                let l = doc::linked(&saved)?;
                Some(match l {
                    Ok(l) => {
                        // `plate.fg#bare`: the file, and the state it was made from
                        let (file, state) = forge_lang::simplify::split_state(&l.source);
                        let abs = Path::new(&path)
                            .parent()
                            .map(|d| d.join(&file))
                            .and_then(|p| forge_dirs::fs::canonicalize(p).ok())
                            .map(|p| p.display().to_string());
                        LinkView {
                            path,
                            state,
                            source: l.source.display().to_string(),
                            problem: abs.is_none().then(|| "The source is missing".to_string()),
                            source_abs: abs,
                            paused: l.paused,
                            rules: l.rules,
                            changed: None,
                            checking: false,
                            busy: false,
                        }
                    }
                    Err(e) => LinkView {
                        path,
                        state: None,
                        source: String::new(),
                        source_abs: None,
                        paused: false,
                        rules: Rules::default(),
                        changed: None,
                        checking: false,
                        problem: Some(e),
                        busy: false,
                    },
                })
            });
            self.simp.checked_at = f64::NEG_INFINITY;
        }
        let now = crate::viewer::now_ms();
        if let Some(l) = &self.shell.simplify.link
            && l.problem.is_none()
            && !l.paused
            && !l.checking
            && !l.busy
            && self.simp.check.is_none()
            && now - self.simp.checked_at > CHECK_EVERY_MS
        {
            self.simp.checked_at = now;
            let path = l.path.clone();
            self.shell.simplify.asks.push(Ask::Check(path));
        }
    }

    /// The panel's preview: asked again in the background whenever its rules or the source
    /// change, one at a time; the last stays on screen while the next runs.
    fn simplify_preview(&mut self) {
        // no panel: nothing to do, and the source's text is not hashed
        if self.shell.simplify.panel.is_none() {
            self.simp.asked = None;
            return;
        }
        let saved = self
            .fg
            .as_ref()
            .and_then(|s| Some((s.path.clone()?, s.src != s.saved, hash(&s.saved))));
        let Some(p) = &mut self.shell.simplify.panel else {
            self.simp.asked = None;
            return;
        };
        let (unsaved, text) = match &saved {
            Some((path, dirty, h)) if *path == p.source => (*dirty, *h),
            _ => (false, 0),
        };
        p.unsaved = unsaved;
        let key = (p.named_source(), p.rules(), text);
        if p.busy || self.simp.preview.is_some() || self.simp.asked.as_ref() == Some(&key) {
            return;
        }
        p.busy = true;
        let (source, rules) = (PathBuf::from(&key.0), key.1.clone());
        self.simp.asked = Some(key);
        let (send, recv) = channel();
        self.simp.preview = Some(recv);
        let waker = self.waker.clone();
        crate::plat::spawn("forge-simplify", move || {
            let _ = send.send(previewed(&source, &rules));
            waker();
        });
    }

    /// A click in the view while the panel is up: the face keeps or goes.
    fn simplify_clicks(&mut self) {
        let Some(v) = &self.view else { return };
        let (clicks, hit) = (v.nav.clicks, v.nav.last_click);
        if clicks == self.simp.clicks {
            return;
        }
        self.simp.clicks = clicks;
        if self.shell.simplify.panel.is_none() {
            return;
        }
        let Some((pl, Entity::Face(f))) = hit else { return };
        let Some((part, name)) = self.simplify_face(pl, f) else {
            return;
        };
        if let Some(p) = &mut self.shell.simplify.panel
            && let Some(words) = p.toggle(&part, name)
        {
            self.shell.status = words;
        }
    }

    /// A placement's face as Simplify names it: its part ("part" for a part, the occurrence's
    /// path in an assembly) and the face's kernel name.
    fn simplify_face(&self, pl: u32, face: u32) -> Option<(String, Name)> {
        let d = self.inspector.data.as_ref()?;
        let &(mesh, _) = d.placed.get(pl as usize)?;
        let b = d.bodies.get(mesh)?;
        if face as usize >= b.faces.len() {
            return None;
        }
        let part = d
            .names
            .get(pl as usize)
            .filter(|n| !n.is_empty())
            .cloned()
            .unwrap_or_else(|| "part".into());
        Some((part, b.face(FaceId(face)).name))
    }

    /// The engine's words as the panel says them, with how many of the faces they name the view
    /// can draw (only those are claimed to be red).
    fn simplify_refusal(&self, words: String) -> Refusal {
        let source = self.shell.simplify.panel.as_ref().map_or(String::new(), |p| {
            Path::new(&p.source)
                .file_name()
                .map_or(p.source.clone(), |n| n.to_string_lossy().to_string())
        });
        let mut r = Refusal::of(words, &source);
        let names: std::collections::HashSet<Name> = self
            .inspector
            .data
            .iter()
            .flat_map(|d| d.bodies.iter())
            .flat_map(|b| b.face_ids().map(|f| b.face(f).name))
            .collect();
        r.shown = r.faces.iter().filter(|f| names.contains(f)).count();
        r
    }

    /// The preview's colours on the view's faces, while the panel is up.
    pub(super) fn simplify_colours(&self) -> Option<Vec<FaceColour>> {
        let p = self.shell.simplify.panel.as_ref()?;
        let d = self.inspector.data.as_ref()?;
        let t = self.shell.theme;
        let tints = p.tints();
        let out_parts = p.excluded();
        // a picked state: what the view draws that the state has not (a suppressed feature's
        // faces, a suppressed occurrence) is greyed as left out
        let state_faces = p.state.as_ref().and(p.ready()).map(|r| &r.faces_in);
        let mut out = vec![];
        for (pl, &(mesh, _)) in d.placed.iter().enumerate() {
            let Some(b) = d.bodies.get(mesh) else { continue };
            let part = d
                .names
                .get(pl)
                .filter(|n| !n.is_empty())
                .map_or("part", String::as_str);
            let out_of = out_parts.contains(part);
            for f in b.face_ids() {
                let name = b.face(f).name;
                let tint = tints
                    .iter()
                    .filter(|(p, n, _)| (p.is_empty() || p == part) && *n == name)
                    .map(|x| x.2)
                    // the pointer's over the rest; a refusal's over everything
                    .max_by_key(|t| match t {
                        Tint::Refused => 3,
                        Tint::Hover => 2,
                        Tint::Kept => 1,
                        Tint::Goes => 0,
                    });
                let rgba = match tint {
                    Some(x) => crate::shell::simplify::rgba(&t, x),
                    // a component left out: dark grey, on either theme
                    None if out_of => [0x4A, 0x4F, 0x57, 215],
                    None if state_faces.is_some_and(|s| !s.contains(&(part.to_string(), name))) => {
                        [0x4A, 0x4F, 0x57, 215]
                    }
                    None => continue,
                };
                out.push(FaceColour {
                    placement: pl as u32,
                    face: f.0,
                    rgba,
                });
            }
        }
        Some(out)
    }

    /// The envelopes the preview makes, as ghost boxes.
    pub(super) fn simplify_world(
        &self,
        cam: &crate::camera::Camera,
        size: (u32, u32),
        out: &mut Vec<crate::origin::WorldVert>,
    ) {
        let Some(p) = &self.shell.simplify.panel else {
            return;
        };
        for c in p.envelopes() {
            crate::ghost::ghost_corners(c.map(|q| q.map(|x| x as f32)), cam, size, out);
        }
        for (a, b, r) in p.cylinders() {
            let f = |q: [f64; 3]| q.map(|x| x as f32);
            crate::ghost::ghost_cylinder(f(a), f(b), r as f32, cam, size, out);
        }
    }

    fn simplify_asks(&mut self) {
        for ask in std::mem::take(&mut self.shell.simplify.asks) {
            match ask {
                Ask::Open(path) => self.open(&path),
                Ask::Check(path) => {
                    if let Some(l) = &mut self.shell.simplify.link {
                        l.checking = true;
                    }
                    let (send, recv) = channel();
                    self.simp.check = Some(recv);
                    let waker = self.waker.clone();
                    crate::plat::spawn("forge-simplify", move || {
                        let got = doc::source_changed(Path::new(&path), None);
                        let _ = send.send((path, got));
                        waker();
                    });
                }
                Ask::Relink(path, how) => self.simplify_relink(path, how),
                Ask::Ok => {
                    let Some(p) = &self.shell.simplify.panel else {
                        continue;
                    };
                    let rules = p.rules();
                    let (send, recv) = channel();
                    self.simp.ok = Some(recv);
                    let waker = self.waker.clone();
                    let (source, derived, out, detach) = (
                        p.named_source(),
                        p.derived.clone(),
                        output_path(&p.source, &p.name),
                        p.break_link,
                    );
                    crate::plat::spawn("forge-simplify", move || {
                        let got = match derived {
                            Some(d) => {
                                doc::relink(Path::new(&d), Relink::Refresh(Some(Box::new(rules))), None)
                                    .map(|_| PathBuf::from(d))
                            }
                            None => {
                                doc::create(Path::new(&source), rules, &out, None).and_then(|(_, path)| {
                                    if detach {
                                        doc::relink(&path, Relink::Detach, None)?;
                                    }
                                    Ok(path)
                                })
                            }
                        };
                        let _ = send.send(got);
                        waker();
                    });
                }
            }
        }
    }

    fn simplify_relink(&mut self, path: String, how: Relink) {
        if let Some(l) = &mut self.shell.simplify.link {
            l.busy = true;
            l.problem = None;
        }
        let (send, recv) = channel();
        self.simp.relink = Some(recv);
        let waker = self.waker.clone();
        crate::plat::spawn("forge-simplify", move || {
            let done = match &how {
                Relink::Refresh(_) => "Updated from the source",
                Relink::Pause => "Link paused",
                Relink::Resume => "Link resumed",
                Relink::Detach => "Link broken: a plain part now",
            };
            let got = doc::relink(Path::new(&path), how, None).map(|_| done.to_string());
            let _ = send.send((path, got));
            waker();
        });
    }

    fn simplify_answers(&mut self) -> bool {
        let mut came = false;
        if let Some(r) = &self.simp.preview
            && let Ok(got) = r.try_recv()
        {
            self.simp.preview = None;
            let refused = got.as_ref().err().map(|e| self.simplify_refusal(e.clone()));
            if let Some(p) = &mut self.shell.simplify.panel {
                p.busy = false;
                p.shown = Some(match refused {
                    Some(r) => Err(r),
                    None => {
                        let got = got.expect("not refused");
                        // the states to pick from; the file's own choice only from a preview of it
                        p.states = got.states.clone();
                        if p.state.is_none() {
                            p.file_chosen = got.chosen.clone();
                        }
                        Ok(std::sync::Arc::new(got))
                    }
                });
            }
            if let Some(v) = &mut self.view {
                v.mark_dirty();
            }
            came = true;
        }
        if let Some(r) = &self.simp.ok
            && let Ok(got) = r.try_recv()
        {
            self.simp.ok = None;
            came = true;
            match got {
                Ok(path) => {
                    let open = self
                        .shell
                        .simplify
                        .panel
                        .as_ref()
                        .is_some_and(|p| p.open_after || p.derived.is_some());
                    self.shell.simplify.panel = None;
                    let name = path
                        .file_name()
                        .map_or(String::new(), |n| n.to_string_lossy().to_string());
                    self.check_files();
                    self.simp.link_of = None;
                    if open {
                        let path = path.display().to_string();
                        if self.fg.as_ref().and_then(|s| s.path.as_deref()) != Some(path.as_str()) {
                            self.open(&path);
                        }
                    }
                    self.shell.status = format!("Simplified: {name}");
                }
                Err(e) => {
                    let r = self.simplify_refusal(e);
                    if let Some(p) = &mut self.shell.simplify.panel {
                        p.writing = false;
                        p.error = Some(r);
                    }
                }
            }
        }
        if let Some(r) = &self.simp.relink
            && let Ok((path, got)) = r.try_recv()
        {
            self.simp.relink = None;
            came = true;
            // the document changed on disk: read it again, and its link with it
            self.check_files();
            self.simp.link_of = None;
            match got {
                Ok(words) => self.shell.status = words,
                Err(e) => {
                    self.shell.status = e.clone();
                    self.simplify_link();
                    if let Some(l) = self.shell.simplify.link.as_mut().filter(|l| l.path == path) {
                        l.problem = Some(e);
                    }
                }
            }
        }
        if let Some(r) = &self.simp.check
            && let Ok((path, got)) = r.try_recv()
        {
            self.simp.check = None;
            came = true;
            if let Some(l) = self.shell.simplify.link.as_mut().filter(|l| l.path == path) {
                l.checking = false;
                match got {
                    Ok((_, changed)) => l.changed = Some(changed),
                    Err(e) => l.problem = Some(e),
                }
            }
        }
        came
    }
}
