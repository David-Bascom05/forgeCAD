//! Read the standalone S3 static decks emitted by the sheet and conforming assembly exporters.
//! All state comes from the deck. CalculiX itself does not assign physical units.
use forge_math::{Point3, Vec3};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    fs::File,
    io::{BufRead, BufReader},
    path::Path,
};

struct Input<R> {
    reader: R,
    line: String,
    number: usize,
}

impl<R: BufRead> Input<R> {
    fn advance(&mut self) -> Result<(), String> {
        loop {
            self.line.clear();
            if self.reader.read_line(&mut self.line).map_err(|e| e.to_string())? == 0 {
                return Ok(());
            }
            self.number += 1;
            let s = self.line.trim();
            if !s.is_empty() && !s.starts_with("**") {
                return Ok(());
            }
        }
    }

    fn data(&self) -> bool {
        !self.line.is_empty() && !self.line.trim_start().starts_with('*')
    }

    fn at(&self, card: &str) -> bool {
        self.line
            .split(',')
            .next()
            .unwrap_or("")
            .trim()
            .eq_ignore_ascii_case(card)
    }

    // Require exactly the supported options. CalculiX can legally interpret further
    // options, so ignoring even a single one could give a different physical model.
    fn card<const N: usize>(&mut self, name: &str, keys: [&str; N]) -> Result<[String; N], String> {
        if !self.at(name) {
            return Err(format!("expected {name}, found {}", self.line.trim()));
        }
        let mut values = [(); N].map(|_| String::new());
        for opt in self.line.split(',').skip(1) {
            let (k, v) = opt
                .split_once('=')
                .ok_or_else(|| format!("unsupported option {} on {name}", opt.trim()))?;
            let i = keys
                .iter()
                .position(|key| key.eq_ignore_ascii_case(k.trim()))
                .ok_or_else(|| format!("unsupported option {} on {name}", k.trim()))?;
            let v = v.trim();
            if !values[i].is_empty()
                || v.is_empty()
                || v.len() > 80
                || !v.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
            {
                return Err(format!("invalid or duplicate {} on {name}", keys[i]));
            }
            values[i] = v.to_ascii_uppercase();
        }
        if let Some(i) = values.iter().position(String::is_empty) {
            return Err(format!("missing {} on {name}", keys[i]));
        }
        self.advance()?;
        Ok(values)
    }
}

fn fields<const N: usize>(s: &str) -> Result<[&str; N], String> {
    let mut it = s.split(',').map(str::trim);
    let parts = [(); N].map(|_| it.next().unwrap_or(""));
    if parts.contains(&"") || it.next().is_some() {
        return Err(format!("expected {N} data fields"));
    }
    Ok(parts)
}

fn id(s: &str) -> Result<u32, String> {
    s.parse::<u32>()
        .ok()
        .filter(|&n| n > 0 && n <= i32::MAX as u32 && s.len() <= 10 && s.bytes().all(|c| c.is_ascii_digit()))
        .ok_or_else(|| format!("invalid solver identifier {s}"))
}

fn real(s: &str) -> Result<f64, String> {
    if s.len() <= 20
        && let Ok(v) = s.parse::<f64>()
        && v.is_finite()
    {
        let mantissa = s.split(['e', 'E']).next().unwrap_or("");
        if v != 0. || !mantissa.bytes().any(|c| (b'1'..=b'9').contains(&c)) {
            return Ok(v);
        }
    }
    Err(format!("invalid 20-character solver real field {s}"))
}

struct Boundaries {
    /// Boundary node ID to physical cycle index.
    cycle: BTreeMap<u32, usize>,
    sizes: Vec<usize>,
}

impl Boundaries {
    fn check_set(&self, name: &str, members: &BTreeSet<u32>) -> Result<(), String> {
        if members.is_empty() {
            return Err(format!("empty node set {name}"));
        }
        let mut counts = BTreeMap::new();
        for v in members {
            let k = self
                .cycle
                .get(v)
                .ok_or_else(|| format!("{name} contains non-boundary node {v}"))?;
            *counts.entry(*k).or_insert(0) += 1;
        }
        if name == "OUTER" && counts.len() != 1 {
            return Err("OUTER must contain one complete rim".into());
        }
        if counts.iter().any(|(k, n)| self.sizes[*k] != *n) {
            return Err(format!("{name} contains a partial rim"));
        }
        Ok(())
    }
}

fn root(parents: &mut [usize], mut i: usize) -> usize {
    while parents[i] != i {
        parents[i] = parents[parents[i]];
        i = parents[i];
    }
    i
}

fn join(parents: &mut [usize], a: usize, b: usize) {
    let a = root(parents, a);
    let b = root(parents, b);
    parents[a.max(b)] = a.min(b);
}

fn next_corner(corner: usize) -> usize {
    3 * (corner / 3) + (corner + 1) % 3
}

// Joining the two triangle fans at a single node without sharing an edge makes
// a pinched surface. A connected triangle mesh can still have that fault.
fn boundaries(triangles: &[[u32; 3]], node_count: usize, assembly: bool) -> Result<Boundaries, String> {
    if triangles.is_empty() {
        return Err("empty element set".into());
    }
    // All connectivity IDs already resolved against the node table during parsing.
    // Check coverage in a compact array before allocating the full edge-use table.
    let mut used: Vec<u32> = triangles.iter().flatten().copied().collect();
    used.sort_unstable();
    used.dedup();
    if used.len() != node_count {
        return Err("mesh contains unused nodes".into());
    }
    drop(used);
    let mut edges = Vec::with_capacity(triangles.len() * 3);
    for (index, &[a, b, c]) in triangles.iter().enumerate() {
        for (j, (u, v)) in [(a, b), (b, c), (c, a)].into_iter().enumerate() {
            edges.push((u.min(v), u.max(v), u < v, index * 3 + j));
        }
    }
    edges.sort_unstable();
    let mut parent: Vec<usize> = (0..triangles.len()).collect();
    let mut fans = assembly.then(|| (0..3 * triangles.len()).collect::<Vec<usize>>());
    let mut next = BTreeMap::new();
    let mut edge_count = 0;
    for uses in edges.chunk_by(|a, b| a.0 == b.0 && a.1 == b.1) {
        edge_count += 1;
        let (lo, hi, forward, i) = uses[0];
        match uses {
            [_] => {
                let (a, b) = if forward { (lo, hi) } else { (hi, lo) };
                if next.insert(a, b).is_some() {
                    return Err(format!("branching shell rim at node {a}"));
                }
            }
            [_, other] if forward != other.2 => {
                let j = other.3;
                join(&mut parent, i / 3, j / 3);
                if let Some(fans) = &mut fans {
                    join(fans, i, next_corner(j));
                    join(fans, next_corner(i), j);
                }
            }
            _ => return Err(format!("nonmanifold or incoherently oriented S3 edge {lo},{hi}")),
        }
    }
    if (0..parent.len()).any(|i| root(&mut parent, i) != 0) {
        return Err("disconnected sheet".into());
    }
    // Incidence unions always join corners at the same node. Each independent fan
    // has exactly one root, so having more roots than used nodes proves a pinch.
    if let Some(fans) = fans {
        let roots = fans
            .iter()
            .enumerate()
            .filter_map(|(i, &p)| (p == i).then_some(i));
        if roots.clone().count() != node_count {
            let mut seen = BTreeSet::new();
            for i in roots {
                let node = triangles[i / 3][i % 3];
                if !seen.insert(node) {
                    return Err(format!("disconnected S3 fan at node {node}"));
                }
            }
        }
    }
    let mut sizes = vec![];
    let mut cycle = BTreeMap::new();
    while let Some((&start, _)) = next.first_key_value() {
        let mut node = start;
        let mut count = 0;
        loop {
            cycle.insert(node, sizes.len());
            count += 1;
            node = next.remove(&node).ok_or("open or intersecting sheet rim")?;
            if node == start {
                break;
            }
        }
        sizes.push(count);
    }
    if sizes.is_empty()
        || (!assembly && node_count as i64 - edge_count + triangles.len() as i64 != 2 - sizes.len() as i64)
    {
        return Err("sheet topology disagrees with its boundary cycles".into());
    }
    Ok(Boundaries { cycle, sizes })
}

struct Mesh {
    nodes: BTreeMap<u32, Point3>,
    elements: usize,
    regions: BTreeMap<String, usize>,
    sets: BTreeMap<String, BTreeSet<u32>>,
    rims: usize,
}

fn mesh<R: BufRead>(input: &mut Input<R>, assembly: bool) -> Result<Mesh, String> {
    input.card("*NODE", [])?;
    let mut nodes = BTreeMap::new();
    while input.data() {
        let [n, x, y, z] = fields(&input.line)?;
        let n = id(n)?;
        if nodes
            .insert(n, Point3::new(real(x)?, real(y)?, real(z)?))
            .is_some()
        {
            return Err(format!("duplicate node {n}"));
        }
        input.advance()?;
    }
    let mut elems = BTreeSet::new();
    let mut triangles = vec![];
    let mut regions = BTreeMap::new();
    loop {
        let start = triangles.len();
        let [kind, elset] = input.card("*ELEMENT", ["TYPE", "ELSET"])?;
        if kind != "S3" {
            return Err(format!("unsupported element type {kind}"));
        }
        while input.data() {
            let [n, a, b, c] = fields(&input.line)?;
            let n = id(n)?;
            if !elems.insert(n) {
                return Err(format!("duplicate element {n}"));
            }
            let tri = [id(a)?, id(b)?, id(c)?];
            let point = |v: u32| {
                nodes
                    .get(&v)
                    .copied()
                    .ok_or_else(|| format!("element {n} references missing node {v}"))
            };
            let [a, b, c] = tri;
            let p = point(a)?;
            let normal = (point(b)? - p).cross(point(c)? - p);
            if normal == Vec3::ZERO || !normal.is_finite() {
                return Err(format!("degenerate S3 element {n}"));
            }
            triangles.push(tri);
            input.advance()?;
        }
        if triangles.len() == start {
            return Err("empty element set".into());
        }
        if regions.insert(elset.clone(), triangles.len() - start).is_some() {
            return Err(format!("duplicate element set {elset}"));
        }
        if !assembly || !input.at("*ELEMENT") {
            break;
        }
    }
    let boundary = boundaries(&triangles, nodes.len(), assembly)?;
    let mut sets = BTreeMap::new();
    let mut covered = BTreeSet::new();
    while input.at("*NSET") {
        let [name] = input.card("*NSET", ["NSET"])?;
        if !name.as_bytes()[0].is_ascii_alphabetic() {
            return Err(format!("node set {name} must start with an ASCII letter"));
        }
        let mut members = BTreeSet::new();
        while input.data() {
            if input.line.split(',').nth(16).is_some() {
                return Err(format!("node set {name} exceeds 16 identifiers per line"));
            }
            for s in input.line.split(',') {
                let v = id(s.trim())?;
                if !nodes.contains_key(&v) {
                    return Err(format!("{name} references missing node {v}"));
                }
                if !members.insert(v) {
                    return Err(format!("duplicate node {v} in {name}"));
                }
            }
            input.advance()?;
        }
        boundary.check_set(&name, &members)?;
        covered.extend(members.iter().copied());
        if sets.insert(name.clone(), members).is_some() {
            return Err(format!("duplicate node set {name}"));
        }
    }
    if (!assembly && !sets.contains_key("OUTER")) || covered.len() != boundary.cycle.len() {
        return Err("node sets omit shell rims".into());
    }
    Ok(Mesh {
        nodes,
        elements: triangles.len(),
        regions,
        sets,
        rims: boundary.sizes.len(),
    })
}

#[derive(Default)]
struct Wrench {
    sum: [f64; 6],
    compensation: [f64; 6],
}

impl Wrench {
    // Preserve small serialized forces between large opposing terms.
    fn add(&mut self, point: Point3, force: Vec3) {
        let m = point.to_vec().cross(force);
        for (i, v) in [force.x, force.y, force.z, m.x, m.y, m.z].into_iter().enumerate() {
            let a = self.sum[i];
            let t = a + v;
            self.compensation[i] += if a.abs() >= v.abs() {
                (a - t) + v
            } else {
                (v - t) + a
            };
            self.sum[i] = t;
        }
    }
    fn values(&self) -> Result<[f64; 6], String> {
        let values = std::array::from_fn(|i| self.sum[i] + self.compensation[i]);
        if values.iter().any(|v| !v.is_finite()) {
            return Err("nonfinite integrated force or moment".into());
        }
        Ok(values)
    }
}

fn sections<R: BufRead>(
    input: &mut Input<R>,
    regions: &BTreeMap<String, usize>,
    assembly: bool,
) -> Result<String, String> {
    let mut materials = BTreeMap::new();
    loop {
        let [material] = input.card("*MATERIAL", ["NAME"])?;
        input.card("*ELASTIC", [])?;
        let [e, nu] = fields(&input.line)?;
        let (e, nu) = (real(e)?, real(nu)?);
        if !(e > 0. && nu > -1. && nu < 0.5) {
            return Err("invalid isotropic elastic material".into());
        }
        if materials.insert(material.clone(), (e, nu)).is_some() {
            return Err(format!("duplicate material {material}"));
        }
        input.advance()?;
        if !assembly || !input.at("*MATERIAL") {
            break;
        }
    }
    let mut sections = BTreeMap::new();
    let mut used = BTreeSet::new();
    loop {
        let [region, stock] = input.card("*SHELL SECTION", ["ELSET", "MATERIAL"])?;
        if !regions.contains_key(&region) || !materials.contains_key(&stock) {
            return Err("shell section references unknown element set or material".into());
        }
        let thickness = real(input.line.trim())?;
        if thickness <= 0. {
            return Err("nonpositive shell thickness".into());
        }
        used.insert(stock.clone());
        if sections.insert(region.clone(), (stock, thickness)).is_some() {
            return Err(format!("duplicate shell section for {region}"));
        }
        input.advance()?;
        if !assembly || !input.at("*SHELL SECTION") {
            break;
        }
    }
    if let Some(region) = regions.keys().find(|k| !sections.contains_key(*k)) {
        return Err(format!("missing shell section for {region}"));
    }
    if let Some(material) = materials.keys().find(|k| !used.contains(*k)) {
        return Err(format!("unused material {material}"));
    }
    let mut report = String::new();
    for (name, (e, nu)) in &materials {
        writeln!(report, "material {name} E {e} MPa, Poisson {nu}").unwrap();
    }
    for (region, (mat, thickness)) in &sections {
        if assembly {
            writeln!(
                report,
                "region {region} S3 triangles {} material {mat} shell thickness {thickness} mm",
                regions[region]
            )
            .unwrap();
        } else {
            writeln!(report, "shell thickness {thickness} mm").unwrap();
        }
    }
    Ok(report)
}

fn read<R: BufRead>(input: &mut Input<R>) -> Result<String, String> {
    input.advance()?;
    input.card("*HEADING", [])?;
    let heading = input.line.trim();
    let assembly = heading.eq_ignore_ascii_case("ForgeCAD conforming shell assembly (mm, N, MPa)");
    if !assembly && !heading.eq_ignore_ascii_case("ForgeCAD shell static case (mm, N, MPa)") {
        return Err(
            "expected ForgeCAD shell static case or conforming shell assembly heading declaring mm, N, MPa"
                .into(),
        );
    }
    input.advance()?;
    let model = mesh(input, assembly)?;
    let sections = sections(input, &model.regions, assembly)?;
    input.card("*BOUNDARY", [])?;
    let mut fixed_sets = BTreeSet::new();
    let mut fixed = BTreeSet::new();
    while input.data() {
        let [set, first, last] = fields(&input.line)?;
        let set = set.to_ascii_uppercase();
        if [first, last] != ["1", "3"] {
            return Err("expected fixed translational DOFs 1 through 3".into());
        }
        let ids = model
            .sets
            .get(&set)
            .ok_or_else(|| format!("unknown support node set {set}"))?;
        if ids.iter().any(|v| !fixed.insert(*v)) {
            return Err(format!("overlapping restraints in {set}"));
        }
        fixed_sets.insert(set);
        input.advance()?;
    }
    if fixed.is_empty() {
        return Err("empty supports".into());
    }
    input.card("*STEP", [])?;
    input.card("*STATIC", [])?;
    let mut loaded = BTreeMap::<u32, [Option<f64>; 3]>::new();
    if input.at("*CLOAD") {
        input.card("*CLOAD", [])?;
        while input.data() {
            let [node, dof, f] = fields(&input.line)?;
            let node = id(node)?;
            if !model.nodes.contains_key(&node) {
                return Err(format!("CLOAD references missing node {node}"));
            }
            if fixed.contains(&node) {
                return Err(format!("CLOAD on restrained node {node}"));
            }
            let dof = id(dof)?;
            if dof > 3 {
                return Err("unsupported CLOAD degree of freedom".into());
            }
            if loaded.entry(node).or_default()[(dof - 1) as usize]
                .replace(real(f)?)
                .is_some()
            {
                return Err(format!("duplicate CLOAD at node {node} DOF {dof}"));
            }
            input.advance()?;
        }
        if loaded.is_empty() {
            return Err("empty CLOAD card".into());
        }
    }
    let mut displacements = BTreeSet::new();
    let mut displ_nodes = BTreeSet::new();
    let mut reactions = BTreeSet::new();
    while input.at("*NODE PRINT") {
        let totals = input.line.split(',').skip(1).any(|v| {
            v.split('=')
                .next()
                .is_some_and(|k| k.trim().eq_ignore_ascii_case("TOTALS"))
        });
        let set = if totals {
            let [set, mode] = input.card("*NODE PRINT", ["NSET", "TOTALS"])?;
            if mode != "ONLY"
                || !input.line.trim().eq_ignore_ascii_case("RF")
                || !reactions.insert(set.clone())
            {
                return Err("invalid or repeated total reaction output".into());
            }
            set
        } else {
            let [set] = input.card("*NODE PRINT", ["NSET"])?;
            if !input.line.trim().eq_ignore_ascii_case("U") || !displacements.insert(set.clone()) {
                return Err("invalid or repeated rim displacement output".into());
            }
            set
        };
        let ids = model
            .sets
            .get(&set)
            .ok_or_else(|| format!("unknown output node set {set}"))?;
        if !totals {
            if !ids.is_disjoint(&fixed) {
                return Err(format!("loaded rim {set} overlaps a support"));
            }
            displ_nodes.extend(ids.iter().copied());
        }
        input.advance()?;
    }
    if reactions != fixed_sets || displacements.is_empty() || loaded.keys().any(|v| !displ_nodes.contains(v))
    {
        return Err("case output coverage disagrees with loaded or fixed nodes".into());
    }
    input.card("*END STEP", [])?;
    if !input.line.is_empty() {
        return Err("unsupported trailing card or data after static step".into());
    }
    let mut wrench = Wrench::default();
    for (&id, dofs) in &loaded {
        let [x, y, z] = dofs.map(|v| v.unwrap_or(0.));
        wrench.add(model.nodes[&id], Vec3::new(x, y, z));
    }
    let [fx, fy, fz, mx, my, mz] = wrench.values()?;
    let kind = if assembly {
        "conforming shell assembly"
    } else {
        "static case"
    };
    Ok(format!(
        "CalculiX S3 {kind} (mm, N, MPa)\nnodes {}\nS3 triangles {}\nphysical rims {}\nnode sets {}\n{sections}restrained nodes {}\nloaded nodes {}\nresultant N ({fx:.12e}, {fy:.12e}, {fz:.12e})\nmoment about origin N mm ({mx:.12e}, {my:.12e}, {mz:.12e})\n",
        model.nodes.len(),
        model.elements,
        model.rims,
        model.sets.len(),
        fixed.len(),
        loaded.len()
    ))
}

pub(super) fn check(path: &Path) -> Result<String, String> {
    let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut input = Input {
        reader: BufReader::new(file),
        line: String::new(),
        number: 0,
    };
    read(&mut input).map_err(|e| format!("{} line {}: {e}", path.display(), input.number))
}
