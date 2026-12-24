//! Prepare a derived solid from the source's evaluated geometry. Writing a document or
//! publishing a new revision is the caller's job.
use crate::{Options, deps, drawing::Model, kept};
use forge_math::{Frame, Point2, Point3, Vec3, hash::hash128};
use forge_ops::{Profile, delete_faces, extrude};
use forge_simplify::{
    BlendGroup, Bottom, ChamferGroup, Hole, HoleKind, blends_except, chamfers, details, holes,
    planar_details, through_bores,
};
use forge_topo::{Body, Name, extent::exact_box};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub mod doc;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rules {
    pub hole_diameter: Option<f64>,
    /// Rounds and fillets (and the corner patches between them) of at most this radius.
    pub fillet_radius: Option<f64>,
    /// Chamfers (and the corners between them) of at most this distance.
    pub chamfer_size: Option<f64>,
    /// Blind holes (flat bottom or drill point), counterbored holes and countersunk holes, each
    /// by its largest diameter. Plain through bores are `hole_diameter`'s.
    pub blind_hole_diameter: Option<f64>,
    pub counterbore_diameter: Option<f64>,
    pub countersink_diameter: Option<f64>,
    /// Pockets and bosses with a curved face, edge or support, by the diagonal of their box.
    pub curved_pocket_diagonal: Option<f64>,
    pub curved_boss_diagonal: Option<f64>,
    /// Engraved or embossed text: two or more prismatic details on one face, each at most this.
    pub text_size: Option<f64>,
    /// Components replaced by their bounding cylinder (along the part's x, y or z, whichever is
    /// least).
    pub cylinder_envelopes: BTreeSet<String>,
    /// One solid out of every kept component: their union, touching bodies fused.
    pub merge: bool,
    /// Internal cavities (a part's inner shells) filled.
    pub fill_voids: bool,
    /// Components wholly inside the others (their material and the cavities they close) left out.
    pub remove_internal: bool,
    pub pocket_diagonal: Option<f64>,
    pub boss_diagonal: Option<f64>,
    pub component_diagonal: Option<f64>,
    pub keep: BTreeSet<String>,
    pub exclude: BTreeSet<String>,
    pub envelopes: BTreeSet<String>,
    pub keep_faces: BTreeMap<String, BTreeSet<Name>>,
    pub remove_faces: BTreeMap<String, BTreeSet<Name>>,
}

impl Rules {
    pub fn uses_picks(&self) -> bool {
        !self.keep.is_empty()
            || !self.exclude.is_empty()
            || !self.envelopes.is_empty()
            || !self.cylinder_envelopes.is_empty()
            || !self.keep_faces.is_empty()
            || !self.remove_faces.is_empty()
    }
}

pub struct Source {
    parts: Vec<Part>,
    pub revision: u128,
    pub imported: bool,
    path: PathBuf,
    dependencies: deps::Deps,
    /// The configuration (model state) the source was built as, when one was named.
    pub state: Option<String>,
    /// The occurrences that state hides: left out, as a view would.
    pub hidden: BTreeSet<String>,
    /// The source's configurations (its `configs(..)` rows) and the one its file chooses: what a
    /// state can be picked from. Empty for a source with none, and for an exchange file.
    pub states: Vec<String>,
    pub chosen: Option<String>,
}

impl Source {
    pub fn faces(&self) -> impl Iterator<Item = (&str, Name, &'static str)> + '_ {
        self.parts.iter().flat_map(|part| {
            part.body.face_ids().map(move |id| {
                let face = part.body.face(id);
                (part.id.as_str(), face.name, face.surface.kind())
            })
        })
    }

    /// A point on a face, in the assembly's frame: on its surface, at the middle of its edges'
    /// middles. For a strip or a small detail it lies within the face.
    pub fn face_point(&self, part: &str, name: Name) -> Option<Point3> {
        use forge_geom::{CurveGeom, SurfaceGeom};
        let part = self.parts.iter().find(|p| p.id == part)?;
        let body = &part.body;
        let f = body.face_by_name(name)?;
        let mids: Vec<Point3> = body
            .face(f)
            .loops
            .iter()
            .flat_map(|&l| body.lp(l).coedges())
            .map(|c| {
                let e = body.edge(body.coedge(c).edge);
                e.curve.eval(e.range.mid())
            })
            .collect();
        let n = mids.len().max(1) as f64;
        let c = mids
            .iter()
            .fold(Point3::ORIGIN, |a, p| a + (*p - Point3::ORIGIN) * (1.0 / n));
        let surface = &body.face(f).surface;
        Some(part.frame.point_to_world(surface.eval(surface.project(c))))
    }

    /// Each part (a component of an assembly, else the one "part"): its id, its placement and
    /// its exact box in its own frame (what an envelope is made from, and what the component size
    /// limit measures).
    pub fn parts(&self) -> impl Iterator<Item = (&str, Frame, forge_math::interval::Box3)> + '_ {
        self.parts
            .iter()
            .map(|part| (part.id.as_str(), part.frame, exact_box(&part.body)))
    }

    pub fn current(&self) -> bool {
        dependencies_current(&self.dependencies, &self.path)
    }
}

fn dependencies_current(deps: &deps::Deps, source: &Path) -> bool {
    deps.current_with_limits(|p| {
        if p == source {
            forge_step::Limits::default().max_bytes as u64
        } else {
            deps::LIMIT
        }
    })
}

struct Part {
    id: String,
    body: Arc<Body>,
    frame: Frame,
}

pub struct ResultModel {
    pub parts: Vec<(String, Body)>,
    pub changes: Vec<Change>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    /// Held once for all a part's changes.
    pub part: Arc<str>,
    pub action: &'static str,
    pub faces: Vec<Name>,
    pub size: Option<f64>,
    /// The volume the change added (positive) or took away, measured from the faces it changed.
    pub volume: Option<f64>,
    /// Why a detail within the limits was left in place.
    pub why: Option<String>,
}

/// Load the finished native part or all solved occurrences. For an exchange file, use
/// the reader's occurrence frames instead of concatenating unplaced product bodies.
/// `F.fg#ROW` builds the part as its configuration ROW (a model state: its values, the features
/// its `suppress:` takes out, its `instances:`); the occurrences it hides are left out.
pub fn load(named: &Path, root: Option<&Path>) -> Result<Source, String> {
    let (file, state) = split_state(named);
    let path = file.as_path();
    let bytes = deps::read_plain(path, forge_step::Limits::default().max_bytes as u64)
        .map_err(|e| format!("{}: {e:?}", path.display()))?;
    if state.is_some() && path.extension().is_none_or(|ext| ext != "fg") {
        return Err("A configuration can only be chosen in a .fg source".into());
    }
    if path.extension().is_some_and(|ext| ext == "fg") {
        let file = std::str::from_utf8(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        // built as the row; the file as it is on disk is what is watched
        let chosen;
        let text = match &state {
            Some(row) => {
                chosen = crate::configs::choose(file, row).map_err(|e| format!("{}: {e}", path.display()))?;
                chosen.as_str()
            }
            None => file,
        };
        let options = Options {
            dir: path.parent().map(Path::to_path_buf),
            root: root.map(Path::to_path_buf),
            render: true,
            checks: false,
            overlap: false,
            expects: false,
            meshes: false,
            ..Options::default()
        };
        let (run, dependencies) =
            kept::watched(path, file, || crate::run(text, options, Default::default()).0);
        if !run.ok() {
            return Err(format!("{}: {}", path.display(), crate::report::json(&run, text)));
        }
        let model = Model::of(&run).ok_or("Source did not build a solid")?;
        if run
            .asm
            .as_ref()
            .is_some_and(|a| a.occurrences.len() != model.bodies.len())
        {
            return Err("Some assembly occurrences have no resolved solid".into());
        }
        if !dependencies_current(&dependencies, path) {
            return Err("Source dependencies changed while building".into());
        }
        let parts: Vec<_> = model
            .bodies
            .into_iter()
            .zip(model.paths)
            .map(|((body, frame), path)| Part {
                id: if path.is_empty() { "part".into() } else { path },
                body,
                frame,
            })
            .collect();
        // A native wrapper can still pick topology that came from an exchange file.
        let imported = parts.iter().any(|part| part.body.from_file)
            || dependencies.0.keys().any(|file| {
                file.extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| crate::media::SOLID_KINDS.contains(&ext.to_ascii_lowercase().as_str()))
            });
        let hidden: BTreeSet<String> = run
            .props
            .configs
            .as_ref()
            .filter(|_| state.is_some())
            .map(|t| t.hidden().into_iter().collect())
            .unwrap_or_default();
        // the state is part of what was built: another row is another revision
        let revision = match &state {
            Some(row) => hash128(format!("{:032x}#{row}", dependencies.digest()).as_bytes()),
            None => dependencies.digest(),
        };
        let (states, chosen) = run
            .props
            .configs
            .as_ref()
            .map_or((Vec::new(), None), |t| (t.rows.clone(), Some(t.chosen.clone())));
        return Ok(Source {
            path: path.to_owned(),
            parts,
            revision,
            imported,
            dependencies,
            state,
            hidden,
            states,
            chosen,
        });
    }

    let watch = deps::watch();
    deps::read(path, Some(&bytes));
    let dependencies = watch.done();
    let imported = forge_step::import(&bytes, &forge_step::Limits::default()).map_err(|e| e.to_string())?;
    if let Some(refusal) = imported.refusals.first() {
        return Err(format!(
            "Source is incomplete: entity #{} {}",
            refusal.entity, refusal.why
        ));
    }
    if imported.stats.incomplete_placements {
        return Err("Source assembly contains unresolved placements".into());
    }
    imported.copies_fit()?;
    let parts = if imported.occurrences.is_empty() {
        if imported.stats.assembly > 0 {
            return Err("Source assembly placements could not be resolved".into());
        }
        imported
            .solids
            .into_iter()
            .map(|solid| Part {
                id: format!("#{}", solid.entity),
                body: Arc::new(solid.body),
                frame: Frame::WORLD,
            })
            .collect()
    } else {
        let solids: BTreeMap<_, _> = imported
            .solids
            .into_iter()
            .map(|s| (s.entity, Arc::new(s.body)))
            .collect();
        let referenced: BTreeSet<_> = imported.occurrences.iter().map(|o| o.solid).collect();
        if solids.keys().any(|id| !referenced.contains(id)) {
            return Err("Source contains solids with no resolved occurrence".into());
        }
        let ids = step_part_names(&imported.occurrences);
        imported
            .occurrences
            .into_iter()
            .zip(ids)
            .map(|(occ, id)| {
                let body = solids
                    .get(&occ.solid)
                    .ok_or_else(|| format!("Missing solid #{}", occ.solid))?
                    .clone();
                Ok(Part {
                    id,
                    body,
                    frame: occ.frame,
                })
            })
            .collect::<Result<_, String>>()?
    };
    Ok(Source {
        path: path.to_owned(),
        parts,
        revision: hash128(&bytes),
        imported: true,
        dependencies,
        state: None,
        hidden: BTreeSet::new(),
        states: Vec::new(),
        chosen: None,
    })
}

/// A source path and the configuration it names, `plate.fg#large`: the file and the row.
pub fn split_state(named: &Path) -> (PathBuf, Option<String>) {
    let Some(text) = named.to_str() else {
        return (named.to_owned(), None);
    };
    match crate::configs::source(text) {
        (file, Some(row)) => (PathBuf::from(file), Some(row.to_owned())),
        _ => (named.to_owned(), None),
    }
}

/// Whether occurrence path `id` is `hidden` or inside a hidden occurrence.
fn hidden_by(hidden: &BTreeSet<String>, id: &str) -> Option<String> {
    hidden
        .iter()
        .find(|h| id == h.as_str() || id.strip_prefix(h.as_str()).is_some_and(|r| r.starts_with('/')))
        .cloned()
}

/// The most bytes the part names in a list may come to, written out.
const MAX_NAMES: usize = 64 << 20;

/// Err where a list naming a part on every line (its changes, its faces) comes to too much: asked
/// before it is written.
pub fn names_fit<'a>(mut names: impl Iterator<Item = &'a str>) -> Result<(), String> {
    let total = names.try_fold(0usize, |n, name| {
        n.checked_add(name.len()).filter(|&n| n <= MAX_NAMES)
    });
    match total {
        Some(_) => Ok(()),
        None => Err("Too many lines to list under part names this long".into()),
    }
}

fn step_part_names(occurrences: &[forge_step::Occurrence]) -> Vec<String> {
    let product_paths: Vec<_> = occurrences.iter().map(|occ| occ.path.join("/")).collect();
    let mut counts = BTreeMap::new();
    for path in &product_paths {
        *counts.entry(path.as_str()).or_insert(0) += 1;
    }
    let candidates: Vec<_> = occurrences
        .iter()
        .zip(&product_paths)
        .map(|(occ, path)| {
            if counts[path.as_str()] == 1 {
                path.clone()
            } else {
                occ.instance_path.join("/")
            }
        })
        .collect();
    let mut used: BTreeSet<_> = product_paths.clone().into_iter().collect();
    used.extend(candidates.iter().cloned());
    let mut assigned: BTreeSet<_> = product_paths
        .iter()
        .filter(|path| counts[path.as_str()] == 1)
        .cloned()
        .collect();
    let mut suffixes = BTreeMap::new();
    product_paths
        .iter()
        .zip(candidates)
        .map(|(product, candidate)| {
            if counts[product.as_str()] == 1 || assigned.insert(candidate.clone()) {
                return candidate;
            }
            let suffix = suffixes.entry(candidate.clone()).or_insert(1);
            loop {
                *suffix += 1;
                let name = format!("{candidate} [{suffix}]");
                if used.insert(name.clone()) {
                    return name;
                }
            }
        })
        .collect()
}

fn validate(source: &Source, rules: &Rules) -> Result<(), String> {
    let mut ids = BTreeSet::new();
    for part in &source.parts {
        if !ids.insert(part.id.as_str()) {
            return Err(format!("Ambiguous component name {:?}", part.id));
        }
    }
    for id in rules
        .keep
        .iter()
        .chain(&rules.exclude)
        .chain(&rules.envelopes)
        .chain(&rules.cylinder_envelopes)
        .chain(rules.keep_faces.keys())
        .chain(rules.remove_faces.keys())
    {
        if !ids.contains(id.as_str()) {
            return Err(format!("Component {id:?} is missing in the current source"));
        }
    }
    for limit in [
        rules.hole_diameter,
        rules.fillet_radius,
        rules.chamfer_size,
        rules.blind_hole_diameter,
        rules.counterbore_diameter,
        rules.countersink_diameter,
        rules.curved_pocket_diagonal,
        rules.curved_boss_diagonal,
        rules.text_size,
        rules.pocket_diagonal,
        rules.boss_diagonal,
        rules.component_diagonal,
    ]
    .into_iter()
    .flatten()
    {
        if !limit.is_finite() || limit < 0.0 {
            return Err("Size limits must be finite and nonnegative".into());
        }
    }
    Ok(())
}

fn selected_faces(body: &Body, part: &str, names: Option<&BTreeSet<Name>>) -> Result<BTreeSet<Name>, String> {
    let Some(names) = names else {
        return Ok(BTreeSet::new());
    };
    for &name in names {
        let mut matching = body.face_ids().filter(|&f| body.face(f).name == name);
        if matching.next().is_none() || matching.next().is_some() {
            return Err(format!("{part}: missing or ambiguous face {:016x}", name.0));
        }
    }
    Ok(names.clone())
}

fn checked(body: &Body, part: &str) -> Result<(), String> {
    if body.face_ids().next().is_none() {
        return Err(format!("{part}: simplification produced an empty solid"));
    }
    if let Some(problem) = forge_topo::check(body).first() {
        return Err(format!("{part}: {}", problem.reason()));
    }
    Ok(())
}

pub fn build(source: &Source, rules: &Rules) -> Result<ResultModel, String> {
    validate(source, rules)?;
    let mut result = ResultModel {
        parts: Vec::new(),
        changes: Vec::new(),
    };
    let internal = if rules.remove_internal {
        internal_parts(source)?
    } else {
        BTreeSet::new()
    };
    for part in &source.parts {
        let id = &part.id;
        let part_name: Arc<str> = id.as_str().into();
        let body = &part.body;
        let keep = selected_faces(body, id, rules.keep_faces.get(id))?;
        let mut remove = selected_faces(body, id, rules.remove_faces.get(id))?;
        let bounds = exact_box(body);
        let size = Vec3::new(bounds.x.width(), bounds.y.width(), bounds.z.width());
        let diagonal = size.length();
        let protected = rules.keep.contains(id) || !keep.is_empty();
        let exclude = rules.exclude.contains(id);
        let cylinder = rules.cylinder_envelopes.contains(id);
        let envelope = rules.envelopes.contains(id) || cylinder;
        if (exclude || envelope)
            && (protected
                || !remove.is_empty()
                || (exclude && envelope)
                || (cylinder && rules.envelopes.contains(id)))
        {
            return Err(format!("{id}: conflicting component and face rules"));
        }
        if let Some(by) = hidden_by(&source.hidden, id) {
            result.changes.push(Change {
                part: part_name.clone(),
                action: "exclude",
                faces: vec![],
                size: Some(diagonal),
                volume: None,
                why: Some(format!(
                    "{by} is hidden in configuration {}",
                    source.state.as_deref().unwrap_or_default()
                )),
            });
            continue;
        }
        let small = source.parts.len() > 1 && rules.component_diagonal.is_some_and(|limit| diagonal <= limit);
        if !protected && (exclude || (small && !envelope && remove.is_empty()) || internal.contains(id)) {
            result.changes.push(Change {
                part: part_name.clone(),
                action: if internal.contains(id) && !exclude && !small {
                    "remove internal"
                } else {
                    "exclude"
                },
                faces: vec![],
                size: Some(diagonal),
                volume: None,
                why: None,
            });
            continue;
        }
        let edited = if cylinder {
            let (solid, radius, axis) = cylinder_envelope(body, id)?;
            result.changes.push(Change {
                part: part_name.clone(),
                action: "envelope cylinder",
                faces: vec![],
                size: Some(2.0 * radius),
                volume: None,
                why: Some(format!("along the part's {axis}")),
            });
            Some(solid)
        } else if envelope {
            let plane = Frame::WORLD.with_origin(Point3::new(bounds.x.lo, bounds.y.lo, bounds.z.lo));
            let profile = Profile {
                plane,
                loops: vec![Profile::rectangle(Point2::ORIGIN, size.x, size.y, 0)],
            };
            let solid = extrude(&profile, size.z, Name::NONE.with_str(id).0)
                .map_err(|e| format!("{id}: cannot make envelope: {e:?}"))?;
            result.changes.push(Change {
                part: part_name.clone(),
                action: "envelope",
                faces: vec![],
                size: Some(diagonal),
                volume: None,
                why: None,
            });
            Some(solid)
        } else {
            let mut protect = keep;
            if rules.keep.contains(id) {
                protect.extend(body.face_ids().map(|f| body.face(f).name));
            }
            if !remove.is_disjoint(&protect) {
                return Err(format!("{id}: a protected face was selected for removal"));
            }
            if !remove.is_empty() {
                result.changes.push(Change {
                    part: part_name.clone(),
                    action: "heal",
                    faces: remove.iter().copied().collect(),
                    size: None,
                    volume: None,
                    why: None,
                });
            }
            // blends first: a filleted hole or pocket is recognized once its rounds are gone
            let rounded = match rules.fillet_radius {
                Some(limit) if !rules.keep.contains(id) => {
                    let held: BTreeSet<Name> = protect.union(&remove).copied().collect();
                    remove_blends(body, &part_name, limit, &held, &mut result.changes)?
                }
                _ => None,
            };
            let rounded = match rules.chamfer_size {
                Some(limit) if !rules.keep.contains(id) => {
                    let held: BTreeSet<Name> = protect.union(&remove).copied().collect();
                    let from = rounded.as_ref().unwrap_or(body);
                    remove_chamfers(from, &part_name, limit, &held, &mut result.changes)?.or(rounded)
                }
                _ => rounded,
            };
            let hole_rules = [
                rules.blind_hole_diameter,
                rules.counterbore_diameter,
                rules.countersink_diameter,
            ];
            let rounded = if rules.keep.contains(id) || hole_rules.iter().all(Option::is_none) {
                rounded
            } else {
                let held: BTreeSet<Name> = protect.union(&remove).copied().collect();
                let from = rounded.as_ref().unwrap_or(body);
                remove_holes(from, &part_name, rules, &held, &mut result.changes)?.or(rounded)
            };
            let detail_rules = [
                rules.curved_pocket_diagonal,
                rules.curved_boss_diagonal,
                rules.text_size,
            ];
            let rounded = if rules.keep.contains(id) || detail_rules.iter().all(Option::is_none) {
                rounded
            } else {
                let held: BTreeSet<Name> = protect.union(&remove).copied().collect();
                let from = rounded.as_ref().unwrap_or(body);
                remove_details(from, &part_name, rules, &held, &mut result.changes)?.or(rounded)
            };
            let body = rounded.as_ref().unwrap_or(body);
            if !rules.keep.contains(id)
                && let Some(limit) = rules.hole_diameter
            {
                for bore in through_bores(body) {
                    let held = bore.walls.iter().chain(&bore.ends).any(|n| protect.contains(n));
                    let action = if held || bore.diameter > limit {
                        "keep bore"
                    } else {
                        "fill bore"
                    };
                    if action == "fill bore" {
                        remove.extend(&bore.walls);
                    }
                    result.changes.push(Change {
                        part: part_name.clone(),
                        action,
                        faces: bore.walls,
                        size: Some(bore.diameter),
                        volume: None,
                        why: None,
                    });
                }
            }
            if !rules.keep.contains(id) && (rules.pocket_diagonal.is_some() || rules.boss_diagonal.is_some())
            {
                for detail in planar_details(body) {
                    let (limit, action) = if detail.pocket {
                        (rules.pocket_diagonal, "fill pocket")
                    } else {
                        (rules.boss_diagonal, "remove boss")
                    };
                    if !limit.is_some_and(|limit| detail.diagonal <= limit) {
                        continue;
                    }
                    let held =
                        protect.contains(&detail.support) || detail.faces.iter().any(|n| protect.contains(n));
                    if !held {
                        remove.extend(&detail.faces);
                    }
                    result.changes.push(Change {
                        part: part_name.clone(),
                        action: if held { "keep detail" } else { action },
                        faces: detail.faces,
                        size: Some(detail.diagonal),
                        volume: None,
                        why: None,
                    });
                }
            }
            if remove.is_empty() {
                rounded
            } else {
                let solid = delete_faces(body, &remove.into_iter().collect::<Vec<_>>())
                    .map_err(|e| format!("{id}: cannot heal selected faces: {e:?}"))?;
                let body = &part.body;
                for name in protect {
                    let before = body.face_by_name(name).ok_or("Protected face is missing")?;
                    let after = solid
                        .face_by_name(name)
                        .ok_or_else(|| format!("{id}: protected face {:016x} disappeared", name.0))?;
                    if body.face(before).surface != solid.face(after).surface
                        || forge_agent::facemesh::key(body, before)
                            != forge_agent::facemesh::key(&solid, after)
                    {
                        return Err(format!("{id}: protected face {:016x} changed", name.0));
                    }
                }
                Some(solid)
            }
        };
        let edited = match (rules.fill_voids, edited) {
            (true, edited) => {
                let from = edited.as_ref().unwrap_or(body);
                match fill_voids(from) {
                    Some((filled, faces)) => {
                        result.changes.push(Change {
                            part: part_name.clone(),
                            action: "fill voids",
                            faces,
                            size: None,
                            volume: None,
                            why: None,
                        });
                        Some(filled)
                    }
                    None => edited,
                }
            }
            (false, edited) => edited,
        };
        let shaped = edited.as_ref().unwrap_or(body);
        checked(shaped, id)?;
        result
            .parts
            .push((id.clone(), forge_asm::check::rigid_copy(shaped, &part.frame)));
        // the part's whole change in volume, exactly, where it changed
        let volume = edited.as_ref().and_then(|e| {
            let v = |b: &Body| forge_topo::mass::mass(b).ok().map(|m| m.volume);
            Some(v(e)? - v(body)?)
        });
        result.changes.push(Change {
            part: part_name.clone(),
            action: "include",
            faces: vec![],
            size: Some(diagonal),
            volume,
            why: None,
        });
    }
    if result.parts.is_empty() {
        return Err("The rules excluded every solid".into());
    }
    names_fit(result.changes.iter().map(|c| &*c.part))?;
    if rules.merge && result.parts.len() > 1 {
        // each occurrence's names made its own: one part file placed twice has the same names
        let own = |id: &str, mut b: Body| {
            b.faces.iter_mut().for_each(|f| f.name = f.name.with_str(id));
            b.edges.iter_mut().for_each(|e| e.name = e.name.with_str(id));
            b.vertices.iter_mut().for_each(|v| v.name = v.name.with_str(id));
            b
        };
        let mut parts = std::mem::take(&mut result.parts).into_iter();
        let (first, body) = parts.next().expect("a kept part");
        let mut one = own(&first, body);
        for (id, body) in parts {
            let body = own(&id, body);
            one = forge_bool::boolean(&one, &body, forge_bool::Op::Union, Name::NONE.with_str("merge").0)
                .map_err(|e| format!("{id}: cannot merge: {e:?}"))?;
        }
        checked(&one, "merged")?;
        result.changes.push(Change {
            part: "merged".into(),
            action: "merge",
            faces: vec![],
            size: None,
            volume: None,
            why: None,
        });
        result.parts.push(("merged".into(), one));
    }
    Ok(result)
}

/// Remove every blend group of at most `limit` radius that touches no face in `held`, smallest
/// radius first: a larger blend is a support of the smaller ones on it until they are gone, and
/// the blends are recognized again after each radius. Within one radius, all groups go at once
/// where that heals, else group by group, each refused by name when its gap does not close or
/// the result fails its checks. Returns the healed body, if any group went.
pub fn remove_blends(
    body: &Body,
    id: &Arc<str>,
    limit: f64,
    held: &BTreeSet<Name>,
    changes: &mut Vec<Change>,
) -> Result<Option<Body>, String> {
    let mut current: Option<Body> = None;
    let mut mass: Mass = None;
    let mut refused: BTreeSet<Name> = BTreeSet::new();
    let mut done = f64::NEG_INFINITY;
    // the last failure and how many groups in a row failed with it
    let mut same: Option<(String, usize)> = None;
    loop {
        let from = current.as_ref().unwrap_or(body);
        let open = |g: &BlendGroup| {
            g.radius <= limit
                && g.radius > done
                && !g.faces.iter().chain(&g.supports).any(|n| held.contains(n))
        };
        let Some(level) = blends_except(from, limit, &refused)
            .iter()
            .filter(|g| open(g))
            .map(|g| if g.smallest > done { g.smallest } else { g.radius })
            .reduce(f64::min)
        else {
            break;
        };
        let todo: Vec<BlendGroup> = blends_except(from, level, &refused)
            .into_iter()
            .filter(|g| g.radius <= level && open(g))
            .collect();
        done = level;
        let all: Vec<Name> = todo.iter().flat_map(|g| g.faces.iter().copied()).collect();
        if mass.is_none() {
            mass = forge_topo::mass::mass(from).ok();
        }
        let mut tried = mass.clone();
        let stuck = same.as_ref().is_some_and(|(_, n)| *n >= 3);
        if !stuck
            && let Ok(healed) = forge_ops::delete_blends(from, &all)
            && let Ok(volumes) = verify_each(from, &healed, &faces_of(&todo), &mut tried)
        {
            for (group, volume) in todo.into_iter().zip(volumes) {
                changes.push(removed(id, group, volume));
            }
            current = Some(healed);
            mass = tried;
            continue;
        }
        for group in todo {
            let from = current.as_ref().unwrap_or(body);
            // the same failure, word for word, for groups apart: it is the body's, not theirs
            if let Some((why, n)) = &same
                && *n >= 3
            {
                refused.extend(&group.faces);
                changes.push(Change {
                    part: id.clone(),
                    action: "refuse fillet",
                    faces: group.faces,
                    size: Some(group.radius),
                    volume: None,
                    why: Some(format!("not tried: {n} groups before it failed alike: {why}")),
                });
                continue;
            }
            let healed = forge_ops::delete_blends(from, &group.faces)
                .map_err(|e| format!("{e:?}"))
                .and_then(|healed| {
                    let mut tried = mass.clone();
                    let volume = verify_each(from, &healed, &[group.faces.as_slice()], &mut tried)?;
                    Ok((healed, volume[0], tried))
                });
            match healed {
                Ok((healed, volume, after)) => {
                    same = None;
                    changes.push(removed(id, group, volume));
                    current = Some(healed);
                    mass = after;
                }
                Err(why) => {
                    same = match same.take() {
                        Some((last, n)) if last == why => Some((last, n + 1)),
                        _ => Some((why.clone(), 1)),
                    };
                    refused.extend(&group.faces);
                    changes.push(Change {
                        part: id.clone(),
                        action: "refuse fillet",
                        faces: group.faces,
                        size: Some(group.radius),
                        volume: None,
                        why: Some(why),
                    });
                }
            }
        }
    }
    // what is left: larger blends, and blends on kept or picked faces
    let from = current.as_ref().unwrap_or(body);
    for group in blends_except(from, limit, &refused) {
        let touches = group
            .faces
            .iter()
            .chain(&group.supports)
            .any(|n| held.contains(n));
        if group.radius > limit || touches {
            changes.push(Change {
                part: id.clone(),
                action: "keep fillet",
                faces: group.faces,
                size: Some(group.radius),
                volume: None,
                why: touches.then(|| "a kept or picked face is part of it".into()),
            });
        }
    }
    Ok(current)
}

/// Remove every chamfer group of at most `limit` that touches no face in `held`: all at once
/// where that heals, else group by group, each refused by name when its gap does not close, the
/// result fails its checks, or material goes the wrong way (a chamfer on a convex edge gives
/// material back). Returns the healed body, if any group went.
pub fn remove_chamfers(
    body: &Body,
    id: &Arc<str>,
    limit: f64,
    held: &BTreeSet<Name>,
    changes: &mut Vec<Change>,
) -> Result<Option<Body>, String> {
    let mut todo: Vec<ChamferGroup> = Vec::new();
    for group in chamfers(body, limit, &BTreeSet::new()) {
        let touches = group
            .faces
            .iter()
            .chain(group.strips.iter().flat_map(|(_, s)| s))
            .any(|n| held.contains(n));
        if touches {
            changes.push(Change {
                part: id.clone(),
                action: "keep chamfer",
                faces: group.faces,
                size: Some(group.size),
                volume: None,
                why: Some("a kept or picked face is part of it".into()),
            });
        } else {
            todo.push(group);
        }
    }
    if todo.is_empty() {
        return Ok(None);
    }
    let heal =
        |from: &Body, groups: &[ChamferGroup], mass: &mut Mass| -> Result<(Body, Vec<Option<f64>>), String> {
            let faces: Vec<Name> = groups.iter().flat_map(|g| g.faces.iter().copied()).collect();
            let strips: Vec<(Name, [Name; 2])> =
                groups.iter().flat_map(|g| g.strips.iter().copied()).collect();
            let healed = forge_ops::delete_strips(from, &faces, &strips).map_err(|e| format!("{e:?}"))?;
            let details: Vec<&[Name]> = groups.iter().map(|g| g.faces.as_slice()).collect();
            let volumes = verify_each(from, &healed, &details, mass)?;
            for (g, v) in groups.iter().zip(&volumes) {
                if v.is_some_and(|v| (v > 0.0) != g.convex) {
                    return Err(format!("material went the wrong way: {v:?} mm3"));
                }
            }
            Ok((healed, volumes))
        };
    let mut mass: Mass = forge_topo::mass::mass(body).ok();
    let mut tried = mass.clone();
    if let Ok((healed, volumes)) = heal(body, &todo, &mut tried) {
        for (group, volume) in todo.into_iter().zip(volumes) {
            changes.push(chamfer_change(id, "remove chamfer", group, volume, None));
        }
        return Ok(Some(healed));
    }
    let mut current: Option<Body> = None;
    let mut same: Option<(String, usize)> = None;
    for group in todo {
        if let Some((why, n)) = &same
            && *n >= 3
        {
            let why = format!("not tried: {n} groups before it failed alike: {why}");
            changes.push(chamfer_change(id, "refuse chamfer", group, None, Some(why)));
            continue;
        }
        let from = current.as_ref().unwrap_or(body);
        let mut tried = mass.clone();
        match heal(from, std::slice::from_ref(&group), &mut tried) {
            Ok((healed, volumes)) => {
                same = None;
                changes.push(chamfer_change(id, "remove chamfer", group, volumes[0], None));
                current = Some(healed);
                mass = tried;
            }
            Err(why) => {
                same = match same.take() {
                    Some((last, n)) if last == why => Some((last, n + 1)),
                    _ => Some((why.clone(), 1)),
                };
                changes.push(chamfer_change(id, "refuse chamfer", group, None, Some(why)));
            }
        }
    }
    Ok(current)
}

/// The rule a hole falls under, and its action: None for a plain through bore (`hole_diameter`'s).
fn hole_rule(rules: &Rules, hole: &Hole) -> Option<(Option<f64>, &'static str)> {
    match (hole.kind, hole.bottom) {
        (HoleKind::Plain, Bottom::Through) => None,
        (HoleKind::Plain, _) => Some((rules.blind_hole_diameter, "fill blind hole")),
        (HoleKind::Counterbore, _) => Some((rules.counterbore_diameter, "fill counterbore")),
        (HoleKind::Countersink, _) => Some((rules.countersink_diameter, "fill countersink")),
    }
}

/// A detail to take away with `delete_faces`: its faces, what doing so is called, its size, and
/// whether it must add material (a filled hole or pocket) or take it away (a boss).
struct Removal {
    faces: Vec<Name>,
    action: &'static str,
    size: f64,
    adds: bool,
}

/// Take away details with `delete_faces`: all at once where that heals, else each half on its
/// own (so one that will not go costs a few tries, not one per detail), each refused (`refuse`)
/// by name when its gap does not close, the result fails its checks, or the material goes the
/// wrong way. Returns the healed body, if any went.
fn remove_each(
    body: &Body,
    id: &Arc<str>,
    todo: Vec<Removal>,
    refuse: &'static str,
    changes: &mut Vec<Change>,
) -> Result<Option<Body>, String> {
    if todo.is_empty() {
        return Ok(None);
    }
    let heal =
        |from: &Body, items: &[Removal], mass: &mut Mass| -> Result<(Body, Vec<Option<f64>>), String> {
            let faces: Vec<Name> = items.iter().flat_map(|r| r.faces.iter().copied()).collect();
            let healed =
                forge_ops::delete_faces_keeping_tolerances(from, &faces).map_err(|e| format!("{e:?}"))?;
            let details: Vec<&[Name]> = items.iter().map(|r| r.faces.as_slice()).collect();
            let volumes = verify_each(from, &healed, &details, mass)?;
            for (r, v) in items.iter().zip(&volumes) {
                if v.is_some_and(|v| (v > 0.0) != r.adds) {
                    return Err(format!("material went the wrong way: {v:?} mm3"));
                }
            }
            Ok((healed, volumes))
        };
    let change = |r: Removal, action: &'static str, volume: Option<f64>, why: Option<String>| Change {
        part: id.clone(),
        action,
        faces: r.faces,
        size: Some(r.size),
        volume,
        why,
    };
    // all at once; where that fails, each half on its own, down to the one that will not go
    let mut mass: Mass = forge_topo::mass::mass(body).ok();
    let mut current: Option<Body> = None;
    let mut stack: Vec<Vec<Removal>> = vec![todo];
    while let Some(batch) = stack.pop() {
        let from = current.as_ref().unwrap_or(body);
        let mut tried = mass.clone();
        match heal(from, &batch, &mut tried) {
            Ok((healed, volumes)) => {
                for (r, volume) in batch.into_iter().zip(volumes) {
                    let action = r.action;
                    changes.push(change(r, action, volume, None));
                }
                current = Some(healed);
                mass = tried;
            }
            Err(why) if batch.len() == 1 => {
                let r = batch.into_iter().next().expect("one");
                changes.push(change(r, refuse, None, Some(why)));
            }
            Err(_) => {
                let mut first = batch;
                let second = first.split_off(first.len() / 2);
                // the first half first: pushed last
                stack.push(second);
                stack.push(first);
            }
        }
    }
    Ok(current)
}

fn kept(id: &Arc<str>, action: &'static str, faces: Vec<Name>, size: f64) -> Change {
    Change {
        part: id.clone(),
        action,
        faces,
        size: Some(size),
        volume: None,
        why: Some("a kept or picked face is part of it".into()),
    }
}

/// Fill the blind, counterbored and countersunk holes the rules reach, each a whole feature.
pub fn remove_holes(
    body: &Body,
    id: &Arc<str>,
    rules: &Rules,
    held: &BTreeSet<Name>,
    changes: &mut Vec<Change>,
) -> Result<Option<Body>, String> {
    let mut todo = Vec::new();
    for hole in holes(body) {
        let Some((Some(limit), action)) = hole_rule(rules, &hole) else {
            continue;
        };
        if hole.diameter > limit {
            continue;
        }
        if hole.faces.iter().chain(&hole.rims).any(|n| held.contains(n)) {
            changes.push(kept(id, "keep hole", hole.faces, hole.diameter));
        } else {
            todo.push(Removal {
                faces: hole.faces,
                action,
                size: hole.diameter,
                adds: true,
            });
        }
    }
    remove_each(body, id, todo, "refuse hole", changes)
}

/// Take away the pockets and bosses of any shape the curved rules reach (those with a curved
/// face, edge or support; flat ones are `pocket_diagonal`'s and `boss_diagonal`'s), and the
/// letters of engraved or embossed text: two or more prismatic details of at most `text_size` on
/// one face. A hole the hole rules recognize is never a pocket here.
pub fn remove_details(
    body: &Body,
    id: &Arc<str>,
    rules: &Rules,
    held: &BTreeSet<Name>,
    changes: &mut Vec<Change>,
) -> Result<Option<Body>, String> {
    let hole_faces: BTreeSet<Name> = holes(body).into_iter().flat_map(|h| h.faces).collect();
    let found: Vec<_> = details(body, body.faces.len() / 2)
        .into_iter()
        .filter(|d| d.faces.iter().all(|n| !hole_faces.contains(n)))
        .collect();
    // letters: prismatic details within the text size, two or more on one face
    let mut letters: BTreeMap<Name, usize> = BTreeMap::new();
    if let Some(limit) = rules.text_size {
        for d in found.iter().filter(|d| d.prismatic && d.diagonal <= limit) {
            *letters.entry(d.support).or_default() += 1;
        }
    }
    let mut chosen: Vec<(forge_simplify::Detail, &'static str)> = Vec::new();
    for d in found {
        let text = rules.text_size.is_some_and(|l| d.prismatic && d.diagonal <= l)
            && letters.get(&d.support).is_some_and(|&n| n >= 2);
        let curved = if d.pocket {
            rules.curved_pocket_diagonal
        } else {
            rules.curved_boss_diagonal
        };
        let action = if text {
            "remove text"
        } else if !d.planar && curved.is_some_and(|l| d.diagonal <= l) {
            if d.pocket { "fill pocket" } else { "remove boss" }
        } else {
            continue;
        };
        chosen.push((d, action));
    }
    // a detail inside another goes with it
    let all: Vec<BTreeSet<Name>> = chosen
        .iter()
        .map(|(d, _)| d.faces.iter().copied().collect())
        .collect();
    let mut todo = Vec::new();
    for (k, (d, action)) in chosen.into_iter().enumerate() {
        let inside = all
            .iter()
            .enumerate()
            .any(|(j, other)| j != k && other.len() > all[k].len() && all[k].is_subset(other));
        if inside {
            continue;
        }
        if held.contains(&d.support) || d.faces.iter().any(|n| held.contains(n)) {
            changes.push(kept(id, "keep detail", d.faces, d.diagonal));
            continue;
        }
        todo.push(Removal {
            faces: d.faces,
            action,
            size: d.diagonal,
            adds: d.pocket,
        });
    }
    remove_each(body, id, todo, "refuse detail", changes)
}

fn chamfer_change(
    id: &Arc<str>,
    action: &'static str,
    group: ChamferGroup,
    volume: Option<f64>,
    why: Option<String>,
) -> Change {
    Change {
        part: id.clone(),
        action,
        faces: group.faces,
        size: Some(group.size),
        volume,
        why,
    }
}

fn faces_of(groups: &[BlendGroup]) -> Vec<&[Name]> {
    groups.iter().map(|g| g.faces.as_slice()).collect()
}

fn removed(id: &Arc<str>, group: BlendGroup, volume: Option<f64>) -> Change {
    Change {
        part: id.clone(),
        action: "remove fillet",
        faces: group.faces,
        size: Some(group.radius),
        volume,
        why: None,
    }
}

/// The mass properties of the body a removal starts from, when known: the last removal's result.
pub(crate) type Mass = Option<forge_topo::mass::MassProps>;

/// The faces of `body` a removal of `faces` may change: those faces and every face sharing an
/// edge with them.
fn region(body: &Body, faces: &[Name]) -> BTreeSet<Name> {
    let mut out: BTreeSet<Name> = faces.iter().copied().collect();
    for &name in faces {
        let Some(f) = body.face_by_name(name) else {
            continue;
        };
        for &l in &body.face(f).loops {
            for c in body.lp(l).coedges() {
                for &d in &body.edge(body.coedge(c).edge).coedges {
                    out.insert(body.face(body.coedge_face(d)).name);
                }
            }
        }
    }
    out
}

/// Check a removal: `after` is a valid solid without the removed faces; every face outside the
/// removed details' regions is exactly as it was and every kept face keeps its surface; and the
/// volume changed by exactly what the regions' own faces account for. Returns each detail's
/// volume change (positive where material was added), where details share no face.
pub(crate) fn verify_each(
    before: &Body,
    after: &Body,
    details: &[&[Name]],
    mass: &mut Mass,
) -> Result<Vec<Option<f64>>, String> {
    if after.face_ids().next().is_none() {
        return Err("the result is empty".into());
    }
    if let Some(problem) = forge_topo::check(after).first() {
        return Err(problem.reason());
    }
    let regions: Vec<BTreeSet<Name>> = details.iter().map(|d| region(before, d)).collect();
    let gone: BTreeSet<Name> = details.iter().flat_map(|d| d.iter().copied()).collect();
    let near: BTreeSet<Name> = regions.iter().flatten().copied().collect();
    for f in before.face_ids() {
        let name = before.face(f).name;
        let Some(g) = after.face_by_name(name) else {
            if gone.contains(&name) {
                continue;
            }
            return Err(format!("face {:016x} disappeared", name.0));
        };
        if gone.contains(&name) {
            return Err(format!("face {:016x} is still there", name.0));
        }
        if before.face(f).surface != after.face(g).surface
            || before.face(f).same_sense != after.face(g).same_sense
        {
            return Err(format!("face {:016x} changed its surface", name.0));
        }
        if !near.contains(&name)
            && forge_agent::facemesh::key(before, f) != forge_agent::facemesh::key(after, g)
        {
            return Err(format!("face {:016x} moved", name.0));
        }
    }
    if after.face_ids().count() + gone.len() != before.face_ids().count() {
        return Err("the removal made new faces".into());
    }
    let total = |b: &Body| forge_topo::mass::mass(b).map_err(|e| e.to_string());
    let m0 = match mass.take() {
        Some(m) => m,
        None => total(before)?,
    };
    let m1 = total(after)?;
    let bounds = exact_box(before);
    let about = Point3::new(bounds.x.mid(), bounds.y.mid(), bounds.z.mid());
    let size = Vec3::new(bounds.x.width(), bounds.y.width(), bounds.z.width()).length();
    let flux = |b: &Body, region: &BTreeSet<Name>| -> Result<(f64, f64), String> {
        let ids: Vec<forge_topo::FaceId> = region.iter().filter_map(|&n| b.face_by_name(n)).collect();
        forge_topo::mass::faces_volume(b, &ids, about, size).map_err(|e| e.to_string())
    };
    let change = |region: &BTreeSet<Name>| -> Result<(f64, f64), String> {
        let ((v0, e0), (v1, e1)) = (flux(before, region)?, flux(after, region)?);
        Ok((v1 - v0, e0 + e1))
    };
    let (sum, err) = change(&near)?;
    let total = m1.volume - m0.volume;
    if (total - sum).abs() > err + m0.err[0] + m1.err[0] + 1e-9 * m0.volume.abs() {
        return Err(format!(
            "the volume changed by {total}, but the removed details account for {sum}"
        ));
    }
    // regions that share a face cannot be told apart: only their sum is known
    let disjoint = regions
        .iter()
        .enumerate()
        .all(|(i, a)| regions[i + 1..].iter().all(|b| a.is_disjoint(b)));
    let mut volumes = Vec::new();
    for region in &regions {
        volumes.push(if disjoint { Some(change(region)?.0) } else { None });
    }
    *mass = Some(m1);
    Ok(volumes)
}

/// A part's bounding cylinder along its own x, y or z, whichever holds it in the least volume:
/// the smallest circle round its mesh's points seen along that axis, grown by the mesh's chord
/// bound so that it holds the part itself, and its exact extent along the axis.
fn cylinder_envelope(body: &Body, id: &str) -> Result<(Body, f64, char), String> {
    let quality = forge_mesh::tessellate::Quality::default();
    let mesh = forge_mesh::tessellate::tessellate(body, &quality)
        .map_err(|e| format!("{id}: cannot mesh: {e:?}"))?;
    let bounds = exact_box(body);
    let mut best: Option<(f64, Frame, Point2, f64, f64, char)> = None;
    for (axis, z) in [('x', Vec3::X), ('y', Vec3::Y), ('z', Vec3::Z)] {
        let (lo, hi) = match axis {
            'x' => (bounds.x.lo, bounds.x.hi),
            'y' => (bounds.y.lo, bounds.y.hi),
            _ => (bounds.z.lo, bounds.z.hi),
        };
        let z = z.normalize().expect("unit axis");
        let frame = Frame::from_z(Point3::ORIGIN, z).with_origin(Point3::ORIGIN);
        let points: Vec<Point2> = mesh
            .positions
            .iter()
            .map(|&p| {
                let q = frame.point_to_local(p);
                Point2::new(q.x, q.y)
            })
            .collect();
        let (c, r) = enclosing_circle(&points);
        let r = points.iter().map(|p| p.distance(c)).fold(r, f64::max) + quality.chord;
        let volume = std::f64::consts::PI * r * r * (hi - lo);
        if best.as_ref().is_none_or(|b| volume < b.0) {
            let base = frame.with_origin(frame.point_to_world(Point3::new(0.0, 0.0, 0.0)) + z.get() * lo);
            best = Some((volume, base, c, r, hi - lo, axis));
        }
    }
    let (_, plane, c, r, h, axis) = best.ok_or("no axis")?;
    let profile = Profile {
        plane,
        loops: vec![Profile::circle(c, r, 0)],
    };
    let solid = extrude(&profile, h, Name::NONE.with_str(id).0)
        .map_err(|e| format!("{id}: cannot make envelope: {e:?}"))?;
    Ok((solid, r, axis))
}

/// The smallest circle holding every point (Welzl's, iterative, in a fixed order): its centre and
/// radius.
fn enclosing_circle(points: &[Point2]) -> (Point2, f64) {
    // a fixed shuffle: the expected linear time without randomness
    let mut p: Vec<Point2> = points.to_vec();
    let n = p.len();
    let mut k = 0x9e37_79b9_7f4a_7c15u64;
    for i in (1..n).rev() {
        k ^= k << 13;
        k ^= k >> 7;
        k ^= k << 17;
        p.swap(i, (k % (i as u64 + 1)) as usize);
    }
    let inside = |c: Point2, r: f64, q: Point2| q.distance(c) <= r * (1.0 + 1e-12) + 1e-12;
    let two = |a: Point2, b: Point2| {
        (
            Point2::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0),
            a.distance(b) / 2.0,
        )
    };
    let three = |a: Point2, b: Point2, c: Point2| {
        let (bx, by, cx, cy) = (b.x - a.x, b.y - a.y, c.x - a.x, c.y - a.y);
        let d = 2.0 * (bx * cy - by * cx);
        if d.abs() < 1e-300 {
            // in a line: the widest pair
            let pairs = [two(a, b), two(a, c), two(b, c)];
            return pairs
                .into_iter()
                .fold(pairs[0], |m, x| if x.1 > m.1 { x } else { m });
        }
        let (b2, c2) = (bx * bx + by * by, cx * cx + cy * cy);
        let o = Point2::new(a.x + (cy * b2 - by * c2) / d, a.y + (bx * c2 - cx * b2) / d);
        (o, o.distance(a))
    };
    let Some(&first) = p.first() else {
        return (Point2::ORIGIN, 0.0);
    };
    let (mut c, mut r) = (first, 0.0);
    for i in 1..n {
        if inside(c, r, p[i]) {
            continue;
        }
        (c, r) = (p[i], 0.0);
        for j in 0..i {
            if inside(c, r, p[j]) {
                continue;
            }
            (c, r) = two(p[i], p[j]);
            for q in 0..j {
                if !inside(c, r, p[q]) {
                    (c, r) = three(p[i], p[j], p[q]);
                }
            }
        }
    }
    (c, r)
}

/// The body with its inner shells (cavities: shells bounding negative volume) gone, and the
/// faces that went; None when it has none.
fn fill_voids(body: &Body) -> Option<(Body, Vec<Name>)> {
    let body = body.compact();
    let voids: Vec<forge_topo::ShellId> = (0..body.shells.len() as u32)
        .map(forge_topo::ShellId)
        .filter(|&s| !body.shell(s).faces.is_empty() && forge_topo::mass::shell_volume(&body, s) < 0.0)
        .collect();
    if voids.is_empty() {
        return None;
    }
    let mut out = body.clone();
    let mut faces = Vec::new();
    for s in voids {
        for &f in &body.shell(s).faces {
            faces.push(body.face(f).name);
            out.kill_face(f);
        }
    }
    faces.sort_unstable();
    Some((out.compact(), faces))
}

/// The components wholly inside the others: inside their material or a cavity they close, so
/// nothing of them shows from outside. Each is tested against the union of all the others, their
/// cavities filled: nothing of it may be left when that is taken away.
fn internal_parts(source: &Source) -> Result<BTreeSet<String>, String> {
    let mut out = BTreeSet::new();
    if source.parts.len() < 2 {
        return Ok(out);
    }
    let placed: Vec<Body> = source
        .parts
        .iter()
        .map(|p| forge_asm::check::rigid_copy(&p.body, &p.frame))
        .collect();
    for (k, part) in source.parts.iter().enumerate() {
        let mut others: Option<Body> = None;
        for (j, b) in placed.iter().enumerate() {
            if j == k {
                continue;
            }
            others = Some(match others {
                None => b.clone(),
                Some(u) => match forge_bool::boolean(&u, b, forge_bool::Op::Union, 0) {
                    Ok(u) => u,
                    Err(_) => return Ok(out),
                },
            });
        }
        let Some(others) = others else { continue };
        let others = fill_voids(&others).map_or(others, |(b, _)| b);
        if let Ok(left) = forge_bool::boolean(&placed[k], &others, forge_bool::Op::Subtract, 0)
            && left.face_ids().next().is_none()
        {
            out.insert(part.id.clone());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lists_are_refused_before_they_are_written() {
        let name = "n".repeat(1 << 14);
        let lines = |n: usize| names_fit(std::iter::repeat_n(name.as_str(), n));
        assert!(lines(1 << 12).is_ok() && lines((1 << 12) + 1).is_err());
    }
}
