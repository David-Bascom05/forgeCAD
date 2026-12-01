//! The CAM safety refusals in the app (research/cam/safety-audit.md). Each refusal shows in the
//! Manufacture panel in words, with its fix as a button and its field one click away. The setup
//! dialog opens with that field highlighted. Clicking the fix makes the edit (the language's own
//! SetArg) and generates again. A setup that runs after another in one program shows its own work
//! offset and the program stop before it. `FORGE_UI_SHOTS=DIR` keeps pictures.

use forge_render::gui::Headless;
use forge_render::shell::cam::Cmd;

fn generated(g: &forge_render::gui::Gui) -> bool {
    g.shell.cam.as_ref().is_some_and(|w| {
        w.running.is_none()
            && !w.want_run
            && w.run
                .as_ref()
                .is_some_and(|r| r.cam.is_none() || r.quality.is_some())
    })
}

fn settle(h: &mut Headless) {
    let t = std::time::Instant::now();
    while t.elapsed().as_secs_f64() < 120.0 {
        if h.until(generated) {
            break;
        }
    }
    assert!(generated(&h.gui), "never generated: {}", h.gui.shell.status);
    for _ in 0..4 {
        h.step();
    }
}

/// Steps until `name` is on screen and still, then clicks it.
fn tap(h: &mut Headless, name: &str) {
    let t0 = std::time::Instant::now();
    let mut last = None;
    loop {
        h.step();
        let now = h.gui.shell.place(name);
        if now.is_some() && now == last {
            break;
        }
        assert!(t0.elapsed().as_secs() < 60, "`{name}` never on screen");
        last = now;
    }
    assert!(h.click(name), "{name}");
}

fn on_screen(h: &mut Headless, name: &str) -> bool {
    for _ in 0..8 {
        h.step();
        if h.gui.shell.place(name).is_some() {
            return true;
        }
    }
    false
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

/// `files` from examples/machined copied to a directory of the test's own, `doc` (the machining
/// document's text) written there, opened.
fn open(tag: &str, files: &[&str], doc: &str) -> Option<(Headless, std::path::PathBuf)> {
    open_sized(tag, files, doc, (1600.0, 1000.0))
}

fn open_sized(
    tag: &str,
    files: &[&str],
    doc: &str,
    size: (f32, f32),
) -> Option<(Headless, std::path::PathBuf)> {
    let ex = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/machined"));
    let dir = std::env::temp_dir().join(format!("fg-cam-refusal-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for f in files {
        std::fs::copy(ex.join(f), dir.join(f)).unwrap();
    }
    let file = dir.join("doc_cam.fg");
    std::fs::write(&file, doc).unwrap();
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

fn text(h: &Headless) -> String {
    h.gui.shell.cam.as_ref().unwrap().text.clone()
}

fn flange(setup_extra: &str) -> String {
    let ex = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/machined"));
    std::fs::read_to_string(ex.join("flange_cam.fg"))
        .unwrap()
        .replace("at: (0, 0, -250))", &format!("at: (0, 0, -250){setup_extra})"))
}

#[test]
fn a_negative_clearance_is_refused_in_words_with_its_fix_and_its_field() {
    let doc = flange(", clearance: -1");
    let Some((mut h, _)) = open("limit", &["flange.fg"], &doc) else {
        return;
    };
    {
        let r = h.gui.shell.cam.as_ref().unwrap().run.as_ref().unwrap();
        assert!(!r.ok);
        let fx = forge_render::shell::cam::fixes::of_run(r);
        assert_eq!(fx.len(), 1, "{fx:?} {:?}", r.errors);
        assert_eq!(
            (fx[0].code.as_str(), fx[0].stmt.as_str(), fx[0].field.as_str()),
            ("BadLimit", "op1", "clearance")
        );
        assert_eq!(fx[0].label, "Set clearance to 0.1");
        // in plain words: what it is and what it must be (the syntax and the code on hover)
        assert_eq!(
            fx[0].person,
            "Clearance is \u{2212}1 mm. It must be more than 0 and at most 1000 mm."
        );
        assert!(
            forge_render::shell::cam::fixes::of_run(r)
                .iter()
                .all(|f| !forge_render::shell::cam::fixes::plain(&f.why).contains("SetArg"))
        );
    }
    // its field: the setup's dialog opens at the tab that holds it, the field outlined, the
    // refusal under it
    assert!(on_screen(&mut h, "cam:fix:0") && on_screen(&mut h, "cam:fix:show:0"));
    // the status bar names the workspace and its document (the window shows the part)
    let line = forge_render::shell::cam::status_line(h.gui.shell.cam.as_ref().unwrap());
    assert!(
        line.starts_with("Manufacture \u{b7} doc_cam.fg \u{b7} "),
        "{line}"
    );
    shot(&mut h, "cam-refusal-limit");
    tap(&mut h, "cam:fix:show:0");
    assert!(
        on_screen(&mut h, "cam:flag:cam:setup:clearance"),
        "the field highlighted"
    );
    shot(&mut h, "cam-refusal-limit-field");
    h.gui.shell.cam.as_mut().unwrap().setup_dlg = None;
    // the fix: the edit made, generated again, certified
    tap(&mut h, "cam:fix:0");
    settle(&mut h);
    assert!(text(&h).contains("clearance: 0.1"), "{}", text(&h));
    let r = h.gui.shell.cam.as_ref().unwrap().run.as_ref().unwrap();
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.certification, "full");
    assert!(!on_screen(&mut h, "cam:fix:0"));
}

#[test]
fn an_ops_zero_step_is_refused_and_its_fix_uses_the_default() {
    let ex = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/machined"));
    let src = std::fs::read_to_string(ex.join("flange_cam.fg")).unwrap();
    let prof = src.lines().find(|l| l.starts_with("prof")).unwrap().to_string();
    assert!(prof.contains("step: "), "{prof}");
    let bad = prof.replacen(
        &format!(
            "step: {}",
            prof.split("step: ")
                .nth(1)
                .unwrap()
                .split([',', ')'])
                .next()
                .unwrap()
        ),
        "step: 0",
        1,
    );
    let doc = src.replace(&prof, &bad);
    let Some((mut h, _)) = open("value", &["flange.fg"], &doc) else {
        return;
    };
    let fx = forge_render::shell::cam::fixes::of_run(h.gui.shell.cam.as_ref().unwrap().run.as_ref().unwrap());
    assert_eq!(
        (fx[0].code.as_str(), fx[0].stmt.as_str(), fx[0].label.as_str()),
        ("BadValue", "prof", "Use the default step")
    );
    tap(&mut h, "cam:fix:show:0");
    assert!(
        on_screen(&mut h, "cam:flag:cam:op:arg:step"),
        "the op's field highlighted"
    );
    shot(&mut h, "cam-refusal-value-field");
    h.gui.shell.cam.as_mut().unwrap().op_dlg = None;
    tap(&mut h, "cam:fix:0");
    settle(&mut h);
    assert!(!text(&h).contains("step: 0"));
    let r = h.gui.shell.cam.as_ref().unwrap().run.as_ref().unwrap();
    assert!(r.errors.is_empty(), "{:?}", r.errors);
}

/// bracket_cam.fg's three setups posted as one program.
fn three_setups() -> String {
    let ex = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/machined"));
    let src = std::fs::read_to_string(ex.join("bracket_cam.fg")).unwrap();
    let mut out: String = src
        .lines()
        .filter(|l| !(l.starts_with("p1 ") || l.starts_with("pj ") || l.starts_with("p2 ")))
        .map(|l| format!("{l}\n"))
        .collect();
    out.push_str("p    = program((op1, opj, op2), post: \"fanuc\", number: 2000)\n");
    out
}

#[test]
fn setups_on_one_work_offset_are_fixed_in_the_panel_and_show_their_stops() {
    let Some((mut h, _)) = open("wcs", &["bracket.fg"], &three_setups()) else {
        return;
    };
    // setups opj and op2 share op1's G54: each is fixed in turn by its button
    for (setup, n) in [("opj", "1"), ("op2", "2")] {
        let fx =
            forge_render::shell::cam::fixes::of_run(h.gui.shell.cam.as_ref().unwrap().run.as_ref().unwrap());
        let k = fx
            .iter()
            .position(|f| f.code == "SameWorkOffset")
            .unwrap_or_else(|| panic!("{fx:?}"));
        assert_eq!((fx[k].stmt.as_str(), fx[k].field.as_str()), (setup, "wcs"));
        assert_eq!(
            fx[k].label,
            format!("Use G{} for {setup}", 54 + n.parse::<u32>().unwrap())
        );
        if setup == "opj" {
            shot(&mut h, "cam-refusal-wcs");
            tap(&mut h, &format!("cam:fix:show:{k}"));
            assert!(
                on_screen(&mut h, "cam:flag:cam:setup:wcs"),
                "the work offset highlighted"
            );
            shot(&mut h, "cam-refusal-wcs-field");
            h.gui.shell.cam.as_mut().unwrap().setup_dlg = None;
        }
        tap(&mut h, &format!("cam:fix:{k}"));
        settle(&mut h);
        let t = text(&h);
        let line = t.lines().find(|l| l.starts_with(setup)).unwrap();
        assert!(line.contains(&format!("wcs: {n}")), "{line}");
    }
    let w = h.gui.shell.cam.as_ref().unwrap();
    let r = w.run.as_ref().unwrap();
    assert!(
        r.programs.iter().all(|p| p.error.is_none()),
        "{:?}",
        r.programs.iter().map(|p| &p.error).collect::<Vec<_>>()
    );
    assert_eq!(r.programs[0].setups, ["op1", "opj", "op2"]);
    let nc = r.programs[0].text.as_deref().unwrap();
    assert_eq!(nc.matches("M00").count(), 2, "{nc}");
    // a later setup shows the stop before it and its offset: in the details and its dialog
    assert!(h.click("cam:row:opj"));
    assert!(
        on_screen(&mut h, "cam:setup:stop"),
        "the stop in the setup's details"
    );
    shot(&mut h, "cam-setup-stop");
    h.gui.shell.cam.as_mut().unwrap().command(Cmd::Edit("opj".into()));
    assert!(
        on_screen(&mut h, "cam:setup:dialog:stop"),
        "the stop in the setup's dialog"
    );
    assert!(on_screen(&mut h, "cam:setup:wcs"), "its work offset, editable");
    shot(&mut h, "cam-setup-stop-dialog");
}

#[test]
fn the_refusal_and_its_field_fit_a_small_window() {
    // UX-LEAD's 1024 × 700: the refusal, its buttons and the highlighted field all on screen
    let doc = flange(", clearance: -1");
    let Some((mut h, _)) = open_sized("small", &["flange.fg"], &doc, (1024.0, 700.0)) else {
        return;
    };
    assert!(on_screen(&mut h, "cam:fix:0") && on_screen(&mut h, "cam:fix:show:0"));
    let view = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 700.0));
    assert!(view.contains_rect(h.gui.shell.place("cam:fix:0").unwrap()));
    shot(&mut h, "cam-refusal-limit-1024x700");
    tap(&mut h, "cam:fix:show:0");
    assert!(on_screen(&mut h, "cam:flag:cam:setup:clearance"));
    assert!(view.contains_rect(h.gui.shell.place("cam:flag:cam:setup:clearance").unwrap()));
    shot(&mut h, "cam-refusal-limit-field-1024x700");
}

/// A refusal that leaves nothing to draw: the view says why, in the panel's words, with the fix
/// and the field as buttons; the status bar's Issues chip counts it and opens Simulation > Checks
/// at the first op waiting on it; fixed, the chip reads 0 errors (UX-LEAD).
#[test]
fn a_refused_setup_says_why_in_the_view_and_the_issues_chip_counts_it() {
    let doc = flange(", clearance: -1");
    let Some((mut h, _)) = open("empty", &["flange.fg"], &doc) else {
        return;
    };
    {
        let w = h.gui.shell.cam.as_ref().unwrap();
        let e = forge_render::shell::cam::empty_words(w).expect("the view's words");
        assert_eq!(
            e.what,
            "Setup op1 is refused: Clearance is \u{2212}1 mm. It must be more than 0 and at most 1000 mm."
        );
        assert_eq!(e.more, "");
        let labels: Vec<&str> = e.buttons.iter().map(|b| b.0.as_str()).collect();
        assert_eq!(labels, ["Set clearance to 0.1", "Show clearance"]);
        assert!(e.why.starts_with("BadLimit \u{b7} "), "{}", e.why);
        // the refusal an error, each op waiting on it not certified
        let (errors, warnings) = forge_render::shell::cam::issue_counts(w);
        assert_eq!((errors, warnings), (1, 5));
    }
    assert!(on_screen(&mut h, "cam:empty"));
    assert!(on_screen(&mut h, "empty:Set clearance to 0.1") && on_screen(&mut h, "empty:Show clearance"));
    assert!(on_screen(&mut h, "cam:issues"));
    shot(&mut h, "cam-refusal-empty-view");
    // the chip: Simulation > Checks, at the first op not certified
    tap(&mut h, "cam:issues");
    for _ in 0..4 {
        h.step();
    }
    if let Some(st) = h.gui.shell.camsim.as_ref() {
        assert_eq!(st.tab, forge_render::gui_camsim_panel::Tab::Checks);
        // the panel says the chip's run: refused, its fix a button
        assert_eq!(st.ws_counts, (1, 5));
        assert!(st.ws_cam.as_ref().is_some_and(|c| !c.ok));
        assert_eq!(st.ws_fixes.len(), 1);
    } else {
        assert!(h.gui.shell.cam.as_ref().unwrap().checks_open);
    }
    shot(&mut h, "cam-issues-checks");
    // Show clearance opens the setup's field; the view's fix makes the edit and generates again
    tap(&mut h, "empty:Show clearance");
    for _ in 0..4 {
        h.step();
    }
    assert!(h.gui.shell.cam.as_ref().unwrap().setup_dlg.is_some());
    h.gui.shell.cam.as_mut().unwrap().setup_dlg = None;
    tap(&mut h, "empty:Set clearance to 0.1");
    settle(&mut h);
    assert!(text(&h).contains("clearance: 0.1"), "{}", text(&h));
    let w = h.gui.shell.cam.as_ref().unwrap();
    assert!(forge_render::shell::cam::empty_words(w).is_none());
    assert_eq!(forge_render::shell::cam::issue_counts(w), (0, 0));
    assert!(!on_screen(&mut h, "cam:empty"));
    if let Some(st) = h.gui.shell.camsim.as_ref() {
        // the Checks tab follows the run the chip reads, not the simulation still being made
        assert_eq!(st.ws_counts, (0, 0));
        assert!(st.ws_cam.as_ref().is_some_and(|c| c.ok));
    }
    shot(&mut h, "cam-issues-none");
}
