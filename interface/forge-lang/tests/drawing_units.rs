//! Inch drawings: `sheet(.., units: "in")` writes its dimensions as ASME Y14.5 does (3 places,
//! no zero before the point), a dimension may say its own `units:` and `places:`, `dual: true`
//! adds the other unit in brackets, a bad unit is refused, and the sheet's DXF is in inches.

use forge_agent::json::Json;
use forge_lang::drawing::regen::{self, Drawing};
use std::path::PathBuf;

const PART: &str = "shared w = 60
shared d = 8
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (w, 40))
}
plate = extrude(plan, 10)
sketch hs(on: plate.end) {
  c = pt(20, 20)
}
bore = hole(at: hs.c, d: d, depth: thru)
";

fn dir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("plate.fg"), PART).unwrap();
    d
}

/// The rim's and the two side edges' references in the top view.
fn edges(d: &Drawing) -> (String, String, String) {
    let Json::Arr(rs) = regen::refs(d, "top").unwrap() else {
        panic!()
    };
    let get = |r: &Json, k: &str, i: usize| match r.get(k).unwrap() {
        Json::Arr(a) => a[i].num().unwrap(),
        _ => panic!(),
    };
    let name = |r: &Json| r.get("ref").and_then(Json::str).unwrap().to_string();
    let kind = |r: &Json| r.get("kind").and_then(Json::str).unwrap().to_string();
    let circle = rs.iter().find(|r| kind(r) == "circle").map(name).unwrap();
    let side = |x: f64| {
        rs.iter()
            .find(|r| {
                kind(r) == "line"
                    && get(r, "view_lo", 0) == get(r, "view_hi", 0)
                    && (get(r, "view_lo", 0) - x).abs() < 1e-9
            })
            .map(name)
            .unwrap()
    };
    (circle, side(0.0), side(60.0))
}

fn texts(d: &Drawing) -> Vec<String> {
    d.pages[0].texts.iter().map(|t| t.text.clone()).collect()
}

fn drawing(tag: &str, sheet: &str, dims: &str) -> Drawing {
    let dir = dir(tag);
    let base = format!(
        "drawing\nm = part(\"plate.fg\")\ns = sheet(\"A3\"{sheet})\ntop = base_view(m, sheet: s, dir: \"top\", at: (150, 150))\n"
    );
    let d = regen::make(&base, &dir);
    assert!(d.ok(), "{:?}", d.errors);
    let (circle, left, right) = edges(&d);
    let src = format!(
        "{base}{}",
        dims.replace("{c}", &circle)
            .replace("{l}", &left)
            .replace("{r}", &right)
    );
    regen::make(&src, &dir)
}

const DIMS: &str = "width = dim(top, {l}, {r}, at: (30, 50))\nbore_d = diameter(top, {c}, at: (40, 50))\n";

#[test]
fn an_inch_sheet_writes_asme_inches() {
    let d = drawing("units_in", ", units: \"in\"", DIMS);
    assert!(d.ok(), "{:?}", d.errors);
    let t = texts(&d);
    // 60 mm, 8 mm: 2.362 in, .315 in
    assert!(t.iter().any(|x| x.contains("2.362")), "{t:?}");
    assert!(t.iter().any(|x| x.contains("\u{2300}.315")), "{t:?}");
    assert!(!t.iter().any(|x| x.contains("0.315")), "{t:?}");
    // the measured value stays in mm (what a fix or a query compares)
    assert_eq!(
        d.items.iter().find(|i| i.id == "width").and_then(|i| i.value),
        Some(60.0)
    );
    let dxf = d.page_dxf(0).unwrap();
    assert!(dxf.contains("$INSUNITS\n 70\n1\n"), "inch DXF");
    assert!(dxf.contains("$MEASUREMENT\n 70\n0\n"));
}

#[test]
fn a_dimension_says_its_own_units_places_and_dual() {
    let dims = "width = dim(top, {l}, {r}, units: \"in\", places: 2, at: (30, 50))\nbore_d = diameter(top, {c}, dual: true, at: (40, 50))\n";
    let d = drawing("units_own", "", dims);
    assert!(d.ok(), "{:?}", d.errors);
    let t = texts(&d);
    assert!(
        t.iter().any(|x| x.contains("2.36") && !x.contains("2.362")),
        "{t:?}"
    );
    assert!(t.iter().any(|x| x.contains("\u{2300}8 [.315]")), "{t:?}");
    // a millimetre sheet's DXF is as it was
    let dxf = d.page_dxf(0).unwrap();
    assert_eq!(dxf, forge_draw::dxf::dxf(&d.pages[0]));
    assert!(dxf.contains("$INSUNITS\n 70\n4\n"));
}

#[test]
fn a_dual_inch_sheet_brackets_millimetres() {
    let d = drawing("units_dual", ", units: \"in\", dual: true", DIMS);
    let t = texts(&d);
    assert!(t.iter().any(|x| x.contains("2.362 [60]")), "{t:?}");
}

#[test]
fn a_unit_it_has_no_word_for_is_refused() {
    let dir = dir("units_bad");
    let d = regen::make(
        "drawing\nm = part(\"plate.fg\")\ns = sheet(\"A3\", units: \"ft\")\n",
        &dir,
    );
    assert!(!d.ok());
    assert!(
        format!("{:?}", d.errors[0].problem).contains("\\\"mm\\\" or \\\"in\\\""),
        "{:?}",
        d.errors
    );
}

#[test]
fn asme_inch_text_has_no_leading_zero() {
    use forge_lang::drawing::doc::inch;
    assert_eq!(inch(0.5, 3), ".500");
    assert_eq!(inch(1.25, 3), "1.250");
    assert_eq!(inch(-0.0625, 3), "-.062");
    assert_eq!(inch(0.0, 3), ".000");
    assert_eq!(inch(-0.0001, 3), ".000");
    assert_eq!(inch(2.0, 0), "2");
}
