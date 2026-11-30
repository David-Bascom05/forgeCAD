//! Manage › Files, headless: Where Used lists the assembly that places the open part; Rename
//! moves it with the assembly's reference rewritten (the plan shown first, the tab following);
//! Save As copies it and points the chosen user at the copy, which opens; Pack and Go offers the
//! zip. `FORGE_UI_SHOTS=DIR` keeps the pictures.

use forge_render::gui::{Gui, Headless};
use forge_render::shell::FgCmd;
use forge_render::shell::files_ui::FilesMode;
use std::path::{Path, PathBuf};

const PLATE: &str = "sketch s(on: xy) {
  r = rect(corner: (-20, -20), size: (40, 40))
}
plate = extrude(s, 5)
";
const PIN: &str = "sketch s(on: xy) {
  c = circle((0, 0), 4)
}
pin = extrude(s.c, 20)
";
const TOP: &str = "assembly

base = part(\"parts/plate.fg\", ground: true)
peg = part(\"parts/pin.fg\", at: pose(at: (10, 0, 5)), ground: true)
";

fn built(g: &Gui) -> bool {
    g.view.is_some() && g.fg.as_ref().is_some_and(|s| s.done == s.seq)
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

fn project(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("fg-files-ui-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("parts")).unwrap();
    std::fs::write(d.join("parts/plate.fg"), PLATE).unwrap();
    std::fs::write(d.join("parts/pin.fg"), PIN).unwrap();
    std::fs::write(d.join("top.fg"), TOP).unwrap();
    // a project: its history kept, so the files around the part are its own
    let mut hist = forge_history::History::turn_on(&d).unwrap();
    hist.set_identity("Files Test", "files@example.com").unwrap();
    let all = ["parts/plate.fg", "parts/pin.fg", "top.fg"].map(|f| d.join(f));
    hist.save_group(&all, "Baseline", None).unwrap();
    std::fs::canonicalize(d).unwrap()
}

fn open(tag: &str) -> Option<(Headless, PathBuf)> {
    open_file(tag, "parts/pin.fg")
}

fn open_file(tag: &str, file: &str) -> Option<(Headless, PathBuf)> {
    let Ok(mut h) = Headless::new((1400.0, 900.0), 1.0) else {
        eprintln!("no GPU adapter: skipped");
        return None;
    };
    let d = project(tag);
    let f = d.join(file);
    let _ = std::fs::remove_file(forge_lang::undo::log_path(&f));
    h.step();
    h.gui.open(f.to_str().unwrap());
    assert!(h.until(built), "{}", h.gui.shell.status);
    Some((h, d))
}

/// Manage › the tool, as a person clicks it.
fn tool(h: &mut Headless, name: &str) {
    click(h, "tab:Manage");
    click(h, &format!("tool:{name}"));
    // the ribbon's command reaches the panel the frame after
    h.step();
}

fn files(h: &Headless) -> forge_render::shell::files_ui::FilesUi {
    h.gui
        .shell
        .fg
        .as_ref()
        .unwrap()
        .files
        .clone()
        .expect("the dialog")
}

fn active_path(h: &Headless) -> String {
    h.gui.documents()[h.gui.active_document()]
        .path
        .clone()
        .unwrap_or_default()
}

#[test]
fn where_used_lists_the_assembly_and_opens_it() {
    let Some((mut h, d)) = open("used") else { return };
    tool(&mut h, "Where Used");
    let f = files(&h);
    assert_eq!(f.mode, FilesMode::Used);
    assert_eq!(f.doc, "parts/pin.fg");
    assert_eq!(f.users.len(), 1);
    assert_eq!(f.users[0].file, "top.fg");
    shot(&mut h, "files-where-used");
    click(&mut h, "files:use:0");
    assert!(h.until(built));
    assert_eq!(Path::new(&active_path(&h)), d.join("top.fg"));
}

#[test]
fn rename_moves_the_part_with_its_users_and_the_tab_follows() {
    let Some((mut h, d)) = open("move") else { return };
    tool(&mut h, "Rename");
    // the same path: nothing to do, with the reason
    assert!(h.gui.shell.place("files:why").is_some());
    h.gui.shell.fg.as_mut().unwrap().files.as_mut().unwrap().to = "lib/peg.fg".into();
    h.step();
    h.step();
    let plan = files(&h).plan.unwrap().unwrap();
    assert_eq!(plan.dirs, ["lib"]);
    assert_eq!(plan.edits.len(), 1);
    assert!(h.gui.shell.place("files:line:0").is_some());
    shot(&mut h, "files-rename");
    click(&mut h, "files:ok");
    assert!(
        h.gui.shell.fg.as_ref().unwrap().files.is_none(),
        "{}",
        h.gui.shell.status
    );
    assert!(d.join("lib/peg.fg").exists() && !d.join("parts/pin.fg").exists());
    assert!(
        std::fs::read_to_string(d.join("top.fg"))
            .unwrap()
            .contains("part(\"lib/peg.fg\"")
    );
    assert_eq!(Path::new(&active_path(&h)), d.join("lib/peg.fg"));
    assert_eq!(h.gui.shell.name, "peg.fg");
    // one save in the history: the old path gone from it
    let hist = forge_history::History::open(&d.join("top.fg")).unwrap();
    let head = hist.head().unwrap().unwrap();
    assert_eq!(hist.log().unwrap()[0].summary, "Moved parts/pin.fg to lib/peg.fg");
    assert!(hist.content("lib/peg.fg", Some(&head)).unwrap().is_some());
    assert!(hist.content("parts/pin.fg", Some(&head)).unwrap().is_none());
    // and the assembly still builds
    h.gui.open(d.join("top.fg").to_str().unwrap());
    assert!(h.until(built));
    assert!(
        h.gui.shell.status.starts_with("valid") || !h.gui.shell.status.contains("error"),
        "{}",
        h.gui.shell.status
    );
}

#[test]
fn save_as_copies_points_the_chosen_user_at_it_and_opens_it() {
    let Some((mut h, d)) = open("saveas") else { return };
    tool(&mut h, "Save As");
    assert_eq!(files(&h).to, "parts/pin_copy.fg");
    click(&mut h, "files:retarget:top.fg");
    assert_eq!(files(&h).retarget, ["top.fg"]);
    shot(&mut h, "files-save-as");
    click(&mut h, "files:ok");
    assert!(h.until(built));
    assert!(d.join("parts/pin_copy.fg").exists() && d.join("parts/pin.fg").exists());
    assert!(
        std::fs::read_to_string(d.join("top.fg"))
            .unwrap()
            .contains("part(\"parts/pin_copy.fg\"")
    );
    assert_eq!(Path::new(&active_path(&h)), d.join("parts/pin_copy.fg"));
}

#[test]
fn an_unsaved_document_is_saved_first_and_pack_and_go_offers_the_zip() {
    let Some((mut h, _d)) = open_file("pack", "top.fg") else {
        return;
    };
    // unsaved: Save As is off, with why
    h.gui.fg.as_mut().unwrap().saved.push_str("# as it was\n");
    h.gui.shell.fg_command(FgCmd::Files(FilesMode::SaveAs));
    h.step();
    h.step();
    click(&mut h, "files:ok");
    assert!(h.gui.shell.fg.as_ref().unwrap().files.is_some());
    assert!(!_d.join("top_copy.fg").exists());
    let src = h.gui.fg.as_ref().unwrap().src.clone();
    h.gui.fg.as_mut().unwrap().saved = src;
    // Pack and Go of the assembly: its parts with it
    tool(&mut h, "Pack and Go");
    let f = files(&h);
    let packed = f.packed.clone().unwrap().unwrap();
    let names: Vec<&str> = packed.files.iter().map(|x| x.0.as_str()).collect();
    // in the order the assembly names them
    assert_eq!(names, ["top.fg", "parts/plate.fg", "parts/pin.fg"]);
    click(&mut h, "files:pack:flatten");
    assert!(files(&h).pack.flatten);
    shot(&mut h, "files-pack");
    click(&mut h, "files:ok");
    let o = h.gui.shell.offer.clone().expect("the zip offered");
    assert_eq!(o.name, "top-pack.zip");
    assert_eq!(&o.bytes[..2], b"PK");
}
