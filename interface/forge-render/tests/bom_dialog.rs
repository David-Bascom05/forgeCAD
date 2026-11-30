//! The Bill of Materials dialog, driven as a person would, headless: the level and the columns
//! chosen, the table following them, Save to Document writing `bill = bom(..)` (then SetArg on
//! it), and Export CSV / Excel handing the host a file to keep (`Shell::offer`).
//! `FORGE_UI_SHOTS=DIR` keeps the pictures the UX review reads.

use forge_lang::error::Op;
use forge_render::gui::{Gui, Headless};
use std::path::{Path, PathBuf};

const PLATE: &str = "properties(part_number: \"PL-1\", description: \"Base plate, 6 mm\", material: \"6061-T6\", vendor: \"Acme\", custom: [(\"Finish\", \"anodised\")])
sketch s(on: xy) {
  r = rect(corner: (0, 0), size: (100, 60))
}
plate = extrude(s, 6)
";

const PIN: &str = "properties(part_number: \"PN-5\", description: \"Pin\", material: \"1018 cold drawn\")
sketch s(on: xy) {
  c = circle((0, 0), 3)
}
pin = extrude(s, 20)
";

const PAIR: &str = "a = part(\"pin.fg\", ground: true)
b = part(\"pin.fg\", at: (10, 0, 0), ground: true)
";

const TOP: &str = "base = part(\"plate.fg\", ground: true)
p1 = part(\"pin.fg\", at: (20, 20, 6), ground: true)
s1 = subassembly(\"pair.fg\", at: (0, 100, 0), ground: true)
s2 = subassembly(\"pair.fg\", at: (0, 200, 0), ground: true)
";

fn project(tag: &str, top: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("fg-bom-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("plate.fg"), PLATE).unwrap();
    std::fs::write(d.join("pin.fg"), PIN).unwrap();
    std::fs::write(d.join("pair.fg"), PAIR).unwrap();
    let f = d.join("top.fg");
    std::fs::write(&f, top).unwrap();
    let _ = std::fs::remove_file(forge_lang::undo::log_path(&f));
    f
}

fn ready(g: &Gui) -> bool {
    g.view.is_some()
        && g.fg.as_ref().is_some_and(|s| s.done == s.seq)
        && g.shell.fg.as_ref().is_some_and(|p| p.asm.is_some())
}

fn settle(h: &mut Headless) {
    let t = std::time::Instant::now();
    while t.elapsed().as_secs_f64() < 30.0 {
        if h.until(ready) {
            break;
        }
    }
    assert!(ready(&h.gui), "never ready: {}", h.gui.shell.status);
    for _ in 0..3 {
        h.step();
    }
}

fn open(file: &Path) -> Option<Headless> {
    let mut h = match Headless::new((1400.0, 900.0), 1.0) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("skipped: {e}");
            return None;
        }
    };
    h.step();
    h.gui.open(file.to_str().unwrap());
    settle(&mut h);
    h.gui.shell.fg_command(forge_render::shell::FgCmd::Bom);
    for _ in 0..3 {
        h.step();
    }
    Some(h)
}

fn asm(h: &Headless) -> &forge_render::shell::fgasm::AsmPanel {
    h.gui.shell.fg.as_ref().unwrap().asm.as_ref().unwrap()
}

fn click(h: &mut Headless, place: &str) {
    assert!(h.click(place), "no {place}");
    h.step();
    h.step();
}

fn shot(h: &mut Headless, name: &str) {
    for _ in 0..3 {
        h.step();
    }
    if let Some(d) = std::env::var("FORGE_UI_SHOTS").ok().map(PathBuf::from) {
        std::fs::create_dir_all(&d).unwrap();
        if let Ok(png) = h.png() {
            std::fs::write(d.join(format!("native-{name}.png")), png).unwrap();
        }
    }
}

#[test]
fn the_level_and_columns_are_chosen_then_saved_to_the_document() {
    let Some(mut h) = open(&project("save", TOP)) else {
        return;
    };
    // flat by default: the plate and the pins (one at the top, two in each pair)
    assert_eq!(asm(&h).bom_lines[0].len(), 2);
    assert!(h.gui.shell.place("asm:bom:pin").is_some());
    shot(&mut h, "bom-flat");
    click(&mut h, "asm:bom:level:top");
    click(&mut h, "asm:bom:col:vendor");
    click(&mut h, "asm:bom:col:custom.Finish");
    click(&mut h, "asm:bom:col:mass");
    let e = asm(&h).bom_edit.clone().expect("the dialog's own choice");
    assert_eq!(e.level, forge_lang::bom::Level::Top);
    assert!(e.columns.contains(&forge_lang::bom::Column::Field("vendor")));
    assert!(!e.columns.contains(&forge_lang::bom::Column::Mass));
    // the pair is one line at the top level
    assert!(h.gui.shell.place("asm:bom:pair").is_some());
    shot(&mut h, "bom-top-columns");
    click(&mut h, "asm:bom:save");
    let ops = h.gui.fg.as_ref().unwrap().ops.clone();
    assert_eq!(
        ops,
        [Op::AddFeature {
            before: None,
            text: "bill = bom(columns: [\"item\", \"qty\", \"part_number\", \"description\", \"material\", \"file\", \"vendor\", \"custom.Finish\"], level: \"top\")".into()
        }],
        "{}",
        h.gui.shell.status
    );
    settle(&mut h);
    // the document asks for it now: the dialog shows the document's, nothing to save
    assert_eq!(asm(&h).bom_spec.id.as_deref(), Some("bill"));
    assert_eq!(asm(&h).bom_spec.level, forge_lang::bom::Level::Top);
    assert!(asm(&h).bom_edit.is_none());
}

#[test]
fn a_named_bom_is_edited_in_place() {
    let top = format!("{TOP}bill = bom(columns: [\"item\", \"qty\", \"file\"])\n");
    let Some(mut h) = open(&project("edit", &top)) else {
        return;
    };
    click(&mut h, "asm:bom:col:part_number");
    click(&mut h, "asm:bom:save");
    let ops = h.gui.fg.as_ref().unwrap().ops.clone();
    assert_eq!(
        ops,
        [
            Op::SetArg {
                id: "bill".into(),
                arg: "columns".into(),
                text: "[\"item\", \"qty\", \"file\", \"part_number\"]".into()
            },
            Op::SetArg {
                id: "bill".into(),
                arg: "level".into(),
                text: "\"flat\"".into()
            }
        ]
    );
    settle(&mut h);
    let src = &h.gui.fg.as_ref().unwrap().src;
    assert!(
        src.contains("bill = bom(columns: [\"item\", \"qty\", \"file\", \"part_number\"], level: \"flat\")"),
        "{src}"
    );
}

#[test]
fn export_hands_the_host_a_csv_or_a_workbook() {
    let Some(mut h) = open(&project("export", TOP)) else {
        return;
    };
    click(&mut h, "asm:bom:csv");
    let o = h.gui.shell.offer.take().expect("a file offered");
    assert_eq!(o.name, "top-bom.csv");
    assert_eq!(o.ext, "csv");
    let text = String::from_utf8(o.bytes).unwrap();
    assert!(
        text.starts_with("Item,Qty,Part Number,Description,Material,Mass (kg),File\r\n"),
        "{text}"
    );
    assert!(text.contains("PN-5"), "{text}");
    click(&mut h, "asm:bom:xlsx");
    let o = h.gui.shell.offer.take().expect("a workbook offered");
    assert_eq!(o.name, "top-bom.xlsx");
    assert_eq!(&o.bytes[..2], b"PK");
}
