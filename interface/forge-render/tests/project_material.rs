//! A project material with no `colour` (forge-material: drawn in its family's) resolves in the
//! app as on the CLI: the part opened beside its `materials/` builds with no UnknownMaterial.

use forge_render::gui::{Gui, Headless};

fn settled(g: &Gui) -> bool {
    g.view.is_some() && g.fg.as_ref().is_some_and(|s| s.done == s.seq) && !g.loading()
}

#[test]
fn a_material_without_a_colour_resolves_in_the_app() {
    let mut h = match Headless::new((900.0, 600.0), 1.0) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    h.step();
    let dir = std::env::temp_dir().join(format!("fg-project-material-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("materials")).unwrap();
    std::fs::write(
        dir.join("materials/lib.toml"),
        "[[material]]\nname = \"Shop plate\"\nfamily = \"aluminium\"\ndensity = 2700\nsource = \"a test's\"\n",
    )
    .unwrap();
    let file = dir.join("plate.fg");
    std::fs::write(
        &file,
        "shared L = 40\nshared t = 4\nsketch plan(on: xy) {\n  outline = rect(corner: (0, 0), size: (L, L))\n}\nbase = extrude(plan, t)\nproperties(material: \"Shop plate\")\n",
    )
    .unwrap();
    h.gui.open(file.to_str().unwrap());
    assert!(h.until(settled), "never built: {}", h.gui.shell.status);
    let fg = h.gui.shell.fg.as_ref().unwrap();
    assert!(
        fg.issues.iter().all(|i| i.kind != "UnknownMaterial"),
        "{:?}",
        fg.issues.iter().map(|i| &i.kind).collect::<Vec<_>>()
    );
    let _ = std::fs::remove_dir_all(&dir);
}
