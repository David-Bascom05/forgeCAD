//! Join explicitly selected, conforming sheet rims in their solved world poses.
use super::{
    assembly_mesh::{PlacedSheet, Scene},
    shell::ShellMesh,
};
use forge_math::{Point3, Vec3, tol};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Model {
    pub(super) points: Vec<Point3>,
    pub(super) triangles: Vec<Vec<[u32; 3]>>,
    /// Individual remaining physical cycles first, then named open-rim groups.
    pub(super) sets: Vec<(String, Vec<u32>)>,
    pub(super) loops: usize,
    pub(super) targets: BTreeMap<String, String>,
}

// Return exact topological free half-edges. For every interior edge the two
// triangles must traverse it in opposite directions.
fn free_edges(
    tris: impl Iterator<Item = [u32; 3]>,
    count: usize,
    mut interior: impl FnMut(u32, u32, u32, u32) -> Result<(), String>,
) -> Result<BTreeMap<u32, u32>, String> {
    let mut edges = Vec::with_capacity(3 * count);
    for (element, [a, b, c]) in tris.enumerate() {
        for (u, v, third) in [(a, b, c), (b, c, a), (c, a, b)] {
            edges.push((u.min(v), u.max(v), u < v, third, element as u32));
        }
    }
    edges.sort_unstable();
    let mut next = BTreeMap::new();
    let mut links: Vec<usize> = (0..count).collect();
    for uses in edges.chunk_by(|a, b| a.0 == b.0 && a.1 == b.1) {
        let (lo, hi, forward, third, element) = uses[0];
        match uses {
            [_] => {
                let (u, v) = if forward { (lo, hi) } else { (hi, lo) };
                if next.insert(u, v).is_some() {
                    return Err(format!("branching free edge at node {u}"));
                }
            }
            [_, other] if forward != other.2 => {
                let a = component(&mut links, element as usize);
                let b = component(&mut links, other.4 as usize);
                links[a.max(b)] = a.min(b);
                interior(lo, hi, third, other.3)?;
            }
            _ => return Err(format!("invalid incidence or orientation of edge {lo},{hi}")),
        }
    }
    if count == 0 || (0..count).any(|i| component(&mut links, i) != 0) {
        return Err("disconnected triangle components in shell mesh".into());
    }
    Ok(next)
}

struct Rims {
    cycles: Vec<Vec<u32>>,
    /// Only CAD-bound selectors are addressable in assembly study files.
    names: BTreeMap<String, Vec<usize>>,
}

fn rims(mesh: &ShellMesh) -> Result<Rims, String> {
    if mesh.loops == 0 || mesh.loops > mesh.sets.len() || mesh.sets[0].0 != "OUTER" {
        return Err("invalid source shell rim inventory".into());
    }
    if mesh
        .triangles
        .iter()
        .flatten()
        .any(|&n| n as usize >= mesh.points.len())
    {
        return Err("source triangle refers to a missing node".into());
    }
    let mut next = free_edges(
        mesh.triangles.iter().copied(),
        mesh.triangles.len(),
        |_, _, _, _| Ok(()),
    )?;
    // Native sheet definitions are disks with through-holes. Combined with
    // edge connectivity and disjoint boundary cycles, the Euler check catches
    // pinched interior vertices and inconsistent face or vertex inventories.
    let mut used = vec![false; mesh.points.len()];
    for &v in mesh.triangles.iter().flatten() {
        used[v as usize] = true;
    }
    let edges = (3 * mesh.triangles.len() + next.len()) / 2;
    if used.contains(&false)
        || mesh.points.len() as i64 - edges as i64 + mesh.triangles.len() as i64 != 2 - mesh.loops as i64
    {
        return Err("source shell topology disagrees with its physical rim inventory".into());
    }
    let mut cycles = Vec::new();
    let mut owner = BTreeMap::new();
    for (i, (name, ids)) in mesh.sets[..mesh.loops].iter().enumerate() {
        let first = *ids.first().ok_or_else(|| format!("empty physical rim {name}"))?;
        let mut cycle = vec![];
        let mut a = first;
        loop {
            cycle.push(a);
            owner.insert(a, i);
            a = next
                .remove(&a)
                .ok_or_else(|| format!("{name} is not a distinct closed mesh rim"))?;
            if a == first {
                break;
            }
        }
        if cycle.len() < 3
            || cycle.len() != ids.len()
            || ids.iter().any(|v| owner.get(v) != Some(&i))
            || ids.iter().copied().collect::<BTreeSet<_>>().len() != ids.len()
        {
            return Err(format!("{name} does not contain exactly one full physical rim"));
        }
        cycles.push(cycle);
    }
    if !next.is_empty() {
        return Err("source sets omit one or more free edges".into());
    }
    let mut names = BTreeMap::from([("@outer".into(), vec![0])]);
    for (name, ids) in &mesh.sets {
        let Some(feature) = name.strip_prefix("CUT_") else {
            continue;
        };
        let mut members = BTreeSet::new();
        let mut counts = BTreeMap::new();
        for &v in ids {
            let k = owner.get(&v).ok_or_else(|| format!("interior node in {name}"))?;
            if !members.insert(v) {
                return Err(format!("duplicate boundary node in {name}"));
            }
            *counts.entry(*k).or_insert(0usize) += 1;
        }
        if counts.is_empty() || counts.iter().any(|(&k, &n)| n != cycles[k].len()) {
            return Err(format!("{name} omits part of a physical rim"));
        }
        if names
            .insert(feature.to_string(), counts.into_keys().collect())
            .is_some()
        {
            return Err(format!("duplicate authored rim {name}"));
        }
    }
    Ok(Rims { cycles, names })
}

type Endpoint = (usize, usize);

fn endpoint(
    text: &str,
    occurrences: &BTreeMap<&str, usize>,
    scene: &Scene,
    by_def: &BTreeMap<usize, Rims>,
) -> Result<Endpoint, String> {
    let (occ, feature) = text
        .rsplit_once(':')
        .ok_or_else(|| format!("expected occurrence:feature in {text}"))?;
    let &i = occurrences
        .get(occ)
        .ok_or_else(|| format!("unknown seam occurrence {occ}"))?;
    let selected = by_def[&scene.occurrences[i].definition]
        .names
        .get(feature)
        .ok_or_else(|| format!("unknown authored seam endpoint {text}"))?;
    let [cycle] = selected.as_slice() else {
        return Err(format!("seam endpoint {text} selects multiple physical rims"));
    };
    Ok((i, *cycle))
}

fn world_rim(cycle: &[u32], offset: u32) -> Vec<u32> {
    cycle.iter().map(|v| offset + v).collect()
}

fn coordinate_scale(mesh: &ShellMesh, placement: &PlacedSheet, cycle: &[u32]) -> f64 {
    cycle
        .iter()
        .fold(placement.pose.origin.to_vec().abs_max().max(1.), |s, &v| {
            s.max(mesh.points[v as usize].to_vec().abs_max())
        })
}

// Bin lookup bounds the work for long rims. Neighbours must correspond
// uniquely in both directions; equally plausible matches are never ordered by ID.
fn match_rims(a: &[u32], b: &[u32], points: &[Point3], scale: f64) -> Result<Vec<(u32, u32)>, String> {
    if a.len() != b.len() {
        return Err(format!(
            "nonconforming rim node counts {} and {}",
            a.len(),
            b.len()
        ));
    }
    let scale = a.iter().chain(b).fold(scale.max(1.), |s, &i| {
        s.max(points[i as usize].to_vec().abs_max())
    });
    let epsilon = 16. * f64::EPSILON * scale;
    // The join accounts for floating point evaluation of a rigid transform.
    // Never let large world coordinates turn this into a CAD-gap repair.
    if epsilon > tol::LINEAR / 100. {
        return Err("world coordinate roundoff is too large to certify the seam".into());
    }
    let bin = |p: Point3| {
        [
            (p.x / epsilon).floor() as i64,
            (p.y / epsilon).floor() as i64,
            (p.z / epsilon).floor() as i64,
        ]
    };
    let mut buckets = BTreeMap::<[i64; 3], Vec<usize>>::new();
    for (i, &v) in b.iter().enumerate() {
        buckets.entry(bin(points[v as usize])).or_default().push(i);
    }
    let mut order = Vec::with_capacity(a.len());
    let mut seen = BTreeSet::new();
    for &v in a {
        let p = points[v as usize];
        let [x, y, z] = bin(p);
        let mut found = None;
        for i in x - 1..=x + 1 {
            for j in y - 1..=y + 1 {
                for k in z - 1..=z + 1 {
                    if let Some(ids) = buckets.get(&[i, j, k]) {
                        for &q in ids {
                            if p.distance_sq(points[b[q] as usize]) <= epsilon * epsilon
                                && found.replace(q).is_some()
                            {
                                return Err(format!("ambiguous seam node match at {v}"));
                            }
                        }
                    }
                }
            }
        }
        let q =
            found.ok_or_else(|| format!("noncoincident seam node {v} at roundoff bound {epsilon:e} mm"))?;
        if !seen.insert(q) {
            return Err(format!("seam node {v} has a non-bijective match"));
        }
        order.push(q);
    }
    for (&i, &j) in order.iter().zip(order.iter().cycle().skip(1)) {
        if i != (j + 1) % b.len() {
            return Err("seam must have opposite, matching directed mesh edges".into());
        }
    }
    Ok(a.iter().copied().zip(order.into_iter().map(|i| b[i])).collect())
}

fn component(links: &mut [usize], mut i: usize) -> usize {
    while links[i] != i {
        links[i] = links[links[i]];
        i = links[i];
    }
    i
}

fn normal(p: &[Point3], tri: [u32; 3]) -> Vec3 {
    let [a, b, c] = tri.map(|v| p[v as usize]);
    (b - a).cross(c - a)
}

// Looking along the same welded edge, the adjacent third vertices may lie on
// opposite sides in a plane (a flat insert), or form a finite dihedral angle.
// Same-side co-normals in one plane place both triangles on top of each other.
fn folded_back([a, b, c, d]: [Point3; 4], transform_scale: f64) -> bool {
    let edge = b - a;
    let ca = c - a;
    let da = d - a;
    let nc = edge.cross(ca);
    let nd = edge.cross(da);
    let scale = [a, b, c, d]
        .iter()
        .fold(transform_scale.max(1.), |s, p| s.max(p.to_vec().abs_max()));
    let epsilon = (16. * f64::EPSILON * scale).min(tol::LINEAR / 100.);
    nc.dot(nd) > 0. && nc.dot(da).abs() <= epsilon * nc.length() && nd.dot(ca).abs() <= epsilon * nd.length()
}

pub(super) fn check_budget(nodes: u64, elements: u64) -> Result<(), String> {
    if nodes > 600000 || elements > 1000000 {
        return Err(format!(
            "explicit assembly realization needs {nodes} nodes and {elements} S3 elements before joining; budget is 600000 nodes and 1000000 elements"
        ));
    }
    Ok(())
}

pub(super) fn realize(scene: &Scene, seams: &[(String, String)]) -> Result<Model, String> {
    let mut node_count = 0usize;
    let mut element_count = 0usize;
    let mut occurrences = BTreeMap::new();
    let mut offsets = vec![];
    let mut definitions = BTreeSet::new();
    if scene.occurrences.is_empty() {
        return Err("no physical sheet occurrences to realize".into());
    }
    for (i, occ) in scene.occurrences.iter().enumerate() {
        let mesh = scene
            .definitions
            .get(occ.definition)
            .ok_or_else(|| format!("missing definition for {}", occ.name))?;
        if occurrences.insert(occ.name.as_str(), i).is_some() {
            return Err(format!("duplicate occurrence {}", occ.name));
        }
        offsets.push(node_count);
        node_count = node_count.saturating_add(mesh.points.len());
        element_count = element_count.saturating_add(mesh.triangles.len());
        definitions.insert(occ.definition);
    }
    check_budget(node_count as u64, element_count as u64)?;
    let mut by_def = BTreeMap::new();
    for d in definitions {
        by_def.insert(d, rims(&scene.definitions[d])?);
    }
    let mut world = Vec::with_capacity(node_count);
    for occ in &scene.occurrences {
        for &p in &scene.definitions[occ.definition].points {
            let q = occ.pose.point_to_world(p);
            if !q.is_finite() {
                return Err(format!("nonfinite world node on {}", occ.name));
            }
            world.push(q);
        }
    }
    // Only declared pairs share an ID. Nodes with coincident positions elsewhere
    // retain their own IDs. Each accepted rim participates in exactly one seam.
    let mut merged: Vec<u32> = (0..node_count as u32).collect();
    let mut joined = BTreeSet::new();
    let mut seam_edges = Vec::new();
    for (index, (left, right)) in seams.iter().enumerate() {
        let endpoints = [
            endpoint(left, &occurrences, scene, &by_def)?,
            endpoint(right, &occurrences, scene, &by_def)?,
        ];
        let [(i, a), (j, b)] = endpoints;
        if i == j {
            return Err(format!("{left} and {right} belong to the same occurrence"));
        }
        for ep in endpoints {
            if !joined.insert(ep) {
                return Err(format!("reused or overlapping seam rim in {left} and {right}"));
            }
        }
        let (p, q) = (&scene.occurrences[i], &scene.occurrences[j]);
        let a = &by_def[&p.definition].cycles[a];
        let b = &by_def[&q.definition].cycles[b];
        let scale = coordinate_scale(&scene.definitions[p.definition], p, a).max(coordinate_scale(
            &scene.definitions[q.definition],
            q,
            b,
        ));
        let matched = match_rims(
            &world_rim(a, offsets[i] as u32),
            &world_rim(b, offsets[j] as u32),
            &world,
            scale,
        )
        .map_err(|e| format!("seam {left} to {right}: {e}"))?;
        for (&(u, _), &(v, _)) in matched.iter().zip(matched.iter().cycle().skip(1)) {
            seam_edges.push((u, v, index, scale));
        }
        for (u, v) in matched {
            merged[u.max(v) as usize] = u.min(v);
        }
    }
    let mut points = Vec::with_capacity(node_count);
    for i in 0..node_count {
        let root = merged[i] as usize;
        merged[i] = if root == i {
            points.push(world[i]);
            (points.len() - 1) as u32
        } else {
            merged[root]
        };
    }
    let mut triangles = Vec::with_capacity(scene.occurrences.len());
    let mut unique = Vec::with_capacity(element_count);
    let mut sets = vec![];
    let mut aliases = vec![];
    let mut targets = BTreeMap::new();
    for (i, occ) in scene.occurrences.iter().enumerate() {
        let mesh = &scene.definitions[occ.definition];
        let topo = &by_def[&occ.definition];
        let offset = offsets[i] as u32;
        let global = |v: u32| merged[(offset + v) as usize];
        let mut cells = Vec::with_capacity(mesh.triangles.len());
        for &tri in &mesh.triangles {
            let ids = tri.map(global);
            let before = normal(&world, tri.map(|v| offset + v));
            let after = normal(&points, ids);
            let dot = before.dot(after);
            if !dot.is_finite() || dot <= 0. {
                return Err(format!("join degenerates or reverses a cell in {}", occ.name));
            }
            cells.push(ids);
            let mut sorted = ids;
            sorted.sort_unstable();
            unique.push(sorted);
        }
        triangles.push(cells);
        for (k, cycle) in topo.cycles.iter().enumerate() {
            if !joined.contains(&(i, k)) {
                sets.push((
                    format!("L{}", sets.len()),
                    cycle.iter().copied().map(global).collect::<Vec<_>>(),
                ));
            }
        }
        for (name, cycles) in &topo.names {
            if cycles.iter().any(|&k| joined.contains(&(i, k))) {
                continue;
            }
            let alias = format!("R{}", aliases.len());
            let ids = cycles
                .iter()
                .flat_map(|&k| topo.cycles[k].iter().copied().map(global))
                .collect();
            targets.insert(format!("{}:{name}", occ.name), alias.clone());
            aliases.push((alias, ids));
        }
    }
    unique.sort_unstable();
    if unique.windows(2).any(|w| w[0] == w[1]) {
        return Err("duplicate S3 element after seam realization".into());
    }
    drop(unique);
    // Independent incidence check on the assembled IDs. Every welded edge must
    // now have two opposite uses and the other free cycles must remain identical.
    let mut welded: BTreeMap<_, _> = seam_edges
        .into_iter()
        .map(|(u, v, index, scale)| {
            let a = merged[u as usize];
            let b = merged[v as usize];
            ((a.min(b), a.max(b)), (index, scale))
        })
        .collect();
    let mut free = free_edges(
        triangles.iter().flatten().copied(),
        element_count,
        |a, b, c, d| {
            if let Some((index, scale)) = welded.remove(&(a, b))
                && folded_back([a, b, c, d].map(|v| points[v as usize]), scale)
            {
                let (left, right) = &seams[index];
                return Err(format!(
                    "seam {left} to {right} folds back onto the same side of edge {a},{b}"
                ));
            }
            Ok(())
        },
    )?;
    if !welded.is_empty() {
        return Err("welded edge lacks two incident cells".into());
    }

    for (_, cycle) in &sets {
        for (&a, &b) in cycle.iter().zip(cycle.iter().cycle().skip(1)) {
            if free.remove(&a) != Some(b) {
                return Err("open rim incidence changed after seam realization".into());
            }
        }
    }
    if !free.is_empty() {
        return Err("unexpected free edges after seam realization".into());
    }
    let loops = sets.len();
    sets.extend(aliases);
    Ok(Model {
        points,
        triangles,
        sets,
        loops,
        targets,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_math::{Frame, UnitVec3};

    fn annulus(outer: f64, inner: f64) -> ShellMesh {
        let points = [outer, inner]
            .into_iter()
            .flat_map(|r| [(-r, -r), (r, -r), (r, r), (-r, r)].map(|(x, y)| Point3::new(x, y, 0.)))
            .collect();
        let mut triangles = vec![];
        for i in 0..4 {
            let j = (i + 1) % 4;
            triangles.extend([[i, j, j + 4], [i, j + 4, i + 4]]);
        }
        ShellMesh {
            points,
            triangles,
            // The input sets intentionally use the same CAD winding for the
            // outer and hole. Their oriented free triangle edges differ.
            sets: vec![
                ("OUTER".into(), vec![0, 1, 2, 3]),
                ("CUT_hole".into(), vec![4, 5, 6, 7]),
            ],
            loops: 2,
            material: [210000., 0.3, 1.],
        }
    }

    fn scene() -> Scene {
        let parts = vec![annulus(2., 1.), annulus(1., 0.5)];
        let pose = Frame::from_zx(Point3::new(13., 21., 3.), UnitVec3::Z, Vec3::Y).unwrap();
        let mut base = Frame::WORLD;
        base.origin = pose.origin;
        Scene {
            definitions: parts,
            occurrences: vec![
                PlacedSheet {
                    name: "base".into(),
                    definition: 0,
                    pose: base,
                },
                PlacedSheet {
                    name: "insert".into(),
                    definition: 1,
                    pose,
                },
            ],
        }
    }
    fn seam() -> (String, String) {
        ("base:hole".into(), "insert:@outer".into())
    }

    fn refuses(s: &Scene, seams: &[(String, String)], expected: &str) {
        let Err(reason) = realize(s, seams) else {
            panic!("expected {expected}")
        };
        assert!(reason.contains(expected), "{reason}");
    }

    #[test]
    fn sewn_rotated_insert_has_two_remaining_cad_bound_rims() {
        let s = scene();
        let model = realize(&s, &[seam()]).unwrap();
        assert_eq!(
            (
                model.points.len(),
                model.triangles[0].len(),
                model.triangles[1].len(),
                model.loops
            ),
            (12, 8, 8, 2)
        );
        assert_eq!(
            model.targets.keys().cloned().collect::<Vec<_>>(),
            ["base:@outer", "insert:hole"]
        );
        let [left, right] = [&model.triangles[0], &model.triangles[1]];
        let ids = |tris: &Vec<[u32; 3]>| tris.iter().flatten().copied().collect::<BTreeSet<u32>>();
        let shared = ids(left)
            .intersection(&ids(right))
            .copied()
            .collect::<BTreeSet<_>>();
        assert_eq!(shared, BTreeSet::from([4, 5, 6, 7]));
        assert_eq!(model.sets.len(), 4);
        assert!(
            model
                .sets
                .iter()
                .all(|(_, ids)| ids.len() == 4 && ids.iter().all(|v| !shared.contains(v)))
        );
        // Swapping the endpoint declaration preserves world IDs and every cell.
        let (a, b) = seam();
        let opposite = realize(&s, &[(b, a)]).unwrap();
        assert_eq!(opposite.points, model.points);
        assert_eq!(opposite.triangles, model.triangles);
    }

    #[test]
    fn separated_reused_and_misoriented_rims_are_refused() {
        let mut s = scene();
        refuses(&s, &[], "disconnected");
        refuses(
            &s,
            &[("base:typo".into(), "insert:@outer".into())],
            "unknown authored seam endpoint",
        );
        refuses(&s, &[seam(), seam()], "reused or overlapping");
        s.definitions[0].sets.push(("CUT_alias".into(), vec![6, 5, 4, 7]));
        refuses(
            &s,
            &[seam(), ("base:alias".into(), "insert:hole".into())],
            "reused or overlapping",
        );
        s.definitions[0].sets.push(("CUT_both".into(), (0..8).collect()));
        refuses(
            &s,
            &[("base:both".into(), "insert:@outer".into())],
            "multiple physical rims",
        );
        let model = realize(&s, &[seam()]).unwrap();
        assert!(!model.targets.contains_key("base:both") && !model.targets.contains_key("base:alias"));
        s.occurrences[1].pose.origin.z += 1e-9;
        refuses(&s, &[seam()], "noncoincident");
        s.occurrences[1].pose.origin.z = s.occurrences[0].pose.origin.z;
        for tri in &mut s.definitions[1].triangles {
            tri.swap(0, 1);
        }
        refuses(&s, &[seam()], "opposite, matching directed mesh edges");
    }

    #[test]
    fn only_explicit_pairs_merge_even_when_other_nodes_coincide() {
        let mut s = scene();
        // Return the insert's unjoined rim to the same location as the
        // outer base rim via an elevated intermediate ring.
        let mut insert = annulus(1., 2.);
        let mut mid = annulus(1.5, 0.5).points[..4].to_vec();
        for p in &mut mid {
            p.z = 1.;
        }
        insert.points.extend(mid);
        let mut second = Vec::new();
        for tri in &mut insert.triangles {
            second.push(tri.map(|n| if n < 4 { n + 8 } else { n }));
            *tri = tri.map(|n| if n >= 4 { n + 4 } else { n });
        }
        insert.triangles.extend(second);
        s.definitions[1] = insert;
        let model = realize(&s, &[seam()]).unwrap();
        let base = &model.sets[0].1;
        let insert = &model.sets[1].1;
        for &v in base {
            assert!(
                insert
                    .iter()
                    .any(|&w| v != w && model.points[v as usize] == model.points[w as usize])
            );
        }
    }

    #[test]
    fn coplanar_foldback_refused_but_resolved_shallow_dihedral_accepted() {
        let mut s = scene();
        s.definitions[1] = annulus(1., 2.);
        refuses(&s, &[seam()], "folds back onto the same side");
        for p in &mut s.definitions[1].points[4..] {
            p.z = 1e-9;
        }
        assert!(realize(&s, &[seam()]).is_ok());
    }

    #[test]
    fn duplicate_cells_and_ambiguous_matches_are_refused() {
        let mut s = scene();
        for m in &mut s.definitions {
            m.triangles = vec![[0, 1, 2], [0, 2, 3]];
            m.points = annulus(1., 0.5).points[..4].to_vec();
            m.sets.truncate(1);
            m.loops = 1;
        }
        s.occurrences[1].pose = s.occurrences[0].pose;
        for tri in &mut s.definitions[1].triangles {
            tri.swap(0, 1);
        }
        refuses(
            &s,
            &[("base:@outer".into(), "insert:@outer".into())],
            "duplicate S3 element",
        );
        let p = Point3::new(1., 2., 0.);
        let points = [p, p, Point3::new(0., 0., 0.), p, p, Point3::new(0., 0., 0.)];
        assert!(
            match_rims(&[0, 1, 2], &[3, 4, 5], &points, 1.)
                .unwrap_err()
                .contains("ambiguous")
        );
    }

    #[test]
    fn expansion_budget_checked_before_rim_processing() {
        let mut s = scene();
        s.definitions[0].points.resize(10001, Point3::ORIGIN);
        for i in 2..62 {
            s.occurrences.push(PlacedSheet {
                name: format!("copy{i}"),
                definition: 0,
                pose: Frame::WORLD,
            });
        }
        refuses(&s, &[], "budget is 600000 nodes");
    }
}
