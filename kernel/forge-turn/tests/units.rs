//! Lathe posts in inches (`Dialect::inch`): the dialect's inch code in `{units}`, its inch
//! decimals; the reader refuses a program in the other system's units, and a dialect that states
//! no inch code refuses inch output.
use forge_turn::post::{DIALECTS, Dialect, PostError, read};

#[test]
fn every_lathe_dialect_posts_in_inches_at_its_inch_decimals() {
    for (n, _) in DIALECTS {
        let d = Dialect::get(n).unwrap();
        assert!(!d.inch);
        let i = d.inch().unwrap();
        assert!(i.inch, "{n}");
        assert_eq!((i.decimals, i.feed_decimals, i.pitch_decimals), (4, 4, 6), "{n}");
        // one unit: 0.0001 in = 0.00254 mm, exactly 254 / 100000
        assert_eq!(i.mm_per_unit(i.decimals), (254.0, 100000.0));
        assert_eq!(d.mm_per_unit(d.decimals), (1.0, 1000.0));
    }
}

#[test]
fn a_program_in_the_other_units_is_not_read() {
    let d = Dialect::get("fanuc-lathe").unwrap();
    let i = d.inch().unwrap();
    let text = "%\nO0001 (P)\nN10 G18 G20 G40 G99\nN20 G00 X1. Z0.1\nM30\n%\n";
    assert!(read(text, &i).is_ok());
    let e = read(text, &d).unwrap_err();
    assert!(e.what.contains("G20") && e.line == 3, "{e:?}");
    let mm = text.replace("G20", "G21");
    assert!(read(&mm, &d).is_ok());
    assert!(read(&mm, &i).unwrap_err().what.contains("G21"));
}

#[test]
fn a_dialect_with_no_inch_code_refuses_inch() {
    let src = DIALECTS[0].1;
    let line = src.lines().find(|l| l.starts_with("units_inch")).unwrap();
    let d = Dialect::parse(&src.replacen(line, "", 1)).unwrap();
    match d.inch() {
        Err(PostError::Dialect(why)) => assert!(why.contains("units: \"mm\""), "{why}"),
        r => panic!("{r:?}"),
    }
}
