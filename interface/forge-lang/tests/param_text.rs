//! Params made and written as equations (what the app's Parameters dialog sends): a new param is
//! `AddFeature` with `shared NAME = EXPR`; `SetParamText` sets a param's definition to an
//! expression, which reads only what is bound above it.

use forge_lang::edit::apply;
use forge_lang::error::{Op, ParamKey};
use forge_lang::{Options, Run};

const PART: &str = "shared w = 40
shared h = 10
sketch plan(on: xy) {
  o = rect(corner: (0, 0), size: (w, w))
}
base = extrude(plan, h)
";

fn run(src: &str) -> Run {
    forge_lang::run(src, Options::default(), Default::default()).0
}

fn text(param: &str, t: &str) -> Op {
    Op::SetParamText {
        param: ParamKey::shared(param),
        text: t.into(),
    }
}

#[test]
fn an_equation_becomes_the_params_definition() {
    let src = apply(PART, &text("h", "w / 4 + 2")).expect("an equation");
    assert!(src.contains("shared h = w / 4 + 2\n"), "{src}");
    let r = run(&src);
    assert!(r.errors.is_empty());
    assert!((r.measure.as_ref().unwrap().volume - 1600.0 * 12.0).abs() < 1e-9);
    // units in it
    let src = apply(PART, &text("h", "0.5in")).expect("a length in inches");
    assert!((run(&src).measure.as_ref().unwrap().volume - 1600.0 * 12.7).abs() < 1e-9);
}

#[test]
fn what_an_equation_cannot_read_or_be_is_refused() {
    let kind = |op: &Op| apply(PART, op).expect_err("refused").kind();
    // itself, or what is bound below it
    assert_eq!(kind(&text("h", "h + 1")), "StillRead");
    assert_eq!(kind(&text("w", "h * 2")), "StillRead");
    // more than one expression, or none
    assert_eq!(kind(&text("h", "3\nshared z = 1")), "Syntax");
    assert_eq!(kind(&text("h", "")), "Syntax");
    // a param there is not
    assert_eq!(kind(&text("depth", "3")), "UnknownParam");
}

#[test]
fn a_new_param_is_a_statement_added() {
    let add = Op::AddFeature {
        before: Some("plan".into()),
        text: "shared lip = w / 8".into(),
    };
    let src = apply(PART, &add).expect("added");
    let r = run(&src);
    assert!(r.errors.is_empty());
    assert!(r.shared.iter().any(|p| p.key.name == "lip"));
    // a name taken is refused
    let again = Op::AddFeature {
        before: None,
        text: "shared w = 3".into(),
    };
    assert_eq!(apply(PART, &again).expect_err("taken").kind(), "NameTaken");
}

#[test]
fn the_op_goes_to_json_and_back() {
    let op = text("h", "w / 4");
    let j = op.json();
    assert_eq!(Op::from_json(&j).as_ref(), Some(&op));
}
