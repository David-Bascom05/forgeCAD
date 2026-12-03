//! The self-collision sweep of forge-machine's tests/collide.rs (every pair of bodies through the
//! joints that move one against the other: each such joint swept end to end with the others at
//! every combination of their ends), on the machines' collision geometry
//! (forge_machine_lang::collision_trees without meshes: each body's envelope boxes, holding
//! Haas's model grown by its sag, else its real part). Run over every machine forgecad ships a
//! maker's model of. That geometry lies inside the records' primitives, so a pair their sweep
//! proves clear is clear here; each pair it finds meeting (tests/collide.rs HULL_CONTACTS) is
//! checked on it from there along the move, and what meets is exactly REAL_CONTACTS. Where the
//! meshes are downloaded, they meet nowhere the envelopes do not.
use forge_machine::MachineDef;
use forge_machine::collide::{self, Verdict};
use forge_machine::def::MountKind;
use forge_machine::gcode::Control;
use forge_machine::sim::{self, Setup};
use std::collections::BTreeSet;
use std::path::Path;

/// The machines forgecad ships a maker's model of (kernel/forge-machine/data/models/<maker>/<machine>).
fn shipped() -> Vec<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../kernel/forge-machine/data/models");
    let mut out = Vec::new();
    for mk in std::fs::read_dir(root).unwrap() {
        for d in std::fs::read_dir(mk.unwrap().path()).unwrap() {
            out.push(d.unwrap().file_name().to_string_lossy().into_owned());
        }
    }
    out.sort();
    out
}

/// The pairs that meet inside published travel, on the collision geometry (machine, body, body,
/// Hit or Near), at the poses checked: where their primitives (each body's envelope's coarse
/// hull) first meet on a move, and that move's end. None now: the UMC-750's head against its
/// tilted cradle, platter and supports, which met on the old measured parts, is clear on their
/// envelopes there (the record still cites its crash zones unknown: a run there is a possible
/// contact, not checked).
const REAL_CONTACTS: &[(&str, &str, &str, &str)] = &[];

fn rapid(q0: Vec<f64>, q1: Vec<f64>) -> sim::Segment {
    sim::Segment {
        line: 0,
        kind: sim::SegKind::Rapid,
        q0,
        q1,
        path: sim::Path::Line,
        t0: 0.0,
        t_min: 0.0,
        t_stop: 0.0,
        tool: None,
        spindle: None,
    }
}

/// The pieces [a, b] of the line q0 → q1 outside every zone of the record (tests/collide.rs).
fn outside_zones(m: &MachineDef, q0: &[f64], q1: &[f64]) -> Vec<(f64, f64)> {
    let mut inside: Vec<(f64, f64)> = Vec::new();
    for z in &m.zones {
        let (mut lo, mut hi) = (0.0f64, 1.0f64);
        for (k, j) in m.zone_joints(z).into_iter().enumerate() {
            let (a, d) = (q0[j], q1[j] - q0[j]);
            if d == 0.0 {
                if !(z.min[k] < a && a < z.max[k]) {
                    hi = lo;
                }
                continue;
            }
            let (t1, t2) = ((z.min[k] - a) / d, (z.max[k] - a) / d);
            lo = lo.max(t1.min(t2));
            hi = hi.min(t1.max(t2));
        }
        if lo < hi {
            inside.push((lo, hi));
        }
    }
    inside.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::new();
    let mut at = 0.0;
    for (a, b) in inside {
        if a > at {
            out.push((at, a));
        }
        at = at.max(b);
    }
    if at < 1.0 {
        out.push((at, 1.0));
    }
    out
}

/// The sweep of one machine: (machine, body, body, Hit|Near) for each pair that meets, the first
/// contact of each pair, on the envelopes, with the pose where it meets; `first`: only the pairs
/// whose first body (in the record's order) it names.
/// (machine, body, body, Hit or Near).
type Found = (String, String, String, String);

/// Poses a contact of the primitives is checked at on the collision geometry, past the first.
const POSES: usize = 1;
/// Poses a move of the sweep is sampled at, end to end, for where its hulls already meet.
const SAMPLES: usize = 64;

fn sweep(m: &MachineDef, first: Option<&str>) -> Vec<(Found, Vec<Vec<f64>>)> {
    let mut found = Vec::new();
    let home: Vec<f64> = m.joints.iter().map(|j| j.home).collect();
    let chain = |l: &str| m.chain(l).unwrap_or_default();
    for (ai, a) in m.bodies.iter().enumerate() {
        for b in &m.bodies[ai + 1..] {
            if a.link == b.link || a.ignore.contains(&b.name) || b.ignore.contains(&a.name) {
                continue;
            }
            if first.is_some_and(|f| f != a.name) {
                continue;
            }
            // a pair proven apart on the meshes (`apart_meshes`) is its proof's (tests/
            // apart_proofs.rs): not swept here
            if a.apart_meshes.iter().any(|(o, _)| *o == b.name)
                || b.apart_meshes.iter().any(|(o, _)| *o == a.name)
            {
                continue;
            }
            let (ca, cb) = (chain(&a.link), chain(&b.link));
            let mut js: Vec<usize> = ca.iter().filter(|j| !cb.contains(j)).copied().collect();
            js.extend(cb.iter().filter(|j| !ca.contains(j)));
            js.sort();
            let mut segs = Vec::new();
            for (k, &j) in js.iter().enumerate() {
                let others: Vec<usize> = js
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i != k)
                    .map(|(_, x)| *x)
                    .collect();
                for c in 0..(1usize << others.len()) {
                    let mut base = home.clone();
                    for (bit, &o) in others.iter().enumerate() {
                        base[o] = m.joints[o].range.unwrap()[(c >> bit) & 1];
                    }
                    let (mut q0, mut q1) = (base.clone(), base);
                    q0[j] = m.joints[j].range.unwrap()[0];
                    q1[j] = m.joints[j].range.unwrap()[1];
                    for (s, e) in outside_zones(m, &q0, &q1) {
                        let at = |t: f64| q0.iter().zip(&q1).map(|(x, y)| x + t * (y - x)).collect();
                        segs.push(rapid(at(s), at(e)));
                    }
                }
            }
            // the records' primitives (a body's envelope boxes left to the check below)
            let mut d2 = m.clone();
            d2.bodies = [a, b]
                .map(|x| forge_machine::def::Body {
                    solid: None,
                    apart: Vec::new(),
                    apart_meshes: Vec::new(),
                    ..x.clone()
                })
                .to_vec();
            let mount = |k: MountKind| {
                d2.mounts
                    .iter()
                    .find(|x| x.kind == k)
                    .map(|x| x.name.clone())
                    .unwrap()
            };
            let s2 = Setup {
                def: &d2,
                control: Control::mill3(3, 0, false),
                joint_of: Vec::new(),
                tool_mount: mount(MountKind::Tool),
                part_mount: mount(MountKind::Part),
                wcs: Vec::new(),
                tools: Vec::new(),
                h: Vec::new(),
                geo: Vec::new(),
                dogleg: false,
                feed_combined: true,
                start: home.clone(),
                start_tool: None,
                skip_stops: Vec::new(),
                radius: Vec::new(),
            };
            // the pair's hulls proven apart over the whole travel of the joints between them (every
            // combination of their values, more than these moves): nothing meets
            {
                let bodies = collide::machine_bodies(&d2);
                if let [x, y] = &bodies[..]
                    && collide::prove_apart(&d2, x, y, d2.clearance, 5.0, 2.0, 2_000).is_ok()
                {
                    continue;
                }
            }
            // where the hulls already meet at a sampled pose of a move: that pose and the move's
            // end are checked on the real geometry, as from the move check's first contact,
            // without proving the grazing approach to it span by span (minutes for the UMC-750's
            // cradle under its head). A move where no sampled pose meets is checked whole
            let sampled = segs.iter().find_map(|seg| {
                let k = (0..=SAMPLES)
                    .find(|&k| !collide::check_pose(&d2, &seg.at(k as f64 / SAMPLES as f64)).is_empty())?;
                let s = k as f64 / SAMPLES as f64;
                Some(
                    (0..=POSES)
                        .map(|i| seg.at(s + (1.0 - s) * i as f64 / POSES as f64))
                        .collect::<Vec<_>>(),
                )
            });
            if let Some(poses) = sampled {
                found.push((
                    (m.name.clone(), a.name.clone(), b.name.clone(), "Near".to_string()),
                    poses,
                ));
                continue;
            }
            for seg in segs {
                let tl = timeline(seg);
                let rep = collide::check(&s2, &tl, &[]);
                if let Some(c) = rep.contacts.first() {
                    let (v, s) = match &c.verdict {
                        Verdict::Hit { s, .. } => ("Hit", *s),
                        Verdict::Near { s0, s1, .. } => ("Near", 0.5 * (s0 + s1)),
                        Verdict::Clear => continue,
                    };
                    // the poses from where the primitives meet to the move's end
                    let poses = (0..=POSES)
                        .map(|i| tl.segments[0].at(s + (1.0 - s) * i as f64 / POSES as f64))
                        .collect();
                    found.push((
                        (m.name.clone(), a.name.clone(), b.name.clone(), v.to_string()),
                        poses,
                    ));
                    break;
                }
            }
        }
    }
    found
}

/// Bodies `a` and `b` of `m` at joint values q, checked on `trees` (their real parts): Hit, Near
/// (not proven clear) or None (clear).
fn at_pose(m: &MachineDef, trees: &collide::Trees, a: &str, b: &str, q: &[f64]) -> Option<&'static str> {
    // the pair swept here whatever the record keeps apart (`apart` is the per-job check's)
    let mut d2 = m.clone();
    d2.bodies.retain(|x| x.name == a || x.name == b);
    for x in &mut d2.bodies {
        x.apart.clear();
    }
    let mount = |k: MountKind| {
        d2.mounts
            .iter()
            .find(|x| x.kind == k)
            .map(|x| x.name.clone())
            .unwrap()
    };
    let s2 = Setup {
        def: &d2,
        control: Control::mill3(3, 0, false),
        joint_of: Vec::new(),
        tool_mount: mount(MountKind::Tool),
        part_mount: mount(MountKind::Part),
        wcs: Vec::new(),
        tools: Vec::new(),
        h: Vec::new(),
        geo: Vec::new(),
        dogleg: false,
        feed_combined: true,
        start: q.to_vec(),
        start_tool: None,
        skip_stops: Vec::new(),
        radius: Vec::new(),
    };
    let tl = timeline(rapid(q.to_vec(), q.to_vec()));
    collide::check_with(&s2, &tl, &[], trees)
        .contacts
        .first()
        .and_then(|c| match c.verdict {
            Verdict::Hit { .. } => Some("Hit"),
            Verdict::Near { .. } => Some("Near"),
            Verdict::Clear => None,
        })
}

fn timeline(seg: sim::Segment) -> sim::Timeline {
    sim::Timeline {
        segments: vec![seg],
        marks: Vec::new(),
        violations: Vec::new(),
        t_min: 0.0,
        t_stop: 0.0,
        joints: Vec::new(),
        accel_missing: false,
        t_la: 0.0,
        seg_la: Vec::new(),
        t_scurve: 0.0,
        seg_scurve: Vec::new(),
        t_scurve_blend: None,
        after_skip: Vec::new(),
        skip_unmodelled: Vec::new(),
    }
}

/// One machine: its primitives' sweep's contacts checked on its collision geometry along their
/// moves, against REAL_CONTACTS' rows for it.
fn sweep_machine(name: &str, first: Option<&str>) {
    let m = forge_machine::library::builtin_named(name).unwrap();
    // the collision geometry certification takes without the meshes (the same on every
    // computer): each body's envelope boxes, else its real part
    let (trees, how) = forge_machine_lang::collision_trees(&m, &forge_machine_lang::HostMeshes::new());
    for b in m.bodies.iter().filter(|b| b.check) {
        assert!(
            trees.contains_key(&b.name),
            "{name} {}: no collision geometry ({:?})",
            b.name,
            how.get(&b.name)
        );
    }
    // the geometry lies inside the primitives (the envelope boxes in their hull: tools/machines/
    // haas.py; a real part in its envelope: tests/parts.rs), so a pair the primitives' sweep
    // proves clear through travel is clear on it; each pair they find meeting is checked on it
    // from where they meet along the move (sweeping it through a trunnion's whole travel takes
    // minutes)
    let env = sweep(&m, first);
    let mut real = BTreeSet::new();
    let meshes = forge_machine_lang::host_meshes(name);
    let (on_meshes, _) = forge_machine_lang::collision_trees(&m, &meshes);
    // a pair proven apart on the meshes (`apart_meshes`: the envelopes too padded to clear it)
    // is its proof's: tests/apart_proofs.rs proves it again on them
    let on_mesh_proof = |a: &str, b: &str| {
        m.bodies.iter().any(|x| {
            (x.name == a && x.apart_meshes.iter().any(|(o, _)| o == b))
                || (x.name == b && x.apart_meshes.iter().any(|(o, _)| o == a))
        })
    };
    for ((_, a, b, _), poses) in &env {
        if on_mesh_proof(a, b) {
            continue;
        }
        let v = poses.iter().find_map(|q| at_pose(&m, &trees, a, b, q));
        if let Some(v) = v {
            real.insert((name.to_string(), a.clone(), b.clone(), v.to_string()));
        }
        // where the meshes are downloaded, they find nothing the envelopes do not (they lie
        // inside them)
        if !meshes.is_empty() && v.is_none() {
            for q in poses {
                assert_eq!(
                    at_pose(&m, &on_meshes, a, b, q),
                    None,
                    "{name}: {a} vs {b} at {q:?} on the meshes"
                );
            }
        }
    }
    let pinned: BTreeSet<_> = REAL_CONTACTS
        .iter()
        .filter(|(m, a, ..)| *m == name && first.is_none_or(|f| f == *a))
        .map(|(m, a, b, v)| (m.to_string(), a.to_string(), b.to_string(), v.to_string()))
        .collect();
    let new: Vec<_> = real.difference(&pinned).collect();
    let gone: Vec<_> = pinned.difference(&real).collect();
    assert!(
        new.is_empty() && gone.is_empty(),
        "{name}: real contacts changed: new {new:?}; gone {gone:?}"
    );
}

/// The machines swept below: every machine forgecad ships a model of.
const SWEPT: &[&str] = &[
    "haas-dm-1",
    "haas-dm-2",
    "haas-dt-2",
    "haas-mini-mill",
    "haas-tm-1",
    "haas-tm-2",
    "haas-umc-750",
    "haas-vf-1",
    "haas-vf-2",
    "haas-vf-2yt",
    "haas-vf-3",
    "haas-vf-4",
    "haas-vf-5-40",
];

#[test]
fn every_machine_with_a_shipped_model_is_swept() {
    assert_eq!(shipped(), SWEPT.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    for (m, ..) in REAL_CONTACTS {
        assert!(SWEPT.contains(m), "{m}");
    }
}

macro_rules! swept {
    ($($f:ident: $m:literal,)*) => {
        $(
            #[test]
            fn $f() {
                sweep_machine($m, None);
            }
        )*
    };
}

swept! {
    no_self_collision_on_the_real_dm_1: "haas-dm-1",
    no_self_collision_on_the_real_dm_2: "haas-dm-2",
    no_self_collision_on_the_real_dt_2: "haas-dt-2",
    no_self_collision_on_the_real_mini_mill: "haas-mini-mill",
    no_self_collision_on_the_real_tm_1: "haas-tm-1",
    no_self_collision_on_the_real_tm_2: "haas-tm-2",
    no_self_collision_on_the_real_vf_1: "haas-vf-1",
    no_self_collision_on_the_real_vf_2: "haas-vf-2",
    no_self_collision_on_the_real_vf_2yt: "haas-vf-2yt",
    no_self_collision_on_the_real_vf_3: "haas-vf-3",
    no_self_collision_on_the_real_vf_4: "haas-vf-4",
    no_self_collision_on_the_real_vf_5_40: "haas-vf-5-40",
}

// the UMC-750 (five axes, eight bodies: its sweep is the longest) by each pair's first body
macro_rules! swept_umc {
    ($($f:ident: $b:literal,)*) => {
        $(
            #[test]
            fn $f() {
                sweep_machine("haas-umc-750", Some($b));
            }
        )*
    };
}

swept_umc! {
    umc_750_platter_only_its_pinned_contact: "platter",
    umc_750_cradle_only_its_pinned_contact: "cradle",
    umc_750_support_l: "support-l",
    umc_750_support_r: "support-r",
    umc_750_head: "head",
    umc_750_base: "base",
    umc_750_column: "column",
    umc_750_enclosure: "enclosure",
}

/// The UMC-750's bodies, every one a first body above.
#[test]
fn every_umc_750_body_is_swept() {
    let m = forge_machine::library::builtin_named("haas-umc-750").unwrap();
    let names: Vec<&str> = m.bodies.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "platter",
            "cradle",
            "support-l",
            "support-r",
            "head",
            "base",
            "column",
            "enclosure"
        ]
    );
}

#[path = "common/apart.rs"]
mod apart;

/// Every pair a record marks `apart` (not checked per job) is proven apart over the whole travel
/// of the joints between them, and cites how: the fast ones here on the collision geometry
/// certification takes without the meshes (collide::prove_apart); the slow ones and those
/// proven on meshes by tests/apart_proofs.rs (the slow proof job). Marked only where proven.
#[test]
fn every_apart_pair_is_proven_over_its_travel() {
    let mut proven = 0;
    for (m, a, b, on_meshes) in apart::pairs() {
        assert!(
            m.cites.iter().any(|c| c.path == format!("apart.{a}.{b}")),
            "{} {a} and {b}: no cite of how they were proven apart",
            m.name
        );
        if on_meshes || apart::SLOW.contains(&(m.name.as_str(), a.as_str(), b.as_str())) {
            continue;
        }
        let r = apart::prove_on_envelopes(&m, &a, &b);
        assert!(r.is_ok(), "{} {a} and {b}: not proven apart, at {r:?}", m.name);
        proven += 1;
    }
    assert!(proven >= 5, "{proven}");
}

/// A pair proven apart on meshes stands on the shipped ones: the hashes it cites are the shipped
/// index's (true without the meshes: the index is built in), and those of the files where they
/// are downloaded. With another mesh, its proof does not stand: the pair is checked per job.
#[test]
fn a_mesh_proof_stands_on_the_shipped_meshes_and_only_on_them() {
    let m = forge_machine::library::builtin_named("haas-umc-750").unwrap();
    let cradle = m.bodies.iter().find(|b| b.name == "cradle").unwrap();
    assert_eq!(cradle.apart, ["base"]);
    assert_eq!(cradle.apart_meshes.len(), 1);
    let meshes = forge_machine_builder::models::shipped_meshes(&m.name);
    let mut def = m.clone();
    assert!(forge_machine_lang::apart::standing(&mut def, &meshes).is_empty());
    let apart = |d: &forge_machine::MachineDef| d.bodies.iter().map(|b| b.apart.clone()).collect::<Vec<_>>();
    assert_eq!(apart(&def), apart(&m));
    // a mesh changed since (re-shipped, its index's hash with it): the proof no longer stands
    let mut changed = forge_machine_lang::HostMeshes::new();
    changed.insert("base.stl".into(), b"solid other\nendsolid other\n".to_vec());
    let mut def = m.clone();
    let stale = forge_machine_lang::apart::standing(&mut def, &changed);
    assert_eq!(stale, [("cradle".to_string(), "base".to_string())]);
    let c = def.bodies.iter().find(|b| b.name == "cradle").unwrap();
    assert!(c.apart.is_empty() && c.apart_meshes.is_empty());
    assert!(
        !def.bodies
            .iter()
            .any(|b| b.name == "base" && b.apart.iter().any(|x| x == "cradle"))
    );
}

/// The UMC-750's base model is split where the cradle is borne (its left trunnion support, its
/// own body): no body of it ignores the base; each is checked against it per job or proven apart
/// from it (and says how).
#[test]
fn the_umc_750_checks_its_base_against_its_table_and_head() {
    let m = forge_machine::library::builtin_named("haas-umc-750").unwrap();
    for b in &m.bodies {
        if ["cradle", "platter", "head"].contains(&b.name.as_str()) {
            assert!(!b.ignore.iter().any(|x| x == "base"), "{}", b.name);
            assert!(
                !b.apart.iter().any(|x| x == "base")
                    || m.cites.iter().any(|c| c.path == format!("apart.{}.base", b.name)),
                "{}",
                b.name
            );
        }
    }
    let base = m.bodies.iter().find(|b| b.name == "base").unwrap();
    assert!(
        !base
            .ignore
            .iter()
            .any(|x| ["cradle", "platter", "head"].contains(&x.as_str()))
    );
    assert!(
        m.bodies
            .iter()
            .find(|b| b.name == "support-l")
            .is_some_and(|b| !b.envelope.is_empty())
    );
}
