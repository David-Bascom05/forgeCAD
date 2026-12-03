//! The Parameters dialog's new tools, driven as a person would, headless: an equation typed over
//! a value (SetParamText), a measured param shown as following the part (no edit), a new param
//! added (AddFeature `shared NAME = EQ`), a feature's param made shared. Each sends one typed op;
//! `FORGE_UI_SHOTS=DIR` keeps the pictures the UX review reads.

use forge_lang::error::{Op, ParamKey};
use forge_render::gui::{Gui, Headless};

const PART: &str = "shared w = 40
shared h = 10
sketch plan(on: xy) {
  o = rect(corner: (0, 0), size: (w, w))
}
base = extrude(plan, h)
shared top = base.end.area
param lid.t = 3
sketch lidp(on: base.end) {
  o = rect(corner: (0, 0), size: (w, w))
}
lid = extrude(lidp, t)
";

fn built(g: &Gui) -> bool {
    g.view.is_some() && g.fg.as_ref().is_some_and(|s| s.done == s.seq)
}

fn shot(h: &mut Headless, name: &str) {
    for _ in 0..3 {
        h.step();
    }
    if let Some(d) = std::env::var("FORGE_UI_SHOTS").ok().map(std::path::PathBuf::from) {
        std::fs::create_dir_all(&d).unwrap();
        if let Ok(png) = h.png() {
            std::fs::write(d.join(format!("native-{name}.png")), png).unwrap();
        }
    }
}

fn open(tag: &str) -> Option<Headless> {
    let dir = std::env::temp_dir().join(format!("fg-params-gaps-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("p.fg");
    std::fs::write(&file, PART).unwrap();
    let _ = std::fs::remove_file(forge_lang::undo::log_path(&file));
    let mut h = match Headless::new((1400.0, 900.0), 1.0) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("skipped: {e}");
            return None;
        }
    };
    h.step();
    h.gui.open(file.to_str().unwrap());
    assert!(h.until(built), "never built: {}", h.gui.shell.status);
    h.gui.shell.fg_command(forge_render::shell::FgCmd::Parameters);
    for _ in 0..3 {
        h.step();
    }
    Some(h)
}

fn ops(h: &Headless) -> Vec<Op> {
    h.gui.fg.as_ref().unwrap().ops.clone()
}

fn value(h: &Headless, key: &str) -> f64 {
    let p = h.gui.shell.fg.as_ref().unwrap();
    p.params
        .iter()
        .find(|p| p.key.to_string() == key)
        .unwrap()
        .value
        .unwrap()
        .0
}

fn settle(h: &mut Headless) {
    assert!(h.until(built));
    for _ in 0..3 {
        h.step();
    }
}

#[test]
fn an_equation_typed_over_a_value_is_its_definition() {
    let Some(mut h) = open("eq") else { return };
    assert!(h.click("fg:param:h"));
    h.step();
    h.step();
    h.text("w / 4 + 2");
    h.key(egui::Key::Enter);
    h.step();
    assert_eq!(
        ops(&h),
        [Op::SetParamText {
            param: ParamKey::shared("h"),
            text: "w / 4 + 2".into()
        }],
        "{}",
        h.gui.shell.status
    );
    settle(&mut h);
    assert_eq!(value(&h, "h"), 12.0);
    shot(&mut h, "params-equation");
}

#[test]
fn a_measured_param_follows_the_part_and_takes_no_edit() {
    let Some(mut h) = open("measured") else { return };
    let p = h.gui.shell.fg.as_ref().unwrap();
    let top = p.params.iter().find(|p| p.key.name == "top").unwrap();
    assert!(top.measured);
    assert_eq!(top.value.unwrap().0, 1600.0);
    assert!(h.click("fg:param:top"));
    h.step();
    h.step();
    assert!(h.gui.shell.fg.as_ref().unwrap().editing.is_none());
    assert!(ops(&h).is_empty());
}

#[test]
fn a_new_param_is_added_above_the_features() {
    let Some(mut h) = open("add") else { return };
    assert!(h.click("fg:newparam:name"));
    h.step();
    h.text("lip");
    assert!(h.click("fg:newparam:eq"));
    h.step();
    h.text("w / 8");
    h.step();
    shot(&mut h, "params-new");
    assert!(h.click("fg:newparam:add"));
    h.step();
    assert_eq!(
        ops(&h),
        [Op::AddFeature {
            before: Some("plan".into()),
            text: "shared lip = w / 8".into()
        }],
        "{}",
        h.gui.shell.status
    );
    settle(&mut h);
    assert_eq!(value(&h, "lip"), 5.0);
}

#[test]
fn a_features_param_is_made_shared() {
    let Some(mut h) = open("share") else { return };
    assert!(h.click("fg:param:lid.t"));
    h.step();
    h.step();
    assert!(
        h.click("fg:param:makeshared"),
        "{:?}",
        h.gui.shell.fg.as_ref().unwrap().editing
    );
    h.step();
    assert_eq!(
        ops(&h),
        [Op::MakeShared {
            param: ParamKey {
                owner: vec![forge_lang::syntax::Seg {
                    name: "lid".into(),
                    index: vec![]
                }],
                name: "t".into()
            }
        }]
    );
}
