//! A robot for simulators: links with their inertials and meshes, joints of the kinds simulators
//! have natively, and its SDF (Gazebo) and MJCF (MuJoCo) text. The writers share this one model,
//! so the two exports, and URDF's, carry the same links, frames, masses and limits
//! (research/gaps/robotics-rendering-plan.md §6, §7).
//!
//! Frames: a joint's `origin` is in its parent link's frame (mm). The child link's frame is the
//! joint's frame at zero, as URDF has it. Joint values are URDF's (rad, m). Output is
//! deterministic: model order throughout, shortest round-trip number text, trig through dmath.

use super::{attr, num, nums, rpy};
use forge_math::{Frame, Point3};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// A joint kind a simulator has natively.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Revolute,
    /// A revolute joint with no limit.
    Continuous,
    Prismatic,
    Fixed,
    /// Three turning freedoms about one point.
    Ball,
    /// Two turning freedoms: `axis` then `axis2`.
    Universal,
    /// Moves in its frame's xy plane and turns about its z (MJCF: two slides and a hinge).
    Planar,
    /// A body free in space (MJCF's free joint).
    Free,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SimJoint {
    pub name: String,
    pub kind: Kind,
    pub parent: String,
    pub child: String,
    /// mm, the parent link's frame.
    pub origin: Frame,
    /// Unit, the joint's frame (the child's).
    pub axis: [f64; 3],
    pub axis2: Option<[f64; 3]>,
    /// (lo, hi): rad or m; a ball's is (0, its largest turn).
    pub limit: Option<(f64, f64)>,
    pub effort: f64,
    pub velocity: f64,
    /// (damping, friction).
    pub dynamics: Option<(f64, f64)>,
    /// Follows another joint: (leader, multiplier, offset).
    pub mimic: Option<(String, f64, f64)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SimInertial {
    /// kg.
    pub mass: f64,
    /// m, the link's frame.
    pub com: [f64; 3],
    /// kg m², about the com, the link's axes.
    pub inertia: [[f64; 3]; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct SimGeo {
    pub name: String,
    /// mm, the link's frame.
    pub at: Frame,
    pub shape: SimShape,
}

/// A geometry's shape: mm.
#[derive(Clone, Debug, PartialEq)]
pub enum SimShape {
    /// The mesh's path in the export (`meshes/NAME.stl`), its units mm.
    Mesh(String),
    /// Full extents along x, y, z.
    Box([f64; 3]),
    /// About z, centred.
    Cylinder {
        r: f64,
        len: f64,
    },
    Sphere(f64),
}

impl SimGeo {
    pub fn mesh(&self) -> Option<&str> {
        match &self.shape {
            SimShape::Mesh(p) => Some(p),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SimLink {
    pub name: String,
    pub inertial: Option<SimInertial>,
    pub visuals: Vec<SimGeo>,
    pub collisions: Vec<SimGeo>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SimModel {
    pub name: String,
    /// The root link first, then each link after its parent.
    pub links: Vec<SimLink>,
    pub joints: Vec<SimJoint>,
    /// Where mesh paths point: None, relative to the file (`meshes/..`); Some(NAME), the
    /// simulator's package or model path (`model://NAME/meshes/..`).
    pub package: Option<String>,
}

/// What a writer could not say in its format, said instead (each a line of the export's notes).
pub type Notes = Vec<String>;

/// m from mm.
fn m(v: f64) -> f64 {
    v / 1000.0
}

fn xyz_m(p: Point3) -> [f64; 3] {
    [m(p.x), m(p.y), m(p.z)]
}

/// A frame's quaternion (w, x, y, z), w ≥ 0 (Shepperd's method).
pub fn quat(f: &Frame) -> [f64; 4] {
    let (x, y, z) = (f.x().get(), f.y().get(), f.z().get());
    // R's columns are the axes
    let r = [[x.x, y.x, z.x], [x.y, y.y, z.y], [x.z, y.z, z.z]];
    let tr = r[0][0] + r[1][1] + r[2][2];
    let q = if tr > 0.0 {
        let s = (tr + 1.0).sqrt() * 2.0;
        [
            0.25 * s,
            (r[2][1] - r[1][2]) / s,
            (r[0][2] - r[2][0]) / s,
            (r[1][0] - r[0][1]) / s,
        ]
    } else if r[0][0] > r[1][1] && r[0][0] > r[2][2] {
        let s = (1.0 + r[0][0] - r[1][1] - r[2][2]).sqrt() * 2.0;
        [
            (r[2][1] - r[1][2]) / s,
            0.25 * s,
            (r[0][1] + r[1][0]) / s,
            (r[0][2] + r[2][0]) / s,
        ]
    } else if r[1][1] > r[2][2] {
        let s = (1.0 + r[1][1] - r[0][0] - r[2][2]).sqrt() * 2.0;
        [
            (r[0][2] - r[2][0]) / s,
            (r[0][1] + r[1][0]) / s,
            0.25 * s,
            (r[1][2] + r[2][1]) / s,
        ]
    } else {
        let s = (1.0 + r[2][2] - r[0][0] - r[1][1]).sqrt() * 2.0;
        [
            (r[1][0] - r[0][1]) / s,
            (r[0][2] + r[2][0]) / s,
            (r[1][2] + r[2][1]) / s,
            0.25 * s,
        ]
    };
    if q[0] < 0.0 { q.map(|v| -v) } else { q }
}

/// Rounded to 15 significant digits: the round-trip text of a frame's own rounding noise.
fn tidy(v: f64) -> f64 {
    if v == 0.0 || !v.is_finite() {
        return if v == 0.0 { 0.0 } else { v };
    }
    let s = format!("{v:.14e}");
    let t: f64 = s.parse().unwrap_or(v);
    if t.abs() < 1e-15 { 0.0 } else { t }
}

fn n(v: f64) -> String {
    num(tidy(v))
}

fn ns(v: &[f64]) -> String {
    nums(&v.iter().map(|x| tidy(*x)).collect::<Vec<_>>())
}

impl SimModel {
    /// Each link's frame in the model's (mm) with every joint at zero.
    pub fn link_frames(&self) -> BTreeMap<String, Frame> {
        let root = self.links.first().map(|l| l.name.clone()).unwrap_or_default();
        let mut at = BTreeMap::from([(root, Frame::WORLD)]);
        let mut grew = true;
        while grew {
            grew = false;
            for j in &self.joints {
                if at.contains_key(&j.child) {
                    continue;
                }
                if let Some(p) = at.get(&j.parent).copied() {
                    at.insert(j.child.clone(), p.compose(&j.origin));
                    grew = true;
                }
            }
        }
        at
    }

    /// The links a link's joints carry, in joint order.
    fn children(&self, p: &str) -> Vec<&SimLink> {
        self.joints
            .iter()
            .filter(|j| j.parent == p)
            .filter_map(|j| self.links.iter().find(|l| l.name == j.child))
            .collect()
    }

    fn mesh_uri(&self, path: &str) -> String {
        match &self.package {
            Some(p) => format!("model://{p}/{path}"),
            None => path.to_string(),
        }
    }

    // ---- SDF ---------------------------------------------------------------------------------

    /// SDFormat 1.6: one `<model>`. A link's pose is in the model's frame. A joint sits at its
    /// child link's origin (its pose zero), its axis in its own frame (the child's). Ball and
    /// universal joints are written as they are.
    pub fn sdf(&self) -> (String, Notes) {
        let mut notes = Notes::new();
        let frames = self.link_frames();
        let mut s = String::new();
        let _ = writeln!(s, "<?xml version=\"1.0\"?>");
        let _ = writeln!(
            s,
            "<!-- Written by ForgeCAD. SDFormat 1.6; lengths m, angles rad, mass kg. -->"
        );
        let _ = writeln!(s, "<sdf version=\"1.6\">");
        let _ = writeln!(s, "  <model name=\"{}\">", attr(&self.name));
        for l in &self.links {
            let f = frames.get(&l.name).copied().unwrap_or(Frame::WORLD);
            let _ = writeln!(s, "    <link name=\"{}\">", attr(&l.name));
            let _ = writeln!(s, "      <pose>{}</pose>", pose(&f));
            if let Some(i) = &l.inertial {
                let t = &i.inertia;
                let _ = writeln!(s, "      <inertial>");
                let _ = writeln!(s, "        <mass>{}</mass>", n(i.mass));
                let _ = writeln!(s, "        <pose>{} 0 0 0</pose>", ns(&i.com));
                let _ = writeln!(
                    s,
                    "        <inertia><ixx>{}</ixx><ixy>{}</ixy><ixz>{}</ixz><iyy>{}</iyy><iyz>{}</iyz><izz>{}</izz></inertia>",
                    n(t[0][0]),
                    n(t[0][1]),
                    n(t[0][2]),
                    n(t[1][1]),
                    n(t[1][2]),
                    n(t[2][2])
                );
                let _ = writeln!(s, "      </inertial>");
            }
            for (tag, geos) in [("visual", &l.visuals), ("collision", &l.collisions)] {
                for g in geos.iter() {
                    let _ = writeln!(s, "      <{tag} name=\"{}\">", attr(&g.name));
                    let _ = writeln!(s, "        <pose>{}</pose>", pose(&g.at));
                    let geo = match &g.shape {
                        SimShape::Mesh(p) => format!(
                            "<mesh><uri>{}</uri><scale>0.001 0.001 0.001</scale></mesh>",
                            attr(&self.mesh_uri(p))
                        ),
                        SimShape::Box(b) => format!("<box><size>{}</size></box>", ns(&b.map(m))),
                        SimShape::Cylinder { r, len } => format!(
                            "<cylinder><radius>{}</radius><length>{}</length></cylinder>",
                            n(m(*r)),
                            n(m(*len))
                        ),
                        SimShape::Sphere(r) => format!("<sphere><radius>{}</radius></sphere>", n(m(*r))),
                    };
                    let _ = writeln!(s, "        <geometry>{geo}</geometry>");
                    let _ = writeln!(s, "      </{tag}>");
                }
            }
            let _ = writeln!(s, "    </link>");
        }
        for j in &self.joints {
            let ty = match j.kind {
                Kind::Revolute | Kind::Continuous => "revolute",
                Kind::Prismatic => "prismatic",
                Kind::Fixed => "fixed",
                Kind::Ball => "ball",
                Kind::Universal => "universal",
                // never made for SDF: `of_export` refuses them (Unsupported)
                Kind::Planar | Kind::Free => "fixed",
            };
            let _ = writeln!(s, "    <joint name=\"{}\" type=\"{ty}\">", attr(&j.name));
            let _ = writeln!(s, "      <parent>{}</parent>", attr(&j.parent));
            let _ = writeln!(s, "      <child>{}</child>", attr(&j.child));
            let axis = |s: &mut String, tag: &str, a: [f64; 3], limit: Option<(f64, f64)>| {
                let _ = writeln!(s, "      <{tag}>");
                let _ = writeln!(s, "        <xyz>{}</xyz>", ns(&a));
                let _ = writeln!(s, "        <use_parent_model_frame>0</use_parent_model_frame>");
                if let Some((d, f)) = j.dynamics {
                    let _ = writeln!(
                        s,
                        "        <dynamics><damping>{}</damping><friction>{}</friction></dynamics>",
                        n(d),
                        n(f)
                    );
                }
                let (lo, hi) = limit.unwrap_or((-1e16, 1e16));
                let _ = writeln!(
                    s,
                    "        <limit><lower>{}</lower><upper>{}</upper><effort>{}</effort><velocity>{}</velocity></limit>",
                    n(lo),
                    n(hi),
                    n(j.effort),
                    n(j.velocity)
                );
                let _ = writeln!(s, "      </{tag}>");
            };
            match j.kind {
                Kind::Fixed | Kind::Ball | Kind::Planar | Kind::Free => {
                    if j.kind == Kind::Ball && j.limit.is_some() {
                        notes.push(format!(
                            "{}: SDF's ball joint has no limit; its cone is not written",
                            j.name
                        ));
                    }
                }
                Kind::Universal => {
                    axis(&mut s, "axis", j.axis, j.limit);
                    axis(&mut s, "axis2", j.axis2.unwrap_or([0.0, 1.0, 0.0]), j.limit);
                }
                Kind::Continuous => axis(&mut s, "axis", j.axis, None),
                _ => axis(&mut s, "axis", j.axis, j.limit),
            }
            let _ = writeln!(s, "    </joint>");
            if let Some((leader, k, off)) = &j.mimic {
                notes.push(format!(
                    "{}: SDF 1.6 has no mimic; it follows {leader} (× {}, + {}) only in URDF and MJCF",
                    j.name,
                    n(*k),
                    n(*off)
                ));
            }
        }
        let _ = writeln!(s, "  </model>");
        let _ = writeln!(s, "</sdf>");
        (s, notes)
    }

    // ---- MJCF --------------------------------------------------------------------------------

    /// MuJoCo's MJCF: bodies nested by the joint tree, each at its joint's origin (pos, quat in
    /// its parent's frame), its joints at its origin with their axes in its frame. A universal
    /// joint is two hinges in one body, a ball joint MuJoCo's ball. Each moving joint has a
    /// motor whose control range is ± its effort; its velocity limit, which MuJoCo's joints do
    /// not hold, is kept as `custom` data (`velocity:JOINT`). A mimic is a joint equality.
    pub fn mjcf(&self) -> (String, Notes) {
        let notes = Notes::new();
        let mut s = String::new();
        let _ = writeln!(
            s,
            "<!-- Written by ForgeCAD. MJCF; lengths m, angles rad, mass kg. -->"
        );
        let _ = writeln!(s, "<mujoco model=\"{}\">", attr(&self.name));
        let _ = writeln!(s, "  <compiler angle=\"radian\" autolimits=\"true\"/>");
        // assets: each mesh once, mm to m
        let mut meshes: Vec<&str> = vec![];
        for l in &self.links {
            for p in l.visuals.iter().chain(&l.collisions).filter_map(SimGeo::mesh) {
                if !meshes.contains(&p) {
                    meshes.push(p);
                }
            }
        }
        let mesh_name = |p: &str| -> String {
            let stem = std::path::Path::new(p)
                .file_stem()
                .map_or(p.to_string(), |s| s.to_string_lossy().into_owned());
            super::ident(&stem)
        };
        if !meshes.is_empty() {
            let _ = writeln!(s, "  <asset>");
            for p in &meshes {
                let _ = writeln!(
                    s,
                    "    <mesh name=\"{}\" file=\"{}\" scale=\"0.001 0.001 0.001\"/>",
                    attr(&mesh_name(p)),
                    attr(p)
                );
            }
            let _ = writeln!(s, "  </asset>");
        }
        let _ = writeln!(s, "  <worldbody>");
        let root = self.links.first().map(|l| l.name.clone()).unwrap_or_default();
        // a link's joints from its parent (one, in a tree)
        let into: BTreeMap<&str, &SimJoint> = self.joints.iter().map(|j| (j.child.as_str(), j)).collect();
        fn body(
            s: &mut String,
            model: &SimModel,
            l: &SimLink,
            depth: usize,
            into: &BTreeMap<&str, &SimJoint>,
            mesh_name: &dyn Fn(&str) -> String,
            world: Option<Frame>,
        ) {
            let pad = "  ".repeat(depth);
            let at = world.unwrap_or_else(|| into.get(l.name.as_str()).map_or(Frame::WORLD, |j| j.origin));
            let _ = writeln!(
                s,
                "{pad}<body name=\"{}\" pos=\"{}\" quat=\"{}\">",
                attr(&l.name),
                ns(&xyz_m(at.origin)),
                ns(&quat(&at))
            );
            if let Some(j) = into.get(l.name.as_str()) {
                let range = |r: Option<(f64, f64)>| {
                    r.map_or(String::new(), |(lo, hi)| {
                        format!(" range=\"{} {}\"", n(lo), n(hi))
                    })
                };
                let dyn_attrs = j.dynamics.map_or(String::new(), |(d, f)| {
                    format!(" damping=\"{}\" frictionloss=\"{}\"", n(d), n(f))
                });
                let hinge = |s: &mut String, name: &str, a: [f64; 3], r: Option<(f64, f64)>| {
                    let _ = writeln!(
                        s,
                        "{pad}  <joint name=\"{}\" type=\"hinge\" axis=\"{}\"{}{dyn_attrs}/>",
                        attr(name),
                        ns(&a),
                        range(r)
                    );
                };
                match j.kind {
                    Kind::Revolute => hinge(s, &j.name, j.axis, j.limit),
                    Kind::Continuous => hinge(s, &j.name, j.axis, None),
                    Kind::Prismatic => {
                        let _ = writeln!(
                            s,
                            "{pad}  <joint name=\"{}\" type=\"slide\" axis=\"{}\"{}{dyn_attrs}/>",
                            attr(&j.name),
                            ns(&j.axis),
                            range(j.limit)
                        );
                    }
                    Kind::Ball => {
                        let r = j
                            .limit
                            .map_or(String::new(), |(_, hi)| format!(" range=\"0 {}\"", n(hi)));
                        let _ = writeln!(
                            s,
                            "{pad}  <joint name=\"{}\" type=\"ball\"{r}{dyn_attrs}/>",
                            attr(&j.name)
                        );
                    }
                    Kind::Universal => {
                        hinge(s, &format!("{}_1", j.name), j.axis, j.limit);
                        hinge(
                            s,
                            &format!("{}_2", j.name),
                            j.axis2.unwrap_or([0.0, 1.0, 0.0]),
                            j.limit,
                        );
                    }
                    Kind::Planar => {
                        let slide = |s: &mut String, name: String, a: &str| {
                            let _ = writeln!(
                                s,
                                "{pad}  <joint name=\"{}\" type=\"slide\" axis=\"{a}\"{dyn_attrs}/>",
                                attr(&name)
                            );
                        };
                        slide(s, format!("{}_x", j.name), "1 0 0");
                        slide(s, format!("{}_y", j.name), "0 1 0");
                        hinge(s, &format!("{}_turn", j.name), [0.0, 0.0, 1.0], None);
                    }
                    Kind::Free => {
                        let _ = writeln!(s, "{pad}  <freejoint name=\"{}\"/>", attr(&j.name));
                    }
                    Kind::Fixed => {}
                }
            }
            if let Some(i) = &l.inertial {
                let t = &i.inertia;
                let _ = writeln!(
                    s,
                    "{pad}  <inertial pos=\"{}\" mass=\"{}\" fullinertia=\"{}\"/>",
                    ns(&i.com),
                    n(i.mass),
                    ns(&[t[0][0], t[1][1], t[2][2], t[0][1], t[0][2], t[1][2]])
                );
            }
            for (group, geos) in [(1, &l.visuals), (3, &l.collisions)] {
                for g in geos.iter() {
                    let (contype, conaffinity) = if group == 1 { (0, 0) } else { (1, 1) };
                    let shape = match &g.shape {
                        SimShape::Mesh(p) => format!("type=\"mesh\" mesh=\"{}\"", attr(&mesh_name(p))),
                        // MJCF's sizes are half extents
                        SimShape::Box(b) => format!("type=\"box\" size=\"{}\"", ns(&b.map(|x| m(x) * 0.5))),
                        SimShape::Cylinder { r, len } => {
                            format!("type=\"cylinder\" size=\"{} {}\"", n(m(*r)), n(m(*len) * 0.5))
                        }
                        SimShape::Sphere(r) => format!("type=\"sphere\" size=\"{}\"", n(m(*r))),
                    };
                    let _ = writeln!(
                        s,
                        "{pad}  <geom name=\"{}\" {shape} pos=\"{}\" quat=\"{}\" group=\"{group}\" contype=\"{contype}\" conaffinity=\"{conaffinity}\"/>",
                        attr(&g.name),
                        ns(&xyz_m(g.at.origin)),
                        ns(&quat(&g.at))
                    );
                }
            }
            for k in model.children(&l.name) {
                // a free body is MuJoCo's top level only: placed under the world below
                if into.get(k.name.as_str()).is_some_and(|j| j.kind == Kind::Free) {
                    continue;
                }
                body(s, model, k, depth + 1, into, mesh_name, None);
            }
            let _ = writeln!(s, "{pad}</body>");
        }
        if let Some(r) = self.links.iter().find(|l| l.name == root) {
            // the root is fixed to the world: its body has no joint
            body(&mut s, self, r, 2, &into, &mesh_name, None);
        }
        // free bodies at the top, where the model places them
        let frames = self.link_frames();
        for j in self.joints.iter().filter(|j| j.kind == Kind::Free) {
            if let Some(l) = self.links.iter().find(|l| l.name == j.child) {
                let f = frames.get(&l.name).copied().unwrap_or(Frame::WORLD);
                body(&mut s, self, l, 2, &into, &mesh_name, Some(f));
            }
        }
        let _ = writeln!(s, "  </worldbody>");
        let mimics: Vec<&SimJoint> = self.joints.iter().filter(|j| j.mimic.is_some()).collect();
        if !mimics.is_empty() {
            let _ = writeln!(s, "  <equality>");
            for j in mimics {
                let (leader, k, off) = j.mimic.as_ref().expect("filtered");
                // joint1 = polycoef0 + polycoef1 · joint2
                let _ = writeln!(
                    s,
                    "    <joint joint1=\"{}\" joint2=\"{}\" polycoef=\"{} {} 0 0 0\"/>",
                    attr(&j.name),
                    attr(leader),
                    n(*off),
                    n(*k)
                );
            }
            let _ = writeln!(s, "  </equality>");
        }
        let moving: Vec<(String, &SimJoint)> = self
            .joints
            .iter()
            .filter(|j| j.mimic.is_none())
            .flat_map(|j| match j.kind {
                Kind::Fixed | Kind::Ball | Kind::Free => vec![],
                Kind::Universal => vec![(format!("{}_1", j.name), j), (format!("{}_2", j.name), j)],
                Kind::Planar => ["x", "y", "turn"]
                    .iter()
                    .map(|k| (format!("{}_{k}", j.name), j))
                    .collect(),
                _ => vec![(j.name.clone(), j)],
            })
            .collect();
        if !moving.is_empty() {
            let _ = writeln!(s, "  <actuator>");
            for (name, j) in &moving {
                let _ = writeln!(
                    s,
                    "    <motor name=\"{}\" joint=\"{}\" ctrlrange=\"{} {}\" forcerange=\"{} {}\"/>",
                    attr(&format!("{name}_motor")),
                    attr(name),
                    n(-j.effort),
                    n(j.effort),
                    n(-j.effort),
                    n(j.effort)
                );
            }
            let _ = writeln!(s, "  </actuator>");
            let _ = writeln!(s, "  <custom>");
            for (name, j) in &moving {
                let _ = writeln!(
                    s,
                    "    <numeric name=\"{}\" data=\"{}\"/>",
                    attr(&format!("velocity:{name}")),
                    n(j.velocity)
                );
            }
            let _ = writeln!(s, "  </custom>");
        }
        let _ = writeln!(s, "</mujoco>");
        (s, notes)
    }
}

/// SDF's `<pose>`: x y z (m), then roll pitch yaw (rad; R = Rz(yaw) Ry(pitch) Rx(roll)).
fn pose(f: &Frame) -> String {
    let p = xyz_m(f.origin);
    let r = rpy(f);
    ns(&[p[0], p[1], p[2], r[0], r[1], r[2]])
}

/// A turn about z, then a shift: for the tests' frames.
#[cfg(test)]
fn at(x: f64, y: f64, z: f64, yaw: f64) -> Frame {
    Frame::WORLD
        .with_origin(Point3::new(x, y, z))
        .rotated_about_z(yaw)
        .with_origin(Point3::new(x, y, z))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(name: &str, mass: f64, mesh: Option<&str>) -> SimLink {
        let geo = |m: &str| SimGeo {
            name: format!("{name}_geo"),
            at: Frame::WORLD,
            shape: SimShape::Mesh(m.to_string()),
        };
        SimLink {
            name: name.into(),
            inertial: Some(SimInertial {
                mass,
                com: [0.0, 0.0, 0.01],
                inertia: [[0.002, 0.0, 0.0], [0.0, 0.003, 0.0], [0.0, 0.0, 0.004]],
            }),
            visuals: mesh.map(geo).into_iter().collect(),
            collisions: mesh.map(geo).into_iter().collect(),
        }
    }

    fn joint(name: &str, kind: Kind, parent: &str, child: &str, origin: Frame) -> SimJoint {
        SimJoint {
            name: name.into(),
            kind,
            parent: parent.into(),
            child: child.into(),
            origin,
            axis: [0.0, 0.0, 1.0],
            axis2: (kind == Kind::Universal).then_some([0.0, 1.0, 0.0]),
            limit: match kind {
                Kind::Prismatic => Some((0.0, 0.2)),
                Kind::Revolute | Kind::Universal => Some((-1.5, 1.5)),
                Kind::Ball => Some((0.0, 0.8)),
                _ => None,
            },
            effort: 12.0,
            velocity: 2.5,
            dynamics: Some((0.1, 0.05)),
            mimic: None,
        }
    }

    /// Every kind once: base, a turn, a slide, a universal, a ball, a fixed tool, a mimic.
    pub(super) fn arm() -> SimModel {
        let mut follow = joint(
            "follow",
            Kind::Revolute,
            "upper",
            "finger",
            at(30.0, 0.0, 0.0, 0.0),
        );
        follow.mimic = Some(("shoulder".into(), 0.5, 0.1));
        SimModel {
            name: "arm".into(),
            links: vec![
                link("base", 2.0, Some("meshes/base.stl")),
                link("upper", 1.0, Some("meshes/upper.stl")),
                link("slider", 0.5, None),
                link("wrist", 0.4, None),
                link("hand", 0.3, Some("meshes/hand.stl")),
                link("tool", 0.1, None),
                link("finger", 0.05, None),
            ],
            joints: vec![
                joint(
                    "shoulder",
                    Kind::Revolute,
                    "base",
                    "upper",
                    at(0.0, 0.0, 100.0, 0.3),
                ),
                joint(
                    "slide",
                    Kind::Prismatic,
                    "upper",
                    "slider",
                    at(200.0, 0.0, 0.0, 0.0),
                ),
                joint(
                    "wrist",
                    Kind::Universal,
                    "slider",
                    "wrist",
                    at(50.0, 0.0, 0.0, 0.0),
                ),
                joint("hand", Kind::Ball, "wrist", "hand", at(40.0, 0.0, 0.0, 0.0)),
                joint("tool", Kind::Fixed, "hand", "tool", at(20.0, 0.0, 0.0, 1.0)),
                follow,
            ],
            package: None,
        }
    }

    #[test]
    fn a_quaternion_is_its_frames() {
        let f = at(0.0, 0.0, 0.0, 0.7);
        let q = quat(&f);
        let (s, c) = forge_math::dmath::sin_cos(0.35);
        assert!((q[0] - c).abs() < 1e-12 && q[1].abs() < 1e-12 && q[2].abs() < 1e-12);
        assert!((q[3] - s).abs() < 1e-12);
        assert_eq!(quat(&Frame::WORLD), [1.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn link_frames_compose_down_the_tree() {
        let f = arm().link_frames();
        let up = f["upper"];
        assert!((up.origin - Point3::new(0.0, 0.0, 100.0)).length() < 1e-12);
        // the slide 200 along the upper link's x, turned 0.3 about z
        let s = f["slider"].origin;
        let (sn, cs) = forge_math::dmath::sin_cos(0.3);
        assert!((s - Point3::new(200.0 * cs, 200.0 * sn, 100.0)).length() < 1e-9);
        assert_eq!(f.len(), 7);
    }

    #[test]
    fn the_writers_are_deterministic_and_say_what_they_cannot_write() {
        let a = arm();
        let (s1, n1) = a.sdf();
        let (s2, _) = a.sdf();
        assert_eq!(s1, s2);
        assert!(s1.contains("<joint name=\"hand\" type=\"ball\">"));
        assert!(s1.contains("<axis2>"));
        assert!(n1.iter().any(|n| n.starts_with("follow: SDF 1.6 has no mimic")));
        assert!(
            n1.iter()
                .any(|n| n.starts_with("hand: SDF's ball joint has no limit"))
        );
        let (m1, _) = a.mjcf();
        assert_eq!(m1, a.mjcf().0);
        assert!(m1.contains("type=\"ball\" range=\"0 0.8\""));
        assert!(m1.contains("<joint joint1=\"follow\" joint2=\"shoulder\" polycoef=\"0.1 0.5 0 0 0\"/>"));
        assert!(m1.contains("joint=\"wrist_1\"") && m1.contains("joint=\"wrist_2\""));
        assert!(m1.contains("<numeric name=\"velocity:shoulder\" data=\"2.5\"/>"));
        assert!(!m1.contains("joint=\"follow\" ctrlrange"), "a mimic has no motor");
    }

    /// The Python that runs tools/simcheck/check.py: its venv's, else python3 (None: none here).
    fn python(lxml: bool) -> Option<String> {
        let venv = std::env::var("FORGECAD_SIMCHECK_VENV")
            .ok()
            .or_else(|| {
                std::env::var("HOME")
                    .ok()
                    .map(|h| format!("{h}/.local/share/forgecad-simcheck/venv"))
            })
            .map(|v| format!("{v}/bin/python"));
        let cands = venv.into_iter().chain(["python3".to_string()]);
        for p in cands {
            let probe = if lxml { "import lxml" } else { "import xml" };
            let ok = std::process::Command::new(&p)
                .args(["-I", "-c", probe])
                .output()
                .is_ok_and(|o| o.status.success());
            if ok {
                return Some(p);
            }
        }
        None
    }

    #[test]
    #[cfg(not(target_os = "wasi"))]
    fn both_exports_pass_their_published_schemas() {
        let dir = std::env::temp_dir().join(format!("forge-sim-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("meshes")).unwrap();
        for m in ["base", "upper", "hand"] {
            std::fs::write(dir.join(format!("meshes/{m}.stl")), b"solid x\nendsolid x\n").unwrap();
        }
        let a = arm();
        std::fs::write(dir.join("arm.sdf"), a.sdf().0).unwrap();
        std::fs::write(dir.join("arm.xml"), a.mjcf().0).unwrap();
        let check = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/simcheck/check.py");
        for (kind, file, lxml) in [("mjcf", "arm.xml", false), ("sdf", "arm.sdf", true)] {
            let Some(py) = python(lxml) else {
                eprintln!(
                    "skipped {kind}: no python{}",
                    if lxml {
                        " with lxml (tools/simcheck/setup.sh)"
                    } else {
                        ""
                    }
                );
                continue;
            };
            let o = std::process::Command::new(&py)
                .args(["-I", check, kind])
                .arg(dir.join(file))
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr);
            assert!(o.status.success(), "{kind}: {said}");
        }
    }
}

// ---- from the URDF export -----------------------------------------------------------------------

/// The simulators' formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Sdf,
    Mjcf,
}

impl Format {
    pub fn word(self) -> &'static str {
        match self {
            Format::Sdf => "sdf",
            Format::Mjcf => "mjcf",
        }
    }
    /// The model file's extension.
    pub fn ext(self) -> &'static str {
        match self {
            Format::Sdf => "sdf",
            Format::Mjcf => "xml",
        }
    }
}

/// A massless link's stand-in mass (kg) and inertia (kg m²): simulators drop or refuse a moving
/// body with none, and URDF's chains have such links.
pub const DUMMY_MASS: f64 = 1e-6;
pub const DUMMY_INERTIA: f64 = 1e-9;

/// The simulator model of a URDF export that succeeded: so every refusal URDF makes (closed
/// loops, missing effort or velocity, no material, an unbuilt part, a non-watertight mesh) is
/// made before either format is written.
pub fn of_export(ex: &super::Exported, format: Format) -> Result<(SimModel, Notes), super::UrdfError> {
    let mut notes = Notes::new();
    let v = &ex.view;
    // links in tree order: the root, then each after its parent
    let mut order = vec![v.root.clone()];
    let mut k = 0;
    while k < order.len() {
        let p = order[k].clone();
        for j in v.joints.iter().filter(|j| j.parent == p) {
            if !order.contains(&j.child) {
                order.push(j.child.clone());
            }
        }
        k += 1;
    }
    let mut dummies = vec![];
    let links: Vec<SimLink> = order
        .iter()
        .filter_map(|n| v.links.iter().find(|l| l.name == *n))
        .map(|l| {
            let out = ex.links.iter().find(|o| o.name == l.name);
            let inertial = match out.and_then(|o| Some((o.mass?, o.com, o.inertia?))) {
                Some((mass, com, inertia)) if mass > 0.0 => Some(SimInertial { mass, com, inertia }),
                _ => {
                    if l.name != v.root {
                        dummies.push(l.name.clone());
                    }
                    (l.name != v.root).then_some(SimInertial {
                        mass: DUMMY_MASS,
                        com: [0.0; 3],
                        inertia: [
                            [DUMMY_INERTIA, 0.0, 0.0],
                            [0.0, DUMMY_INERTIA, 0.0],
                            [0.0, 0.0, DUMMY_INERTIA],
                        ],
                    })
                }
            };
            let geo = |g: &super::ViewGeo| -> SimGeo {
                SimGeo {
                    name: super::ident(&g.name),
                    at: g.at,
                    shape: match &g.shape {
                        super::Shape::Mesh { file, .. } => SimShape::Mesh(file.clone()),
                        super::Shape::Box(b) => SimShape::Box(*b),
                        super::Shape::Cylinder { r, len } => SimShape::Cylinder { r: *r, len: *len },
                        super::Shape::Sphere(r) => SimShape::Sphere(*r),
                    },
                }
            };
            SimLink {
                name: l.name.clone(),
                inertial,
                visuals: l.visuals.iter().map(geo).collect(),
                collisions: l.collisions.iter().map(geo).collect(),
            }
        })
        .collect();
    if !dummies.is_empty() {
        notes.push(format!(
            "{} massless (a chain's frame), given {DUMMY_MASS} kg so the simulator keeps them",
            dummies.join(", ")
        ));
    }
    let mut joints = vec![];
    for j in &v.joints {
        let kind = match j.kind {
            "revolute" => Kind::Revolute,
            "continuous" => Kind::Continuous,
            "prismatic" => Kind::Prismatic,
            "fixed" => Kind::Fixed,
            other => {
                if format == Format::Sdf {
                    return Err(super::UrdfError::Unsupported {
                        joint: j.name.clone(),
                        kind: if other == "planar" { "planar" } else { "floating" },
                        format: "SDF",
                    });
                }
                // MJCF: a planar is two slides and a hinge, a floating body MuJoCo's free joint
                match other {
                    "planar" => Kind::Planar,
                    _ => Kind::Free,
                }
            }
        };
        joints.push(SimJoint {
            name: j.name.clone(),
            kind,
            parent: j.parent.clone(),
            child: j.child.clone(),
            origin: j.origin,
            axis: j.axis.unwrap_or([1.0, 0.0, 0.0]),
            axis2: None,
            limit: j.limit,
            effort: j.effort.unwrap_or(0.0),
            velocity: j.velocity.unwrap_or(0.0),
            dynamics: j.dynamics,
            mimic: j.mimic.clone(),
        });
    }
    Ok((
        SimModel {
            name: ex.name.clone(),
            links,
            joints,
            package: None,
        },
        notes,
    ))
}

/// A simulator export: the model's file, the meshes, the ZIP of both, what was said.
#[derive(Clone, Debug)]
pub struct SimExported {
    pub format: Format,
    pub name: String,
    pub text: String,
    pub meshes: Vec<(String, Vec<u8>)>,
    pub zip: Vec<u8>,
    pub notes: Notes,
    pub model: SimModel,
}

impl SimExported {
    pub fn file_name(&self) -> String {
        format!("{}.{}", self.name, self.format.ext())
    }

    pub fn json(&self, urdf: &super::Exported) -> forge_agent::json::Json {
        use forge_agent::json::Json;
        let mut j = urdf.json();
        if let Json::Obj(fields) = &mut j {
            // the URDF's own file list, size and format are not this export's: replaced by its own
            fields.retain(|(k, _)| !matches!(k.as_str(), "urdf" | "format" | "files" | "bytes"));
            fields.insert(0, ("format".into(), self.format.word().into()));
            fields.insert(1, ("bytes".into(), (self.text.len() as f64).into()));
            let files = std::iter::once(self.file_name())
                .chain(self.meshes.iter().map(|(n, _)| n.clone()))
                .map(|f| Json::from(f.as_str()))
                .collect();
            fields.insert(2, ("files".into(), Json::Arr(files)));
            fields.push(("file".into(), self.file_name().into()));
            fields.push((
                "format_notes".into(),
                Json::Arr(self.notes.iter().map(|n| Json::from(n.as_str())).collect()),
            ));
        }
        j
    }

    pub fn text_summary(&self, urdf: &super::Exported) -> String {
        let mut t = format!(
            "{} ({}): {} links, {} joints, {} meshes\n",
            self.file_name(),
            self.format.word().to_uppercase(),
            self.model.links.len(),
            self.model.joints.len(),
            self.meshes.len()
        );
        for n in urdf.notes.iter().chain(&self.notes) {
            t.push_str(&format!("note: {n}\n"));
        }
        for w in &urdf.warnings {
            t.push_str(&format!("warning: {w}\n"));
        }
        t
    }
}

/// The URDF export as SDF or MJCF: the same links, inertials, meshes and limits, after the same
/// refusals.
pub fn export(ex: &super::Exported, format: Format) -> Result<SimExported, super::UrdfError> {
    let (model, mut notes) = of_export(ex, format)?;
    let (text, more) = match format {
        Format::Sdf => model.sdf(),
        Format::Mjcf => model.mjcf(),
    };
    notes.extend(more);
    let file = format!("{}.{}", ex.name, format.ext());
    let mut members: Vec<(&str, &[u8])> = vec![(&file, text.as_bytes())];
    for (n, b) in &ex.meshes {
        members.push((n, b));
    }
    let zip = forge_mesh::zip::write(&members).map_err(|e| super::UrdfError::Mesh(format!("zip: {e:?}")))?;
    Ok(SimExported {
        format,
        name: ex.name.clone(),
        text,
        meshes: ex.meshes.clone(),
        zip,
        notes,
        model,
    })
}
