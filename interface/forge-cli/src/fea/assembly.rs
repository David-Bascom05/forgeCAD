//! Bind structural study roles to the exact body and active joints of one placed occurrence.
use super::{Fields, scalar, string};
use forge_geom::Surface;
use forge_lang::{
    Options,
    asm::{AsmOut, LinkFamily},
    syntax::ExprKind,
};
use forge_math::{Frame, Vec3, tol};
use forge_topo::{Body, FaceId};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    fs,
    path::Path,
    sync::Arc,
};

/// One index per solved assembly; repeated studies share finished geometry by placed body.
pub(super) struct AssemblyIndex<'a> {
    asm: &'a AsmOut,
    pub(super) placed: BTreeMap<&'a str, usize>,
    joints: BTreeMap<(&'a str, &'a str), Option<usize>>,
    finished: BTreeMap<usize, Arc<Body>>,
}

impl<'a> AssemblyIndex<'a> {
    pub(super) fn new(asm: &'a AsmOut) -> Self {
        let placed = asm
            .occurrences
            .iter()
            .enumerate()
            .map(|(i, (name, _, _))| (name.as_str(), i))
            .collect();
        let mut joints = BTreeMap::new();
        for (i, link) in asm
            .links
            .iter()
            .enumerate()
            .filter(|(_, l)| l.family == LinkFamily::Joint)
        {
            joints
                .entry((link.owner.as_str(), link.id.as_str()))
                .and_modify(|v| *v = None)
                .or_insert(Some(i));
        }
        Self {
            asm,
            placed,
            joints,
            finished: BTreeMap::new(),
        }
    }

    fn body(&mut self, occurrence: usize) -> Result<Arc<Body>, String> {
        let part = self.asm.occ_part[occurrence].ok_or("placed body unavailable")?;
        Ok(self
            .finished
            .entry(part)
            .or_insert_with(|| Arc::new(forge_model::finish((*self.asm.parts[part]).clone())))
            .clone())
    }
}

struct Binding {
    joint: String,
    anchor: String,
    peer: String,
}

impl Binding {
    fn read(expr: &ExprKind) -> Result<Self, String> {
        let ExprKind::Tuple(xs) = expr else {
            return Err("binding requires (joint path, occurrence anchor, mating endpoint)".into());
        };
        let [joint, anchor, peer] = xs.as_slice() else {
            return Err("binding requires (joint path, occurrence anchor, mating endpoint)".into());
        };
        Ok(Self {
            joint: string(&joint.kind)?,
            anchor: string(&anchor.kind)?,
            peer: string(&peer.kind)?,
        })
    }

    fn placement<'a>(
        &self,
        index: &AssemblyIndex<'a>,
        occurrence: &str,
    ) -> Result<(&'a str, Frame, Frame), String> {
        let asm = index.asm;
        let key = self.joint.rsplit_once('.').unwrap_or(("", &self.joint));
        let i = index
            .joints
            .get(&key)
            .ok_or_else(|| format!("missing joint {}", self.joint))?
            .ok_or_else(|| format!("ambiguous joint {}", self.joint))?;
        let (link, frames) = (&asm.links[i], &asm.link_at[i]);
        if link.suppressed {
            return Err(format!("suppressed joint {}", self.joint));
        }
        for (i, (end, peer)) in [(&link.a, &link.b), (&link.b, &link.a)].into_iter().enumerate() {
            if end.0 == occurrence && end.1 == self.anchor && format!("{}.{}", peer.0, peer.1) == self.peer {
                for path in [&end.0, &peer.0] {
                    let physical = index
                        .placed
                        .get(path.as_str())
                        .is_some_and(|&i| !asm.occ_body[i].1);
                    if !physical {
                        return Err(format!(
                            "missing or reference occurrence {path} on joint {}",
                            self.joint
                        ));
                    }
                }
                return match (frames[i], frames[1 - i]) {
                    (Some(a), Some(b)) => Ok((&link.kind, a, b)),
                    _ => Err(format!("unplaced endpoint on joint {}", self.joint)),
                };
            }
        }
        Err(format!(
            "joint {} no longer connects {occurrence}.{} to {}",
            self.joint, self.anchor, self.peer
        ))
    }
}

// A coaxiality check on analytic, inward cylindrical faces. Opposite axis directions are valid.
fn bind(
    body: &Body,
    candidates: impl IntoIterator<Item = FaceId>,
    anchor: Frame,
    tolerance: f64,
    label: &str,
) -> Result<(FaceId, f64), String> {
    let mut matched = None;
    let mut nearest = f64::INFINITY;
    for id in candidates {
        let face = body.face(id);
        let Surface::Cylinder(cylinder) = &face.surface else {
            return Err(format!("{label}: selection contains a non-cylindrical face"));
        };
        if face.same_sense {
            return Err(format!("{label}: selection contains an exterior cylinder"));
        }
        let axis = cylinder.frame.z().get();
        if axis.cross(anchor.z().get()).length() > tol::ANGULAR {
            continue;
        }
        let offset = (anchor.origin - cylinder.frame.origin).cross(axis).length();
        nearest = nearest.min(offset);
        if offset <= tolerance && matched.replace((id, offset)).is_some() {
            return Err(format!("{label}: multiple coaxial faces within {tolerance} mm"));
        }
    }
    matched.ok_or_else(|| {
        if nearest.is_finite() {
            format!("{label}: nearest parallel bore axis offset {nearest:.6} mm exceeds {tolerance} mm")
        } else {
            format!("{label}: no bore axis parallel to the anchor")
        }
    })
}

pub(super) struct Inspection {
    assembly: String,
    occurrence: String,
    domain: String,
    rows: BTreeMap<String, String>,
    body: Arc<Body>,
    highlights: Vec<(FaceId, [u8; 3])>,
    tolerance: f64,
}

impl Inspection {
    fn picture(&self) -> Result<forge_agent::render::Picture, String> {
        let mesh = forge_mesh::tessellate(&self.body, &Default::default())
            .map_err(|e| format!("preview tessellation: {e:?}"))?;
        forge_agent::render::picture_highlighted(&self.body, &mesh, "iso", 960, &[], &self.highlights)
    }

    pub(super) fn preview(&self, path: &Path) -> Result<String, String> {
        if path.extension().is_none_or(|s| s != "png") {
            return Err("preview output requires .png extension".into());
        }
        let p = self.picture()?;
        fs::write(path, forge_agent::png::encode(p.w, p.h, &p.palette, &p.px)).map_err(|e| e.to_string())?;
        Ok(format!(
            "{}preview {} (part coordinates): blue supports, orange load\n",
            self.report(),
            path.display()
        ))
    }

    pub(super) fn report(&self) -> String {
        let mut out = format!(
            "assembly {}\noccurrence {}\ndomain {}\n",
            self.assembly, self.occurrence, self.domain
        );
        writeln!(out, "axis tolerance {} mm", self.tolerance).unwrap();
        for (name, row) in &self.rows {
            writeln!(out, "{name} {row}").unwrap();
        }
        out
    }

    pub(super) fn compare(&self, old: &Self) -> Result<String, String> {
        if self.occurrence != old.occurrence || self.domain != old.domain {
            return Err("revision comparison requires the same occurrence and physical body".into());
        }
        let keys: BTreeSet<_> = self.rows.keys().chain(old.rows.keys()).collect();
        let mut out = format!(
            "revision of {} body {} (positions in assembly coordinates)\n",
            self.occurrence, self.domain
        );
        if self.tolerance != old.tolerance {
            writeln!(
                out,
                "axis tolerance changed from {} to {} mm",
                old.tolerance, self.tolerance
            )
            .unwrap();
        }
        for key in keys {
            match (old.rows.get(key), self.rows.get(key)) {
                (Some(a), Some(b)) if a == b => writeln!(out, "unchanged {key}").unwrap(),
                (Some(a), Some(b)) => writeln!(out, "changed {key}\n  before {a}\n  after  {b}").unwrap(),
                (Some(a), None) => writeln!(out, "removed {key} {a}").unwrap(),
                (None, Some(b)) => writeln!(out, "added {key} {b}").unwrap(),
                (None, None) => unreachable!(),
            }
        }
        Ok(out)
    }
}

// Report coordinates at the same precision as offsets, including across rigid transforms.
fn xyz(v: Vec3) -> String {
    let component = |n: f64| if n.abs() < 0.5e-6 { 0. } else { n };
    format!(
        "({:.6}, {:.6}, {:.6})",
        component(v.x),
        component(v.y),
        component(v.z)
    )
}

fn axis_text(frame: Frame) -> String {
    format!(
        "origin mm {}, axis {}",
        xyz(frame.origin.to_vec()),
        xyz(frame.z().get())
    )
}

pub(super) fn evaluate_for_connections(path: &Path, geometry: bool) -> Result<forge_lang::Run, String> {
    let src = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let opts = Options {
        dir: path.parent().map(Path::to_owned),
        render: geometry,
        comp_anchors: geometry,
        meshes: false,
        overlap: false,
        expects: false,
        checks: false,
        ..Default::default()
    };
    Ok(forge_lang::run(&src, opts, Default::default()).0)
}

pub(super) fn inspect(path: &Path, fields: Fields<'_>) -> Result<Inspection, String> {
    let file = string(fields.get("assembly").ok_or("missing assembly")?)?;
    let run = evaluate_for_connections(&path.parent().unwrap_or(Path::new(".")).join(file), true)?;
    if !run.ok() {
        return Err(format!("assembly evaluation: {:?}", run.errors));
    }
    inspect_loaded(
        fields,
        &mut AssemblyIndex::new(run.asm.as_ref().ok_or("expected an assembly")?),
    )
}

/// The exact joints read by a bore study. Invalid or incomplete declarations cannot reuse a result.
pub(super) fn required_joints(fields: &Fields<'_>) -> Option<Vec<String>> {
    let ExprKind::List(supports) = fields.get("supports")? else {
        return None;
    };
    supports
        .iter()
        .map(|s| &s.kind)
        .chain([*fields.get("load")?, *fields.get("carrier_joint")?])
        .map(|expr| Binding::read(expr).ok().map(|b| format!("joint {}", b.joint)))
        .collect()
}

pub(super) fn inspect_loaded(
    mut fields: Fields<'_>,
    index: &mut AssemblyIndex<'_>,
) -> Result<Inspection, String> {
    let mut take = |k: &str| fields.remove(k).ok_or_else(|| format!("missing study field {k}"));
    let file = string(take("assembly")?)?;
    let occurrence = string(take("occurrence")?)?;
    let domain = string(take("domain")?)?;
    let support_bores = string(take("support_bores")?)?;
    let load_bore = string(take("load_bore")?)?;
    let ExprKind::List(xs) = take("supports")? else {
        return Err("supports requires a list of bindings".into());
    };
    let supports = xs
        .iter()
        .map(|x| Binding::read(&x.kind))
        .collect::<Result<Vec<_>, _>>()?;
    let load = Binding::read(take("load")?)?;
    // The actual load carrier can mate to another part (the pin is fastened to the door).
    let carrier_occurrence = string(take("load_carrier")?)?;
    let carrier = Binding::read(take("carrier_joint")?)?;
    let tolerance = scalar(take("axis_tolerance_mm")?)?;
    if let Some(k) = fields.keys().next() {
        return Err(format!("unknown assembly study field {k}"));
    }
    if tolerance <= 0. || supports.is_empty() {
        return Err("expected a positive axis tolerance and at least one support".into());
    }

    let asm = index.asm;
    let i = *index
        .placed
        .get(occurrence.as_str())
        .ok_or_else(|| format!("missing or suppressed occurrence {occurrence}"))?;
    if asm.occ_body[i] != (forge_lang::build::history_id(&domain), false) {
        return Err(format!(
            "occurrence {occurrence} must place physical body {domain}"
        ));
    }
    // Role names belong to the finished part. A named body placed in an assembly can still
    // carry the two construction faces of a circular cut. Finish this body in isolation.
    let finished = index.body(i)?;
    let body = &finished;
    let anchors = asm.occ_anchors[i].as_ref().ok_or("part roles unavailable")?;
    let faces = |role: &str| -> Result<BTreeSet<FaceId>, String> {
        let roles = anchors
            .role_faces
            .get(role)
            .ok_or_else(|| format!("missing bore role {role}"))?;
        let ids: BTreeSet<_> = roles
            .iter()
            .flat_map(|&n| forge_lang::build::role_faces(body, n))
            .collect();
        if ids.is_empty() {
            return Err(format!("empty bore role {role} on {domain}"));
        }
        Ok(ids)
    };
    let support_faces = faces(&support_bores);
    let load_faces = faces(&load_bore);
    let local = asm.occurrences[i].2.inverse();
    let mut rows = BTreeMap::new();
    let mut highlights = Vec::new();
    let mut used = BTreeSet::new();
    let mut errors = Vec::new();
    for (kind, role, candidates, binding) in supports
        .iter()
        .map(|b| ("support", &support_bores, &support_faces, b))
        .chain(std::iter::once(("load", &load_bore, &load_faces, &load)))
    {
        let mut check = || -> Result<(), String> {
            let candidates = candidates.as_ref().map_err(Clone::clone)?;
            let (joint_kind, anchor, peer) = binding.placement(index, &occurrence)?;
            let label = format!("{kind} {} {occurrence}.{}", binding.joint, binding.anchor);
            let (id, offset) = bind(
                body,
                candidates.iter().copied(),
                local.compose(&anchor),
                tolerance,
                &label,
            )?;
            let peer_label = format!("{label} mating endpoint {}", binding.peer);
            let (_, peer_offset) = bind(body, [id], local.compose(&peer), tolerance, &peer_label)?;
            if kind == "load" {
                let (carrier_kind, axis, mate) = carrier.placement(index, &carrier_occurrence)?;
                let label = format!("load carrier {carrier_occurrence}.{}", carrier.anchor);
                let (_, offset) = bind(body, [id], local.compose(&axis), tolerance, &label)?;
                let (_, mate_offset) = bind(
                    body,
                    [id],
                    local.compose(&mate),
                    tolerance,
                    &format!("{label} mating endpoint {}", carrier.peer),
                )?;
                rows.insert("carrier".into(), format!(
                "{carrier_occurrence}.{} via {carrier_kind} {} to {} -> {role}, carrier {}, mate {}, axis offsets {offset:.6} and {mate_offset:.6} mm",
                carrier.anchor, carrier.joint, carrier.peer, axis_text(axis), axis_text(mate)
            ));
            }
            if !used.insert(id) {
                return Err(format!("{label}: bore already bound"));
            }
            highlights.push((
                id,
                if kind == "load" {
                    [231, 111, 31]
                } else {
                    [0, 102, 190]
                },
            ));
            let Surface::Cylinder(cylinder) = &body.face(id).surface else {
                unreachable!()
            };
            let area =
                forge_topo::mass::face_area(body, id).map_err(|e| format!("{label}: bore area: {e}"))?;
            let bore = asm.occurrences[i].2.compose(&cylinder.frame);
            let bore_origin = xyz(bore.origin.to_vec());

            rows.insert(format!("{kind} {}", binding.joint), format!(
            "{occurrence}.{} to {} -> {role} face {:?}, diameter {:.6} mm, area {area:.6} mm2, bore origin mm {bore_origin}, joint {joint_kind}, anchor {}, mate {}, axis offsets {offset:.6} and {peer_offset:.6} mm",
            binding.anchor, binding.peer, body.face(id).name, 2. * cylinder.radius, axis_text(anchor), axis_text(peer)
        ));
            Ok(())
        };
        if let Err(e) = check() {
            errors.push(format!("{kind} {}: {e}", binding.joint));
        }
    }
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    Ok(Inspection {
        assembly: file,
        occurrence,
        domain,
        rows,
        body: finished,
        highlights,
        tolerance,
    })
}

#[cfg(all(test, not(target_os = "wasi")))]
mod tests {
    use super::*;

    #[test]
    fn installed_rack_bores_are_visible_in_each_preview() {
        let rack = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/rack18u/asm");
        for (side, pair) in [("lower", [0, 1]), ("upper", [2, 3])] {
            let file = rack.join(format!("hinge_{side}_study.fg"));
            let study = super::super::inspect_assembly(&file).unwrap();
            let report = study.report();
            for screw in pair {
                assert!(
                    report
                        .lines()
                        .any(|l| l.starts_with("support ") && l.contains(&format!(".scr[{screw}] to ")))
                );
            }
            assert_eq!(study.highlights.len(), 3);
            // circumference times the sheet gauge, including both semicircles from the cut.
            for &(face, color) in &study.highlights {
                let diameter = if color == [231, 111, 31] { 8.2 } else { 6.6 };
                let area = forge_topo::mass::face_area(&study.body, face).unwrap();
                assert!((area - std::f64::consts::PI * diameter * 1.88).abs() < 1e-8);
            }
            let picture = study.picture().unwrap();
            for color in [[0, 102, 190], [231, 111, 31]] {
                assert!(
                    picture
                        .px
                        .iter()
                        .any(|&pixel| picture.palette[pixel as usize] == color)
                );
            }
        }
    }
}
