//! File workflow for Simplify. A generated .fg document records the source and rules. Its
//! import points to a checked snapshot, so opening it is independent of a refresh. The one
//! implementation: `forgecad simplify`, the MCP tool and the app all come here.
use crate::deps;
use crate::simplify::{self, Rules, Source};
use forge_agent::json::Json;
use forge_dirs::fs::{self, OpenOptions};
use forge_math::hash::hash128;
use forge_topo::Name;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

/// A derived document's first line starts with this.
pub const HEADER: &str = "# forgecad-simplify-v1 ";

struct Recipe {
    source: PathBuf,
    revision: u128,
    assets: Vec<(String, String)>,
    rules: Rules,
    paused: bool,
}

impl Recipe {
    fn text(&self) -> Result<String, String> {
        let source = self.source.to_str().ok_or("Source path must be UTF-8")?;
        let data = Json::obj(vec![
            ("source", source.into()),
            ("revision", format!("{:032x}", self.revision).into()),
            (
                "assets",
                Json::Arr(
                    self.assets
                        .iter()
                        .map(|(name, file)| Json::Arr(vec![name.as_str().into(), file.as_str().into()]))
                        .collect(),
                ),
            ),
            ("paused", self.paused.into()),
            ("rules", rules_json(&self.rules)),
        ]);
        Ok(format!("{HEADER}{data}\n{}", self.part_text()))
    }

    fn part_text(&self) -> String {
        use std::fmt::Write as _;
        let mut text = String::new();
        for (name, asset) in &self.assets {
            let binding = if name == "part" && self.assets.len() == 1 {
                "body".to_string()
            } else {
                let label: String = name
                    .chars()
                    .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
                    .take(48)
                    .collect();
                format!("body_{label}_{:016x}", Name::NONE.with_str(name).0)
            };
            let _ = writeln!(text, "{binding} = import(\"{asset}\")");
        }
        text
    }

    fn read(text: &str) -> Result<Self, String> {
        let header = text
            .lines()
            .next()
            .and_then(|s| s.strip_prefix(HEADER))
            .ok_or("Expected a linked Simplify document")?;
        let value = Json::parse(header)?;
        let string = |key| {
            value
                .get(key)
                .and_then(Json::str)
                .ok_or_else(|| format!("Recipe needs {key}"))
        };
        let Some(Json::Arr(entries)) = value.get("assets") else {
            return Err("Recipe needs assets".into());
        };
        let assets = entries
            .iter()
            .map(|entry| {
                let Json::Arr(pair) = entry else {
                    return Err("Invalid snapshot entry");
                };
                let [Json::Str(name), Json::Str(file)] = pair.as_slice() else {
                    return Err("Invalid snapshot entry");
                };
                let hash = file
                    .strip_prefix("simplified-")
                    .and_then(|s| s.strip_suffix(".step"))
                    .ok_or("Invalid snapshot name")?;
                if hash.len() != 32 || u128::from_str_radix(hash, 16).is_err() {
                    return Err("Invalid snapshot name");
                }
                Ok((name.clone(), file.clone()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if assets.is_empty() {
            return Err("Recipe needs at least one snapshot".into());
        }
        let recipe = Self {
            source: PathBuf::from(string("source")?),
            revision: u128::from_str_radix(string("revision")?, 16).map_err(|_| "Invalid source revision")?,
            assets,
            rules: read_rules(value.get("rules").ok_or("Recipe needs rules")?)?,
            paused: match value.get("paused") {
                Some(Json::Bool(b)) => *b,
                _ => return Err("Recipe needs a link state".into()),
            },
        };
        if recipe.text()? != text {
            return Err("Simplify document was edited. Save it as a separate part before refreshing".into());
        }
        Ok(recipe)
    }
}

fn strings(values: &BTreeSet<String>) -> Json {
    Json::Arr(values.iter().map(|v| v.as_str().into()).collect())
}

fn face_picks(values: &BTreeMap<String, BTreeSet<Name>>) -> Json {
    Json::Arr(
        values
            .iter()
            .flat_map(|(id, ns)| ns.iter().map(move |n| Json::Str(format!("{id}={:016x}", n.0))))
            .collect(),
    )
}

// The JSON report rounds measurements for display. A recipe must replay the exact limits.
fn limit_json(limit: Option<f64>) -> Json {
    limit.map_or(Json::Null, |value| Json::Str(value.to_string()))
}

fn rules_json(r: &Rules) -> Json {
    let mut fields = vec![
        ("hole_diameter", limit_json(r.hole_diameter)),
        ("pocket_diagonal", limit_json(r.pocket_diagonal)),
        ("boss_diagonal", limit_json(r.boss_diagonal)),
        ("component_diagonal", limit_json(r.component_diagonal)),
        ("keep", strings(&r.keep)),
        ("exclude", strings(&r.exclude)),
        ("envelopes", strings(&r.envelopes)),
        ("keep_faces", face_picks(&r.keep_faces)),
        ("remove_faces", face_picks(&r.remove_faces)),
    ];
    // rules added later are written only when set, so earlier documents read back unchanged
    for (key, value) in later_limits(r) {
        if value.is_some() {
            fields.push((key, limit_json(value)));
        }
    }
    if !r.cylinder_envelopes.is_empty() {
        fields.push(("cylinder_envelopes", strings(&r.cylinder_envelopes)));
    }
    for (key, on) in [
        ("merge", r.merge),
        ("fill_voids", r.fill_voids),
        ("remove_internal", r.remove_internal),
    ] {
        if on {
            fields.push((key, true.into()));
        }
    }
    Json::obj(fields)
}

/// Limits added after the first documents, each written only when set.
fn later_limits(r: &Rules) -> Vec<(&'static str, Option<f64>)> {
    let values = [
        r.fillet_radius,
        r.chamfer_size,
        r.blind_hole_diameter,
        r.counterbore_diameter,
        r.countersink_diameter,
        r.curved_pocket_diagonal,
        r.curved_boss_diagonal,
        r.text_size,
    ];
    OPTIONAL_LIMITS.iter().copied().zip(values).collect()
}

/// Limits a document written before they existed leaves out, in `later_limits`' order.
const OPTIONAL_LIMITS: &[&str] = &[
    "fillet_radius",
    "chamfer_size",
    "blind_hole_diameter",
    "counterbore_diameter",
    "countersink_diameter",
    "curved_pocket_diagonal",
    "curved_boss_diagonal",
    "text_size",
];

fn array<'a>(
    j: &'a Json,
    key: &'static str,
) -> Result<impl Iterator<Item = Result<&'a str, String>>, String> {
    let Some(Json::Arr(items)) = j.get(key) else {
        return Err(format!("Recipe needs {key}"));
    };
    Ok(items
        .iter()
        .map(move |v| v.str().ok_or_else(|| format!("{key} must contain strings"))))
}

fn read_rules(j: &Json) -> Result<Rules, String> {
    let limit = |key| match j.get(key) {
        Some(Json::Null) => Ok(None),
        None if OPTIONAL_LIMITS.contains(&key) => Ok(None),
        Some(Json::Str(s)) => s
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite() && *n >= 0.0)
            .map(Some)
            .ok_or_else(|| format!("Invalid limit {key}")),
        _ => Err(format!("Invalid limit {key}")),
    };
    let set = |key| {
        array(j, key)?
            .map(|s| s.map(str::to_owned))
            .collect::<Result<BTreeSet<_>, _>>()
    };
    let faces = |key| {
        let mut out = BTreeMap::new();
        for item in array(j, key)? {
            add_face(&mut out, item?)?;
        }
        Ok::<_, String>(out)
    };
    // later sets and switches, left out when empty or off
    let later_set = |key| match j.get(key) {
        None => Ok(BTreeSet::new()),
        Some(_) => set(key),
    };
    let switch = |key: &str| match j.get(key) {
        None => Ok(false),
        Some(Json::Bool(true)) => Ok(true),
        _ => Err(format!("Invalid switch {key}")),
    };
    Ok(Rules {
        hole_diameter: limit("hole_diameter")?,
        fillet_radius: limit("fillet_radius")?,
        chamfer_size: limit("chamfer_size")?,
        blind_hole_diameter: limit("blind_hole_diameter")?,
        counterbore_diameter: limit("counterbore_diameter")?,
        countersink_diameter: limit("countersink_diameter")?,
        curved_pocket_diagonal: limit("curved_pocket_diagonal")?,
        curved_boss_diagonal: limit("curved_boss_diagonal")?,
        text_size: limit("text_size")?,
        pocket_diagonal: limit("pocket_diagonal")?,
        boss_diagonal: limit("boss_diagonal")?,
        component_diagonal: limit("component_diagonal")?,
        keep: set("keep")?,
        exclude: set("exclude")?,
        envelopes: set("envelopes")?,
        cylinder_envelopes: later_set("cylinder_envelopes")?,
        merge: switch("merge")?,
        fill_voids: switch("fill_voids")?,
        remove_internal: switch("remove_internal")?,
        keep_faces: faces("keep_faces")?,
        remove_faces: faces("remove_faces")?,
    })
}

fn add_face(out: &mut BTreeMap<String, BTreeSet<Name>>, value: &str) -> Result<(), String> {
    let (part, name) = value.rsplit_once('=').ok_or("Face picks use COMPONENT=HEX")?;
    let name = Name(u64::from_str_radix(name, 16).map_err(|_| "Invalid face name")?);
    out.entry(part.into()).or_default().insert(name);
    Ok(())
}

#[derive(Default)]
struct Args {
    out: Option<PathBuf>,
    /// The source's configuration (`--state ROW`, as `SOURCE#ROW`).
    state: Option<String>,
    json: bool,
    replace_rules: bool,
    faces: bool,
    rules: Rules,
}

fn args(args: &[String]) -> Result<Args, String> {
    let mut out = Args::default();
    let mut words = args.iter().map(String::as_str);
    while let Some(word) = words.next() {
        match word {
            "--json" => out.json = true,
            "--faces" => out.faces = true,
            "--replace-rules" => out.replace_rules = true,
            "-o" => out.out = Some(PathBuf::from(words.next().ok_or("Missing output path")?)),
            "--state" | "--config" => {
                out.state = Some(words.next().ok_or("Missing configuration name")?.into())
            }
            "--merge" => out.rules.merge = true,
            "--fill-voids" => out.rules.fill_voids = true,
            "--remove-internal" => out.rules.remove_internal = true,
            "--holes" | "--fillets" | "--chamfers" | "--blind-holes" | "--counterbores"
            | "--countersinks" | "--curved-pockets" | "--curved-bosses" | "--text" | "--pockets"
            | "--bosses" | "--components" => {
                let value: f64 = words
                    .next()
                    .ok_or("Missing size limit")?
                    .parse()
                    .map_err(|_| "Expected millimetres")?;
                if !value.is_finite() || value < 0.0 {
                    return Err("Size limits must be finite and nonnegative".into());
                }
                match word {
                    "--holes" => out.rules.hole_diameter = Some(value),
                    "--fillets" => out.rules.fillet_radius = Some(value),
                    "--chamfers" => out.rules.chamfer_size = Some(value),
                    "--blind-holes" => out.rules.blind_hole_diameter = Some(value),
                    "--counterbores" => out.rules.counterbore_diameter = Some(value),
                    "--countersinks" => out.rules.countersink_diameter = Some(value),
                    "--curved-pockets" => out.rules.curved_pocket_diagonal = Some(value),
                    "--curved-bosses" => out.rules.curved_boss_diagonal = Some(value),
                    "--text" => out.rules.text_size = Some(value),
                    "--pockets" => out.rules.pocket_diagonal = Some(value),
                    "--bosses" => out.rules.boss_diagonal = Some(value),
                    _ => out.rules.component_diagonal = Some(value),
                }
            }
            "--keep" | "--exclude" | "--envelope" | "--envelope-cylinder" => {
                let set = match word {
                    "--keep" => &mut out.rules.keep,
                    "--exclude" => &mut out.rules.exclude,
                    "--envelope" => &mut out.rules.envelopes,
                    _ => &mut out.rules.cylinder_envelopes,
                };
                set.insert(words.next().ok_or("Missing component name")?.into());
            }
            "--keep-face" | "--remove-face" => {
                let map = if word == "--keep-face" {
                    &mut out.rules.keep_faces
                } else {
                    &mut out.rules.remove_faces
                };
                add_face(map, words.next().ok_or("Missing face name")?)?;
            }
            _ => return Err(format!("Unknown Simplify option {word}")),
        }
    }
    Ok(out)
}

/// Place a complete file without overwriting an existing snapshot. On refresh, replace the
/// document last, after the snapshot exists. An interrupted refresh leaves the previous valid
/// document pointing to the previous snapshot.
fn publish(path: &Path, bytes: &[u8], old: Option<&[u8]>) -> Result<(), String> {
    let io = || -> std::io::Result<()> {
        let parent = path
            .parent()
            .ok_or_else(|| std::io::Error::other("File needs a parent"))?;
        let mut attempt = 0;
        let (tmp, mut file) = loop {
            // hidden natively; a page's project keeps no hidden files (`forgecad web` refuses them)
            let dot = if cfg!(all(target_arch = "wasm32", target_os = "unknown")) {
                ""
            } else {
                "."
            };
            let tmp = parent.join(format!(
                "{dot}forge-simplify-{}-{attempt}.tmp",
                forge_dirs::process_id()
            ));
            match OpenOptions::new().write(true).create_new(true).open(&tmp) {
                Ok(file) => break (tmp, file),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => attempt += 1,
                Err(e) => return Err(e),
            }
        };
        let result = (|| {
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            if let Some(old) = old {
                if fs::symlink_metadata(path)?.file_type().is_symlink() || fs::read(path)? != old {
                    return Err(std::io::Error::other("Document changed during Simplify"));
                }
                fs::rename(&tmp, path)
            } else {
                fs::hard_link(&tmp, path)
            }
        })();
        let _ = fs::remove_file(tmp);
        result
    };
    io().map_err(|e| format!("{}: {e}", path.display()))
}

fn relative(from: &Path, to: &Path) -> PathBuf {
    let shared = from
        .components()
        .zip(to.components())
        .take_while(|(a, b)| a == b)
        .count();
    if shared == 0 {
        return to.to_path_buf();
    }
    let mut relative = PathBuf::new();
    for _ in from.components().skip(shared) {
        relative.push("..");
    }
    relative.extend(to.components().skip(shared));
    relative
}

fn output_path(path: &Path) -> Result<PathBuf, String> {
    if path.extension().is_none_or(|x| x != "fg") {
        return Err("Simplify output must be a .fg file".into());
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let dir = fs::canonicalize(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    Ok(dir.join(path.file_name().ok_or("Missing document filename")?))
}

fn report(model: &simplify::ResultModel, source: &Source, document: Option<&Path>) -> Json {
    let changes = model
        .changes
        .iter()
        .map(|c| {
            Json::obj(vec![
                ("part", (&*c.part).into()),
                ("action", c.action.into()),
                (
                    "faces",
                    Json::Arr(
                        c.faces
                            .iter()
                            .map(|n| Json::Str(format!("{:016x}", n.0)))
                            .collect(),
                    ),
                ),
                ("size_mm", c.size.map_or(Json::Null, Json::Num)),
                ("volume_mm3", c.volume.map_or(Json::Null, Json::Num)),
                ("why", c.why.as_deref().map_or(Json::Null, Json::from)),
            ])
        })
        .collect();
    Json::obj(vec![
        ("ok", true.into()),
        ("revision", format!("{:032x}", source.revision).into()),
        (
            "faces",
            model
                .parts
                .iter()
                .map(|(_, body)| body.face_ids().count())
                .sum::<usize>()
                .into(),
        ),
        ("changes", Json::Arr(changes)),
        (
            "document",
            document.map_or(Json::Null, |p| Json::Str(p.display().to_string())),
        ),
    ])
}

fn save(
    path: &Path,
    recipe: &mut Recipe,
    model: &simplify::ResultModel,
    source: &Source,
    old: Option<&[u8]>,
) -> Result<(), String> {
    recipe.assets.clear();
    for (name, body) in &model.parts {
        let asset = save_asset(path, body)?;
        recipe.assets.push((name.clone(), asset));
    }
    let text = recipe.text()?;
    if !source.current() {
        return Err("Source changed during Simplify. Refresh again with the new revision".into());
    }
    publish(path, text.as_bytes(), old)
}

fn save_asset(path: &Path, body: &forge_topo::Body) -> Result<String, String> {
    let step = forge_step::export(body, &forge_step::Options::default()).map_err(|e| e.to_string())?;
    let limits = forge_step::Limits {
        max_bytes: crate::media::MAX_ASSET_BYTES as usize,
        ..Default::default()
    };
    let read = forge_step::import(step.text.as_bytes(), &limits).map_err(|e| e.to_string())?;
    if !read.refusals.is_empty()
        || read.solids.len() != step.solids
        || read.solids.iter().any(|s| !forge_topo::check(&s.body).is_empty())
    {
        return Err("The simplified snapshot did not reopen as valid solids".into());
    }
    let asset_name = format!("simplified-{:032x}.step", hash128(step.text.as_bytes()));
    let asset = path.with_file_name(&asset_name);
    let bytes = step.text.as_bytes();
    match fs::symlink_metadata(&asset) {
        Ok(m) if m.is_file() && fs::read(&asset).is_ok_and(|saved| saved == bytes) => {}
        Ok(_) => return Err(format!("{}: snapshot name is occupied", asset.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            if let Err(e) = publish(&asset, bytes, None)
                && !(fs::symlink_metadata(&asset).is_ok_and(|m| m.is_file())
                    && fs::read(&asset).is_ok_and(|saved| saved == bytes))
            {
                return Err(e);
            }
        }
        Err(e) => return Err(format!("{}: {e}", asset.display())),
    }
    Ok(asset_name)
}

fn under_root(path: PathBuf, root: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(root) = root {
        let git = path.strip_prefix(root).ok().map(|relative| {
            relative
                .components()
                .any(|c| c.as_os_str().to_string_lossy().eq_ignore_ascii_case(".git"))
        });
        if git != Some(false) {
            return Err("Simplify path must be under the project root and outside .git".into());
        }
    }
    Ok(path)
}

/// A source as the document records it: the file, canonical and under the root, and the
/// configuration it is built as kept after it (`plate.fg#large`).
fn source_file(named: &Path, root: Option<&Path>) -> Result<PathBuf, String> {
    let (file, state) = simplify::split_state(named);
    let canonical = under_root(
        fs::canonicalize(&file).map_err(|e| format!("{}: {e}", file.display()))?,
        root,
    )?;
    Ok(match state {
        Some(row) => {
            let name = canonical
                .file_name()
                .ok_or("Source needs a file name")?
                .to_string_lossy();
            canonical.with_file_name(format!("{name}#{row}"))
        }
        None => canonical,
    })
}

/// Load a source and simplify it by these rules, as `simplify preview` does.
pub fn preview(
    source: &Path,
    rules: &Rules,
    root: Option<&Path>,
) -> Result<(Source, simplify::ResultModel), String> {
    let source_path = source_file(source, root)?;
    let source = simplify::load(&source_path, root)?;
    let model = simplify::build(&source, rules)?;
    Ok((source, model))
}

/// `simplify preview`'s report: what each rule did, by part and face.
pub fn preview_report(source: &Source, model: &simplify::ResultModel) -> Json {
    report(model, source, None)
}

/// A new derived document at `out` (a `.fg` that must not exist yet) and its snapshots, as
/// `simplify create` writes them. Returns the report and the document's absolute path.
pub fn create(
    source: &Path,
    rules: Rules,
    out: &Path,
    root: Option<&Path>,
) -> Result<(Json, PathBuf), String> {
    let source_path = source_file(source, root)?;
    let source = simplify::load(&source_path, root)?;
    let model = simplify::build(&source, &rules)?;
    create_from(&source_path, &source, &model, rules, out, root)
}

fn create_from(
    source_path: &Path,
    source: &Source,
    model: &simplify::ResultModel,
    rules: Rules,
    out: &Path,
    root: Option<&Path>,
) -> Result<(Json, PathBuf), String> {
    let path = under_root(output_path(out)?, root)?;
    if fs::symlink_metadata(&path).is_ok() {
        return Err(format!("{} already exists", path.display()));
    }
    let mut recipe = Recipe {
        source: relative(path.parent().expect("absolute document path"), source_path),
        revision: source.revision,
        assets: Vec::new(),
        rules,
        paused: false,
    };
    save(&path, &mut recipe, model, source, None)?;
    Ok((report(model, source, Some(&path)), path))
}

/// What a derived document's link can be asked.
#[derive(Clone, Debug, PartialEq)]
pub enum Relink {
    /// Simplify the source again: by the saved rules, or by these, which replace them.
    Refresh(Option<Box<Rules>>),
    Pause,
    Resume,
    /// Break the link: the document keeps its snapshot imports and loses its recipe.
    Detach,
}

/// A derived document's link refreshed, paused, resumed or broken, as `simplify refresh|pause|
/// resume|detach` does it.
pub fn relink(path: &Path, how: Relink, root: Option<&Path>) -> Result<(Json, String), String> {
    relink_named(&path.display().to_string(), how, root)
}

/// A derived document's recipe, as the app shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Linked {
    /// The source, relative to the document's folder, as recorded.
    pub source: PathBuf,
    pub revision: u128,
    pub paused: bool,
    pub rules: Rules,
}

/// The recipe of a document's text: None if it is not a linked Simplify document, an error if
/// it claims to be one and is not as written (it was edited by hand).
pub fn linked(text: &str) -> Option<Result<Linked, String>> {
    if !text.starts_with(HEADER) {
        return None;
    }
    Some(Recipe::read(text).map(|r| Linked {
        source: r.source,
        revision: r.revision,
        paused: r.paused,
        rules: r.rules,
    }))
}

/// The source of the derived document at `path`, absolute, and whether it changed since the
/// snapshot was made (its revision, with every file it reads).
pub fn source_changed(path: &Path, root: Option<&Path>) -> Result<(PathBuf, bool), String> {
    let path = under_root(output_path(path)?, root)?;
    let text = String::from_utf8(
        deps::read_plain(&path, MAX_DOC as u64).map_err(|e| format!("{}: {e:?}", path.display()))?,
    )
    .map_err(|e| format!("{}: {e}", path.display()))?;
    let recipe = Recipe::read(&text)?;
    let source_path = path
        .parent()
        .expect("absolute document path")
        .join(&recipe.source);
    let source_path = source_file(&source_path, root).map_err(|e| format!("Source: {e}"))?;
    let source = simplify::load(&source_path, root)?;
    Ok((source_path, source.revision != recipe.revision))
}

const MAX_DOC: usize = 4 * 1024 * 1024;

pub fn operation(argv: &[String], root: Option<&Path>) -> Result<(Json, String), String> {
    let [action, input, rest @ ..] = argv else {
        return Err(
            "Use simplify preview|create SOURCE or simplify refresh|pause|resume|detach DERIVED.fg".into(),
        );
    };
    let args = args(rest)?;
    if action == "preview" || action == "create" {
        if args.replace_rules
            || (action == "preview" && args.out.is_some())
            || (action == "create" && args.faces)
        {
            return Err("Unexpected option for this command".into());
        }
        let named = match &args.state {
            Some(row) => PathBuf::from(format!("{input}#{row}")),
            None => PathBuf::from(input),
        };
        let source_path = source_file(&named, root)?;
        let source = simplify::load(&source_path, root)?;
        let model = simplify::build(&source, &args.rules)?;
        if action == "preview" {
            let mut j = report(&model, &source, None);
            if args.faces
                && let Json::Obj(fields) = &mut j
            {
                simplify::names_fit(source.faces().map(|(part, ..)| part))?;
                fields.push((
                    "source_faces".into(),
                    Json::Arr(
                        source
                            .faces()
                            .map(|(part, name, surface)| {
                                let at = source.face_point(part, name).map_or(Json::Null, |p| {
                                    Json::Arr(vec![Json::Num(p.x), Json::Num(p.y), Json::Num(p.z)])
                                });
                                Json::obj(vec![
                                    ("part", part.into()),
                                    ("face", format!("{:016x}", name.0).into()),
                                    ("surface", surface.into()),
                                    ("at", at),
                                ])
                            })
                            .collect(),
                    ),
                ));
            }
            return Ok((j.clone(), j.to_string()));
        }
        let out = args.out.ok_or("Create needs -o DERIVED.fg")?;
        let (report, path) = create_from(&source_path, &source, &model, args.rules, &out, root)?;
        return Ok((report, format!("Created {}", path.display())));
    }
    if !matches!(action.as_str(), "refresh" | "pause" | "resume" | "detach")
        || args.out.is_some()
        || args.faces
        || args.state.is_some()
    {
        return Err("Expected refresh, pause, resume or detach with a derived .fg document".into());
    }
    if (args.rules != Rules::default() && !args.replace_rules) || (args.replace_rules && action != "refresh")
    {
        return Err("Use refresh --replace-rules to replace the saved rules".into());
    }
    let how = match action.as_str() {
        "refresh" => Relink::Refresh(args.replace_rules.then(|| Box::new(args.rules))),
        "pause" => Relink::Pause,
        "resume" => Relink::Resume,
        _ => Relink::Detach,
    };
    relink_named(input, how, root)
}

fn relink_named(input: &str, how: Relink, root: Option<&Path>) -> Result<(Json, String), String> {
    let path = under_root(output_path(Path::new(input))?, root)?;
    if fs::symlink_metadata(&path)
        .map_err(|e| format!("{input}: {e}"))?
        .file_type()
        .is_symlink()
    {
        return Err("Select the actual derived file rather than a symbolic link".into());
    }
    let mut lock = fs::File::open(&path).map_err(|e| format!("{input}: {e}"))?;
    lock.try_lock()
        .map_err(|e| format!("{input}: could not lock the derived document: {e}"))?;
    let mut old = String::new();
    (&mut lock)
        .take(MAX_DOC as u64 + 1)
        .read_to_string(&mut old)
        .map_err(|e| format!("{input}: {e}"))?;
    if old.len() > MAX_DOC {
        return Err("Simplify document is too large".into());
    }
    let mut recipe = Recipe::read(&old)?;
    let replace = match how {
        Relink::Refresh(replace) => replace,
        how => {
            let action = match how {
                Relink::Pause => "pause",
                Relink::Resume => "resume",
                _ => "detach",
            };
            recipe.paused = how == Relink::Pause;
            let text = if how == Relink::Detach {
                recipe.part_text()
            } else {
                recipe.text()?
            };
            publish(&path, text.as_bytes(), Some(old.as_bytes()))?;
            let line = format!("{action}: {}", path.display());
            return Ok((
                Json::obj(vec![
                    ("ok", true.into()),
                    ("document", path.display().to_string().into()),
                ]),
                line,
            ));
        }
    };
    if recipe.paused {
        return Err("The source link is paused".into());
    }
    let source_path = path
        .parent()
        .expect("absolute document path")
        .join(&recipe.source);
    let source_path = source_file(&source_path, root).map_err(|e| format!("Source: {e}"))?;
    if simplify::split_state(&source_path).0 == path {
        return Err("A derived document cannot be its own source".into());
    }
    let source = simplify::load(&source_path, root)?;
    if let Some(rules) = replace {
        recipe.rules = *rules;
    } else if source.imported && recipe.revision != source.revision && recipe.rules.uses_picks() {
        return Err("Imported source changed. Review the new component and face picks before refreshing with --replace-rules".into());
    }
    let model = simplify::build(&source, &recipe.rules)?;
    recipe.revision = source.revision;
    save(&path, &mut recipe, &model, &source, Some(old.as_bytes()))?;
    Ok((
        report(&model, &source, Some(&path)),
        format!("Refreshed {}", path.display()),
    ))
}
