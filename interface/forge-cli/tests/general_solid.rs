//! Independent checks of the evaluated CAD boundary and of the material occupied by a Tet10 solve.
#![cfg(not(target_os = "wasi"))]

use forge_math::Vec3;
use std::{
    f64::consts::PI,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const HOUSING: &str = include_str!("../../../examples/structural/general_solid/housing.fg");
const STUDY: &str = include_str!("../../../examples/structural/general_solid/housing_study.fg");
const BRACKET: &str = include_str!("../../../examples/machined/bracket.fg");
const COLLAR: &str = include_str!("../../../examples/machined/collar.fg");

struct Project(PathBuf);
impl Project {
    fn new(tag: &str) -> Self {
        let dir =
            forge_dirs::temp_dir().join(format!("forge-general-solid-{tag}-{}", forge_dirs::process_id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn file(&self, name: &str, data: &str) -> PathBuf {
        let p = self.0.join(name);
        fs::write(&p, data).unwrap();
        p
    }
    fn imported(&self, name: &str, cad: &Path) -> PathBuf {
        let step = format!("{name}.step");
        let out = Command::new(env!("CARGO_BIN_EXE_forgecad"))
            .arg("export")
            .arg(cad)
            .arg("ap242")
            .arg("-o")
            .arg(self.0.join(&step))
            .output()
            .unwrap();
        success(out);
        self.file(
            &format!("{name}_step.fg"),
            &format!("body = import(file: \"{step}\")\n"),
        )
    }
}
impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn fea(file: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_forgecad"))
        .arg("fea")
        .arg(file)
        .args(args)
        .output()
        .unwrap()
}
fn success(r: Output) -> String {
    assert!(
        r.status.success(),
        "{}{}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
    String::from_utf8(r.stdout).unwrap()
}
fn number(s: &str, prefix: &str) -> f64 {
    s.lines()
        .find_map(|l| l.strip_prefix(prefix))
        .unwrap_or_else(|| panic!("missing {prefix} in {s}"))
        .trim()
        .parse()
        .unwrap()
}

fn ported_collar() -> String {
    format!(
        "{COLLAR}\nsketch spindle(on: xy) {{\n  bore = circle((0,0),2.5)\n}}\nclearance = cut(spindle.bore,40)\n"
    )
}

fn collar_volume() -> f64 {
    PI * (144. * 16. + 64. * 20. + 4. * (64. + 96. + 144.) / 3. - 40. * 6.25)
}

fn housing_properties() -> (f64, f64) {
    // Equal perpendicular cylinders remove a Steinmetz bicylinder twice in the subtraction.
    let volume = 36. * 24. * 16. - 11. * 12. * 8. - 4. * PI * (36. + 24.) + 16. * (2. * 2. * 2.) / 3.;
    // Four removed circular openings, and two cylinder patches hidden in the intersection.
    let area = 2. * (36. * 24. + 36. * 16. + 24. * 16.) + 2. * 8. * (11. + 12.) - 4. * PI * 4.
        + 4. * PI * (36. + 24.)
        - 16. * 4.;
    (volume, area)
}
fn assert_face_coverage(cad: &Path, check_bore_intersection: bool) {
    use forge_geom::CurveGeom;
    use std::collections::{BTreeMap, BTreeSet};
    let options = forge_lang::Options {
        dir: cad.parent().map(Path::to_owned),
        ..Default::default()
    };
    let run = forge_lang::run(&fs::read_to_string(cad).unwrap(), options, Default::default()).0;
    assert!(run.ok(), "{:?}", run.errors);
    let body = run.body.unwrap();
    let chord = if check_bore_intersection { 0.02 } else { 0.025 };
    let surface = forge_fea_lang::solid::boundary::prepare(&body, chord).unwrap();
    assert_eq!(surface.original_faces, body.face_ids().collect::<Vec<_>>());
    let owners = surface.face_of.iter().copied().collect::<BTreeSet<_>>();
    assert_eq!(owners, surface.body.face_ids().collect());
    assert_eq!(surface.triangles.len(), surface.face_of.len());
    let mut incidences = BTreeMap::<(u32, u32), (usize, i32)>::new();
    for &[a, b, c] in &surface.triangles {
        for (u, v) in [(a, b), (b, c), (c, a)] {
            assert!(u != v && (v as usize) < surface.nodes.len());
            let entry = incidences.entry((u.min(v), u.max(v))).or_default();
            entry.0 += 1;
            entry.1 += if u < v { 1 } else { -1 };
        }
    }
    assert!(incidences.values().all(|&pair| pair == (2, 0)));
    for edge in &surface.edges {
        assert_eq!(edge.nodes.len(), edge.parameters.len());
        assert!(edge.nodes.len() >= 2);
        assert!(
            edge.nodes
                .windows(2)
                .all(|p| incidences.contains_key(&(p[0].min(p[1]), p[0].max(p[1]))))
        );
    }
    if check_bore_intersection {
        // The intersecting bore walls must share their trim stations. At this chord two
        // cylinder grids used to seed distinct nodes 1 ULP apart on the same analytic trim.
        let stations = surface
            .edges
            .iter()
            .flat_map(|edge| &edge.nodes)
            .copied()
            .collect::<BTreeSet<_>>();
        for (i, &p) in surface
            .nodes
            .iter()
            .enumerate()
            .filter(|(i, _)| !stations.contains(&(*i as u32)))
        {
            for id in surface.body.edge_ids() {
                let edge = surface.body.edge(id);
                let t = edge.curve.closest(p, edge.range);
                assert!(
                    edge.curve.eval(t).distance(p) > edge.tol,
                    "unshared surface node {i} is on exact CAD edge {id:?}"
                );
            }
        }
    }
}

fn boundary(file: &Path, tol: &str, expected: (usize, usize, f64, f64)) -> (usize, f64, f64) {
    let report = success(fea(file, &["--inspect-boundary", tol]));
    let (faces, edges, v, a) = expected;
    assert_eq!(number(&report, "CAD faces ") as usize, faces);
    assert_eq!(number(&report, "CAD edges ") as usize, edges);
    let triangles = number(&report, "boundary triangles ") as usize;
    let nodes = number(&report, "boundary nodes ") as usize;
    assert!(nodes > 0 && triangles >= faces);
    assert_eq!(
        3 * triangles,
        2 * number(&report, "closed surface edges ") as usize
    );
    let cad_volume = number(&report, "CAD volume mm3 ");
    let cad_area = number(&report, "CAD area mm2 ");
    // CAD kernel quadrature on intersecting analytic surfaces is independent of these closed forms.
    assert!(
        (cad_volume - v).abs() < 1e-5 * v,
        "{file:?}: volume {cad_volume} vs {v}"
    );
    assert!(
        (cad_area - a).abs() < 1e-5 * a,
        "{file:?}: area {cad_area} vs {a}"
    );
    let surface_volume = number(&report, "surface volume mm3 ");
    let surface_area = number(&report, "surface area mm2 ");
    let ev = ((surface_volume - v) / v).abs();
    let ea = ((surface_area - a) / a).abs();
    assert!(
        ev < 0.007 && ea < 0.007,
        "{file:?} chord {tol}: volume error {ev}, area error {ea}"
    );
    (triangles, ev, ea)
}

#[test]
fn two_cross_drilled_bores_chamfered_bracket_and_revolved_collar_preserve_the_cad_boundary() {
    let p = Project::new("boundaries");
    let (hv, ha) = housing_properties();
    let bracket = format!("{BRACKET}\nlip = chamfer(edges(of: bore_h, crease: \"convex\"), 1)\n");
    // The bracket's profile area and perimeter; its bore consists of two 1 × 45° entry cones
    // and 12 mm of cylindrical wall. The collar is four cylindrical bands and a tapered shoulder.
    let perimeter =
        169. + ((20_f64 * 20.) + (15_f64 * 15.)).sqrt() + ((20_f64 * 20.) + (20_f64 * 20.)).sqrt();
    let bv = 2702. * 14. - PI * 25. * 12. - 2. * PI * (25. + 30. + 36.) / 3.;
    let ba = 2. * (2702. - PI * 36.) + perimeter * 14. + PI * 10. * 12. + 2. * PI * 11. * 2f64.sqrt();
    let collar = ported_collar();
    let cv = collar_volume();
    let ca = PI
        * (2. * (12. * 16. + 8. * 20.) + 20. * 32f64.sqrt() + 2. * (144. - 64.) + 144. + 64. - 12.5 + 200.);
    for (name, source, expected) in [
        ("housing", HOUSING, (15, 39, hv, ha)),
        ("chamfered", bracket.as_str(), (15, 37, bv, ba)),
        ("ported_collar", collar.as_str(), (10, 16, cv, ca)),
    ] {
        let native = p.file(&format!("{name}.fg"), source);
        let imported = p.imported(name, &native);
        for cad in [native, imported] {
            assert_face_coverage(&cad, name == "housing");
            let (coarse, _, _) = boundary(&cad, "0.025", expected);
            let (fine, ev, ea) = boundary(&cad, "0.00625", expected);
            assert!(fine > coarse, "{name} ignores a fourfold chord refinement");
            assert!(
                ev < 0.002 && ea < 0.002,
                "{cad:?}: refined volume error {ev}, area error {ea}"
            );
        }
    }
}

#[test]
fn empty_invalid_and_multibody_documents_never_report_a_complete_boundary() {
    let p = Project::new("guards");
    let multi = "sketch a(on: xy) {\n  r = rect(corner: (0,0), size: (8,5))\n}\nleft = extrude(a.r,3)\nsketch b(on: xy) {\n  r = rect(corner: (20,0), size: (4,5))\n}\nright = extrude(b.r,3, new: true)\n";
    let two = forge_lang::run(multi, Default::default(), Default::default()).0;
    assert!(two.ok(), "{:?}", two.errors);
    assert_eq!(two.solids.len(), 2);
    for (file, source) in [
        ("empty.fg", "# no solid"),
        ("bad.fg", "foo = hole("),
        ("multi.fg", multi),
    ] {
        let file = p.file(file, source);
        assert!(!fea(&file, &["--inspect-boundary", "0.05"]).status.success());
        let previous = p.file("last.vtk", "previous accepted volume");
        assert!(
            !fea(
                &file,
                &["--inspect-volume", "0.05", "--vtk", previous.to_str().unwrap()]
            )
            .status
            .success()
        );
        assert_eq!(fs::read_to_string(previous).unwrap(), "previous accepted volume");
    }
    let healthy = p.file("housing.fg", HOUSING);
    for chord in ["0", "-1", "nan", "inf"] {
        assert!(!fea(&healthy, &["--inspect-boundary", chord]).status.success());
    }
}

fn vtk_cells<const N: usize>(vtk: &str) -> (Vec<Vec3>, Vec<[usize; N]>) {
    let mut lines = vtk.lines();
    let points = lines
        .find(|l| l.starts_with("POINTS "))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let points = lines
        .by_ref()
        .take(points)
        .map(|row| {
            let p = row
                .split_whitespace()
                .map(|s| s.parse::<f64>().unwrap())
                .collect::<Vec<_>>();
            Vec3::new(p[0], p[1], p[2])
        })
        .collect::<Vec<_>>();
    let ncells = lines
        .find(|l| l.starts_with("CELLS "))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let cells: Vec<[usize; N]> = lines
        .by_ref()
        .take(ncells)
        .map(|row| {
            let mut ids = row.split_whitespace().map(|s| s.parse().unwrap());
            assert_eq!(ids.next(), Some(N));
            let cell = std::array::from_fn(|_| ids.next().unwrap());
            assert!(ids.next().is_none());
            cell
        })
        .collect();
    let mut used = vec![false; points.len()];
    for &node in cells.iter().flatten() {
        used[node] = true;
    }
    assert!(
        used.into_iter().all(|v| v),
        "export contains a node with no incident cell"
    );
    assert_eq!(lines.next().unwrap(), format!("CELL_TYPES {ncells}"));
    let vtk_type = match N {
        4 => "10",
        10 => "24",
        _ => unreachable!(),
    };
    assert!(lines.by_ref().take(ncells).all(|row| row == vtk_type));
    if N == 4 {
        return (points, cells);
    }
    let data = lines.by_ref().find(|l| l.starts_with("POINT_DATA ")).unwrap();
    assert_eq!(
        data.split_whitespace().nth(1).unwrap().parse::<usize>().unwrap(),
        points.len()
    );
    assert_eq!(lines.next(), Some("VECTORS displacement_mm double"));
    let u: Vec<f64> = lines
        .by_ref()
        .take(points.len())
        .flat_map(str::split_whitespace)
        .map(|v| v.parse::<f64>().unwrap())
        .collect();
    assert_eq!(u.len(), 3 * points.len());
    assert!(u.iter().all(|v| v.is_finite()) && u.iter().any(|v| v.abs() > 0.));
    (points, cells)
}

fn contains(nodes: &[Vec3; 10], p: Vec3) -> bool {
    const EDGES: [(usize, usize); 6] = [(0, 1), (1, 2), (2, 0), (0, 3), (1, 3), (2, 3)];
    // A quadratic cell lies in the convex hull of its Bernstein control points.
    let mut controls = *nodes;
    for (k, (a, b)) in EDGES.iter().copied().enumerate() {
        controls[k + 4] = nodes[k + 4] * 2. - (nodes[a] + nodes[b]) * 0.5;
    }
    if (0..3)
        .any(|d| controls.iter().all(|q| q[d] < p[d] - 1e-9) || controls.iter().all(|q| q[d] > p[d] + 1e-9))
    {
        return false;
    }
    let d_l = [-Vec3::new(1., 1., 1.), Vec3::X, Vec3::Y, Vec3::Z];
    let mut natural = Vec3::new(0.25, 0.25, 0.25);
    for _ in 0..14 {
        let l = [
            1. - natural.x - natural.y - natural.z,
            natural.x,
            natural.y,
            natural.z,
        ];
        let mut q = Vec3::ZERO;
        let mut jac = [Vec3::ZERO; 3];
        for i in 0..4 {
            q += nodes[i] * (l[i] * (2. * l[i] - 1.));
            for (j, column) in jac.iter_mut().enumerate() {
                *column += nodes[i] * (d_l[i][j] * (4. * l[i] - 1.));
            }
        }
        for (k, (a, b)) in EDGES.iter().copied().enumerate() {
            q += nodes[k + 4] * (4. * l[a] * l[b]);
            for (j, column) in jac.iter_mut().enumerate() {
                *column += nodes[k + 4] * (4. * (d_l[a][j] * l[b] + d_l[b][j] * l[a]));
            }
        }
        let diff = p - q;
        if diff.length() < 1e-8 {
            return l.iter().all(|&v| (-1e-8..=1. + 1e-8).contains(&v));
        }
        let [a, b, c] = jac;
        let det = a.dot(b.cross(c));
        if !det.is_finite() || det == 0. {
            return false;
        }
        natural += Vec3::new(diff.dot(b.cross(c)), a.dot(diff.cross(c)), a.dot(b.cross(diff))) / det;
    }
    false
}

fn assert_housing_material(in_mesh: impl Fn(Vec3) -> bool) {
    // Clearances at these independent physical locations exceed the surface chord tolerance.
    // They exercise both port directions, their intersection, blind floor and thin side wall.
    let mut witnesses = vec![
        (Vec3::new(0.5, 16.3, 12.2), true),
        (Vec3::new(1.55, 16.3, 12.2), false),
        (Vec3::new(6.7, 15.1, 7.4), true),
        (Vec3::new(6.7, 15.1, 8.6), false),
        (Vec3::new(8.2, 6.1, 5.2), false),
        (Vec3::new(23.9, 13.3, 5.1), false),
        (Vec3::new(24.1, 6.2, 5.3), false),
        (Vec3::new(24.1, 6.2, 7.8), true),
    ];
    for ix in 0..7 {
        for iy in 0..5 {
            for iz in 0..4 {
                let p = Vec3::new(
                    0.77 + ix as f64 * 5.5,
                    1.3 + iy as f64 * 5.1,
                    1.71 + iz as f64 * 3.9,
                );
                let radial = |offset: f64| (offset * offset + (p.z - 5.) * (p.z - 5.)).sqrt() - 2.;
                let x_bore = radial(p.y - 6.);
                let y_bore = radial(p.x - 24.);
                let well = (1. - p.x)
                    .max(p.x - 12.)
                    .max(10. - p.y)
                    .max(p.y - 22.)
                    .max(8. - p.z);
                if [x_bore, y_bore, well].into_iter().all(|d| d.abs() > 0.4) {
                    witnesses.push((p, x_bore > 0. && y_bore > 0. && well > 0.));
                }
            }
        }
    }
    for (point, material) in witnesses {
        assert_eq!(in_mesh(point), material, "wrong material at {point:?}");
    }
}

fn displacement_and_balance(report: &str, axis: Vec3) -> f64 {
    let vec = |key: &str| {
        let line = report
            .lines()
            .find_map(|line| line.strip_prefix(key))
            .unwrap()
            .trim();
        let fields = line
            .trim_start_matches("Vec3 { ")
            .trim_end_matches(" }")
            .split(", ")
            .map(|e| e.split_once(": ").unwrap().1.parse::<f64>().unwrap())
            .collect::<Vec<_>>();
        Vec3::new(fields[0], fields[1], fields[2])
    };
    assert!((vec("reaction N ") + axis * 1000.).length() < 1e-4);
    assert!(vec("moment imbalance N mm ").length() < 1e-3);
    assert!(number(report, "free residual N ") < 1e-4);
    let u = vec("mean loaded displacement mm ").dot(axis);
    assert!(u.is_finite() && u > 0.);
    u
}

#[test]
#[ignore = "slow tier: a whole native and STEP study, past the 2 s budget; fea-verify.yml runs it in release"]
fn native_and_step_housing_solve_in_material_and_preserve_blind_and_connected_voids() {
    let p = Project::new("physics");
    let cad = p.file("housing.fg", HOUSING);
    p.imported("housing", &cad);
    let exact = housing_properties().0;
    let imported = STUDY
        .replace("\"housing.fg\"", "\"housing_step.fg\"")
        .replace("block.side(base.section[3])", "plane_at(-1,0,0,0,14,6)")
        .replace("block.side(base.section[1])", "plane_at(1,0,0,36,14,6)");
    let formats = [("native", STUDY), ("step", imported.as_str())];
    let mut previous = [None::<(usize, f64)>; 2];
    for size in [5., 3.5] {
        let mut native_displacement = None::<f64>;
        for (index, (name, base)) in formats.iter().copied().enumerate() {
            let source = base.replace("size_mm = 5", &format!("size_mm = {size}"));
            let study = p.file(&format!("{name}.fg"), &source);
            let vtk = p.0.join("solution.vtk");
            eprintln!("{name} housing, {size} mm");
            let report = success(fea(&study, &["--vtk", vtk.to_str().unwrap()]));
            let u = displacement_and_balance(&report, Vec3::X);
            let v = number(&report, "mesh volume mm3 ");
            // u_x = a*x is an admissible displacement on this fully fixed x=0 face.
            // Minimizing its potential gives a lower bound on the work-conjugate end displacement.
            let longitudinal_modulus = 70_000. * (1. - 0.33) / ((1. + 0.33) * (1. - 2. * 0.33));
            let minimum_end_displacement = 1000. * 36. * 36. / (longitudinal_modulus * v);
            assert!(
                u >= minimum_end_displacement * (1. - 1e-8),
                "end displacement {u} < trial bound {minimum_end_displacement}"
            );
            assert!((v - exact).abs() < 0.001 * exact);
            let loaded = number(&report, "loaded area mm2 ");
            assert!((loaded - (24. * 16. - 4. * PI)).abs() < 0.4);
            let (points, cells) = vtk_cells::<10>(&fs::read_to_string(vtk).unwrap());
            for cell in &cells {
                for a in 0..4 {
                    for b in a + 1..4 {
                        let length = (points[cell[a]] - points[cell[b]]).length();
                        assert!(
                            length <= size * (1. + 32. * f64::EPSILON),
                            "{name} has a {length} mm corner edge at requested size {size}"
                        );
                    }
                }
            }
            assert_housing_material(|point| {
                cells
                    .iter()
                    .any(|cell| contains(&cell.map(|id| points[id]), point))
            });
            if let Some((n, coarse)) = previous[index] {
                assert!(cells.len() > n, "{name}: control did not refine");
                assert!(
                    ((u - coarse) / u).abs() < 0.15,
                    "{name}: displacement {coarse} to {u}"
                );
            }
            if let Some(native) = native_displacement {
                assert!(((u - native) / native).abs() < 0.04, "native {native}, STEP {u}");
            } else {
                native_displacement = Some(u);
            }
            previous[index] = Some((cells.len(), u));
        }
    }
}

#[test]
#[ignore = "slow tier: a whole native and STEP study, past the 2 s budget; fea-verify.yml runs it in release"]
fn chamfer_disqualifies_the_straight_prism_and_auto_uses_the_full_solid() {
    let p = Project::new("chamfer-solve");
    let cad = p.file(
        "bracket.fg",
        &format!("{BRACKET}\nlip = chamfer(edges(of: bore_h, crease: \"convex\"), 1)\n"),
    );
    let base = include_str!("../../../examples/machined/bracket_fea.fg");
    let authored = p.file("auto.fg", base);
    let forced = p.file("explicit.fg", &format!("{base}\nmesher = \"unstructured\"\n"));
    let explicit = success(fea(&forced, &["--mesh-signature"]));
    assert_eq!(success(fea(&authored, &["--mesh-signature"])), explicit);
    p.imported("bracket", &cad);
    let roundtrip = base
        .replace("\"bracket.fg\"", "\"bracket_step.fg\"")
        .replace("plate.side(plan.outline[9])", "plane_at(-1,0,0,0,14,7)")
        .replace("plate.side(plan.outline[1])", "plane_at(1,0,0,70,14,7)")
        .replace("bore_h.wall", "cylinder_at(0,0,1,5,38,22,7)");
    let imported = p.file("from_step.fg", &roundtrip);
    let mut native = None::<(f64, f64)>;
    for model in [&authored, &imported] {
        let vtk = p.0.join("bracket.vtk");
        let report = success(fea(model, &["--vtk", vtk.to_str().unwrap()]));
        let u = displacement_and_balance(&report, Vec3::X);
        let stress = number(&report, "probe mean axial stress MPa ");
        if let Some((reference, reference_stress)) = native {
            assert!((u - reference).abs() < 1e-10 * reference);
            assert!((stress - reference_stress).abs() < 1e-7);
        } else {
            native = Some((u, stress));
        }
        let (vertices, cells) = vtk_cells::<10>(&fs::read_to_string(vtk).unwrap());
        let in_mesh = |p: Vec3| cells.iter().any(|cell| contains(&cell.map(|i| vertices[i]), p));
        // Straight bore radius 5; upper and lower 1 mm chamfers widen the entrance to radius 6.
        for z in [0.16, 13.84] {
            assert!(
                !in_mesh(Vec3::new(40.52, 18., z)),
                "lost the bore chamfer at z={z}"
            );
            assert!(in_mesh(Vec3::new(41.4, 18., z)));
        }
        assert!(in_mesh(Vec3::new(40.52, 18., 7.)));
        assert!(!in_mesh(Vec3::new(35., 18., 7.)));
    }
}

#[test]
#[ignore = "slow tier: a whole native and STEP study, past the 2 s budget; fea-verify.yml runs it in release"]
fn axial_port_and_tapered_shoulders_survive_a_native_and_step_collar_solve() {
    assert_collar_solve("collar-solve", "");
}

#[test]
#[ignore = "slow tier: a whole native and STEP study, past the 2 s budget; fea-verify.yml runs it in release"]
fn local_sizing_on_the_collar_end_preserves_native_and_step_load_response() {
    assert_collar_solve(
        "collar-local-solve",
        "refine = \"plane_at(0,0,1,5,0,0)\"\nlocal_mm = 3\n",
    );
}

fn assert_collar_solve(tag: &str, sizing: &str) {
    let p = Project::new(tag);
    let cad = p.file("collar.fg", &ported_collar());
    let imported = p.imported("collar", &cad);
    let front = PI * (8. * 8. - 2.5 * 2.5);
    let back = PI * (12. * 12. - 2.5 * 2.5);
    let mut reference = None::<f64>;
    for part in [cad, imported] {
        let name = part.file_name().unwrap().to_str().unwrap();
        eprintln!("6 mm axial pull on {name}");
        let recipe = format!(
            "structural\npart = \"{name}\"\ndomain = \"solid\"\nmesher = \"unstructured\"\n\
             fixed = \"plane_at(0,0,-1,5,0,-40)\"\nloaded = \"plane_at(0,0,1,5,0,0)\"\n\
             force_n = (0,0,1000)\nyoung_mpa = 70000\npoisson = 0.33\nsize_mm = 6\n{sizing}"
        );
        let study = p.file("pull.fg", &recipe);
        let out = p.0.join("collar.vtk");
        let report = success(fea(&study, &["--vtk", out.to_str().unwrap()]));
        let u = displacement_and_balance(&report, Vec3::Z);
        let volume = number(&report, "mesh volume mm3 ");
        assert!((number(&report, "CAD volume mm3 ") - collar_volume()).abs() < 1e-6);
        assert!((volume - collar_volume()).abs() < 0.001 * collar_volume());
        for (prefix, expected) in [("fixed ", back), ("loaded ", front)] {
            let binding = report.lines().find(|s| s.starts_with(prefix)).unwrap();
            let (_, area) = binding.split_once(": 1 face(s), ").unwrap();
            assert!((area.trim_end_matches(" mm2").parse::<f64>().unwrap() - expected).abs() < 1e-5);
        }
        assert!((number(&report, "loaded area mm2 ") - front).abs() < 0.001 * front);
        // Uniform axial strain meets the fixed end. Uniform axial stress in the
        // radius-8 annulus, zero outside it, balances the applied end traction.
        // Their energies bound the axial compliance; allow 0.5% for curved geometry.
        let longitudinal = 70_000. * (1. - 0.33) / ((1. + 0.33) * (1. - 2. * 0.33));
        let lower = 1000. * 40. * 40. / (longitudinal * volume);
        let upper = 1000. * 40. / (70_000. * front);
        assert!(
            (lower * 0.995..=upper * 1.005).contains(&u),
            "{name}: axial displacement {u}, bounds {lower}..{upper}"
        );
        if let Some(native) = reference {
            assert!(((u - native) / native).abs() < 0.03, "native {native}, STEP {u}");
        } else {
            reference = Some(u);
        }

        let vtk = fs::read_to_string(out).unwrap();
        let (points, cells) = vtk_cells::<10>(&vtk);
        for cell in &cells {
            for a in 0..4 {
                for b in a + 1..4 {
                    let (p, q) = (points[cell[a]], points[cell[b]]);
                    let target = if !sizing.is_empty() && p.z.abs().max(q.z.abs()) < 1e-10 {
                        3.
                    } else {
                        6.
                    };
                    assert!(
                        (p - q).length() <= target * (1. + 32. * f64::EPSILON),
                        "{name}: oversized edge {p:?} {q:?}"
                    );
                }
            }
        }
        let displacements = vtk
            .split_once("VECTORS displacement_mm double\n")
            .unwrap()
            .1
            .lines();
        let mut fixed_nodes = 0;
        for (point, line) in points.iter().zip(displacements) {
            if (point.z + 40.).abs() < 1e-10 {
                assert!(line.split_whitespace().all(|s| s.parse::<f64>().unwrap() == 0.));
                fixed_nodes += 1;
            }
        }
        assert!(fixed_nodes >= 6);
        let occupied = |p| cells.iter().any(|cell| contains(&cell.map(|i| points[i]), p));
        assert_collar_material(occupied);
    }
}

fn assert_collar_material(occupied: impl Fn(Vec3) -> bool) {
    // Sweep in radius at five depths, including the cone at z=-18.4 and
    // cylindrical stock on both sides of each shoulder.
    for (z, outer) in [(-38.7, 12.), (-26.3, 8.), (-18.4, 9.6), (-13.3, 12.), (-4.1, 8.)] {
        for (x, y) in [(0.6, 0.8), (-0.8, 0.6), (0., -1.)] {
            for (r, material) in [
                (0., false),
                (2.1, false),
                (2.9, true),
                (outer - 0.5, true),
                (outer + 0.5, false),
            ] {
                let site = Vec3::new(x * r, y * r, z);
                assert_eq!(occupied(site), material, "collar material at {site:?}");
            }
        }
    }
}

#[test]
fn linear_fill_checks_material_in_a_cross_drilled_housing_and_its_step_round_trip() {
    assert_linear_fill("housing", HOUSING, housing_properties().0, "0.1", 0.001);
}

#[test]
fn linear_fill_preserves_the_native_and_step_bracket_chamfers() {
    let bracket = format!("{BRACKET}\nlip = chamfer(edges(of: bore_h, crease: \"convex\"), 1)\n");
    assert_linear_fill("bracket", &bracket, 36694.932249605285, "0.1", 0.001);
}

#[test]
fn linear_fill_preserves_the_native_and_step_collar_bore_and_cone() {
    assert_linear_fill("collar", &ported_collar(), collar_volume(), "0.02", 0.0025);
}

/// The turned hub (examples/machined/hub.fg): its cylindrical reliefs need interior splits of
/// curved facets, many in a round, before every boundary facet is recovered.
#[test]
#[ignore = "slow tier: a whole native and STEP study, past the 2 s budget; fea-verify.yml runs it in release"]
fn linear_fill_recovers_the_turned_hub_and_its_step() {
    const HUB: &str = include_str!("../../../examples/machined/hub.fg");
    assert_linear_fill("hub", HUB, 105_944.584_790_350_35, "0.1", 0.003);
}

fn assert_linear_fill(name: &str, source: &str, exact: f64, chord: &str, relative_volume_limit: f64) {
    let p = Project::new(&format!("linear-{name}"));
    let native = p.file(&format!("{name}.fg"), source);
    let imported = p.imported(name, &native);
    for geometry in [native, imported] {
        let path = p.0.join("fill.vtk");
        let info = success(fea(
            &geometry,
            &["--inspect-volume", chord, "--vtk", path.to_str().unwrap()],
        ));
        let (points, cells) = vtk_cells::<4>(&fs::read_to_string(&path).unwrap());
        assert_eq!(number(&info, "material tetrahedra ") as usize, cells.len());
        let mut volume = 0.;
        let mut faces = std::collections::BTreeMap::<[usize; 3], (usize, i32)>::new();
        for cell in &cells {
            let [a, b, c, d] = cell.map(|i| points[i]);
            let det = (b - a).dot((c - a).cross(d - a));
            let [pa, pb, pc, pd] = [a, b, c, d].map(|p| forge_math::Point3::new(p.x, p.y, p.z));
            assert!(forge_math::predicates::orient3d(pa, pb, pc, pd) > 0.);
            volume += det / 6.;
            for [i, j, k] in [[1, 2, 3], [0, 3, 2], [0, 1, 3], [0, 2, 1]] {
                let face = [cell[i], cell[j], cell[k]];
                let rev = i32::from(face[0] > face[1])
                    + i32::from(face[1] > face[2])
                    + i32::from(face[0] > face[2]);
                let mut key = face;
                key.sort_unstable();
                let entry = faces.entry(key).or_default();
                entry.0 += 1;
                entry.1 += if rev % 2 == 0 { 1 } else { -1 };
            }
        }
        assert!(
            faces
                .values()
                .all(|&(count, orientation)| count == 1 || (count == 2 && orientation == 0))
        );
        // Boundary subdivision may add coplanar facets; it must preserve the input PLC volume.
        let surface = success(fea(&geometry, &["--inspect-boundary", chord]));
        let boundary_volume = number(&surface, "surface volume mm3 ");
        assert!(
            (volume - boundary_volume).abs() < 1e-8 * exact,
            "{geometry:?}: {volume} vs {boundary_volume}"
        );
        assert!(
            (volume - exact).abs() < relative_volume_limit * exact,
            "{geometry:?}: {volume} vs {exact}"
        );
        let contains = |p: Vec3| {
            cells.iter().any(|cell| {
                let [a, b, c, d] = cell.map(|i| points[i]);
                let [b, c, d, x] = [b - a, c - a, d - a, p - a];
                let den = b.dot(c.cross(d));
                if den <= 0. {
                    return false;
                }
                let l = [x.dot(c.cross(d)), b.dot(x.cross(d)), b.dot(c.cross(x))].map(|v| v / den);
                l.iter().all(|&v| v >= -1e-9) && l.iter().sum::<f64>() <= 1. + 1e-9
            })
        };
        if name == "housing" {
            assert_housing_material(contains);
        } else if name == "collar" {
            assert_collar_material(contains);
        } else if name == "hub" {
            // z along the axis, the part in z <= 0: material in the shoulder (radius 14 to 21 at
            // z -30) and in the 1.4 mm wall between the two relief grooves (radius 15.5 to 16.9
            // at z -22.5); void on the axis, outside the shoulder, in the outer groove and in
            // the inner relief
            assert!(contains(Vec3::new(20., 0., -30.)));
            assert!(contains(Vec3::new(0., -16.2, -22.5)));
            assert!(!contains(Vec3::new(0., 0., -30.)));
            assert!(!contains(Vec3::new(-25., 0., -30.)));
            assert!(!contains(Vec3::new(17.5, 0., -22.5)));
            assert!(!contains(Vec3::new(0., 15., -23.5)));
        } else {
            assert!(!contains(Vec3::new(40.52, 18., 13.84)));
            assert!(contains(Vec3::new(40.52, 18., 7.)));
            assert!(!contains(Vec3::new(35., 18., 7.)));
        }
    }
}
