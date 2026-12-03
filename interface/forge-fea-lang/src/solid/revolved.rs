//! A quarter of a full Z-axis revolution, discretized with ordinary 3D Tet10s.
//! Symmetry on the two cut planes is valid for the axisymmetric study loads and support.
use super::Study;
use forge_fea::{EDGES, Mesh};
use forge_lang::build::{Cache, role_faces};
use forge_math::{Point2, Vec2, Vec3, dmath, predicates::inside_polygon};
use forge_model::{Combine, Feature, Turn};
use forge_ops::{Segment, roles};
use forge_topo::{Body, Name};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Sector {
    pub mesh: Mesh,
    pub free: Vec<u8>,
    pub tied_z: Vec<usize>,
    pub probe: Option<(Vec3, [Vec3; 8])>,
}
fn edge(a: usize, b: usize) -> (usize, usize) {
    (a.min(b), a.max(b))
}
fn project(p: Point2, theta: f64) -> Vec3 {
    let (c, s) = if theta == 0. {
        (1., 0.)
    } else if theta == dmath::TAU / 4. {
        (0., 1.)
    } else {
        (dmath::cos(theta), dmath::sin(theta))
    };
    Vec3::new(p.x * c, p.x * s, p.y)
}
fn free_mask(v: Vec3) -> u8 {
    4 | u8::from(v.x != 0.) | (u8::from(v.y != 0.) << 1)
}
fn geometry(seg: &Segment, t: f64) -> Point2 {
    match *seg {
        Segment::Line { a, b } => a.lerp(b, t),
        Segment::Arc {
            center,
            radius,
            start,
            sweep,
        } => center + Vec2::new(dmath::cos(start + t * sweep), dmath::sin(start + t * sweep)) * radius,
        _ => unreachable!(),
    }
}

pub(super) fn mesh(
    study: &Study,
    cache: &Cache,
    body: &Body,
    names: &[BTreeSet<Name>],
) -> Result<Sector, String> {
    let (features, ids) = cache.history();
    let mut solid = features.iter().zip(ids).filter(|(f, _)| {
        !matches!(
            f,
            Feature::Param(_) | Feature::Sketch(_) | Feature::Plane(_) | Feature::Work(_)
        )
    });
    let Some((
        Feature::Revolve {
            profile,
            axis,
            extent: Turn::Angle(angle),
            op: Combine::New | Combine::Add,
        },
        &id,
    )) = solid.next()
    else {
        return Err("quarter-revolution study requires a full revolved meridian".into());
    };
    if solid.next().is_some()
        || (*angle - dmath::TAU).abs() > 1e-12
        || profile.loops.len() != 1
        || profile.plane.origin.to_vec() != Vec3::ZERO
        || profile.plane.x().get() != Vec3::X
        || profile.plane.y().get() != Vec3::Z
        || axis.origin.x != 0.
        || axis.dir.x != 0.
        || axis.dir.y == 0.
    {
        return Err("quarter-revolution study requires one closed XZ meridian revolved about world Z".into());
    }
    let root = Name::feature(id);
    let mut points = Vec::new();
    let mut tags = Vec::new();
    let mut boundary_mids = Vec::new();
    let mut covered = vec![BTreeSet::new(); names.len()];
    let mut probe_at = None;
    for (seg, id) in &profile.loops[0].segments {
        let length = match seg {
            Segment::Line { a, b } => a.distance(*b),
            Segment::Arc { radius, sweep, .. } => radius * sweep.abs(),
            _ => return Err("meridian requires lines or circular arcs".into()),
        };
        let faces: BTreeSet<_> = (0..2)
            .flat_map(|half| role_faces(body, roles::revolve_side(root, *id, half)))
            .map(|f| body.face(f).name)
            .collect();
        let binds = |k: usize| !faces.is_empty() && faces.is_subset(&names[k]);
        let tagged = (0..names.len()).map(binds).collect::<Vec<_>>();
        for (k, m) in covered.iter_mut().enumerate() {
            if tagged[k] {
                m.extend(&faces);
            }
        }
        let tied = study.coupled_z.is_some() && tagged[names.len() - 1];
        if (tagged[0] || tied) && !matches!(seg,Segment::Line{a,b} if a.y==b.y) {
            return Err("axial restraint requires a horizontal meridian edge".into());
        }
        if let Some(probe) = &study.probe
            && tagged[2 + usize::from(study.refine.is_some())]
        {
            let Segment::Line { a, b } = seg else {
                return Err("probe_wall requires a cylindrical wall".into());
            };
            if a.x != b.x || probe_at.is_some() {
                return Err("probe_wall requires one cylindrical wall".into());
            }
            probe_at = Some(Point2::new(a.x + probe.offset, (a.y + b.y) * 0.5));
        }
        let h = if study.refine.is_some() && tagged[2] {
            study.local_h
        } else {
            study.h
        };
        let min = match seg {
            Segment::Arc { sweep, .. } => (sweep.abs() / (dmath::TAU / 16.)).ceil(),
            _ => 1.,
        };
        let n = (length / h).ceil().max(min) as usize;
        if n > 4000 || n + points.len() > 4000 {
            return Err("meridian boundary mesh budget exceeded".into());
        }
        for i in 0..n {
            points.push(geometry(seg, i as f64 / n as f64));
            boundary_mids.push(geometry(seg, (i as f64 + 0.5) / n as f64));
            tags.push((tagged[0], tagged[1], tied));
        }
    }
    if covered != names {
        return Err("selected face is outside the supported revolved meridian".into());
    }
    if points.iter().chain(&boundary_mids).any(|p| p.x < 0.) {
        return Err("meridian crosses the axis".into());
    }
    if let (Some(p), Some(probe)) = (probe_at, study.probe.as_ref()) {
        // The circumsphere encloses the physical cube. Bound each true circular arc's
        // distance from its chord by its sagitta, available from the analytic midpoint.
        let clearance = 3_f64.sqrt() * probe.width * 0.5;
        if !inside_polygon(p, &points)
            || p.x / 2_f64.sqrt() <= probe.width * 0.5
            || points.iter().enumerate().any(|(i, &a)| {
                let b = points[(i + 1) % points.len()];
                let d = b - a;
                let nearest = a + d * ((p - a).dot(d) / d.length_sq()).clamp(0., 1.);
                p.distance(nearest) <= clearance + boundary_mids[i].distance(a.lerp(b, 0.5))
            })
        {
            return Err("probe cube has insufficient clearance from a domain boundary".into());
        }
    }
    let r = points.iter().map(|p| p.x).fold(0., f64::max);
    let lo = points.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
    let hi = points.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
    let ntheta = (dmath::TAU * 0.25 * r / study.circumferential.unwrap_or(study.h))
        .ceil()
        .max(4.) as usize;
    let nr = (r / study.h).ceil() as usize;
    let nz = ((hi - lo) / study.h).ceil() as usize;
    if ntheta > 256 || nr.saturating_mul(nz) > 10000 {
        return Err("quarter-revolution mesh budget exceeded".into());
    }
    let n = points.len();
    let boundary = (0..n)
        .map(|i| (edge(i, (i + 1) % n), boundary_mids[i]))
        .collect::<BTreeMap<_, _>>();
    let mut interior = Vec::new();
    for iz in 0..nz {
        for ir in 0..nr {
            let p = Point2::new((ir as f64 + 0.5) * study.h, lo + (iz as f64 + 0.5) * study.h);
            if inside_polygon(p, &points)
                && (0..n).all(|i| {
                    let a = points[i];
                    let ab = points[(i + 1) % n] - a;
                    p.distance(a + ab * ((p - a).dot(ab) / ab.length_sq()).clamp(0., 1.)) > study.h * 0.22
                })
            {
                interior.push(p);
            }
        }
    }
    let tri = forge_mesh::triangulate(&points, &[(0..n as u32).collect()], &interior)
        .map_err(|e| format!("meridian triangulation: {e:?}"))?;
    if tri.triangles.len().saturating_mul(ntheta) > 4000 {
        return Err("quarter-revolution factorization budget exceeded".into());
    }
    let mut xyz = Vec::new();
    let mut params = Vec::new();
    let mut planes: Vec<Vec<usize>> = Vec::new();
    for i in 0..=ntheta {
        let theta = (i as f64 / ntheta as f64) * (dmath::TAU / 4.);
        let mut plane = Vec::new();
        for (j, &p) in tri.points.iter().enumerate() {
            if p.x == 0. && i != 0 {
                plane.push(planes[0][j]);
                continue;
            }
            plane.push(xyz.len());
            xyz.push(project(p, theta));
            params.push((j, theta));
        }
        planes.push(plane);
    }
    let mut mids = BTreeMap::new();
    let mut cells = Vec::new();
    // Keep the opposite corner to orient the CAD boundary facets after pole collapse.
    let mut surface = BTreeMap::new();
    for pair in planes.windows(2) {
        let (low, high) = (&pair[0], &pair[1]);
        for (i, &tag) in tags.iter().enumerate() {
            if !tag.0 && !tag.1 && !tag.2 {
                continue;
            }
            let (a, b) = edge(i, (i + 1) % n);
            for mut face in [[low[a], low[b], high[b]], [low[a], high[a], high[b]]] {
                face.sort_unstable();
                if face[0] != face[1] && face[1] != face[2] {
                    surface.insert(face, (tag, None));
                }
            }
        }
        for tr in &tri.triangles {
            let mut v = tr.map(|i| i as usize);
            v.sort_unstable();
            let [a, b, c] = v.map(|i| low[i]);
            let [u, w, z] = v.map(|i| high[i]);
            for mut tet in [[a, b, c, z], [a, b, w, z], [a, u, w, z]] {
                if (0..4).any(|k| tet[..k].contains(&tet[k])) {
                    continue;
                }
                let [p, q, r, s] = tet.map(|i| xyz[i]);
                if (q - p).dot((r - p).cross(s - p)) < 0. {
                    tet.swap(0, 1);
                }
                for j in 0..4 {
                    let mut face = [tet[(j + 1) % 4], tet[(j + 2) % 4], tet[(j + 3) % 4]];
                    face.sort_unstable();
                    if let Some((_, opp)) = surface.get_mut(&face)
                        && opp.replace(tet[j]).is_some()
                    {
                        return Err("load or support lies on an interior face".into());
                    }
                }
                let mut cell = [0; 10];
                cell[..4].copy_from_slice(&tet);
                for (i, (k, l)) in EDGES.into_iter().enumerate() {
                    let (a, b) = edge(tet[k], tet[l]);
                    cell[4 + i] = *mids.entry((a, b)).or_insert_with(|| {
                        let (j, s) = params[a];
                        let (k, t) = params[b];
                        let (p, q) = (tri.points[j], tri.points[k]);
                        let mid = boundary
                            .get(&edge(j, k))
                            .copied()
                            .unwrap_or_else(|| p.lerp(q, 0.5));
                        let angle = if p.x == 0. {
                            t
                        } else if q.x == 0. {
                            s
                        } else {
                            (s + t) * 0.5
                        };
                        xyz.push(project(mid, angle));
                        xyz.len() - 1
                    });
                }
                cells.push(cell);
            }
        }
    }
    let mut free = xyz.iter().map(|&p| free_mask(p)).collect::<Vec<_>>();
    let mut loaded = Vec::new();
    let mut tied_z = BTreeSet::new();
    for ([a, mut b, mut c], ((support, pressure, tied), opp)) in surface {
        let inside = xyz[opp.ok_or("missing selected boundary triangle")?] - xyz[a];
        if (xyz[b] - xyz[a]).cross(xyz[c] - xyz[a]).dot(inside) > 0. {
            std::mem::swap(&mut b, &mut c);
        }
        let face = [a, b, c, mids[&edge(a, b)], mids[&edge(b, c)], mids[&edge(c, a)]];
        if support {
            for i in face {
                free[i] &= !4;
            }
        }
        if tied {
            tied_z.extend(face);
        }
        if pressure {
            loaded.push(face);
        }
    }
    let probe = probe_at.zip(study.probe.as_ref()).map(|(p, probe)| {
        let centre = project(p, dmath::TAU / 8.);
        let d = probe.width / (2. * 3_f64.sqrt());
        let samples = std::array::from_fn(|i| {
            let t = |bit: usize| if i & (1usize << bit) == 0 { -d } else { d };
            centre + Vec3::new(t(0), t(1), t(2))
        });
        (centre, samples)
    });
    Ok(Sector {
        mesh: Mesh {
            points: xyz,
            cells,
            fixed: vec![],
            loaded,
        },
        free,
        tied_z: tied_z.into_iter().collect(),
        probe,
    })
}
