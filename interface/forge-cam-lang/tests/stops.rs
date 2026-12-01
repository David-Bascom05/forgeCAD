//! A stop the user places before an op: `stop: "message"` (a program stop, M00) or
//! `optional_stop: "message"` (M01, only with the control's optional-stop switch on). Before it:
//! spindle and coolant off, Z home, the message as a comment; after it the tool is called afresh.
//! Read back like any code and certified as before. An optional stop never counts as the stop
//! between setups; a post that states no such code refuses it.
mod common;
use common::{dir, doc};

const OPS: &str = "skim = facing(op1, tool: t1, to: 18, step: 1)\ntop = clear(op1, tool: t1, from: 18, to: 12, step: 3, stepover: 4";

fn run(extra: &str, post: &str) -> forge_cam_lang::Cam {
    forge_cam_lang::run(
        &doc(&format!(
            "{OPS}{extra})\np = program(op1, post: \"{post}\", number: 1)\n"
        )),
        &dir(),
    )
}

#[test]
fn a_stop_before_an_op_is_posted_with_its_message_and_certified() {
    let cam = run(", stop: \"Clear the chips, check the face\"", "fanuc");
    assert!(cam.errors.is_empty(), "{:?}", cam.errors);
    assert_eq!(cam.certification(), "full");
    let t = cam.programs[0].text.as_deref().unwrap();
    let lines: Vec<&str> = t.lines().collect();
    let k = lines
        .iter()
        .position(|l| l.contains("(Clear the chips, check the face)"))
        .expect("the message");
    assert!(lines[k + 1].ends_with("M00"), "{}", lines[k + 1]);
    // spindle and coolant off and Z home before it, the tool called again after it
    assert!(
        lines[k - 5..k].iter().any(|l| l.contains("M05"))
            && lines[k - 5..k].iter().any(|l| l.contains("M09")),
        "{:?}",
        &lines[k - 5..k]
    );
    assert!(
        lines[k + 2..].iter().take(6).any(|l| l.contains("T1 M06")),
        "{:?}",
        &lines[k..k + 8]
    );
    // the stop comes before the op's own comment
    assert!(lines[k + 2].contains("(top clear)"), "{}", lines[k + 2]);
    // the machine runs it, and stops there
    let r = cam.machine_run(0).expect("machine run");
    assert!(r.contacts.contacts.is_empty() && r.tl.violations.is_empty());
}

#[test]
fn an_optional_stop_is_m01() {
    let cam = run(", optional_stop: \"Inspect\"", "fanuc");
    let t = cam.programs[0].text.as_deref().unwrap();
    assert!(t.contains("(Inspect)") && t.contains("M01"), "{t}");
    assert_eq!(cam.certification(), "full");
    // on linuxcnc: M1
    let cam = run(", optional_stop: \"Inspect\"", "linuxcnc");
    let t = cam.programs[0].text.as_deref().unwrap();
    assert!(t.lines().any(|l| l.split_whitespace().any(|w| w == "M1")), "{t}");
}

#[test]
fn a_post_with_no_optional_stop_refuses_it_and_words_are_checked() {
    // haas cites no M01
    let cam = run(", optional_stop: \"Inspect\"", "haas");
    let p = &cam.programs[0];
    assert!(p.text.is_none());
    assert!(
        p.error.as_deref().is_some_and(|e| e.contains("optional stop")),
        "{:?}",
        p.error
    );
    // a stop needs its message, and is one kind
    let cam = run(", stop: 1", "fanuc");
    assert!(
        cam.errors
            .iter()
            .any(|e| e.contains("the message for the operator")),
        "{:?}",
        cam.errors
    );
    let cam = run(", stop: \"a\", optional_stop: \"b\"", "fanuc");
    assert!(
        cam.errors.iter().any(|e| e.contains("not both")),
        "{:?}",
        cam.errors
    );
}
