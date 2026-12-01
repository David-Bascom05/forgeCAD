//! The simulator exports (`sim.rs`) from a real URDF export. This checks:
//! - every link of the model where the URDF view's forward kinematics puts it, all joints at zero
//! - the same masses, limits, efforts and velocities
//! - the same refusal URDF makes for a planar or floating joint, in SDF
#![cfg(not(target_family = "wasm"))]

use forge_urdf::sim::{self, Format};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A URDF setup of the repo's examples, exported.
fn exported(setup: &str) -> forge_urdf::Exported {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/urdf")
        .join(setup);
    let src = std::fs::read_to_string(&p).unwrap();
    let name = forge_urdf::setup::name_of(&p.to_string_lossy(), &src);
    forge_urdf::setup::export(&p, &src, &name, &Default::default(), None, &mut |q: &Path| {
        let t = std::fs::read_to_string(q).map_err(|e| e.to_string())?;
        Ok((PathBuf::from(q), t))
    })
    .unwrap()
    .expect("it exports")
}

/// The showcase arm: six moving joints, mimicked jaws, the project's materials (~1.7 s).
fn desk_arm() -> forge_urdf::Exported {
    exported("desk_arm/desk_arm.urdf.fg")
}

/// The two-joint arm: hulls, a frame and a merge, in milliseconds.
fn arm2() -> forge_urdf::Exported {
    exported("arm2.urdf.fg")
}

#[test]
fn the_model_is_the_urdfs() {
    let ex = desk_arm();
    let (m, _) = sim::of_export(&ex, Format::Mjcf).unwrap();
    // zero for every joint: the view's own place
    let zero: BTreeMap<String, f64> = ex.view.joints.iter().map(|j| (j.name.clone(), 0.0)).collect();
    let want = ex.view.place(&zero);
    let got = m.link_frames();
    assert_eq!(got.len(), want.len());
    for (name, f) in &want {
        let g = got[name];
        assert!((g.origin - f.origin).length() < 1e-9, "{name}");
        for (a, b) in [(g.x(), f.x()), (g.z(), f.z())] {
            assert!((a.get() - b.get()).length() < 1e-12, "{name}");
        }
    }
    for l in &ex.links {
        let s = m.links.iter().find(|x| x.name == l.name).unwrap();
        if let Some(mass) = l.mass.filter(|m| *m > 0.0) {
            assert_eq!(s.inertial.as_ref().unwrap().mass, mass, "{}", l.name);
        }
    }
    for j in &ex.view.joints {
        let s = m.joints.iter().find(|x| x.name == j.name).unwrap();
        assert_eq!(s.limit, j.limit, "{}", j.name);
        if let (Some(e), Some(v)) = (j.effort, j.velocity) {
            assert_eq!((s.effort, s.velocity), (e, v), "{}", j.name);
        }
    }
}

#[test]
fn both_texts_are_deterministic() {
    // two exports of one robot, each written twice: the texts and ZIPs are the same bytes
    let (ex, again) = (arm2(), arm2());
    for f in [Format::Sdf, Format::Mjcf] {
        let a = sim::export(&ex, f).unwrap();
        for b in [sim::export(&ex, f).unwrap(), sim::export(&again, f).unwrap()] {
            assert_eq!(a.text, b.text);
            assert_eq!(a.zip, b.zip);
        }
    }
}

#[test]
fn sdf_refuses_a_planar_joint_and_names_the_fix() {
    let mut ex = arm2();
    let j = &mut ex.view.joints[0];
    j.kind = "planar";
    let name = j.name.clone();
    let e = sim::export(&ex, Format::Sdf).unwrap_err();
    assert_eq!(e.kind(), "Unsupported");
    assert!(e.text().contains(&name));
    assert_eq!(e.fixes(), vec!["mjcf".to_string()]);
    // MuJoCo has it: two slides and a hinge, each with a motor
    let s = sim::export(&ex, Format::Mjcf).unwrap();
    for k in ["x", "y", "turn"] {
        assert!(s.text.contains(&format!("joint=\"{name}_{k}\"")), "{k}");
    }
}
