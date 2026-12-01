//! An assembly's bill of materials as a table: `bom(columns:, level:)` read, the flat and top
//! levels counted, the cells from the parts' iProperties, material and mass, refusals typed, and
//! the CSV and XLSX it exports as.

use forge_lang::bom::{self, Cell, Column, Level};
use forge_lang::{Options, Run};
use std::path::{Path, PathBuf};

fn dir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("bom-{name}"));
    let _ = std::fs::create_dir_all(&d);
    d
}

fn run_in(d: &Path, src: &str) -> Run {
    let opts = Options {
        dir: Some(d.to_path_buf()),
        ..Options::default()
    };
    forge_lang::run(src, opts, Default::default()).0
}

fn errors(r: &Run) -> Vec<String> {
    r.errors
        .iter()
        .map(|e| format!("{} {}", e.kind(), e.text()))
        .collect()
}

const PLATE: &str = "properties(part_number: \"PL-1\", description: \"Base plate, 6 mm\", material: \"6061-T6\", vendor: \"Acme\", custom: [(\"Finish\", \"anodised\")])
sketch s(on: xy) {
  r = rect(corner: (0, 0), size: (100, 60))
}
plate = extrude(s, 6)
";

const PIN: &str = "properties(part_number: \"PN-5\", description: \"Pin\")
sketch s(on: xy) {
  c = circle((0, 0), 3)
}
pin = extrude(s, 20)
";

const PAIR: &str = "a = part(\"pin.fg\", ground: true)
b = part(\"pin.fg\", at: (10, 0, 0), ground: true)
";

fn project(tag: &str) -> PathBuf {
    let d = dir(tag);
    std::fs::write(d.join("plate.fg"), PLATE).unwrap();
    std::fs::write(d.join("pin.fg"), PIN).unwrap();
    std::fs::write(d.join("pair.fg"), PAIR).unwrap();
    d
}

const TOP: &str = "base = part(\"plate.fg\", ground: true)
p1 = part(\"pin.fg\", at: (20, 20, 6), ground: true)
s1 = subassembly(\"pair.fg\", at: (0, 100, 0), ground: true)
s2 = subassembly(\"pair.fg\", at: (0, 200, 0), ground: true)
";

fn texts(t: &bom::Table) -> Vec<Vec<String>> {
    t.rows
        .iter()
        .map(|r| r.iter().map(Cell::text).collect())
        .collect()
}

#[test]
fn the_default_is_flat_with_every_part_multiplied_out() {
    let d = project("flat");
    let r = run_in(&d, TOP);
    assert!(r.ok(), "{:?}", errors(&r));
    let a = r.asm.as_ref().unwrap();
    assert_eq!(a.more.bom_spec, bom::Spec::default());
    let t = bom::table(a, &a.more.bom_spec);
    assert_eq!(
        t.headings,
        [
            "Item",
            "Qty",
            "Part Number",
            "Description",
            "Material",
            "Mass (kg)",
            "File"
        ]
    );
    let rows = texts(&t);
    // pins: one at the top, two in each pair
    let pin = rows.iter().find(|r| r[2] == "PN-5").unwrap();
    assert_eq!(pin[1], "5");
    let plate = rows.iter().find(|r| r[2] == "PL-1").unwrap();
    assert_eq!(plate[1], "1");
    assert_eq!(plate[3], "Base plate, 6 mm");
    assert_eq!(plate[4], "6061-T6");
    // 100 x 60 x 6 mm of 6061 (2.70 g/cm3): 0.0972 kg
    let mass: f64 = plate[5].parse().unwrap();
    assert!((mass - 0.0972).abs() < 1e-3, "{mass}");
    // no material, no mass
    assert_eq!(pin[5], "");
    assert_eq!(rows.iter().map(|r| r[0].as_str()).collect::<Vec<_>>(), ["1", "2"]);
}

#[test]
fn top_level_counts_a_subassembly_as_one_line() {
    let d = project("top");
    let src = format!(
        "{TOP}bill = bom(columns: [\"item\", \"qty\", \"file\", \"vendor\", \"custom.Finish\"], level: \"top\")\n"
    );
    let r = run_in(&d, &src);
    assert!(r.ok(), "{:?}", errors(&r));
    let a = r.asm.as_ref().unwrap();
    assert_eq!(a.more.bom_spec.level, Level::Top);
    assert_eq!(a.more.bom_spec.id.as_deref(), Some("bill"));
    assert_eq!(
        a.more.bom_spec.columns,
        [
            Column::Item,
            Column::Qty,
            Column::File,
            Column::Field("vendor"),
            Column::Custom("Finish".into())
        ]
    );
    let t = bom::table(a, &a.more.bom_spec);
    assert_eq!(t.headings, ["Item", "Qty", "File", "Vendor", "Finish"]);
    let rows = texts(&t);
    let by = |f: &str| rows.iter().find(|r| r[2] == f).cloned().unwrap();
    assert_eq!(by("pair.fg")[1], "2");
    assert_eq!(by("pin.fg")[1], "1");
    assert_eq!(by("plate.fg")[3], "Acme");
    assert_eq!(by("plate.fg")[4], "anodised");
    assert_eq!(rows.len(), 3, "{rows:?}");
    // the spec as the app writes it reads back the same
    assert_eq!(
        a.more.bom_spec.text(),
        "bom(columns: [\"item\", \"qty\", \"file\", \"vendor\", \"custom.Finish\"], level: \"top\")"
    );
}

#[test]
fn a_bad_column_level_or_second_bom_is_refused_with_the_words() {
    let d = project("bad");
    let first = |src: &str| {
        let r = run_in(&d, &format!("{TOP}{src}"));
        r.errors.first().map(|e| (e.kind(), e.text())).unwrap()
    };
    let (k, t) = first("bill = bom(columns: [\"colour\"])\n");
    assert_eq!(k, "Bom");
    assert!(
        t.contains("no column \"colour\"") && t.contains("part_number"),
        "{t}"
    );
    let (k, t) = first("bill = bom(level: \"deep\")\n");
    assert_eq!(k, "Bom");
    assert!(t.contains("\"top\" or \"flat\""), "{t}");
    let (k, _) = first("bill = bom(columns: [\"qty\", \"qty\"])\n");
    assert_eq!(k, "Bom");
    let (k, t) = first("bill = bom()\nbill2 = bom()\n");
    assert_eq!(k, "Bom");
    assert!(t.contains("second"), "{t}");
}

#[test]
fn it_exports_as_csv_and_as_a_workbook() {
    let d = project("files");
    let r = run_in(&d, TOP);
    let a = r.asm.as_ref().unwrap();
    let t = bom::table(a, &a.more.bom_spec);
    let csv = bom::csv(&t);
    let mut lines = csv.split("\r\n");
    assert_eq!(
        lines.next(),
        Some("Item,Qty,Part Number,Description,Material,Mass (kg),File")
    );
    // a description with a comma is quoted
    assert!(csv.contains("\"Base plate, 6 mm\""), "{csv}");
    let x = bom::xlsx(&t, "top");
    let files = forge_mesh::zip::read(&x, 1 << 20).unwrap();
    let sheet = files
        .iter()
        .find(|f| f.0 == "xl/worksheets/sheet1.xml")
        .map(|f| String::from_utf8(f.1.clone()).unwrap())
        .unwrap();
    assert!(sheet.contains("PN-5") && sheet.contains("<v>5</v>"), "{sheet}");
}
