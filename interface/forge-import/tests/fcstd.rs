//! Small FreeCAD documents made here, translated to Forge parts: each builds valid and lint-free
//! to the solid FreeCAD would make of it (volume and centroid worked out by hand), or says why not.

use forge_import::fcstd::translate;
use forge_math::ipow::Powi as _;

/// A zip of stored members (no CRC: the reader does not check one).
fn zip(members: &[(&str, &str)]) -> Vec<u8> {
    zip_with(members, false)
}

/// A zip of stored or deflated members.
fn zip_with(members: &[(&str, &str)], deflated: bool) -> Vec<u8> {
    let (mut out, mut dir) = (vec![], vec![]);
    let le16 = |v: &mut Vec<u8>, x: usize| v.extend_from_slice(&(x as u16).to_le_bytes());
    let le32 = |v: &mut Vec<u8>, x: usize| v.extend_from_slice(&(x as u32).to_le_bytes());
    for (name, data) in members {
        let off = out.len();
        let method = if deflated { 8 } else { 0 };
        let body = if deflated {
            forge_git::zlib::deflate(data.as_bytes())
        } else {
            data.as_bytes().to_vec()
        };
        le32(&mut out, 0x0403_4b50);
        out.extend_from_slice(&[20, 0, 0, 0, method, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        le32(&mut out, body.len());
        le32(&mut out, data.len());
        le16(&mut out, name.len());
        le16(&mut out, 0);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&body);
        le32(&mut dir, 0x0201_4b50);
        dir.extend_from_slice(&[20, 0, 20, 0, 0, 0, method, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        le32(&mut dir, body.len());
        le32(&mut dir, data.len());
        le16(&mut dir, name.len());
        dir.extend_from_slice(&[0; 12]);
        le32(&mut dir, off);
        dir.extend_from_slice(name.as_bytes());
    }
    let at = out.len();
    out.extend_from_slice(&dir);
    le32(&mut out, 0x0605_4b50);
    out.extend_from_slice(&[0; 4]);
    le16(&mut out, members.len());
    le16(&mut out, members.len());
    le32(&mut out, dir.len());
    le32(&mut out, at);
    le16(&mut out, 0);
    out
}

fn object(name: &str, props: &[(&str, String)]) -> String {
    let ps: String = props
        .iter()
        .map(|(k, v)| format!("<Property name=\"{k}\" type=\"x\">{v}</Property>"))
        .collect();
    format!(
        "<Object name=\"{name}\"><Properties Count=\"{}\">{ps}</Properties></Object>",
        props.len()
    )
}

fn line(a: (f64, f64), b: (f64, f64), con: u8) -> String {
    format!(
        "<Geometry type=\"Part::GeomLineSegment\"><LineSegment StartX=\"{}\" StartY=\"{}\" StartZ=\"0\" EndX=\"{}\" EndY=\"{}\" EndZ=\"0\"/><Construction value=\"{con}\"/></Geometry>",
        a.0, a.1, b.0, b.1
    )
}

fn arc(c: (f64, f64), r: f64, a0: f64, a1: f64) -> String {
    format!(
        "<Geometry type=\"Part::GeomArcOfCircle\"><ArcOfCircle CenterX=\"{}\" CenterY=\"{}\" CenterZ=\"0\" NormalX=\"0\" NormalY=\"0\" NormalZ=\"1\" AngleXU=\"0\" Radius=\"{r}\" StartAngle=\"{a0:?}\" EndAngle=\"{a1:?}\"/><Construction value=\"0\"/></Geometry>",
        c.0, c.1
    )
}

fn circle(c: (f64, f64), r: f64) -> String {
    format!(
        "<Geometry type=\"Part::GeomCircle\"><Circle CenterX=\"{}\" CenterY=\"{}\" CenterZ=\"0\" NormalX=\"0\" NormalY=\"0\" NormalZ=\"1\" Radius=\"{r}\"/><Construction value=\"0\"/></Geometry>",
        c.0, c.1
    )
}

fn geo(g: &[String]) -> String {
    format!(
        "<GeometryList count=\"{}\">{}</GeometryList>",
        g.len(),
        g.concat()
    )
}

fn place(z: f64) -> String {
    format!(
        "<PropertyPlacement Px=\"0\" Py=\"0\" Pz=\"{z}\" Q0=\"0\" Q1=\"0\" Q2=\"0\" Q3=\"1\" A=\"0\" Ox=\"0\" Oy=\"0\" Oz=\"1\"/>"
    )
}

/// An object: name, type, properties.
type Obj = (&'static str, &'static str, Vec<(&'static str, String)>);

fn doc(objs: &[Obj]) -> String {
    let types: String = objs
        .iter()
        .map(|(n, t, _)| format!("<Object type=\"{t}\" name=\"{n}\"/>"))
        .collect();
    let data: String = objs.iter().map(|(n, _, p)| object(n, p)).collect();
    format!(
        "<?xml version='1.0' encoding='utf-8'?>\n<Document SchemaVersion=\"4\" FileVersion=\"1\"><Objects Count=\"{0}\">{types}</Objects><ObjectData Count=\"{0}\">{data}</ObjectData></Document>\n",
        objs.len()
    )
}

/// One straight edge, (-30, -20, 10) to (30, -20, 10): the pad's front top edge.
const EDGE: &str = "DBRep_DrawableShape\n\nCASCADE Topology V1, (c) Matra-Datavision\nLocations 0\nCurve2ds 0\nCurves 1\n1 0 -20 10 1 0 0\nPolygon3D 0\nPolygonOnTriangulations 0\nSurfaces 0\nTriangulations 0\n\nTShapes 3\nVe\n1e-07\n-30 -20 10\n0 0\n\n0101101\n*\nVe\n1e-07\n30 -20 10\n0 0\n\n0101101\n*\nEd\n 1e-07 1 1 0\n1  1 0 -30 30\n0\n\n0101000\n+3 0 -2 0 *\n\n+1 0\n";

fn rect() -> String {
    geo(&[
        line((-30.0, -20.0), (30.0, -20.0), 0),
        line((30.0, -20.0), (30.0, 20.0), 0),
        line((30.0, 20.0), (-30.0, 20.0), 0),
        line((-30.0, 20.0), (-30.0, -20.0), 0),
        line((0.0, -30.0), (0.0, 30.0), 1),
    ])
}

fn body(tip: &str, group: &[&str]) -> Obj {
    let links: String = group.iter().map(|g| format!("<Link value=\"{g}\"/>")).collect();
    (
        "Body",
        "PartDesign::Body",
        vec![
            ("Tip", format!("<Link value=\"{tip}\"/>")),
            ("Group", format!("<LinkList count=\"1\">{links}</LinkList>")),
        ],
    )
}

/// The document's zip, stored; its deflated twin must read the same.
fn file(d: String) -> Vec<u8> {
    let members = [
        ("Document.xml", d.as_str()),
        ("PadShape.brp", EDGE),
        ("PocketShape.brp", EDGE),
        ("FilletShape.brp", EDGE),
    ];
    let stored = zip_with(&members, false);
    let deflated = zip_with(&members, true);
    assert!(deflated.len() < stored.len());
    let read = |z: &[u8]| {
        translate(z).map(|bs| {
            bs.iter()
                .map(|b| (b.status().to_string(), b.fg.clone(), format!("{:?}", b.fail)))
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(read(&stored), read(&deflated));
    stored
}

fn only(data: &[u8]) -> String {
    let bodies = translate(data).expect("reads");
    assert_eq!(bodies.len(), 1);
    assert_eq!(bodies[0].status(), "translated", "{:?}", bodies[0].fail);
    bodies[0].fg.clone().expect("a part file")
}

/// The part built: valid, with no errors or lints; its measure.
fn built(src: &str) -> forge_lang::Measure {
    let (r, _) = forge_lang::run(src, forge_lang::Options::default(), Default::default());
    let report = forge_lang::report::text(&r, src);
    assert!(r.errors.is_empty() && r.warnings.is_empty(), "{src}\n{report}");
    let m = r.measure.clone().expect("measured");
    assert_eq!(m.problems, 0, "{src}\n{report}");
    m
}

fn near(a: f64, b: f64, what: &str, src: &str) {
    assert!(
        (a - b).abs() <= 1e-6 * b.abs().max(1.0),
        "{what} {a} vs {b}\n{src}"
    );
}

fn pad(name: &str, base: &str, sketch: &str, length: f64, extra: &[(&'static str, String)]) -> Obj {
    let mut p = vec![
        ("BaseFeature", format!("<Link value=\"{base}\"/>")),
        ("Profile", format!("<LinkSub value=\"{sketch}\"/>")),
        ("Length", format!("<Float value=\"{length}\"/>")),
        ("Type", "<Integer value=\"0\"/>".into()),
        ("Shape", "<Part file=\"PadShape.brp\"/>".into()),
    ];
    p.extend(extra.iter().cloned());
    (leak(name), "PartDesign::Pad", p)
}

fn leak(s: &str) -> &'static str {
    Box::leak(s.to_string().into_boxed_str())
}

fn sketch(name: &str, placement: String, g: String) -> Obj {
    (
        leak(name),
        "Sketcher::SketchObject",
        vec![("Placement", placement), ("Geometry", g)],
    )
}

/// A placement: at (x, y, z), turned by the quaternion (qx, qy, qz, qw).
fn placed(o: (f64, f64, f64), q: (f64, f64, f64, f64)) -> String {
    format!(
        "<PropertyPlacement Px=\"{}\" Py=\"{}\" Pz=\"{}\" Q0=\"{}\" Q1=\"{}\" Q2=\"{}\" Q3=\"{}\" A=\"0\" Ox=\"0\" Oy=\"0\" Oz=\"1\"/>",
        o.0, o.1, o.2, q.0, q.1, q.2, q.3
    )
}

fn v(x: f64, y: f64, z: f64) -> String {
    format!("<PropertyVector valueX=\"{x}\" valueY=\"{y}\" valueZ=\"{z}\"/>")
}

const PI: f64 = std::f64::consts::PI;

#[test]
fn pad_and_pocket_of_a_slot_and_a_hole() {
    let h = std::f64::consts::FRAC_PI_2;
    let slot = geo(&[
        line((-10.0, -4.0), (10.0, -4.0), 0),
        arc((10.0, 0.0), 4.0, -h, h),
        line((10.0, 4.0), (-10.0, 4.0), 0),
        arc((-10.0, 0.0), 4.0, h, 3.0 * h),
        circle((20.0, 10.0), 3.0),
    ]);
    let d = doc(&[
        body("Pocket", &["Sketch", "Pad", "Sketch001", "Pocket"]),
        (
            "Sketch",
            "Sketcher::SketchObject",
            vec![("Placement", place(0.0)), ("Geometry", rect())],
        ),
        (
            "Pad",
            "PartDesign::Pad",
            vec![
                ("BaseFeature", "<Link value=\"\"/>".into()),
                ("Profile", "<LinkSub value=\"Sketch\"/>".into()),
                ("Length", "<Float value=\"10\"/>".into()),
                ("Type", "<Integer value=\"0\"/>".into()),
                ("Shape", "<Part file=\"PadShape.brp\"/>".into()),
            ],
        ),
        (
            "Sketch001",
            "Sketcher::SketchObject",
            vec![("Placement", place(10.0)), ("Geometry", slot)],
        ),
        (
            "Pocket",
            "PartDesign::Pocket",
            vec![
                ("BaseFeature", "<Link value=\"Pad\"/>".into()),
                ("Profile", "<LinkSub value=\"Sketch001\"/>".into()),
                ("Length", "<Float value=\"4\"/>".into()),
                ("Type", "<Integer value=\"0\"/>".into()),
                ("Shape", "<Part file=\"PocketShape.brp\"/>".into()),
            ],
        ),
    ]);
    let fg = only(&file(d));
    // the pad, then the slot and the hole: two regions, a cut each
    assert!(fg.starts_with("# FreeCAD body Body: Pad, Pocket\n"), "{fg}");
    assert!(
        fg.contains("pad = extrude(sketch_, d)") && fg.contains("pocket = cut(sketch001, d)"),
        "{fg}"
    );
    assert!(fg.contains("pocket_2 = cut(sketch001_2, d)"), "{fg}");
    let m = built(&fg);
    let (slot, hole) = (4.0 * (160.0 + 16.0 * PI), 4.0 * 9.0 * PI);
    let vol = 24000.0 - slot - hole;
    near(m.volume, vol, "volume", &fg);
    // the hole where the sketch has it: (20, 10), from the top down
    near(m.centroid[0], -hole * 20.0 / vol, "centroid x", &fg);
    near(m.centroid[1], -hole * 10.0 / vol, "centroid y", &fg);
    near(
        m.centroid[2],
        (24000.0 * 5.0 - (slot + hole) * 8.0) / vol,
        "centroid z",
        &fg,
    );
    assert_eq!((m.faces, m.edges, m.bodies), (6 + 5 + 2, 12 + 12 + 3, 1), "{fg}");
}

#[test]
fn a_fillet_finds_its_edge_where_the_stored_shape_has_it() {
    let d = doc(&[
        body("Fillet", &["Sketch", "Pad", "Fillet"]),
        (
            "Sketch",
            "Sketcher::SketchObject",
            vec![("Placement", place(0.0)), ("Geometry", rect())],
        ),
        (
            "Pad",
            "PartDesign::Pad",
            vec![
                ("BaseFeature", "<Link value=\"\"/>".into()),
                ("Profile", "<LinkSub value=\"Sketch\"/>".into()),
                ("Length", "<Float value=\"10\"/>".into()),
                ("Shape", "<Part file=\"PadShape.brp\"/>".into()),
            ],
        ),
        (
            "Fillet",
            "PartDesign::Fillet",
            vec![
                ("BaseFeature", "<Link value=\"Pad\"/>".into()),
                (
                    "Base",
                    "<LinkSub value=\"Pad\"><Sub value=\"Edge1\"/></LinkSub>".into(),
                ),
                ("Radius", "<Float value=\"2\"/>".into()),
                ("Shape", "<Part file=\"FilletShape.brp\"/>".into()),
            ],
        ),
    ]);
    let fg = only(&file(d));
    // the front top edge, named by the faces it lies between
    assert!(
        fg.contains("fillet_ = fillet(edges(between: (pad.end, pad.side(sketch_.l0))), r)"),
        "{fg}"
    );
    let m = built(&fg);
    near(m.volume, 24000.0 - (4.0 - PI) * 60.0, "volume", &fg);
    assert_eq!((m.faces, m.edges), (7, 15), "{fg}");
}

#[test]
fn a_fillet_on_an_edge_the_stored_shape_lacks_is_unresolved() {
    let d = doc(&[
        body("Fillet", &["Sketch", "Pad", "Fillet"]),
        (
            "Sketch",
            "Sketcher::SketchObject",
            vec![("Placement", place(0.0)), ("Geometry", rect())],
        ),
        (
            "Pad",
            "PartDesign::Pad",
            vec![
                ("BaseFeature", "<Link value=\"\"/>".into()),
                ("Profile", "<LinkSub value=\"Sketch\"/>".into()),
                ("Length", "<Float value=\"10\"/>".into()),
                ("Shape", "<Part file=\"PadShape.brp\"/>".into()),
            ],
        ),
        (
            "Fillet",
            "PartDesign::Fillet",
            vec![
                ("BaseFeature", "<Link value=\"Pad\"/>".into()),
                (
                    "Base",
                    "<LinkSub value=\"Pad\"><Sub value=\"Edge2\"/></LinkSub>".into(),
                ),
                ("Radius", "<Float value=\"2\"/>".into()),
                ("Shape", "<Part file=\"FilletShape.brp\"/>".into()),
            ],
        ),
    ]);
    let b = &translate(&file(d)).expect("reads")[0];
    assert_eq!(b.status(), "untranslated");
    assert!(b.fg.is_none());
}

#[test]
fn a_pad_on_the_xz_plane_runs_along_its_normal() {
    // XZ_Plane: turned a quarter about x, so the sketch's y is the world's z and its normal -y
    let s = std::f64::consts::FRAC_1_SQRT_2;
    let d = doc(&[
        body("Pad", &["Sketch", "Pad"]),
        sketch("Sketch", placed((0.0, 5.0, 0.0), (s, 0.0, 0.0, s)), rect()),
        pad("Pad", "", "Sketch", 10.0, &[]),
    ]);
    let fg = only(&file(d));
    let m = built(&fg);
    near(m.volume, 24000.0, "volume", &fg);
    // x -30..30, z -20..20, y from 5 back to -5
    near(m.centroid[0], 0.0, "centroid x", &fg);
    near(m.centroid[1], 0.0, "centroid y", &fg);
    near(m.centroid[2], 0.0, "centroid z", &fg);
    let d = doc(&[
        body("Pad", &["Sketch", "Pad"]),
        sketch("Sketch", placed((0.0, 5.0, 0.0), (s, 0.0, 0.0, s)), rect()),
        pad(
            "Pad",
            "",
            "Sketch",
            10.0,
            &[("Reversed", "<Bool value=\"true\"/>".into())],
        ),
    ]);
    let fg = only(&file(d));
    let m = built(&fg);
    near(m.centroid[1], 10.0, "reversed: centroid y", &fg);
}

#[test]
fn a_pad_along_a_slant_is_a_ruled_loft_of_the_same_height() {
    let d = doc(&[
        body("Pad", &["Sketch", "Pad"]),
        sketch("Sketch", place(0.0), rect()),
        pad(
            "Pad",
            "",
            "Sketch",
            10.0,
            &[
                ("UseCustomVector", "<Bool value=\"true\"/>".into()),
                ("Direction", v(0.3, 0.2, 1.0)),
                ("AlongSketchNormal", "<Bool value=\"true\"/>".into()),
            ],
        ),
    ]);
    let fg = only(&file(d));
    assert!(fg.contains("pad = loft([sketch_, sketch_end])"), "{fg}");
    let m = built(&fg);
    near(m.volume, 24000.0, "volume", &fg);
    // the walls lean 0.3 in x and 0.2 in y for each 1 up
    near(m.centroid[0], 1.5, "centroid x", &fg);
    near(m.centroid[1], 1.0, "centroid y", &fg);
    near(m.centroid[2], 5.0, "centroid z", &fg);
    assert_eq!((m.faces, m.edges), (6, 12), "{fg}");
}

/// A pocket through all along a slant: literally through (`thru` along the slant), not a loft
/// as long as the part's box.
#[test]
fn a_pocket_through_all_along_a_slant_is_through() {
    let sq = geo(&[
        line((-5.0, -5.0), (5.0, -5.0), 0),
        line((5.0, -5.0), (5.0, 5.0), 0),
        line((5.0, 5.0), (-5.0, 5.0), 0),
        line((-5.0, 5.0), (-5.0, -5.0), 0),
    ]);
    let d = doc(&[
        body("Pocket", &["Sketch", "Pad", "Sketch001", "Pocket"]),
        sketch("Sketch", place(0.0), rect()),
        pad("Pad", "", "Sketch", 10.0, &[]),
        sketch("Sketch001", place(10.0), sq),
        (
            "Pocket",
            "PartDesign::Pocket",
            vec![
                ("BaseFeature", "<Link value=\"Pad\"/>".into()),
                ("Profile", "<LinkSub value=\"Sketch001\"/>".into()),
                ("Type", "<Integer value=\"1\"/>".into()),
                ("UseCustomVector", "<Bool value=\"true\"/>".into()),
                ("Direction", v(0.3, 0.0, -1.0)),
                ("Shape", "<Part file=\"PocketShape.brp\"/>".into()),
            ],
        ),
    ]);
    let fg = only(&file(d));
    assert!(fg.contains("cut(sketch001, thru, along: "), "{fg}");
    assert!(!fg.contains("loft("), "{fg}");
    let m = built(&fg);
    // a slanted square prism through 10: its volume the square's area times the height
    near(m.volume, 24000.0 - 1000.0, "volume", &fg);
    // the hole leans 0.3 in x for each 1 down: its middle 1.5 off the square's, at z = 5
    near(m.centroid[0], -1000.0 * 1.5 / 23000.0, "centroid x", &fg);
    near(m.centroid[2], 5.0, "centroid z", &fg);
}

#[test]
fn a_revolve_symmetric_about_its_sketch_turns_half_each_way() {
    // a 10 square from x 10 to 20, turned 90 degrees about the sketch's y axis, half each side
    let sq = geo(&[
        line((10.0, 0.0), (20.0, 0.0), 0),
        line((20.0, 0.0), (20.0, 10.0), 0),
        line((20.0, 10.0), (10.0, 10.0), 0),
        line((10.0, 10.0), (10.0, 0.0), 0),
    ]);
    let rev = |mid: bool| {
        doc(&[
            body("Rev", &["Sketch", "Rev"]),
            sketch("Sketch", place(0.0), sq.clone()),
            (
                "Rev",
                "PartDesign::Revolution",
                vec![
                    ("BaseFeature", "<Link value=\"\"/>".into()),
                    ("Profile", "<LinkSub value=\"Sketch\"/>".into()),
                    ("Base", v(0.0, 0.0, 0.0)),
                    ("Axis", v(0.0, 1.0, 0.0)),
                    ("Angle", "<Float value=\"90\"/>".into()),
                    ("Midplane", format!("<Bool value=\"{mid}\"/>")),
                    ("Shape", "<Part file=\"PadShape.brp\"/>".into()),
                ],
            ),
        ])
    };
    let vol = 100.0 * 15.0 * PI / 2.0;
    // the centroid of a sector of the ring: at 15 * sin(45deg) / (pi / 4) from the axis, mid-angle
    let r = (2.0 / 3.0) * (20.0f64.ipow(3) - 10.0f64.ipow(3)) / (20.0f64.ipow(2) - 10.0f64.ipow(2))
        * std::f64::consts::FRAC_1_SQRT_2
        / (PI / 4.0);
    let fg = only(&file(rev(true)));
    let m = built(&fg);
    near(m.volume, vol, "volume", &fg);
    near(m.centroid[0], r, "symmetric: centroid x", &fg);
    near(m.centroid[2], 0.0, "symmetric: centroid z", &fg);
    // one way: about +y from +x, toward -z
    let fg = only(&file(rev(false)));
    let m = built(&fg);
    near(m.volume, vol, "volume", &fg);
    near(
        m.centroid[0],
        r * std::f64::consts::FRAC_1_SQRT_2,
        "one way: centroid x",
        &fg,
    );
    near(
        m.centroid[2],
        -r * std::f64::consts::FRAC_1_SQRT_2,
        "one way: centroid z",
        &fg,
    );
}

#[test]
fn counterbored_holes_patterned_round_an_axis() {
    let d = doc(&[
        body("Polar", &["Sketch", "Pad", "Sketch001", "Hole", "Polar"]),
        sketch("Sketch", place(0.0), rect()),
        pad("Pad", "", "Sketch", 10.0, &[]),
        sketch("Sketch001", place(10.0), geo(&[circle((10.0, 0.0), 2.0)])),
        (
            "Hole",
            "PartDesign::Hole",
            vec![
                ("BaseFeature", "<Link value=\"Pad\"/>".into()),
                ("Profile", "<LinkSub value=\"Sketch001\"/>".into()),
                ("Diameter", "<Float value=\"4\"/>".into()),
                ("DepthType", "<Integer value=\"1\"/>".into()),
                ("HoleCutType", "<Integer value=\"1\"/>".into()),
                ("HoleCutDiameter", "<Float value=\"8\"/>".into()),
                ("HoleCutDepth", "<Float value=\"3\"/>".into()),
                ("Shape", "<Part file=\"PocketShape.brp\"/>".into()),
            ],
        ),
        (
            "Polar",
            "PartDesign::PolarPattern",
            vec![
                ("BaseFeature", "<Link value=\"Hole\"/>".into()),
                (
                    "Originals",
                    "<LinkList count=\"1\"><Link value=\"Hole\"/></LinkList>".into(),
                ),
                (
                    "Axis",
                    "<LinkSub value=\"Sketch001\"><Sub value=\"N_Axis\"/></LinkSub>".into(),
                ),
                ("Angle", "<Float value=\"360\"/>".into()),
                ("Occurrences", "<Integer value=\"4\"/>".into()),
                ("Shape", "<Part file=\"PocketShape.brp\"/>".into()),
            ],
        ),
    ]);
    let fg = only(&file(d));
    assert!(fg.contains("cbore: (seat_d, seat_depth)"), "{fg}");
    let m = built(&fg);
    let one = PI * (4.0 * 7.0 + 16.0 * 3.0);
    near(m.volume, 24000.0 - 4.0 * one, "volume", &fg);
    // four round the axis: the centroid stays on it
    near(m.centroid[0], 0.0, "centroid x", &fg);
    near(m.centroid[1], 0.0, "centroid y", &fg);
}

#[test]
fn a_part_cut_of_a_box_by_a_cylinder_is_bodies_combined() {
    let d = doc(&[
        (
            "Box",
            "Part::Box",
            vec![
                ("Placement", place(0.0)),
                ("Length", "<Float value=\"20\"/>".into()),
                ("Width", "<Float value=\"10\"/>".into()),
                ("Height", "<Float value=\"5\"/>".into()),
                ("Shape", "<Part file=\"PadShape.brp\"/>".into()),
            ],
        ),
        (
            "Cyl",
            "Part::Cylinder",
            vec![
                ("Placement", placed((10.0, 5.0, -1.0), (0.0, 0.0, 0.0, 1.0))),
                ("Radius", "<Float value=\"2\"/>".into()),
                ("Height", "<Float value=\"7\"/>".into()),
                ("Shape", "<Part file=\"PadShape.brp\"/>".into()),
            ],
        ),
        (
            "Cut",
            "Part::Cut",
            vec![
                ("Placement", place(0.0)),
                ("Base", "<Link value=\"Box\"/>".into()),
                ("Tool", "<Link value=\"Cyl\"/>".into()),
                ("Shape", "<Part file=\"PadShape.brp\"/>".into()),
            ],
        ),
        (
            "Pad",
            "PartDesign::Pad",
            vec![
                ("BaseFeature", "<Link value=\"Cut\"/>".into()),
                ("Profile", "<LinkSub value=\"Sketch\"/>".into()),
                ("Length", "<Float value=\"2\"/>".into()),
                ("Type", "<Integer value=\"0\"/>".into()),
                ("Shape", "<Part file=\"PadShape.brp\"/>".into()),
            ],
        ),
        sketch(
            "Sketch",
            place(5.0),
            geo(&[
                line((0.0, 0.0), (4.0, 0.0), 0),
                line((4.0, 0.0), (4.0, 4.0), 0),
                line((4.0, 4.0), (0.0, 4.0), 0),
                line((0.0, 4.0), (0.0, 0.0), 0),
            ]),
        ),
        body("Pad", &["Pad", "Sketch"]),
    ]);
    let bodies = translate(&file(d)).expect("reads");
    let b = bodies
        .iter()
        .find(|b| b.status() == "translated")
        .unwrap_or_else(|| panic!("{bodies:?}"));
    let fg = b.fg.clone().unwrap();
    assert!(fg.contains("combine(box, tools: cyl, op: \"cut\")"), "{fg}");
    let m = built(&fg);
    near(m.volume, 1000.0 - PI * 4.0 * 5.0 + 32.0, "volume", &fg);
}

/// A square sketch on z, (x, y) to (x + 4, y + 4).
fn square(name: &str, z: f64, x: f64, y: f64) -> Obj {
    sketch(
        name,
        place(z),
        geo(&[
            line((x, y), (x + 4.0, y), 0),
            line((x + 4.0, y), (x + 4.0, y + 4.0), 0),
            line((x + 4.0, y + 4.0), (x, y + 4.0), 0),
            line((x, y + 4.0), (x, y), 0),
        ]),
    )
}

#[test]
fn a_chain_two_shapes_of_a_part_tree_share_is_written_twice_with_ids_of_its_own() {
    // Base and Tool of the fuse both stand on Plate: each chain steps it, and the second time
    // its statements (and the next feature's) need ids no statement before them has
    let d = doc(&[
        pad("Plate", "", "SkPlate", 10.0, &[]),
        sketch("SkPlate", place(0.0), rect()),
        pad("Left", "Plate", "SkLeft", 2.0, &[]),
        square("SkLeft", 10.0, 0.0, 0.0),
        pad("Right", "Plate", "SkRight", 3.0, &[]),
        square("SkRight", 10.0, 10.0, 0.0),
        (
            "Fuse",
            "Part::Fuse",
            vec![
                ("Placement", place(0.0)),
                ("Base", "<Link value=\"Left\"/>".into()),
                ("Tool", "<Link value=\"Right\"/>".into()),
                ("Shape", "<Part file=\"PadShape.brp\"/>".into()),
            ],
        ),
        pad("Top", "Fuse", "SkTop", 1.0, &[]),
        square("SkTop", 10.0, 20.0, 0.0),
        body("Top", &["Top", "SkTop"]),
    ]);
    let bodies = translate(&file(d)).expect("reads");
    let b = bodies
        .iter()
        .find(|b| b.fg.as_deref().is_some_and(|f| f.contains("combine(")))
        .unwrap_or_else(|| panic!("{bodies:?}"));
    assert_eq!(b.status(), "translated", "{:?}", b.fail);
    let fg = b.fg.clone().unwrap();
    // the tool's chain first (Plate, Right), then the base's: Plate again, a body of its own
    // under ids of its own, then Left on it
    assert!(fg.contains("plate = extrude(sk_plate, d, new: true)"), "{fg}");
    assert!(fg.contains("plate_2 = extrude(sk_plate_2, d, new: true)"), "{fg}");
    assert!(fg.contains("left = extrude(sk_left, d)"), "{fg}");
    assert!(fg.contains("combine(plate_2, tools: plate, op: \"add\")"), "{fg}");
    let m = built(&fg);
    near(
        m.volume,
        60.0 * 40.0 * 10.0 + 16.0 * (2.0 + 3.0 + 1.0),
        "volume",
        &fg,
    );
}

#[test]
fn not_a_zip_is_refused() {
    assert!(translate(b"PK nothing").is_err());
}

#[test]
fn part_file_names_stay_in_their_directory_and_apart() {
    let body = |n: &str| forge_import::Body {
        name: n.into(),
        ..Default::default()
    };
    let bodies = [body("../../x"), body("a/b"), body("Body"), body("Body"), body("")];
    let names = forge_import::fcstd::part_files("../evil.FCStd", &bodies);
    assert_eq!(
        names,
        [
            "___evil_FCStd.______x.fg",
            "___evil_FCStd.a_b.fg",
            "___evil_FCStd.Body.fg",
            "___evil_FCStd.Body-2.fg",
            "___evil_FCStd._.fg"
        ]
    );
    assert!(names.iter().all(|n| !n.contains('/') && !n.contains("..")));
}

/// A zip whose one member says it inflates to `size` from `csize` bytes.
fn claiming(size: u32, csize: u32) -> Vec<u8> {
    let mut z = zip(&[("Document.xml", "x")]);
    // the central directory entry follows the 31-byte local header and the member's byte
    let cd = 30 + "Document.xml".len() + 1;
    z[cd + 20..cd + 24].copy_from_slice(&csize.to_le_bytes());
    z[cd + 24..cd + 28].copy_from_slice(&size.to_le_bytes());
    z
}

#[test]
fn a_zip_that_would_inflate_past_its_caps_is_refused_unread() {
    assert!(translate(&claiming(300 << 20, 1)).is_err());
    // a megabyte from a hundred bytes: past the ratio a document ever needs
    assert!(translate(&claiming(1 << 20, 100)).is_err());
}

#[test]
fn a_spline_of_absurd_multiplicity_is_a_clean_refusal() {
    let spline = "<GeometryList count=\"1\"><Geometry type=\"Part::GeomBSplineCurve\"><BSplineCurve PolesCount=\"2\" KnotsCount=\"2\" Degree=\"1\" IsPeriodic=\"0\"><Pole X=\"0\" Y=\"0\" Z=\"0\" Weight=\"1\"/><Pole X=\"1\" Y=\"0\" Z=\"0\" Weight=\"1\"/><Knot Value=\"0\" Mult=\"4000000000000\"/><Knot Value=\"1\" Mult=\"2\"/></BSplineCurve><Construction value=\"0\"/></Geometry></GeometryList>";
    let d = doc(&[
        body("Pad", &["Sketch", "Pad"]),
        (
            "Sketch",
            "Sketcher::SketchObject",
            vec![("Placement", place(0.0)), ("Geometry", spline.into())],
        ),
        (
            "Pad",
            "PartDesign::Pad",
            vec![
                ("BaseFeature", "<Link value=\"\"/>".into()),
                ("Profile", "<LinkSub value=\"Sketch\"/>".into()),
                ("Length", "<Float value=\"10\"/>".into()),
                ("Shape", "<Part file=\"PadShape.brp\"/>".into()),
            ],
        ),
    ]);
    let b = &translate(&file(d)).expect("reads")[0];
    assert_eq!(b.status(), "untranslated");
    assert!(b.fail.as_ref().is_some_and(|f| f.why().contains("knots")));
}

/// One straight edge from `a` to `b`, as a stored shape holds it.
fn edge_brep(a: (f64, f64, f64), b: (f64, f64, f64)) -> String {
    let d = (b.0 - a.0, b.1 - a.1, b.2 - a.2);
    let l = (d.0 * d.0 + d.1 * d.1 + d.2 * d.2).sqrt();
    let u = (d.0 / l, d.1 / l, d.2 / l);
    format!(
        "DBRep_DrawableShape\n\nCASCADE Topology V1, (c) Matra-Datavision\nLocations 0\nCurve2ds 0\nCurves 1\n1 {} {} {} {} {} {}\nPolygon3D 0\nPolygonOnTriangulations 0\nSurfaces 0\nTriangulations 0\n\nTShapes 3\nVe\n1e-07\n{} {} {}\n0 0\n\n0101101\n*\nVe\n1e-07\n{} {} {}\n0 0\n\n0101101\n*\nEd\n 1e-07 1 1 0\n1  1 0 0 {l}\n0\n\n0101000\n+3 0 -2 0 *\n\n+1 0\n",
        a.0, a.1, a.2, u.0, u.1, u.2, a.0, a.1, a.2, b.0, b.1, b.2
    )
}

/// Three square bosses, the second and third a linear pattern's copies; FreeCAD rounds the front
/// top edge of the last copy alone. Twelve edges of the copies are alike in all but which copy
/// and which side: the fillet names its edge on that copy, by the copied boss's own anchors.
#[test]
fn a_fillet_on_one_copy_of_a_pattern_names_that_copys_edge() {
    let square = geo(&[
        line((-25.0, -5.0), (-15.0, -5.0), 0),
        line((-15.0, -5.0), (-15.0, 5.0), 0),
        line((-15.0, 5.0), (-25.0, 5.0), 0),
        line((-25.0, 5.0), (-25.0, -5.0), 0),
    ]);
    let d = doc(&[
        body(
            "Fillet",
            &["Sketch", "Pad", "Sketch001", "Pad001", "LinearPattern", "Fillet"],
        ),
        sketch("Sketch", place(0.0), rect()),
        pad("Pad", "", "Sketch", 10.0, &[]),
        sketch("Sketch001", place(10.0), square),
        pad("Pad001", "Pad", "Sketch001", 5.0, &[]),
        (
            "LinearPattern",
            "PartDesign::LinearPattern",
            vec![
                ("BaseFeature", "<Link value=\"Pad001\"/>".into()),
                (
                    "Originals",
                    "<LinkList count=\"1\"><Link value=\"Pad001\"/></LinkList>".into(),
                ),
                (
                    "Direction",
                    "<LinkSub value=\"Sketch001\"><Sub value=\"H_Axis\"/></LinkSub>".into(),
                ),
                ("Length", "<Float value=\"40\"/>".into()),
                ("Occurrences", "<Integer value=\"3\"/>".into()),
                ("Shape", "<Part file=\"PatternShape.brp\"/>".into()),
            ],
        ),
        (
            "Fillet",
            "PartDesign::Fillet",
            vec![
                ("BaseFeature", "<Link value=\"LinearPattern\"/>".into()),
                (
                    "Base",
                    "<LinkSub value=\"LinearPattern\"><Sub value=\"Edge1\"/></LinkSub>".into(),
                ),
                ("Radius", "<Float value=\"1\"/>".into()),
                ("Shape", "<Part file=\"FilletShape.brp\"/>".into()),
            ],
        ),
    ]);
    let front = edge_brep((15.0, -5.0, 15.0), (25.0, -5.0, 15.0));
    let data = zip(&[
        ("Document.xml", d.as_str()),
        ("PadShape.brp", EDGE),
        ("PatternShape.brp", front.as_str()),
        ("FilletShape.brp", EDGE),
    ]);
    let fg = only(&data);
    assert!(fg.contains("linear_pattern[2]."), "{fg}");
    let m = built(&fg);
    near(
        m.volume,
        24000.0 + 3.0 * 500.0 - (1.0 - PI / 4.0) * 10.0,
        "volume",
        &fg,
    );
    // the rounding on the copy at x = 20, its front: off centre toward +x and +y
    let plain = 24000.0 + 3.0 * 500.0;
    let gone = (1.0 - PI / 4.0) * 10.0;
    let want_x = (3.0 * 500.0 * 0.0 - gone * 20.0) / (plain - gone);
    near(m.centroid[0], want_x, "centroid x", &fg);
    assert!(m.centroid[1] > 0.0, "{fg}");
}

// research/formats/repro/fcstd_sidetype.rs (formats-corpus): FreeCAD 1.1 says a pad's sides with
// SideType (0 one side, 1 two sides, 2 symmetric) and leaves the deprecated Midplane false, as its
// data/examples/PartDesignExample.FCStd does.
#[test]
fn a_freecad_1_1_pad_takes_its_sides_from_side_type() {
    let side = |t: i32, extra: &[(&'static str, String)]| {
        let mut p = vec![
            ("SideType", format!("<Integer value=\"{t}\"/>")),
            ("Midplane", "<Bool value=\"false\"/>".into()),
        ];
        p.extend(extra.iter().cloned());
        doc(&[
            body("Pad", &["Sketch", "Pad"]),
            sketch("Sketch", place(0.0), rect()),
            pad("Pad", "", "Sketch", 10.0, &p),
        ])
    };
    // symmetric: 10 in all, -5..5
    let fg = only(&file(side(2, &[])));
    let m = built(&fg);
    near(m.volume, 60.0 * 40.0 * 10.0, "symmetric: volume", &fg);
    near(m.centroid[2], 0.0, "symmetric: centroid z", &fg);
    // two sides: 10 up and Length2 = 4 down, -4..10
    let fg = only(&file(side(
        1,
        &[
            ("Length2", "<Float value=\"4\"/>".into()),
            ("Type2", "<Integer value=\"0\"/>".into()),
        ],
    )));
    let m = built(&fg);
    near(m.volume, 60.0 * 40.0 * 14.0, "two sides: volume", &fg);
    near(m.centroid[2], 3.0, "two sides: centroid z", &fg);
}

type P3 = (f64, f64, f64);

/// A stored shape of plain straight edges and planar faces (each face its own edges), as a
/// compound. Edges come first in the file's order, then faces: `EdgeN` and `FaceN` count each.
fn shapes_brep(edges: &[(P3, P3)], faces: &[Vec<(P3, P3)>]) -> String {
    brep_of(edges, faces, false)
}

/// The same, the plain edges in one wire (as a helix's shape holds them).
fn wire_brep(edges: &[(P3, P3)]) -> String {
    brep_of(edges, &[], true)
}

fn brep_of(edges: &[(P3, P3)], faces: &[Vec<(P3, P3)>], wired: bool) -> String {
    let mut curves = vec![];
    let mut shapes: Vec<(String, Vec<(char, usize)>)> = vec![];
    let mut edge = |shapes: &mut Vec<(String, Vec<(char, usize)>)>, a: P3, b: P3| -> usize {
        let d = (b.0 - a.0, b.1 - a.1, b.2 - a.2);
        let l = (d.0 * d.0 + d.1 * d.1 + d.2 * d.2).sqrt();
        curves.push(format!(
            "1 {} {} {} {} {} {}",
            a.0,
            a.1,
            a.2,
            d.0 / l,
            d.1 / l,
            d.2 / l
        ));
        let c = curves.len();
        for p in [a, b] {
            shapes.push((
                format!("Ve\n1e-07\n{} {} {}\n0 0\n\n0101101", p.0, p.1, p.2),
                vec![],
            ));
        }
        let n = shapes.len();
        shapes.push((
            format!("Ed\n 1e-07 1 1 0\n1  {c} 0 0 {l}\n0\n\n0101000"),
            vec![('+', n - 2), ('-', n - 1)],
        ));
        shapes.len() - 1
    };
    let mut top = vec![];
    for &(a, b) in edges {
        top.push(edge(&mut shapes, a, b));
    }
    if wired {
        shapes.push(("Wi\n\n0101100".into(), top.iter().map(|&e| ('+', e)).collect()));
        top = vec![shapes.len() - 1];
    }
    let mut surfaces = vec![];
    for f in faces {
        let es: Vec<usize> = f.iter().map(|&(a, b)| edge(&mut shapes, a, b)).collect();
        shapes.push(("Wi\n\n0101100".into(), es.iter().map(|&e| ('+', e)).collect()));
        surfaces.push("1 0 0 0 0 0 1 1 0 0 -0 1 0".to_string());
        let w = shapes.len() - 1;
        shapes.push((
            format!("Fa\n0  1e-07 {} 0\n\n0111000", surfaces.len()),
            vec![('+', w)],
        ));
        top.push(shapes.len() - 1);
    }
    shapes.push(("Co\n\n1100000".into(), top.iter().map(|&s| ('+', s)).collect()));
    // a shape's number counts from the end of the list
    let n = shapes.len();
    let body: String = shapes
        .iter()
        .map(|(h, kids)| {
            let ks: String = kids.iter().map(|(o, k)| format!("{o}{} 0 ", n - k)).collect();
            format!("{h}\n{ks}*\n")
        })
        .collect();
    format!(
        "DBRep_DrawableShape\n\nCASCADE Topology V1, (c) Matra-Datavision\nLocations 0\nCurve2ds 0\nCurves {}\n{}\nPolygon3D 0\nPolygonOnTriangulations 0\nSurfaces {}\n{}\nTriangulations 0\n\nTShapes {n}\n{body}\n+1 0\n",
        curves.len(),
        curves.join("\n"),
        surfaces.len(),
        surfaces.join("\n")
    )
}

/// The document with its stored shapes.
fn with_shapes(d: &str, extra: &[(&str, &str)]) -> Vec<u8> {
    let mut members = vec![("Document.xml", d), ("PadShape.brp", EDGE)];
    members.extend_from_slice(extra);
    zip(&members)
}

/// The cubic B-spline's knots and poles here are written as they are, so the side is exact: its
/// weights too. The area under a rational curve, by Gauss on many spans.
/// A periodic B-spline is written as Forge's NURBS: its poles wrapped (the first `degree` again after
/// the last) and its knots run on periodically to all `poles + degree + 1` of them.
#[test]
fn a_periodic_spline_is_written_with_its_poles_wrapped() {
    let poles = [(10.0, 0.0), (0.0, 10.0), (-10.0, 0.0), (0.0, -10.0)];
    let pole: String = poles
        .iter()
        .map(|p| format!("<Pole X=\"{}\" Y=\"{}\" Z=\"0\" Weight=\"1\"/>", p.0, p.1))
        .collect();
    // one period of uniform knots, from 2 to 6: the last is the first one period on
    let knot: String = (2..=6)
        .map(|v| format!("<Knot Value=\"{v}\" Mult=\"1\"/>"))
        .collect();
    let g = format!(
        "<GeometryList count=\"1\"><Geometry type=\"Part::GeomBSplineCurve\"><BSplineCurve PolesCount=\"4\" KnotsCount=\"5\" Degree=\"3\" IsPeriodic=\"1\">{pole}{knot}</BSplineCurve><Construction value=\"0\"/></Geometry></GeometryList>"
    );
    let d = doc(&[
        body("Pad", &["Sketch", "Pad"]),
        sketch("Sketch", place(0.0), g),
        pad("Pad", "", "Sketch", 5.0, &[]),
    ]);
    let bodies = translate(&with_shapes(&d, &[])).expect("reads");
    assert_eq!(bodies[0].status(), "translated", "{:?}", bodies[0].fail);
    assert!(!bodies[0].approx);
    let fg = bodies[0].fg.clone().expect("a part file");
    // 4 poles and the first 3 again; 4 + 2 * 3 + 1 knots, uniform, the curve's own from knot 3 to 7
    assert!(fg.contains("degree: sd0, knots: sk0)"), "{fg}");
    let ks: Vec<String> = (-1..=9).map(|v| format!("ratio({v})")).collect();
    assert!(
        fg.contains(&format!("param sketch_.sk0 = [{}]", ks.join(", "))),
        "{fg}"
    );
    // the closed uniform cubic over the poles: each span's point is the poles' blend by the uniform basis
    let at = |i: usize, t: f64| {
        let b = [
            (1.0 - t).ipow(3) / 6.0,
            (3.0 * t.ipow(3) - 6.0 * t * t + 4.0) / 6.0,
            (-3.0 * t.ipow(3) + 3.0 * t * t + 3.0 * t + 1.0) / 6.0,
            t.ipow(3) / 6.0,
        ];
        let x: f64 = (0..4).map(|j| b[j] * poles[(i + j) % 4].0).sum();
        let y: f64 = (0..4).map(|j| b[j] * poles[(i + j) % 4].1).sum();
        (x, y)
    };
    // the area it bounds, half the integral of x dy - y dx, by 3-point Gauss in each of 4 x 100 pieces
    let (n, h) = (100, 1e-7);
    let g3 = [
        (-0.774_596_669_241_483_4, 5.0 / 9.0),
        (0.0, 8.0 / 9.0),
        (0.774_596_669_241_483_4, 5.0 / 9.0),
    ];
    let mut area = 0.0;
    for i in 0..4 {
        for k in 0..n {
            let (a, b) = (k as f64 / n as f64, (k + 1) as f64 / n as f64);
            for (z, w) in g3 {
                let t = (a + b) / 2.0 + z * (b - a) / 2.0;
                let (p, q, r) = (at(i, t), at(i, t + h), at(i, t - h));
                let (dx, dy) = ((q.0 - r.0) / (2.0 * h), (q.1 - r.1) / (2.0 * h));
                area += w * (b - a) / 2.0 * (p.0 * dy - p.1 * dx) / 2.0;
            }
        }
    }
    let m = built(&fg);
    near(m.volume, 5.0 * area.abs(), "volume", &fg);
}

#[test]
fn a_pad_with_a_spline_side_writes_the_spline_exactly() {
    let poles = [(40.0, 10.0), (28.0, 22.0), (12.0, 22.0), (0.0, 10.0)];
    let ws = [1.0, 2.0, 2.0, 1.0];
    let pole: String = poles
        .iter()
        .zip(ws)
        .map(|(p, w)| format!("<Pole X=\"{}\" Y=\"{}\" Z=\"0\" Weight=\"{w}\"/>", p.0, p.1))
        .collect();
    let spline = format!(
        "<Geometry type=\"Part::GeomBSplineCurve\"><BSplineCurve PolesCount=\"4\" KnotsCount=\"2\" Degree=\"3\" IsPeriodic=\"0\">{pole}<Knot Value=\"0\" Mult=\"4\"/><Knot Value=\"1\" Mult=\"4\"/></BSplineCurve><Construction value=\"0\"/></Geometry>"
    );
    let g = format!(
        "<GeometryList count=\"4\">{}{}{spline}{}</GeometryList>",
        line((0.0, 0.0), (40.0, 0.0), 0),
        line((40.0, 0.0), (40.0, 10.0), 0),
        line((0.0, 10.0), (0.0, 0.0), 0)
    );
    let d = doc(&[
        body("Pad", &["Sketch", "Pad"]),
        sketch("Sketch", place(0.0), g),
        pad("Pad", "", "Sketch", 5.0, &[]),
    ]);
    let bodies = translate(&with_shapes(&d, &[])).expect("reads");
    assert_eq!(bodies[0].status(), "translated", "{:?}", bodies[0].fail);
    assert!(!bodies[0].approx);
    let fg = bodies[0].fg.clone().expect("a part file");
    assert!(fg.contains("degree: sd2, knots: sk2, weights: sw2)"), "{fg}");
    assert!(
        fg.contains("param sketch_.sw2 = [ratio(1), ratio(2), ratio(2), ratio(1)]"),
        "{fg}"
    );
    // the bump over y = 10: the integral of (y - 10) dx along the curve, from x = 40 to 0
    let at = |t: f64| {
        let b = [
            (1.0 - t).ipow(3),
            3.0 * t * (1.0 - t).ipow(2),
            3.0 * t * t * (1.0 - t),
            t.ipow(3),
        ];
        let w: f64 = (0..4).map(|i| b[i] * ws[i]).sum();
        let x: f64 = (0..4).map(|i| b[i] * ws[i] * poles[i].0).sum::<f64>() / w;
        let y: f64 = (0..4).map(|i| b[i] * ws[i] * poles[i].1).sum::<f64>() / w;
        (x, y)
    };
    let (n, h) = (400, 1e-7);
    let g3 = [
        (-0.774_596_669_241_483_4, 5.0 / 9.0),
        (0.0, 8.0 / 9.0),
        (0.774_596_669_241_483_4, 5.0 / 9.0),
    ];
    let mut bump = 0.0;
    for k in 0..n {
        let (a, b) = (k as f64 / n as f64, (k + 1) as f64 / n as f64);
        for (z, w) in g3 {
            let t = (a + b) / 2.0 + z * (b - a) / 2.0;
            let dx = (at(t + h).0 - at(t - h).0) / (2.0 * h);
            bump -= w * (b - a) / 2.0 * (at(t).1 - 10.0) * dx;
        }
    }
    let m = built(&fg);
    near(m.volume, 5.0 * (400.0 + bump), "volume", &fg);
}

/// A pad's front top edge, which the stored shape holds as two: a short piece from the left end
/// none of our edge's middle samples lies on, and the rest. Both picked, the fillet rounds our
/// one edge; the short piece alone would round more than FreeCAD did, so it stays unresolved.
#[test]
fn a_fillet_on_an_edge_the_stored_shape_holds_in_pieces() {
    let pieces = shapes_brep(
        &[
            ((-30.0, -20.0, 10.0), (-26.0, -20.0, 10.0)),
            ((-26.0, -20.0, 10.0), (30.0, -20.0, 10.0)),
        ],
        &[],
    );
    let run = |subs: &str| {
        let d = doc(&[
            body("Fillet", &["Sketch", "Pad", "Fillet"]),
            sketch("Sketch", place(0.0), rect()),
            (
                "Pad",
                "PartDesign::Pad",
                vec![
                    ("BaseFeature", "<Link value=\"\"/>".into()),
                    ("Profile", "<LinkSub value=\"Sketch\"/>".into()),
                    ("Length", "<Float value=\"10\"/>".into()),
                    ("Shape", "<Part file=\"Pieces.brp\"/>".into()),
                ],
            ),
            (
                "Fillet",
                "PartDesign::Fillet",
                vec![
                    ("BaseFeature", "<Link value=\"Pad\"/>".into()),
                    ("Base", format!("<LinkSub value=\"Pad\">{subs}</LinkSub>")),
                    ("Radius", "<Float value=\"2\"/>".into()),
                    ("Shape", "<Part file=\"PadShape.brp\"/>".into()),
                ],
            ),
        ]);
        translate(&with_shapes(&d, &[("Pieces.brp", &pieces)]))
            .expect("reads")
            .remove(0)
    };
    let b = run("<Sub value=\"Edge1\"/><Sub value=\"Edge2\"/>");
    assert_eq!(b.status(), "translated", "{:?}", b.fail);
    let fg = b.fg.expect("a part file");
    assert!(
        fg.contains("fillet_ = fillet(edges(between: (pad.end, pad.side(sketch_.l0))), r)"),
        "{fg}"
    );
    let m = built(&fg);
    near(m.volume, 24000.0 - (4.0 - PI) * 60.0, "volume", &fg);
    let b = run("<Sub value=\"Edge1\"/>");
    assert_eq!(b.status(), "untranslated");
    assert!(
        b.fail
            .as_ref()
            .is_some_and(|f| f.why() == "no edge where the base's edge lies"),
        "{:?}",
        b.fail
    );
}

/// A pad's front wall drafted 5 degrees about the bottom face, pulled along that face's outward
/// normal (down), as FreeCAD's library parts measured it: the wall leans out going up, so the
/// part gains a wedge 60 long of legs 10 and 10 tan 5 degrees.
#[test]
fn a_draft_tilts_its_faces_about_the_neutral_face() {
    let (x0, x1, y0, y1, z1) = (-30.0, 30.0, -20.0, 20.0, 10.0);
    let front = vec![
        ((x0, y0, 0.0), (x1, y0, 0.0)),
        ((x1, y0, 0.0), (x1, y0, z1)),
        ((x1, y0, z1), (x0, y0, z1)),
        ((x0, y0, z1), (x0, y0, 0.0)),
    ];
    let bottom = vec![
        ((x0, y0, 0.0), (x1, y0, 0.0)),
        ((x1, y0, 0.0), (x1, y1, 0.0)),
        ((x1, y1, 0.0), (x0, y1, 0.0)),
        ((x0, y1, 0.0), (x0, y0, 0.0)),
    ];
    let faces = shapes_brep(&[], &[front, bottom]);
    let d = doc(&[
        body("Draft", &["Sketch", "Pad", "Draft"]),
        sketch("Sketch", place(0.0), rect()),
        (
            "Pad",
            "PartDesign::Pad",
            vec![
                ("BaseFeature", "<Link value=\"\"/>".into()),
                ("Profile", "<LinkSub value=\"Sketch\"/>".into()),
                ("Length", "<Float value=\"10\"/>".into()),
                ("Shape", "<Part file=\"Faces.brp\"/>".into()),
            ],
        ),
        (
            "Draft",
            "PartDesign::Draft",
            vec![
                ("BaseFeature", "<Link value=\"Pad\"/>".into()),
                (
                    "Base",
                    "<LinkSub value=\"Pad\"><Sub value=\"Face1\"/></LinkSub>".into(),
                ),
                (
                    "NeutralPlane",
                    "<LinkSub value=\"Pad\"><Sub value=\"Face2\"/></LinkSub>".into(),
                ),
                ("PullDirection", "<LinkSub value=\"\"/>".into()),
                ("Angle", "<Float value=\"5\"/>".into()),
                ("Reversed", "<Bool value=\"false\"/>".into()),
                ("Shape", "<Part file=\"PadShape.brp\"/>".into()),
            ],
        ),
    ]);
    let b = translate(&with_shapes(&d, &[("Faces.brp", &faces)]))
        .expect("reads")
        .remove(0);
    assert_eq!(b.status(), "translated", "{:?}", b.fail);
    let fg = b.fg.expect("a part file");
    assert!(fg.contains("= draft("), "{fg}");
    let m = built(&fg);
    let (sn, cs) = forge_math::dmath::sin_cos(5.0 * PI / 180.0);
    let t = sn / cs;
    near(m.volume, 24000.0 + 60.0 * 10.0 * 10.0 * t / 2.0, "volume", &fg);
}

/// A square wound along a helix (a shape binder of a Part helix, as FreeCAD's thread parts hold
/// it), Frenet: a coil about the helix's axis. Four turns of a 2 by 2 square whose middle runs 10
/// from the axis sweep four times its revolve: 4 x 2 pi 10 x 4.
#[test]
fn a_pipe_along_a_helix_is_a_coil() {
    let s = 0.5f64.sqrt();
    let square = geo(&[
        line((9.0, 0.0), (11.0, 0.0), 0),
        line((11.0, 0.0), (11.0, 2.0), 0),
        line((11.0, 2.0), (9.0, 2.0), 0),
        line((9.0, 2.0), (9.0, 0.0), 0),
    ]);
    let d = doc(&[
        body("Pipe", &["Sketch", "Binder", "Pipe"]),
        // on the XZ plane: sketch x along X, sketch y along Z
        sketch("Sketch", placed((0.0, 0.0, 0.0), (s, 0.0, 0.0, s)), square),
        (
            "Helix",
            "Part::Helix",
            vec![
                ("Placement", place(0.0)),
                ("Pitch", "<Float value=\"5\"/>".into()),
                ("Height", "<Float value=\"24\"/>".into()),
                ("Radius", "<Float value=\"10\"/>".into()),
                ("Angle", "<Float value=\"0\"/>".into()),
                ("LocalCoord", "<Integer value=\"0\"/>".into()),
                ("Style", "<Integer value=\"1\"/>".into()),
            ],
        ),
        (
            "Binder",
            "PartDesign::ShapeBinder",
            vec![
                ("Placement", place(0.0)),
                (
                    "Support",
                    "<LinkSubList count=\"1\"><Link obj=\"Helix\" sub=\"\"/></LinkSubList>".into(),
                ),
                ("Shape", "<Part file=\"Helix.brp\"/>".into()),
            ],
        ),
        (
            "Pipe",
            "PartDesign::AdditivePipe",
            vec![
                ("BaseFeature", "<Link value=\"\"/>".into()),
                ("Profile", "<LinkSub value=\"Sketch\"/>".into()),
                ("Spine", "<LinkSub value=\"Binder\"/>".into()),
                ("Mode", "<Integer value=\"2\"/>".into()),
                ("Sections", "<LinkList count=\"0\"></LinkList>".into()),
                ("Shape", "<Part file=\"PadShape.brp\"/>".into()),
            ],
        ),
    ]);
    // what the binder holds: the helix as it was bound, here 4 turns of pitch 5 (the helix's own
    // properties could have been edited since), as short chords
    let at = |i: usize| {
        let a = i as f64 * PI / 20.0;
        let (sn, cs) = forge_math::dmath::sin_cos(a);
        (10.0 * cs, 10.0 * sn, 5.0 * a / (2.0 * PI))
    };
    let chords: Vec<(P3, P3)> = (0..160).map(|i| (at(i), at(i + 1))).collect();
    let helix = wire_brep(&chords);
    let b = translate(&with_shapes(&d, &[("Helix.brp", &helix)]))
        .expect("reads")
        .remove(0);
    assert_eq!(b.status(), "translated", "{:?}", b.fail);
    let fg = b.fg.expect("a part file");
    assert!(
        fg.contains("coil(sketch_, axis: sketch_.ax, pitch: pitch, height: h)"),
        "{fg}"
    );
    assert!(fg.contains("param pipe.pitch = 5\nparam pipe.h = 20\n"), "{fg}");
    let m = built(&fg);
    near(m.volume, 4.0 * 2.0 * PI * 10.0 * 4.0, "volume", &fg);
}

/// A Part workbench extrusion as older files hold it (Dir's length the distance, no LengthFwd),
/// its front top edge rounded by a fillet outside any body: the fillet's Base is its base.
#[test]
fn a_fillet_outside_a_body_rounds_a_part_extrusion() {
    let d = doc(&[
        sketch("Sketch", place(0.0), rect()),
        (
            "Extrude",
            "Part::Extrusion",
            vec![
                ("Base", "<Link value=\"Sketch\"/>".into()),
                ("Dir", v(0.0, 0.0, 10.0)),
                ("Solid", "<Bool value=\"true\"/>".into()),
                ("TaperAngle", "<Float value=\"0\"/>".into()),
                ("Placement", place(0.0)),
                ("Shape", "<Part file=\"PadShape.brp\"/>".into()),
            ],
        ),
        (
            "Fillet",
            "PartDesign::Fillet",
            vec![
                ("BaseFeature", "<Link value=\"\"/>".into()),
                (
                    "Base",
                    "<LinkSub value=\"Extrude\"><Sub value=\"Edge1\"/></LinkSub>".into(),
                ),
                ("Radius", "<Float value=\"2\"/>".into()),
                ("Shape", "<Part file=\"FilletShape.brp\"/>".into()),
            ],
        ),
    ]);
    let bodies = translate(&file(d)).expect("reads");
    let b = bodies
        .iter()
        .find(|b| b.fg.as_ref().is_some_and(|f| f.contains("fillet(")))
        .expect("the fillet's part");
    let fg = b.fg.clone().expect("a part file");
    let m = built(&fg);
    near(m.volume, 24000.0 - (4.0 - PI) * 60.0, "volume", &fg);
}

/// A pad hollowed by a Thickness 1 thick, inwards, its top face open: a shell whose cavity is the
/// box less a wall each side and the floor.
#[test]
fn a_thickness_inwards_is_a_shell_open_at_its_face() {
    let top = vec![
        ((-30.0, -20.0, 10.0), (30.0, -20.0, 10.0)),
        ((30.0, -20.0, 10.0), (30.0, 20.0, 10.0)),
        ((30.0, 20.0, 10.0), (-30.0, 20.0, 10.0)),
        ((-30.0, 20.0, 10.0), (-30.0, -20.0, 10.0)),
    ];
    let faces = shapes_brep(&[], &[top]);
    let d = doc(&[
        body("Thickness", &["Sketch", "Pad", "Thickness"]),
        sketch("Sketch", place(0.0), rect()),
        (
            "Pad",
            "PartDesign::Pad",
            vec![
                ("BaseFeature", "<Link value=\"\"/>".into()),
                ("Profile", "<LinkSub value=\"Sketch\"/>".into()),
                ("Length", "<Float value=\"10\"/>".into()),
                ("Shape", "<Part file=\"Faces.brp\"/>".into()),
            ],
        ),
        (
            "Thickness",
            "PartDesign::Thickness",
            vec![
                ("BaseFeature", "<Link value=\"Pad\"/>".into()),
                (
                    "Base",
                    "<LinkSub value=\"Pad\"><Sub value=\"Face1\"/></LinkSub>".into(),
                ),
                ("Value", "<Float value=\"1\"/>".into()),
                ("Reversed", "<Bool value=\"true\"/>".into()),
                ("Mode", "<Integer value=\"0\"/>".into()),
                ("Join", "<Integer value=\"0\"/>".into()),
                ("Shape", "<Part file=\"PadShape.brp\"/>".into()),
            ],
        ),
    ]);
    let b = translate(&with_shapes(&d, &[("Faces.brp", &faces)]))
        .expect("reads")
        .remove(0);
    assert_eq!(b.status(), "translated", "{:?}", b.fail);
    let fg = b.fg.expect("a part file");
    assert!(fg.contains("= shell(t, open: "), "{fg}");
    let m = built(&fg);
    near(m.volume, 24000.0 - 58.0 * 38.0 * 9.0, "volume", &fg);
}

/// A boss patterned three times along a straight edge of the base pad (its front bottom edge, run
/// from its first point to its last), and mirrored in the pad's right face: the edge's direction
/// and the face's plane, read from the pad's stored shape.
#[test]
fn a_pattern_along_an_edge_and_a_mirror_in_a_face() {
    let square = geo(&[
        line((-25.0, -5.0), (-15.0, -5.0), 0),
        line((-15.0, -5.0), (-15.0, 5.0), 0),
        line((-15.0, 5.0), (-25.0, 5.0), 0),
        line((-25.0, 5.0), (-25.0, -5.0), 0),
    ]);
    let right = vec![
        ((30.0, -20.0, 0.0), (30.0, 20.0, 0.0)),
        ((30.0, 20.0, 0.0), (30.0, 20.0, 10.0)),
        ((30.0, 20.0, 10.0), (30.0, -20.0, 10.0)),
        ((30.0, -20.0, 10.0), (30.0, -20.0, 0.0)),
    ];
    let pad_shape = shapes_brep(&[((-30.0, -20.0, 0.0), (30.0, -20.0, 0.0))], &[right]);
    let transform =
        |name: &'static str, ty: &'static str, base: &str, extra: Vec<(&'static str, String)>| -> Obj {
            let mut p = vec![
                ("BaseFeature", format!("<Link value=\"{base}\"/>")),
                (
                    "Originals",
                    "<LinkList count=\"1\"><Link value=\"Pad001\"/></LinkList>".into(),
                ),
                ("Shape", "<Part file=\"PadShape.brp\"/>".into()),
            ];
            p.extend(extra);
            (name, ty, p)
        };
    let d = doc(&[
        body(
            "Mirrored",
            &[
                "Sketch",
                "Pad",
                "Sketch001",
                "Pad001",
                "LinearPattern",
                "Mirrored",
            ],
        ),
        sketch("Sketch", place(0.0), rect()),
        (
            "Pad",
            "PartDesign::Pad",
            vec![
                ("BaseFeature", "<Link value=\"\"/>".into()),
                ("Profile", "<LinkSub value=\"Sketch\"/>".into()),
                ("Length", "<Float value=\"10\"/>".into()),
                ("Shape", "<Part file=\"Base.brp\"/>".into()),
            ],
        ),
        sketch("Sketch001", place(10.0), square),
        pad("Pad001", "Pad", "Sketch001", 5.0, &[]),
        transform(
            "LinearPattern",
            "PartDesign::LinearPattern",
            "Pad001",
            vec![
                (
                    "Direction",
                    "<LinkSub value=\"Pad\"><Sub value=\"Edge1\"/></LinkSub>".into(),
                ),
                ("Length", "<Float value=\"20\"/>".into()),
                ("Occurrences", "<Integer value=\"3\"/>".into()),
            ],
        ),
        transform(
            "Mirrored",
            "PartDesign::Mirrored",
            "LinearPattern",
            vec![(
                "MirrorPlane",
                "<LinkSub value=\"Pad\"><Sub value=\"Face1\"/></LinkSub>".into(),
            )],
        ),
    ]);
    let b = translate(&with_shapes(&d, &[("Base.brp", &pad_shape)]))
        .expect("reads")
        .remove(0);
    assert_eq!(b.status(), "translated", "{:?}", b.fail);
    let fg = b.fg.expect("a part file");
    let m = built(&fg);
    // the pad, three bosses at x = -20, -10, 0; the mirror in x = 30 puts the original boss at x = 80,
    // a body of its own, apart: only its 500 more
    near(m.volume, 24000.0 + 3.0 * 500.0 + 500.0, "volume", &fg);
}

fn label(l: &str) -> (&'static str, String) {
    ("Label", format!("<String value=\"{l}\"/>"))
}

fn ee(exprs: &[(&str, &str)]) -> (&'static str, String) {
    let xs: String = exprs
        .iter()
        .map(|(p, e)| format!("<Expression path=\"{p}\" expression=\"{e}\"/>"))
        .collect();
    (
        "ExpressionEngine",
        format!(
            "<ExpressionEngine count=\"{}\">{xs}</ExpressionEngine>",
            exprs.len()
        ),
    )
}

/// A spreadsheet of (address, content, alias) cells.
fn sheet(name: &'static str, cells: &[(&str, &str, &str)]) -> Obj {
    let cs: String = cells
        .iter()
        .map(|(a, c, al)| format!("<Cell address=\"{a}\" content=\"{c}\" alias=\"{al}\"/>"))
        .collect();
    (
        name,
        "Spreadsheet::Sheet",
        vec![(
            "cells",
            format!("<Cells Count=\"{}\" xlink=\"1\">{cs}</Cells>", cells.len()),
        )],
    )
}

fn attached(to: &str, face: &str) -> (&'static str, String) {
    (
        "Support",
        format!("<LinkSubList count=\"1\"><Link obj=\"{to}\" sub=\"{face}\"/></LinkSubList>"),
    )
}

/// A plate (60 x 40, `t` thick, from a spreadsheet), a slot pocketed `t` deep from its top face
/// (the sketch on that face), and a circle pad of the same: every number the file relates.
fn linked_plate(t: f64, hole: &str) -> String {
    let slot = geo(&[
        line((-10.0, -4.0), (10.0, -4.0), 0),
        line((10.0, -4.0), (10.0, 4.0), 0),
        line((10.0, 4.0), (-10.0, 4.0), 0),
        line((-10.0, 4.0), (-10.0, -4.0), 0),
    ]);
    let mut sk = sketch("Sketch", place(0.0), rect());
    sk.2.push(label("Plate outline"));
    let mut sk1 = sketch("Sketch001", place(t), slot);
    sk1.2.extend([label("Slot"), attached("Pad", "Face6")]);
    let mut sk2 = sketch(
        "Sketch002",
        place(t),
        geo(&[circle((20.0, 10.0), (t - 2.0) / 2.0)]),
    );
    sk2.2.extend([
        label("Boss"),
        attached("Pad", "Face6"),
        (
            "Constraints",
            format!("<ConstraintList count=\"1\"><Constrain Name=\"boss_d\" Type=\"18\" Value=\"{}\" First=\"0\" FirstPos=\"0\" Second=\"-2000\" SecondPos=\"0\" Third=\"-2000\" ThirdPos=\"0\" IsDriving=\"1\"/></ConstraintList>", t - 2.0),
        ),
        ee(&[("Constraints.boss_d", hole)]),
    ]);
    let pocket = (
        "Pocket",
        "PartDesign::Pocket",
        vec![
            ("BaseFeature", "<Link value=\"Pad\"/>".into()),
            ("Profile", "<LinkSub value=\"Sketch001\"/>".into()),
            ("Length", format!("<Float value=\"{}\"/>", t / 2.0)),
            ("Type", "<Integer value=\"0\"/>".into()),
            ("Shape", "<Part file=\"PocketShape.brp\"/>".into()),
            label("Slot cut"),
            ee(&[("Length", "&lt;&lt;Dims&gt;&gt;.t / 2")]),
        ],
    );
    let mut dims = sheet(
        "Spreadsheet",
        &[
            ("A1", "'thickness", ""),
            ("B1", &format!("{t}"), "t"),
            ("B2", "=B1 * 2", ""),
        ],
    );
    dims.2.push(label("Dims"));
    doc(&[
        dims,
        body(
            "Pad001",
            &["Sketch", "Pad", "Sketch001", "Pocket", "Sketch002", "Pad001"],
        ),
        sk,
        pad(
            "Pad",
            "",
            "Sketch",
            t,
            &[label("BaseFlange"), ee(&[("Length", "Spreadsheet.t")])],
        ),
        sk1,
        pocket,
        sk2,
        pad(
            "Pad001",
            "Pocket",
            "Sketch002",
            t,
            &[label("Boss"), ee(&[("Length", "Spreadsheet.B2 / 2")])],
        ),
    ])
}

fn one_body(data: &[u8]) -> forge_import::Body {
    let bodies = translate(data).expect("reads");
    assert_eq!(bodies.len(), 1);
    assert_eq!(bodies[0].status(), "translated", "{:?}", bodies[0].fail);
    bodies[0].clone()
}

#[test]
fn ids_are_the_labels_and_say_where_they_came_from() {
    let b = one_body(&file(linked_plate(8.0, "Spreadsheet.t - 2")));
    let fg = b.fg.clone().unwrap();
    for want in [
        "base_flange = extrude(plate_outline, d)",
        "slot_cut = cut(slot_, d)",
        "boss = extrude(boss_2, d)",
        "# FreeCAD base_flange = Pad \"BaseFlange\", plate_outline = Sketch \"Plate outline\"\n",
        "# FreeCAD slot_cut = Pocket \"Slot cut\", slot_ = Sketch001 \"Slot\"\n",
    ] {
        assert!(fg.contains(want), "{want}\n{fg}");
    }
    let names: Vec<(&str, &str, &str)> = b
        .names
        .iter()
        .map(|n| (n.forge.as_str(), n.name.as_str(), n.label.as_str()))
        .collect();
    assert_eq!(
        names,
        [
            ("base_flange", "Pad", "BaseFlange"),
            ("plate_outline", "Sketch", "Plate outline"),
            ("slot_cut", "Pocket", "Slot cut"),
            ("slot_", "Sketch001", "Slot"),
            ("boss", "Pad001", "Boss"),
            ("boss_2", "Sketch002", "Boss"),
        ]
    );
    assert_eq!((b.done, b.features.len(), b.at.clone()), (3, 3, None));
    // the same file, the same bytes
    let again = one_body(&file(linked_plate(8.0, "Spreadsheet.t - 2")));
    assert_eq!(again.fg, b.fg);
    built(&fg);
}

/// The part's volume with every shared param `name` set to `v`.
fn volume_with(fg: &str, name: &str, v: &str) -> f64 {
    let at = fg.find(&format!("shared {name} = ")).expect("the shared param");
    let end = at + fg[at..].find('\n').unwrap();
    let edited = format!("{}shared {name} = {v}{}", &fg[..at], &fg[end..]);
    built(&edited).volume
}

#[test]
fn a_linked_dimension_drives_every_feature_that_reads_it() {
    let b = one_body(&file(linked_plate(8.0, "Spreadsheet.t - 2")));
    let fg = b.fg.clone().unwrap();
    for want in [
        "shared t_ = 8\n",
        "param base_flange.d = t_\n",
        "param slot_.d = base_flange.d\n",
        "param slot_cut.d = t_ / 2\n",
        "shared dims_b2 = t_ * 2\n",
        "param boss.d = dims_b2 / 2\n",
        "param boss_2.d = base_flange.d\n",
        "param boss_2.boss_d = t_ - 2\n",
        "param boss_2.boss_d_r = boss_d / 2\n",
        "c0 = circle(p[0], boss_d_r)",
    ] {
        assert!(fg.contains(want), "{want}\n{fg}");
    }
    assert!(b.warnings.is_empty(), "{:?}", b.warnings);
    // FreeCAD's part: the plate, less the slot half its depth, plus the boss on its top
    let vol = |t: f64| 2400.0 * t - 160.0 * t / 2.0 + PI * ((t - 2.0) / 2.0).ipow(2) * t;
    near(built(&fg).volume, vol(8.0), "volume", &fg);
    // one edit: the plate, the slot's depth and the boss's sketch, length and diameter all follow
    near(volume_with(&fg, "t_", "12"), vol(12.0), "volume at t = 12", &fg);
    let sources: Vec<&str> = b.links.iter().map(|l| l.source.as_str()).collect();
    assert!(
        sources.contains(&"BaseFlange.Length = Spreadsheet.t"),
        "{sources:?}"
    );
    assert!(
        sources.contains(&"Slot lies on BaseFlange's far face"),
        "{sources:?}"
    );
}

#[test]
fn an_expression_forge_cannot_say_keeps_its_value_and_says_so() {
    let b = one_body(&file(linked_plate(8.0, "floor(Spreadsheet.t) - 2")));
    let fg = b.fg.clone().unwrap();
    assert!(fg.contains("param boss_2.boss_d = 6\n"), "{fg}");
    assert_eq!(
        b.warnings,
        [
            "Boss.Constraints.boss_d: `floor(Spreadsheet.t) - 2` kept as its value (the function floor, which Forge has no word for)"
        ]
    );
    built(&fg);
}

#[test]
fn equal_numbers_the_file_does_not_relate_stay_apart_as_hints() {
    let d = doc(&[
        body("Pocket", &["Sketch", "Pad", "Sketch001", "Pocket"]),
        sketch("Sketch", place(0.0), rect()),
        pad("Pad", "", "Sketch", 10.0, &[]),
        sketch("Sketch001", place(10.0), geo(&[circle((20.0, 10.0), 3.0)])),
        (
            "Pocket",
            "PartDesign::Pocket",
            vec![
                ("BaseFeature", "<Link value=\"Pad\"/>".into()),
                ("Profile", "<LinkSub value=\"Sketch001\"/>".into()),
                ("Length", "<Float value=\"10\"/>".into()),
                ("Type", "<Integer value=\"0\"/>".into()),
                ("Shape", "<Part file=\"PocketShape.brp\"/>".into()),
            ],
        ),
    ]);
    let b = one_body(&file(d));
    let fg = b.fg.clone().unwrap();
    // the sketch is placed, not attached: nothing relates it either
    assert!(
        fg.contains("param pad.d = 10\n") && fg.contains("param pocket.d = 10\n"),
        "{fg}"
    );
    assert!(b.links.is_empty(), "{:?}", b.links);
    assert_eq!(
        b.hints,
        ["pad.d, pocket.d are each 10: the same dimension? FreeCAD does not relate them"]
    );
}

#[test]
fn the_bodies_asked_for_are_the_same_bytes_as_all_of_them() {
    let data = file(linked_plate(8.0, "Spreadsheet.t - 2"));
    let infos = forge_import::fcstd::bodies(&data).unwrap();
    assert_eq!(
        infos,
        [forge_import::fcstd::BodyInfo {
            name: "Body".into(),
            label: "Body".into(),
            features: 3
        }]
    );
    let all = forge_import::fcstd::import("Plate.FCStd", &data, None).unwrap();
    let one = forge_import::fcstd::import("dir/Plate.v2.FCStd", &data, Some(&["Body".into()])).unwrap();
    let none = forge_import::fcstd::import("Plate.FCStd", &data, Some(&[])).unwrap();
    assert_eq!(all.files, ["Plate.Body.fg"]);
    assert_eq!(all.writes().collect::<Vec<_>>(), one.writes().collect::<Vec<_>>());
    assert!(none.bodies.is_empty() && none.writes().next().is_none());
    let j = all.json(0).to_string();
    assert!(
        j.starts_with(
            "{\"file\":\"Plate\",\"body\":\"Body\",\"status\":\"translated\",\"why\":\"\",\"approx\":false,"
        ),
        "{j}"
    );
}

/// The whole text of a small linked part: the same here and in the browser's build (the wasm
/// tests run this too), so native and wasm translate alike.
#[test]
fn a_linked_part_is_written_the_same_everywhere() {
    let b = one_body(&file(linked_plate(7.9, "Spreadsheet.t - 2")));
    let fg = b.fg.unwrap();
    let head: Vec<&str> = fg.lines().take(16).collect();
    assert_eq!(
        head,
        [
            "# FreeCAD body Body: Pad, Pocket, Pad",
            "sketch ref(on: xy) {",
            "}",
            "# Dims.t",
            "shared t_ = 7.9",
            "# Dims.B2",
            "shared dims_b2 = t_ * 2",
            "# FreeCAD base_flange = Pad \"BaseFlange\", plate_outline = Sketch \"Plate outline\"",
            "param plate_outline.p = [(-30, -20), (30, -20), (30, 20), (-30, 20)]",
            "sketch plate_outline(on: ref) {",
            "  l0 = line(p[0], p[1])",
            "  l1 = line(p[1], p[2])",
            "  l2 = line(p[2], p[3])",
            "  l3 = line(p[3], p[0])",
            "}",
            "param base_flange.d = t_",
        ]
    );
}

#[test]
fn a_refusal_says_freecads_words_and_what_would_work() {
    let mut pocket = pad("Pocket", "Pad", "Sketch001", 4.0, &[label("Vent")]);
    pocket.1 = "PartDesign::Pocket";
    pocket.2.retain(|p| p.0 != "Type");
    pocket.2.push(("Type", "<Integer value=\"3\"/>".into()));
    let d = doc(&[
        body("Pocket", &["Sketch", "Pad", "Sketch001", "Pocket"]),
        sketch("Sketch", place(0.0), rect()),
        pad("Pad", "", "Sketch", 10.0, &[]),
        sketch("Sketch001", place(10.0), geo(&[circle((20.0, 10.0), 3.0)])),
        pocket,
    ]);
    let b = translate(&file(d)).unwrap().remove(0);
    assert_eq!(b.status(), "untranslated");
    assert_eq!((b.done, b.at.as_deref()), (1, Some("Vent (Pocket)")));
    let (text, raw) = b.problem().unwrap();
    assert_eq!(
        text,
        "Vent (Pocket) runs Up to face, which isn't translated yet: set it to Dimension, Two dimensions, \
         Through all or To first in FreeCAD, or draw the cut in Forge after import"
    );
    assert_eq!(raw.as_deref(), Some("Type = 3"));
}
