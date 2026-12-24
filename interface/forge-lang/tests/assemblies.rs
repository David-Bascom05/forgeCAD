//! Assembly documents in Forge: the textbook mechanisms, a bolted assembly under one fit rule,
//! conflicts and limits with their typed fixes, ids under edits, `expect .. at`, and the
//! 5,000-instance targets measured through `run`.

use forge_lang::deps::Seen;
use forge_lang::edit::apply;
use forge_lang::error::{Error, Op, ParamKey, Warning};
use forge_lang::{Options, Run};
use forge_math::dmath;
use std::path::{Path, PathBuf};

/// A fresh directory for one test's files.
fn dir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("asm-{name}"));
    let _ = std::fs::create_dir_all(&d);
    d
}

fn write(d: &Path, file: &str, text: &str) {
    std::fs::write(d.join(file), text).expect("write a fixture");
}

/// A bar `len` long, anchors `a` at its start and `b` at its end, z up.
fn link(len: f64) -> String {
    format!(
        "shared ln = {len}
shared w = 8
shared t = 4
sketch plan(on: xy) {{
  outline = rect(corner: (-w / 2, -w / 2), size: (ln + w, w))
  p0 = pt(0, 0)
  p1 = pt(ln, 0)
}}
bar = extrude(plan, t)
a = anchor(plane(at: plan.p0, normal: plan.plane.normal, x: plan.outline[0].dir))
b = anchor(plane(at: plan.p1, normal: plan.plane.normal, x: plan.outline[0].dir))
"
    )
}

/// A ground plate with pivots `o2` at the origin and `o4` at (d, 0), and a track along x.
fn base(d: f64) -> String {
    format!(
        "shared d = {d}
shared w = 20
shared t = 3
sketch plan(on: xy) {{
  outline = rect(corner: (-w, -w - 300), size: (d + w + w, w + w))
  g0 = pt(0, 0)
  g1 = pt(d, 0)
}}
plate = extrude(plan, t)
o2 = anchor(plane(at: plan.g0, normal: plan.plane.normal, x: plan.outline[0].dir))
o4 = anchor(plane(at: plan.g1, normal: plan.plane.normal, x: plan.outline[0].dir))
track = anchor(plane(at: plan.g0, normal: plan.outline[0].dir, x: plan.plane.normal))
"
    )
}

/// A slider block: its pin z up, and its slide along its x.
const BLOCK: &str = "shared s = 6
sketch plan(on: xy) {
  outline = rect(corner: (-s, -s), size: (s + s, s + s))
  o = pt(0, 0)
}
body = extrude(plan, s)
pin = anchor(plane(at: plan.o, normal: plan.plane.normal, x: plan.outline[0].dir))
glide = anchor(plane(at: plan.o, normal: plan.outline[0].dir, x: plan.plane.normal))
";

fn open_four_bar(a: f64, b: f64, c: f64, d: f64, t2: f64) -> (f64, f64) {
    let (s2, c2) = dmath::sin_cos(t2);
    let (px, py) = (a * c2, a * s2);
    let (ex, ey) = (d - px, -py);
    let l = (ex * ex + ey * ey).sqrt();
    let x = (b * b - c * c + l * l) / (2.0 * l);
    let h = (b * b - x * x).max(0.0).sqrt();
    let (ux, uy) = (ex / l, ey / l);
    let (qx, qy) = (px + ux * x - uy * h, py + uy * x + ux * h);
    (dmath::atan2(qy - py, qx - px), dmath::atan2(qy, qx - d))
}

const A: f64 = 40.0;
const B: f64 = 120.0;
const C: f64 = 80.0;
const D: f64 = 100.0;

/// The four-bar as a Forge assembly, written at crank angle `t2` (degrees), driven by `j1.turn`.
fn four_bar_doc(t2: f64) -> String {
    let r = t2.to_radians();
    let (t3, t4) = open_four_bar(A, B, C, D, r);
    let (px, py) = (A * dmath::cos(r), A * dmath::sin(r));
    format!(
        "assembly

param j1.turn = {t2}deg

base = part(\"base.fg\", ground: true)
crank = part(\"crank.fg\", at: pose(rz: {t2}deg))
coupler = part(\"coupler.fg\", at: pose(at: ({px}, {py}, 0), rz: {}deg))
rocker = part(\"rocker.fg\", at: pose(at: ({D}, 0, 0), rz: {}deg))
j1 = revolute(crank.a, base.o2, turn: turn)
j2 = revolute(coupler.a, crank.b)
j3 = revolute(rocker.b, coupler.b)
j4 = revolute(rocker.a, base.o4)
",
        t3.to_degrees(),
        t4.to_degrees()
    )
}

fn mech_dir(name: &str) -> PathBuf {
    let d = dir(name);
    write(&d, "base.fg", &base(D));
    write(&d, "crank.fg", &link(A));
    write(&d, "coupler.fg", &link(B));
    write(&d, "rocker.fg", &link(C));
    write(&d, "rod.fg", &link(100.0));
    write(&d, "block.fg", BLOCK);
    d
}

fn run_in(d: &Path, src: &str) -> Run {
    let opts = Options {
        dir: Some(d.to_path_buf()),
        ..Options::default()
    };
    forge_lang::run(src, opts, Default::default()).0
}

fn errors(r: &Run) -> Vec<String> {
    r.errors
        .iter()
        .map(|e| format!("{} {}", e.kind(), e.text()))
        .collect()
}

fn pose(r: &Run, id: &str) -> forge_math::Frame {
    r.asm
        .as_ref()
        .expect("an assembly")
        .poses
        .iter()
        .find(|p| p.0 == id)
        .expect("an instance")
        .1
}

fn warnings_of(r: &Run, kind: &str) -> usize {
    r.warnings
        .iter()
        .filter(|w| matches!(w, Warning::Asm(n) if n.kind() == kind))
        .count()
}

#[test]
fn a_four_bar_follows_its_drive_param_and_keeps_three_redundant_rows() {
    let d = mech_dir("fourbar");
    let src = four_bar_doc(30.0);
    let r = run_in(&d, &src);
    assert!(r.ok(), "{:?}", errors(&r));
    let a = r.asm.as_ref().unwrap();
    assert_eq!(a.mobility, 0);
    assert_eq!(warnings_of(&r, "Redundant"), 2, "{:?}", r.warnings.len());
    // the drive is a param: SetParam is the motion, and the solve is incremental
    let mut cache = forge_lang::build::Cache::default();
    let opts = Options {
        dir: Some(d.clone()),
        ..Options::default()
    };
    let (_, c) = forge_lang::run(&src, opts.clone(), cache);
    cache = c;
    for t2 in [45.0, 60.0, 90.0, 135.0, 200.0] {
        let text = apply(
            &src,
            &Op::SetParam {
                param: ParamKey {
                    owner: vec![forge_lang::edit::seg("j1")],
                    name: "turn".into(),
                },
                value: forge_lang::error::Literal {
                    value: t2,
                    dim: forge_lang::values::Dim::Angle,
                },
            },
        )
        .unwrap();
        let (r, c) = forge_lang::run(&text, opts.clone(), cache);
        cache = c;
        assert!(r.ok(), "{:?}", errors(&r));
        let a = r.asm.as_ref().unwrap();
        assert!(a.timings.incremental, "a drive edit re-solves in place");
        let (_, t4) = open_four_bar(A, B, C, D, f64::to_radians(t2));
        let x = pose(&r, "rocker").x().get();
        assert!(
            (x.x - dmath::cos(t4)).abs() < 1e-9 && (x.y - dmath::sin(t4)).abs() < 1e-9,
            "{t2}: {x:?}"
        );
    }
}

#[test]
fn textbook_mobility_from_forge() {
    let d = mech_dir("mobility");
    // undriven four-bar: 1
    let free = four_bar_doc(30.0).replace(
        "revolute(crank.a, base.o2, turn: turn)",
        "revolute(crank.a, base.o2)",
    );
    let r = run_in(&d, &free.replace("param j1.turn = 30deg\n", ""));
    assert!(r.ok(), "{:?}", errors(&r));
    assert_eq!(r.asm.as_ref().unwrap().mobility, 1);
    // slider-crank: 1
    let t: f64 = 0.4;
    let (rr, l) = (A, 100.0);
    let (px, py) = (rr * dmath::cos(t), rr * dmath::sin(t));
    let bx = px + (l * l - py * py).sqrt();
    let t3 = dmath::atan2(-py, bx - px).to_degrees();
    let sc = format!(
        "assembly

base = part(\"base.fg\", ground: true)
crank = part(\"crank.fg\", at: pose(rz: {}deg))
rod = part(\"rod.fg\", at: pose(at: ({px}, {py}, 0), rz: {t3}deg))
block = part(\"block.fg\", at: pose(at: ({bx}, 0, 0)))
j1 = revolute(crank.a, base.o2)
j2 = revolute(rod.a, crank.b)
j3 = revolute(block.pin, rod.b)
j4 = slider(block.glide, base.track)
expect mobility = 1
",
        t.to_degrees()
    );
    let r = run_in(&d, &sc);
    assert!(r.ok(), "{:?}", errors(&r));
    assert_eq!(r.asm.as_ref().unwrap().mobility, 1);
    // a gear pair: 1, and its ratio
    let gears = "assembly

shared k = ratio(0.5)
param g.turn = 40deg

base = part(\"base.fg\", ground: true)
w1 = part(\"crank.fg\")
w2 = part(\"crank.fg\", at: pose(at: (100, 0, 0)))
g = revolute(w1.a, base.o2, turn: turn)
h = revolute(w2.a, base.o4)
mesh = gear(g, h, ratio: k)
expect mobility = 0
expect value(h.turn) = -20deg +- 0.000001deg
";
    let r = run_in(&d, gears);
    assert!(r.ok(), "{:?}", errors(&r));
    let free = gears
        .replace(", turn: turn)", ")")
        .replace("param g.turn = 40deg\n", "");
    let free = free.replace(
        "expect mobility = 0\nexpect value(h.turn) = -20deg +- 0.000001deg\n",
        "expect mobility = 1\n",
    );
    let r = run_in(&d, &free);
    assert!(r.ok(), "{:?}", errors(&r));
}

#[test]
fn expect_at_holds_a_param_for_one_check() {
    let d = mech_dir("expectat");
    let (_, t4) = open_four_bar(A, B, C, D, 60f64.to_radians());
    let src = format!(
        "{}expect value(j4.turn) = {}deg +- 0.000001deg at j1.turn = 60deg\nexpect value(j4.turn) = 0deg at j1.turn = 60deg\n",
        four_bar_doc(30.0),
        t4.to_degrees()
    );
    let r = run_in(&d, &src);
    let failed: Vec<&Error> = r.errors.iter().filter(|e| e.kind() == "ExpectFailed").collect();
    assert_eq!(failed.len(), 1, "{:?}", errors(&r));
    // the failing one is the second line
    let line = failed[0].span().unwrap().lines(&src).0;
    assert!(
        src.lines()
            .nth(line - 1)
            .unwrap()
            .starts_with("expect value(j4.turn) = 0deg at")
    );
}

#[test]
fn a_conflicting_pivot_is_named_and_its_fix_removes_it() {
    let d = mech_dir("conflict");
    let src = format!("{}j5 = revolute(crank.b, base.o4)\n", four_bar_doc(30.0));
    let r = run_in(&d, &src);
    let conflicts: Vec<&Error> = r.errors.iter().filter(|e| e.kind() == "Conflict").collect();
    assert_eq!(conflicts.len(), 1, "{:?}", errors(&r));
    let text = conflicts[0].text();
    assert!(
        text.contains("j1 (coincident)") && text.contains("j5 (coincident)"),
        "{text}"
    );
    assert_eq!(conflicts[0].fixes(), vec![Op::DeleteFeature { id: "j5".into() }]);
    let fixed = apply(&src, &conflicts[0].fixes()[0]).unwrap();
    let r = run_in(&d, &fixed);
    assert!(r.ok(), "{:?}", errors(&r));
}

#[test]
fn a_drive_past_its_limit_is_fixed_by_setting_its_param() {
    let d = mech_dir("limit");
    let src = "assembly

param g.turn = 50deg
param g.lo = -30deg
param g.hi = 30deg

base = part(\"base.fg\", ground: true)
w1 = part(\"crank.fg\")
g = revolute(w1.a, base.o2, turn: turn, limit: (lo, hi))
";
    let r = run_in(&d, src);
    let lim: Vec<&Error> = r.errors.iter().filter(|e| e.kind() == "LimitViolated").collect();
    assert_eq!(lim.len(), 1, "{:?}", errors(&r));
    let fix = lim[0].fixes();
    assert_eq!(fix.len(), 1);
    assert!(
        matches!(&fix[0], Op::SetParam { param, value } if param.to_string() == "g.turn" && (value.value - 30.0).abs() < 1e-9)
    );
    let fixed = apply(src, &fix[0]).unwrap();
    assert!(run_in(&d, &fixed).ok());
}

#[test]
fn ids_and_poses_hold_under_edits() {
    let d = mech_dir("ids");
    let src = four_bar_doc(30.0);
    let r0 = run_in(&d, &src);
    assert!(r0.ok());
    let ids0: Vec<String> = r0.feats.iter().map(|f| f.id.clone()).collect();
    // a new part above the joints, and a joint moved: every other id and pose the same bits
    let added = apply(
        &src,
        &Op::AddFeature {
            before: Some("j1".into()),
            text: "spare = part(\"crank.fg\", at: pose(at: (0, 500, 0)))".into(),
        },
    )
    .unwrap();
    let moved = apply(
        &added,
        &Op::MoveFeature {
            id: "j4".into(),
            before: Some("j2".into()),
        },
    )
    .unwrap();
    let r1 = run_in(&d, &moved);
    assert!(r1.ok(), "{:?}", errors(&r1));
    let ids1: Vec<String> = r1.feats.iter().map(|f| f.id.clone()).collect();
    for id in &ids0 {
        assert!(ids1.contains(id), "{id} kept");
    }
    for id in ["base", "crank", "coupler", "rocker"] {
        assert_eq!(pose(&r0, id), pose(&r1, id), "{id}");
    }
}

/// A plate with M6 seats `tap1` and `tap2`, and bolts with 12 or 3 of thread.
/// One directory per test: tests run at once and must not write each other's files.
fn bolted_dir(name: &str) -> PathBuf {
    let d = dir(name);
    write(
        &d,
        "plate.fg",
        "shared L = 60
shared W = 40
shared t = 10
shared m = 6
shared sx = 15
shared sy = 20
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (L, W))
  s1 = pt(sx, sy)
  s2 = pt(L - sx, sy)
}
plate = extrude(plan, t)
tap1 = anchor(plane(at: plan.s1, normal: plan.plane.normal, x: plan.outline[0].dir), kind: internal_thread, size: m, depth: t)
tap2 = anchor(plane(at: plan.s2, normal: plan.plane.normal, x: plan.outline[0].dir), kind: internal_thread, size: m, depth: t)
",
    );
    let bolt = |tl: f64| {
        format!(
            "shared r = 3
shared ln = 20
shared m = 6
shared tl = {tl}
sketch plan(on: xy) {{
  c = circle((0, 0), r)
  o = pt(0, 0)
  ax = line((0, 0), (r, 0), construction: true)
}}
shank = extrude(plan.c, ln)
thd = anchor(plane(at: plan.o, normal: plan.plane.normal, x: plan.ax.dir), kind: external_thread, size: m, depth: tl)
"
        )
    };
    write(&d, "bolt.fg", &bolt(12.0));
    write(&d, "stub.fg", &bolt(3.0));
    d
}

#[test]
fn a_bolted_plate_under_one_fit_rule() {
    let d = bolted_dir("bolted-1");
    let src = "assembly

shared m = 6

base = part(\"plate.fg\", ground: true)
b1 = part(\"bolt.fg\")
b2 = part(\"stub.fg\")
f1 = fastened(b1.thd, base.tap1)
f2 = fastened(b2.thd, base.tap2)
m6 = fit_rule(external_thread, internal_thread, size: m)
expect interferences = 0
";
    let r = run_in(&d, src);
    assert!(r.ok(), "{:?}", errors(&r));
    let a = r.asm.as_ref().unwrap();
    assert_eq!(a.rules, vec![("m6".to_string(), 2)]);
    assert_eq!(a.intended, 2);
    // the stub's 3 of thread are under the shop's one diameter (6)
    assert_eq!(warnings_of(&r, "ShallowEngagement"), 1);
    assert_eq!(warnings_of(&r, "IntendedContact"), 2);
    // without the rule both bolts interfere: warnings, and the fix declares a fit
    let bare = src.replace("m6 = fit_rule(external_thread, internal_thread, size: m)\n", "");
    let r = run_in(&d, &bare);
    assert_eq!(warnings_of(&r, "Interference"), 2);
    let Some(Warning::Asm(n)) = r
        .warnings
        .iter()
        .find(|w| matches!(w, Warning::Asm(n) if n.kind() == "Interference"))
    else {
        panic!("an interference")
    };
    let fixed = apply(&bare, &n.fixes()[0]).unwrap();
    let r = run_in(&d, &fixed);
    assert_eq!(warnings_of(&r, "Interference"), 1, "one declared fit removes one");
    // a kind no part declares is refused
    let unknown = src.replace(
        "fit_rule(external_thread, internal_thread",
        "fit_rule(kind(\"dowel\"), internal_thread",
    );
    let r = run_in(&d, &unknown);
    assert!(
        r.errors.iter().any(|e| e.kind() == "UnknownKind"),
        "{:?}",
        errors(&r)
    );
}

#[test]
fn an_assembly_header_is_optional_and_part_features_build_under_it() {
    let d = mech_dir("wrongdoc");
    let r = run_in(
        &d,
        "assembly\nshared t = 4\nsketch plan(on: xy) {\n  c = circle((0, 0), t)\n}\nx = extrude(plan, t)\n",
    );
    assert!(r.ok(), "{:?}", errors(&r));
    // the header marks an assembly: its own body is the root's, held where it is made
    let a = r.asm.as_ref().expect("declared an assembly");
    assert_eq!(a.bom, vec![("#root".to_string(), 1)]);
    assert!((r.measure.unwrap().volume - 16.0 * std::f64::consts::PI * 4.0).abs() < 1e-6);
    // a joint between names that are nothing is still an error
    let r = run_in(&d, "j = revolute(a, b)\n");
    assert!(!r.ok());
}

/// 230 plates of 20 bolts each under one fit rule, 50 four-bars, a sliding table: through `run`
/// as `fg run` and `fg serve` do it.
#[test]
#[cfg(not(target_family = "wasm"))]
fn five_thousand_instances_through_forge() {
    let d = mech_dir("scale");
    write(
        &d,
        "seats.fg",
        "shared L = 100
shared t = 5
shared m = 6
shared xs = [10, 30, 50, 70, 90, 10, 30, 50, 70, 90, 10, 30, 50, 70, 90, 10, 30, 50, 70, 90]
shared ys = [10, 10, 10, 10, 10, 35, 35, 35, 35, 35, 60, 60, 60, 60, 60, 85, 85, 85, 85, 85]
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (L, L))
  for k in 0..20 {
    s = pt(xs[k], ys[k])
  }
}
plate = extrude(plan, t)
for k in 0..20 {
  seat = anchor(plane(at: plan.s[k], normal: plan.plane.normal, x: plan.outline[0].dir), kind: internal_thread, size: m, depth: t)
}
",
    );
    write(
        &d,
        "m6.fg",
        "shared r = 3
shared ln = 12
shared m = 6
shared tl = 10
sketch plan(on: xy) {
  c = circle((0, 0), r)
  o = pt(0, 0)
  ax = line((0, 0), (r, 0), construction: true)
}
shank = extrude(plan.c, ln)
thd = anchor(plane(at: plan.o, normal: plan.plane.normal, x: plan.ax.dir), kind: external_thread, size: m, depth: tl)
",
    );
    let mut src = String::from(
        "assembly

shared m = 6
shared pitch = 110
param table.along = 0
param j1.turn = 30deg
param j1[7].turn = 30deg

base = part(\"base.fg\", ground: true)
rule = fit_rule(external_thread, internal_thread, size: m)
for r in 0..15 {
  for c in 0..16 {
    plate = part(\"seats.fg\", at: pose(at: (c * pitch, r * pitch + 1000, 0)))
    hold = fastened(plate.a, base.o2)
  }
}
",
    );
    // the plates are anchored by their own frame (a reference to the instance itself) where written
    src = src.replace("hold = fastened(plate.a, base.o2)", "hold = lock(plate, base)");
    let _ = &mut src;
    // the plates are fastened where they are written: lock keeps the written relative pose? no:
    // lock joins frames, so each plate sits on the base frame; place them by a pose anchor instead
    let mut src = String::from(
        "assembly

shared m = 6
shared spacing = 400
param table.along = 0
param j1.turn = 30deg
param j1[7].turn = 30deg

base = part(\"base.fg\", ground: true)
rule = fit_rule(external_thread, internal_thread, size: m)
",
    );
    for r in 0..15 {
        for c in 0..16 {
            if r * 16 + c >= 230 {
                break;
            }
            let k = r * 16 + c;
            src.push_str(&format!(
                "p{k} = part(\"seats.fg\", at: pose(at: ({}, {}, 0)), ground: true)\n",
                c as f64 * 110.0,
                r as f64 * 110.0 + 1000.0
            ));
            src.push_str(&format!(
                "for k in 0..20 {{\n  bolt{k} = part(\"m6.fg\")\n  hold{k} = fastened(bolt{k}.thd, p{k}.seat[k])\n}}\n"
            ));
        }
    }
    // a sliding table: plate p0 on a slider instead of ground
    let src = src.replacen(
        "p0 = part(\"seats.fg\", at: pose(at: (0, 1000, 0)), ground: true)",
        "p0 = part(\"seats.fg\", at: pose(at: (0, 1000, 0)))\ntable = slider(p0, base.track, along: along)",
        1,
    );
    let mut src = src;
    src.push_str("for k in 0..50 {\n");
    let r = 30f64.to_radians();
    let (t3, t4) = open_four_bar(A, B, C, D, r);
    let (px, py) = (A * dmath::cos(r), A * dmath::sin(r));
    src.push_str(&format!(
        "  ground = part(\"base.fg\", at: pose(at: (-1000, k * spacing, 0)), ground: true)
  crank = part(\"crank.fg\", at: pose(at: (-1000, k * spacing, 0), rz: 30deg))
  coupler = part(\"coupler.fg\", at: pose(at: ({px} - 1000, {py} + k * spacing, 0), rz: {}deg))
  rocker = part(\"rocker.fg\", at: pose(at: ({D} - 1000, k * spacing, 0), rz: {}deg))
  j1 = revolute(crank.a, ground.o2, turn: turn)
  j2 = revolute(coupler.a, crank.b)
  j3 = revolute(rocker.b, coupler.b)
  j4 = revolute(rocker.a, ground.o4)
  pin1 = fit(crank, coupler)
  pin2 = fit(coupler, rocker)
}}
",
        t3.to_degrees(),
        t4.to_degrees()
    ));
    let opts = Options {
        dir: Some(d.clone()),
        ..Options::default()
    };
    // cold three times, each from nothing; the best of each time
    let mut cold = std::time::Duration::MAX;
    let (mut anchors, mut solve0, mut overlap0, mut load) = (f64::MAX, f64::MAX, f64::MAX, f64::MAX);
    let mut first = None;
    for _ in 0..3 {
        let t0 = std::time::Instant::now();
        let (run, cache) = forge_lang::run(&src, opts.clone(), Default::default());
        cold = cold.min(t0.elapsed());
        assert!(
            run.ok(),
            "{:?}",
            errors(&run).into_iter().take(3).collect::<Vec<_>>()
        );
        let a = run.asm.as_ref().unwrap();
        anchors = anchors.min(a.timings.anchors_ms);
        solve0 = solve0.min(a.timings.solve_ms);
        overlap0 = overlap0.min(a.timings.overlap_ms);
        load = load.min(a.timings.load_ms);
        first = Some((run, cache));
    }
    let (run, mut cache) = first.unwrap();
    let a = run.asm.as_ref().unwrap();
    let n = a.poses.len();
    assert!(n >= 5000, "{n} instances");
    assert_eq!(a.interferences, 0);
    assert_eq!(a.rules, vec![("rule".to_string(), 4600)]);

    let set = |text: &str, owner: Vec<forge_lang::syntax::Seg>, name: &str, v: f64, dim| {
        apply(
            text,
            &Op::SetParam {
                param: ParamKey {
                    owner,
                    name: name.into(),
                },
                value: forge_lang::error::Literal { value: v, dim },
            },
        )
        .unwrap()
    };
    let j17 = vec![forge_lang::syntax::Seg {
        name: "j1".into(),
        index: vec![forge_lang::syntax::Key::Ix(7)],
    }];
    // one joint edit, three times: j1[7]'s drive
    let (mut recheck, mut edit_total) = (f64::MAX, std::time::Duration::MAX);
    let mut text = src.clone();
    for v in [50.0, 60.0, 70.0] {
        text = set(&src, j17.clone(), "turn", v, forge_lang::values::Dim::Angle);
        let t1 = std::time::Instant::now();
        let (run2, c) = forge_lang::run(&text, opts.clone(), cache);
        edit_total = edit_total.min(t1.elapsed());
        cache = c;
        let a2 = run2.asm.as_ref().unwrap();
        assert!(run2.ok());
        assert!(a2.timings.incremental);
        assert_eq!(a2.stats.partitions_solved, 1, "{:?}", a2.stats);
        assert_eq!(a2.stats.blocks_solved, 1);
        recheck = recheck.min(a2.timings.solve_ms);
    }
    // a drag, three times: the table slides
    let (mut drag_overlap, mut drag_total) = (f64::MAX, std::time::Duration::MAX);
    let mut o = None;
    for x in [1.0, 2.0, 3.0] {
        let dragged = set(
            &text,
            vec![forge_lang::edit::seg("table")],
            "along",
            x,
            forge_lang::values::Dim::Length,
        );
        let t2 = std::time::Instant::now();
        let (run3, c) = forge_lang::run(&dragged, opts.clone(), cache);
        drag_total = drag_total.min(t2.elapsed());
        cache = c;
        let a3 = run3.asm.as_ref().unwrap();
        assert!(
            run3.ok(),
            "{:?}",
            errors(&run3).into_iter().take(3).collect::<Vec<_>>()
        );
        assert!(a3.timings.incremental);
        drag_overlap = drag_overlap.min(a3.timings.overlap_ms);
        o = a3.overlap.clone();
    }
    let o = o.unwrap();
    println!(
        "forge: {n} instances; cold run {cold:?} (load {load:.1} ms, anchors {anchors:.2} ms, solve {solve0:.2} ms, overlap {overlap0:.1} ms); \
         joint edit: run {edit_total:?}, re-check {recheck:.2} ms; drag: run {drag_total:?}, overlap {drag_overlap:.2} ms ({} candidates, {} cached)",
        o.candidates, o.cache_hits
    );
    // the work, not the clock (times are printed above: a loaded machine moves them, so they
    // are no verdict): a drag re-tests only what the moved plate and its bolts can touch, the
    // rest from the cache, and nothing needs the exact boolean
    let cold_o = a.overlap.clone().unwrap();
    println!("overlap work: cold {cold_o:?}; drag {o:?}");
    assert_eq!(cold_o.exact_runs, 0, "{cold_o:?}");
    assert_eq!(o.exact_runs, 0, "{o:?}");
    assert!(
        o.candidates * 100 <= cold_o.candidates,
        "drag {o:?} cold {cold_o:?}"
    );
    assert!(
        o.narrow_tests * 100 <= cold_o.narrow_tests,
        "drag {o:?} cold {cold_o:?}"
    );
    assert!(o.cache_hits > 0, "{o:?}");
    let _ = (anchors, recheck, overlap0, drag_overlap);
}

#[test]
fn a_name_at_is_refused_typed_and_renamed_by_its_fix() {
    let d = mech_dir("reserved");
    let part = "shared at = 5
sketch k(on: xy) {
  o = rect(corner: (0, 0), size: (at, at))
}
f = extrude(k, at)
";
    let r = run_in(&d, part);
    assert_eq!(r.errors.len(), 1);
    let e = &r.errors[0];
    assert_eq!(e.kind(), "ReservedWord");
    assert_eq!(e.span().unwrap().lo, 7);
    let fix = e.fixes();
    assert_eq!(
        fix,
        vec![Op::Rename {
            from: "at".into(),
            to: "at_1".into()
        }]
    );
    let fixed = apply(part, &fix[0]).unwrap();
    assert!(fixed.contains("size: (at_1, at_1)"));
    assert!(run_in(&d, &fixed).ok());
    // in an assembly, `at:` arguments and an expect's clause stay keywords
    let asm = "assembly

shared at = 30deg

base = part(\"base.fg\", ground: true)
w1 = part(\"crank.fg\", at: pose(rz: 10deg))
g = revolute(w1.a, base.o2, turn: at)
expect value(g.turn) = 45deg at at = 45deg
";
    let r = run_in(&d, asm);
    assert_eq!(r.errors[0].kind(), "ReservedWord");
    let fixed = apply(asm, &r.errors[0].fixes()[0]).unwrap();
    assert!(
        fixed.contains("part(\"crank.fg\", at: pose") && fixed.contains("at at_1 = 45deg"),
        "{fixed}"
    );
    let r = run_in(&d, &fixed);
    assert!(r.ok(), "{:?}", errors(&r));
}

/// Files an assembly names are found as media files are: from the document's directory, a real
/// `.fg` file of at most 64 MB under the session's root. Every way out is refused alike.
#[test]
#[cfg(unix)]
fn an_assembly_reads_nothing_outside_its_root() {
    let top = dir("security");
    let root = top.join("root");
    let _ = std::fs::create_dir_all(&root);
    write(&root, "base.fg", &base(D));
    write(&root, "crank.fg", &link(A));
    write(&top, "outside.fg", &link(A));
    write(&root, "notes.txt", &link(A));
    let _ = std::fs::remove_file(root.join("link.fg"));
    std::os::unix::fs::symlink(top.join("outside.fg"), root.join("link.fg")).unwrap();
    let big = std::fs::File::create(root.join("big.fg")).unwrap();
    big.set_len((64 << 20) + 1).unwrap();
    let opts = Options {
        dir: Some(root.clone()),
        root: Some(root.clone()),
        ..Options::default()
    };
    let outside = top.join("outside.fg").to_string_lossy().to_string();
    for file in [
        outside.as_str(),
        "../outside.fg",
        "link.fg",
        "notes.txt",
        "big.fg",
        "nowhere.fg",
    ] {
        for call in ["part", "subassembly"] {
            let src = format!("assembly\n\nbase = part(\"base.fg\", ground: true)\nx = {call}(\"{file}\")\n");
            let r = forge_lang::run(&src, opts.clone(), Default::default()).0;
            let texts: Vec<String> = r.errors.iter().map(|e| e.text()).collect();
            // outside the root: refused as such, whether or not it is there; inside: no Forge
            // file it reads, or nothing there
            let said = if [outside.as_str(), "../outside.fg", "link.fg"].contains(&file) {
                format!("{file} is outside the session's root, not read")
            } else if file == "nowhere.fg" {
                format!("{file}: no such file")
            } else {
                format!(
                    "{file} is not a Forge file this reads (a plain .fg of text that parses, at most 64 MB)"
                )
            };
            assert_eq!(texts, vec![said], "{call}({file})");
            assert!(r.errors.iter().all(|e| e.kind() == "PartFile"));
        }
    }
    // the same parts inside the root are read
    let ok = "assembly\n\nbase = part(\"base.fg\", ground: true)\nx = part(\"crank.fg\")\n";
    let r = forge_lang::run(ok, opts, Default::default()).0;
    assert!(r.ok(), "{:?}", errors(&r));
}

/// The root reaches the parts an assembly loads: a part under it cannot import a STEP file or
/// read a font outside it, refused with the same typed Missing as any file not found.
#[test]
fn a_part_loaded_by_an_assembly_reads_nothing_outside_the_root() {
    let top = dir("security-nested");
    let root = top.join("root");
    let sub = root.join("sub");
    let _ = std::fs::create_dir_all(&sub);
    // real files outside: a STEP block and a font, which a part with no root reads cleanly
    let block = forge_ops::extrude(
        &forge_ops::Profile {
            plane: forge_math::Frame::WORLD,
            loops: vec![forge_ops::Profile::rectangle(
                forge_math::Point2::new(0.0, 0.0),
                10.0,
                10.0,
                1,
            )],
        },
        10.0,
        1,
    )
    .unwrap();
    let step = forge_step::export(&block, &forge_step::Options::default())
        .unwrap()
        .text;
    write(&top, "outside.step", &step);
    std::fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../forge-render/fonts/PublicSans-Regular.ttf"
        ),
        top.join("outside.ttf"),
    )
    .unwrap();
    write(&root, "base.fg", &base(D));
    write(
        &sub,
        "marked.fg",
        "shared t = 4
shared size = 5
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (t * 10, t * 5))
  o = pt(t, t)
}
body = extrude(plan, t)
other = import(\"../../outside.step\")
mark = text(\"A\", font: \"../../outside.ttf\", size: size, depth: t, on: body.end, at: plan.o)
",
    );
    let part_src = std::fs::read_to_string(sub.join("marked.fg")).unwrap();
    let file_errors = |root: Option<PathBuf>| -> Vec<String> {
        let opts = Options {
            dir: Some(sub.clone()),
            root,
            ..Options::default()
        };
        forge_lang::run(&part_src, opts, Default::default())
            .0
            .errors
            .iter()
            .filter(|e| e.kind() == "File")
            .map(|e| e.text())
            .collect()
    };
    // under the root: both refused, as outside it
    assert_eq!(
        file_errors(Some(root.clone())),
        vec![
            "../../outside.step: outside the session's root, not read".to_string(),
            "../../outside.ttf: outside the session's root, not read".to_string(),
        ]
    );
    // with no root both are read: the fence is what refuses
    assert_eq!(file_errors(None), Vec::<String>::new());
    // through an assembly under the root, the part's own reads are fenced the same way
    let opts = Options {
        dir: Some(root.clone()),
        root: Some(root.clone()),
        ..Options::default()
    };
    let src = "assembly\n\nbase = part(\"base.fg\", ground: true)\nm = part(\"sub/marked.fg\")\n";
    let r = forge_lang::run(src, opts.clone(), Default::default()).0;
    let texts: Vec<String> = r.errors.iter().map(|e| e.text()).collect();
    assert_eq!(
        texts,
        vec!["sub/marked.fg: 2 errors, the first File".to_string()],
        "{texts:?}"
    );
    // and the same assembly with no root loads the part cleanly
    let open = Options { root: None, ..opts };
    let r = forge_lang::run(src, open, Default::default()).0;
    assert!(r.ok(), "{:?}", errors(&r));
}

#[test]
fn expects_measure_anchors_and_role_names_and_none_is_skipped() {
    let d = mech_dir("expect-anchors");
    let (_, t4) = open_four_bar(A, B, C, D, 30f64.to_radians());
    let (bx, by) = (D + C * dmath::cos(t4), C * dmath::sin(t4));
    let src = format!(
        "{}expect x(rocker.a) = {D} +- 0.000001
expect y(rocker.b) = {by} +- 0.000001
expect x(rocker.b) = {bx} +- 0.000001
expect distance(crank.b, coupler.a) = 0 +- 0.000001
expect z(crank.bar.end) = 4 +- 0.000001
expect distance(base.o2, base.o4) = {D} +- 0.000001
expect x(rocker.nothing) = 0
expect x(42) = 0
expect value(rocker) = 0
expect x() = 0
expect x(rocker.a)
",
        four_bar_doc(30.0)
    );
    let r = run_in(&d, &src);
    let a = r.asm.as_ref().expect("an assembly");
    // every expect is listed: six measured and passing, four that cannot be measured, one with
    // no limit (measured and listed)
    assert_eq!(a.expects.len(), 11, "{:?}", a.expects);
    for e in &a.expects[..6] {
        assert!(e.ok && e.measured.is_some(), "{e:?}");
    }
    for e in &a.expects[6..10] {
        assert!(!e.ok && e.measured.is_none(), "{e:?}");
    }
    assert!(a.expects[10].ok && (a.expects[10].measured.unwrap() - D).abs() < 1e-9);
    // each one that cannot be measured is a typed error on its own line
    let unevaluable: Vec<(usize, String)> = r
        .errors
        .iter()
        .filter(|e| e.kind() == "ExpectUnevaluable")
        .map(|e| (e.span().unwrap().lines(&src).0, e.text()))
        .collect();
    assert_eq!(unevaluable.len(), 4, "{:?}", errors(&r));
    assert!(
        unevaluable[0].1.contains("rocker.nothing is not a reference"),
        "{unevaluable:?}"
    );
    assert!(unevaluable[1].1.contains("not an instance or a reference"));
    assert!(unevaluable[2].1.contains("takes a joint value"));
    assert!(unevaluable[3].1.contains("argument 1 is missing"));
    // and the JSON lists every expect with its value and verdict
    let json = forge_lang::report::json(&r, &src);
    let listed = json.get("assembly").and_then(|x| x.get("expects")).unwrap();
    let forge_agent::json::Json::Arr(items) = listed else {
        panic!("a list")
    };
    assert_eq!(items.len(), 11);
    assert_eq!(items[0].get("ok"), Some(&forge_agent::json::Json::Bool(true)));
    assert_eq!(items[6].get("measured"), Some(&forge_agent::json::Json::Null));
}

#[test]
fn every_threaded_fit_reports_its_engagement_and_full_means_full() {
    let d = bolted_dir("bolted-2");
    let src = "assembly

shared m = 6

base = part(\"plate.fg\", ground: true)
b1 = part(\"bolt.fg\")
b2 = part(\"stub.fg\")
f1 = fastened(b1.thd, base.tap1)
f2 = fastened(b2.thd, base.tap2)
m6 = fit_rule(external_thread, internal_thread, size: m)
";
    let r = run_in(&d, src);
    let e: Vec<(String, f64, Option<f64>, bool)> = r
        .asm
        .as_ref()
        .unwrap()
        .engagements
        .iter()
        .map(|x| (x.a.clone() + "/" + &x.b, x.engaged, x.min, x.short))
        .collect();
    // the bolt engages the whole 10 of the seat; the stub its 3, short of the shop's 6
    assert_eq!(
        e,
        vec![
            ("b1/base".to_string(), 10.0, Some(6.0), false),
            ("b2/base".to_string(), 3.0, Some(6.0), true)
        ]
    );
    // full: the screw must fill the seat's whole thread (10)
    let full = src.replace("size: m)", "size: m, min_engagement: full)");
    let r = run_in(&d, &full);
    let e: Vec<(f64, Option<f64>, bool)> = r
        .asm
        .as_ref()
        .unwrap()
        .engagements
        .iter()
        .map(|x| (x.engaged, x.min, x.short))
        .collect();
    assert_eq!(e, vec![(10.0, Some(10.0), false), (3.0, Some(10.0), true)]);
    assert_eq!(warnings_of(&r, "ShallowEngagement"), 1);
    let json = forge_lang::report::json(&r, &full);
    let forge_agent::json::Json::Arr(listed) = json
        .get("assembly")
        .and_then(|x| x.get("engagements"))
        .unwrap()
        .clone()
    else {
        panic!("a list")
    };
    assert_eq!(listed.len(), 2);
}

#[test]
fn linked_component_variants_measure_their_own_exact_overlap() {
    let d = dir("linked-component-overlap");
    write(
        &d,
        "lib.fg",
        r#"component block(h: 2) {
  sketch profile(on: xy) {
    outline = rect(corner: (0, 0), size: (10, 8))
  }
  solid = extrude(profile, h)
}
"#,
    );
    // Each pair overlaps 7 × 7 mm in XY; the two heights are 2 and 5 mm.
    // The fits leave the two requested measurements to run in authored order.
    let src = r#"lib = use("lib.fg")
a = part(lib.block(h: 2), ground: true)
b = part(lib.block(h: 2), ground: true, at: (3, 1, 0))
c = part(lib.block(h: 5), ground: true, at: (100, 0, 0))
d = part(lib.block(h: 5), ground: true, at: (103, 1, 0))
fit_ab = fit(a, b)
fit_cd = fit(c, d)
expect interference(a, b) = 98 +- 0.000001
expect interference(c, d) = 245 +- 0.000001
"#;
    let run = run_in(&d, src);
    assert!(run.ok(), "{:?}", errors(&run));
    let asm = run.asm.expect("a solved assembly");
    assert_eq!(asm.expects.len(), 2);
    assert!(asm.expects.iter().all(|e| e.ok), "{:?}", asm.expects);
}

#[test]
fn clearance_and_interference_measure_subassemblies_and_fitted_pairs() {
    let d = mech_dir("sub-measure");
    write(
        &d,
        "one_block.fg",
        "assembly\n\nblk = part(\"block.fg\", ground: true)\n",
    );
    write(&d, "nothing.fg", "assembly\n");
    // blocks are 12 x 12 x 6 about their origins: 30 apart, 18 clear; 6 apart, 6 x 12 x 6 shared
    let src = "assembly

shared gap = 30
shared lap = 6

a = part(\"block.fg\", ground: true)
s = subassembly(\"one_block.fg\", at: pose(at: (gap, 0, 0)))
b = part(\"block.fg\", ground: true, at: pose(at: (lap, 0, 0)))
f = fit(a, b)
e = subassembly(\"nothing.fg\")
expect clearance(s, a) = 18 +- 0.000001
expect clearance(s.blk, a) = 18 +- 0.000001
expect interference(a, b) = 432 +- 0.000001
expect interference(s, a) = 0
expect interferences = 0
expect clearance(e, a) = 0
";
    let r = run_in(&d, src);
    let a = r.asm.as_ref().unwrap();
    let got: Vec<(Option<f64>, bool)> = a.expects.iter().map(|e| (e.measured, e.ok)).collect();
    assert_eq!(got[..5].iter().filter(|x| x.1).count(), 5, "{:?}", a.expects);
    // a subassembly with nothing in it has no solid: typed, not infinite and passing
    assert_eq!(got[5], (None, false));
    let errs: Vec<String> = r.errors.iter().map(|e| e.text()).collect();
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(errs[0].contains("e has no solid to measure"), "{errs:?}");
}

#[test]
fn a_loop_index_divides_into_rows_and_columns() {
    let d = mech_dir("divmod");
    let src = "shared xs = [10, 30, 50]
shared ys = [10, 40]
shared w = 80
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (w, w))
  for k in 0..6 {
    s = pt(xs[mod(k, 3)], ys[div(k, 3)])
  }
}
body = extrude(plan, w)
";
    let r = run_in(&d, src);
    assert!(r.ok(), "{:?}", errors(&r));
    for bad in ["div(k, 0)", "div(k, w)"] {
        let r = run_in(&d, &src.replace("div(k, 3)", bad));
        assert!(!r.ok(), "{bad}");
        assert!(
            r.errors
                .iter()
                .all(|e| matches!(e.kind(), "BadValue" | "WrongDim")),
            "{:?}",
            errors(&r)
        );
    }
}

/// `expect .. at` lines that set the same params share one run: ten lines over two param sets
/// make two runs, not ten, and each line still reads its own value.
#[test]
fn expects_at_one_param_set_share_one_run() {
    let d = mech_dir("expectat-sets");
    let mut src = four_bar_doc(30.0);
    for t2 in [60.0f64, 90.0] {
        let (_, t4) = open_four_bar(A, B, C, D, t2.to_radians());
        for k in 0..5 {
            // five checks per set, each with its own tolerance so the lines differ
            src += &format!(
                "expect value(j4.turn) = {}deg +- 0.00000{}deg at j1.turn = {t2}deg\n",
                t4.to_degrees(),
                k + 1
            );
        }
    }
    let r = run_in(&d, &src);
    assert!(r.ok(), "{:?}", errors(&r));
    let a = r.asm.as_ref().expect("an assembly");
    assert_eq!(a.timings.at_runs, 2);
    // a wrong value under a shared set still fails on its own line
    let bad = format!("{src}expect value(j4.turn) = 0deg at j1.turn = 60deg\n");
    let r = run_in(&d, &bad);
    let failed: Vec<&Error> = r.errors.iter().filter(|e| e.kind() == "ExpectFailed").collect();
    assert_eq!(failed.len(), 1, "{:?}", errors(&r));
    assert_eq!(r.asm.as_ref().expect("an assembly").timings.at_runs, 2);
}

/// An `at` value (and the limit) may come from a loop's variable: each instance is its own
/// param set.
#[test]
fn an_expect_at_reads_a_loop_variable() {
    let d = mech_dir("expectat-loop");
    let src = format!(
        "{}for a in [45deg, 60deg, 90deg] {{\n  expect value(j1.turn) = a +- 0.000001deg at j1.turn = a\n}}\n",
        four_bar_doc(30.0)
    );
    let r = run_in(&d, &src);
    assert!(r.ok(), "{:?}", errors(&r));
    let a = r.asm.as_ref().expect("an assembly");
    assert_eq!(a.timings.at_runs, 3);
    // the same value twice is one set
    let src = format!(
        "{}for a in [60deg, 60deg] {{\n  expect value(j1.turn) = a +- 0.000001deg at j1.turn = a\n}}\n",
        four_bar_doc(30.0)
    );
    let r = run_in(&d, &src);
    assert!(r.ok(), "{:?}", errors(&r));
    assert_eq!(r.asm.as_ref().expect("an assembly").timings.at_runs, 1);
}

/// A sheet part with an unfold is placed folded; `body:` still picks the flat.
#[test]
fn an_assembly_places_a_sheet_part_folded() {
    let d = dir("folded");
    let part = "shared t = 2
shared r = 2
shared k = ratio(0.4)
param plan.L = 40
param plan.W = 30
param up.h = 30
param flat.gap = 80
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (L, W))
}
base = sheet(plan, t: t, r: r, bend: kfactor(k))
up = flange(base.edge(plan.outline[1]), height: h, measure: \"inner\")
flat = unfold(base, on: offset(base.bottom, gap))
";
    write(&d, "l.fg", part);
    let alone = run_in(&d, part);
    assert!(alone.ok(), "{:?}", errors(&alone));
    let vol = |b: &forge_topo::Body| forge_topo::mass::mass(b).expect("mass").volume;
    let folded = vol(alone.sheets[0].folded.as_ref().expect("folded"));
    let flat = vol(alone.sheets[0].unfolds[0].1.as_ref().expect("flat"));
    let placed = |doc: &str| -> f64 {
        let opts = Options {
            dir: Some(d.clone()),
            render: true,
            ..Options::default()
        };
        let r = forge_lang::run(doc, opts, Default::default()).0;
        assert!(r.ok(), "{:?}", errors(&r));
        let a = r.asm.expect("an assembly");
        assert_eq!(a.draw.len(), 1);
        vol(&a.draw[0].0)
    };
    let v = placed("assembly\n\nl = part(\"l.fg\", ground: true)\n");
    assert!((v - folded).abs() < 1e-6 * folded, "{v} vs folded {folded}");
    let v = placed("assembly\n\nl = part(\"l.fg\", body: \"flat\", ground: true)\n");
    assert!((v - flat).abs() < 1e-6 * flat, "{v} vs flat {flat}");
}

/// A param an `expect .. at` reads (its value) or sets (its param) is used: no UnusedParam,
/// in a loop too.
#[test]
fn params_of_expect_at_lines_are_used() {
    let d = mech_dir("at-used");
    let src = format!(
        "{}shared slow = 45deg\nshared fast = 90deg\nexpect value(j1.turn) = 45deg +- 0.000001deg at j1.turn = slow\nexpect value(j1.turn) = 90deg +- 0.000001deg at j1.turn = fast\n",
        four_bar_doc(30.0)
    );
    let opts = Options {
        dir: Some(d.clone()),
        build: false,
        ..Options::default()
    };
    let r = forge_lang::run(&src, opts, Default::default()).0;
    let unused: Vec<String> = r
        .warnings
        .iter()
        .filter_map(|w| match w {
            Warning::UnusedParam { param, .. } => Some(param.to_string()),
            _ => None,
        })
        .collect();
    assert!(unused.is_empty(), "{unused:?}");
}

/// The assembly warnings of a kind, as text.
fn asm_warnings(r: &Run, kind: &str) -> Vec<String> {
    r.warnings
        .iter()
        .filter(|w| matches!(w, Warning::Asm(n) if n.kind() == kind))
        .map(|w| format!("{w:?}"))
        .collect()
}

/// A subassembly's fits and fit rules hold where it is used: its overlapping pair is an intended
/// contact named under the use, and its rule covers only pairs inside it.
#[test]
fn a_subassemblys_fits_hold_where_it_is_used() {
    let d = mech_dir("subfits");
    for (file, decl, by) in [
        (
            "sub_rule.fg",
            "press = fit_rule(\"block.fg\", \"rod.fg\")",
            "s.press",
        ),
        ("sub_fit.fg", "f = fit(a, b)", "s.f"),
    ] {
        write(
            &d,
            file,
            &format!(
                "assembly\n\na = part(\"block.fg\", ground: true)\nb = part(\"rod.fg\", ground: true)\n{decl}\n"
            ),
        );
        let parent = format!(
            "assembly\n\ns = subassembly(\"{file}\", ground: true)\nc = part(\"block.fg\", at: pose(at: (0, 500, 0)), ground: true)\nd = part(\"rod.fg\", at: pose(at: (0, 500, 0)), ground: true)\n"
        );
        let r = run_in(&d, &parent);
        let a = r.asm.as_ref().expect("an assembly");
        // the parent's own block and rod still overlap; the subassembly's do not count
        assert_eq!(
            a.interferences,
            1,
            "{file}: {:?}",
            asm_warnings(&r, "Interference")
        );
        let intended = asm_warnings(&r, "IntendedContact");
        assert!(intended.iter().any(|w| w.contains(by)), "{file}: {intended:?}");
    }
}

/// An `at` that drives a joint past its limit is a typed warning on the expect line: the solve
/// held the joint at the limit, so the check measured there.
#[test]
fn an_expect_at_past_a_joint_limit_is_named() {
    let d = mech_dir("at-limit");
    let doc = four_bar_doc(30.0).replace(
        "j1 = revolute(crank.a, base.o2, turn: turn)",
        "j1 = revolute(crank.a, base.o2, turn: turn, limit: (0deg, 80deg))",
    );
    assert!(doc.contains("limit: (0deg, 80deg)"));
    let src = format!("{doc}expect value(j1.turn) = 80deg +- 0.000001deg at j1.turn = 120deg\n");
    let r = run_in(&d, &src);
    let past = asm_warnings(&r, "AtPastLimit");
    assert_eq!(past.len(), 1, "{:?} {:?}", errors(&r), r.warnings.len());
    assert!(past[0].contains("j1"), "{}", past[0]);
    // within the limit, nothing
    let src = format!("{doc}expect value(j1.turn) = 60deg +- 0.000001deg at j1.turn = 60deg\n");
    let r = run_in(&d, &src);
    assert!(asm_warnings(&r, "AtPastLimit").is_empty());
    assert!(r.ok(), "{:?}", errors(&r));
}

/// An `at` on a param the document does not have (a subassembly's drive is its own file's) is
/// a typed error naming the param, not a silent "not measured".
#[test]
fn an_expect_at_on_an_unknown_param_is_named() {
    let d = mech_dir("at-unknown");
    let src = format!(
        "{}expect value(j1.turn) = 30deg at swivel_turn = 90deg\n",
        four_bar_doc(30.0)
    );
    let r = run_in(&d, &src);
    let e: Vec<&Error> = r
        .errors
        .iter()
        .filter(|e| e.kind() == "ExpectUnevaluable")
        .collect();
    assert_eq!(e.len(), 1, "{:?}", errors(&r));
    assert!(e[0].text().contains("no param swivel_turn"), "{}", e[0].text());
}

/// What a browser lists: every occurrence in the order the documents make them, and every
/// relationship with what it ties, through a subassembly, by the paths the occurrences have.
#[test]
fn the_structure_lists_occurrences_and_what_each_relationship_ties() {
    use forge_lang::asm::LinkFamily;
    let d = mech_dir("structure");
    write(
        &d,
        "arm.fg",
        "assembly\n\nhub = part(\"rod.fg\", ground: true)\ntip = part(\"crank.fg\")\nj = revolute(tip.a, hub.b)\n",
    );
    let src = "assembly

base = part(\"base.fg\", ground: true)
arm = subassembly(\"arm.fg\")
mount = fastened(arm.hub.a, base.o2)
f = fit(base, arm)
";
    let r = run_in(&d, src);
    assert!(r.ok(), "{:?}", errors(&r));
    let a = r.asm.as_ref().expect("an assembly");
    let insts: Vec<(&str, bool, bool)> = a
        .insts
        .iter()
        .map(|i| (i.path.as_str(), i.sub, i.ground))
        .collect();
    assert_eq!(
        insts,
        [
            ("base", false, true),
            ("arm", true, false),
            ("arm.hub", false, true),
            ("arm.tip", false, false)
        ]
    );
    let links: Vec<(&str, &str, LinkFamily, &str, &str, &str)> = a
        .links
        .iter()
        .map(|l| {
            (
                l.owner.as_str(),
                l.id.as_str(),
                l.family,
                l.kind.as_str(),
                l.a.0.as_str(),
                l.b.0.as_str(),
            )
        })
        .collect();
    assert_eq!(
        links,
        [
            ("arm", "j", LinkFamily::Joint, "revolute", "arm.tip", "arm.hub"),
            ("", "mount", LinkFamily::Joint, "fastened", "arm.hub", "base"),
            ("", "f", LinkFamily::Fit, "fit", "base", "arm"),
        ]
    );
    // an end's anchor is what's left on the part it reaches
    assert_eq!(a.links[1].a.1, "a");
}

/// A pin 20 long, radius 5, on z from the origin.
const PIN: &str = "shared r = 5
shared h = 20
sketch s(on: xy) {
  c = circle((0, 0), r)
}
pin = extrude(s, h)
";

fn near(a: forge_math::Point3, b: (f64, f64, f64)) -> bool {
    (a.x - b.0).abs() < 1e-6 && (a.y - b.1).abs() < 1e-6 && (a.z - b.2).abs() < 1e-6
}

#[test]
fn face_and_edge_centres_are_what_a_pick_snaps_to() {
    let text = format!(
        "{PIN}top = anchor(pin.end.center)
half = anchor(pin.side(s.c).center)
rim = anchor(plane(at: edges(between: (pin.end, pin.side(s.c))).center, normal: pin.end.normal))
"
    );
    let got = forge_lang::asm::part_anchors(&text, None);
    let at = |n: &str| got.iter().find(|a| a.0 == n).expect(n).1;
    assert!(near(at("top").origin, (0.0, 0.0, 20.0)), "{:?}", at("top"));
    assert!((at("top").z().get().z - 1.0).abs() < 1e-9);
    assert!(near(at("half").origin, (0.0, 0.0, 10.0)), "{:?}", at("half"));
    assert!(near(at("rim").origin, (0.0, 0.0, 20.0)), "{:?}", at("rim"));
    // a plate's top: the rectangle's centroid, not its sketch's origin
    let plate = forge_lang::asm::part_anchors(&format!("{}c = anchor(plate.end.center)\n", base(D)), None);
    let c = plate.iter().find(|a| a.0 == "c").unwrap().1;
    assert!(near(c.origin, (50.0, -300.0, 3.0)), "{c:?}");
}

#[test]
fn a_call_on_an_instance_is_the_parts_own_expression() {
    let d = mech_dir("picked");
    write(&d, "pin.fg", PIN);
    // what the app writes for picks with no declared anchor: face centres, a rim's centre
    let src = "assembly

base = part(\"base.fg\", ground: true)
peg = part(\"pin.fg\", at: pose(at: (0, 0, 40)))
j = fastened(peg.pin.start.center, base.plate.end.center, flip: true)
";
    let r = run_in(&d, src);
    assert!(r.ok(), "{:?}", errors(&r));
    let p = pose(&r, "peg");
    assert!(
        near(p.point_to_world(forge_math::Point3::ORIGIN), (50.0, -300.0, 3.0)),
        "{p:?}"
    );
    assert!((p.z().get().z - 1.0).abs() < 1e-9, "{p:?}");
    let src2 = src.replace(
        "peg.pin.start.center",
        "peg.plane(at: edges(between: (pin.start, pin.side(s.c))).center, normal: pin.start.normal)",
    );
    let r = run_in(&d, &src2);
    assert!(r.ok(), "{:?}", errors(&r));
    assert!(near(pose(&r, "peg").origin, (50.0, -300.0, 3.0)));
    // a call naming nothing in the part is a broken anchor, named by its text
    let r = run_in(
        &d,
        &src.replace(
            "pin.start.center",
            "plane(at: nothing.center, normal: pin.end.normal)",
        ),
    );
    assert!(
        errors(&r).iter().any(|e| e.starts_with("BrokenAnchor")),
        "{:?}",
        errors(&r)
    );
}

#[test]
fn a_suppressed_joint_is_listed_and_not_solved() {
    let d = mech_dir("suppressed");
    let src = format!("{}j5 = revolute(crank.b, base.o4)\n", four_bar_doc(30.0));
    let r = run_in(&d, &src);
    assert!(errors(&r).iter().any(|e| e.starts_with("Conflict")));
    let off = apply(
        &src,
        &Op::SetArg {
            id: "j5".into(),
            arg: "suppressed".into(),
            text: "true".into(),
        },
    )
    .unwrap();
    assert!(
        off.contains("j5 = revolute(crank.b, base.o4, suppressed: true)"),
        "{off}"
    );
    let r = run_in(&d, &off);
    assert!(r.ok(), "{:?}", errors(&r));
    let links = &r.asm.as_ref().unwrap().links;
    assert!(links.iter().any(|l| l.id == "j5" && l.suppressed));
    assert!(links.iter().any(|l| l.id == "j1" && !l.suppressed));
}

#[test]
fn several_ops_are_one_checked_edit() {
    let src = "assembly\n\nbase = part(\"base.fg\", ground: true)\n";
    let ops = [
        Op::AddFeature {
            before: None,
            text: "arm = part(\"crank.fg\")".into(),
        },
        Op::AddFeature {
            before: None,
            text: "j = revolute(arm.a, base.o2)".into(),
        },
    ];
    let text = forge_lang::edit::apply_all_checked(src, &ops).unwrap();
    assert!(
        text.ends_with("arm = part(\"crank.fg\")\nj = revolute(arm.a, base.o2)\n"),
        "{text}"
    );
    // one bad op refuses the lot
    let bad = [
        ops[0].clone(),
        Op::AddFeature {
            before: None,
            text: "j = revolute(nope.a, base.o2)".into(),
        },
    ];
    assert!(forge_lang::edit::apply_all_checked(src, &bad).is_err());
}

#[test]
fn a_statement_is_replaced_in_its_place_with_its_params() {
    let src = "assembly\n\nbase = part(\"base.fg\", ground: true)\narm = part(\"crank.fg\")\n# the pivot\nparam j.turn = 30deg\nj = revolute(arm.a, base.o2, turn: turn)\n\n# after it\nrod = part(\"rod.fg\")\n";
    let op = Op::ReplaceFeature {
        id: "j".into(),
        text: "param j.lo = 0deg\nparam j.hi = 90deg\nj = cylindrical(arm.a, base.o2, turn_limit: (lo, hi))"
            .into(),
    };
    let out = apply(src, &op).unwrap();
    assert_eq!(
        out,
        "assembly\n\nbase = part(\"base.fg\", ground: true)\narm = part(\"crank.fg\")\n# the pivot\nparam j.lo = 0deg\nparam j.hi = 90deg\nj = cylindrical(arm.a, base.o2, turn_limit: (lo, hi))\n\n# after it\nrod = part(\"rod.fg\")\n"
    );
    let back = Op::from_json(&op.json()).unwrap();
    assert_eq!(back, op);
    assert!(
        apply(
            src,
            &Op::ReplaceFeature {
                id: "nope".into(),
                text: "x = 1".into()
            }
        )
        .is_err()
    );
}

#[test]
fn each_in_file_component_call_is_named_as_it_names_itself() {
    let src = "shared t = 3
component lid(w: 40) {
  sketch s(on: xy) {
    o = rect(center: (0, 0), size: (w, w))
  }
  plate = extrude(s, t)
}
component box(w: 40) {
  sketch s(on: xy) {
    o = rect(center: (0, 0), size: (w, w))
  }
  base = extrude(s, 20)
  l1 = part(lid(w: w), at: (0, 0, 20))
  ground(base)
  j = fastened(l1.plate.start, base.end, flip: true)
}
b1 = part(box, ground: true)
b2 = part(box(w: 60), at: (200, 0, 0), ground: true)
";
    let opts = Options {
        comp_anchors: true,
        render: true,
        ..Options::default()
    };
    let run = forge_lang::run(src, opts, Default::default()).0;
    let asm = run.asm.as_ref().expect("an assembly");
    // base.end is a local body reference. The reported world frame must follow the solved
    // subassembly pose just like the named reference on the mating lid.
    for (owner, expected_x) in [("b1", 0.), ("b2", 200.)] {
        let i = asm
            .links
            .iter()
            .position(|l| l.owner == owner && l.id == "j")
            .unwrap();
        let [Some(lid), Some(base)] = asm.link_at[i] else {
            panic!("missing frames for {owner}.j");
        };
        assert!(lid.origin.distance(base.origin) < 1e-8);
        assert!((base.origin.x - expected_x).abs() < 1e-8 && (base.origin.z - 20.).abs() < 1e-8);
    }
    let files: Vec<&str> = run.comp_anchors.iter().map(|c| c.0.as_str()).collect();
    // every occurrence of a call is found, under its own file, its faces named by its own anchors
    for (path, file, _) in &asm.occurrences {
        let found = run.comp_anchors.iter().find(|c| c.0 == *file).or_else(|| {
            let parent = file.rsplit_once('/')?.0;
            run.comp_anchors.iter().find(|c| c.0 == parent)
        });
        let (_, a) = found.unwrap_or_else(|| panic!("{path} ({file}) not in {files:?}"));
        let words: Vec<&String> = a.faces.values().collect();
        let want = if path.ends_with("l1") { "plate." } else { "base." };
        assert!(words.iter().any(|w| w.starts_with(want)), "{path}: {words:?}");
    }
    assert!(!Options::default().comp_anchors && run.anchors.is_none());
}

#[test]
fn a_part_files_anchors_come_from_its_load_and_never_from_outside_the_root() {
    let d = dir("occ-anchors");
    let inner = d.join("inner");
    std::fs::create_dir_all(&inner).unwrap();
    let plate = "sketch s(on: xy) {\n  o = rect(center: (0, 0), size: (40, 40))\n}\np = extrude(s, 5)\n";
    write(&inner, "plate.fg", plate);
    write(&d, "outside.fg", plate);
    let opts = || Options {
        dir: Some(inner.clone()),
        root: Some(inner.clone()),
        comp_anchors: true,
        render: true,
        ..Options::default()
    };
    // the part inside: named face by face as it names itself
    let inside = "assembly\na = part(\"plate.fg\", ground: true)\n";
    let run = forge_lang::run(inside, opts(), Default::default()).0;
    let asm = run.asm.as_ref().expect("an assembly");
    let named = asm.occ_anchors[0].as_ref().expect("its anchors");
    assert!(named.faces.values().any(|w| w.starts_with("p.")), "{named:?}");
    // one outside the root: refused, never read, never named
    let src = format!("{inside}b = part(\"../outside.fg\", at: (100, 0, 0), ground: true)\n");
    let watch = forge_lang::deps::watch();
    let run = forge_lang::run(&src, opts(), Default::default()).0;
    let read = watch.done();
    let outside = d.join("outside.fg").canonicalize().unwrap();
    assert!(
        !read.0.iter().any(|(p, s)| {
            p.canonicalize().ok().as_ref() == Some(&outside) && !matches!(s, Seen::Absent | Seen::There)
        }),
        "{read:?}"
    );
    if let Some(asm) = &run.asm {
        assert!(
            asm.occurrences
                .iter()
                .zip(&asm.occ_anchors)
                .all(|(o, a)| o.0 != "b" || a.is_none())
        );
    }
    assert!(!errors(&run).is_empty());
}

#[test]
fn grounded_root_edits_reuse_only_the_same_validated_parts_and_subassemblies() {
    let d = dir("grounded-root-revisions");
    write(&d, "width.fg", "shared width = 8\n");
    write(&d, "offset.fg", "shared x = 3\n");
    write(
        &d,
        "plate.fg",
        "dims = use(\"width.fg\")\nsketch s(on: xy) {\n o = rect(corner: (0, 0), size: (dims.width, 5))\n}\np = extrude(s, 2)\n",
    );
    write(
        &d,
        "kit.fg",
        "assembly\ndims = use(\"offset.fg\")\nplate = part(\"plate.fg\", ground: true, at: (dims.x, 0, 0))\n",
    );
    let source = |x, angle| {
        format!(
            "assembly\nbase = part(\"plate.fg\", ground: true)\nkit = subassembly(\"kit.fg\", ground: true, at: pose(at: ({x}, 1, 0), rz: {angle}deg))\n"
        )
    };
    let opts = Options {
        dir: Some(d.clone()),
        render: true,
        ..Options::default()
    };
    let mut cache = Default::default();
    let mut step = |text: &str, updated: bool| {
        let (actual, next) = forge_lang::run(text, opts.clone(), std::mem::take(&mut cache));
        cache = next;
        let (fresh, _) = forge_lang::run(text, opts.clone(), Default::default());
        assert_eq!(errors(&actual), errors(&fresh));
        let a = actual.asm.expect("retained solved assembly");
        let b = fresh.asm.expect("fresh solved assembly");
        assert_eq!(a.timings.ground_pose_update, updated);
        assert_eq!(a.timings.incremental, updated);
        assert_eq!(a.poses, b.poses);
        assert_eq!(a.occurrences, b.occurrences);
        assert_eq!(a.occ_part, b.occ_part);
        assert_eq!(a.parts, b.parts);
        assert_eq!(a.part_idents, b.part_idents);
        assert_eq!(a.interferences, b.interferences);
        a
    };

    let away = source(36, 90);
    let close = source(0, 0);
    assert_eq!(step(&away, false).interferences, 0);
    for _ in 0..3 {
        assert_eq!(step(&close, true).interferences, 1);
        assert_eq!(step(&away, true).interferences, 0);
    }
    // The authored subassembly text is unchanged; its used offset moved a
    // leaf while the outer placement also changed.
    write(&d, "offset.fg", "shared x = 21\n");
    assert_eq!(step(&close, false).interferences, 0);
    let before = step(&away, true);
    // Same filenames and part program, but the evaluated body and checker
    // input have changed. Coincident source names alone cannot prove reuse.
    write(&d, "width.fg", "shared width = 29\n");
    let after = step(&close, false);
    assert_ne!(before.part_idents, after.part_idents);
    assert_eq!(after.interferences, 1);
    assert_eq!(step(&away, true).interferences, 0);
}

#[test]
fn grounded_root_signed_zero_orientation_matches_the_fresh_frame_bits() {
    let d = dir("grounded-signed-zero");
    write(&d, "plate.fg", &link(12.));
    let opts = Options {
        dir: Some(d),
        ..Options::default()
    };
    let mut cache = Default::default();
    for (i, zero) in ["0", "-0", "0", "-0"].iter().enumerate() {
        let src = format!("assembly\np = part(\"plate.fg\", ground: true, at: pose(z: ({zero}, 0, 1)))\n");
        let (actual, next) = forge_lang::run(&src, opts.clone(), cache);
        cache = next;
        let (fresh, _) = forge_lang::run(&src, opts.clone(), Default::default());
        let actual = actual.asm.unwrap();
        assert_eq!(actual.timings.ground_pose_update, i > 0);
        for ((_, _, a), (_, _, b)) in actual.occurrences.iter().zip(&fresh.asm.unwrap().occurrences) {
            for (v, w) in [a.x(), a.y(), a.z()].into_iter().zip([b.x(), b.y(), b.z()]) {
                let (v, w) = (v.get(), w.get());
                assert_eq!(
                    [v.x, v.y, v.z].map(f64::to_bits),
                    [w.x, w.y, w.z].map(f64::to_bits)
                );
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn grounded_root_rechecks_an_imported_parts_step_alias() {
    use std::os::unix::fs::symlink;
    let d = dir("grounded-step-binding");
    for (name, length) in [("short.step", 8.), ("long.step", 32.)] {
        let body = run_in(&d, &link(length)).body.unwrap();
        let exported = forge_step::export(&body, &forge_step::Options::default()).unwrap();
        write(&d, name, &exported.text);
    }
    let alias = d.join("stock.step");
    let rebind = |name: &str| {
        let _ = std::fs::remove_file(&alias);
        symlink(name, &alias).unwrap();
    };
    rebind("short.step");
    write(&d, "part.fg", "blank_part = import(\"stock.step\")\n");
    let source = |x| format!("assembly\na = part(\"part.fg\", ground: true, at: ({x},0,0))\n");
    let opts = Options {
        dir: Some(d.clone()),
        root: Some(d.canonicalize().unwrap()),
        render: true,
        ..Options::default()
    };
    let watch = forge_lang::deps::watch();
    let (first, cache) = forge_lang::run(&source(2), opts.clone(), Default::default());
    assert!(first.ok(), "{:?}", errors(&first));
    let seen = watch.done();
    assert!(seen.current());
    rebind("long.step");
    assert!(!seen.current());
    let (changed, cache) = forge_lang::run(&source(3), opts.clone(), cache);
    let fresh = forge_lang::run(&source(3), opts.clone(), Default::default())
        .0
        .asm
        .unwrap();
    let changed = changed.asm.unwrap();
    assert!(!changed.timings.incremental);
    assert_ne!(changed.parts, first.asm.unwrap().parts);
    assert_eq!(changed.parts, fresh.parts);
    assert_eq!(changed.part_idents, fresh.part_idents);
    assert_eq!(changed.occurrences, fresh.occurrences);
    let moved = forge_lang::run(&source(8), opts, cache).0.asm.unwrap();
    assert!(moved.timings.ground_pose_update);
}

#[test]
fn grounded_root_does_not_reuse_an_inline_childs_changed_signed_zero_frame() {
    let d = dir("grounded-inline-signed-zero");
    write(&d, "plate.fg", &link(12.));
    let opts = Options {
        dir: Some(d),
        ..Options::default()
    };
    let doc = |zero| {
        format!(
            "component kit() {{\n leaf = part(\"plate.fg\", ground: true, at: pose(z: ({zero}, 0, 1)))\n}}\nroot = part(kit, ground: true)\n"
        )
    };
    let (old, cache) = forge_lang::run(&doc("0"), opts.clone(), Default::default());
    assert!(old.ok(), "{:?}", errors(&old));
    let (actual, _) = forge_lang::run(&doc("-0"), opts.clone(), cache);
    let (fresh, _) = forge_lang::run(&doc("-0"), opts, Default::default());
    assert!(actual.ok(), "{:?}", errors(&actual));
    let actual = actual.asm.unwrap();
    assert!(!actual.timings.incremental);
    assert_eq!(actual.occurrences, fresh.asm.unwrap().occurrences);
}

#[cfg(unix)]
#[test]
fn grounded_root_rechecks_each_nested_file_binding_even_when_the_set_of_parts_is_unchanged() {
    let d = dir("grounded-child-file-map");
    write(&d, "a.fg", &link(8.));
    write(&d, "b.fg", &link(21.));
    let put_aliases = |targets: [&str; 2]| {
        for (alias, target) in ["left.fg", "right.fg"].into_iter().zip(targets) {
            let alias = d.join(alias);
            let _ = std::fs::remove_file(&alias);
            std::os::unix::fs::symlink(target, alias).unwrap();
        }
    };
    put_aliases(["a.fg", "b.fg"]);
    write(
        &d,
        "kit.fg",
        "assembly\nl = part(\"left.fg\", ground: true)\nr = part(\"right.fg\", ground: true, at: (0,50,0))\n",
    );
    let opts = Options {
        dir: Some(d.clone()),
        ..Options::default()
    };
    let source = |x| format!("assembly\nkit = subassembly(\"kit.fg\", ground: true, at: ({x},0,0))\n");
    let (initial, cache) = forge_lang::run(&source(0), opts.clone(), Default::default());
    assert!(initial.ok(), "{:?}", errors(&initial));
    let (warm, cache) = forge_lang::run(&source(1), opts.clone(), cache);
    assert!(warm.asm.unwrap().timings.ground_pose_update);
    put_aliases(["b.fg", "a.fg"]);
    let changed = forge_lang::run(&source(2), opts.clone(), cache).0.asm.unwrap();
    let fresh = forge_lang::run(&source(2), opts, Default::default())
        .0
        .asm
        .unwrap();
    assert!(!changed.timings.incremental);
    assert_eq!(changed.occurrences, fresh.occurrences);
    assert_eq!(
        changed.occurrences.iter().find(|o| o.0 == "kit.l").unwrap().1,
        "b.fg"
    );
}

/// A 10 mm block, `w` its length along x, and `sub.fg`: the block `gap` along x.
fn with_dir(name: &str) -> PathBuf {
    let d = dir(name);
    write(
        &d,
        "block.fg",
        "shared w = 10\nsketch a(on: xy) {\n  o = rect(corner: (0, 0), size: (w, 10))\n  c = pt(w, 0)\n}\nb = extrude(a, 10)\nend = anchor(plane(at: a.c, normal: a.plane.normal, x: a.o[0].dir))\n",
    );
    write(
        &d,
        "sub.fg",
        "assembly\nshared gap = 0\np = part(\"block.fg\", at: (gap, 0, 0), ground: true)\n",
    );
    d
}

fn clashes(r: &Run) -> Vec<(String, String, i64)> {
    let mut out: Vec<_> = r
        .warnings
        .iter()
        .filter_map(|w| match w {
            Warning::Asm(n) => match &n.issue {
                forge_lang::asm::Issue::Interference { a, b, volume, .. } => {
                    let (a, b) = (a.min(b), a.max(b));
                    Some((a.clone(), b.clone(), volume.map_or(-1, |v| v.round() as i64)))
                }
                _ => None,
            },
            _ => None,
        })
        .collect();
    out.sort();
    out
}

fn problem(r: &Run) -> Option<(String, forge_lang::asm::FileProblem)> {
    r.errors.iter().find_map(|e| match e {
        Error::Asm(n) => match &n.issue {
            forge_lang::asm::Issue::PartFile { file, problem } => Some((file.clone(), problem.clone())),
            _ => None,
        },
        _ => None,
    })
}

fn bom(r: &Run) -> Vec<(String, usize)> {
    r.asm.as_ref().expect("an assembly").bom.clone()
}

#[test]
fn a_subassembly_placed_with_params_is_expanded_checked_and_counted() {
    let d = with_dir("sub-with");
    let r = run_in(
        &d,
        "assembly\na = subassembly(\"sub.fg\", with: {gap: 0}, ground: true)\nb = subassembly(\"sub.fg\", with: {gap: 5}, ground: true)\nc = subassembly(\"sub.fg\", with: {gap: 5}, at: (100, 0, 0), ground: true)\n",
    );
    assert!(r.ok(), "{:?}", errors(&r));
    assert_eq!(clashes(&r), [("a.p".into(), "b.p".into(), 500)]);
    assert_eq!(bom(&r), [("block.fg".to_string(), 3)]);
    let a = r.asm.as_ref().unwrap();
    let x = |p: &str| {
        a.occurrences
            .iter()
            .find(|o| o.0 == p)
            .expect("placed")
            .2
            .origin
            .x
    };
    assert_eq!((x("a.p"), x("b.p"), x("c.p")), (0.0, 5.0, 105.0));
    assert!(a.insts.iter().any(|i| i.path == "b.p" && !i.sub));
}

#[test]
fn with_params_reach_every_level_and_references_go_through() {
    let d = with_dir("sub-with-deep");
    // the middle level passes its own param on, to a subassembly and to a part
    write(
        &d,
        "mid.fg",
        "assembly\nshared g = 0\nshared long = 10\ns = subassembly(\"sub.fg\", with: {gap: g}, at: (0, 0, 50), ground: true)\nq = part(\"block.fg\", with: {w: long}, ground: true)\n",
    );
    let r = run_in(
        &d,
        "assembly\nm = subassembly(\"mid.fg\", with: {g: 30, long: 20}, ground: true)\nn = subassembly(\"mid.fg\", at: (0, 200, 0), ground: true)\nz = part(\"block.fg\", at: (15, 0, 0), ground: true)\ne = part(\"block.fg\")\nj = fastened(e.end, m.q.end)\n",
    );
    assert!(r.ok(), "{:?}", errors(&r));
    let a = r.asm.as_ref().unwrap();
    let x = |p: &str| {
        a.occurrences
            .iter()
            .find(|o| o.0 == p)
            .expect("placed")
            .2
            .origin
            .x
    };
    assert_eq!((x("m.s.p"), x("n.s.p")), (30.0, 0.0));
    // q is 20 long in m: z from 15 cuts it by 5, and e's end meets q's
    assert!(
        clashes(&r).contains(&("m.q".into(), "z".into(), 500)),
        "{:?}",
        clashes(&r)
    );
    assert!((pose(&r, "e").origin.x - 10.0).abs() < 1e-9);
    assert_eq!(
        bom(&r),
        [
            ("block.fg".to_string(), 4),
            ("block.fg|with:w=10".to_string(), 1),
            ("block.fg|with:w=20".to_string(), 1)
        ]
    );
}

#[test]
fn a_component_of_this_file_places_a_part_with_its_params() {
    let d = with_dir("comp-with");
    let r = run_in(
        &d,
        "assembly\ncomponent frame(d: 3) {\n  p = part(\"block.fg\", with: {w: 20}, ground: true)\n  q = part(\"block.fg\", at: (15, 0, 0), ground: true)\n}\na = part(frame, ground: true)\n",
    );
    assert!(r.ok(), "{:?}", errors(&r));
    assert_eq!(clashes(&r), [("a.p".into(), "a.q".into(), 500)]);
}

#[test]
fn a_subassembly_of_its_own_components_takes_params_for_each_occurrence() {
    let d = with_dir("own-with");
    write(
        &d,
        "own.fg",
        "assembly\nshared h = 10\ncomponent peg(k: 1) {\n  sketch s(on: xy) {\n    o = rect(corner: (0, 0), size: (10, 10))\n  }\n  b = extrude(s, h)\n}\np = part(peg, ground: true)\n",
    );
    let r = run_in(
        &d,
        "assembly\na = subassembly(\"own.fg\", with: {h: 20}, ground: true)\nb = subassembly(\"own.fg\", with: {h: 30}, ground: true, at: (100, 0, 0))\nc = part(\"block.fg\", at: (0, 0, 15), ground: true)\ne = part(\"block.fg\", at: (100, 0, 25), ground: true)\n",
    );
    assert!(r.ok(), "{:?}", errors(&r));
    assert_eq!(
        clashes(&r),
        [("a.p".into(), "c".into(), 500), ("b.p".into(), "e".into(), 500)]
    );
}

#[test]
fn a_subassembly_that_cannot_be_expanded_is_a_typed_error() {
    use forge_lang::asm::FileProblem;
    let d = with_dir("sub-with-refused");
    let part = run_in(
        &d,
        "assembly\na = part(\"block.fg\", with: {zz: 1}, ground: true)\n",
    );
    let sub = run_in(
        &d,
        "assembly\na = subassembly(\"sub.fg\", with: {zz: 1}, ground: true)\n",
    );
    let no_param = FileProblem::NoParam { param: "zz".into() };
    assert_eq!(
        problem(&part),
        Some(("block.fg|with:zz=1".into(), no_param.clone()))
    );
    assert_eq!(problem(&sub), Some(("sub.fg|with:zz=1".into(), no_param)));
    // a part file is still told apart
    let r = run_in(
        &d,
        "assembly\na = subassembly(\"block.fg\", with: {w: 1}, ground: true)\n",
    );
    assert_eq!(problem(&r).unwrap().1, FileProblem::WrongKind { assembly: false });
    // a file that places itself, its params new each time
    write(
        &d,
        "rec.fg",
        "assembly\nshared n = 1\np = part(\"block.fg\", ground: true)\na = subassembly(\"rec.fg\", with: {n: n + 1}, ground: true)\n",
    );
    let r = run_in(
        &d,
        "assembly\nr = subassembly(\"rec.fg\", with: {n: 5}, ground: true)\n",
    );
    assert_eq!(problem(&r).unwrap().1, FileProblem::Cyclic);
    // a used file's component that places others, either way of placing it
    write(
        &d,
        "lib.fg",
        "component frame(d: 3) {\n  p = part(\"block.fg\", at: (d, 0, 0), ground: true)\n}\np = part(\"block.fg\", ground: true)\n",
    );
    for call in ["part", "subassembly"] {
        let r = run_in(
            &d,
            &format!("assembly\nt = use(\"lib.fg\")\na = {call}(t.frame(d: 3), ground: true)\n"),
        );
        assert_eq!(
            problem(&r).unwrap().1,
            FileProblem::ComponentPlaces { name: "frame".into() },
            "{call}: {:?}",
            errors(&r)
        );
    }
}

#[test]
fn a_kept_run_and_a_step_export_follow_a_subassemblys_params() {
    let d = with_dir("sub-with-kept");
    let text = |gap: f64| {
        format!(
            "assembly\nshared g = {gap}\na = subassembly(\"sub.fg\", with: {{gap: 0}}, ground: true)\nb = subassembly(\"sub.fg\", with: {{gap: g}}, ground: true)\n"
        )
    };
    let opts = || Options {
        dir: Some(d.clone()),
        step: Some("top".into()),
        ..Options::default()
    };
    let (r, cache) = forge_lang::run(&text(5.0), opts(), Default::default());
    assert_eq!(clashes(&r), [("a.p".into(), "b.p".into(), 500)]);
    let step = r
        .asm
        .as_ref()
        .unwrap()
        .step
        .clone()
        .unwrap()
        .expect("a STEP file");
    // the two subassemblies in the top document, the block in each
    assert_eq!(step.matches("NEXT_ASSEMBLY_USAGE_OCCURRENCE(").count(), 4);
    let (r, _) = forge_lang::run(&text(8.0), opts(), cache);
    assert_eq!(clashes(&r), [("a.p".into(), "b.p".into(), 200)]);
}

fn fuel(r: &Run) -> Vec<usize> {
    r.errors
        .iter()
        .filter_map(|e| match e {
            Error::Fuel { budget, .. } => Some(*budget),
            _ => None,
        })
        .collect()
}

#[test]
fn a_file_placed_again_through_a_used_component_ends_typed() {
    let d = with_dir("mixed-cycle");
    write(
        &d,
        "rec.fg",
        "assembly\nshared n = 1\nt = use(\"lib.fg\")\na = part(t.frame(d: n + 1), ground: true)\n",
    );
    write(
        &d,
        "lib.fg",
        "component frame(d: 1) {\n  s = subassembly(\"rec.fg\", with: {n: d + 1}, ground: true)\n}\n",
    );
    for src in [
        "assembly\nr = subassembly(\"rec.fg\", with: {n: 5}, ground: true)\n",
        "assembly\nr = subassembly(\"rec.fg\", ground: true)\n",
        "assembly\nt = use(\"lib.fg\")\na = part(t.frame(d: 3), ground: true)\n",
    ] {
        let r = run_in(&d, src);
        assert_eq!(
            problem(&r).map(|p| p.1),
            Some(forge_lang::asm::FileProblem::ComponentPlaces { name: "frame".into() }),
            "{:?}",
            errors(&r)
        );
    }
}

#[test]
fn nested_params_that_fan_out_run_out_of_fuel() {
    let d = with_dir("fan-out");
    write(
        &d,
        "f12.fg",
        "assembly\nshared n = 1\np = part(\"block.fg\", ground: true)\n",
    );
    for k in 0..12 {
        write(
            &d,
            &format!("f{k}.fg"),
            &format!(
                "assembly\nshared n = 1\na = subassembly(\"f{0}.fg\", with: {{n: n * 2}}, ground: true)\nb = subassembly(\"f{0}.fg\", with: {{n: n * 2 + 1}}, ground: true)\n",
                k + 1
            ),
        );
    }
    // seen by this document's own evaluation
    let r = run_in(
        &d,
        "assembly\na = subassembly(\"f0.fg\", with: {n: 1}, ground: true)\n",
    );
    assert!(
        fuel(&r).contains(&forge_lang::eval::TOTAL_COMPONENTS),
        "{:?}",
        errors(&r)
    );
    // only by the loader's of the file placed as it is, which stops there
    let r = run_in(&d, "assembly\na = subassembly(\"f0.fg\", ground: true)\n");
    let p: Vec<_> = r.errors.iter().filter(|e| e.kind() == "PartFile").collect();
    assert_eq!((p.len(), r.errors.len()), (1, 1), "{:?}", errors(&r));
    assert!(
        matches!(
            problem(&r).unwrap().1,
            forge_lang::asm::FileProblem::Errors { first: "Fuel", .. }
        ),
        "{:?}",
        errors(&r)
    );
}

#[test]
fn files_placed_too_deep_inside_one_another_are_refused() {
    let d = with_dir("too-deep");
    write(
        &d,
        "g20.fg",
        "assembly\nshared n = 1\np = part(\"block.fg\", ground: true)\n",
    );
    for k in 0..20 {
        write(
            &d,
            &format!("g{k}.fg"),
            &format!(
                "assembly\nshared n = 1\na = subassembly(\"g{}.fg\", with: {{n: n + 1}}, ground: true)\n",
                k + 1
            ),
        );
    }
    let r = run_in(
        &d,
        "assembly\na = subassembly(\"g0.fg\", with: {n: 1}, ground: true)\n",
    );
    assert_eq!(fuel(&r), [forge_lang::asm::DEPTH], "{:?}", errors(&r));
    // sixteen files deep is not
    let r = run_in(
        &d,
        "assembly\na = subassembly(\"g5.fg\", with: {n: 1}, ground: true)\n",
    );
    assert!(r.ok(), "{:?}", errors(&r));
    assert_eq!(bom(&r), [("block.fg".to_string(), 1)]);
}

#[test]
fn a_component_that_uses_its_own_file_to_place_itself_ends_typed() {
    let d = with_dir("self-use");
    // a component's body may `use`, which no chain of used files sees
    write(
        &d,
        "lib.fg",
        "component a(d: 1) {\n  me = use(\"lib.fg\")\n  p = part(me.a(d: d + 1), ground: true)\n}\n",
    );
    write(
        &d,
        "one.fg",
        "component a(d: 1) {\n  o = use(\"two.fg\")\n  p = part(o.b(d: d + 1), ground: true)\n}\n",
    );
    write(
        &d,
        "two.fg",
        "component b(d: 1) {\n  o = use(\"one.fg\")\n  p = part(o.a(d: d + 1), ground: true)\n}\n",
    );
    for file in ["lib.fg", "one.fg"] {
        let r = run_in(
            &d,
            &format!("assembly\nt = use(\"{file}\")\nx = part(t.a(d: 3), ground: true)\n"),
        );
        assert_eq!(
            problem(&r).map(|p| p.1),
            Some(forge_lang::asm::FileProblem::ComponentPlaces { name: "a".into() }),
            "{file}: {:?}",
            errors(&r)
        );
    }
}

/// An assembly making `n` times 65 535 function calls.
fn busy(n: usize) -> String {
    let mut s = String::from(
        "assembly\nshared z = 0\nfn g(k) {\n  return 0 if k == 0 else g(k - 1) + g(k - 1)\n}\np = part(\"block.fg\", ground: true)\n",
    );
    for k in 0..n {
        s.push_str(&format!("v{k} = g(15)\n"));
    }
    s
}

#[test]
fn a_runs_budget_spent_inside_a_subassembly_stops_it() {
    let d = with_dir("busy");
    write(&d, "busy.fg", &busy(17));
    write(&d, "busy2.fg", &busy(17));
    // in this document's own evaluation, whose nested errors are dropped
    let r = run_in(
        &d,
        "assembly\na = subassembly(\"busy.fg\", with: {z: 1}, ground: true)\nb = subassembly(\"sub.fg\", ground: true)\n",
    );
    assert!(
        fuel(&r).contains(&forge_lang::eval::TOTAL_CALLS),
        "{:?}",
        errors(&r)
    );
    // in a load of its own: said once, and the next file is not loaded
    let r = run_in(
        &d,
        "assembly\na = subassembly(\"busy.fg\", ground: true)\nb = subassembly(\"busy2.fg\", ground: true)\n",
    );
    assert_eq!(r.errors.len(), 1, "{:?}", errors(&r));
    assert!(matches!(
        problem(&r).unwrap().1,
        forge_lang::asm::FileProblem::Errors { first: "Fuel", .. }
    ));
}

#[test]
fn files_each_within_their_budget_are_not_refused_together() {
    let d = with_dir("busy-many");
    let mut src = String::from("assembly\n");
    for k in 0..6 {
        write(&d, &format!("b{k}.fg"), &busy(3));
        src.push_str(&format!(
            "s{k} = subassembly(\"b{k}.fg\", at: ({}, 0, 0), ground: true)\n",
            20 * k
        ));
    }
    let r = run_in(&d, &src);
    assert!(r.ok(), "{:?}", errors(&r));
    assert_eq!(bom(&r), [("block.fg".to_string(), 6)]);
}

#[test]
fn a_subassembly_placed_by_configuration_is_expanded_checked_and_counted() {
    let d = with_dir("sub-config");
    write(
        &d,
        "kit.fg",
        "assembly\nshared size = configs(default: \"near\",\n  near: {gap: 0},\n  far: {gap: 5})\nshared gap = size.gap\np = part(\"block.fg\", at: (gap, 0, 0), ground: true)\n",
    );
    for extra in ["", ", flexible: true"] {
        let r = run_in(
            &d,
            &format!(
                "assembly\na = subassembly(\"kit.fg\", ground: true)\nb = subassembly(\"kit.fg\", config: \"far\", ground: true{extra})\n"
            ),
        );
        assert!(r.ok(), "{:?}", errors(&r));
        assert_eq!(clashes(&r), [("a.p".into(), "b.p".into(), 500)]);
        assert_eq!(bom(&r), [("block.fg".to_string(), 2)]);
    }
    let r = run_in(
        &d,
        "assembly\nb = subassembly(\"kit.fg\", config: \"none\", ground: true)\n",
    );
    assert!(matches!(
        problem(&r).unwrap().1,
        forge_lang::asm::FileProblem::NoConfig { .. }
    ));
}
