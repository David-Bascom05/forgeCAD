//! G8, the part held (research/cam/gaps-plan.md 3b): a vise holds the part by friction at both
//! jaws, 2 μ F (F its record's clamp force, μ 0.1), against the op's peak tangential cutting force
//! 2 M / D, with a safety factor of 2. A vise whose record states no clamp force is "not checked",
//! never passed; a part not held refuses the op, with the fix.
mod common;
use common::{dir, doc};

const OPS: &str = "skim = facing(op1, tool: t1, to: 18, step: 1)\ntop = clear(op1, tool: t1, from: 18, to: 12, step: 3, stepover: 4)\n";

fn in_vise(vise: &str, d: &std::path::Path) -> forge_cam_lang::Cam {
    let src = doc(OPS).replace(
        "origin: \"top-center\", tol: 0.01, at: (0, 0, -250))",
        &format!("origin: \"top-center\", tol: 0.01, at: (0, 0, -250), fixture: vise(\"{vise}\", across: \"y\", clamp: 2))"),
    );
    assert!(src.contains("vise("));
    forge_cam_lang::run(&src, d)
}

#[test]
fn a_kurt_dx6_holds_the_flange() {
    let cam = in_vise("kurt-dx6", &dir());
    let top = cam.ops.iter().find(|o| o.name == "top").unwrap();
    assert_ne!(top.status, "refused", "{:?} {:?}", top.refusal, cam.errors);
    let held = top.held.as_deref().unwrap_or_default();
    assert!(
        held.starts_with("held: ") && held.contains("30621 N clamp"),
        "{held}"
    );
}

#[test]
fn a_vise_with_no_clamp_force_is_not_checked() {
    // the stand-in states no clamp force
    let cam = in_vise("standin-vise-150", &dir());
    let top = cam.ops.iter().find(|o| o.name == "top").unwrap();
    assert_ne!(top.status, "refused", "{:?}", top.refusal);
    assert!(
        top.held
            .as_deref()
            .is_some_and(|h| h.starts_with("not checked") && h.contains("clamp force")),
        "{:?}",
        top.held
    );
}

#[test]
fn a_weak_clamp_does_not_hold_and_refuses_the_op() {
    // a project's vise, the stand-in's sizes and a clamp of 100 N (20 N held at μ 0.1)
    let d = forge_dirs::temp_dir().join(format!("fg-holding-{}", forge_dirs::process_id()));
    std::fs::create_dir_all(d.join("cam/workholding")).unwrap();
    std::fs::copy(dir().join("flange.fg"), d.join("flange.fg")).unwrap();
    std::fs::write(
        d.join("cam/workholding/weak.toml"),
        "[[workholding]]\nname = \"weak-vise\"\nkind = \"vise\"\nvendor = \"me\"\nproduct = \"a vise barely tightened\"\nstandin = true\nbasis = \"a test: the stand-in's sizes, a clamp of 100 N\"\njaw_width = 150\njaw_height = 50\njaw_thickness = 20\nmax_opening = 160\nbody_length = 400\nbody_width = 150\nheight = 100\nclamp_force = 100\n",
    )
    .unwrap();
    let cam = in_vise("weak-vise", &d);
    assert!(
        cam.warnings.iter().all(|w| !w.contains("do not read")),
        "{:?}",
        cam.warnings
    );
    let top = cam.ops.iter().find(|o| o.name == "top").unwrap();
    assert_eq!(top.status, "refused", "{:?} {:?}", top.held, cam.errors);
    assert!(
        top.refusal
            .as_deref()
            .is_some_and(|r| r.contains("the part is not held")),
        "{:?}",
        top.refusal
    );
    assert!(
        top.fix.as_deref().is_some_and(|f| f.contains("clamp force")),
        "{:?}",
        top.fix
    );
}
