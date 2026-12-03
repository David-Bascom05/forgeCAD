//! Forge (.fg) parts for agents: build, check, query, measure, render, export, and `edit`, which
//! takes typed ops. Every reply is typed JSON: errors, warnings
//! and lints with their spans and their fixes as ops, which `edit` takes back as they are. Each
//! file's build stages are kept, so a rebuild starts at the first feature that changed.

use forge_agent::json::Json;
use forge_agent::select::{self, Ent, View};
use forge_agent::{facemesh, measure, render};
use forge_lang::build::Cache;
use forge_lang::error::{Error, Op};
use forge_lang::{Options, Run, edit, report};
use forge_topo::Body;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The tools a part file takes, on the command line and over `serve`/`mcp`.
pub const COMMANDS: [&str; 12] = [
    "build",
    "check",
    "query",
    "measure",
    "render",
    "export",
    "edit",
    "diff",
    "cam",
    "bend",
    "schematic",
    "pcb",
];

/// A tool's arguments: the file, and its words (a selector, the refs to measure, the view, the
/// ops).
#[derive(Clone, Debug, Default)]
pub struct Args {
    pub file: String,
    pub words: Vec<String>,
    /// `render`: a selector whose entities are labelled.
    pub labels: Option<String>,
    /// `render`: the picture's long side.
    pub px: Option<usize>,
    /// `query`, `measure`, `render`: the part as it stood after this feature (its id).
    pub at: Option<String>,
    /// `edit`: the version (`version` in a reply) the ops were written against; refused if the
    /// file has moved on.
    pub base: Option<String>,
    /// `build`, `check`: the configuration of a part family to build (its `configs` row).
    pub config: Option<String>,
}

/// A tool's answer: plain text, its typed JSON, and the bytes of a picture or a file.
pub struct Reply {
    pub ok: bool,
    pub text: String,
    pub json: Json,
    pub png: Option<Vec<u8>>,
}

#[derive(Default)]
pub struct Session {
    root: Option<PathBuf>,
    writable: bool,
    schematic: forge_lang::schematic::Cache,
    /// Each file's stages, by its real path.
    caches: HashMap<PathBuf, Cache>,
}

pub(crate) fn fail(msg: impl Into<String>) -> Reply {
    let msg = msg.into();
    Reply {
        ok: false,
        text: format!("error: {msg}"),
        json: Json::obj(vec![("ok", false.into()), ("error", msg.into())]),
        png: None,
    }
}

/// A typed error as the reply: its record, and its fixes.
fn typed(e: &Error, src: &str) -> Reply {
    let j = e.json(src);
    Reply {
        ok: false,
        text: format!("error {}: {}", e.kind(), e.text()),
        json: Json::obj(vec![("ok", false.into()), ("error", j)]),
        png: None,
    }
}

/// An export refused (`forge_lang::export::refusal`): a failed build, naming the feature and with
/// the build's fixes, or a body that is not a valid solid, with its check problems. No file.
fn refused(run: &Run, src: &str) -> Option<Reply> {
    let r = forge_lang::export::refusal(run)?;
    let mut text = format!("error {}: {}", r.kind(), r.text());
    for fx in r.fixes() {
        let mut s = String::new();
        fx.json().write(&mut s);
        text.push_str(&format!("\n  fix: {s}"));
    }
    Some(Reply {
        ok: false,
        text,
        json: Json::obj(vec![("ok", false.into()), ("error", r.json(src))]),
        png: None,
    })
}

fn obj_push(j: &mut Json, k: &str, v: Json) {
    if let Json::Obj(f) = j {
        f.push((k.into(), v));
    }
}

/// A file's version: a hash of its text, which `edit --base` takes back.
pub fn version(text: &str) -> String {
    format!("{:016x}", forge_math::hash::hash128(text.as_bytes()) as u64)
}

/// The part a selector, measure or picture looks at: the finished part, or with `--at` the part
/// as it stood after that feature; how many kernel features it holds, and the file it is of.
struct Staged {
    body: Body,
    n: usize,
    path: PathBuf,
    /// Each built feature's id and kernel index, in the document's order.
    feats: Vec<(String, usize)>,
    /// Each solid's faces and edges in `body`, and the feature that made it.
    spans: Vec<forge_lang::build::Span>,
}

/// The features an id names: itself, or every feature a call or loop of that name made
/// (`lug` holds `lug.boss`, `bolt` holds `bolt[1]`). Their kernel indices.
fn feats_named(feats: &[(String, usize)], name: &str) -> Vec<usize> {
    let exact: Vec<usize> = feats.iter().filter(|f| f.0 == name).map(|f| f.1).collect();
    if !exact.is_empty() {
        return exact;
    }
    feats
        .iter()
        .filter(|f| {
            f.0.strip_prefix(name)
                .is_some_and(|r| r.starts_with('.') || r.starts_with('['))
        })
        .map(|f| f.1)
        .collect()
}

fn no_feature(feats: &[(String, usize)], name: &str) -> String {
    let mut ids: Vec<&str> = feats.iter().map(|f| f.0.as_str()).collect();
    ids.dedup();
    let more = if ids.len() > 30 { " .." } else { "" };
    ids.truncate(30);
    format!(
        "'{name}' is no built feature of the part (features: {}{more})",
        ids.join(" ")
    )
}

impl Session {
    pub fn new(root: Option<PathBuf>, writable: bool) -> Session {
        Session {
            root,
            writable,
            caches: HashMap::new(),
            schematic: Default::default(),
        }
    }

    fn pcb_reply(&self, path: &Path, src: &str, words: &[String]) -> Reply {
        use forge_lang::pcb;
        let mut json = pcb::query(src, path.parent(), self.root.as_deref(), words)
            .unwrap_or_else(|err| err.json_for(pcb::SCHEMA));
        obj_push(&mut json, "version", version(src).into());
        Reply {
            ok: json.get("ok") == Some(&Json::Bool(true)),
            text: json.to_string(),
            json,
            png: None,
        }
    }

    fn schematic_reply(&mut self, path: &Path, src: &str, words: &[String]) -> Reply {
        if words == ["pdf"] {
            let result = forge_lang::schematic::compile(src, path.parent(), self.root.as_deref())
                .and_then(|(d, c)| forge_lang::schematic::sheet_pdf(&d, &c));
            return match result {
                Ok(bytes) => Reply {
                    ok: true,
                    text: format!("{} bytes", bytes.len()),
                    json: Json::obj(vec![
                        ("ok", true.into()),
                        ("media_type", "application/pdf".into()),
                        ("mime", "application/pdf".into()),
                        ("format", "pdf".into()),
                        ("version", version(src).into()),
                    ]),
                    png: Some(bytes),
                },
                Err(e) => Reply {
                    ok: false,
                    text: e.message.clone(),
                    json: e.json(),
                    png: None,
                },
            };
        }
        let result = self.schematic.query(path, self.root.as_deref(), src, words);
        let ok = result.is_ok();
        let mut json = result.unwrap_or_else(|err| err.json());
        obj_push(&mut json, "version", version(src).into());
        Reply {
            ok,
            text: json.to_string(),
            json,
            png: None,
        }
    }
    fn edited_report(&mut self, path: &Path, text: &str) -> Reply {
        if forge_lang::pcb::is_document(text) {
            self.pcb_reply(path, text, &[])
        } else if forge_lang::schematic::is_document(text) {
            self.schematic_reply(path, text, &[])
        } else {
            let run = self.run_src(path, text, true);
            Self::report(&run, text)
        }
    }

    /// The file's real path: a .fg file, under the root if there is one. Rooted, every refusal
    /// reads the same, so a client learns nothing of paths outside it.
    fn path(&self, file: &str) -> Result<PathBuf, String> {
        let real = std::fs::canonicalize(file)
            .ok()
            .filter(|r| r.extension().is_some_and(|x| x == "fg"));
        match (&self.root, real) {
            (Some(root), Some(r)) if r.starts_with(root) => Ok(r),
            (Some(_), _) => Err(format!("{file}: not a .fg part file under the root")),
            (None, Some(r)) => Ok(r),
            (None, None) => Err(format!("{file}: no such .fg part file")),
        }
    }

    fn read(&self, file: &str) -> Result<(PathBuf, String), String> {
        let p = self.path(file)?;
        let src = std::fs::read_to_string(&p).map_err(|_| format!("{file}: cannot read"))?;
        Ok((p, src))
    }

    /// Runs the text through the file's kept stages.
    fn run_src(&mut self, path: &Path, src: &str, build: bool) -> Run {
        let cache = self.caches.remove(path).unwrap_or_default();
        let opts = Options {
            build,
            dir: path.parent().map(Path::to_path_buf),
            root: self.root.clone(),
            // a refused round's or shell's size comes back with the largest that builds
            fit_sizes: build,
            ..Options::default()
        };
        let (run, cache) = forge_lang::run(src, opts, cache);
        // a check builds nothing: the stages are the last build's still
        if build {
            self.caches.insert(path.to_path_buf(), cache);
        }
        run
    }

    fn built(&mut self, file: &str) -> Result<(Run, String), String> {
        let (p, src) = self.read(file)?;
        let run = self.run_src(&p, &src, true);
        Ok((run, src))
    }

    /// The run as the reply: the report, each sheet's bends, and the file's version.
    fn report(run: &Run, src: &str) -> Reply {
        let mut json = report::json(run, src);
        obj_push(&mut json, "version", version(src).into());
        if !run.sheets.is_empty() {
            obj_push(
                &mut json,
                "sheets",
                Json::Arr(run.sheets.iter().map(|s| s.json()).collect()),
            );
        }
        Reply {
            // a part that built but is no valid solid is a failed build
            ok: run.succeeded(),
            text: report::text(run, src),
            json,
            png: None,
        }
    }

    /// `params` holds a tool's arguments as sent (an op may be an object, not text).
    pub fn run(&mut self, cmd: &str, a: &Args, params: &Json) -> Reply {
        if a.at.is_some() && !matches!(cmd, "query" | "measure" | "render") {
            return fail("--at goes with query, measure and render");
        }
        if a.base.is_some() && cmd != "edit" {
            return fail("--base goes with edit");
        }
        let r = match cmd {
            "build" | "check" => self.read(&a.file).and_then(|(path, src)| {
                let src = match &a.config {
                    None => src,
                    Some(row) => forge_lang::configs::choose(&src, row).map_err(|e| e.to_string())?,
                };
                if forge_lang::pcb::is_document(&src) {
                    return Ok(if cmd == "check" {
                        self.pcb_reply(&path, &src, &["drc".into()])
                    } else {
                        self.pcb_reply(&path, &src, &a.words)
                    });
                }
                if forge_lang::schematic::is_document(&src) {
                    let mut r = self.schematic_reply(&path, &src, &a.words);
                    if cmd == "check" && r.json.get("erc_ok") == Some(&Json::Bool(false)) {
                        r.ok = false;
                        if let Json::Obj(fields) = &mut r.json
                            && let Some((_, ok)) = fields.iter_mut().find(|(k, _)| k == "ok")
                        {
                            *ok = false.into();
                        }
                        r.text = r.json.to_string();
                    }
                    return Ok(r);
                }
                if cmd == "build" && forge_lang::urdf::is_setup(&src) {
                    return self.build_setup(a);
                }
                let run = self.run_src(&path, &src, cmd == "build");
                Ok(Self::report(&run, &src))
            }),
            "query" => self.query(a),
            "measure" => self.measure(a),
            "render" => self.render(a),
            "export" => self.export(a),
            "edit" => self.edit(a, params),
            "diff" => self.diff(a),
            "cam" => self.cam(a),
            "bend" => self.bend(a),
            "pcb" => self.read(&a.file).map(|(p, s)| self.pcb_reply(&p, &s, &a.words)),
            "schematic" => self
                .read(&a.file)
                .map(|(path, src)| self.schematic_reply(&path, &src, &a.words)),
            _ => Err(format!(
                "unknown command '{cmd}' ({}; a part changes by edit F OP)",
                COMMANDS.join(" ")
            )),
        };
        let mut r = r.unwrap_or_else(fail);
        // a refused or failed export, program or sheet carries no file: nothing to write, over
        // MCP or on the command line (research/kernel-audit/export-integrity.md)
        if !r.ok && matches!(cmd, "export" | "cam" | "bend") {
            r.png = None;
        }
        r
    }

    /// `bend F [sheet]`: a bending document's reply (`forgecad.bending/1`): the press-brake
    /// program simulated as it states; with `sheet`, the setup sheet (HTML) is the file.
    fn bend(&mut self, a: &Args) -> Result<Reply, String> {
        let path = self.path(&a.file)?;
        let src = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let b = forge_bend_lang::run(&src, &dir);
        let mut text = String::new();
        for (at, e) in &b.errors {
            text.push_str(&format!("error {at}: {e}\n"));
        }
        if let Some(sim) = &b.sim {
            text.push_str(&format!(
                "{} on {}\n",
                if sim.plan.feasible {
                    "feasible"
                } else {
                    "not feasible"
                },
                sim.tooling.press.id
            ));
            for (i, st) in sim.plan.steps.iter().enumerate() {
                let fails: Vec<&str> = st.failures().iter().map(|c| c.rule.word()).collect();
                text.push_str(&format!(
                    "{}. {} {} on {}: {}\n",
                    i + 1,
                    sim.names[st.bend],
                    st.punch,
                    st.die,
                    if fails.is_empty() {
                        "pass".to_string()
                    } else {
                        fails.join(", ")
                    }
                ));
            }
        }
        // `sheet`: the setup sheet; `program`: the press-brake program the document asks for
        let file = match a.words.first().map(String::as_str) {
            Some("sheet") => Some(b.sheet().into_bytes()),
            Some("program") => match b.program_text() {
                Some(Ok((t, _, notes))) => {
                    for n in notes {
                        text.push_str(&format!("program: {n}\n"));
                    }
                    Some(t.into_bytes())
                }
                Some(Err(e)) => return Err(e),
                None => {
                    return Err(
                        "the document asks for no program: add `prog = program(format: \"cincinnati\")`"
                            .into(),
                    );
                }
            },
            _ => None,
        };
        Ok(Reply {
            ok: b.ok && b.sim.as_ref().is_some_and(|s| s.plan.feasible),
            text,
            json: b.json(),
            png: file,
        })
    }

    /// `cam F [sheet]`: a machining document's reply (`forgecad.cam/1`); the file it carries is
    /// the program (only when every op is certified) or, with `sheet`, the setup sheet.
    fn cam(&mut self, a: &Args) -> Result<Reply, String> {
        let path = self.path(&a.file)?;
        let src = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        if forge_turn_lang::is_turning(&src) {
            return Ok(Self::cam_turn(&src, &dir, a));
        }
        let cam = forge_cam_lang::run(&src, &dir);
        let mut text = String::new();
        for e in &cam.errors {
            text.push_str(&format!("error: {e}\n"));
        }
        for o in &cam.ops {
            text.push_str(&format!(
                "{} {} {}: {} moves, {}\n",
                o.name,
                o.kind,
                o.status,
                o.moves,
                if o.status == "built" {
                    "certified".to_string()
                } else {
                    o.refusal.clone().unwrap_or_default()
                }
            ));
        }
        text.push_str(&match cam.certification() {
            "full" => "certification: full (G1-G6, every position within the machine's travel)\n".to_string(),
            "except G5" => {
                let unplaced: Vec<String> = cam
                    .warnings
                    .iter()
                    .filter(|w| w.contains("is not placed"))
                    .cloned()
                    .collect();
                format!(
                    "certification: except G5 (unchecked: no `at:` on a setup; the spans fit the travel)\n{}",
                    unplaced.iter().map(|w| format!("  {w}\n")).collect::<String>()
                )
            }
            "full except G4 (leftover not computed)" => {
                "certification: full except G4 (G1-G3, G5, G6; the leftover was not computed)\n".to_string()
            }
            c => format!("certification: {c}\n"),
        });
        // what each placed setup was checked against on its machine, and what that leaves out
        for m in &cam.machines {
            text.push_str(&format!("  {}: {}\n", m.setup, m.words()));
        }
        let file = if a.words.first().is_some_and(|w| w == "sheet") {
            Some(cam.sheet().into_bytes())
        } else {
            cam.program_text().map(|(t, _)| t.as_bytes().to_vec())
        };
        Ok(Reply {
            ok: cam.ok,
            text,
            json: cam.json(),
            png: file,
        })
    }

    /// `cam F post [PROGRAM]`: the programs' files as the app exports them
    /// (forge_cam_lang::export), named and placed by their statements, relative to the
    /// document's folder; refused (typed) when a program is not certified in full, unless
    /// `allow_uncertified`, which stamps each file's header.
    pub fn cam_post(
        path: &Path,
        which: Option<&str>,
        allow_uncertified: bool,
    ) -> Result<Vec<forge_cam_lang::export::NcFile>, String> {
        let src = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let progs = if forge_turn_lang::is_turning(&src) {
            let cam = forge_turn_lang::run(&src, &dir);
            let cert = cam.certification().to_string();
            cam.programs
                .iter()
                .map(|p| forge_cam_lang::export::ProgIn {
                    name: p.name.clone(),
                    post: p.post.clone(),
                    text: p.text.clone(),
                    error: p.error.clone(),
                    certified: if p.text.is_none() {
                        "no".into()
                    } else {
                        cert.clone()
                    },
                    setup: None,
                })
                .collect()
        } else {
            forge_cam_lang::run(&src, &dir).export_programs()
        };
        forge_cam_lang::export::files(&src, &progs, which, allow_uncertified).map_err(|e| e.text())
    }

    /// `cam F` for a turning document (forge-turn-lang): the same reply schema, its program the
    /// file when every op is certified. `cam F check`: with the exact in-process stock and the
    /// G4 leftover (the normal path keeps the stock as columns, sound by construction).
    fn cam_turn(src: &str, dir: &Path, a: &Args) -> Reply {
        let check = a.words.first().is_some_and(|w| w == "check");
        let cam = if check {
            forge_turn_lang::run_checked(src, dir)
        } else {
            forge_turn_lang::run(src, dir)
        };
        let mut text = String::new();
        for e in &cam.errors {
            text.push_str(&format!("error: {e}\n"));
        }
        for o in &cam.ops {
            text.push_str(&format!(
                "{} {} {}: {} moves, {}\n",
                o.name,
                o.kind,
                o.status,
                o.moves,
                if o.status == "built" {
                    "certified".to_string()
                } else {
                    o.refusal.clone().unwrap_or_default()
                }
            ));
        }
        text.push_str(&format!("certification: {}\n", cam.certification()));
        let file = if a.words.first().is_some_and(|w| w == "sheet") {
            text.push_str("no setup sheet for turning yet\n");
            None
        } else {
            cam.program_text().map(|t| t.as_bytes().to_vec())
        };
        Reply {
            ok: cam.ok,
            text,
            json: cam.json(),
            png: file,
        }
    }

    fn body(run: &Run) -> Result<&Body, String> {
        run.body.as_ref().ok_or_else(|| match run.errors.first() {
            Some(e) => format!("the part did not build: {}: {}", e.kind(), e.text()),
            None => "the part has no solid".to_string(),
        })
    }

    /// The part to look at: built, and with `--at FEAT` as it stood after that feature (the
    /// last of what a call or loop of that name made), as far as the part built.
    fn staged(&mut self, a: &Args) -> Result<Staged, String> {
        let (run, _) = self.built(&a.file)?;
        let path = self.path(&a.file)?;
        let cache = self.caches.get(&path).ok_or("the part was not built")?;
        let built = cache.built();
        let feats: Vec<(String, usize)> = run
            .feats
            .iter()
            .filter(|f| f.idx < built)
            .map(|f| (f.id.clone(), f.idx))
            .collect();
        let Some(at) = &a.at else {
            let spans = cache.spans_after(built).to_vec();
            let body = match run.body {
                Some(b) => b,
                None => Self::body(&run)?.clone(),
            };
            return Ok(Staged {
                body,
                n: built,
                path,
                feats,
                spans,
            });
        };
        let Some(&last) = feats_named(&feats, at).iter().max() else {
            // named, but not built: say where the part stops
            if run.feats.iter().any(|f| f.id == *at) {
                let stop = run
                    .errors
                    .first()
                    .map_or(String::new(), |e| format!(": {}: {}", e.kind(), e.text()));
                return Err(format!("'{at}' did not build{stop}"));
            }
            return Err(no_feature(&feats, at));
        };
        let body = cache
            .body_after(last + 1)
            .ok_or_else(|| format!("the part has no solid after '{at}'"))?
            .clone();
        Ok(Staged {
            body,
            n: last + 1,
            path,
            feats,
            spans: cache.spans_after(last + 1).to_vec(),
        })
    }

    /// A selector on the staged part. `of FEAT..` and `between FEAT FEAT` read which feature
    /// made each face (by its id: a call's or loop's name takes all it made), as a part's own
    /// `edges(of: ..)` does; a pattern's copies are the pattern's.
    fn select(&mut self, st: &Staged, sel: &str) -> Result<Vec<Ent>, String> {
        let toks: Vec<&str> = sel
            .trim()
            .trim_start_matches('(')
            .trim_end_matches(')')
            .split_whitespace()
            .collect();
        let mut origin = std::collections::BTreeMap::new();
        // a name for several features (a call, a loop) stands for them all: an index of its
        // own, past every feature's, added to the lineage of each face any of them made
        let mut groups: Vec<(String, usize)> = vec![];
        if toks.iter().any(|t| matches!(*t, "of" | "between" | "body")) {
            // (the run's lineage as the selector's own map)
            origin = self
                .caches
                .get_mut(&st.path)
                .ok_or("the part was not built")?
                .origin(st.n)
                .iter()
                .map(|(k, v)| (*k, v.to_vec()))
                .collect();
            for t in &toks {
                let set = feats_named(&st.feats, t);
                if set.len() > 1 && !groups.iter().any(|g| g.0 == *t) {
                    let id = usize::MAX / 2 + groups.len();
                    for o in origin.values_mut() {
                        if o.iter().any(|i| set.contains(i)) {
                            o.push(id);
                        }
                    }
                    groups.push((t.to_string(), id));
                }
            }
        }
        let feats = &st.feats;
        let feat = |r: &str| -> Result<usize, String> {
            if let Some(g) = groups.iter().find(|g| g.0 == r) {
                return Ok(g.1);
            }
            match feats_named(feats, r)[..] {
                [i] => Ok(i),
                _ => Err(no_feature(feats, r)),
            }
        };
        // the solid an entity is on, by the feature that made it (`body FEAT`)
        let body = &st.body;
        let span_of =
            |f: forge_topo::FaceId| st.spans.iter().find(|s| s.faces.contains(&f.0)).map(|s| s.solid);
        let body_of = |e: Ent| match e {
            Ent::Face(f) => span_of(f),
            Ent::Edge(x) => select::faces_of_edge(body, x).first().and_then(|&f| span_of(f)),
            Ent::Vert(v) => body
                .edge_ids()
                .find(|&x| body.edge(x).start == v || body.edge(x).end == v)
                .and_then(|x| select::faces_of_edge(body, x).first().copied())
                .and_then(span_of),
        };
        select::select(
            &View {
                body: &st.body,
                origin: &origin,
                feat: &feat,
                body_of: &body_of,
            },
            sel,
        )
    }

    fn one(&mut self, st: &Staged, r: &str) -> Result<Ent, String> {
        if r.starts_with('@') {
            return select::by_handle(&st.body, r);
        }
        match self.select(st, r)?[..] {
            [e] => Ok(e),
            ref many => Err(format!(
                "'{r}' selects {} entities; measure needs one",
                many.len()
            )),
        }
    }

    fn query(&mut self, a: &Args) -> Result<Reply, String> {
        let what = a.words.first().map(String::as_str).unwrap_or("");
        if a.at.is_some()
            && matches!(
                what,
                "stat" | "check" | "file" | "handles" | "params" | "features" | "configs"
            )
        {
            return Err("--at goes with a selector, measure and render".into());
        }
        if what != "file" {
            let (path, src) = self.read(&a.file)?;
            if forge_lang::pcb::is_document(&src) {
                if a.at.is_some() {
                    return Err("--at is unsupported for PCB queries".into());
                }
                return Ok(self.pcb_reply(&path, &src, &a.words));
            }
            if forge_lang::schematic::is_document(&src) {
                if a.at.is_some() {
                    return Err("--at is unsupported for schematic queries".into());
                }
                let words = match what {
                    "stat" => vec!["summary".into()],
                    "check" => vec!["erc".into()],
                    _ => a.words.clone(),
                };
                return Ok(self.schematic_reply(&path, &src, &words));
            }
        }
        if what == "ik" {
            return self.query_ik(a);
        }
        match what {
            "stat" => return self.built(&a.file).map(|(run, src)| Self::report(&run, &src)),
            // every feature's status as the part builds (its stages kept: right after a build this
            // costs nothing); `check F` alone stops before the kernel
            "check" => return self.built(&a.file).map(|(run, src)| Self::report(&run, &src)),
            "file" => {
                let (_, src) = self.read(&a.file)?;
                return Ok(Reply {
                    ok: true,
                    json: Json::obj(vec![
                        ("ok", true.into()),
                        ("text", src.as_str().into()),
                        ("version", version(&src).into()),
                    ]),
                    text: src,
                    png: None,
                });
            }
            // a part family's table: its rows, each row's values, and the one built
            "configs" => {
                let (run, _) = self.built(&a.file)?;
                let Some(t) = &run.props.configs else {
                    return Ok(Reply {
                        ok: true,
                        text: "no configurations".into(),
                        json: Json::obj(vec![("ok", true.into()), ("configs", Json::Arr(vec![]))]),
                        png: None,
                    });
                };
                let rows: Vec<Json> = t
                    .rows
                    .iter()
                    .zip(&t.values)
                    .map(|(r, vs)| {
                        Json::obj(vec![
                            ("name", r.as_str().into()),
                            ("chosen", (*r == t.chosen).into()),
                            (
                                "values",
                                Json::Obj(vs.iter().map(|(k, v)| (k.clone(), v.as_str().into())).collect()),
                            ),
                        ])
                    })
                    .collect();
                let text = t
                    .rows
                    .iter()
                    .zip(&t.values)
                    .map(|(r, vs)| {
                        let mark = if *r == t.chosen { "*" } else { " " };
                        let vals: Vec<String> = vs.iter().map(|(k, v)| format!("{k}={v}")).collect();
                        format!("{mark} {r}: {}", vals.join(" "))
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                return Ok(Reply {
                    ok: true,
                    text,
                    json: Json::obj(vec![("ok", true.into()), ("configs", Json::Arr(rows))]),
                    png: None,
                });
            }
            "handles" | "params" | "features" => {
                // built, so each feature's status is what it is, not "not built"
                let (run, src) = self.built(&a.file)?;
                let j = report::json(&run, &src);
                let key = if what == "features" { "features" } else { "params" };
                let list = j.get(key).cloned().unwrap_or(Json::Arr(vec![]));
                let text = match &list {
                    Json::Arr(xs) => xs
                        .iter()
                        .map(|x| {
                            let mut s = String::new();
                            x.write(&mut s);
                            s
                        })
                        .collect::<Vec<_>>()
                        .join("\n"),
                    _ => String::new(),
                };
                return Ok(Reply {
                    ok: true,
                    text,
                    json: Json::obj(vec![("ok", true.into()), (key, list)]),
                    png: None,
                });
            }
            _ => {}
        }
        // numbers from the built part or assembly (`forge_lang::query`); `faces` alone, not a selector
        // `faces of F ..` on a part, or where F is a feature, is a selector; `faces of OCC` an
        // assembly's faces. With --at, `faces` alone is a selector too
        let of_feature = what == "faces"
            && a.words.get(1).is_some_and(|w| w == "of")
            && a.words.get(2).is_some_and(|w| {
                self.built(&a.file).is_ok_and(|(run, _)| {
                    let ids: Vec<(String, usize)> = run.feats.iter().map(|f| (f.id.clone(), f.idx)).collect();
                    run.asm.is_none() || !feats_named(&ids, w).is_empty()
                })
            });
        let asks = matches!(
            what,
            "holes"
                | "section"
                | "aligned"
                | "gap"
                | "interference"
                | "frame"
                | "cutlist"
                | "bendsim"
                | "dfm"
                | "campath"
        ) || (what == "faces"
            && !of_feature
            && a.words.get(1).map_or(a.at.is_none(), |w| w == "of" || w == "in"));
        if asks && a.at.is_none() {
            let p = self.path(&a.file)?;
            let r = forge_lang::query::ask_file(&p, self.root.clone(), &a.words.join(" "));
            return Ok(Reply {
                ok: r.ok,
                text: r.text,
                json: r.json,
                png: None,
            });
        }
        if asks {
            return Err("--at goes with a selector, measure and render".into());
        }
        let st = self.staged(a)?;
        let ents = self.select(&st, &a.words.join(" "))?;
        let body = &st.body;
        let handles = select::handles(body);
        let mut list = Vec::new();
        let mut text = format!("{} found", ents.len());
        for &e in &ents {
            let h = handles[&select::name(body, e)].clone();
            let d = select::describe(body, e);
            if list.len() < 25 {
                text.push_str(&format!("\n{h} {d}"));
            }
            list.push(Json::obj(vec![
                ("h", h.as_str().into()),
                ("d", d.as_str().into()),
            ]));
        }
        Ok(Reply {
            ok: true,
            text,
            json: Json::obj(vec![("ok", true.into()), ("found", Json::Arr(list))]),
            png: None,
        })
    }

    fn measure(&mut self, a: &Args) -> Result<Reply, String> {
        let st = self.staged(a)?;
        let body = &st.body;
        let mut words: Vec<&str> = a.words.iter().map(String::as_str).collect();
        // `exact`: every digit in the text, for checks finer than the reply's rounding
        let exact = words.last() == Some(&"exact");
        if exact {
            words.pop();
        }
        let mut cache = facemesh::Cache::default();
        let mesh = facemesh::join(&cache.faces(body));
        let pairs: Vec<(&str, f64)> = match words[..] {
            ["mass"] => {
                let m = forge_topo::mass::mass(body).map_err(|e| format!("mass: {e:?}"))?;
                vec![
                    ("volume", m.volume),
                    ("area", m.area),
                    ("cx", m.centroid.x),
                    ("cy", m.centroid.y),
                    ("cz", m.centroid.z),
                    ("ixx", m.inertia[0][0]),
                    ("iyy", m.inertia[1][1]),
                    ("izz", m.inertia[2][2]),
                    ("ixy", m.inertia[0][1]),
                    ("iyz", m.inertia[1][2]),
                    ("izx", m.inertia[2][0]),
                    ("i1", m.principal[0]),
                    ("i2", m.principal[1]),
                    ("i3", m.principal[2]),
                ]
            }
            ["wall"] => match forge_wall::wall(body, &mesh) {
                Some((t, p)) => vec![("wall", t), ("x", p.x), ("y", p.y), ("z", p.z)],
                None => return Err("no wall found".into()),
            },
            [r] => measure::one(body, &mesh, self.one(&st, r)?),
            [r, s] => measure::between(body, &mesh, self.one(&st, r)?, self.one(&st, s)?),
            _ => return Err(
                "measure takes mass, wall, or one or two @handles / (selectors), then exact for every digit"
                    .into(),
            ),
        };
        let text = pairs
            .iter()
            .map(|(k, v)| {
                if exact {
                    format!("{k} {v:?}")
                } else {
                    format!("{k} {}", forge_agent::short(*v))
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        let mut j = vec![("ok", true.into())];
        j.extend(pairs.iter().map(|&(k, v)| (k, Json::Num(v))));
        Ok(Reply {
            ok: true,
            text,
            json: Json::obj(j),
            png: None,
        })
    }

    fn render(&mut self, a: &Args) -> Result<Reply, String> {
        let st = self.staged(a)?;
        let body = &st.body;
        let view = a.words.first().map_or("iso", String::as_str);
        let mut labels = Vec::new();
        if let Some(sel) = &a.labels {
            let handles = select::handles(body);
            for e in self.select(&st, sel)?.into_iter().take(40) {
                let h = handles[&select::name(body, e)]
                    .trim_start_matches('@')
                    .to_string();
                labels.push((h, select::centre(body, e)));
            }
        }
        let mut cache = facemesh::Cache::default();
        let mesh = facemesh::join(&cache.faces(body));
        let png = render::render(body, &mesh, view, a.px.unwrap_or(400), &labels)?;
        let (w, h) = (
            u32::from_be_bytes(png[16..20].try_into().expect("IHDR")),
            u32::from_be_bytes(png[20..24].try_into().expect("IHDR")),
        );
        Ok(Reply {
            ok: true,
            text: format!("{view} {w}x{h} {} bytes", png.len()),
            json: Json::obj(vec![
                ("ok", true.into()),
                ("w", (w as usize).into()),
                ("h", (h as usize).into()),
                ("bytes", png.len().into()),
            ]),
            png: Some(png),
        })
    }

    /// STEP of the part, `stl|3mf|obj` its mesh (`export_mesh`), or `dxf [SHEET]`: a sheet's flat
    /// pattern. The file goes in the reply's bytes.
    fn export(&mut self, a: &Args) -> Result<Reply, String> {
        if a.words.first().is_some_and(|w| w == "pcb-fab") {
            if a.words.len() > 2 {
                return Err("export FILE pcb-fab [VARIANT]".into());
            }
            let (path, src) = self.read(&a.file)?;
            let files = forge_lang::pcb::compile(&src, path.parent(), self.root.as_deref())
                .and_then(|b| b.fabrication_files(a.words.get(1).map(String::as_str)));
            let files = match files {
                Ok(f) => f,
                Err(e) => {
                    let json = e.json_for(forge_lang::pcb::SCHEMA);
                    return Ok(Reply {
                        ok: false,
                        text: json.to_string(),
                        json,
                        png: None,
                    });
                }
            };
            let zip = forge_mesh::zip::write(
                &files
                    .iter()
                    .map(|(n, data)| (n.as_str(), data.as_bytes()))
                    .collect::<Vec<_>>(),
            )
            .map_err(|e| e.to_string())?;
            let review = Json::parse(&files["review.json"]).map_err(|e| e.to_string())?;
            let count = |v: Option<&Json>| match v {
                Some(Json::Arr(list)) => list.len(),
                _ => 0,
            };
            let findings = count(review.get("drc").and_then(|r| r.get("findings")));
            let unplaced = count(review.get("unplaced"));
            let json = Json::obj(vec![
                ("ok", true.into()),
                ("mime", "application/zip".into()),
                ("drc_findings", findings.into()),
                ("unplaced_components", unplaced.into()),
                (
                    "files",
                    Json::Arr(files.keys().cloned().map(Into::into).collect()),
                ),
            ]);
            return Ok(Reply {
                ok: true,
                text: format!(
                    "{} files, {findings} DRC findings, {unplaced} unplaced components",
                    files.len()
                ),
                json,
                png: Some(zip),
            });
        }
        if a.words.first().is_some_and(|w| w == "bom") {
            return self.export_bom(a);
        }
        if a.words
            .first()
            .is_some_and(|w| forge_lang::meshfile::Format::of(w).is_some())
        {
            return self.export_mesh(a);
        }
        if a.words.first().is_some_and(|w| w == "urdf") {
            return self.export_urdf(a);
        }
        if a.words.first().is_some_and(|w| w == "sdf" || w == "mjcf") {
            return self.export_sim(a);
        }
        let (run, src) = self.built(&a.file)?;
        // a failed build, or a body that is no valid solid, exports nothing (STEP, DXF, DWG)
        if let Some(r) = refused(&run, &src) {
            return Ok(r);
        }
        if let Some(fmt) = a.words.first().filter(|w| *w == "dxf" || *w == "dwg") {
            let dwg = fmt == "dwg";
            let s = match a.words.get(1) {
                Some(id) => run.sheets.iter().find(|s| s.id == *id),
                None if run.sheets.len() <= 1 => run.sheets.first(),
                None => {
                    let ids: Vec<&str> = run.sheets.iter().map(|s| s.id.as_str()).collect();
                    return Err(format!(
                        "several sheets: export F {fmt} ID, one of {}",
                        ids.join(" ")
                    ));
                }
            }
            .ok_or("the part has no such sheet")?;
            let bytes = if dwg {
                s.dwg()
            } else {
                s.dxf().map(String::into_bytes)
            }
            .map_err(|e| format!("{}: no flat pattern: {e:?}", s.id))?;
            return Ok(Reply {
                ok: true,
                text: format!(
                    "{} flat pattern, {} bytes of {}",
                    s.id,
                    bytes.len(),
                    fmt.to_uppercase()
                ),
                json: Json::obj(vec![
                    ("ok", true.into()),
                    ("sheet", s.id.as_str().into()),
                    ("bytes", bytes.len().into()),
                ]),
                png: Some(bytes),
            });
        }
        let mut opt = forge_step::Options::default();
        // sheet metal's bends with cuts across them are fitted: tight enough that a reader which
        // sets each edge's tolerance from a few samples finds no edge over it
        if !run.sheets.is_empty() {
            opt.tol = forge_step::SHEET_TOL;
        }
        let mut words = a.words.iter();
        while let Some(w) = words.next() {
            match w.as_str() {
                "ap214" => opt.schema = forge_step::Schema::Ap214,
                "ap242" => opt.schema = forge_step::Schema::Ap242,
                "tol" => {
                    opt.tol = words
                        .next()
                        .and_then(|t| t.parse().ok())
                        .filter(|t: &f64| *t > 0.0)
                        .ok_or("tol takes a length in mm")?;
                }
                _ => {
                    return Err(format!(
                        "export: unknown word '{w}' (ap214 ap242 tol MM; stl 3mf obj; or dxf [SHEET])"
                    ));
                }
            }
        }
        opt.name = Path::new(&a.file)
            .file_stem()
            .map_or_else(|| "part".into(), |n| n.to_string_lossy().into_owned());
        let body = Self::body(&run)?;
        let e = forge_step::export(body, &opt).map_err(|e| e.to_string())?;
        Ok(Reply {
            ok: true,
            text: format!("{} solids, {} faces, {} edges", e.solids, e.faces, e.edges),
            json: Json::obj(vec![
                ("ok", true.into()),
                ("solids", e.solids.into()),
                ("faces", e.faces.into()),
                ("edges", e.edges.into()),
            ]),
            png: Some(e.text.into_bytes()),
        })
    }

    /// `stl|3mf|obj [tol MM] [angle DEG] [ascii] [normals] [faces] [flat]`: the part's mesh, one
    /// object per solid (an assembly's: per part, placed at each occurrence), each checked closed,
    /// manifold and facing out.
    /// `export F bom [csv|xlsx] [top|flat]`: an assembly's bill of materials, with the columns
    /// and level its `bom(..)` asks for (a level word here overrides it).
    fn export_bom(&mut self, a: &Args) -> Result<Reply, String> {
        use forge_lang::bom;
        let mut xlsx = false;
        let (run, _) = self.built(&a.file)?;
        let Some(out) = run.asm.as_ref() else {
            return Err(format!(
                "{} is a part: a bill of materials is an assembly's",
                a.file
            ));
        };
        let mut spec = out.more.bom_spec.clone();
        for w in &a.words[1..] {
            match w.as_str() {
                "csv" => xlsx = false,
                "xlsx" => xlsx = true,
                "top" => spec.level = bom::Level::Top,
                "flat" => spec.level = bom::Level::Flat,
                o => return Err(format!("export FILE bom [csv|xlsx] [top|flat]: no {o:?}")),
            }
        }
        let t = bom::table(out, &spec);
        let name = Path::new(&a.file)
            .file_stem()
            .map_or_else(|| "BOM".into(), |n| n.to_string_lossy().into_owned());
        let bytes = if xlsx {
            bom::xlsx(&t, &name)
        } else {
            bom::csv(&t).into_bytes()
        };
        let json = Json::obj(vec![
            ("ok", true.into()),
            (
                "mime",
                if xlsx {
                    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
                } else {
                    "text/csv"
                }
                .into(),
            ),
            ("level", spec.level.word().into()),
            (
                "columns",
                Json::Arr(spec.columns.iter().map(|c| c.word().into()).collect()),
            ),
            ("rows", t.rows.len().into()),
        ]);
        Ok(Reply {
            ok: true,
            text: format!(
                "{} lines, {} columns, {}",
                t.rows.len(),
                t.headings.len(),
                spec.level.word()
            ),
            json,
            png: Some(bytes),
        })
    }

    fn export_mesh(&mut self, a: &Args) -> Result<Reply, String> {
        use forge_lang::meshfile;
        let o = meshfile::Options::parse(&a.words)?;
        let (mut run, src) = self.built(&a.file)?;
        if let Some(r) = refused(&run, &src) {
            return Ok(r);
        }
        let path = self.path(&a.file)?;
        let dir = path.parent().map(Path::to_path_buf);
        // an assembly's parts' bodies are kept only when asked for
        if run.asm.is_some() {
            let opts = Options {
                dir: dir.clone(),
                root: self.root.clone(),
                render: true,
                ..Options::default()
            };
            run = forge_lang::run(&src, opts, Default::default()).0;
        }
        let name = Path::new(&a.file)
            .file_stem()
            .map_or_else(|| "part".into(), |n| n.to_string_lossy().into_owned());
        let e = meshfile::export(&run, &name, dir.as_deref(), &o)?;
        // an assembly's measure is its own solids', not its parts'
        let exact = run
            .measure
            .as_ref()
            .filter(|_| run.asm.is_none())
            .map(|m| m.volume);
        let objects: Vec<Json> = e
            .scene
            .items
            .iter()
            .zip(&e.checks)
            .map(|(it, c)| {
                let ob = &e.scene.objects[it.object];
                let name = if it.name.is_empty() { &ob.name } else { &it.name };
                let mut f = vec![
                    ("name", name.as_str().into()),
                    ("triangles", c.triangles.into()),
                    ("vertices", c.vertices.into()),
                    ("watertight", c.watertight().into()),
                    ("open_edges", c.open_edges.into()),
                    ("manifold", c.manifold().into()),
                    ("pinched_vertices", c.pinched.into()),
                    ("volume", Json::Num(c.volume)),
                    ("area", Json::Num(c.area)),
                ];
                if let Some(m) = ob.material.and_then(|m| e.scene.materials.get(m)) {
                    f.push(("material", m.name.as_str().into()));
                }
                Json::obj(f)
            })
            .collect();
        let (watertight, manifold) = (e.watertight(), e.manifold());
        let fmt = o.format.ext();
        let mut text = format!(
            "{}{} {fmt}: {} objects, {} triangles, {} bytes, tol {} mm, angle {} deg, volume {}{}",
            if watertight {
                "watertight"
            } else {
                "NOT watertight"
            },
            if manifold { ", manifold" } else { ", NOT manifold" },
            e.checks.len(),
            e.triangles(),
            e.bytes.len(),
            o.tol,
            o.angle,
            forge_agent::short(e.volume()),
            exact.map_or(String::new(), |v| format!(" (exact {})", forge_agent::short(v))),
        );
        if !watertight || !manifold {
            let bad: Vec<String> = e
                .scene
                .items
                .iter()
                .zip(&e.checks)
                .filter(|(_, c)| !c.watertight() || !c.manifold())
                .map(|(it, c)| {
                    format!(
                        "{} ({} open edges, {} pinched vertices)",
                        e.scene.objects[it.object].name, c.open_edges, c.pinched
                    )
                })
                .collect();
            text += &format!("; not closed or not manifold: {}", bad.join(", "));
        }
        let mut j = vec![
            ("ok", true.into()),
            ("format", fmt.into()),
            ("mime", o.format.mime().into()),
            ("bytes", e.bytes.len().into()),
            ("tol", Json::Num(o.tol)),
            ("angle", Json::Num(o.angle)),
            ("watertight", watertight.into()),
            ("manifold", manifold.into()),
            ("triangles", e.triangles().into()),
            ("volume", Json::Num(e.volume())),
            ("objects", Json::Arr(objects)),
        ];
        if let Some(v) = exact {
            j.push(("exact_volume", Json::Num(v)));
        }
        Ok(Reply {
            ok: true,
            text,
            json: Json::obj(j),
            png: Some(e.bytes),
        })
    }

    /// `urdf [tol MM] [angle DEG] [effort N] [velocity V] [travel MM] [cut J].. [package NAME]`:
    /// the part or assembly as a URDF robot (research/export/urdf.md). The reply's bytes are a
    /// ZIP of `NAME.urdf` and `meshes/*.stl`; a refusal is typed (`kind`, `fixes`).
    fn export_urdf(&mut self, a: &Args) -> Result<Reply, String> {
        use forge_urdf as urdf;
        let o = urdf::Options::parse(&a.words)?;
        let (path, src) = self.read(&a.file)?;
        let name = forge_urdf::setup::name_of(&a.file, &src);
        let r = self.urdf_of(&path, &src, &name, &o)?;
        Ok(match r {
            Ok(e) => Reply {
                ok: true,
                text: e.text(),
                json: e.json(),
                png: Some(e.zip),
            },
            Err(e) => Reply {
                ok: false,
                text: format!("error {e}"),
                json: Json::obj(vec![("ok", false.into()), ("error", e.json())]),
                png: None,
            },
        })
    }

    /// `sdf|mjcf [the urdf words]`: the robot for Gazebo (SDFormat 1.6) or MuJoCo (MJCF), from
    /// the same export as `urdf` (forge_urdf::sim), so the same refusals first. The reply's bytes
    /// are a ZIP of `NAME.sdf` (or `NAME.xml`) and `meshes/*.stl`.
    fn export_sim(&mut self, a: &Args) -> Result<Reply, String> {
        use forge_urdf::sim;
        let format = if a.words[0] == "sdf" {
            sim::Format::Sdf
        } else {
            sim::Format::Mjcf
        };
        let words: Vec<String> = a.words[1..].to_vec();
        let o = forge_urdf::Options::parse(&words)?;
        let (path, src) = self.read(&a.file)?;
        let name = forge_urdf::setup::name_of(&a.file, &src);
        let refused = |e: forge_urdf::UrdfError| Reply {
            ok: false,
            text: format!("error {e}"),
            json: Json::obj(vec![("ok", false.into()), ("error", e.json())]),
            png: None,
        };
        Ok(match self.urdf_of(&path, &src, &name, &o)? {
            Err(e) => refused(e),
            Ok(ex) => match sim::export(&ex, format) {
                Err(e) => refused(e),
                Ok(s) => Reply {
                    ok: true,
                    text: s.text_summary(&ex),
                    json: s.json(&ex),
                    png: Some(s.zip),
                },
            },
        })
    }

    /// `query F ik LINK to X Y Z [rpy R P Y] [tool X Y Z] [from J V]..`: the joint values that put
    /// the link's tool point there within the joints' limits, or why none do (schema
    /// `forgecad.ik/1`, forge_urdf::ik). The robot is the file's URDF (a part, an assembly or a
    /// URDF setup), as `build` makes it: effort and velocity are not needed to solve.
    fn query_ik(&mut self, a: &Args) -> Result<Reply, String> {
        let (path, src) = self.read(&a.file)?;
        let name = forge_urdf::setup::name_of(&a.file, &src);
        let o = forge_urdf::Options {
            placeholder: true,
            ..Default::default()
        };
        let refused = |kind: &str, message: String| Reply {
            ok: false,
            text: format!("error {kind}: {message}"),
            json: Json::obj(vec![
                ("ok", false.into()),
                (
                    "error",
                    Json::obj(vec![("kind", kind.into()), ("message", message.as_str().into())]),
                ),
            ]),
            png: None,
        };
        let ex = match self.urdf_of(&path, &src, &name, &o)? {
            Ok(e) => e,
            Err(e) => {
                return Ok(Reply {
                    ok: false,
                    text: format!("error {e}"),
                    json: Json::obj(vec![("ok", false.into()), ("error", e.json())]),
                    png: None,
                });
            }
        };
        let ask = match forge_urdf::ik::parse(&a.words[1..], Some(&ex.view)) {
            Ok(x) => x,
            Err(e) => return Ok(refused("Query", e)),
        };
        Ok(match forge_urdf::ik::answer(&ex.view, &ask) {
            Ok((json, text)) => Reply {
                ok: true,
                text,
                json,
                png: None,
            },
            Err(e) => refused("NoChain", e),
        })
    }

    /// A part, an assembly or a URDF setup (`forge_lang::urdf`) as URDF, by the path the app's
    /// URDF environment takes too (`forge_urdf::setup::export`). The outer error is the
    /// session's (a file it cannot read), the inner the export's typed refusal.
    fn urdf_of(
        &mut self,
        path: &Path,
        src: &str,
        name: &str,
        o: &forge_urdf::Options,
    ) -> Result<Result<forge_urdf::Exported, forge_urdf::UrdfError>, String> {
        let root = self.root.clone();
        forge_urdf::setup::export(path, src, name, o, root, &mut |p| self.read(&p.to_string_lossy()))
    }

    /// `build` of a URDF setup: the export's report, no file.
    fn build_setup(&mut self, a: &Args) -> Result<Reply, String> {
        let (path, src) = self.read(&a.file)?;
        let name = forge_urdf::setup::name_of(&a.file, &src);
        // a build reports what is missing without refusing on it
        let o = forge_urdf::Options {
            placeholder: true,
            ..Default::default()
        };
        Ok(match self.urdf_of(&path, &src, &name, &o)? {
            Ok(e) => Reply {
                ok: true,
                text: e.text(),
                json: e.json(),
                png: None,
            },
            Err(e) => Reply {
                ok: false,
                text: format!("error {e}"),
                json: Json::obj(vec![("ok", false.into()), ("error", e.json())]),
                png: None,
            },
        })
    }

    /// What part B changed from part A: features and params added, removed and changed (with
    /// what changed in each), faces by name, and with `volume` the exact volume added and
    /// removed (`forge_lang::compare`, as `compare` gives it between two saves of one file).
    fn diff(&mut self, a: &Args) -> Result<Reply, String> {
        let Some(other) = a.words.first() else {
            return Err("diff takes two parts: diff A B [volume]".into());
        };
        let (path, src) = self.read(&a.file)?;
        if forge_lang::schematic::is_document(&src) {
            let (other_path, other_src) = self.read(other)?;
            let read = |p: &Path, s: &str| {
                forge_lang::schematic::compile(s, p.parent(), self.root.as_deref())
                    .map_err(|e| format!("{} · {}", e.kind, e.message))
            };
            let (old, oc) = read(&path, &src)?;
            let (new, nc) = read(&other_path, &other_src)?;
            let changes =
                forge_lang::schematic::electrical_diff((&old, &oc), (&new, &nc)).map_err(|e| e.message)?;
            let json = Json::obj(vec![("ok", true.into()), ("changes", changes)]);
            return Ok(Reply {
                ok: true,
                text: json.to_string(),
                json,
                png: None,
            });
        }
        let side = |file: &str| -> Result<forge_lang::compare::Side, String> {
            let (p, text) = self.read(file)?;
            let opts = Options {
                dir: p.parent().map(Path::to_path_buf),
                root: self.root.clone(),
                render: true,
                anchors: true,
                ..Options::default()
            };
            let (run, _) = forge_lang::run(&text, opts, Default::default());
            Ok(forge_lang::compare::Side {
                label: file.to_string(),
                text,
                run,
            })
        };
        let c = forge_lang::compare::compare(side(&a.file)?, side(other)?);
        let vol =
            a.words
                .iter()
                .any(|w| w == "volume")
                .then(|| match (&c.base.run.body, &c.target.run.body) {
                    (Some(x), Some(y)) => forge_lang::compare::volume(x, y),
                    _ => Err("a part did not build".into()),
                });
        let mut json = c.json(vol.as_ref());
        obj_push(&mut json, "ok", true.into());
        Ok(Reply {
            ok: true,
            text: json.to_string(),
            json,
            png: None,
        })
    }

    /// Typed ops, all applied or none: each checked as it goes (`apply_checked`), the file written
    /// once, then built. The reply: each op with what it reached, and the build's report.
    fn edit(&mut self, a: &Args, params: &Json) -> Result<Reply, String> {
        if !self.writable {
            return Err("this session does not write files (serve and mcp take --writable)".into());
        }
        let step = undo_step(a, params);
        let ops = if step.is_some() {
            vec![]
        } else {
            ops_of(a, params)?
        };
        let (p, src) = self.read(&a.file)?;
        let now = version(&src);
        if let Some(base) = a.base.as_deref().filter(|b| *b != now) {
            let msg = format!(
                "the file is at version {now}, not {base}: it changed since that reply; read it again (query F file) and send ops against {now}"
            );
            return Ok(Reply {
                ok: false,
                text: format!("error StaleBase: {msg}"),
                json: Json::obj(vec![
                    ("ok", false.into()),
                    (
                        "error",
                        Json::obj(vec![
                            ("kind", "StaleBase".into()),
                            ("text", msg.into()),
                            ("base", base.into()),
                            ("version", now.as_str().into()),
                        ]),
                    ),
                    ("version", now.as_str().into()),
                ]),
                png: None,
            });
        }
        // the file's last edit taken back, or put back (its log beside it, `F.fg.log`)
        if let Some(s) = step {
            let text = forge_lang::undo::step(&p, s)?;
            let _ = forge_lang::vtools::save(&p, &format!("{s:?}"), Some(&agent()));
            let mut r = self.edited_report(&p, &text);
            obj_push(
                &mut r.json,
                "applied",
                Json::Arr(vec![Json::obj(vec![(
                    "op",
                    Json::obj(vec![("op", format!("{s:?}").into())]),
                )])]),
            );
            r.text = format!("{s:?}\n{}", r.text);
            return Ok(r);
        }
        let mut text = src.clone();
        let mut done = Vec::new();
        for (k, op) in ops.iter().enumerate() {
            let at = edit::At {
                dir: p.parent().map(Path::to_path_buf),
                root: self.root.clone(),
            };
            let result = if forge_lang::schematic::is_document(&src) || forge_lang::pcb::is_document(&src) {
                edit::apply_at(&text, op, &at).map(|s| (s, None))
            } else {
                edit::apply_checked_at(&text, op, &at)
            };
            match result {
                Ok((next, reach)) => {
                    let mut j = Json::obj(vec![("op", op.json())]);
                    if let Some(r) = reach {
                        obj_push(&mut j, "drives_values", r.values.into());
                        obj_push(
                            &mut j,
                            "features",
                            Json::Arr(r.features.iter().map(|x| Json::Str(x.clone())).collect()),
                        );
                        obj_push(&mut j, "structural", r.structural.into());
                    }
                    done.push(j);
                    text = next;
                }
                Err(e) => {
                    let mut r = typed(&e, &text);
                    obj_push(&mut r.json, "refused", k.into());
                    obj_push(&mut r.json, "op", op.json());
                    obj_push(&mut r.json, "version", now.as_str().into());
                    r.text = format!("op {k} refused, nothing applied: {}", r.text);
                    return Ok(r);
                }
            }
        }
        if forge_lang::schematic::is_document(&src) || forge_lang::pcb::is_document(&src) {
            let validated = if forge_lang::pcb::is_document(&src) {
                self.pcb_reply(&p, &text, &[])
            } else {
                self.schematic_reply(&p, &text, &[])
            };
            if !validated.ok {
                let mut json = validated.json;
                if let Json::Obj(fields) = &mut json {
                    fields.retain(|(k, _)| k != "version");
                }
                obj_push(&mut json, "version", now.into());
                return Ok(Reply {
                    text: json.to_string(),
                    json,
                    ok: false,
                    png: None,
                });
            }
        }
        // logged, so `{"op":"Undo"}` takes it back
        forge_lang::undo::write(&p, &src, &text).map_err(|_| format!("{}: cannot write", a.file))?;
        // an agent's edit is a save of its own, where the folder keeps history
        let kinds: Vec<String> = done
            .iter()
            .filter_map(|j| {
                j.get("op")
                    .and_then(|o| o.get("op"))
                    .and_then(|k| k.str())
                    .map(String::from)
            })
            .collect();
        let _ = forge_lang::vtools::save(&p, &kinds.join(", "), Some(&agent()));
        let mut r = self.edited_report(&p, &text);
        obj_push(&mut r.json, "applied", Json::Arr(done));
        r.text = format!("applied {} ops\n{}", ops.len(), r.text);
        Ok(r)
    }
}

fn agent() -> String {
    std::env::var("FORGECAD_AGENT").unwrap_or_else(|_| "agent".into())
}

/// `{"op":"Undo"}` or `{"op":"Redo"}` as an edit's one op.
fn undo_step(a: &Args, params: &Json) -> Option<forge_lang::undo::Step> {
    let j = match (params.get("op"), params.get("ops"), &a.words[..]) {
        (Some(Json::Str(t)), _, _) => Json::parse(t).ok()?,
        (Some(o), _, _) => o.clone(),
        (None, Some(Json::Arr(xs)), _) if xs.len() == 1 => match &xs[0] {
            Json::Str(t) => Json::parse(t).ok()?,
            o => o.clone(),
        },
        (None, None, [w]) => Json::parse(w).ok()?,
        _ => return None,
    };
    match j.get("op").and_then(Json::str)? {
        "Undo" => Some(forge_lang::undo::Step::Undo),
        "Redo" => Some(forge_lang::undo::Step::Redo),
        _ => None,
    }
}

/// The ops of an `edit`: `op` (an object, or its JSON as text), or `ops` (a list of them); on the
/// command line, each word an op's JSON.
fn ops_of(a: &Args, params: &Json) -> Result<Vec<Op>, String> {
    let one = |j: &Json| -> Result<Op, String> {
        let j = match j {
            Json::Str(s) => Json::parse(s).map_err(|e| format!("op: {e}"))?,
            other => other.clone(),
        };
        let mut s = String::new();
        j.write(&mut s);
        Op::from_json(&j).ok_or(format!("not an op: {s}"))
    };
    let list: Vec<Json> = match (params.get("op"), params.get("ops")) {
        (Some(o), _) => vec![o.clone()],
        (None, Some(Json::Arr(xs))) => xs.clone(),
        (None, Some(Json::Str(s))) => match Json::parse(s).map_err(|e| format!("ops: {e}"))? {
            Json::Arr(xs) => xs,
            o => vec![o],
        },
        _ => a.words.iter().map(|w| Json::Str(w.clone())).collect(),
    };
    if list.is_empty() {
        return Err("edit takes an op: {\"op\":\"SetParam\",\"param\":\"t\",\"value\":{\"value\":3,\"dim\":\"Length\"}}".into());
    }
    list.iter().map(one).collect()
}

/// In process, so they run in the wasm suite too (the browser's arithmetic).
#[cfg(test)]
mod tests {
    use super::*;

    const PART: &str = "shared t = 6\nsketch plan(on: xy) {\n  outline = rect(corner: (0, 0), size: (40, 40))\n}\nbase = extrude(plan, t)\n";

    fn dir() -> PathBuf {
        // wasi has no temp_dir or pid; its runner opens the whole filesystem
        let (base, id) = if cfg!(target_os = "wasi") {
            let t = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock");
            (PathBuf::from("/tmp"), t.as_nanos() as u64)
        } else {
            (forge_dirs::temp_dir(), forge_dirs::process_id() as u64)
        };
        let d = base.join(format!("forgecad-fg-unit-{id}"));
        std::fs::create_dir_all(&d).expect("temp dir");
        std::fs::canonicalize(d).expect("real path")
    }

    #[test]
    fn a_fix_from_the_report_goes_back_through_edit_and_the_stages_are_kept() {
        let d = dir();
        let f = d.join("p.fg");
        std::fs::write(&f, PART).unwrap();
        let file = f.to_string_lossy().into_owned();
        let mut s = Session::new(Some(d.clone()), true);
        let a = Args {
            file: file.clone(),
            ..Args::default()
        };
        let r = s.run("build", &a, &Json::Null);
        assert!(r.ok, "{}", r.text);
        let Some(Json::Arr(ws)) = r.json.get("warnings") else {
            panic!("{}", r.json)
        };
        let lint = ws
            .iter()
            .find(|w| w.get("kind").and_then(Json::str) == Some("LooseLiteral"))
            .unwrap();
        let Some(Json::Arr(fixes)) = lint.get("fixes") else {
            panic!("{lint}")
        };
        let fix = fixes[0].clone();
        let e = s.run("edit", &a, &Json::obj(vec![("op", fix.clone())]));
        assert!(e.ok, "{}", e.text);
        let want = edit::apply(PART, &Op::from_json(&fix).unwrap()).unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), want);
        // unchanged: every stage reused
        let again = s.run("build", &a, &Json::Null);
        assert_eq!(again.json.get("rebuilt").and_then(Json::num), Some(0.0));
        // a wrong dimension is refused, typed, and nothing is written
        let bad = Json::parse(r#"{"op":"SetParam","param":"t","value":{"value":3,"dim":"Angle"}}"#).unwrap();
        let e = s.run("edit", &a, &Json::obj(vec![("op", bad)]));
        assert!(!e.ok);
        assert_eq!(
            e.json
                .get("error")
                .and_then(|x| x.get("kind"))
                .and_then(Json::str),
            Some("EditDim")
        );
        assert_eq!(std::fs::read_to_string(&f).unwrap(), want);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_numbers_queries_answer_through_query_and_selectors_still_select() {
        let f =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/sheetmetal/tray_asm.fg");
        let mut s = Session::new(None, false);
        let a = Args {
            file: f.to_string_lossy().into_owned(),
            words: "gap rack/right_ear.bottom tray/right.bottom"
                .split(' ')
                .map(String::from)
                .collect(),
            ..Args::default()
        };
        let r = s.run("query", &a, &Json::Null);
        assert!(r.ok, "{}", r.text);
        assert!((r.json.get("gap").and_then(Json::num).unwrap() - 0.2).abs() < 1e-9);
        let part = f.with_file_name("load_tray.fg");
        let a = Args {
            file: part.to_string_lossy().into_owned(),
            words: vec!["faces".into(), "cyl".into()],
            ..Args::default()
        };
        let r = s.run("query", &a, &Json::Null);
        assert!(r.ok && r.json.get("found").is_some(), "{}", r.text);
    }
}
