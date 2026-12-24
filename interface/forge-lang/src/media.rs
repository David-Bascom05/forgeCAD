//! Text (`text`) and imported solids (`import`, `entity`): the files they read are found beside
//! the part file (`Options::dir`), read each time and parsed again only when their bytes change.

use crate::builtins::{Args, LEN, dim, not_in_sketch, plane_of, point_of, positive};
use crate::error::{Error, Role};
use crate::eval::{Eval, Faces, Feat, R, Value};
use crate::feat_error::{Because, FeatError, FileProblem};
use crate::syntax::{Arg, Span};
use crate::values::{Dim, Ty};
use crate::wired::{feat, word};
use forge_math::Frame;
use forge_model::{Combine, Feature, FontRef, Import, Text, TextOn};
use forge_topo::{Body, Name};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
/// Files read, by path: the bytes read and what they came to. A file is known by its bytes alone,
/// never by its size and time: a file replaced with its time put back (`cp -p`, `rsync -t`, a
/// checkout) is read anew.
type Cache<T> = Mutex<Option<HashMap<PathBuf, (&'static str, Arc<[u8]>, Arc<T>)>>>;

static FONTS: Cache<forge_font::Font> = Mutex::new(None);
static SOLIDS: Cache<Model> = Mutex::new(None);

/// A model file as read: the body its whole makes, and each solid by its entity, for `import(..,
/// solids: [..])`; each selection's body made once, so a rebuild finds the same one.
pub(crate) struct Model {
    whole: Arc<Body>,
    solids: Vec<(u32, Body)>,
    chosen: Mutex<HashMap<Vec<u32>, Arc<Body>>>,
}

const FONT_KINDS: &[&str] = &["ttf", "otf"];
pub(crate) const SOLID_KINDS: &[&str] = &[
    "step", "stp", "brep", "igs", "iges", "x_t", "x_b", "xmt_txt", "xmt_bin", "stl", "3mf", "obj",
];
/// Meshes among them: a closed one is made a faceted solid (`forge_step::mesh`).
const MESH_KINDS: &[&str] = &["stl", "3mf", "obj"];
/// The most a file may be: larger ones are refused unread.
/// Largest media asset that a Forge document can reopen.
pub const MAX_ASSET_BYTES: u64 = 64 << 20;

/// A file beside the part file. Under a session root (`root`, canonical), nothing outside it is
/// found: every such refusal is the same `Missing`.
pub(crate) fn find(
    dir: Option<&Path>,
    root: Option<&Path>,
    file: &str,
    kinds: &[&str],
    span: Span,
) -> R<PathBuf> {
    let err = |problem| -> Error {
        FeatError::File {
            span,
            file: file.into(),
            problem,
        }
        .into()
    };
    let ext = Path::new(file)
        .extension()
        .and_then(|x| x.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !kinds.contains(&ext.as_str()) {
        return Err(err(FileProblem::WrongKind));
    }
    let dir = dir.ok_or_else(|| err(FileProblem::Missing))?;
    let found = locate(dir, root, file);
    crate::deps::media_lookup(dir, root, file, found.as_deref());
    found.map_err(err)
}

/// Repeat precisely the original authoring directory and fence checks on a
/// watched failure. No device, directory or file outside the root is opened.
pub(crate) fn locate(dir: &Path, root: Option<&Path>, file: &str) -> Result<PathBuf, FileProblem> {
    if crate::outside(Some(dir), root, file) {
        return Err(FileProblem::Outside);
    }
    let p = forge_dirs::fs::canonicalize(dir.join(file)).map_err(|_| FileProblem::Missing)?;
    if root.is_some_and(|r| !p.starts_with(r)) {
        return Err(FileProblem::Outside);
    }
    // a device, a fifo, a socket, a folder: no file of its kind, never opened; the size is
    // checked by the read, which records it
    if !forge_dirs::fs::metadata(&p)
        .map_err(|_| FileProblem::Missing)?
        .is_file()
    {
        return Err(FileProblem::WrongKind);
    }
    Ok(p)
}

fn cached<T>(
    cache: &Cache<T>,
    path: PathBuf,
    format: &'static str,
    parse: impl FnOnce(&[u8]) -> Result<T, FileProblem>,
) -> Result<Arc<T>, FileProblem> {
    // a refusal says nothing of what the file holds
    let data = crate::deps::read_plain(&path, MAX_ASSET_BYTES).map_err(|r| {
        crate::deps::media_read_failure(&path, &r);
        match r {
            crate::deps::Refused::NotPlain => FileProblem::WrongKind,
            crate::deps::Refused::TooBig(_) => {
                FileProblem::Unreadable(format!("larger than {} MB", MAX_ASSET_BYTES >> 20))
            }
            crate::deps::Refused::Io(_) => FileProblem::Unreadable("could not be read".into()),
        }
    })?;
    crate::deps::media(&path, &data);
    if let Ok(c) = cache.lock()
        && let Some((kind, b, v)) = c.as_ref().and_then(|m| m.get(&path))
        && *kind == format
        && **b == data[..]
    {
        return Ok(v.clone());
    }
    let v = Arc::new(parse(&data)?);
    if let Ok(mut c) = cache.lock() {
        c.get_or_insert_with(HashMap::new)
            .insert(path, (format, data.into(), v.clone()));
    }
    Ok(v)
}

/// Whether a file is a TrueType or OpenType font's: its tag, and a table directory
/// whose every table lies inside the file (`len`). A collection: its tag and fonts' offsets.
fn is_font(head: &[u8], len: u64) -> bool {
    let u16_at = |k: usize| head.get(k..k + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
    let u32_at = |k: usize| {
        head.get(k..k + 4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    match head.get(..4) {
        Some(b"ttcf") => {
            let Some(n) = u32_at(8).filter(|n| (1..=64).contains(n)) else {
                return false;
            };
            (0..n as usize).all(|k| u32_at(12 + 4 * k).is_some_and(|o| (o as u64) + 12 <= len))
        }
        Some([0, 1, 0, 0]) | Some(b"OTTO") | Some(b"true") => {
            let Some(n) = u16_at(4).filter(|n| (1..=256).contains(n)) else {
                return false;
            };
            (0..n as usize).all(|k| {
                let r = 12 + 16 * k;
                let tag_ok = head
                    .get(r..r + 4)
                    .is_some_and(|t| t.iter().all(|c| (0x20..0x7f).contains(c)));
                match (u32_at(r + 8), u32_at(r + 12)) {
                    (Some(o), Some(l)) => tag_ok && o as u64 + l as u64 <= len,
                    _ => false,
                }
            })
        }
        _ => false,
    }
}

/// Whether a file is a model of the kind its extension says: STEP's header, an
/// IGES start line, an OpenCascade BREP's banner, a Parasolid transmit file's header or flag.
/// An STL, 3MF or OBJ as one body: each object a faceted solid.
fn mesh_solid(ext: &str, data: &[u8]) -> Result<Body, FileProblem> {
    let bad = |why: String| FileProblem::Unreadable(why);
    let objects = match ext {
        "stl" => forge_mesh::read_stl(data)
            .map(|o| o.0)
            .map_err(|e| bad(format!("couldn't be read as an STL: {e:?}")))?,
        "3mf" => forge_mesh::read_3mf(data)
            .map(|s| s.objects)
            .map_err(|e| bad(format!("couldn't be read as a 3MF: {e:?}")))?,
        _ => {
            let text = std::str::from_utf8(data).map_err(|_| bad("an OBJ is text".into()))?;
            forge_mesh::read_obj(text).map_err(|e| bad(format!("couldn't be read as an OBJ: {e:?}")))?
        }
    };
    if objects.is_empty() {
        return Err(bad("no mesh in it".into()));
    }
    let mut body = Body::new();
    for (k, o) in objects.iter().enumerate() {
        let s = forge_step::mesh::solid(&o.positions, &o.triangles, &forge_step::Limits::default())
            .map_err(|why| bad(format!("its mesh {} is no solid: {why}", k + 1)))?;
        body.append(&s);
    }
    Ok(body)
}

fn is_model(ext: &str, head: &[u8]) -> bool {
    match ext {
        "step" | "stp" => {
            let t = head.strip_prefix(b"\xef\xbb\xbf").unwrap_or(head);
            let k = t.iter().position(|c| !c.is_ascii_whitespace()).unwrap_or(t.len());
            t[k..].starts_with(b"ISO-10303-21")
        }
        "igs" | "iges" => {
            let line = head.split(|&c| c == b'\n').next().unwrap_or(&[]);
            line.len() >= 73
                && line[72] == b'S'
                && line
                    .get(73..80)
                    .is_some_and(|n| n.iter().all(|c| c.is_ascii_digit() || *c == b' '))
        }
        "brep" => head.windows(16).take(256).any(|w| w == b"CASCADE Topology"),
        "x_t" | "x_b" | "xmt_txt" | "xmt_bin" => forge_step::xt::is_xt(head),
        _ => false,
    }
}

fn ext_of(file: &str) -> String {
    Path::new(file)
        .extension()
        .and_then(|x| x.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default()
}

pub fn font(dir: Option<&Path>, root: Option<&Path>, file: &str, span: Span) -> R<Arc<forge_font::Font>> {
    let p = find(dir, root, file, FONT_KINDS, span)?;
    cached(&FONTS, p, "font", |data| {
        // its kind by what it holds (a font's tag and table directory), else never parsed
        if !is_font(data, data.len() as u64) {
            return Err(FileProblem::WrongKind);
        }
        // what the font reader says of it would be its bytes: only that it is no font it reads
        forge_font::Font::parse_cff_too(data.to_vec()).map_err(|_| FileProblem::WrongKind)
    })
    .map_err(|problem| {
        FeatError::File {
            span,
            file: file.into(),
            problem,
        }
        .into()
    })
}

/// Whether a font's name is a file's (a path, or a name with an extension: .ttf, .otf, or any
/// other, which is then the wrong kind), not a shipped family's.
fn is_font_file(name: &str) -> bool {
    name.contains(['/', '\\']) || !ext_of(name).is_empty()
}

/// A font by what a part names: a shipped family in a style (`crate::fonts`), or a font file
/// beside the part (.ttf, .otf), which is the one face it holds: a style asked of a file must be
/// its own.
pub fn font_for(
    dir: Option<&Path>,
    root: Option<&Path>,
    name: &str,
    bold: bool,
    italic: bool,
    span: Span,
) -> R<Arc<forge_font::Font>> {
    use crate::feat_error::TextProblem;
    let style = crate::fonts::style(bold, italic);
    if !is_font_file(name) {
        return crate::fonts::shipped(name, bold, italic).ok_or_else(|| {
            let problem = if crate::fonts::is_family(name) {
                TextProblem::NoStyle {
                    family: name.into(),
                    style,
                }
            } else {
                TextProblem::NoFamily(name.into())
            };
            FeatError::Text { span, problem }.into()
        });
    }
    let f = font(dir, root, name, span)?;
    // the file's own style: bold and italic as its name table says them
    let style_name = f.names().1;
    let has = |w: &str| style_name.split_whitespace().any(|x| x.eq_ignore_ascii_case(w));
    let own = (has("Bold"), has("Italic") || has("Oblique"));
    if (bold || italic) && own != (bold, italic) {
        return Err(FeatError::Text {
            span,
            problem: TextProblem::NoStyle {
                family: name.into(),
                style,
            },
        }
        .into());
    }
    Ok(f)
}

pub fn solid(dir: Option<&Path>, root: Option<&Path>, file: &str, span: Span) -> R<Arc<Body>> {
    Ok(model(dir, root, file, span)?.whole.clone())
}

/// The file's solids `want` (entities, as `entity(of:, solid:)` names them) together, as they stand
/// in the file's own coordinates: one part of an assembly, as `forgecad import` writes it.
pub fn solids(dir: Option<&Path>, root: Option<&Path>, file: &str, want: &[u32], span: Span) -> R<Arc<Body>> {
    let m = model(dir, root, file, span)?;
    let mut key = want.to_vec();
    key.sort_unstable();
    key.dedup();
    if let Some(b) = m.chosen.lock().ok().and_then(|c| c.get(&key).cloned()) {
        return Ok(b);
    }
    let mut body = Body::new();
    for &k in &key {
        let Some((_, s)) = m.solids.iter().find(|(e, _)| *e == k) else {
            let held: Vec<String> = m.solids.iter().map(|(e, _)| format!("#{e}")).collect();
            return Err(FeatError::File {
                span,
                file: file.into(),
                problem: FileProblem::Unreadable(format!(
                    "no solid #{k} it reads (it reads {})",
                    if held.is_empty() {
                        "none".into()
                    } else {
                        held.join(", ")
                    }
                )),
            }
            .into());
        };
        body.append(s);
    }
    let body = Arc::new(body);
    if let Ok(mut c) = m.chosen.lock() {
        return Ok(c.entry(key).or_insert(body).clone());
    }
    Ok(body)
}

fn model(dir: Option<&Path>, root: Option<&Path>, file: &str, span: Span) -> R<Arc<Model>> {
    let p = find(dir, root, file, SOLID_KINDS, span)?;
    let ext = ext_of(file);
    let kind = match ext.as_str() {
        "step" | "stp" => "STEP",
        "igs" | "iges" => "IGES",
        "brep" => "BREP",
        "stl" => "STL",
        "3mf" => "3MF",
        "obj" => "OBJ",
        _ => "Parasolid",
    };
    cached(&SOLIDS, p, kind, |data| {
        // a mesh: each of its objects a faceted solid, refused unless closed and oriented
        if MESH_KINDS.contains(&ext.as_str()) {
            // (no entities: `solids:` names none of a mesh's)
            return mesh_solid(&ext, data).map(|body| Model {
                whole: Arc::new(body),
                solids: Vec::new(),
                chosen: Mutex::new(HashMap::new()),
            });
        }
        // its kind by what it holds (the format's header), else never parsed
        if !is_model(&ext, data) {
            return Err(FileProblem::WrongKind);
        }
        // the reader's words would quote the file: only how far it got
        let imp = forge_step::import(data, &forge_step::Limits::default()).map_err(|e| match e {
            forge_step::ImportError::Assembly(why) => FileProblem::Unreadable(why.into()),
            _ => FileProblem::Unreadable(format!("couldn't be read as a {kind} model")),
        })?;
        if imp.solids.is_empty() {
            return Err(FileProblem::Unreadable("no solid this reads".into()));
        }
        let whole = whole(&imp)?;
        Ok(Model {
            whole: Arc::new(whole),
            solids: imp.solids.into_iter().map(|s| (s.entity, s.body)).collect(),
            chosen: Mutex::new(HashMap::new()),
        })
    })
    .map_err(|problem| {
        FeatError::File {
            span,
            file: file.into(),
            problem,
        }
        .into()
    })
}

/// A file's solids as one body. Where its assembly moves a part or uses one more than once, each
/// use placed where the assembly puts it (a solid no use names, where it stands), never the parts
/// laid over each other as they stand in their own coordinates; an assembly whose placements
/// cannot all be read is refused, not guessed at.
pub fn whole(imp: &forge_step::Imported) -> Result<Body, FileProblem> {
    let mut body = Body::new();
    if imp.stats.assembly == 0 || imp.occurrences.is_empty() {
        for s in &imp.solids {
            body.append(&s.body);
        }
        return Ok(body);
    }
    if imp.stats.incomplete_placements {
        return Err(FileProblem::Unreadable(
            "its assembly's placements could not all be read: not placed, rather than placed wrongly".into(),
        ));
    }
    imp.copies_fit()
        .map_err(|why| FileProblem::Unreadable(why.into()))?;
    let named: std::collections::BTreeSet<u32> = imp.occurrences.iter().map(|o| o.solid).collect();
    for s in &imp.solids {
        if !named.contains(&s.entity) {
            body.append(&s.body);
        }
    }
    // a solid's first use keeps its names (what `entity()` finds); each later one is salted by
    // its place in the walk, so no two copies share a name
    let mut seen = std::collections::BTreeSet::new();
    let mut by_entity: HashMap<u32, &forge_step::Solid> = HashMap::new();
    for s in &imp.solids {
        // (a Parasolid body placed twice is two solids of one entity: the first)
        by_entity.entry(s.entity).or_insert(s);
    }
    for (k, o) in imp.occurrences.iter().enumerate() {
        if let Some(s) = by_entity.get(&o.solid) {
            let mut placed = forge_asm::check::rigid_copy(&s.body, &o.frame);
            // placed now: what the assembly asked is done
            placed.unplaced = false;
            if !seen.insert(o.solid) {
                let salt = Name::feature(k as u64).with_str("use");
                placed
                    .vertices
                    .iter_mut()
                    .for_each(|v| v.name = v.name.salted(salt));
                placed.edges.iter_mut().for_each(|e| e.name = e.name.salted(salt));
                placed.faces.iter_mut().for_each(|f| f.name = f.name.salted(salt));
            }
            body.append(&placed);
        }
    }
    Ok(body)
}

pub(crate) fn string(a: &Args, k: &'static str) -> R<String> {
    match a.req(k)? {
        Value::Str(s) => Ok(s.to_string()),
        o => Err(Error::WrongType {
            span: a.span(k),
            what: k,
            want: Ty::Str,
            found: o.ty(),
        }),
    }
}

pub fn text(ev: &mut Eval, args: &[Arg], span: Span) -> R<Value> {
    if ev.sketch_ref().is_some() {
        return crate::sketch_text::text(ev, args, span);
    }
    not_in_sketch(ev, "text", span)?;
    let id = ev.take_id("text", span)?;
    let a = Args::bind(
        ev,
        "text",
        &[
            "text", "font", "size", "depth", "on", "at", "cut", "wrap", "bodies",
        ],
        args,
        span,
    )?;
    if a.poisoned() {
        return Ok(Value::Unresolved);
    }
    let text = string(&a, "text")?;
    let file = string(&a, "font")?;
    // `check` with no part file to look beside reads nothing
    let shipped = !is_font_file(&file);
    let font = match (shipped || ev.dir.is_some() || ev.b.building).then(|| {
        font_for(
            ev.dir.as_deref(),
            ev.root.as_deref(),
            &file,
            false,
            false,
            a.span("font"),
        )
    }) {
        Some(f) => Some(f?),
        None => None,
    };
    let size = a.req_num("size", LEN)?;
    let depth = a.req_num("depth", LEN)?;
    positive(&size, a.span("size"), "a text's size")?;
    positive(&depth, a.span("depth"), "a text's depth")?;
    let mut dims = vec![dim("size", &size), dim("depth", &depth)];
    let plane = plane_of(ev, a.req("on")?, a.span("on"), "on")?;
    let frame = match a.opt("at") {
        Some(v) => {
            let p = point_of(ev, v, a.span("at"))?;
            plane.with_origin(p - plane.z().get() * (p - plane.origin).dot(plane.z().get()))
        }
        None => plane,
    };
    let on = match a.num("wrap", &[Dim::Length])? {
        Some(r) => {
            positive(&r, a.span("wrap"), "a wrap radius")?;
            dims.push(dim("wrap radius", &r));
            TextOn::Cylinder {
                axis: frame,
                radius: r.v,
            }
        }
        None => TextOn::Plane(frame),
    };
    let t = Text {
        text,
        font: FontRef { name: file, font },
        size: size.v,
        on,
        depth: depth.v,
        op: if a.flag("cut")? {
            Combine::Cut
        } else {
            Combine::Add
        },
    };
    let f = crate::bodies::wrap_in(ev, &a, Feature::Text(Box::new(t)))?;
    let (idx, hid) = ev.push_feature(&id, "text", f, span, dims)?;
    Ok(feat(id, "text", idx, hid, None))
}

/// A text's letter tops (embossed) or floors (engraved), each glyph region's cap.
pub fn text_member(ev: &mut Eval, f: &std::rc::Rc<Feat>, name: &str, span: Span) -> Option<R<Value>> {
    let Some(Feature::Text(t)) = crate::holes::kernel_feature(ev, f.idx) else {
        return None;
    };
    let (role, top) = match (name, t.op) {
        ("top", Combine::Add) => (Role::Top, true),
        ("floor", Combine::Cut) => (Role::Floor, false),
        _ => return None,
    };
    let regions = t
        .font
        .font
        .as_ref()
        .and_then(|fo| forge_model::text::layout(fo, &t.text, t.size).ok())
        .map_or(0, |r| r.len());
    let names: Vec<Name> = (0..regions)
        .map(|k| {
            if top {
                forge_model::text::roles::end(f.hid, k)
            } else {
                forge_model::text::roles::start(f.hid, k)
            }
        })
        .collect();
    if !ev.b.building || ev.b.built() <= f.idx {
        return Some(Ok(Value::Unresolved));
    }
    let body = ev.b.body().expect("built");
    let faces: Vec<Name> = names
        .iter()
        .flat_map(|&n| crate::build::role_faces(body, n))
        .map(|x| body.face(x).name)
        .collect();
    if faces.is_empty() {
        return Some(Err(Error::NoFace {
            span,
            id: f.id.clone(),
            role,
        }));
    }
    let plane = match &t.on {
        TextOn::Plane(fr) => Some(Frame::from_zx(fr.origin, fr.z(), fr.x().get()).unwrap_or(*fr)),
        _ => None,
    };
    Some(Ok(Value::Faces(std::rc::Rc::new(Faces {
        names: faces,
        owner: f.id.clone(),
        role,
        plane,
    }))))
}

pub fn import(ev: &mut Eval, args: &[Arg], span: Span) -> R<Value> {
    // in a sketch: a DXF's curves, fixed where they lie
    if ev.sketch_ref().is_some() {
        return sketch_import(ev, args, span);
    }
    not_in_sketch(ev, "import", span)?;
    let id = ev.take_id("import", span)?;
    let a = Args::bind(ev, "import", &["file", "op", "bodies", "solids"], args, span)?;
    if a.poisoned() {
        return Ok(Value::Unresolved);
    }
    let file = string(&a, "file")?;
    let want = match a.opt("solids") {
        None => None,
        Some(v) => {
            let items: Vec<Value> = match v {
                Value::List(xs) => xs.iter().cloned().collect(),
                Value::Tuple(xs) => xs.iter().cloned().collect(),
                one => vec![one],
            };
            let mut ids = Vec::new();
            for x in &items {
                let n = crate::builtins::num_of(x.clone(), &[Dim::Count], a.span("solids"), "solids")?;
                if !(n.v >= 1.0 && n.v <= f64::from(u32::MAX) && n.v.fract() == 0.0) {
                    return Err(Error::WrongType {
                        span: a.span("solids"),
                        what: "a STEP entity number",
                        want: Ty::Num,
                        found: x.ty(),
                    });
                }
                ids.push(n.v as u32);
            }
            Some(ids)
        }
    };
    let body = match (ev.dir.is_some() || ev.b.building).then(|| match &want {
        None => solid(ev.dir.as_deref(), ev.root.as_deref(), &file, a.span("file")),
        Some(w) => solids(ev.dir.as_deref(), ev.root.as_deref(), &file, w, a.span("file")),
    }) {
        Some(b) => Some(b?),
        None => None,
    };
    let op = match word(&a, "op", &["new", "add", "cut"])? {
        Some("add") => Combine::Add,
        Some("cut") => Combine::Cut,
        _ => Combine::New,
    };
    if op != Combine::New && !crate::builtins::has_solid(ev) {
        return Err(FeatError::NotApplicable {
            span: a.span("op"),
            func: "import",
            arg: "op",
            because: Because::NotSolid,
        }
        .into());
    }
    let f = Feature::Import(Box::new(Import { file, op, body }));
    let f = crate::bodies::wrap_in(ev, &a, f)?;
    let (idx, hid) = ev.push_feature(&id, "import", f, span, vec![])?;
    Ok(feat(id, "import", idx, hid, None))
}

/// `entity(of: IMPORT, solid: N, id: N)`: the face or edge a STEP file's entity `#id` (of its
/// solid `#solid`) became, by the name the reader gave it.
pub fn entity(ev: &mut Eval, args: &[Arg], span: Span) -> R<Value> {
    let a = Args::bind(ev, "entity", &["of", "solid", "id"], args, span)?;
    if a.poisoned() {
        return Ok(Value::Unresolved);
    }
    let f = match a.req("of")? {
        Value::Feature(f) if f.kind == "import" => f,
        o => {
            return Err(Error::WrongType {
                span: a.span("of"),
                what: "an import",
                want: Ty::Feature,
                found: o.ty(),
            });
        }
    };
    let whole = |k: &'static str| -> R<u64> {
        let n = crate::builtins::num_of(a.req(k)?, &[Dim::Count], a.span(k), k)?;
        Ok(n.v.round() as u64)
    };
    let (solid, entity) = (whole("solid")?, whole("id")?);
    let salt = Name::feature(f.hid).with_str("import");
    let n = Name::feature(solid).with_str("step").with(entity).salted(salt);
    if !ev.b.building || ev.b.built() <= f.idx {
        return Ok(Value::Unresolved);
    }
    let body = ev.b.body().expect("built");
    let faces: Vec<Name> = crate::build::role_faces(body, n)
        .into_iter()
        .map(|x| body.face(x).name)
        .collect();
    if !faces.is_empty() {
        let plane = match &faces[..] {
            [one] => body
                .face_ids()
                .find(|&x| body.face(x).name == *one)
                .and_then(|x| crate::builtins::face_plane(body, x)),
            _ => None,
        };
        return Ok(Value::Faces(std::rc::Rc::new(Faces {
            names: faces,
            owner: f.id.clone(),
            role: Role::Faces,
            plane,
        })));
    }
    let edges: Vec<Name> = body
        .edge_ids()
        .map(|e| body.edge(e).name)
        .filter(|m| *m == n || m.is_piece_of(n))
        .collect();
    if edges.is_empty() {
        return Err(Error::NoFace {
            span,
            id: f.id.clone(),
            role: Role::Faces,
        });
    }
    Ok(Value::Edges(std::rc::Rc::new(edges)))
}

const DXF_KINDS: &[&str] = &["dxf"];

/// `import("plate.dxf", layer: "CUT")` in a sketch: the DXF's lines, arcs, circles, polylines,
/// ellipses and splines (on that layer, or those layers, or all) laid on the sketch, every point
/// fixed where it lies, in millimetres whatever the file's units. One curve is that entity; more
/// are a group (`outline[0]`, ..), as `project` gives.
fn sketch_import(ev: &mut Eval, args: &[Arg], span: Span) -> R<Value> {
    use forge_draw::dxf_read::Curve;
    use forge_sketch::project::Flat;
    let sk = crate::builtins::in_sketch(ev, "import", span)?;
    let a = Args::bind(ev, "import", &["file", "layer"], args, span)?;
    // read in the check too (a DXF is cheap): a sketch holding only it isn't empty there
    if a.poisoned() || (!ev.b.building && ev.dir.is_none()) {
        return Ok(Value::Unresolved);
    }
    let file = string(&a, "file")?;
    let layers: Option<Vec<String>> = match a.opt("layer") {
        None => None,
        Some(Value::Str(s)) => Some(vec![s.to_string()]),
        Some(Value::List(xs)) | Some(Value::Tuple(xs)) => Some(
            xs.iter()
                .map(|x| match x {
                    Value::Str(s) => Ok(s.to_string()),
                    o => Err(Error::WrongType {
                        span: a.span("layer"),
                        what: "a layer's name",
                        want: Ty::Str,
                        found: o.ty(),
                    }),
                })
                .collect::<R<Vec<_>>>()?,
        ),
        Some(o) => {
            return Err(Error::WrongType {
                span: a.span("layer"),
                what: "a layer's name",
                want: Ty::Str,
                found: o.ty(),
            });
        }
    };
    let fspan = a.span("file");
    let path = find(ev.dir.as_deref(), ev.root.as_deref(), &file, DXF_KINDS, fspan)?;
    let unreadable = |why: String| -> Error {
        FeatError::File {
            span: fspan,
            file: file.clone(),
            problem: FileProblem::Unreadable(why),
        }
        .into()
    };
    let bytes = forge_dirs::fs::read(&path).map_err(|e| unreadable(e.to_string()))?;
    let text = String::from_utf8_lossy(&bytes);
    let d = forge_draw::dxf_read::read(&text).map_err(unreadable)?;
    let wanted: Vec<&Curve> = d
        .curves
        .iter()
        .filter(|(l, _)| {
            layers
                .as_ref()
                .is_none_or(|ls| ls.iter().any(|w| w.eq_ignore_ascii_case(l)))
        })
        .map(|(_, c)| c)
        .collect();
    if wanted.is_empty() {
        let have: std::collections::BTreeSet<&str> = d.curves.iter().map(|(l, _)| l.as_str()).collect();
        return Err(unreadable(match &layers {
            Some(ls) => format!(
                "nothing on layer {}; its layers are {}",
                ls.join(", "),
                have.into_iter().collect::<Vec<_>>().join(", ")
            ),
            None => "no lines, arcs, circles, polylines, ellipses or splines in it".into(),
        }));
    }
    let name = crate::builtins::pending_name(ev, span);
    let n = wanted.len();
    let mut made = vec![];
    for (k, c) in wanted.into_iter().enumerate() {
        let flat = match c {
            Curve::Point(p) => Flat::Point(*p),
            Curve::Line(a, b) => Flat::Line(*a, *b),
            Curve::Circle(c, r) => Flat::Circle(*c, *r),
            Curve::Arc { center, start, end } => Flat::Arc {
                center: *center,
                start: *start,
                end: *end,
                ccw: true,
            },
            Curve::Ellipse {
                center,
                major,
                ratio,
                t0,
                t1,
            } => {
                let m = forge_math::Point2::new(center.x + major.x, center.y + major.y);
                let len = (major.x * major.x + major.y * major.y).sqrt();
                let full = (t1 - t0).abs() >= std::f64::consts::TAU - 1e-9;
                // the ends at their parameters, on the major (u) and minor (v) axes
                let at = |t: f64| {
                    let (u, v) = (forge_math::dmath::cos(t), forge_math::dmath::sin(t));
                    forge_math::Point2::new(
                        center.x + major.x * u - major.y * ratio * v,
                        center.y + major.y * u + major.x * ratio * v,
                    )
                };
                Flat::Ellipse {
                    center: *center,
                    major: m,
                    b: len * ratio,
                    ends: (!full).then(|| (at(*t0), at(*t1), true)),
                }
            }
            Curve::Spline(pts, closed) => Flat::Spline(pts.clone(), *closed),
        };
        let nm = name
            .as_ref()
            .map(|nm| if n == 1 { nm.clone() } else { format!("{nm}.{k}") });
        made.push(crate::project::laid(&sk, flat, nm.as_deref(), span)?);
    }
    Ok(match made[..] {
        [one] => crate::builtins::mk_ent(&sk, one),
        _ => Value::Ent(crate::eval::Ent {
            sk: sk.clone(),
            id: made[0],
            kind: crate::error::EntKind::Loop,
            loop_segs: std::rc::Rc::new(made),
            at: forge_math::Point2::ORIGIN,
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deps::{self, Seen};
    use std::fs;

    fn dir(name: &str) -> PathBuf {
        let path = forge_dirs::temp_dir().join(format!("forge-media-{name}-{}", forge_dirs::process_id()));
        fs::create_dir_all(&path).unwrap();
        path.canonicalize().unwrap()
    }

    #[test]
    fn warm_and_cold_media_observe_the_same_bytes_as_the_parser() {
        let root = dir("content");
        let path = root.join("test.step");
        let cache = Mutex::new(None);
        for warm in [false, true] {
            fs::write(&path, b"first").unwrap();
            let watch = deps::watch();
            let found = find(
                Some(&root),
                Some(&root),
                "test.step",
                SOLID_KINDS,
                Span::default(),
            )
            .unwrap();
            // A save between canonical lookup and the bounded read.
            fs::write(&path, b"second").unwrap();
            let got = cached(&cache, found, "STEP", |data| {
                assert!(!warm, "cache hit must reuse the parsed bytes");
                Ok(data.to_vec())
            })
            .unwrap();
            assert_eq!(**got, *b"second");
            let seen = watch.done();
            assert_eq!(seen.0[&path], Seen::Bytes(forge_math::hash::hash128(b"second")));
            assert!(seen.current());
            fs::write(&path, b"first").unwrap();
            assert!(
                !seen.current(),
                "restoring the earlier bytes must invalidate a newer parse"
            );
        }
        let watch = deps::watch();
        assert!(cached(&cache, path.clone(), "STEP", |_| Err(FileProblem::WrongKind)).is_err());
        let failed = watch.done();
        assert!(failed.current());
        fs::write(&path, b"repair").unwrap();
        assert!(
            !failed.current(),
            "parse refusals are also about the actual bytes"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_oversized_media_refusal_tracks_length_without_opening_the_payload() {
        let root = dir("size");
        let path = root.join("large.step");
        fs::File::create(&path)
            .unwrap()
            .set_len(MAX_ASSET_BYTES + 1)
            .unwrap();
        let watch = deps::watch();
        assert!(solid(Some(&root), Some(&root), "large.step", Span::default()).is_err());
        let seen = watch.done();
        assert!(matches!(seen.0.get(&path),Some(Seen::Big(n,_)) if *n == MAX_ASSET_BYTES + 1));
        assert!(seen.current());
        fs::write(&path, b"replacement").unwrap();
        assert!(!seen.current());
        fs::remove_dir_all(root).unwrap();
    }

    fn disk_record(observed: &deps::Deps) -> deps::Deps {
        let mut bytes = crate::store::Out::default();
        observed.write(&mut bytes);
        let recovered = deps::Deps::read(&mut crate::store::In(&bytes.0)).unwrap();
        assert_eq!(observed, &recovered);
        recovered
    }

    fn slab_step(gauge: u32) -> String {
        let body = crate::run(
            &format!(
                "sketch p(on: xy) {{\n r = rect(corner: (0,0),size: (20,10))\n}}\nblank=extrude(p,{gauge})\n"
            ),
            Default::default(),
            Default::default(),
        )
        .0
        .body
        .unwrap();
        forge_step::export(&body, &Default::default()).unwrap().text
    }

    #[test]
    fn two_imports_of_one_file_cannot_publish_different_solids_in_one_revision() {
        let root = dir("both-solids");
        let file = root.join("part.step");
        let watch = deps::watch();
        for gauge in [2, 5] {
            let inner = deps::watch();
            fs::write(&file, slab_step(gauge)).unwrap();
            let body = solid(Some(&root), Some(&root), "part.step", Span::default()).unwrap();
            let mass = forge_topo::mass::mass(&body).unwrap();
            assert!((mass.volume - 200. * f64::from(gauge)).abs() < 1e-6);
            assert!(inner.done().current());
        }
        let mixed = disk_record(&watch.done());
        assert!(!mixed.current());
        assert!(!deps::Deps::current_many([&mixed]));
        let remote = deps::watch();
        deps::replay(&mixed);
        assert!(!remote.done().current());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn source_and_decoded_media_retain_both_observations_in_either_order() {
        let root = dir("source-and-media");
        let p = root.join("cad.step");
        let read_source = |explicit| {
            let w = deps::watch();
            if explicit {
                deps::read_source(&p).unwrap();
            } else {
                deps::read(&p, Some(&fs::read(&p).unwrap()));
            }
            w.done()
        };
        let decoded = || {
            let w = deps::watch();
            cached(&Mutex::new(None), p.clone(), "STEP", |b| Ok(b.len())).unwrap();
            w.done()
        };
        for explicit in [false, true] {
            for change in [false, true] {
                fs::write(&p, b"one").unwrap();
                let a = read_source(explicit);
                if change {
                    fs::write(&p, b"two").unwrap();
                }
                let b = decoded();
                for (first, second) in [(&a, &b), (&b, &a)] {
                    for replay in [true, false] {
                        let w = deps::watch();
                        deps::merge(first);
                        if replay {
                            deps::replay(second)
                        } else {
                            deps::merge(second)
                        }
                        let got = disk_record(&w.done());
                        assert_eq!(got.current(), !change);
                        assert_eq!(deps::Deps::current_many([&got]), !change);
                    }
                }
            }
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn identical_byte_alias_rebinding_cannot_be_erased_by_later_lookups() {
        let root = dir("mixed-alias");
        let alias = root.join("part.step");
        let contents = slab_step(2);
        let a = root.join("first.step");
        let b = root.join("second.step");
        fs::write(&a, &contents).unwrap();
        fs::write(&b, &contents).unwrap();
        std::os::unix::fs::symlink(&a, &alias).unwrap();
        let observe = || {
            let w = deps::watch();
            assert!(solid(Some(&root), Some(&root), "part.step", Span::default()).is_ok());
            w.done()
        };
        let outer = deps::watch();
        let first = observe();
        fs::remove_file(&alias).unwrap();
        std::os::unix::fs::symlink(&b, &alias).unwrap();
        let later = observe();
        assert!(later.current());
        assert!(!disk_record(&outer.done()).current());
        let w = deps::watch();
        deps::replay(&first);
        deps::merge(&later);
        let mixed = disk_record(&w.done());
        assert!(!deps::Deps::current_many([&mixed]));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn recovery_from_read_open_and_stream_failures_rechecks_admission() {
        let root = dir("failed-read");
        let p = root.join("file.step");
        let w = deps::watch();
        deps::media_read_failure(&p, &deps::Refused::NotPlain);
        let failed = disk_record(&w.done());
        assert!(failed.current());
        fs::write(&p, b"now readable").unwrap();
        assert!(!failed.current());
        let w = deps::watch();
        deps::media_read_failure(&p, &deps::Refused::Io("injected stream failure".into()));
        assert!(!disk_record(&w.done()).current());
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn repair_of_outside_dangling_or_nonregular_media_invalidates_the_failure() {
        let base = dir("repairs");
        let root = base.join("inside");
        fs::create_dir(&root).unwrap();
        let valid = root.join("valid.step");
        let outside = base.join("external.step");
        let absent = root.join("later");
        let alias = root.join("file.step");
        let contents = slab_step(2);
        fs::write(&valid, &contents).unwrap();
        fs::write(&outside, &contents).unwrap();
        let failed = || {
            let w = deps::watch();
            assert!(solid(Some(&root), Some(&root), "file.step", Span::default()).is_err());
            let seen = disk_record(&w.done());
            assert!(seen.current());
            assert!(
                !seen.0.contains_key(&outside),
                "outside contents must never be recorded"
            );
            seen
        };
        std::os::unix::fs::symlink(&outside, &alias).unwrap();
        let denied = failed();
        fs::remove_file(&alias).unwrap();
        std::os::unix::fs::symlink(&absent, &alias).unwrap();
        assert!(!denied.current());
        let missing = failed();
        fs::create_dir(&absent).unwrap();
        assert!(!missing.current(), "a directory produces a different diagnostic");
        let directory = failed();
        fs::remove_dir(&absent).unwrap();
        fs::write(&absent, contents).unwrap();
        assert!(!directory.current());
        assert!(solid(Some(&root), Some(&root), "file.step", Span::default()).is_ok());
        fs::remove_file(&alias).unwrap();
        std::os::unix::fs::symlink(&outside, &alias).unwrap();
        let denied = failed();
        fs::remove_file(&alias).unwrap();
        std::os::unix::fs::symlink(&valid, &alias).unwrap();
        assert!(!denied.current());
        fs::remove_dir_all(base).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn warmed_step_cannot_change_iges_alias_admission_or_hide_retargeting() {
        let root = dir("formats");
        let path = root.join("good.step");
        let step = slab_step(2);
        fs::write(&path, &step).unwrap();
        let alias = root.join("other.iges");
        std::os::unix::fs::symlink(&path, &alias).unwrap();
        let load = |name| solid(Some(&root), Some(&root), name, Span::default());
        assert!(load("other.iges").is_err());
        assert!(load("good.step").is_ok());
        let watch = deps::watch();
        assert!(load("other.iges").is_err());
        let refused = watch.done();
        assert!(refused.current());
        let other = root.join("identical.step");
        fs::write(&other, step).unwrap();
        fs::remove_file(&alias).unwrap();
        std::os::unix::fs::symlink(other, &alias).unwrap();
        assert!(
            !refused.current(),
            "the admitted name changed even though the bytes match"
        );
        fs::remove_dir_all(root).unwrap();
    }
}
