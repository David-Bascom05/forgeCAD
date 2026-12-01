//! Measured values: a param that reads the part as it stands where it is written, so it follows
//! the geometry: `A.distance(B)`, `A.angle(B)`, `.radius`, a face selection's `.area` and an
//! edge selection's `.length`.

use forge_lang::error::Error;
use forge_lang::{Options, Run};
use std::f64::consts::PI;

fn run(src: &str) -> Run {
    forge_lang::run(src, Options::default(), Default::default()).0
}

fn ok(src: &str) -> Run {
    let r = run(src);
    assert!(r.errors.is_empty(), "{}", forge_lang::report::text(&r, src));
    r
}

fn param(r: &Run, name: &str) -> f64 {
    match &r
        .shared
        .iter()
        .find(|p| p.key.name == name)
        .unwrap_or_else(|| panic!("no param {name}"))
        .value
    {
        forge_lang::eval::Value::Num(n) => n.v,
        o => panic!("{name}: {o:?}"),
    }
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() <= 1e-9 * b.abs().max(1.0), "{a} vs {b}");
}

/// A 40 × 30 block 10 high with a hole of radius 4, and a lid as tall as the block is, measured.
const PART: &str = "shared h = 10
sketch plan(on: xy) {
  o = rect(corner: (0, 0), size: (40, 30))
  c = circle((20, 15), 4)
}
base = extrude(plan, h)
shared tall = base.start.distance(base.end)
shared bore = base.side(plan.c).radius
shared top = base.end.area
shared rim = edges(of: base, between: (base.end, base.side(plan.o[0]))).length
shared corner = base.side(plan.o[0]).angle(base.side(plan.o[1]))
sketch lidp(on: base.end) {
  o = rect(corner: (0, 0), size: (40, 30))
}
lid = extrude(lidp, tall)
";

#[test]
fn a_measured_param_reads_the_part_and_drives_what_follows() {
    let r = ok(PART);
    close(param(&r, "tall"), 10.0);
    close(param(&r, "bore"), 4.0);
    close(param(&r, "top"), 1200.0 - PI * 16.0);
    close(param(&r, "rim"), 40.0);
    close(param(&r, "corner"), PI / 2.0);
    close(
        r.measure.as_ref().unwrap().volume,
        (1200.0 - PI * 16.0) * 10.0 + 1200.0 * 10.0,
    );
    // the block taller: the lid follows
    let r = ok(&PART.replace("shared h = 10", "shared h = 15"));
    close(param(&r, "tall"), 15.0);
    close(
        r.measure.as_ref().unwrap().volume,
        (1200.0 - PI * 16.0) * 15.0 + 1200.0 * 15.0,
    );
}

#[test]
fn what_cannot_be_measured_is_refused() {
    let kinds = |src: &str| run(src).errors.iter().map(Error::kind).collect::<Vec<_>>();
    let base =
        "sketch plan(on: xy) {\n  o = rect(corner: (0, 0), size: (40, 30))\n}\nbase = extrude(plan, 10)\n";
    // a flat face has no radius
    assert_eq!(
        kinds(&format!("{base}shared r = base.end.radius\n"))[0],
        "Measure"
    );
    // two faces at once
    assert_eq!(
        kinds(&format!("{base}shared d = faces(of: base).distance(base.end)\n"))[0],
        "Measure"
    );
    // a name of the part's own is not a selection: unknown, as before
    assert_eq!(
        kinds(&format!("{base}shared x = plan.distance(base.end)\n"))[0],
        "UnknownMember"
    );
}

#[test]
fn a_measured_param_takes_no_set_value() {
    use forge_lang::error::{Literal, Op, ParamKey};
    let set = |name: &str| Op::SetParam {
        param: ParamKey::shared(name),
        value: Literal {
            value: 12.0,
            dim: forge_lang::values::Dim::Length,
        },
    };
    let e = forge_lang::edit::apply(PART, &set("tall")).expect_err("measured");
    assert_eq!(e.kind(), "MeasuredParam");
    // the param it measures is edited as before, and the measure follows it
    let text = forge_lang::edit::apply(PART, &set("h")).expect("a plain param");
    close(param(&ok(&text), "tall"), 12.0);
}
