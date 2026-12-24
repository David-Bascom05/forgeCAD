//! Faces a file writes against their neighbours (a pan-head screw's rounded edge, written by
//! OpenCascade 7.8: the torus's loop reversed, `Proto::turn_faces`) read as the solid they bound.
use forge_math::{Frame, Point2, dmath};
use forge_ops::{Axis2, Profile, ProfileLoop, Segment, revolve};
use forge_step::{Limits, Options, export, import};

/// A pan head: a disc of radius 2.7 and height 2.1, its top edge rounded at 0.7.
fn head() -> String {
    let p = Point2::new;
    let line = |a, b| Segment::Line { a, b };
    let round = Segment::Arc {
        center: p(2.0, 1.4),
        radius: 0.7,
        start: 0.0,
        sweep: dmath::FRAC_PI_2,
    };
    let segments = vec![
        (line(p(0.0, 0.0), p(2.7, 0.0)), 1),
        (line(p(2.7, 0.0), p(2.7, 1.4)), 2),
        (round, 3),
        (line(p(2.0, 2.1), p(0.0, 2.1)), 4),
        (line(p(0.0, 2.1), p(0.0, 0.0)), 5),
    ];
    let profile = Profile {
        plane: Frame::WORLD,
        loops: vec![ProfileLoop::new(segments)],
    };
    let axis = Axis2 {
        origin: p(0.0, 0.0),
        dir: Point2::new(0.0, 1.0) - Point2::ORIGIN,
    };
    let b = revolve(&profile, axis, dmath::TAU, 1).unwrap();
    export(&b, &Options::default()).unwrap().text
}

fn line_of(t: &str, id: &str) -> String {
    let head = format!("{id}=");
    t.lines().find(|l| l.starts_with(&head)).unwrap().to_string()
}

fn refs(l: &str) -> Vec<String> {
    l.split('#')
        .skip(2)
        .map(|x| {
            format!(
                "#{}",
                x.chars().take_while(char::is_ascii_digit).collect::<String>()
            )
        })
        .collect()
}

/// `l` with its last flag the other way.
fn flipped(l: &str) -> String {
    let at = l.rfind(".T.").max(l.rfind(".F.")).unwrap();
    let to = if &l[at..at + 3] == ".T." { ".F." } else { ".T." };
    format!("{}{to}{}", &l[..at], &l[at + 3..])
}

/// The file with every loop of its torus the wrong way round, and its normal too if `normal`.
fn turned(t: &str, normal: bool) -> String {
    let torus = t.lines().find(|l| l.contains("=TOROIDAL_SURFACE(")).unwrap();
    let torus = torus.split('=').next().unwrap().to_string();
    let mut out = t.to_string();
    let mut n = 0;
    for face in t.lines().filter(|l| l.contains("=ADVANCED_FACE(")) {
        let r = refs(face);
        if *r.last().unwrap() != torus {
            continue;
        }
        n += 1;
        for b in &r[..r.len() - 1] {
            let b = line_of(t, b);
            out = out.replace(&b, &flipped(&b));
        }
        if normal {
            out = out.replace(face, &flipped(face));
        }
    }
    assert!(n > 0);
    out
}

#[test]
fn a_face_written_against_its_neighbours_is_turned() {
    let good = head();
    let read = |t: &str| {
        let got = import(t.as_bytes(), &Limits::default()).expect("reads");
        assert!(got.refusals.is_empty(), "{:?}", got.refusals);
        got.solids.into_iter().next().expect("a solid").body
    };
    let want = read(&good);
    assert!(forge_topo::check(&want).is_empty());
    for normal in [false, true] {
        let got = read(&turned(&good, normal));
        assert!(
            forge_topo::check(&got).is_empty(),
            "{:?}",
            forge_topo::check(&got)
        );
        assert_eq!(got, want, "normal turned: {normal}");
    }
}
