//! IK on a real robot's URDF view (`ik::chain_of`, `ik::answer`), the desk arm example. This checks:
//! - the chain from the root to a link, and the tool where the view's forward kinematics puts it
//! - a small move from the current pose answered near it, as a drag needs
//! - out of reach, and a full pose
#![cfg(not(target_family = "wasm"))]

use forge_urdf::ik;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn view() -> forge_urdf::UrdfView {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/urdf/desk_arm/desk_arm.urdf.fg");
    let src = std::fs::read_to_string(&p).unwrap();
    let name = forge_urdf::setup::name_of(&p.to_string_lossy(), &src);
    let o = forge_urdf::Options {
        placeholder: true,
        ..Default::default()
    };
    forge_urdf::setup::export(&p, &src, &name, &o, None, &mut |q: &Path| {
        Ok((
            PathBuf::from(q),
            std::fs::read_to_string(q).map_err(|e| e.to_string())?,
        ))
    })
    .unwrap()
    .unwrap()
    .view
}

fn pose(v: &forge_urdf::UrdfView) -> BTreeMap<String, f64> {
    v.joints
        .iter()
        .filter_map(|j| Some((j.name.clone(), *j.position.first()?)))
        .collect()
}

#[test]
fn the_chain_is_the_views_kinematics() {
    let v = view();
    let at = pose(&v);
    let (chain, path) = ik::chain_of(&v, "tool0", [0.0; 3], &at).unwrap();
    let q: Vec<f64> = path
        .iter()
        .map(|&k| at.get(&v.joints[k].name).copied().unwrap_or(0.0))
        .collect();
    let want = v.place(&at)["tool0"];
    let got = chain.tool_at(&q);
    assert!((got.origin - want.origin).length() < 1e-9);
    assert!((got.z().get() - want.z().get()).length() < 1e-12);
}

#[test]
fn a_small_move_is_answered_near_the_pose() {
    let v = view();
    let at = pose(&v);
    let tool = v.place(&at)["tool0"];
    let ask = ik::Ask {
        link: "tool0".into(),
        pos: [tool.origin.x + 10.0, tool.origin.y - 5.0, tool.origin.z + 8.0],
        rpy: None,
        tool: [0.0; 3],
        from: BTreeMap::new(),
    };
    let (json, text) = ik::answer(&v, &ask).unwrap();
    let j = json.to_string();
    assert!(j.contains("\"reachable\":true"), "{text}");
    // every joint within 20 degrees of where it was
    let (chain, path) = ik::chain_of(&v, "tool0", [0.0; 3], &at).unwrap();
    let start: Vec<f64> = path
        .iter()
        .map(|&k| at.get(&v.joints[k].name).copied().unwrap_or(0.0))
        .collect();
    let s = chain.solve(
        &ik::Target {
            pos: forge_math::Point3::new(ask.pos[0], ask.pos[1], ask.pos[2]),
            rot: None,
        },
        &start,
        ik::Tolerance::default(),
    );
    assert!(s.reachable);
    for (a, b) in s.q.iter().zip(&start) {
        assert!((a - b).abs() < 20f64.to_radians(), "{text}");
    }
}

#[test]
fn out_of_reach_and_a_full_pose() {
    let v = view();
    let far = ik::parse(&["tool0", "to", "3000", "0", "0"].map(String::from), Some(&v)).unwrap();
    let (j, _) = ik::answer(&v, &far).unwrap();
    let j = j.to_string();
    assert!(
        j.contains("\"reachable\":false") && j.contains("\"kind\":\"OutOfReach\""),
        "{j}"
    );
    // a pose the arm has: where the tool is at the export pose, with its turn
    let at = pose(&v);
    let t = v.place(&at)["tool0"];
    let (x, y, z) = (t.x().get(), t.y().get(), t.z().get());
    // roll, pitch, yaw of the tool's axes
    let pitch = forge_math::dmath::atan2(-x.z, (x.x * x.x + x.y * x.y).sqrt());
    let roll = forge_math::dmath::atan2(y.z, z.z);
    let yaw = forge_math::dmath::atan2(x.y, x.x);
    let words: Vec<String> = [
        "tool0".to_string(),
        "to".into(),
        t.origin.x.to_string(),
        t.origin.y.to_string(),
        t.origin.z.to_string(),
        "rpy".into(),
        roll.to_degrees().to_string(),
        pitch.to_degrees().to_string(),
        yaw.to_degrees().to_string(),
    ]
    .to_vec();
    let ask = ik::parse(&words, Some(&v)).unwrap();
    let (j, text) = ik::answer(&v, &ask).unwrap();
    assert!(j.to_string().contains("\"reachable\":true"), "{text}");
    // the parse's refusals
    assert!(ik::parse(&["tool0".to_string()], Some(&v)).is_err());
    assert!(ik::parse(&["tool0", "to", "1", "2"].map(String::from), Some(&v)).is_err());
    assert!(
        ik::answer(
            &v,
            &ik::Ask {
                link: "nope".into(),
                ..ask
            }
        )
        .is_err()
    );
}

#[test]
fn the_chain_is_the_views_kinematics_anywhere() {
    let v = view();
    let mut at = pose(&v);
    let (chain, path) = ik::chain_of(&v, "tool0", [0.0; 3], &at).unwrap();
    for (n, &k) in path.iter().enumerate() {
        if chain.joints[n].kind != ik::JointKind::Fixed {
            at.insert(v.joints[k].name.clone(), 0.3 + 0.17 * n as f64);
        }
    }
    let q: Vec<f64> = path
        .iter()
        .map(|&k| at.get(&v.joints[k].name).copied().unwrap_or(0.0))
        .collect();
    let want = v.place(&at)["tool0"];
    let got = chain.tool_at(&q);
    for (n, &k) in path.iter().enumerate() {
        eprintln!(
            "{} {:?} {:?} q {}",
            v.joints[k].name, v.joints[k].kind, chain.joints[n].kind, q[n]
        );
    }
    assert!(
        (got.origin - want.origin).length() < 1e-9,
        "{:?} vs {:?}",
        got.origin,
        want.origin
    );
}
