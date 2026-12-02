//! Live tooling (forge_turn::live): a cross hole and a flat with C held, posted on the LinuxCNC
//! lathe dialect (its live keys, cited) and read back to the same moves; the turning checks take
//! the legs in and out with the tool's section; a dialect with no cited live codes refuses the
//! op, and a lathe without C, live tools or Y refuses what needs them.
mod common;
use common::setup;
use forge_turn::insert::builtin;
use forge_turn::live::{self, LStep, LiveKind, LiveTool};
use forge_turn::machine::Lathe;
use forge_turn::ops::{self, OpError};
use forge_turn::post::{self, Dialect, PostError};

fn lathe(y: bool) -> Lathe {
    Lathe {
        name: "test-live".into(),
        control: "linuxcnc-lathe".into(),
        x: None,
        z: None,
        rpm: None,
        stations: None,
        coolants: vec![],
        c: Some((1.0, None)),
        y: if y { Some(None) } else { None },
        live: Some(Some([100.0, 6000.0])),
    }
}

fn drill6() -> LiveTool {
    LiveTool {
        id: "drill-6".into(),
        d: 6.0,
        len: 40.0,
        rpm: 2000.0,
        f: 120.0,
    }
}

fn mill8() -> LiveTool {
    LiveTool {
        id: "em-8".into(),
        d: 8.0,
        len: 35.0,
        rpm: 4000.0,
        f: 300.0,
    }
}

fn job(s: &ops::Setup) -> Vec<ops::OpPath> {
    let rough_t = builtin("od-rough-cnmg").unwrap();
    vec![
        ops::face(s, &rough_t, 1, 0.0, 1.0).unwrap(),
        live::hole(s, &drill6(), 6, LiveKind::Radial, -20.0, 90.0, -11.0, 6.0).unwrap(),
        live::flat_op(s, &mill8(), 7, 30.0, 8.0, -35.0, -25.0, 2.0, 4.0).unwrap(),
        live::hole(s, &drill6(), 6, LiveKind::Axial, 5.0, 45.0, -8.0, 0.0).unwrap(),
    ]
}

#[test]
fn live_ops_post_on_linuxcnc_and_read_back_to_their_moves() {
    let mut s = setup();
    s.machine = Some(lathe(true));
    let job = job(&s);
    let d = Dialect::get("linuxcnc-lathe").unwrap();
    let q = post::quantize_indexed(
        &job,
        1,
        "live",
        &d,
        Some(post::default_index(&s, &[&job[0].tool])),
    )
    .unwrap();
    let (text, motions) = post::round_trip(&q, &d).unwrap_or_else(|e| panic!("{e}"));
    if std::env::var("FORGE_TURN_SHOW").is_ok() {
        eprintln!("{text}");
    }
    for w in ["G00 C90.", "G94", "S2000 $1", "M3 $1", "M5 $1", "G95", "G00 C30."] {
        assert!(text.lines().any(|l| l == w), "{w} in\n{text}");
    }
    assert!(text.contains(" Y"), "the flat moves in Y");
    // the text's moves are the planned ones, to the quantum
    let back = post::posted_live(&motions, job.len(), &d);
    assert!(back[0].is_none());
    for i in 1..job.len() {
        let (start, moves) = back[i].as_ref().unwrap_or_else(|| panic!("op {i}"));
        let lv = job[i].live.as_ref().unwrap();
        assert_eq!([start[0], start[2]], job[i].start, "op {i}");
        assert_eq!(moves.len(), lv.moves.len(), "op {i}");
        for (a, b) in moves.iter().zip(&lv.moves) {
            let (pa, pb) = match (a, b) {
                (LStep::Rapid(x), LStep::Rapid(y)) | (LStep::Feed(x), LStep::Feed(y)) => (x, y),
                _ => panic!("op {i}: {a:?} vs {b:?}"),
            };
            for k in 0..3 {
                assert!((pa[k] - pb[k]).abs() <= 0.0005, "op {i}: {pa:?} vs {pb:?}");
            }
        }
    }
    // the turning checks: the legs in and out with each live tool's section
    let posted = post::posted_moves(&motions, &job, &d);
    let rep = ops::certify(&s, &job, Some(&posted)).unwrap();
    for r in &rep.refusals {
        eprintln!(
            "REFUSED op {} step {} {} {} {}",
            r.op, r.step, r.body, r.rule, r.verdict
        );
    }
    assert!(rep.ok());
}

#[test]
fn a_dialect_with_no_cited_live_codes_refuses_the_op() {
    let mut s = setup();
    s.machine = Some(lathe(false));
    let job = vec![live::hole(&s, &drill6(), 6, LiveKind::Radial, -20.0, 0.0, 0.0, 0.0).unwrap()];
    for n in ["haas-lathe", "fanuc-lathe"] {
        let d = Dialect::get(n).unwrap();
        match post::quantize(&job, 1, "live", &d) {
            Err(PostError::Dialect(why)) => {
                assert!(
                    why.contains("no live-tool codes") && why.contains("linuxcnc-lathe"),
                    "{n}: {why}"
                )
            }
            r => panic!("{n}: {r:?}"),
        }
    }
}

#[test]
fn a_lathe_without_c_live_tools_or_y_refuses_what_needs_them() {
    let mut s = setup();
    let no_machine = live::hole(&s, &drill6(), 6, LiveKind::Radial, -20.0, 0.0, 0.0, 0.0);
    assert!(matches!(no_machine, Err(OpError::Geometry(w)) if w.contains("machine:")));
    let mut m = lathe(false);
    m.c = None;
    s.machine = Some(m);
    assert!(
        matches!(live::hole(&s, &drill6(), 6, LiveKind::Radial, -20.0, 0.0, 0.0, 0.0),
        Err(OpError::Geometry(w)) if w.contains("no C axis"))
    );
    s.machine = Some(lathe(false));
    assert!(
        matches!(live::flat_op(&s, &mill8(), 7, 0.0, 8.0, -35.0, -25.0, 2.0, 4.0),
        Err(OpError::Geometry(w)) if w.contains("no Y axis"))
    );
    let mut fast = drill6();
    fast.rpm = 9000.0;
    assert!(
        matches!(live::hole(&s, &fast, 6, LiveKind::Radial, -20.0, 0.0, 0.0, 0.0),
        Err(OpError::Tool(w)) if w.contains("6000"))
    );
}

#[test]
fn a_y_word_outside_a_live_op_is_not_read() {
    let d = Dialect::get("linuxcnc-lathe").unwrap();
    let e = post::read("%\nG7 G18 G21 G40 G90 G95\nG00 X10. Y2. Z1.\nM2\n%\n", &d).unwrap_err();
    assert!(e.what.contains("Y"), "{e:?}");
}
