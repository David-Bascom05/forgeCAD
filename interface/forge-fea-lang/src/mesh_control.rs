//! Manual mesh controls written in the study text and anchored to places on the part, not to
//! element numbers. A control names an operation and a point in the part's frame (mm):
//!
//! ```text
//! mesh_controls = [
//!     ("swap", (30.1, 12.5, -1)),         # the interior edge whose midpoint is here
//!     ("split", (24.0, 16.0, -1)),
//!     ("collapse", (40.2, 20.0, -1)),     # merge the edge's free end into its other end
//!     ("smooth", (30, 16, -1), 6, 3),     # free nodes within 6 mm, 3 passes
//!     ("lock", (30, 16, -1), 2),          # nodes within 2 mm never move or merge
//! ]
//! ```
//!
//! After a CAD or size change the mesh is new. Each control finds its edge or region again by
//! position. One that cannot is reported with the reason and skipped; the rest of the study
//! still meshes. Edge controls take the nearest interior edge whose midpoint lies within a
//! quarter of that edge's length of the anchor, and act on it from the lowest-numbered triangle
//! that holds it. A swap or split made in the editor writes the edge's own midpoint, so reopening
//! the study replays exactly the same mesh.
use crate::{edge_swap, scalar, shell, string};
use forge_lang::syntax::{self, ExprKind, StmtKind, TokKind};
use forge_math::{Point2, Point3, predicates::orient2d};
use forge_mesh::Triangulation;
use std::collections::BTreeSet;

/// One control as written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Swap,
    Split,
    Collapse,
    Smooth {
        radius: f64,
        passes: usize,
    },
    Lock {
        radius: f64,
    },
    /// A target edge length `size` within `radius`, graded back to the global size outside.
    Size {
        radius: f64,
        size: f64,
    },
    /// The boundary spacing along the CAD edge nearest the place.
    EdgeSize {
        size: f64,
    },
    /// A solid study's target edge length on the CAD face nearest the place.
    FaceSize {
        size: f64,
    },
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Swap => "swap",
            Self::Split => "split",
            Self::Collapse => "collapse",
            Self::Smooth { .. } => "smooth",
            Self::Lock { .. } => "lock",
            Self::Size { .. } => "size",
            Self::EdgeSize { .. } => "edge_size",
            Self::FaceSize { .. } => "face_size",
        }
    }

    /// The name a person reads: "Edge size" for `edge_size`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Swap => "Swap",
            Self::Split => "Split",
            Self::Collapse => "Collapse",
            Self::Smooth { .. } => "Smooth",
            Self::Lock { .. } => "Lock",
            Self::Size { .. } => "Size",
            Self::EdgeSize { .. } => "Edge size",
            Self::FaceSize { .. } => "Face size",
        }
    }

    /// Sizes act when the mesh is made, before every edit in the list.
    pub fn sizing(self) -> bool {
        matches!(
            self,
            Self::Size { .. } | Self::EdgeSize { .. } | Self::FaceSize { .. }
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Control {
    pub kind: Kind,
    /// The anchor in the part's frame, mm.
    pub at: Point3,
}

/// What became of a control on this mesh.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Applied: a short account ("edge 12–40", "7 nodes moved").
    Applied(String),
    /// Not reattached on this mesh, and why. The study still meshes without it.
    NotAttached(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    /// One-based position in `mesh_controls`.
    pub index: usize,
    pub control: Control,
    pub outcome: Outcome,
}

impl Status {
    pub fn applied(&self) -> bool {
        matches!(self.outcome, Outcome::Applied(_))
    }

    /// One report line: `mesh control 2 swap at (30, 12.5, -1): applied, edge 12–40`.
    pub fn line(&self) -> String {
        let p = self.control.at;
        let (word, detail) = match &self.outcome {
            Outcome::Applied(d) => ("applied", d),
            Outcome::NotAttached(d) => ("not reattached", d),
        };
        format!(
            "mesh control {} {} at ({}, {}, {}): {word}, {detail}",
            self.index,
            self.control.kind.name(),
            short(p.x),
            short(p.y),
            short(p.z),
        )
    }
}

fn short(v: f64) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

fn point(e: &ExprKind) -> Result<Point3, String> {
    let ExprKind::Tuple(v) = e else {
        return Err("a mesh control's place is a point (x, y, z) in mm".into());
    };
    let [x, y, z] = v.as_slice() else {
        return Err("a mesh control's place is a point (x, y, z) in mm".into());
    };
    let p = Point3::new(scalar(&x.kind)?, scalar(&y.kind)?, scalar(&z.kind)?);
    if ![p.x, p.y, p.z].iter().all(|c| c.is_finite()) {
        return Err("a mesh control's place must be finite".into());
    }
    Ok(p)
}

/// Read `mesh_controls`, refusing a malformed entry with its position.
pub fn read(value: Option<&ExprKind>) -> Result<Vec<Control>, String> {
    let Some(value) = value else { return Ok(Vec::new()) };
    let ExprKind::List(entries) = value else {
        return Err("mesh_controls requires a list".into());
    };
    entries
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let at = |m: String| format!("mesh control {}: {m}", i + 1);
            let ExprKind::Tuple(v) = &item.kind else {
                return Err(at("expected (operation, (x, y, z), ...)".into()));
            };
            let Some((op, rest)) = v.split_first() else {
                return Err(at("expected an operation".into()));
            };
            let op = string(&op.kind).map_err(at)?;
            let positive = |e: &ExprKind, what: &str| -> Result<f64, String> {
                let r = scalar(e).map_err(at)?;
                if r.is_finite() && r > 0. {
                    Ok(r)
                } else {
                    Err(at(format!("{what} must be positive")))
                }
            };
            let kind = match (op.as_str(), rest) {
                ("swap", [_]) => Kind::Swap,
                ("split", [_]) => Kind::Split,
                ("collapse", [_]) => Kind::Collapse,
                ("smooth", [_, r, n]) => {
                    let passes = scalar(&n.kind).map_err(at)?;
                    if passes.fract() != 0. || !(1. ..=20.).contains(&passes) {
                        return Err(at("smooth passes must be an integer from 1 to 20".into()));
                    }
                    Kind::Smooth {
                        radius: positive(&r.kind, "the smooth radius")?,
                        passes: passes as usize,
                    }
                }
                ("lock", [_, r]) => Kind::Lock {
                    radius: positive(&r.kind, "the lock radius")?,
                },
                ("size", [_, r, h]) => Kind::Size {
                    radius: positive(&r.kind, "the size radius")?,
                    size: positive(&h.kind, "the size")?,
                },
                ("edge_size", [_, h]) => Kind::EdgeSize {
                    size: positive(&h.kind, "the edge size")?,
                },
                ("face_size", [_, h]) => Kind::FaceSize {
                    size: positive(&h.kind, "the face size")?,
                },
                ("swap" | "split" | "collapse", _) => {
                    return Err(at(format!("{op} takes one point: (\"{op}\", (x, y, z))")));
                }
                ("smooth", _) => {
                    return Err(at("smooth takes (\"smooth\", (x, y, z), radius, passes)".into()));
                }
                ("lock", _) => return Err(at("lock takes (\"lock\", (x, y, z), radius)".into())),
                ("size", _) => return Err(at("size takes (\"size\", (x, y, z), radius, size)".into())),
                ("face_size", _) => {
                    return Err(at("face_size takes (\"face_size\", (x, y, z), size)".into()));
                }
                ("edge_size", _) => {
                    return Err(at("edge_size takes (\"edge_size\", (x, y, z), size)".into()));
                }
                _ => {
                    return Err(at(format!(
                        "unknown operation {op}: use swap, split, collapse, smooth, lock, size, edge_size or face_size"
                    )));
                }
            };
            Ok(Control {
                kind,
                at: point(&rest[0].kind).map_err(at)?,
            })
        })
        .collect()
}

/// The entry text for a control, as `append` writes it.
pub fn entry(control: &Control) -> String {
    let p = control.at;
    let at = format!("({}, {}, {})", exact(p.x), exact(p.y), exact(p.z));
    match control.kind {
        Kind::Smooth { radius, passes } => format!("(\"smooth\", {at}, {}, {passes})", exact(radius)),
        Kind::Lock { radius } => format!("(\"lock\", {at}, {})", exact(radius)),
        Kind::Size { radius, size } => format!("(\"size\", {at}, {}, {})", exact(radius), exact(size)),
        Kind::EdgeSize { size } => format!("(\"edge_size\", {at}, {})", exact(size)),
        Kind::FaceSize { size } => format!("(\"face_size\", {at}, {})", exact(size)),
        k => format!("(\"{}\", {at})", k.name()),
    }
}

/// Append a control to the study's `mesh_controls`, creating the list after the last line if it
/// is absent. Comments, spacing and every other line stay as they are; undo restores the text.
pub fn append(source: &str, control: &Control) -> Result<String, String> {
    let program = syntax::parse(source).map_err(|e| format!("study syntax: {e:?}"))?;
    let item = entry(control);
    let mut out = source.to_owned();
    if let Some(value) = program.iter().find_map(|st| match &st.kind {
        StmtKind::Assign { name, value } if name == "mesh_controls" => Some(value),
        _ => None,
    }) {
        let ExprKind::List(items) = &value.kind else {
            return Err("mesh_controls requires a list".into());
        };
        if let Some(last) = items.last() {
            out.insert_str(last.span.hi as usize, &format!(", {item}"));
        } else {
            let start = value.span.lo as usize;
            let tokens = syntax::lex(&source[start..value.span.hi as usize])
                .map_err(|e| format!("mesh_controls syntax: {e:?}"))?;
            let end = tokens
                .iter()
                .find(|t| matches!(t.kind, TokKind::Op("]")))
                .ok_or("missing mesh_controls list terminator")?;
            out.insert_str(start + end.span.lo as usize, &item);
        }
    } else {
        let nl = if source
            .split_once('\n')
            .is_some_and(|(line, _)| line.ends_with('\r'))
        {
            "\r\n"
        } else {
            "\n"
        };
        if !source.is_empty() && !source.ends_with('\n') {
            out.push_str(nl);
        }
        out.push_str(&format!("mesh_controls = [{item}]"));
        if source.ends_with('\n') {
            out.push_str(nl);
        }
    }
    Ok(out)
}

/// Remove the `index`th (one-based) control from `mesh_controls`, and the list when it empties.
pub fn remove(source: &str, index: usize) -> Result<String, String> {
    let program = syntax::parse(source).map_err(|e| format!("study syntax: {e:?}"))?;
    let (stmt, value) = program
        .iter()
        .find_map(|st| match &st.kind {
            StmtKind::Assign { name, value } if name == "mesh_controls" => Some((st, value)),
            _ => None,
        })
        .ok_or("the study has no mesh_controls")?;
    let ExprKind::List(items) = &value.kind else {
        return Err("mesh_controls requires a list".into());
    };
    let item = items
        .get(index.wrapping_sub(1))
        .ok_or_else(|| format!("no mesh control {index}"))?;
    let mut out = source.to_owned();
    if items.len() == 1 {
        let (mut lo, mut hi) = (stmt.span.lo as usize, stmt.span.hi as usize);
        if source[hi..].starts_with("\r\n") {
            hi += 2;
        } else if source[hi..].starts_with('\n') {
            hi += 1;
        } else if source[..lo].ends_with('\n') {
            lo -= 1;
        }
        out.replace_range(lo..hi, "");
        return Ok(out);
    }
    // take the item with the separator on one side
    let (lo, hi) = if index < items.len() {
        (item.span.lo as usize, items[index].span.lo as usize)
    } else {
        (items[index - 2].span.hi as usize, item.span.hi as usize)
    };
    out.replace_range(lo..hi, "");
    Ok(out)
}

/// Shortest decimal text that reads back as the same f64.
fn exact(v: f64) -> String {
    let s = format!("{v:?}");
    let s = s.strip_suffix(".0").unwrap_or(&s).to_owned();
    if s == "-0" { "0".into() } else { s }
}

/// Planar shell replay: the mesh in plane coordinates, its CAD loops (protected rims, node ids
/// first in the numbering), and the plane's placement.
pub(crate) struct Planar<'a> {
    pub mesh: &'a mut Triangulation,
    pub loops: &'a [Vec<u32>],
    pub geometry: edge_swap::EditGeometry,
}

impl Planar<'_> {
    fn plane(&self, p: Point3) -> Point2 {
        let local = self.geometry.frame.point_to_local(p);
        Point2::new(local.x, local.y)
    }

    fn boundary(&self) -> BTreeSet<u32> {
        self.loops.iter().flatten().copied().collect()
    }

    /// The edge nearest `at` and the triangle (lowest number) and local edge (1-3) to act from.
    fn edge_at(&self, at: Point2) -> Result<(usize, usize), String> {
        let tris = &self.mesh.triangles;
        let pts = &self.mesh.points;
        let mut seen = BTreeSet::new();
        let mut best: Option<(f64, f64, usize, usize, [u32; 2])> = None;
        let mut second = f64::INFINITY;
        for (cell, tri) in tris.iter().enumerate() {
            for e in 1..=3 {
                let (u, v) = (tri[e - 1], tri[e % 3]);
                let key = [u.min(v), u.max(v)];
                if !seen.insert(key) {
                    continue;
                }
                let (a, b) = (pts[u as usize], pts[v as usize]);
                let mid = Point2::new((a.x + b.x) / 2., (a.y + b.y) / 2.);
                let d = mid.distance(at);
                match best {
                    Some((bd, ..)) if d >= bd => second = second.min(d),
                    _ => {
                        if let Some((bd, ..)) = best {
                            second = second.min(bd);
                        }
                        best = Some((d, a.distance(b), cell, e, key));
                    }
                }
            }
        }
        let (d, length, cell, e, key) = best.ok_or("the mesh has no edges")?;
        if d > 0.25 * length {
            return Err(format!(
                "no edge midpoint within a quarter edge length (nearest {} mm away)",
                short(d)
            ));
        }
        if second - d <= 1e-9 * length.max(1.) {
            return Err("two edges are equally near; move the control onto one".into());
        }
        let rim = self.loops.iter().any(|lp| {
            lp.iter()
                .zip(lp.iter().cycle().skip(1))
                .any(|(&a, &b)| [a.min(b), a.max(b)] == key)
        });
        if rim {
            return Err("the nearest edge is a CAD rim, which stays as the CAD has it".into());
        }
        Ok((cell + 1, e))
    }
}

/// Apply every control in order and say what became of each. Controls never fail the study.
/// Sizes acted when the mesh was made; `sized` holds what the mesher said of each (by index).
pub(crate) fn replay_planar(
    planar: &mut Planar<'_>,
    controls: &[Control],
    sized: &std::collections::BTreeMap<usize, Outcome>,
) -> Vec<Status> {
    let mut locks: Vec<(Point2, f64)> = Vec::new();
    let mut out = Vec::with_capacity(controls.len());
    for (i, control) in controls.iter().enumerate() {
        let at = planar.plane(control.at);
        let outcome = match control.kind {
            Kind::Lock { radius } => {
                locks.push((at, radius));
                let n = planar
                    .mesh
                    .points
                    .iter()
                    .filter(|p| p.distance(at) <= radius)
                    .count();
                if n == 0 {
                    Outcome::NotAttached(format!("no node within {} mm", short(radius)))
                } else {
                    Outcome::Applied(format!("{n} nodes held"))
                }
            }
            Kind::Swap | Kind::Split => match planar.edge_at(at).and_then(|(cell, e)| {
                let op = if control.kind == Kind::Swap {
                    edge_swap::ShellEdgeEdit::Swap
                } else {
                    edge_swap::ShellEdgeEdit::Split
                };
                edge_swap::apply_once(planar.mesh, planar.loops, planar.geometry, op, cell, e)
            }) {
                Ok(detail) => Outcome::Applied(detail),
                Err(why) => Outcome::NotAttached(why),
            },
            Kind::Collapse => match planar
                .edge_at(at)
                .and_then(|(cell, e)| collapse(planar, &locks, cell, e))
            {
                Ok(detail) => Outcome::Applied(detail),
                Err(why) => Outcome::NotAttached(why),
            },
            Kind::Smooth { radius, passes } => smooth(planar, &locks, at, radius, passes),
            Kind::FaceSize { .. } => Outcome::NotAttached(
                "face_size is for solid studies; a sheet takes size and edge_size".into(),
            ),
            Kind::Size { .. } | Kind::EdgeSize { .. } => sized
                .get(&(i + 1))
                .cloned()
                .unwrap_or_else(|| Outcome::NotAttached("sizes apply to planar sheets only".into())),
        };
        out.push(Status {
            index: i + 1,
            control: *control,
            outcome,
        });
    }
    out
}

fn locked(locks: &[(Point2, f64)], p: Point2) -> bool {
    locks.iter().any(|&(c, r)| p.distance(c) <= r)
}

fn acceptable(planar: &Planar<'_>, tri: [Point2; 3]) -> bool {
    let g = planar.geometry;
    orient2d(tri[0], tri[1], tri[2]) > 0.
        && shell::quality(tri) >= g.minimum
        && (0..3).all(|k| tri[k].distance(tri[(k + 1) % 3]) <= g.size * (1. + 1e-10))
}

/// Merge an interior edge's free end into its other end (or both into the midpoint when both
/// are free). CAD rim and locked nodes never move. Refused unless the two neighbouring
/// triangles are the only ones the ends share, and every changed triangle keeps its orientation,
/// the minimum quality and the size bound.
fn collapse(
    planar: &mut Planar<'_>,
    locks: &[(Point2, f64)],
    cell: usize,
    e: usize,
) -> Result<String, String> {
    let tri = planar.mesh.triangles[cell - 1];
    let (u, v) = (tri[e - 1], tri[e % 3]);
    let boundary = planar.boundary();
    let pts = &planar.mesh.points;
    let pinned = |n: u32| boundary.contains(&n) || locked(locks, pts[n as usize]);
    let (keep, gone, to) = match (pinned(u), pinned(v)) {
        (true, true) => return Err("both ends are on a CAD rim or locked".into()),
        (true, false) => (u, v, pts[u as usize]),
        (false, true) => (v, u, pts[v as usize]),
        (false, false) => {
            let (a, b) = (pts[u as usize], pts[v as usize]);
            (u, v, Point2::new((a.x + b.x) / 2., (a.y + b.y) / 2.))
        }
    };
    let tris = &planar.mesh.triangles;
    let shared: Vec<usize> = (0..tris.len())
        .filter(|&c| tris[c].contains(&u) && tris[c].contains(&v))
        .collect();
    if shared.len() != 2 {
        return Err("the edge is not between exactly two triangles".into());
    }
    let neighbours = |n: u32| -> BTreeSet<u32> {
        tris.iter()
            .filter(|t| t.contains(&n))
            .flat_map(|t| t.iter().copied())
            .filter(|&m| m != n)
            .collect()
    };
    let common: BTreeSet<u32> = neighbours(u).intersection(&neighbours(v)).copied().collect();
    if common.len() != 2 {
        return Err("collapsing would fold the mesh (the ends share more than two neighbours)".into());
    }
    let mut next = Vec::with_capacity(tris.len() - 2);
    for (c, t) in tris.iter().enumerate() {
        if shared.contains(&c) {
            continue;
        }
        let moved = t.map(|n| if n == gone { keep } else { n });
        if t.contains(&gone) || t.contains(&keep) {
            let p = moved.map(|n| {
                if n == keep {
                    to
                } else {
                    planar.mesh.points[n as usize]
                }
            });
            if !acceptable(planar, p) {
                return Err("collapsing would invert a triangle or break the quality or size limit".into());
            }
        }
        next.push(moved);
    }
    // drop the merged node and close the numbering; rim nodes come first and are never dropped
    planar.mesh.points[keep as usize] = to;
    planar.mesh.points.remove(gone as usize);
    for t in &mut next {
        for n in t.iter_mut() {
            if *n > gone {
                *n -= 1;
            }
        }
    }
    planar.mesh.triangles = next;
    let shown = |n: u32| if n > gone { n } else { n + 1 };
    Ok(format!("node {} merged into node {}", gone + 1, shown(keep)))
}

/// Relax free nodes within `radius` of `at`, accepting a move only when the worst quality of its
/// triangles improves and every edge stays within the size bound (as the mesher's own smoothing).
fn smooth(
    planar: &mut Planar<'_>,
    locks: &[(Point2, f64)],
    at: Point2,
    radius: f64,
    passes: usize,
) -> Outcome {
    let boundary = planar.boundary();
    let free: Vec<u32> = (0..planar.mesh.points.len() as u32)
        .filter(|&n| {
            let p = planar.mesh.points[n as usize];
            p.distance(at) <= radius && !boundary.contains(&n) && !locked(locks, p)
        })
        .collect();
    if free.is_empty() {
        return Outcome::NotAttached(format!("no free node within {} mm", short(radius)));
    }
    let mut stars = vec![Vec::new(); planar.mesh.points.len()];
    for (cell, tri) in planar.mesh.triangles.iter().enumerate() {
        for &n in tri {
            stars[n as usize].push(cell);
        }
    }
    let mut moved = BTreeSet::new();
    for _ in 0..passes {
        let mut any = false;
        for &n in &free {
            let cells = &stars[n as usize];
            if cells.is_empty() {
                continue;
            }
            let here = planar.mesh.points[n as usize];
            let mut sum = forge_math::Vec2::ZERO;
            let mut worst = f64::INFINITY;
            for &c in cells {
                let p = planar.mesh.triangles[c].map(|m| planar.mesh.points[m as usize]);
                worst = worst.min(shell::quality(p));
                for q in p {
                    sum += q - here;
                }
            }
            let candidate = here + sum / (2 * cells.len()) as f64;
            let better = cells.iter().all(|&c| {
                let p = planar.mesh.triangles[c].map(|m| {
                    if m == n {
                        candidate
                    } else {
                        planar.mesh.points[m as usize]
                    }
                });
                acceptable(planar, p) && shell::quality(p) > worst
            });
            if better {
                planar.mesh.points[n as usize] = candidate;
                moved.insert(n);
                any = true;
            }
        }
        if !any {
            break;
        }
    }
    Outcome::Applied(format!("{} of {} free nodes moved", moved.len(), free.len()))
}
