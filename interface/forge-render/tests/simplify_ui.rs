//! Simplify in the app, end to end, each step waiting on the state it needs: a part opened, the
//! ribbon's Simplify, holes ≤ D, the preview's counts as `forgecad simplify preview --json` gives
//! them, a detail kept by a click, OK, the derived document byte for byte what `forgecad simplify
//! create` writes, the source edited, Update from source, the derived part rebuilt from it.
//! `FORGE_UI_SHOTS=DIR` keeps pictures.

use forge_agent::json::Json;
use forge_render::gui::{Gui, Headless};
use forge_render::shell::simplify::Mode;
use std::path::{Path, PathBuf};

const PLATE: &str = r#"
shared w = 40
shared h = 30
shared t = 6
shared r = 1
shared big = 3
shared x = 10
sketch plan(on: xy) {
  outline = rect(center: (0, 0), size: (w, h))
  small = circle((-x, 0), r)
  large = circle((x, 0), big)
}
plate = extrude(plan, t)
"#;

fn built(g: &Gui) -> bool {
    g.view.is_some()
        && g.fg
            .as_ref()
            .is_some_and(|s| s.done == s.seq && s.whole >= s.changed)
}

fn wait(h: &mut Headless, what: &str, f: impl Fn(&Gui) -> bool) {
    let t = std::time::Instant::now();
    while t.elapsed().as_secs_f64() < 60.0 {
        if h.until(&f) {
            break;
        }
    }
    assert!(f(&h.gui), "never {what}: {}", h.gui.shell.status);
    h.step();
}

fn shot(h: &mut Headless, name: &str) {
    for _ in 0..8 {
        h.step();
    }
    if let Ok(dir) = std::env::var("FORGE_UI_SHOTS")
        && let Ok(png) = h.png()
    {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(Path::new(&dir).join(format!("{name}.png")), png).unwrap();
    }
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("fg-simplify-ui-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// `forgecad simplify WORDS.. --json`: the CLI's own function.
fn cli(words: &[&str]) -> Json {
    let argv: Vec<String> = words
        .iter()
        .map(|w| w.to_string())
        .chain(["--json".into()])
        .collect();
    forge_lang::simplify::doc::operation(&argv, None)
        .unwrap_or_else(|e| panic!("{words:?}: {e}"))
        .0
}

fn actions(j: &Json) -> Vec<String> {
    let Some(Json::Arr(c)) = j.get("changes") else {
        panic!("{j}")
    };
    c.iter()
        .map(|c| c.get("action").and_then(Json::str).unwrap().to_string())
        .collect()
}

fn ready(g: &Gui) -> bool {
    g.shell
        .simplify
        .panel
        .as_ref()
        .is_some_and(|p| !p.busy && p.ready().is_some())
}

fn open(size: (f32, f32), file: &Path) -> Option<Headless> {
    let mut h = match Headless::new(size, 1.0) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("skipped: {e}");
            return None;
        }
    };
    h.step();
    h.gui.open(file.to_str().unwrap());
    wait(&mut h, "built", built);
    Some(h)
}

#[test]
fn simplify_previews_keeps_a_click_writes_the_clis_document_and_updates_from_its_source() {
    let d = scratch("plate");
    let file = d.join("plate.fg");
    std::fs::write(&file, PLATE).unwrap();
    let Some(mut h) = open((1280.0, 800.0), &file) else {
        return;
    };
    shot(&mut h, "simplify-0-before");
    // the 3D Model tab's Convert › Simplify
    assert!(h.click("tool:Simplify"), "no Simplify on the ribbon");
    wait(&mut h, "a first preview", ready);
    // holes ≤ 2 mm: the 2 mm one goes, the 6 mm one stays
    h.gui.shell.simplify.panel.as_mut().unwrap().holes.mm = 2.0;
    h.step();
    wait(&mut h, "the 2 mm preview", |g| {
        ready(g) && g.shell.simplify.panel.as_ref().unwrap().rules().hole_diameter == Some(2.0)
    });
    let p = h.gui.shell.simplify.panel.clone().unwrap();
    let got = p.ready().unwrap().clone();
    let src = file.to_str().unwrap();
    let want = cli(&["preview", src, "--holes", "2"]);
    assert_eq!(got.report, want.to_string(), "the panel's preview is the CLI's");
    let n = |a: &str| actions(&want).iter().filter(|x| *x == a).count();
    assert_eq!((n("fill bore"), n("keep bore")), (1, 1), "{want}");
    let (head, foot) =
        forge_render::shell::simplify::summary(&got, &p.rules(), forge_render::shell::ux::System::Metric);
    assert_eq!(head, "1 hole ≤ 2 mm");
    assert!(
        foot.starts_with(&format!("{} → {} faces", got.faces_before, got.faces_after)),
        "{foot}"
    );
    // the view tints what goes: the small hole's wall, found by its kernel names
    let walls = got
        .changes
        .iter()
        .find(|c| c.action == "fill bore")
        .unwrap()
        .faces
        .len();
    assert_eq!(
        h.gui.fg_flag_colours().len(),
        walls,
        "the removed hole's faces are tinted"
    );
    assert!(
        h.gui.shell.place("simplify:legend").is_some(),
        "the colours' legend"
    );
    shot(&mut h, "simplify-1-holes");
    // the details list: hover lights it, a click keeps it
    assert!(h.gui.shell.place("simplify:detail:0").is_some());
    // as the page clicks: no hover first
    assert!(h.tap("simplify:detail:0"));
    h.step();
    wait(&mut h, "the kept preview", |g| {
        ready(g)
            && g.shell
                .simplify
                .panel
                .as_ref()
                .unwrap()
                .ready()
                .unwrap()
                .changes
                .iter()
                .all(|c| c.action != "fill bore")
    });
    let rules = h.gui.shell.simplify.panel.as_ref().unwrap().rules();
    let kept: Vec<_> = rules.keep_faces["part"].iter().copied().collect();
    assert_eq!(kept.len(), 1);
    shot(&mut h, "simplify-2-kept");
    // and back, so the hole goes
    assert!(h.click("simplify:detail:0"));
    h.step();
    wait(&mut h, "the hole removed again", |g| {
        ready(g)
            && g.shell
                .simplify
                .panel
                .as_ref()
                .unwrap()
                .rules()
                .keep_faces
                .is_empty()
    });
    // a component's Mode is the assembly's: a part has none
    assert!(h.gui.shell.place("simplify:mode:0").is_none());
    let _ = Mode::Include;
    // every rule the engine has, as a row: the holes' group open (its rule is on), the
    // details' and the blends' folded under their headers until one of theirs is
    for key in ["holes", "blind", "counterbores", "countersinks"] {
        assert!(
            h.gui.shell.place(&format!("simplify:{key}:on")).is_some(),
            "{key}"
        );
    }
    for g in ["holes", "details", "blends"] {
        assert!(h.gui.shell.place(&format!("simplify:group:{g}")).is_some(), "{g}");
    }
    assert!(h.gui.shell.place("simplify:voids").is_some());
    // a part has no components: nothing to merge or leave out
    assert!(h.gui.shell.place("simplify:merge").is_none());
    assert!(h.gui.shell.place("simplify:internal").is_none());
    // OK: the derived document, as the CLI writes it beside a copy of the same source
    assert!(h.click("simplify:ok"));
    let derived = d.join("plate-simplified.fg");
    wait(&mut h, "the derived document open", |g| {
        g.shell.simplify.panel.is_none()
            && g.fg
                .as_ref()
                .and_then(|s| s.path.as_deref())
                .is_some_and(|p| p.ends_with("plate-simplified.fg"))
    });
    // the CLI's document for the same source, beside it under another name (the name is not in
    // the text; the source's revision covers where it is)
    let cli_doc = d.join("cli-simplified.fg");
    cli(&["create", src, "--holes", "2", "-o", cli_doc.to_str().unwrap()]);
    let ours = std::fs::read(&derived).unwrap();
    assert_eq!(
        ours,
        std::fs::read(&cli_doc).unwrap(),
        "the app's document is the CLI's, byte for byte"
    );
    // the derived part builds, and its browser shows its link, up to date
    wait(&mut h, "the derived part built", built);
    wait(&mut h, "the link checked", |g| {
        g.shell
            .simplify
            .link
            .as_ref()
            .is_some_and(|l| l.changed == Some(false))
    });
    assert!(h.gui.shell.place("simplify:link:update").is_some());
    shot(&mut h, "simplify-3-derived");
    let faces = |g: &Gui| g.fg.as_ref().map(|s| s.saved.clone());
    let before = faces(&h.gui).unwrap();
    // the source edited (a wider plate): the link sees it, Update from source makes it again
    std::fs::write(&file, PLATE.replace("shared w = 40", "shared w = 60")).unwrap();
    wait(&mut h, "the change seen", |g| {
        g.shell
            .simplify
            .link
            .as_ref()
            .is_some_and(|l| l.changed == Some(true))
    });
    shot(&mut h, "simplify-4-source-changed");
    assert!(h.click("simplify:link:update"));
    wait(&mut h, "the update read back", |g| {
        faces(g).is_some_and(|s| s != before)
            && g.shell
                .simplify
                .link
                .as_ref()
                .is_some_and(|l| !l.busy && l.changed == Some(false))
    });
    wait(&mut h, "the updated part built", built);
    let again = std::fs::read_to_string(&derived).unwrap();
    assert_ne!(again.as_bytes(), ours.as_slice());
    // what the CLI's refresh would have made of the same source
    cli(&["refresh", cli_doc.to_str().unwrap()]);
    assert_eq!(
        again,
        std::fs::read_to_string(&cli_doc).unwrap(),
        "the update is the CLI's refresh"
    );
    shot(&mut h, "simplify-5-updated");
}

#[test]
fn a_refusal_is_shown_in_words_and_ok_waits() {
    let d = scratch("refuse");
    let file = d.join("plate.fg");
    std::fs::write(&file, PLATE).unwrap();
    let Some(mut h) = open((1500.0, 1000.0), &file) else {
        return;
    };
    assert!(h.click("tool:Simplify"));
    wait(&mut h, "a first preview", ready);
    // a face that does not exist in the source: the engine refuses, naming it
    h.gui
        .shell
        .simplify
        .panel
        .as_mut()
        .unwrap()
        .remove_faces
        .entry("part".into())
        .or_default()
        .insert(forge_topo::Name(0xdead_beef_0000_0001));
    h.step();
    wait(&mut h, "the refusal", |g| {
        g.shell
            .simplify
            .panel
            .as_ref()
            .is_some_and(|p| !p.busy && matches!(p.shown, Some(Err(_))))
    });
    let p = h.gui.shell.simplify.panel.clone().unwrap();
    let Some(Err(e)) = &p.shown else { unreachable!() };
    // in words, with its fix; the engine's own words (and the face's key) on hover
    assert!(e.words.contains("deadbeef00000001"), "{}", e.words);
    assert!(
        e.said
            .starts_with("One face you picked isn't in plate.fg any more"),
        "{}",
        e.said
    );
    assert_eq!(e.faces, vec![forge_topo::Name(0xdead_beef_0000_0001)]);
    // not in the part: not claimed red
    assert_eq!(e.shown, 0);
    assert!(h.gui.shell.place("simplify:fix").is_some());
    shot(&mut h, "simplify-6-refused");
    // OK is off while the preview fails
    assert!(h.click("simplify:ok"));
    h.step();
    assert!(h.gui.shell.simplify.panel.as_ref().is_some_and(|p| !p.writing));
    // the fix: picks cleared, the preview good again
    assert!(h.click("simplify:fix"));
    h.step();
    wait(&mut h, "the preview after the fix", ready);
    assert!(
        h.gui
            .shell
            .simplify
            .panel
            .as_ref()
            .unwrap()
            .rules()
            .remove_faces
            .is_empty()
    );
    // Esc closes the panel
    h.key(egui::Key::Escape);
    h.step();
    assert!(h.gui.shell.simplify.panel.is_none());
}

#[test]
fn the_panel_fits_a_narrow_window() {
    let d = scratch("narrow");
    let file = d.join("plate.fg");
    std::fs::write(&file, PLATE).unwrap();
    let Some(mut h) = open((480.0, 800.0), &file) else {
        return;
    };
    h.gui.shell.out.push(forge_render::shell::Action::Fg(
        forge_render::shell::FgCmd::Simplify,
    ));
    h.step();
    wait(&mut h, "a first preview", ready);
    let r = h.gui.shell.place("simplify:panel").expect("the panel");
    assert!(r.right() <= 480.0 + 0.5 && r.left() >= -0.5, "{r:?}");
    shot(&mut h, "simplify-7-narrow-480");
}

#[test]
fn an_assemblys_components_are_included_excluded_or_boxed_as_the_cli_does() {
    let d = scratch("asm");
    std::fs::write(d.join("plate.fg"), PLATE).unwrap();
    let asm = d.join("pair.fg");
    std::fs::write(
        &asm,
        "assembly\nshared separation = 70\na = part(\"plate.fg\", ground: true)\nb = part(\"plate.fg\", ground: true, at: pose(at: (separation, 0, 0)))\n",
    )
    .unwrap();
    let Some(mut h) = open((1500.0, 1000.0), &asm) else {
        return;
    };
    // Assemble › Simplify
    assert!(h.click("tab:Assemble"));
    h.step();
    assert!(h.click("tool:Simplify"), "no Simplify on the Assemble tab");
    wait(&mut h, "a first preview", ready);
    let p = h.gui.shell.simplify.panel.as_ref().unwrap();
    assert!(p.assembly);
    let ids: Vec<String> = p.ready().unwrap().parts.iter().map(|b| b.id.clone()).collect();
    assert_eq!(ids, ["a", "b"]);
    assert!(h.gui.shell.place("simplify:mode:1").is_some());
    {
        let p = h.gui.shell.simplify.panel.as_mut().unwrap();
        p.modes.insert("a".into(), Mode::Exclude);
        p.modes.insert("b".into(), Mode::Envelope);
    }
    h.step();
    wait(&mut h, "the envelope preview", |g| {
        ready(g)
            && g.shell
                .simplify
                .panel
                .as_ref()
                .unwrap()
                .ready()
                .unwrap()
                .changes
                .iter()
                .any(|c| c.action == "envelope")
    });
    let p = h.gui.shell.simplify.panel.clone().unwrap();
    let want = cli(&[
        "preview",
        asm.to_str().unwrap(),
        "--holes",
        "5",
        "--exclude",
        "a",
        "--envelope",
        "b",
    ]);
    assert_eq!(p.ready().unwrap().report, want.to_string());
    // b's box, where b stands: 70 mm over, the plate's 40 × 30 × 6
    let boxes = p.envelopes();
    assert_eq!(boxes.len(), 1);
    let xs: Vec<f64> = boxes[0].iter().map(|c| c[0]).collect();
    let (lo, hi) = (
        xs.iter().cloned().fold(f64::MAX, f64::min),
        xs.iter().cloned().fold(f64::MIN, f64::max),
    );
    assert!((lo - 50.0).abs() < 1e-6 && (hi - 90.0).abs() < 1e-6, "{lo} {hi}");
    assert!(p.excluded().contains("a"));
    let (head, _) = forge_render::shell::simplify::summary(
        p.ready().unwrap(),
        &p.rules(),
        forge_render::shell::ux::System::Metric,
    );
    // the merge switch is an assembly's
    assert!(h.gui.shell.place("simplify:merge").is_some());
    assert!(head.ends_with("(a excluded, b enveloped)"), "{head}");
    // a is greyed in the view: every one of its faces coloured
    assert!(!h.gui.fg_flag_colours().is_empty());
    shot(&mut h, "simplify-8-assembly-envelope");
}

/// The plate with its top edges rounded and the small bore's rim rounded too (as the CLI's
/// fillet test has it).
const ROUNDED: &str = r#"
param round.r = 2
round = fillet(edges(of: plate.end, crease: "convex", shape: "line"), r)
param rim.r = 0.5
rim = fillet(edges(of: plate.end, crease: "convex", shape: "circle", r: 1), r)
"#;

#[test]
fn fillets_are_a_row_their_preview_is_the_clis_and_ok_writes_its_document() {
    let d = scratch("fillets");
    let file = d.join("rounded.fg");
    std::fs::write(&file, format!("{PLATE}{ROUNDED}")).unwrap();
    let Some(mut h) = open((1400.0, 860.0), &file) else {
        return;
    };
    assert!(h.click("tool:Simplify"));
    wait(&mut h, "a first preview", ready);
    // fillets ≤ 1 mm: the 0.5 mm rim goes, the 2 mm rounds stay
    // the fillets' group is folded while its rules are off; on, it opens on its row
    assert!(h.gui.shell.place("simplify:group:blends").is_some());
    assert!(h.gui.shell.place("simplify:fillets:on").is_none());
    h.gui.shell.simplify.panel.as_mut().unwrap().fillets.on = true;
    for _ in 0..3 {
        h.step();
    }
    assert!(h.gui.shell.place("simplify:fillets:on").is_some());
    {
        let p = h.gui.shell.simplify.panel.as_mut().unwrap();
        p.fillets.mm = 1.0;
        p.holes.on = false;
    }
    h.step();
    wait(&mut h, "the fillet preview", |g| {
        ready(g) && g.shell.simplify.panel.as_ref().unwrap().rules().fillet_radius == Some(1.0)
    });
    let p = h.gui.shell.simplify.panel.clone().unwrap();
    let got = p.ready().unwrap().clone();
    let src = file.to_str().unwrap();
    let want = cli(&["preview", src, "--fillets", "1"]);
    assert_eq!(got.report, want.to_string(), "the panel's preview is the CLI's");
    assert!(
        got.changes.iter().any(|c| c.action == "remove fillet"),
        "{}",
        got.report
    );
    let kept: Vec<_> = got.changes.iter().filter(|c| c.action == "keep fillet").collect();
    // (over the limit: the engine gives no reason; a fillet held by a kept face says why)
    assert!(!kept.is_empty(), "{}", got.report);
    let (head, _) =
        forge_render::shell::simplify::summary(&got, &p.rules(), forge_render::shell::ux::System::Metric);
    assert!(head.starts_with("1 fillet ≤ 1 mm"), "{head}");
    // the removed fillet is tinted in the view, by its kernel names
    assert!(!h.gui.fg_flag_colours().is_empty());
    // close on the small bore, so the removed 0.5 mm rim reads in the picture
    if let Some(v) = h.gui.view.as_mut() {
        v.nav.camera.target = [-10.0, 0.0, 6.0];
        v.nav.camera.dist /= 5.0;
        v.mark_dirty();
    }
    shot(&mut h, "simplify-9-fillets");
    // OK: the document, byte for byte the CLI's for the same rules
    assert!(h.click("simplify:ok"));
    let derived = d.join("rounded-simplified.fg");
    wait(&mut h, "the derived document open", |g| {
        g.shell.simplify.panel.is_none()
            && g.fg
                .as_ref()
                .and_then(|s| s.path.as_deref())
                .is_some_and(|p| p.ends_with("rounded-simplified.fg"))
    });
    let cli_doc = d.join("cli-rounded.fg");
    cli(&["create", src, "--fillets", "1", "-o", cli_doc.to_str().unwrap()]);
    assert_eq!(std::fs::read(&derived).unwrap(), std::fs::read(&cli_doc).unwrap());
    // Edit rules: the fillet rule comes back on its row
    wait(&mut h, "the link", |g| {
        g.shell
            .simplify
            .link
            .as_ref()
            .is_some_and(|l| l.problem.is_none())
    });
    assert!(h.click("simplify:link:edit"));
    h.step();
    let p = h.gui.shell.simplify.panel.as_ref().expect("the panel, editing");
    assert!(p.fillets.on && (p.fillets.mm - 1.0).abs() < 1e-12);
    assert_eq!(
        p.carried,
        forge_lang::simplify::Rules {
            fillet_radius: Some(1.0),
            ..Default::default()
        }
    );
}

#[test]
fn a_cylinder_envelope_and_a_merge_are_the_clis() {
    let d = scratch("cyl");
    std::fs::write(d.join("plate.fg"), PLATE).unwrap();
    let asm = d.join("pair.fg");
    std::fs::write(
        &asm,
        "assembly\nshared separation = 70\na = part(\"plate.fg\", ground: true)\nb = part(\"plate.fg\", ground: true, at: pose(at: (separation, 0, 0)))\n",
    )
    .unwrap();
    let Some(mut h) = open((1400.0, 860.0), &asm) else {
        return;
    };
    assert!(h.click("tab:Assemble"));
    h.step();
    assert!(h.click("tool:Simplify"));
    wait(&mut h, "a first preview", ready);
    {
        let p = h.gui.shell.simplify.panel.as_mut().unwrap();
        p.modes.insert("b".into(), Mode::Cylinder);
        p.merge = true;
    }
    h.step();
    wait(&mut h, "the cylinder and merge preview", |g| {
        ready(g) && {
            let c = &g.shell.simplify.panel.as_ref().unwrap().ready().unwrap().changes;
            c.iter().any(|c| c.action == "envelope cylinder") && c.iter().any(|c| c.action == "merge")
        }
    });
    let p = h.gui.shell.simplify.panel.clone().unwrap();
    let want = cli(&[
        "preview",
        asm.to_str().unwrap(),
        "--holes",
        "5",
        "--envelope-cylinder",
        "b",
        "--merge",
    ]);
    assert_eq!(p.ready().unwrap().report, want.to_string());
    // b's cylinder, drawn where the engine made it: round b's place (x 50..90)
    let cyl = p.cylinders();
    assert_eq!(cyl.len(), 1, "{cyl:?}");
    let (a, b, r) = cyl[0];
    let mid = (a[0] + b[0]) / 2.0;
    assert!(r > 0.0 && (50.0..=90.0).contains(&mid), "{cyl:?}");
    let (head, _) = forge_render::shell::simplify::summary(
        p.ready().unwrap(),
        &p.rules(),
        forge_render::shell::ux::System::Metric,
    );
    assert!(
        head.contains("1 cylinder envelope") && head.contains("merged into one solid"),
        "{head}"
    );
    // a long count wraps: the panel keeps its width
    for _ in 0..4 {
        h.step();
    }
    let w = h.gui.shell.place("simplify:panel").unwrap().width();
    assert!(w < 360.0, "the panel widened to {w}");
    shot(&mut h, "simplify-10-cylinder-merge");
}

/// A plate with a boss and a bore through it; the bare state has neither (as the CLI's state
/// test has it).
const STATES: &str = "shared state = configs(default: \"full\",
  full: {t: 4},
  bare: {t: 4, suppress: [\"boss\"]})
shared t = state.t
sketch plan(on: xy) {
  o = rect(corner: (0, 0), size: (40, 20))
}
base = extrude(plan, t)
sketch top(on: base.end) {
  c = circle((20, 10), 5)
}
boss = extrude(top.c, 6)
sketch bore(on: boss.end) {
  c = circle((20, 10), 2)
}
bore_cut = cut(bore.c, thru)
";

#[test]
fn a_state_is_picked_previewed_written_and_kept_as_the_cli_does() {
    let d = scratch("states");
    let file = d.join("states.fg");
    std::fs::write(&file, STATES).unwrap();
    let Some(mut h) = open((1400.0, 860.0), &file) else {
        return;
    };
    assert!(h.click("tool:Simplify"));
    wait(&mut h, "a first preview", ready);
    // the file's states, its own choice first
    {
        let p = h.gui.shell.simplify.panel.as_ref().unwrap();
        assert_eq!(p.states, ["full", "bare"]);
        assert_eq!(p.file_chosen.as_deref(), Some("full"));
        assert!(h.gui.shell.place("simplify:state").is_some());
    }
    // the bare state (the plate alone: 6 faces): its preview is the CLI's for `states.fg#bare`
    h.gui.shell.simplify.panel.as_mut().unwrap().state = Some("bare".into());
    h.gui.shell.simplify.panel.as_mut().unwrap().name = "states-bare-simplified.fg".into();
    h.step();
    wait(&mut h, "the bare preview", |g| {
        ready(g)
            && g.shell
                .simplify
                .panel
                .as_ref()
                .unwrap()
                .named_source()
                .ends_with("#bare")
            && g.shell
                .simplify
                .panel
                .as_ref()
                .unwrap()
                .ready()
                .unwrap()
                .faces_before
                == 6
    });
    let src = file.to_str().unwrap();
    let named = format!("{src}#bare");
    let p = h.gui.shell.simplify.panel.clone().unwrap();
    let want = cli(&["preview", &named, "--holes", "5"]);
    assert_eq!(p.ready().unwrap().report, want.to_string());
    // the view says it shows the part as saved, and greys the boss and bore the state leaves out
    // (no hole goes: every tint is the state's)
    assert!(h.gui.shell.place("simplify:view-note").is_some());
    let grey = h.gui.fg_flag_colours();
    assert!(
        !grey.is_empty() && grey.iter().all(|c| c.rgba == [0x4A, 0x4F, 0x57, 215]),
        "{grey:?}"
    );
    shot(&mut h, "simplify-11-state");
    // scrolled to its end, the panel's last row (the name) clears the summary under the scroll
    let st = h.gui.shell.place("simplify:state").unwrap();
    h.move_to(st.center().x, st.center().y);
    for _ in 0..8 {
        h.wheel(-120.0);
        h.step();
        h.step();
    }
    let (name, summary) = (
        h.gui.shell.place("simplify:name").unwrap(),
        h.gui.shell.place("simplify:preview").unwrap(),
    );
    assert!(name.bottom() + 4.0 <= summary.top(), "{name:?} under {summary:?}");
    shot(&mut h, "simplify-11b-scrolled");
    // OK: the CLI's document for the same state, byte for byte; its link names the state
    assert!(h.click("simplify:ok"));
    let derived = d.join("states-bare-simplified.fg");
    wait(&mut h, "the derived document open", |g| {
        g.shell.simplify.panel.is_none()
            && g.fg
                .as_ref()
                .and_then(|s| s.path.as_deref())
                .is_some_and(|p| p.ends_with("states-bare-simplified.fg"))
    });
    let cli_doc = d.join("cli-bare.fg");
    cli(&["create", &named, "--holes", "5", "-o", cli_doc.to_str().unwrap()]);
    assert_eq!(std::fs::read(&derived).unwrap(), std::fs::read(&cli_doc).unwrap());
    wait(&mut h, "the link checked", |g| {
        g.shell
            .simplify
            .link
            .as_ref()
            .is_some_and(|l| l.problem.is_none() && l.changed == Some(false))
    });
    let l = h.gui.shell.simplify.link.clone().unwrap();
    assert_eq!(l.state.as_deref(), Some("bare"));
    assert_eq!(l.source, "states.fg#bare");
    // Edit rules: the state comes back, fixed (another state is another document)
    assert!(h.click("simplify:link:edit"));
    h.step();
    let p = h.gui.shell.simplify.panel.as_ref().expect("the panel, editing");
    assert_eq!(p.state.as_deref(), Some("bare"));
    assert!(p.named_source().ends_with("states.fg#bare"));
}

#[test]
fn an_assembly_state_says_which_components_it_hides() {
    let d = scratch("asm-states");
    std::fs::write(
        d.join("cube.fg"),
        "sketch s(on: xy) {\n  r = rect(corner: (0, 0), size: (10, 10))\n}\nc = extrude(s, 10)\n",
    )
    .unwrap();
    let asm = d.join("asm.fg");
    std::fs::write(
        &asm,
        "assembly\nshared view = configs(default: \"all\",\n  all: {},\n  lean: {instances: {b: \"suppressed\", c: \"hidden\"}})\na = part(\"cube.fg\", ground: true)\nb = part(\"cube.fg\", ground: true, at: pose(at: (0, 0, 50)))\nc = part(\"cube.fg\", ground: true, at: pose(at: (0, 0, 100)))\n",
    )
    .unwrap();
    let Some(mut h) = open((1400.0, 860.0), &asm) else {
        return;
    };
    assert!(h.click("tab:Assemble"));
    h.step();
    assert!(h.click("tool:Simplify"));
    wait(&mut h, "a first preview", ready);
    h.gui.shell.simplify.panel.as_mut().unwrap().state = Some("lean".into());
    h.step();
    wait(&mut h, "the lean preview", |g| {
        ready(g)
            && g.shell
                .simplify
                .panel
                .as_ref()
                .unwrap()
                .ready()
                .unwrap()
                .changes
                .iter()
                .any(|c| *c.part == *"c" && c.action == "exclude")
    });
    let p = h.gui.shell.simplify.panel.clone().unwrap();
    let want = cli(&[
        "preview",
        &format!("{}#lean", asm.to_str().unwrap()),
        "--holes",
        "5",
    ]);
    assert_eq!(p.ready().unwrap().report, want.to_string());
    // c hidden, said so on its row; b suppressed, not a row at all
    let ids: Vec<String> = p.ready().unwrap().parts.iter().map(|b| b.id.clone()).collect();
    assert!(!ids.contains(&"b".to_string()), "{ids:?}");
    let c = p
        .ready()
        .unwrap()
        .changes
        .iter()
        .find(|c| *c.part == *"c")
        .unwrap();
    assert!(c.why.as_deref().unwrap().contains("hidden in configuration lean"));
    let (head, _) = forge_render::shell::simplify::summary(
        p.ready().unwrap(),
        &p.rules(),
        forge_render::shell::ux::System::Metric,
    );
    assert!(
        head.contains("1 component hidden by the state") && head.ends_with("(c hidden)"),
        "{head}"
    );
    // c's row reads "Hidden by the state" (no mode to pick); c and the suppressed b are greyed
    assert!(h.gui.shell.place("simplify:mode:1").is_some());
    let grey = h.gui.fg_flag_colours();
    let placements: std::collections::BTreeSet<u32> = grey.iter().map(|c| c.placement).collect();
    assert_eq!(placements.len(), 2, "b and c greyed: {placements:?}");
    shot(&mut h, "simplify-12-assembly-state");
}
