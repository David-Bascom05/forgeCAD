//! The STEP writer's bounds (research/kernel-audit/export-integrity.md): a file past
//! `Options::max_bytes` is refused as it grows, never written on; `fit_limit` is far above what
//! a valid part's fits miss by.

use forge_math::{Frame, Point2};
use forge_ops::{Profile, extrude};
use forge_step::{ExportError, MAX_BYTES, Options, export, fit_limit};

fn block() -> forge_topo::Body {
    let p = Profile {
        plane: Frame::WORLD,
        loops: vec![Profile::rectangle(Point2::new(0.0, 0.0), 10.0, 20.0, 0)],
    };
    extrude(&p, 5.0, 1).unwrap()
}

#[test]
fn a_file_past_its_byte_limit_is_refused() {
    let b = block();
    let whole = export(&b, &Options::default()).expect("writes");
    assert!(whole.text.len() < MAX_BYTES);
    let small = Options {
        max_bytes: 200,
        ..Options::default()
    };
    match export(&b, &small) {
        Err(ExportError::TooLarge { limit, .. }) => assert_eq!(limit, 200),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_fit_limit_is_a_hundred_tolerances_and_never_under_the_kernels() {
    assert_eq!(fit_limit(1e-4), 1e-2);
    assert_eq!(fit_limit(1e-7), 100.0 * forge_math::tol::LINEAR);
}
