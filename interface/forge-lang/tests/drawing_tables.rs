//! A drawing's tables: `hole_table(view)` tags each hole the view looks down and tables its
//! position from the view's corner and its size; `bend_table(flat)` tags a flat pattern's bends
//! and tables direction, angle, radius and K; `rev_table(rows: [..])` tables written revisions.
//! Each is an item of the drawing, refused typed where it can't be made.

use forge_lang::drawing::regen::{self, Drawing};
use std::path::PathBuf;

const PLATE: &str = "shared w = 60
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (w, 40))
}
plate = extrude(plan, 10)
sketch hs(on: plate.end) {
  c = pt(20, 20)
  e = pt(45, 10)
  f = pt(45, 30)
}
bore = hole(at: hs.c, d: 8, depth: thru)
small = hole(at: hs.e, d: 4, depth: 5)
small2 = hole(at: hs.f, d: 4, depth: 5)
";

const CHANNEL: &str = "shared t = 2
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (30, 120))
}
base = sheet(plan, t: t, r: t, bend: kfactor(ratio(0.4)))
right = flange(base.edge(plan.outline[1]), height: 25)
left = flange(base.edge(plan.outline[3]), height: 25)
";

fn dir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("plate.fg"), PLATE).unwrap();
    std::fs::write(d.join("channel.fg"), CHANNEL).unwrap();
    d
}

fn texts(d: &Drawing) -> Vec<String> {
    d.pages[0].texts.iter().map(|t| t.text.clone()).collect()
}

/// The table's row whose first cell is `tag`: the texts that follow it on the page.
fn row(t: &[String], tag: &str, n: usize) -> Vec<String> {
    let k = t
        .iter()
        .rposition(|x| x == tag)
        .unwrap_or_else(|| panic!("no {tag} in {t:?}"));
    t[k..k + n].to_vec()
}

#[test]
fn a_hole_table_tags_and_tables_the_views_holes() {
    let d = regen::make(
        "drawing\nm = part(\"plate.fg\")\ns = sheet(\"A3\")\ntop = base_view(m, sheet: s, dir: \"top\", at: (120, 150))\nholes = hole_table(top)\n",
        &dir("tables_holes"),
    );
    assert!(d.ok(), "{:?}", d.errors);
    assert!(d.items.iter().any(|i| i.id == "holes" && i.kind == "hole_table"));
    let t = texts(&d);
    // the largest size is A; the two blind holes B1 (lower) and B2
    assert_eq!(row(&t, "A1", 4), ["A1", "20", "20", "\u{2300}8 THRU"]);
    assert_eq!(row(&t, "B1", 4), ["B1", "45", "10", "\u{2300}4 \u{2193}5"]);
    assert_eq!(row(&t, "B2", 4), ["B2", "45", "30", "\u{2300}4 \u{2193}5"]);
    // each tag is on the view too: once there, once in the table
    assert_eq!(t.iter().filter(|x| *x == "A1").count(), 2);
    // the unit is in the headings, as the numbers carry none
    assert_eq!(row(&t, "TAG", 4), ["TAG", "X (MM)", "Y (MM)", "SIZE (MM)"]);
}

#[test]
fn a_hole_table_in_inches() {
    let d = regen::make(
        "drawing\nm = part(\"plate.fg\")\ns = sheet(\"A3\", units: \"in\")\ntop = base_view(m, sheet: s, dir: \"top\", at: (120, 150))\nholes = hole_table(top)\n",
        &dir("tables_holes_in"),
    );
    assert!(d.ok(), "{:?}", d.errors);
    assert_eq!(
        row(&texts(&d), "A1", 4),
        ["A1", ".787", ".787", "\u{2300}.315 THRU"]
    );
}

#[test]
fn a_bend_table_tables_a_flat_patterns_bends() {
    let d = regen::make(
        "drawing\nm = part(\"channel.fg\")\ns = sheet(\"A3\")\nflat = flat_view(m, sheet: s, at: (120, 150))\nbends = bend_table(flat)\n",
        &dir("tables_bends"),
    );
    assert!(d.ok(), "{:?}", d.errors);
    let t = texts(&d);
    for tag in ["B1", "B2"] {
        let r = row(&t, tag, 5);
        assert_eq!(r[2], "90\u{b0}", "{r:?}");
        assert_eq!(r[3], "2", "{r:?}");
        // the K the allowance was made with
        assert_eq!(r[4], "0.4", "{r:?}");
        assert!(r[1] == "UP" || r[1] == "DOWN", "{r:?}");
    }
    // a view that isn't a flat pattern has no bends to table
    let d = regen::make(
        "drawing\nm = part(\"plate.fg\")\ns = sheet(\"A3\")\ntop = base_view(m, sheet: s, dir: \"top\", at: (120, 150))\nbends = bend_table(top)\n",
        &dir("tables_bends_none"),
    );
    assert!(!d.ok());
    assert!(
        format!("{:?}", d.errors).contains("no bends to table"),
        "{:?}",
        d.errors
    );
}

#[test]
fn a_rev_table_tables_its_rows_and_refuses_a_bad_one() {
    let base = "drawing\nm = part(\"plate.fg\")\ns = sheet(\"A3\")\n";
    let d = regen::make(
        &format!(
            "{base}revs = rev_table(rows: [(\"A\", \"2026-11-01\", \"First release\", \"DB\"), (\"B\", \"2026-11-20\", \"Hole moved\", \"DB\")])\n"
        ),
        &dir("tables_revs"),
    );
    assert!(d.ok(), "{:?}", d.errors);
    let t = texts(&d);
    assert_eq!(row(&t, "B", 4), ["B", "2026-11-20", "Hole moved", "DB"]);
    let bad = regen::make(
        &format!("{base}revs = rev_table(rows: [(\"A\", \"x\")])\n"),
        &dir("tables_revs_bad"),
    );
    assert!(!bad.ok());
    let both = regen::make(
        &format!("{base}revs = rev_table(rows: [(\"A\", \"d\", \"x\", \"y\")], from: \"history\")\n"),
        &dir("tables_revs_both"),
    );
    assert!(
        format!("{:?}", both.errors).contains("not both"),
        "{:?}",
        both.errors
    );
    // the file's releases: a folder with no history has none, an empty table
    let h = regen::make(
        &format!("{base}revs = rev_table(from: \"history\")\n"),
        &dir("tables_revs_hist"),
    );
    assert!(h.ok(), "{:?}", h.errors);
}

#[test]
fn a_title_block_of_the_drawings_own_fills_its_fields() {
    let part =
        "properties(part_number: \"PL-7\", description: \"Plate\", vendor: \"Acme\", material: \"6061-T6\")\n"
            .to_string() + PLATE;
    let d = dir("tables_title");
    std::fs::write(d.join("plate.fg"), part).unwrap();
    let src = "drawing\nm = part(\"plate.fg\")\ntb = title_block([(0, 0, 100, 12, \"TITLE\", \"{title}\"), (100, 0, 40, 12, \"PART\", \"{iprop.part_number}\"), (0, 12, 140, 8, \"SUPPLIER\", \"made by {iprop.vendor}\")])\ns = sheet(\"A3\", title_block: tb)\ntop = base_view(m, sheet: s, dir: \"top\", at: (120, 150))\n";
    let dr = regen::make(src, &d);
    assert!(dr.ok(), "{:?}", dr.errors);
    let t = texts(&dr);
    assert!(t.contains(&"PL-7".to_string()), "{t:?}");
    assert!(t.contains(&"made by Acme".to_string()), "{t:?}");
    assert!(t.contains(&"SUPPLIER".to_string()), "{t:?}");
    // {title} is the part's description when the drawing gives none
    assert!(t.contains(&"PLATE".to_string()), "{t:?}");
    // the ANSI block's labels are gone
    assert!(!t.contains(&"DWG NO".to_string()), "{t:?}");
    // without one, the ANSI block as before
    let plain = regen::make(&src.replace(", title_block: tb", ""), &d);
    let pt = texts(&plain);
    assert!(pt.contains(&"DWG NO".to_string()));
    // its number and material from the part's iProperties, not the file's name
    assert!(
        pt.contains(&"PL-7".to_string()) && pt.contains(&"6061-T6".to_string()),
        "{pt:?}"
    );
    // a sheet's title_block that isn't one, or a malformed cell, is refused
    let bad = regen::make(&src.replace("title_block: tb", "title_block: m"), &d);
    assert!(!bad.ok());
    let bad = regen::make(
        &src.replace(
            "(0, 0, 100, 12, \"TITLE\", \"{title}\")",
            "(0, 0, -1, 12, \"T\", \"x\")",
        ),
        &d,
    );
    assert!(!bad.ok());
}

#[test]
fn a_part_with_no_iproperties_leaves_the_title_blocks_fields_empty() {
    // sheet metal with no material and no properties: no bare thickness, no stray word
    let d = dir("tables_bare");
    std::fs::write(
        d.join("channel.fg"),
        "shared t = 2\nsketch plan(on: xy) {\n  outline = rect(corner: (0, 0), size: (30, 120))\n}\nbase = sheet(plan, t: t, r: t, bend: kfactor(ratio(0.4)))\nright = flange(base.edge(plan.outline[1]), height: 25)\n",
    )
    .unwrap();
    let dr = regen::make(
        "drawing\nm = part(\"channel.fg\")\ns = sheet(\"A3\")\nf = base_view(m, sheet: s, dir: \"front\", at: (120, 150))\n",
        &d,
    );
    assert!(dr.ok(), "{:?}", dr.errors);
    let t = texts(&dr);
    assert!(t.contains(&"MATERIAL".to_string()), "{t:?}");
    for stray in ["T2", "t2", " T2", "T", "t"] {
        assert!(!t.iter().any(|x| x.trim() == stray.trim()), "{stray:?} in {t:?}");
    }
}
