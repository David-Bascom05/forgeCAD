//! `forgecad import FILE.FCStd` as a user runs it, on a small FreeCAD document made here: the part
//! files it writes are the bytes `forge_import::fcstd::import` gives (the translation the app's
//! File > Import runs), and its `--json` lines are that import's. Native only: it starts
//! `forgecad` as a process.
#![cfg(not(target_os = "wasi"))]

use std::path::{Path, PathBuf};
use std::process::Command;

/// A zip of stored members (no CRC: the reader does not check one).
fn zip(members: &[(&str, &str)]) -> Vec<u8> {
    let (mut out, mut dir) = (vec![], vec![]);
    let le16 = |v: &mut Vec<u8>, x: usize| v.extend_from_slice(&(x as u16).to_le_bytes());
    let le32 = |v: &mut Vec<u8>, x: usize| v.extend_from_slice(&(x as u32).to_le_bytes());
    for (name, data) in members {
        let off = out.len();
        le32(&mut out, 0x0403_4b50);
        out.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        le32(&mut out, data.len());
        le32(&mut out, data.len());
        le16(&mut out, name.len());
        le16(&mut out, 0);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data.as_bytes());
        le32(&mut dir, 0x0201_4b50);
        dir.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        le32(&mut dir, data.len());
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

/// One straight edge: a stored shape for the pad (the reader needs one to read).
const EDGE: &str = "DBRep_DrawableShape\n\nCASCADE Topology V1, (c) Matra-Datavision\nLocations 0\nCurve2ds 0\nCurves 1\n1 0 -20 10 1 0 0\nPolygon3D 0\nPolygonOnTriangulations 0\nSurfaces 0\nTriangulations 0\n\nTShapes 3\nVe\n1e-07\n-30 -20 10\n0 0\n\n0101101\n*\nVe\n1e-07\n30 -20 10\n0 0\n\n0101101\n*\nEd\n 1e-07 1 1 0\n1  1 0 -30 30\n0\n\n0101000\n+3 0 -2 0 *\n\n+1 0\n";

/// Two bodies: a plate whose thickness a spreadsheet's alias sets, and a second plate.
fn document() -> String {
    let line = |a: (i32, i32), b: (i32, i32)| {
        format!(
            "<Geometry type=\"Part::GeomLineSegment\"><LineSegment StartX=\"{}\" StartY=\"{}\" StartZ=\"0\" EndX=\"{}\" EndY=\"{}\" EndZ=\"0\"/><Construction value=\"0\"/></Geometry>",
            a.0, a.1, b.0, b.1
        )
    };
    let rect = [
        ((-30, -20), (30, -20)),
        ((30, -20), (30, 20)),
        ((30, 20), (-30, 20)),
        ((-30, 20), (-30, -20)),
    ]
    .map(|(a, b)| line(a, b))
    .concat();
    let place = "<PropertyPlacement Px=\"0\" Py=\"0\" Pz=\"0\" Q0=\"0\" Q1=\"0\" Q2=\"0\" Q3=\"1\" A=\"0\" Ox=\"0\" Oy=\"0\" Oz=\"1\"/>";
    let prop = |k: &str, v: &str| format!("<Property name=\"{k}\" type=\"x\">{v}</Property>");
    let obj = |n: &str, ps: &[String]| {
        format!(
            "<Object name=\"{n}\"><Properties Count=\"{}\">{}</Properties></Object>",
            ps.len(),
            ps.concat()
        )
    };
    let label = |l: &str| prop("Label", &format!("<String value=\"{l}\"/>"));
    let body = |n: &str, tip: &str, sk: &str, l: &str| {
        obj(
            n,
            &[
                prop("Tip", &format!("<Link value=\"{tip}\"/>")),
                prop(
                    "Group",
                    &format!(
                        "<LinkList count=\"2\"><Link value=\"{sk}\"/><Link value=\"{tip}\"/></LinkList>"
                    ),
                ),
                label(l),
            ],
        )
    };
    let sketch = |n: &str, l: &str| {
        obj(
            n,
            &[
                prop("Placement", place),
                prop(
                    "Geometry",
                    &format!("<GeometryList count=\"4\">{rect}</GeometryList>"),
                ),
                label(l),
            ],
        )
    };
    let pad = |n: &str, sk: &str, len: &str, l: &str, e: &str| {
        let mut ps = vec![
            prop("BaseFeature", "<Link value=\"\"/>"),
            prop("Profile", &format!("<LinkSub value=\"{sk}\"/>")),
            prop("Length", &format!("<Float value=\"{len}\"/>")),
            prop("Type", "<Integer value=\"0\"/>"),
            prop("Shape", "<Part file=\"PadShape.brp\"/>"),
            label(l),
        ];
        if !e.is_empty() {
            ps.push(prop("ExpressionEngine", &format!("<ExpressionEngine count=\"1\"><Expression path=\"Length\" expression=\"{e}\"/></ExpressionEngine>")));
        }
        obj(n, &ps)
    };
    let types = [
        ("Spreadsheet", "Spreadsheet::Sheet"),
        ("Body", "PartDesign::Body"),
        ("Sketch", "Sketcher::SketchObject"),
        ("Pad", "PartDesign::Pad"),
        ("Body001", "PartDesign::Body"),
        ("Sketch001", "Sketcher::SketchObject"),
        ("Pad001", "PartDesign::Pad"),
    ]
    .map(|(n, t)| format!("<Object type=\"{t}\" name=\"{n}\"/>"))
    .concat();
    let data = [
        obj("Spreadsheet", &[prop("cells", "<Cells Count=\"1\" xlink=\"1\"><Cell address=\"B1\" content=\"6\" alias=\"thickness\"/></Cells>")]),
        body("Body", "Pad", "Sketch", "Bracket"),
        sketch("Sketch", "Outline"),
        pad("Pad", "Sketch", "6", "BaseFlange", "Spreadsheet.thickness"),
        body("Body001", "Pad001", "Sketch001", "Spacer"),
        sketch("Sketch001", "Outline"),
        pad("Pad001", "Sketch001", "6", "Spacer plate", ""),
    ]
    .concat();
    format!(
        "<?xml version='1.0' encoding='utf-8'?>\n<Document SchemaVersion=\"4\" FileVersion=\"1\"><Objects Count=\"7\">{types}</Objects><ObjectData Count=\"7\">{data}</ObjectData></Document>\n"
    )
}

fn scratch(name: &str) -> PathBuf {
    let d = forge_dirs::temp_dir().join(format!("forgecad-fcstd-{name}-{}", forge_dirs::process_id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn forgecad(dir: &Path, args: &[&str]) -> (bool, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_forgecad"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    (
        o.status.success(),
        String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr),
    )
}

#[test]
fn the_cli_writes_the_bytes_the_shared_import_gives() {
    let d = scratch("same");
    let data = zip(&[("Document.xml", &document()), ("PadShape.brp", EDGE)]);
    let src = d.join("Bracket.FCStd");
    std::fs::write(&src, &data).unwrap();
    let out = d.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let (ok, text) = forgecad(
        &d,
        &[
            "import",
            src.to_str().unwrap(),
            "-o",
            out.to_str().unwrap(),
            "--json",
        ],
    );
    assert!(ok, "{text}");
    let imp = forge_import::fcstd::import("Bracket.FCStd", &data, None).unwrap();
    let writes: Vec<(&str, &str)> = imp.writes().collect();
    assert_eq!(writes.len(), 2, "{text}");
    for (name, fg) in &writes {
        let got = std::fs::read(out.join(name)).unwrap_or_else(|e| panic!("{name}: {e}\n{text}"));
        assert_eq!(got, fg.as_bytes(), "{name}");
    }
    let lines: Vec<String> = (0..imp.bodies.len()).map(|i| imp.json(i).to_string()).collect();
    assert_eq!(text.lines().collect::<Vec<_>>(), lines);
    // the bracket's thickness is the spreadsheet's alias; the spacer's is its own number
    let bracket = std::fs::read_to_string(out.join("Bracket.Body.fg")).unwrap();
    assert!(
        bracket.contains("shared thickness = 6\n") && bracket.contains("param base_flange.d = thickness\n"),
        "{bracket}"
    );
    let spacer = std::fs::read_to_string(out.join("Bracket.Body001.fg")).unwrap();
    assert!(
        spacer.contains("param spacer_plate.d = 6\n") && !spacer.contains("shared"),
        "{spacer}"
    );
    let (ok, built) = forgecad(&d, &["build", out.join("Bracket.Body.fg").to_str().unwrap()]);
    assert!(ok, "{built}");
}
