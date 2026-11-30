//! Mesh the evaluated constant-section feature family, preserving its named side faces.
use super::{Binding, Domain, Study};
use forge_fea::{EDGES, Mesh};
use forge_lang::build::{Cache, role_faces};
use forge_math::{Point2, Point3, Vec2, Vec3, dmath, predicates::inside_polygon};
use forge_model::{Combine, End, Extent, Feature, Head};
use forge_ops::{Profile, ProfileLoop, Segment, roles};
use forge_topo::{Body, Name, mass::MassProps};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

type Edge = (usize, usize);
fn edge(a: usize, b: usize) -> Edge {
    (a.min(b), a.max(b))
}
#[derive(Clone, Copy)]
struct Bore {
    center: Point2,
    r: f64,
    size: f64,
    boundary: Option<usize>,
}
fn distance(p: Point2, a: Point2, b: Point2) -> f64 {
    let d = b - a;
    p.distance(a + d * ((p - a).dot(d) / d.length_sq()).clamp(0., 1.))
}

fn claim(faces: &BTreeSet<Name>, pending: &mut [BTreeSet<Name>]) -> Option<usize> {
    if faces.is_empty() {
        return None;
    }
    let tag = pending
        .iter_mut()
        .enumerate()
        .find(|(_, set)| faces.is_subset(set));
    tag.map(|(tag, set)| {
        set.retain(|name| !faces.contains(name));
        tag
    })
}

type ProbeSamples = (Vec3, [Vec3; 8]);

/// An optional swept mesh. Ineligible feature histories continue through the
/// body-based mesher. A failed sweep supplies its diagnostic if both methods decline.
pub(super) fn try_mesh(
    study: &Study,
    cache: &Cache,
    body: &Body,
    selectors: &[BTreeSet<Name>],
) -> Result<Option<(Mesh, Option<ProbeSamples>)>, String> {
    let (features, ids) = cache.history();
    let mut base = None;
    let mut holes = vec![];
    for (f, &id) in features.iter().zip(ids) {
        match f {
            Feature::Param(_) | Feature::Sketch(_) | Feature::Plane(_) | Feature::Work(_) => {}
            Feature::Extrude {
                profile,
                extent: Extent::Distance(t),
                op: Combine::New | Combine::Add,
            } if base.is_none() && *t > 0. && profile.loops.len() == 1 => {
                base = Some((profile, *t, Name::feature(id)))
            }
            Feature::Hole(h)
                if base.is_some() && h.end == End::Through && h.head == Head::Plain && h.thread.is_none() =>
            {
                holes.push((h.as_ref(), Name::feature(id)))
            }
            _ => return Ok(None),
        }
    }
    let Some((profile, thickness, root)) = base else {
        return Ok(None);
    };
    if profile.loops[0]
        .segments
        .iter()
        .any(|(s, _)| !matches!(s, Segment::Line { .. }))
    {
        return Ok(None);
    }
    let mut bores = vec![];
    let mut side_selectors = selectors[..2].to_vec();
    let mut matched = BTreeSet::new();
    let refine = study.refine.as_ref().map(|_| &selectors[2]);
    let probe_selector = study
        .probe
        .as_ref()
        .map(|_| &selectors[2 + usize::from(refine.is_some())]);
    let mut probe_centre = None;
    for (hole, id) in holes {
        let normal = profile.plane.z().get();
        let alignment = hole.at.z().dot(normal);
        if (alignment.abs() - 1.).abs() > 1e-12 {
            return Ok(None);
        }
        let positions = match &hole.places {
            None => vec![hole.at.origin],
            Some(forge_model::At::Sketch { at, .. }) => at.clone(),
            _ => return Ok(None),
        };
        if positions.len() != 1 {
            return Ok(None);
        }
        let p = profile.plane.point_to_local(positions[0]);
        let mouth = if alignment < 0. { thickness } else { 0. };
        if (p.z - mouth).abs() > 1e-7 {
            return Ok(None);
        }
        let wall: BTreeSet<_> = forge_model::hole::roles::wall(id)
            .into_iter()
            .flat_map(|n| role_faces(body, n))
            .map(|f| body.face(f).name)
            .collect();
        if wall.is_empty() {
            return Ok(None);
        }
        if let (Some(probe), Some(selector)) = (&study.probe, probe_selector)
            && &wall == selector
        {
            probe_centre = Some(Point2::new(p.x, p.y + hole.diameter * 0.5 + probe.offset));
        }
        let local = refine.is_some_and(|s| wall.is_subset(s));
        let boundary = claim(&wall, &mut side_selectors);
        if local {
            matched.extend(wall);
        }
        bores.push(Bore {
            boundary,
            center: Point2::new(p.x, p.y),
            r: 0.5 * hole.diameter,
            size: if local { study.local_h } else { study.h },
        });
    }
    if refine.is_some_and(|set| set != &matched) {
        return Ok(None);
    }
    let caps = [roles::start(root), roles::end(root)].map(|name| {
        let faces = role_faces(body, name)
            .into_iter()
            .map(|f| body.face(f).name)
            .collect();
        claim(&faces, &mut side_selectors)
    });
    let mesh = sweep(
        profile,
        thickness,
        &side_selectors,
        &bores,
        caps,
        study,
        |_, id| {
            role_faces(body, roles::side(root, id))
                .into_iter()
                .map(|f| body.face(f).name)
                .collect()
        },
    )?;
    Ok(Some((
        mesh,
        probe_samples(study, profile, thickness, &bores, probe_centre)?,
    )))
}

pub(super) fn imported(
    study: &Study,
    body: &Body,
    mass: &MassProps,
    inspect_only: bool,
) -> Result<Binding, String> {
    let sources = std::iter::once(study.fixed.as_str())
        .chain(std::iter::once(study.loaded.as_str()))
        .chain(study.refine.as_deref())
        .chain(study.probe.as_ref().map(|p| p.wall.as_str()))
        .collect::<Vec<_>>();
    let (prism, faces) = crate::imported_solid::bind(body, mass, &sources)?;
    let fixed = faces[0];
    let loaded = faces[1];
    if fixed == loaded {
        return Err("fixed and loaded faces overlap".into());
    }
    let refined = study.refine.as_ref().map(|_| faces[2]);
    let probed = study
        .probe
        .as_ref()
        .map(|_| faces[2 + usize::from(refined.is_some())]);
    for (name, target) in [("refine", refined), ("probe", probed)] {
        if target.is_some_and(|target| !prism.bores.iter().any(|b| b.side == target)) {
            return Err(format!(
                "imported solid {name} selector must bind a complete through-bore"
            ));
        }
    }
    let labels = ["fixed", "loaded"]
        .into_iter()
        .chain(refined.map(|_| "refine"))
        .chain(probed.map(|_| "probe"));
    let mut report = format!("part {}\ndomain {}\n", study.part, study.domain);
    let mut loaded_area = 0.;
    for ((&face, selector), label) in faces.iter().zip(sources).zip(labels) {
        let (_, area) = mass
            .faces
            .iter()
            .find(|(id, _)| *id == face)
            .ok_or("imported structural face has no exact area")?;
        writeln!(report, "{label} {selector}: 1 face(s), {area:.6} mm2").unwrap();
        if label == "loaded" {
            loaded_area = *area;
        }
    }
    if inspect_only {
        return Ok(Binding {
            report,
            domain: None,
            inspection: None,
        });
    }
    let profile = Profile {
        plane: prism.frame,
        loops: vec![ProfileLoop::new(
            (0..4)
                .map(|i| {
                    (
                        Segment::Line {
                            a: prism.corners[i],
                            b: prism.corners[(i + 1) % 4],
                        },
                        i as u64,
                    )
                })
                .collect(),
        )],
    };
    let mut probe_centre = None;
    let bores = prism
        .bores
        .iter()
        .map(|bore| {
            let point = prism.frame.point_to_local(bore.center);
            if let Some(probe) = &study.probe
                && probed == Some(bore.side)
            {
                probe_centre = Some(Point2::new(point.x, point.y + bore.radius + probe.offset));
            }
            Bore {
                center: Point2::new(point.x, point.y),
                r: bore.radius,
                size: if Some(bore.side) == refined {
                    study.local_h
                } else {
                    study.h
                },
                boundary: if bore.side == fixed {
                    Some(0)
                } else if bore.side == loaded {
                    Some(1)
                } else {
                    None
                },
            }
        })
        .collect::<Vec<_>>();
    let side_selectors = [fixed, loaded].map(|id| {
        if prism.sides.contains(&id) {
            BTreeSet::from([body.face(id).name])
        } else {
            BTreeSet::new()
        }
    });
    let caps = prism.caps.map(|id| {
        if id == fixed {
            Some(0)
        } else if id == loaded {
            Some(1)
        } else {
            None
        }
    });
    let mesh = sweep(
        &profile,
        prism.thickness,
        &side_selectors,
        &bores,
        caps,
        study,
        |i, _| BTreeSet::from([body.face(prism.sides[i]).name]),
    )?;
    let probe = probe_samples(study, &profile, prism.thickness, &bores, probe_centre)?;
    Ok(Binding {
        inspection: None,
        report,
        domain: Some(Domain {
            mesh,
            probe,
            fraction: 1.,
            cad_volume: mass.volume,
            loaded_area,
            loaded_area_tolerance: super::cad_area_tolerance(body, [loaded]),
            controls: Vec::new(),
            sized: Default::default(),
            restraints: None,
        }),
    })
}

fn probe_samples(
    study: &Study,
    profile: &Profile,
    thickness: f64,
    bores: &[Bore],
    probe_centre: Option<Point2>,
) -> Result<Option<ProbeSamples>, String> {
    let samples = if let Some(probe) = &study.probe {
        let centre = probe_centre.ok_or("probe must select one complete plain through-hole wall")?;
        let half = probe.width / 2.;
        let corners = profile.loops[0]
            .segments
            .iter()
            .map(|(s, _)| match s {
                Segment::Line { a, .. } => *a,
                _ => unreachable!(),
            })
            .collect::<Vec<_>>();
        // A circumscribed disk gives a conservative in-plane clearance check for the cube.
        let clear = half * 2_f64.sqrt();
        if half >= thickness / 2.
            || !inside_polygon(centre, &corners)
            || corners
                .iter()
                .zip(corners.iter().cycle().skip(1))
                .any(|(&a, &b)| distance(centre, a, b) <= clear)
            || bores.iter().any(|b| centre.distance(b.center) <= b.r + clear)
        {
            return Err("probe cube has insufficient clearance from a part boundary".into());
        }
        let world = profile
            .plane
            .point_to_world(Point3::new(centre.x, centre.y, thickness / 2.))
            .to_vec();
        let d = half / 3_f64.sqrt();
        let points = std::array::from_fn(|i| {
            let along = |bit: usize| if i & (1usize << bit) == 0 { -d } else { d };
            world
                + profile
                    .plane
                    .vec_to_world(Vec3::new(along(0), along(1), along(2)))
        });
        Some((world, points))
    } else {
        None
    };
    Ok(samples)
}

fn sweep(
    profile: &Profile,
    t: f64,
    selectors: &[BTreeSet<Name>],
    bores: &[Bore],
    caps: [Option<usize>; 2],
    study: &Study,
    side_faces: impl Fn(usize, u64) -> BTreeSet<Name>,
) -> Result<Mesh, String> {
    let h = study.h;
    let mut points = vec![];
    let mut loops = vec![];
    let mut sides = Vec::new();
    let mut corners = vec![];
    let mut found = [BTreeSet::new(), BTreeSet::new()];
    for (index, (seg, id)) in profile.loops[0].segments.iter().enumerate() {
        let Segment::Line { a, b } = *seg else {
            return Err("prototype requires straight outer profile edges".into());
        };
        corners.push(a);
        let faces = side_faces(index, *id);
        let mut tag = None;
        for k in 0..2 {
            if !faces.is_empty() && faces.is_subset(&selectors[k]) {
                found[k].extend(&faces);
                tag = Some(k);
            }
        }
        let count = (a.distance(b) / h).ceil().max(1.);
        if !count.is_finite() || points.len() as f64 + count > 10000. {
            return Err("boundary mesh budget exceeded".into());
        }
        let start = points.len();
        for j in 0..count as usize {
            points.push(a.lerp(b, j as f64 / count));
            sides.push((start + j, tag));
        }
    }
    if found[0] != selectors[0] || found[1] != selectors[1] {
        return Err(
            "fix and load must select complete extrusion faces; a loaded bore requires pressure_mpa".into(),
        );
    }
    let outer = points.len();
    loops.push((0..outer as u32).collect::<Vec<_>>());
    let edges = || {
        corners
            .iter()
            .copied()
            .zip(corners.iter().copied().cycle().skip(1))
    };
    let winding = edges()
        .map(|(a, b)| (a - corners[0]).cross(b - corners[0]))
        .sum::<f64>()
        .signum();
    let mut surfaces = sides
        .iter()
        .filter_map(|&(a, tag)| {
            tag.map(|k| {
                let b = (a + 1) % outer;
                let d = points[b] - points[a];
                (a, b, k, Vec2::new(d.y, -d.x) * winding)
            })
        })
        .collect::<Vec<_>>();
    let mut arcs = BTreeMap::new();
    for (i, bore) in bores.iter().enumerate() {
        let pt = bore.center;
        if !inside_polygon(pt, &corners)
            || edges().any(|(a, b)| distance(pt, a, b) <= bore.r)
            || bores[..i]
                .iter()
                .any(|other| pt.distance(other.center) <= bore.r + other.r)
        {
            return Err("prototype requires disjoint holes strictly inside the profile".into());
        }
        let n = (dmath::TAU * bore.r / bore.size).ceil().max(12.) as usize;
        if n > 10000 - points.len() {
            return Err("bore mesh budget exceeded".into());
        }
        let start = points.len();
        for k in 0..n {
            let angle = -(k as f64) * dmath::TAU / n as f64;
            points.push(pt + Vec2::new(dmath::cos(angle), dmath::sin(angle)) * bore.r);
            arcs.insert(edge(start + k, start + (k + 1) % n), *bore);
        }
        if let Some(tag) = bore.boundary {
            for i in 0..n {
                let (a, b) = (start + i, start + (i + 1) % n);
                surfaces.push((a, b, tag, pt - points[a].lerp(points[b], 0.5)));
            }
        }
        loops.push((start as u32..points.len() as u32).collect());
    }
    let range = |v: fn(Point2) -> f64| {
        let min = corners.iter().map(|&p| v(p)).fold(f64::INFINITY, f64::min);
        let max = corners.iter().map(|&p| v(p)).fold(f64::NEG_INFINITY, f64::max);
        (min, ((max - min) / h).ceil() as usize)
    };
    let (x, nx) = range(|p| p.x);
    let (y, ny) = range(|p| p.y);
    let layers = (t / h).ceil().max(1.) as usize;
    if nx.saturating_mul(ny).saturating_mul(layers) > 20000 || layers > 64 {
        return Err("prototype mesh budget exceeded".into());
    }
    let mut interior = vec![];
    let mut influence = vec![];
    for (i, bore) in bores.iter().enumerate() {
        let mut radius = bore.r;
        let mut spacing = bore.size;
        while spacing < h {
            radius += spacing;
            let count = (dmath::TAU * radius / spacing).ceil();
            if count > 20000. || count as usize + interior.len() > 20000 {
                return Err("local mesh budget exceeded".into());
            }
            for k in 0..count as usize {
                let angle = dmath::TAU * (k as f64 + 0.5) / count;
                let p = bore.center + Vec2::new(dmath::cos(angle), dmath::sin(angle)) * radius;
                if inside_polygon(p, &corners)
                    && edges().all(|(a, b)| distance(p, a, b) > 0.35 * spacing)
                    && bores
                        .iter()
                        .enumerate()
                        .all(|(j, b)| j == i || p.distance(b.center) - b.r > radius - bore.r + 0.35 * spacing)
                {
                    interior.push(p);
                }
            }
            spacing *= 1.7;
        }
        influence.push(radius + 0.3 * h);
    }
    for j in 0..ny {
        for i in 0..nx {
            let p = Point2::new(x + (i as f64 + 0.5) * h, y + (j as f64 + 0.5) * h);
            if inside_polygon(p, &corners)
                && edges().all(|(a, b)| distance(p, a, b) > 0.18 * h)
                && bores
                    .iter()
                    .zip(&influence)
                    .all(|(b, &r)| p.distance(b.center) > r)
            {
                interior.push(p);
            }
        }
    }
    let tri = forge_mesh::triangulate(&points, &loops, &interior)
        .map_err(|e| format!("profile triangulation: {e:?}"))?;
    let stride = tri.points.len();
    if tri.triangles.len().saturating_mul(layers) > 4000 {
        return Err("prototype factorization budget exceeded; increase mesh size".into());
    }
    let mut xyz = Vec::new();
    for k in 0..=layers {
        for p in &tri.points {
            xyz.push(
                profile
                    .plane
                    .point_to_world(Point3::new(p.x, p.y, t * k as f64 / layers as f64))
                    .to_vec(),
            );
        }
    }
    let mut mids = BTreeMap::new();
    let mut cells = vec![];
    for k in 0..layers {
        for tr in &tri.triangles {
            let mut v = tr.map(|a| a as usize + k * stride);
            v.sort_unstable();
            let [a, b, c] = v;
            let [u, w, z] = v.map(|a| a + stride);
            for mut tet in [[a, b, c, z], [a, b, w, z], [a, u, w, z]] {
                let [p, q, r, s] = tet.map(|i| xyz[i]);
                if (q - p).dot((r - p).cross(s - p)) < 0. {
                    tet.swap(0, 1);
                }
                let mut cell = [0; 10];
                cell[..4].copy_from_slice(&tet);
                for (i, (j, l)) in EDGES.into_iter().enumerate() {
                    let (v, w) = edge(tet[j], tet[l]);
                    cell[4 + i] = *mids.entry((v, w)).or_insert_with(|| {
                        let mut mid = (xyz[v] + xyz[w]) * 0.5;
                        if let Some(bore) = arcs.get(&edge(v % stride, w % stride)) {
                            let p = tri.points[v % stride].lerp(tri.points[w % stride], 0.5);
                            let off = (p - bore.center) * (bore.r / p.distance(bore.center));
                            let shift = bore.center + off - p;
                            mid += profile.plane.vec_to_world(Vec3::new(shift.x, shift.y, 0.));
                        }
                        xyz.push(mid);
                        xyz.len() - 1
                    });
                }
                cells.push(cell);
            }
        }
    }
    let mut fixed = BTreeSet::new();
    let mut loaded = vec![];
    for (a, b, tag, outward) in surfaces {
        let outward = profile.plane.vec_to_world(Vec3::new(outward.x, outward.y, 0.));
        let (a, b) = edge(a, b);
        for k in 0..layers {
            let v = a + k * stride;
            let w = b + k * stride;
            for [p, mut q, mut r] in [[v, w, w + stride], [v, v + stride, w + stride]] {
                if study.pressure.is_some() && (xyz[q] - xyz[p]).cross(xyz[r] - xyz[p]).dot(outward) < 0. {
                    std::mem::swap(&mut q, &mut r);
                }
                let face = [p, q, r, mids[&edge(p, q)], mids[&edge(q, r)], mids[&edge(r, p)]];
                if tag == 0 {
                    fixed.extend(face);
                } else {
                    loaded.push(face);
                }
            }
        }
    }
    for (cap, tag) in caps.into_iter().enumerate() {
        let Some(tag) = tag else { continue };
        let at = if cap == 0 { 0 } else { layers * stride };
        let outward = if cap == 0 {
            -profile.plane.z()
        } else {
            profile.plane.z()
        };
        for cell in &tri.triangles {
            let [p, mut q, mut r] = cell.map(|i| i as usize + at);
            if outward.dot((xyz[q] - xyz[p]).cross(xyz[r] - xyz[p])) < 0. {
                std::mem::swap(&mut q, &mut r);
            }
            let face = [p, q, r, mids[&edge(p, q)], mids[&edge(q, r)], mids[&edge(r, p)]];
            if tag == 0 {
                fixed.extend(face);
            } else {
                loaded.push(face);
            }
        }
    }
    Ok(Mesh {
        points: xyz,
        cells,
        fixed: fixed.into_iter().collect(),
        loaded,
    })
}
