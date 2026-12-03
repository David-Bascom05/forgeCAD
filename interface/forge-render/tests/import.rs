//! File > Import in the app: a FreeCAD document's bodies chosen in its dialog, translated by
//! `forge_import::fcstd::import` in the background, written byte for byte as `forgecad import`
//! writes them (`Imported::writes`), reported, and opened as parts. A STEP model becomes the part
//! `forgecad import` makes of one. The agent's `project_import` is the same import.
//! `FORGE_UI_SHOTS=DIR` keeps pictures (research/import/shots).

use forge_render::gui::{Gui, Headless};
use forge_render::import::{Job, Kind, Outcome, run};
use forge_render::shell::Action;
use forge_render::shell::import_ui::Stage;
use std::path::{Path, PathBuf};
use std::sync::Arc;

// ----- a small FreeCAD document, made here (as forge-import's tests make theirs) ---------------

/// A zip of stored members (no CRC: the reader does not check one).
fn zip(members: &[(&str, &str)]) -> Vec<u8> {
    let (mut out, mut dir) = (vec![], vec![]);
    let le16 = |v: &mut Vec<u8>, x: usize| v.extend_from_slice(&(x as u16).to_le_bytes());
    let le32 = |v: &mut Vec<u8>, x: usize| v.extend_from_slice(&(x as u32).to_le_bytes());
    for (name, data) in members {
        let off = out.len();
        let body = data.as_bytes();
        le32(&mut out, 0x0403_4b50);
        out.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        le32(&mut out, body.len());
        le32(&mut out, data.len());
        le16(&mut out, name.len());
        le16(&mut out, 0);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(body);
        le32(&mut dir, 0x0201_4b50);
        dir.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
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

fn line(a: (f64, f64), b: (f64, f64)) -> String {
    format!(
        "<Geometry type=\"Part::GeomLineSegment\"><LineSegment StartX=\"{}\" StartY=\"{}\" StartZ=\"0\" EndX=\"{}\" EndY=\"{}\" EndZ=\"0\"/><Construction value=\"0\"/></Geometry>",
        a.0, a.1, b.0, b.1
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

fn rect(w: f64, h: f64) -> String {
    let (x, y) = (w / 2.0, h / 2.0);
    geo(&[
        line((-x, -y), (x, -y)),
        line((x, -y), (x, y)),
        line((x, y), (-x, y)),
        line((-x, y), (-x, -y)),
    ])
}

type Obj = (String, &'static str, Vec<(&'static str, String)>);

fn label(s: &str) -> (&'static str, String) {
    ("Label", format!("<String value=\"{s}\"/>"))
}

fn body(name: &str, shown: &str, tip: &str, group: &[&str]) -> Obj {
    let links: String = group.iter().map(|g| format!("<Link value=\"{g}\"/>")).collect();
    (
        name.into(),
        "PartDesign::Body",
        vec![
            label(shown),
            ("Tip", format!("<Link value=\"{tip}\"/>")),
            (
                "Group",
                format!("<LinkList count=\"{}\">{links}</LinkList>", group.len()),
            ),
        ],
    )
}

fn sketch(name: &str, z: f64, g: String) -> Obj {
    (
        name.into(),
        "Sketcher::SketchObject",
        vec![("Placement", place(z)), ("Geometry", g)],
    )
}

/// A pad or pocket: `ty` 0 a length, 3 up to a face (which no Forge statement makes).
fn feature(name: &str, shown: &str, kind: &'static str, base: &str, sk: &str, length: f64, ty: u8) -> Obj {
    (
        name.into(),
        kind,
        vec![
            label(shown),
            ("BaseFeature", format!("<Link value=\"{base}\"/>")),
            ("Profile", format!("<LinkSub value=\"{sk}\"/>")),
            ("Length", format!("<Float value=\"{length}\"/>")),
            ("Type", format!("<Integer value=\"{ty}\"/>")),
            ("Shape", "<Part file=\"Shape.brp\"/>".into()),
        ],
    )
}

/// One straight edge, as FreeCAD stores a shape (forge-import's tests' own).
const EDGE: &str = "DBRep_DrawableShape\n\nCASCADE Topology V1, (c) Matra-Datavision\nLocations 0\nCurve2ds 0\nCurves 1\n1 0 -20 10 1 0 0\nPolygon3D 0\nPolygonOnTriangulations 0\nSurfaces 0\nTriangulations 0\n\nTShapes 3\nVe\n1e-07\n-30 -20 10\n0 0\n\n0101101\n*\nVe\n1e-07\n30 -20 10\n0 0\n\n0101101\n*\nEd\n 1e-07 1 1 0\n1  1 0 -30 30\n0\n\n0101000\n+3 0 -2 0 *\n\n+1 0\n";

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

/// Cover's refusal as the report words it: the feature first, what would work.
const VENT: &str = "Not translated: Vent (Pocket001) runs Up to face, which isn't translated yet: \
                    set it to Dimension, Two dimensions, Through all or To first in FreeCAD, or draw \
                    the cut in Forge after import";

fn with(mut o: Obj, more: &[(&'static str, String)]) -> Obj {
    o.2.extend(more.iter().cloned());
    o
}

/// FreeCAD's expressions on an object's properties: (path, expression).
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

/// A sketch attached to a face of a feature.
fn attached(to: &str, face: &str) -> (&'static str, String) {
    (
        "Support",
        format!("<LinkSubList count=\"1\"><Link obj=\"{to}\" sub=\"{face}\"/></LinkSubList>"),
    )
}

/// A spreadsheet of (address, content, alias) cells.
fn sheet(name: &str, shown: &str, cells: &[(&str, &str, &str)]) -> Obj {
    let cs: String = cells
        .iter()
        .map(|(a, c, al)| format!("<Cell address=\"{a}\" content=\"{c}\" alias=\"{al}\"/>"))
        .collect();
    (
        name.into(),
        "Spreadsheet::Sheet",
        vec![
            label(shown),
            (
                "cells",
                format!("<Cells Count=\"{}\" xlink=\"1\">{cs}</Cells>", cells.len()),
            ),
        ],
    )
}

/// Two bodies. Bracket (as forge-import's `linked_plate`): a plate 8 thick from a spreadsheet's
/// `t`, a slot pocketed `t / 2` from its top face, a boss of diameter `t - 2` (a named constraint)
/// padded `B2 / 2` (B2 = B1 * 2): every number related, labels on everything; it translates.
/// Cover: a pad, then a pocket up to a face, which no Forge statement makes: refused there.
fn bracket() -> Vec<u8> {
    let slot = geo(&[
        line((-10.0, -4.0), (10.0, -4.0)),
        line((10.0, -4.0), (10.0, 4.0)),
        line((10.0, 4.0), (-10.0, 4.0)),
        line((-10.0, 4.0), (-10.0, -4.0)),
    ]);
    let boss_d = "<ConstraintList count=\"1\"><Constrain Name=\"boss_d\" Type=\"18\" Value=\"6\" First=\"0\" FirstPos=\"0\" Second=\"-2000\" SecondPos=\"0\" Third=\"-2000\" ThirdPos=\"0\" IsDriving=\"1\"/></ConstraintList>";
    let d = doc(&[
        sheet(
            "Spreadsheet",
            "Dims",
            &[("A1", "'thickness", ""), ("B1", "8", "t"), ("B2", "=B1 * 2", "")],
        ),
        body(
            "Body",
            "Bracket",
            "Pad001",
            &["Sketch", "Pad", "Sketch001", "Pocket", "Sketch002", "Pad001"],
        ),
        with(sketch("Sketch", 0.0, rect(60.0, 40.0)), &[label("Plate outline")]),
        with(
            feature("Pad", "BaseFlange", "PartDesign::Pad", "", "Sketch", 8.0, 0),
            &[ee(&[("Length", "Spreadsheet.t")])],
        ),
        with(
            sketch("Sketch001", 8.0, slot),
            &[label("Slot"), attached("Pad", "Face6")],
        ),
        with(
            feature(
                "Pocket",
                "Slot cut",
                "PartDesign::Pocket",
                "Pad",
                "Sketch001",
                4.0,
                0,
            ),
            &[ee(&[("Length", "&lt;&lt;Dims&gt;&gt;.t / 2")])],
        ),
        with(
            sketch("Sketch002", 8.0, geo(&[circle((20.0, 10.0), 3.0)])),
            &[
                label("Boss"),
                attached("Pad", "Face6"),
                ("Constraints", boss_d.into()),
                ee(&[("Constraints.boss_d", "Spreadsheet.t - 2")]),
            ],
        ),
        with(
            feature("Pad001", "Boss", "PartDesign::Pad", "Pocket", "Sketch002", 8.0, 0),
            &[ee(&[("Length", "Spreadsheet.B2 / 2")])],
        ),
        body(
            "Body001",
            "Cover",
            "Pocket001",
            &["Sketch003", "Pad002", "Sketch004", "Pocket001"],
        ),
        sketch("Sketch003", 0.0, rect(30.0, 20.0)),
        feature("Pad002", "Lid", "PartDesign::Pad", "", "Sketch003", 4.0, 0),
        sketch("Sketch004", 4.0, geo(&[circle((0.0, 0.0), 3.0)])),
        feature(
            "Pocket001",
            "Vent",
            "PartDesign::Pocket",
            "Pad002",
            "Sketch004",
            2.0,
            3,
        ),
    ]);
    zip(&[("Document.xml", d.as_str()), ("Shape.brp", EDGE)])
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("fg-import-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Every file in a folder, by name, and its bytes.
fn folder(d: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    std::fs::read_dir(d)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| {
            (
                e.file_name().to_string_lossy().into_owned(),
                std::fs::read(e.path()).unwrap(),
            )
        })
        .collect()
}

// ----- the import's files are the CLI's ---------------------------------------------------------

#[test]
fn the_apps_import_writes_the_bytes_the_cli_writes() {
    let data = bracket();
    let cli = forge_import::fcstd::import("Bracket.FCStd", &data, None).expect("reads");
    let want: std::collections::BTreeMap<String, Vec<u8>> = cli
        .writes()
        .map(|(n, t)| (n.to_string(), t.as_bytes().to_vec()))
        .collect();
    assert!(!want.is_empty(), "nothing to write: {:?}", cli.bodies);
    let dir = scratch("bytes");
    let r = run(&Job {
        file: "Bracket.FCStd".into(),
        data: Arc::new(data.clone()),
        dir: dir.clone(),
        only: None,
    })
    .expect("imported");
    // the same files, the same bytes, nothing else
    assert_eq!(folder(&dir), want);
    assert_eq!(r.rows.len(), 2);
    assert_eq!(r.parts.len(), want.len());
    // the report, in words: Bracket in, Cover refused at its pocket, named
    let b = &r.rows[0];
    assert_eq!(b.title, "Bracket (Body)");
    assert_eq!(b.outcome, Outcome::Translated, "{b:?}");
    assert_eq!(b.detail, "3 of 3 features translated · 7 linked params");
    let c = &r.rows[1];
    assert_eq!(c.title, "Cover (Body001)");
    assert_ne!(c.outcome, Outcome::Translated, "{c:?}");
    let why = c.problem.as_deref().expect("why");
    // the FreeCAD feature at fault, named, and why in words
    assert_eq!(why, VENT);
    // its raw value, for the hover; what to do, as nothing of it was saved
    assert_eq!(c.raw.as_deref(), Some("Type = 3"));
    assert_eq!(
        c.remedy.as_deref(),
        Some("Its 1 translated feature isn't saved; import again after changing Vent")
    );
    assert!(r.summary.starts_with("Imported "), "{}", r.summary);
    assert_eq!(
        r.summary,
        "Imported 1 of 2 bodies · 4 of 5 features translated · 7 linked params"
    );
    // the CLI's --json lines, as the agent's tool answers
    assert_eq!(r.json.len(), 2);
    assert_eq!(r.json[0], cli.json(0));

    // one body asked for: its file is the same bytes
    let one = scratch("one");
    let r = run(&Job {
        file: "Bracket.FCStd".into(),
        data: Arc::new(data),
        dir: one.clone(),
        only: Some(vec!["Body".into()]),
    })
    .unwrap();
    assert_eq!(r.rows.len(), 1);
    let got = folder(&one);
    assert_eq!(got.len(), 1);
    assert_eq!(got.get("Bracket.Body.fg"), want.get("Bracket.Body.fg"));
    // and the part builds
    let src = String::from_utf8(got["Bracket.Body.fg"].clone()).unwrap();
    let (built, _) = forge_lang::run(&src, forge_lang::Options::default(), Default::default());
    assert!(built.errors.is_empty(), "{src}");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&one);
}

#[test]
fn a_step_model_becomes_the_part_the_cli_makes_of_it() {
    let step = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/rack18u/asm/order/RACK-322_latch_base.step");
    let Ok(data) = std::fs::read(&step) else {
        eprintln!("skipped: no {}", step.display());
        return;
    };
    let dir = scratch("step");
    let r = run(&Job {
        file: "RACK-322_latch_base.step".into(),
        data: Arc::new(data.clone()),
        dir: dir.clone(),
        only: None,
    })
    .expect("imported");
    let part = std::fs::read_to_string(dir.join("RACK-322_latch_base.fg")).unwrap();
    // as forge-cli's model.rs writes it
    assert!(
        part.ends_with("body = import(\"RACK-322_latch_base.step\")\n"),
        "{part}"
    );
    assert!(part.starts_with("# RACK-322_latch_base.step: "), "{part}");
    assert_eq!(std::fs::read(dir.join("RACK-322_latch_base.step")).unwrap(), data);
    assert_eq!(
        r.parts,
        vec![dir.join("RACK-322_latch_base.fg").display().to_string()]
    );
    // again: nothing overwritten
    let again = run(&Job {
        file: "RACK-322_latch_base.step".into(),
        data: Arc::new(data),
        dir: dir.clone(),
        only: None,
    });
    assert!(again.unwrap_err().contains("not overwritten"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_import_does_not_read_is_refused_in_words() {
    assert_eq!(forge_render::import::kind_of("a.FCStd"), Some(Kind::FreeCad));
    assert_eq!(forge_render::import::kind_of("a.STP"), Some(Kind::Model));
    assert_eq!(forge_render::import::kind_of("a.fg"), None);
    let e =
        forge_render::shell::import_ui::ImportDlg::new("notes.txt", vec![], ".".into(), false).unwrap_err();
    assert!(e.starts_with("notes.txt: Import reads FreeCAD (.FCStd)"), "{e}");
    let e = forge_render::shell::import_ui::ImportDlg::new("x.FCStd", b"nope".to_vec(), ".".into(), false)
        .unwrap_err();
    assert!(e.starts_with("x.FCStd: "), "{e}");
}

// ----- the agent's tool -----------------------------------------------------------------------

#[test]
fn the_agents_project_import_is_the_same_import() {
    let root = scratch("agent").canonicalize().unwrap();
    std::fs::create_dir_all(root.join("imports")).unwrap();
    std::fs::write(root.join("imports/Bracket.FCStd"), bracket()).unwrap();
    let (tools, _) = forge_render::agent::apptools::AppTools::new(Arc::new(|| {}));
    tools.set_dir(&root);
    let reply = tools.call(
        "project_import",
        forge_agent::json::Json::obj(vec![("file", "imports/Bracket.FCStd".into())]),
    );
    assert!(!reply.error, "{}", reply.text);
    let j = forge_agent::json::Json::parse(&reply.text).unwrap();
    let cli = forge_import::fcstd::import("Bracket.FCStd", &bracket(), None).unwrap();
    for (name, text) in cli.writes() {
        assert_eq!(
            std::fs::read_to_string(root.join("imports").join(name)).unwrap(),
            text
        );
    }
    let bodies = match j.get("bodies") {
        Some(forge_agent::json::Json::Arr(b)) => b.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(bodies, vec![cli.json(0), cli.json(1)]);
    let _ = std::fs::remove_dir_all(&root);
}

// ----- the dialog, its loading state, its report, the parts opened ----------------------------

fn shot(h: &mut Headless, name: &str) {
    for _ in 0..6 {
        h.step();
    }
    if let Ok(dir) = std::env::var("FORGE_UI_SHOTS")
        && let Ok(png) = h.png()
    {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(Path::new(&dir).join(format!("{name}.png")), png).unwrap();
    }
}

fn param(g: &Gui, key: &str) -> forge_render::shell::fg::ParamRow {
    g.shell
        .fg
        .as_ref()
        .and_then(|f| f.params.iter().find(|p| p.key.to_string() == key))
        .unwrap_or_else(|| panic!("no param {key}"))
        .clone()
}

fn stage(g: &Gui) -> Option<&Stage> {
    g.shell.import.as_ref().map(|d| &d.stage)
}

/// The whole of it at one window size: File > Import… asks the host for a file; the file's
/// dialog lists both bodies ticked, the folder and Open after import; Cover unticked, Import:
/// the loading state where the report will be, then the report, and Bracket's part open.
fn flow(size: (f32, f32), shots: bool) {
    let tag = format!("{}x{}", size.0, size.1);
    let mut h = match Headless::new(size, 1.0) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    h.step();
    let dir = scratch(&format!("ui-{tag}"));
    let src = dir.join("Bracket.FCStd");
    std::fs::write(&src, bracket()).unwrap();
    // Home first (no document open): a new part's title bar has the File menu
    assert!(h.click("docs:new"), "no New on Home");
    h.step();
    assert!(h.click("docs:new:part"));
    h.step();
    h.step();
    assert!(!h.gui.shell.home_active());
    // File > Import…: the host's picker asked for
    assert!(h.click("file"), "no File button");
    h.step();
    h.step();
    assert!(
        h.gui.shell.place("file-menu:Import…").is_some(),
        "no Import… in the File menu"
    );
    if shots {
        shot(&mut h, &format!("native-{tag}-1-file-menu"));
    }
    let r = h.gui.shell.place("file-menu:Import…").unwrap();
    h.move_to(r.center().x, r.center().y);
    h.step();
    h.button(true);
    let mut asked = h.step().host.contains(&Action::Import);
    h.button(false);
    for _ in 0..3 {
        asked |= h.step().host.contains(&Action::Import);
    }
    assert!(asked, "Import… asked the host for no file");
    assert!(!h.gui.shell.file_menu);
    // the host's answer: the file
    h.gui.import_file(src.to_str().unwrap());
    h.step();
    h.step();
    {
        let d = h.gui.shell.import.as_ref().expect("the dialog");
        assert_eq!(d.file, "Bracket.FCStd");
        assert_eq!(
            d.dir,
            dir.display().to_string(),
            "the file's own folder by default"
        );
        assert!(d.open_after);
        assert_eq!(d.bodies.len(), 2);
        assert!(d.bodies.iter().all(|b| b.on), "every body ticked");
        assert_eq!(d.bodies[0].info.features, 3);
    }
    for p in [
        "import:body:Body",
        "import:body:Body001",
        "import:folder",
        "import:choose",
        "import:open-after",
        "import:ok",
    ] {
        assert!(h.gui.shell.place(p).is_some(), "no {p}");
    }
    // the keyboard is on Import (STANDARD §9: where the user acts first)
    assert!(
        h.gui.ctx.memory(|m| m.focused().is_some()),
        "nothing has the keyboard"
    );
    if shots {
        shot(&mut h, &format!("native-{tag}-2-bodies"));
    }
    // Choose…: the host's folder picker
    assert!(h.click("import:choose"));
    let mut folder_asked = false;
    for _ in 0..3 {
        folder_asked |= h.step().host.contains(&Action::ImportFolder);
    }
    assert!(folder_asked, "Choose… asked for no folder");
    let out = dir.join("parts");
    h.gui.import_folder(out.to_str().unwrap());
    // Cover left out; held, so its loading state can be seen
    assert!(h.click("import:body:Body001"));
    h.step();
    assert!(!h.gui.shell.import.as_ref().unwrap().bodies[1].on);
    h.gui.shell.import.as_mut().unwrap().hold = true;
    assert!(h.click("import:ok"));
    for _ in 0..4 {
        h.step();
    }
    assert_eq!(stage(&h.gui), Some(&Stage::Asked));
    assert!(h.gui.shell.place("import:loading").is_some(), "no loading state");
    if shots {
        shot(&mut h, &format!("native-{tag}-3-loading"));
    }
    // the rest of the window stays live: the File menu opens, and Esc shuts it, not the import
    assert!(h.click("file"));
    h.step();
    h.step();
    assert!(h.gui.shell.file_menu);
    h.key(egui::Key::Escape);
    h.step();
    assert!(!h.gui.shell.file_menu);
    assert_eq!(stage(&h.gui), Some(&Stage::Asked));
    assert!(!h.gui.shell.import.as_ref().unwrap().hidden);
    h.gui.shell.import.as_mut().unwrap().hold = false;
    assert!(
        h.until(|g| matches!(stage(g), Some(Stage::Done(_)))),
        "never done: {}",
        h.gui.shell.status
    );
    let Some(Stage::Done(Ok(r))) = stage(&h.gui).cloned() else {
        panic!("{:?}", stage(&h.gui))
    };
    assert_eq!(r.rows.len(), 1);
    assert_eq!(r.parts, vec![out.join("Bracket.Body.fg").display().to_string()]);
    // the CLI's bytes
    let cli = forge_import::fcstd::import("Bracket.FCStd", &bracket(), Some(&["Body".to_string()])).unwrap();
    let (name, text) = cli.writes().next().unwrap();
    assert_eq!(std::fs::read_to_string(out.join(name)).unwrap(), text);
    // opened as a part, editable as any
    assert!(
        h.until(|g| g.fg.as_ref().is_some_and(|s| s.done == s.seq) && g.view.is_some()),
        "the part never built: {}",
        h.gui.shell.status
    );
    assert_eq!(h.gui.shell.name, "Bracket.Body.fg");
    assert!(h.gui.shell.place("import:summary").is_some());
    assert!(h.gui.shell.place("import:row:0").is_some());
    if shots {
        shot(&mut h, &format!("native-{tag}-4-report"));
    }
    assert!(h.click("import:done"));
    h.step();
    assert!(h.gui.shell.import.is_none());
    // the browser: each imported feature's row shows its FreeCAD Label (its Name on hover)
    for id in ["base_flange", "slot_cut", "boss"] {
        assert!(
            h.gui.shell.place(&format!("fg:freecad:{id}")).is_some(),
            "no FreeCAD row for {id}"
        );
    }
    if shots {
        shot(&mut h, &format!("native-{tag}-5-browser-labels"));
    }
    // the Parameters panel: the linked dimensions as shared params and what reads them
    h.gui.shell.fg_command(forge_render::shell::FgCmd::Parameters);
    h.step();
    h.step();
    for key in [
        "t_",
        "dims_b2",
        "slot_cut.d",
        "base_flange.d",
        "boss.d",
        "boss_2.boss_d",
    ] {
        assert!(
            h.gui.shell.place(&format!("fg:paramname:{key}")).is_some(),
            "no {key} in Parameters"
        );
    }
    assert_eq!(param(&h.gui, "slot_cut.d").text, "t_ / 2");
    assert_eq!(param(&h.gui, "dims_b2").text, "t_ * 2");
    assert!(param(&h.gui, "t_").driving());
    if shots {
        shot(&mut h, &format!("native-{tag}-6-parameters"));
    }
    // t_ edited in place: every reader rebuilt with it
    assert!(h.click("fg:param:t_"));
    h.step();
    h.step();
    h.text("10");
    h.key(egui::Key::Enter);
    h.step();
    h.step();
    assert!(
        h.until(|g| g.fg.as_ref().is_some_and(|s| s.done == s.seq)
            && g.shell.fg.as_ref().is_some_and(|f| f
                .params
                .iter()
                .any(|p| p.key.to_string() == "slot_cut.d" && p.value.map(|v| v.0) == Some(5.0)))),
        "slot_cut.d never followed t_: {}",
        h.gui.shell.status
    );
    assert_eq!(param(&h.gui, "dims_b2").value.unwrap().0, 20.0);
    assert_eq!(param(&h.gui, "boss.d").value.unwrap().0, 10.0);
    assert_eq!(param(&h.gui, "boss_2.boss_d").value.unwrap().0, 8.0);
    assert!(
        h.gui
            .shell
            .fg
            .as_ref()
            .unwrap()
            .source
            .contains("shared t_ = 10\n")
    );
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn import_through_its_dialog_at_the_review_sizes() {
    let shots = std::env::var("FORGE_UI_SHOTS").is_ok();
    flow((1400.0, 860.0), shots);
    if shots {
        flow((1600.0, 1000.0), true);
        flow((1024.0, 700.0), true);
    }
}

#[test]
fn the_report_names_what_was_refused_and_esc_closes_it() {
    refused((1400.0, 860.0));
    if std::env::var("FORGE_UI_SHOTS").is_ok() {
        refused((1600.0, 1000.0));
        refused((1024.0, 700.0));
    }
}

/// Both bodies imported (as a page imports, to its project): Cover's refusal in the report, the
/// FreeCAD feature at fault named; Enter imports, Esc closes.
fn refused(size: (f32, f32)) {
    let tag = format!("{}x{}", size.0, size.1);
    let mut h = match Headless::new(size, 1.0) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    h.step();
    let dir = scratch(&format!("refused-{tag}"));
    h.gui
        .import_bytes("Bracket.FCStd", bracket(), dir.display().to_string(), true);
    h.step();
    let d = h.gui.shell.import.as_mut().unwrap();
    assert!(d.dir_fixed);
    d.open_after = false;
    // a page's dialog: its folder can't be chosen
    h.step();
    assert!(h.gui.shell.place("import:choose").is_none());
    // Enter on Import (it has the keyboard)
    h.key(egui::Key::Enter);
    assert!(
        h.until(|g| matches!(stage(g), Some(Stage::Done(_)))),
        "Enter did not import: {:?}",
        stage(&h.gui)
    );
    let Some(Stage::Done(Ok(r))) = stage(&h.gui).cloned() else {
        panic!()
    };
    assert_eq!(r.rows.len(), 2);
    let why = r.rows[1].problem.clone().unwrap();
    assert_eq!(why, VENT);
    // nothing opened
    assert!(h.gui.fg.is_none());
    assert!(h.gui.shell.place("import:row:1").is_some());
    shot(&mut h, &format!("native-{tag}-7-report-refused"));
    for _ in 0..3 {
        h.step();
    }
    h.key(egui::Key::Escape);
    h.step();
    h.step();
    assert!(h.gui.shell.import.is_none(), "Esc left the report up");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_step_model_imports_through_the_same_dialog_and_opens() {
    let step = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/rack18u/asm/order/RACK-322_latch_base.step");
    let Ok(data) = std::fs::read(&step) else {
        eprintln!("skipped: no {}", step.display());
        return;
    };
    let mut h = match Headless::new((1400.0, 860.0), 1.0) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    h.step();
    let dir = scratch("step-ui");
    h.gui
        .import_bytes("RACK-322_latch_base.step", data, dir.display().to_string(), false);
    h.step();
    h.step();
    assert_eq!(h.gui.shell.import.as_ref().unwrap().kind, Kind::Model);
    assert!(
        h.gui.shell.place("import:body:Body").is_none(),
        "a model has no bodies to choose"
    );
    assert!(h.click("import:ok"));
    assert!(
        h.until(|g| matches!(stage(g), Some(Stage::Done(_)))),
        "never done: {}",
        h.gui.shell.status
    );
    assert!(
        matches!(stage(&h.gui), Some(Stage::Done(Ok(_)))),
        "{:?}",
        stage(&h.gui)
    );
    assert!(
        h.until(|g| g.fg.as_ref().is_some_and(|s| s.done == s.seq) && g.view.is_some()),
        "the part never built: {}",
        h.gui.shell.status
    );
    assert_eq!(h.gui.shell.name, "RACK-322_latch_base.fg");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn file_open_of_a_freecad_file_puts_up_its_import_dialog() {
    let mut h = match Headless::new((1400.0, 860.0), 1.0) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    h.step();
    let dir = scratch("open");
    let src = dir.join("Bracket.FCStd");
    std::fs::write(&src, bracket()).unwrap();
    // what File > Open (and a file dropped on the window) hands the app
    h.gui.open(src.to_str().unwrap());
    h.step();
    let d = h.gui.shell.import.as_ref().expect("the Import dialog");
    assert_eq!((d.file.as_str(), d.bodies.len()), ("Bracket.FCStd", 2));
    assert_eq!(d.dir, dir.display().to_string());
    // nothing opened as a document
    assert!(h.gui.fg.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}
