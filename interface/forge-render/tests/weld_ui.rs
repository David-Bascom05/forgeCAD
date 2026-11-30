//! Weldments in the app: the Weldments tab and its tools, members made through their dialog
//! (one AddFeature, the same op an agent sends), the Cut List panel grouped as the `cutlist`
//! query has it, and its CSV written beside the part. `FORGE_UI_SHOTS=DIR` keeps pictures.

use forge_render::gui::{Gui, Headless};
use forge_render::shell::{FgCmd, WELD_TAB};

fn ready(g: &Gui) -> bool {
    g.view.is_some()
        && g.fg
            .as_ref()
            .is_some_and(|s| s.done == s.seq && s.whole >= s.changed)
}

fn settle(h: &mut Headless) {
    let t = std::time::Instant::now();
    while t.elapsed().as_secs_f64() < 30.0 {
        if h.until(ready) {
            break;
        }
    }
    assert!(ready(&h.gui), "never ready: {}", h.gui.shell.status);
    for _ in 0..4 {
        h.step();
    }
}

fn shot(h: &mut Headless, name: &str) {
    for _ in 0..12 {
        h.step();
    }
    if let Ok(dir) = std::env::var("FORGE_UI_SHOTS")
        && let Ok(png) = h.png()
    {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(std::path::Path::new(&dir).join(format!("{name}.png")), png).unwrap();
    }
}

fn open(text: &str, tag: &str) -> Option<(Headless, std::path::PathBuf)> {
    open_sized(text, tag, (1500.0, 1000.0))
}

fn open_sized(text: &str, tag: &str, size: (f32, f32)) -> Option<(Headless, std::path::PathBuf)> {
    let dir = std::env::temp_dir().join(format!("fg-weld-ui-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("frame.fg");
    std::fs::write(&file, text).unwrap();
    let _ = std::fs::remove_file(forge_lang::undo::log_path(&file));
    let mut h = match Headless::new(size, 1.0) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("skipped: {e}");
            return None;
        }
    };
    h.step();
    h.gui.open(file.to_str().unwrap());
    settle(&mut h);
    Some((h, file))
}

const LAYOUT: &str = "shared W = 600
shared D = 400
sketch lay(on: xy) {
  r = rect(corner: (0, 0), size: (W, D))
}
";

fn source(h: &Headless) -> String {
    h.gui.shell.fg.as_ref().unwrap().source.clone()
}

#[test]
fn members_are_made_through_their_dialog_and_listed_in_the_cut_list() {
    let Some((mut h, file)) = open(LAYOUT, "members") else {
        return;
    };
    // the tab and its tools
    assert!(h.click("tab:Weldments"), "no Weldments tab");
    h.step();
    h.step();
    assert_eq!(h.gui.shell.tab, WELD_TAB);
    for tool in ["Members", "End Trim", "End Cap", "Corner Plate", "Cut List"] {
        assert!(h.gui.shell.place(&format!("tool:{tool}")).is_some(), "no {tool}");
    }
    // Members: the layout picked, the section from the library, miter corners: OK
    assert!(h.click("tool:Members"));
    assert!(
        h.until(|g| g.shell.fg.as_ref().is_some_and(|p| p.tool.is_some())),
        "no dialog: {}",
        h.gui.shell.status
    );
    {
        let t = h.gui.shell.fg.as_mut().unwrap().tool.as_mut().unwrap();
        assert_eq!(t.kind, "members");
        // the section list is the library's
        let sections = t.options_of("section").expect("a section list");
        assert!(sections.iter().any(|s| s == "SHS 40x40x3"));
        assert!(sections.iter().any(|s| s.starts_with("IPE ")));
        t.take(Ok("lay.r".into()));
        t.words.iter_mut().find(|w| w.0 == "section").unwrap().1 = "SHS 30x30x3".into();
    }
    settle(&mut h);
    shot(&mut h, "weld-1-members-dialog");
    assert!(h.click("fg:tool:ok"));
    h.step();
    settle(&mut h);
    let src = source(&h);
    assert!(
        src.contains("frame1 = members(lay.r, section: \"SHS 30x30x3\")"),
        "{src}"
    );
    assert!(h.gui.shell.fg.as_ref().unwrap().tool.is_none());
    // the cut list: two rows of two (the long and the short sides), mitered both ends
    let list = h.gui.shell.fg.as_ref().unwrap().cutlist.clone();
    assert_eq!(list.lines.len(), 2, "{list:?}");
    assert!(
        list.lines
            .iter()
            .all(|l| l.qty == 2 && l.section == "SHS 30x30x3")
    );
    assert!(
        list.lines
            .iter()
            .all(|l| l.ends[0] == "45 deg" && l.ends[1] == "45 deg"),
        "{list:?}"
    );
    // the panel, and its CSV beside the part
    h.gui
        .shell
        .out
        .push(forge_render::shell::Action::Fg(FgCmd::CutList));
    for _ in 0..4 {
        h.step();
    }
    assert!(h.gui.shell.place("weld:cutlist:row:1").is_some());
    shot(&mut h, "weld-2-cutlist");
    assert!(h.click("weld:cutlist:export"));
    h.step();
    let csv = std::fs::read_to_string(file.with_file_name("frame-cutlist.csv")).expect("the CSV");
    assert!(csv.starts_with("item,qty,section"), "{csv}");
    assert_eq!(
        csv.lines().filter(|l| l.contains("SHS 30x30x3")).count(),
        2,
        "{csv}"
    );
    assert!(h.click("weld:cutlist:close"));
    h.step();
    assert!(!h.gui.shell.fg.as_ref().unwrap().cutlist_open);
}

#[test]
fn an_end_cap_and_a_corner_plate_take_members_from_the_browser() {
    let text = format!("{LAYOUT}fr = members(lay.r, section: \"SHS 40x40x3\")\n");
    let Some((mut h, _)) = open(&text, "plates") else {
        return;
    };
    assert!(h.click("tab:Weldments"));
    h.step();
    // a member row in the browser is what a member slot takes
    assert!(
        h.gui
            .shell
            .fg
            .as_ref()
            .unwrap()
            .feats
            .iter()
            .any(|f| f.id == "fr[0]" && f.kind == "member"),
        "{:?}",
        h.gui
            .shell
            .fg
            .as_ref()
            .unwrap()
            .feats
            .iter()
            .map(|f| (&f.id, &f.kind))
            .collect::<Vec<_>>()
    );
    assert!(h.click("tool:Corner Plate"));
    assert!(h.until(|g| g.shell.fg.as_ref().is_some_and(|p| p.tool.is_some())));
    {
        let t = h.gui.shell.fg.as_mut().unwrap().tool.as_mut().unwrap();
        t.take(Ok("fr[0]".into()));
        t.take(Ok("fr[1]".into()));
    }
    settle(&mut h);
    shot(&mut h, "weld-3-corner-plate");
    assert!(h.click("fg:tool:ok"));
    h.step();
    settle(&mut h);
    let src = source(&h);
    assert!(
        src.contains("plate1 = corner_plate(fr[0], fr[1], size: size, t: t, chamfer: corner_cut)"),
        "{src}"
    );
    let list = h.gui.shell.fg.as_ref().unwrap().cutlist.clone();
    assert_eq!(list.plates.len(), 1, "{list:?}");
    assert_eq!(list.plates[0].on, vec!["fr[0]".to_string(), "fr[1]".to_string()]);
}

#[test]
fn the_table_frame_example_lists_its_members_and_plates() {
    let src = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/weldments/table_frame.fg"
    ))
    .unwrap();
    let Some((mut h, _)) = open(&src, "table") else {
        return;
    };
    assert!(h.click("tab:Weldments"));
    h.gui
        .shell
        .out
        .push(forge_render::shell::Action::Fg(FgCmd::CutList));
    for _ in 0..4 {
        h.step();
    }
    let list = h.gui.shell.fg.as_ref().unwrap().cutlist.clone();
    // rails long and short, the four legs alike; four feet and two corner plates
    assert_eq!(list.lines.iter().map(|l| l.qty).sum::<usize>(), 8, "{list:?}");
    assert!(list.lines.iter().any(|l| l.qty == 4), "{list:?}");
    assert_eq!(list.plates.len(), 6, "{list:?}");
    assert!(h.gui.shell.place("weld:cutlist:row:0").is_some());
    shot(&mut h, "weld-0-table-frame");
}

fn table_frame() -> String {
    std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/weldments/table_frame.fg"
    ))
    .unwrap()
}

/// A double click on what the shell drew under `name`: two clicks, a frame apart.
fn dclick(h: &mut Headless, name: &str) -> bool {
    let Some(r) = h.placed(name) else {
        return false;
    };
    let c = r.center();
    h.move_to(c.x, c.y);
    // past a double click's time since the last click anywhere: egui counts clicks wherever
    for _ in 0..40 {
        h.step();
    }
    for _ in 0..2 {
        h.button(true);
        h.step();
        h.button(false);
        h.step();
    }
    true
}

/// Clicks the open dropdown `combo`, then its choice `item`.
fn choose(h: &mut Headless, combo: &str, item: &str) {
    assert!(h.click(combo), "no {combo}: {:?}", h.gui.shell.status);
    h.step();
    h.step();
    assert!(h.click(item), "no {item} in {combo}");
    h.step();
}

fn weld_edit(h: &Headless) -> Option<forge_render::shell::weld_ui::WeldEdit> {
    h.gui.shell.fg.as_ref().unwrap().weld_edit.clone()
}

fn cut_sections(h: &Headless) -> Vec<String> {
    let p = h.gui.shell.fg.as_ref().unwrap();
    p.cutlist.lines.iter().map(|l| l.section.clone()).collect()
}

/// Waits for the edit just sent to be written and built.
fn rebuilt(h: &mut Headless, src_has: &str) {
    assert!(
        h.until(|g| g.shell.fg.as_ref().is_some_and(|p| p.source.contains(src_has))),
        "never written: {src_has}\n{}",
        source(h)
    );
    settle(h);
}

#[test]
fn the_section_is_picked_in_parameters_and_the_cut_list_follows() {
    let Some((mut h, _)) = open(&table_frame(), "params") else {
        return;
    };
    assert!(h.click("tab:Weldments"));
    h.gui
        .shell
        .out
        .push(forge_render::shell::Action::Fg(FgCmd::Parameters));
    h.gui
        .shell
        .out
        .push(forge_render::shell::Action::Fg(FgCmd::CutList));
    for _ in 0..4 {
        h.step();
    }
    assert!(cut_sections(&h).iter().all(|s| s == "SHS 40x40x3"));
    // what reads it, though it drives no dimension
    let sec = h
        .gui
        .shell
        .fg
        .as_ref()
        .unwrap()
        .params
        .iter()
        .find(|p| p.key.name == "sec")
        .cloned()
        .unwrap();
    assert_eq!(sec.used_by, vec!["fr".to_string()]);
    // the size: a dropdown of the family's sizes, picked
    choose(&mut h, "fg:param:sec:size", "fg:param:sec:size:50x50x3");
    rebuilt(&mut h, "shared sec = \"SHS 50x50x3\"");
    assert!(
        cut_sections(&h).iter().all(|s| s == "SHS 50x50x3"),
        "{:?}",
        cut_sections(&h)
    );
    shot(&mut h, "weld-4-params-section");
    // the family: another family's size at the same place in its list
    choose(&mut h, "fg:param:sec:family", "fg:param:sec:family:RHS");
    assert!(
        h.until(|g| g
            .shell
            .fg
            .as_ref()
            .is_some_and(|p| p.source.contains("shared sec = \"RHS "))),
        "{}",
        source(&h)
    );
    settle(&mut h);
    assert!(
        cut_sections(&h).iter().all(|s| s.starts_with("RHS ")),
        "{:?}",
        cut_sections(&h)
    );
    // undo takes each back, as any edit
    h.gui.shell.out.push(forge_render::shell::Action::Undo);
    rebuilt(&mut h, "shared sec = \"SHS 50x50x3\"");
    assert!(
        cut_sections(&h).iter().all(|s| s == "SHS 50x50x3"),
        "{:?}",
        cut_sections(&h)
    );
}

#[test]
fn a_double_click_opens_each_weldment_items_editor() {
    let Some((mut h, _)) = open(&table_frame(), "dclick") else {
        return;
    };
    assert!(h.click("tab:Weldments"));
    h.step();
    // the members statement's row: its editor, for every member
    assert!(dclick(&mut h, "fg:row:fr"), "no fr row");
    assert!(
        h.until(|g| g.shell.fg.as_ref().unwrap().weld_edit.is_some()),
        "{}",
        h.gui.shell.status
    );
    let e = weld_edit(&h).unwrap();
    assert_eq!((e.frame.as_str(), e.member), ("fr", None));
    assert!(h.click("weld:edit:close"));
    h.step();
    assert!(weld_edit(&h).is_none());
    // one member's row: the same editor, on that member, with its cut and its end treatments
    assert!(dclick(&mut h, "fg:row:fr[4]"));
    assert!(h.until(|g| g.shell.fg.as_ref().unwrap().weld_edit.is_some()));
    assert_eq!(weld_edit(&h).unwrap().member, Some(4));
    assert!(
        h.placed("weld:edit:treat:foot").is_some(),
        "the leg's foot listed"
    );
    assert!(
        h.placed("weld:edit:treat:brace").is_some(),
        "the leg's corner plate listed"
    );
    shot(&mut h, "weld-5-member-editor");
    // the section from the editor: the same param, written by SetParamText
    choose(&mut h, "weld:edit:section:size", "weld:edit:section:size:30x30x3");
    rebuilt(&mut h, "shared sec = \"SHS 30x30x3\"");
    assert!(cut_sections(&h).iter().all(|s| s == "SHS 30x30x3"));
    // corners: a SetArg on the statement
    choose(&mut h, "weld:edit:corner", "weld:edit:corner:miter");
    rebuilt(&mut h, "corner: \"miter\"");
    // an end treatment's Edit: its own dialog, in the editor's place
    assert!(h.click("weld:edit:treat:foot"));
    assert!(
        h.until(|g| g.shell.fg.as_ref().unwrap().tool.is_some()),
        "{}",
        h.gui.shell.status
    );
    assert_eq!(
        h.gui.shell.fg.as_ref().unwrap().tool.as_ref().unwrap().kind,
        "endcap"
    );
    assert!(weld_edit(&h).is_none());
    assert!(h.click("fg:tool:cancel"));
    h.step();
    // an end cap's and a corner plate's rows: their dialogs
    for (row, kind) in [("fg:row:foot2", "endcap"), ("fg:row:brace2", "cornerplate")] {
        h.gui.shell.fg.as_mut().unwrap().tool = None;
        h.step();
        assert!(dclick(&mut h, row), "no {row}");
        assert!(
            h.until(|g| g.shell.fg.as_ref().unwrap().tool.is_some()),
            "{row}: {}",
            h.gui.shell.status
        );
        assert_eq!(h.gui.shell.fg.as_ref().unwrap().tool.as_ref().unwrap().kind, kind);
    }
    h.gui.shell.fg.as_mut().unwrap().tool = None;
    h.step();
    // in the view: a double click on a member opens its editor too
    let v = h.gui.shell.view_rect;
    let mut found = None;
    'scan: for j in 4..16 {
        for i in 4..26 {
            let (x, y) = (
                v.left() + v.width() * i as f32 / 30.0,
                v.top() + v.height() * j as f32 / 20.0,
            );
            h.move_to(x, y);
            // what's under it known (a while at most: off the part there's no answer to wait for)
            let t0 = std::time::Instant::now();
            while t0.elapsed().as_secs_f64() < 3.0
                && h.gui
                    .view
                    .as_ref()
                    .is_some_and(|v| v.nav.pick_pending() || v.renderer.pick_busy())
            {
                h.step();
            }
            h.click_at(x, y);
            // a member's face under it (or an edge of one: a tube's edges are most of it)
            if let Some(named) = h.gui.view_click_last.as_ref().map(|c| c.1.clone())
                && named.starts_with("fr[")
            {
                found = Some((x, y, named));
                break 'scan;
            }
        }
    }
    let (x, y, named) = found.expect("a member somewhere in the view");
    // a pause, so the scan's last click isn't the double click's first
    for _ in 0..60 {
        h.step();
    }
    assert!(weld_edit(&h).is_none(), "{:?}", weld_edit(&h));
    h.click_at(x, y);
    h.click_at(x, y);
    assert!(
        h.until(|g| g.shell.fg.as_ref().unwrap().weld_edit.is_some()),
        "a double click on {named}: {}",
        h.gui.shell.status
    );
    let k: usize = named[3..named.find(']').unwrap()].parse().unwrap();
    assert_eq!(weld_edit(&h).unwrap().member, Some(k));
}

/// The cut list at a size: every row's and every plate's place inside the panel, the panel on
/// the screen, the last plate brought into sight by scrolling, no cell cut short.
fn cut_list_whole(size: (f32, f32), tag: &str) {
    let Some((mut h, _)) = open_sized(&table_frame(), tag, size) else {
        return;
    };
    assert!(h.click("tab:Weldments"));
    h.gui
        .shell
        .out
        .push(forge_render::shell::Action::Fg(FgCmd::CutList));
    for _ in 0..6 {
        h.step();
    }
    let win = h.placed("weld:cutlist").expect("the panel");
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size.0, size.1));
    assert!(screen.contains_rect(win), "{win:?} off the {size:?} screen");
    let list = h.gui.shell.fg.as_ref().unwrap().cutlist.clone();
    for k in 0..list.lines.len() {
        let r = h.gui.shell.place(&format!("weld:cutlist:row:{k}")).unwrap();
        let m = h.gui.shell.place(&format!("weld:cutlist:members:{k}")).unwrap();
        assert!(
            r.right() <= win.right() + 0.5 && m.right() <= win.right() + 0.5,
            "row {k} {r:?} {m:?} past {win:?}"
        );
    }
    for k in 0..list.plates.len() {
        let r = h.gui.shell.place(&format!("weld:cutlist:plate:{k}")).unwrap();
        assert!(r.right() <= win.right() + 0.5, "plate {k} {r:?} past {win:?}");
    }
    // the last plate: scrolled into sight where the list is taller than its room
    let last = format!("weld:cutlist:plate:{}", list.plates.len() - 1);
    let sc = h.gui.shell.place("weld:cutlist:scroll").unwrap();
    h.move_to(sc.center().x, sc.center().y);
    for _ in 0..12 {
        let (r, sc) = (
            h.gui.shell.place(&last).unwrap(),
            h.gui.shell.place("weld:cutlist:scroll").unwrap(),
        );
        if sc.expand(1.0).contains_rect(r) {
            break;
        }
        h.wheel(-120.0);
        h.step();
        h.step();
    }
    let (r, sc) = (
        h.gui.shell.place(&last).unwrap(),
        h.gui.shell.place("weld:cutlist:scroll").unwrap(),
    );
    assert!(
        sc.expand(1.0).contains_rect(r),
        "{last} {r:?} never in sight of {sc:?}"
    );
    // every member's name is drawn whole: the members column wraps, the others fit their cells
    assert!(
        h.gui.shell.place("weld:cutlist:elided").is_none(),
        "a cell cut short"
    );
    shot(&mut h, &format!("weld-6-cutlist-{tag}"));
}

#[test]
fn the_cut_list_shows_every_row_whole_at_1400() {
    cut_list_whole((1400.0, 860.0), "1400");
}

#[test]
fn the_cut_list_shows_every_row_whole_at_480() {
    cut_list_whole((480.0, 860.0), "480");
}
