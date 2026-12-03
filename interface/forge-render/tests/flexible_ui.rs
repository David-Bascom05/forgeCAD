//! A subassembly made flexible from its row's menu, headless: in an assembly whose guide holds
//! the door's leaf at sixty degrees, the rigid door is a conflict; right-click the door's row,
//! Make Flexible: the file says `flexible: true`, the row says "flexible", the conflict is gone
//! and the leaf turned on its hinge; Make Rigid writes it back. `FORGE_UI_SHOTS=DIR` keeps it.

use forge_render::gui::{Gui, Headless};
use forge_render::shell::fg::Severity;
use std::path::PathBuf;

const FRAME: &str = "sketch plan(on: xy) {
  outline = rect(center: (0, 0), size: (40, 40))
}
plinth = extrude(plan, 20)
sketch top(on: plinth.end) {
  p = pt(0, 0)
}
o = anchor(plane(at: top.p, normal: top.plane.normal, x: plan.outline[0].dir))
";
const LEAF: &str = "sketch plan(on: xy) {
  outline = rect(corner: (-5, -5), size: (100, 10))
  p0 = pt(0, 0)
}
bar = extrude(plan, 4)
a = anchor(plane(at: plan.p0, normal: plan.plane.normal, x: plan.outline[0].dir))
";
const DOOR: &str = "assembly
frame = part(\"frame.fg\", ground: true)
leaf = part(\"leaf.fg\")
hinge = revolute(leaf.a, frame.o)
";
const TOP: &str = "assembly
door = subassembly(\"door.fg\", ground: true)
guide = part(\"leaf.fg\", ground: true, at: pose(at: (0, 0, 20), z: (0, 0, 1), x: (0.5, 0.8660254037844386, 0)))
hold = fastened(door.leaf.a, guide.a)
";

fn built(g: &Gui) -> bool {
    g.view.is_some() && g.fg.as_ref().is_some_and(|s| s.done == s.seq)
}

fn errors(h: &Headless) -> Vec<String> {
    h.gui
        .shell
        .fg
        .as_ref()
        .unwrap()
        .issues
        .iter()
        .filter(|i| i.severity == Severity::Error)
        .map(|i| format!("{} {}", i.kind, i.text))
        .collect()
}

/// Right-click a browser row, then a menu item (by its icon: `jrevolute` is Make Flexible or
/// Make Rigid).
fn menu(h: &mut Headless, row: &str, item: &str) {
    let r = h
        .placed(&format!("asm:row:{row}"))
        .unwrap_or_else(|| panic!("no row {row}"));
    h.move_to(r.center().x, r.center().y);
    h.step();
    h.right_click_here();
    h.step();
    let shown: Vec<String> = h
        .gui
        .shell
        .places
        .iter()
        .map(|p| p.0.clone())
        .filter(|n| n.starts_with("asm:menu"))
        .collect();
    assert!(
        h.click(&format!("asm:menu:{item}")),
        "no {item} in {row}'s menu: {shown:?}"
    );
    h.step();
    h.step();
}

#[test]
fn a_door_made_flexible_turns_to_meet_its_guide() {
    let Ok(mut h) = Headless::new((1400.0, 900.0), 1.0) else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    let d = std::env::temp_dir().join(format!("fg-flexible-ui-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    for (n, s) in [("frame.fg", FRAME), ("leaf.fg", LEAF), ("door.fg", DOOR)] {
        std::fs::write(d.join(n), s).unwrap();
    }
    let f = d.join("top.fg");
    std::fs::write(&f, TOP).unwrap();
    let _ = std::fs::remove_file(forge_lang::undo::log_path(&f));
    h.step();
    h.gui.open(f.to_str().unwrap());
    assert!(h.until(built), "{}", h.gui.shell.status);
    for _ in 0..3 {
        h.step();
    }
    // rigid: the guide can't be met
    assert!(!errors(&h).is_empty(), "the rigid door met the guide");
    menu(&mut h, "s:door", "jrevolute");
    // the edit's build: started, then done
    for _ in 0..4 {
        h.step();
    }
    assert!(h.until(built));
    for _ in 0..3 {
        h.step();
    }
    let src = h.gui.fg.as_ref().unwrap().src.clone();
    assert!(
        src.contains("door = subassembly(\"door.fg\", ground: true, flexible: true)"),
        "{src}"
    );
    assert!(errors(&h).is_empty(), "{:?}", errors(&h));
    let a = h.gui.shell.fg.as_ref().unwrap().asm.as_ref().unwrap();
    assert!(a.insts.iter().any(|i| i.path == "door" && i.flexible));
    for _ in 0..10 {
        h.step();
    }
    shot(&mut h, "asm-flexible-row");
    // the menu as it is now, kept as the shot: Make Rigid, which writes it back
    let r = h.placed("asm:row:s:door").unwrap();
    h.move_to(r.center().x, r.center().y);
    h.step();
    h.right_click_here();
    for _ in 0..20 {
        h.step();
    }
    shot(&mut h, "asm-flexible");
    assert!(h.click("asm:menu:jrevolute"));
    for _ in 0..4 {
        h.step();
    }
    assert!(h.until(built));
    let src = h.gui.fg.as_ref().unwrap().src.clone();
    assert!(src.contains("flexible: false"), "{src}");
}

/// `FORGE_UI_SHOTS=DIR` keeps the picture.
fn shot(h: &mut Headless, name: &str) {
    if let Some(dir) = std::env::var("FORGE_UI_SHOTS").ok().map(PathBuf::from) {
        std::fs::create_dir_all(&dir).unwrap();
        if let Ok(png) = h.png() {
            std::fs::write(dir.join(format!("native-{name}.png")), png).unwrap();
        }
    }
}
