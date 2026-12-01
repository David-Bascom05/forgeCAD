//! Manual mesh controls in the study text, anchored by place: they replay to the same mesh,
//! follow the part through a CAD change where they still find their edge, and say exactly which
//! ones do not, without failing the study.
use forge_fea_lang::mesh_control::{self, Control, Kind, Outcome};
use forge_fea_lang::{Preview, append_edge_split, append_edge_swap, preview};
use forge_math::Point3;
use std::{fs, path::PathBuf};

const PLATE: &str = include_str!("../../../examples/structural/shell_plate.fg");
const STUDY: &str = include_str!("../../../examples/structural/shell_plate_study.fg");

struct Project(PathBuf);

impl Project {
    fn new(tag: &str) -> Self {
        let dir =
            forge_dirs::temp_dir().join(format!("forge-mesh-control-{tag}-{}", forge_dirs::process_id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("shell_plate.fg"), PLATE).unwrap();
        Self(dir)
    }
    fn study(&self) -> PathBuf {
        self.0.join("study.fg")
    }
    fn part(&self, text: &str) {
        fs::write(self.0.join("shell_plate.fg"), text).unwrap();
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// An interior edge that can be swapped, nearest the given plane point.
fn swappable_near(view: &Preview, x: f64, y: f64) -> (usize, usize) {
    let mut best = None;
    for c in 1..=view.mesh.triangles.len() {
        for e in 1..=3 {
            if view.edge_swap(c, e).is_err() {
                continue;
            }
            let t = view.mesh.triangles[c - 1];
            let (a, b) = (
                view.mesh.points[t[e - 1] as usize],
                view.mesh.points[t[e % 3] as usize],
            );
            let (dx, dy) = ((a.x + b.x) / 2. - x, (a.y + b.y) / 2. - y);
            let d = dx * dx + dy * dy;
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, (c, e)));
            }
        }
    }
    best.unwrap().1
}

#[test]
fn controls_replay_exactly_and_follow_the_part_or_say_why_not() {
    let p = Project::new("follow");
    let path = p.study();
    // five swaps at five different edges, each picked on the mesh the previous ones made
    let mut text = STUDY.to_owned();
    let mut done = Vec::new();
    for _ in 0..5 {
        let view = preview(&path, &text).unwrap();
        let (c, e) = (1..=view.mesh.triangles.len())
            .flat_map(|c| (1..=3).map(move |e| (c, e)))
            .find(|&(c, e)| {
                let t = view.mesh.triangles[c - 1];
                let key = [t[e - 1].min(t[e % 3]), t[e - 1].max(t[e % 3])];
                view.edge_swap(c, e).is_ok() && !done.contains(&key)
            })
            .unwrap();
        let t = view.mesh.triangles[c - 1];
        text = append_edge_swap(&text, &view, c, e).unwrap();
        // the swapped diagonal joins the two other corners; never pick either diagonal again
        let next = preview(&path, &text).unwrap();
        let joined = next.mesh.triangles[c - 1];
        done.push([t[e - 1].min(t[e % 3]), t[e - 1].max(t[e % 3])]);
        for k in 0..3 {
            let (a, b) = (joined[k], joined[(k + 1) % 3]);
            if !(t.contains(&a) && t.contains(&b)) {
                done.push([a.min(b), a.max(b)]);
            }
        }
    }
    let edited = preview(&path, &text).unwrap();
    assert_eq!(edited.controls.len(), 5);
    assert!(
        edited.controls.iter().all(|s| s.applied()),
        "{:?}",
        edited.controls
    );
    assert_eq!(preview(&path, &text).unwrap().signature(), edited.signature());

    // a slightly larger bore: the study still meshes and every control says what became of it
    p.part(&PLATE.replace("shared bore_r = 4", "shared bore_r = 4.5"));
    let grown = preview(&path, &text).unwrap();
    assert_eq!(grown.controls.len(), 5);
    assert!(grown.controls.iter().any(|s| s.applied()), "{:?}", grown.controls);
    for s in &grown.controls {
        assert!(
            grown
                .report
                .contains(&format!("mesh control {} swap at", s.index))
        );
        match &s.outcome {
            Outcome::Applied(what) | Outcome::NotAttached(what) => assert!(!what.is_empty()),
        }
    }
    // back to the original part: the very same mesh as before
    p.part(PLATE);
    assert_eq!(preview(&path, &text).unwrap().signature(), edited.signature());

    // a split at the bore's rim, then a bore that swallows that place: reported, not applied
    let base = preview(&path, STUDY).unwrap();
    let (c, e) = (1..=base.mesh.triangles.len())
        .flat_map(|c| (1..=3).map(move |e| (c, e)))
        .filter(|&(c, e)| base.edge_split(c, e).is_ok())
        .min_by(|&(c1, e1), &(c2, e2)| {
            let d = |c: usize, e: usize| {
                let t = base.mesh.triangles[c - 1];
                let (a, b) = (
                    base.mesh.points[t[e - 1] as usize],
                    base.mesh.points[t[e % 3] as usize],
                );
                let (dx, dy) = ((a.x + b.x) / 2. - 30., (a.y + b.y) / 2. - 16.);
                dx * dx + dy * dy
            };
            d(c1, e1).total_cmp(&d(c2, e2))
        })
        .unwrap();
    let split = append_edge_split(STUDY, &base, c, e).unwrap();
    assert!(preview(&path, &split).unwrap().controls[0].applied());
    p.part(&PLATE.replace("shared bore_r = 4", "shared bore_r = 9"));
    let swallowed = preview(&path, &split).unwrap();
    match &swallowed.controls[0].outcome {
        Outcome::NotAttached(why) => assert!(!why.is_empty()),
        Outcome::Applied(what) => panic!("a split inside the bore applied: {what}"),
    }
    assert!(swallowed.report.contains("mesh control 1 split at"));
    assert!(swallowed.report.contains("not reattached"));
}

#[test]
fn collapse_smooth_and_lock_keep_the_rims_and_the_quality_limit() {
    let p = Project::new("ops");
    let path = p.study();
    let base = preview(&path, STUDY).unwrap();
    let (c, e) = swappable_near(&base, 10., 10.);
    let t = base.mesh.triangles[c - 1];
    let (a, b) = (
        base.mesh.points[t[e - 1] as usize],
        base.mesh.points[t[e % 3] as usize],
    );
    let mid = Point3::new((a.x + b.x) / 2., (a.y + b.y) / 2., (a.z + b.z) / 2.);
    let collapse = mesh_control::append(
        STUDY,
        &Control {
            kind: Kind::Collapse,
            at: mid,
        },
    )
    .unwrap();
    let collapsed = preview(&path, &collapse).unwrap();
    let status = &collapsed.controls[0];
    if status.applied() {
        assert_eq!(collapsed.mesh.points.len(), base.mesh.points.len() - 1);
        assert_eq!(collapsed.mesh.triangles.len(), base.mesh.triangles.len() - 2);
        assert_eq!(collapsed.mesh.sets, base.mesh.sets, "rims keep their nodes");
    } else {
        // refused by the quality limit: the mesh is the base mesh
        assert_eq!(collapsed.mesh.triangles, base.mesh.triangles);
    }
    assert!(collapsed.minimum_quality >= 0.18);

    // smooth a region, then the same with that region locked: nothing inside it moves
    let center = Point3::new(15., 16., base.mesh.points[0].z);
    let smooth = Control {
        kind: Kind::Smooth {
            radius: 8.,
            passes: 4,
        },
        at: center,
    };
    let smoothed = preview(&path, &mesh_control::append(STUDY, &smooth).unwrap()).unwrap();
    assert!(smoothed.controls[0].applied());
    assert!(smoothed.minimum_quality >= base.minimum_quality.min(0.18));
    let lock = Control {
        kind: Kind::Lock { radius: 8. },
        at: center,
    };
    let held = mesh_control::append(&mesh_control::append(STUDY, &lock).unwrap(), &smooth).unwrap();
    let locked = preview(&path, &held).unwrap();
    assert!(locked.controls[0].applied());
    match &locked.controls[1].outcome {
        Outcome::NotAttached(why) => assert!(why.contains("no free node")),
        Outcome::Applied(what) => panic!("smoothing moved locked nodes: {what}"),
    }
    assert_eq!(locked.mesh.points, base.mesh.points);
}

#[test]
fn controls_are_read_strictly_written_exactly_and_removed_one_at_a_time() {
    let p = Project::new("text");
    let path = p.study();
    for (bad, says) in [
        (
            "mesh_controls = [(\"spin\", (1, 2, 3))]",
            "unknown operation spin",
        ),
        ("mesh_controls = [(\"swap\", (1, 2))]", "point (x, y, z)"),
        ("mesh_controls = [(\"smooth\", (1, 2, 3), 4)]", "radius, passes"),
        (
            "mesh_controls = [(\"smooth\", (1, 2, 3), 4, 0)]",
            "integer from 1 to 20",
        ),
        ("mesh_controls = [(\"lock\", (1, 2, 3), -1)]", "must be positive"),
        ("mesh_controls = 3", "requires a list"),
    ] {
        let err = preview(&path, &format!("{STUDY}{bad}\n")).unwrap_err();
        assert!(err.contains(says), "{bad}: {err}");
    }
    let one = Control {
        kind: Kind::Swap,
        at: Point3::new(0.1 + 0.2, -1.5, 1e-17),
    };
    let text = mesh_control::append(STUDY, &one).unwrap();
    // reads back to the very same f64s
    let program = forge_lang::syntax::parse(&text).unwrap();
    let value = program
        .iter()
        .find_map(|s| match &s.kind {
            forge_lang::syntax::StmtKind::Assign { name, value } if name == "mesh_controls" => {
                Some(&value.kind)
            }
            _ => None,
        })
        .unwrap();
    assert_eq!(mesh_control::read(Some(value)).unwrap(), vec![one]);
    let two = mesh_control::append(
        &text,
        &Control {
            kind: Kind::Split,
            ..one
        },
    )
    .unwrap();
    assert_eq!(
        mesh_control::remove(&two, 1).unwrap(),
        mesh_control::append(
            STUDY,
            &Control {
                kind: Kind::Split,
                ..one
            }
        )
        .unwrap()
    );
    assert_eq!(mesh_control::remove(&two, 2).unwrap(), text);
    assert_eq!(mesh_control::remove(&text, 1).unwrap(), STUDY);
    assert!(mesh_control::remove(&text, 2).is_err());
}

#[test]
fn the_editor_offers_a_collapse_exactly_where_the_replay_applies_it() {
    let p = Project::new("offer");
    let path = p.study();
    // with a lock near the bore, so the dry run has to honour the study's locks too
    let base = preview(&path, STUDY).unwrap();
    let lock = Control {
        kind: Kind::Lock { radius: 6. },
        at: Point3::new(30., 16., base.mesh.points[0].z),
    };
    let text = mesh_control::append(STUDY, &lock).unwrap();
    let view = preview(&path, &text).unwrap();
    let (mut offered, mut refused) = (0, 0);
    for c in 1..=view.mesh.triangles.len() {
        for e in 1..=3 {
            let written = match view.edge_collapse(c, e) {
                Ok((control, detail)) => {
                    offered += 1;
                    let done = preview(&path, &mesh_control::append(&text, &control).unwrap()).unwrap();
                    assert_eq!(done.controls[1].outcome, Outcome::Applied(detail));
                    continue;
                }
                Err(why) => why,
            };
            refused += 1;
            // refused edges near the lock or rims: the replay says the same
            if refused % 25 == 1 {
                let t = view.mesh.triangles[c - 1];
                let (a, b) = (
                    view.mesh.points[t[e - 1] as usize],
                    view.mesh.points[t[e % 3] as usize],
                );
                let at = Point3::new((a.x + b.x) / 2., (a.y + b.y) / 2., (a.z + b.z) / 2.);
                let control = Control {
                    kind: Kind::Collapse,
                    at,
                };
                let done = preview(&path, &mesh_control::append(&text, &control).unwrap()).unwrap();
                assert_eq!(done.controls[1].outcome, Outcome::NotAttached(written));
            }
        }
    }
    assert!(offered > 0 && refused > 0, "{offered} offered, {refused} refused");
}

#[test]
fn sizes_grade_the_mesh_follow_the_part_and_say_why_not() {
    let p = Project::new("sizes");
    let path = p.study();
    let base = preview(&path, STUDY).unwrap();
    let z = base.mesh.points[0].z;
    let region = Control {
        kind: Kind::Size { radius: 6., size: 1. },
        at: Point3::new(30., 16., z),
    };
    let left = Control {
        kind: Kind::EdgeSize { size: 2. },
        at: Point3::new(0., 16., z),
    };
    let text = mesh_control::append(&mesh_control::append(STUDY, &region).unwrap(), &left).unwrap();
    let sized = preview(&path, &text).unwrap();
    assert!(sized.controls.iter().all(|s| s.applied()), "{:?}", sized.controls);
    assert!(sized.mesh.triangles.len() > 3 * base.mesh.triangles.len());
    assert!(sized.minimum_quality >= 0.18 && sized.quality_issue.is_none());
    assert!(sized.report.contains("mesh control 2 edge_size at (0, 16"));
    assert!(
        sized.report.contains("CAD edge in 16 segments of 2 mm"),
        "{}",
        sized.report
    );
    // every element within the region meets its size; far away the global size holds
    let pts = &sized.mesh.points;
    for t in &sized.mesh.triangles {
        let c = t.iter().fold((0., 0.), |(x, y), &v| {
            (x + pts[v as usize].x / 3., y + pts[v as usize].y / 3.)
        });
        let (dx, dy) = (c.0 - 30_f64, c.1 - 16_f64);
        let d = (dx * dx + dy * dy).sqrt();
        for k in 0..3 {
            let (a, b) = (pts[t[k] as usize], pts[t[(k + 1) % 3] as usize]);
            let (ex, ey) = (a.x - b.x, a.y - b.y);
            let len = (ex * ex + ey * ey).sqrt();
            assert!(len <= 6. * (1. + 1e-9));
            if d < 4. {
                assert!(
                    len <= 1. + 0.4 * 2. + 1e-9,
                    "edge {len} mm at {d} mm from the centre"
                );
            }
        }
    }
    // the same text gives the same mesh; with no sizes the mesh is the one before sizes existed
    assert_eq!(preview(&path, &text).unwrap().signature(), sized.signature());

    // an edge size sets its CAD edge's spacing, never past size_mm, and says so (a circle's
    // count also keeps max_chord_mm, so a straight edge shows it)
    let coarse = Control {
        kind: Kind::EdgeSize { size: 12. },
        at: Point3::new(0., 16., z),
    };
    let coarse = preview(&path, &mesh_control::append(STUDY, &coarse).unwrap()).unwrap();
    assert!(
        coarse
            .report
            .contains("CAD edge in 6 segments of 5.3333 mm (capped at size_mm 6)"),
        "{}",
        coarse.report
    );
    assert!(coarse.quality_issue.is_none());

    // a larger bore: both still attach, and the mesh stays acceptable
    p.part(&PLATE.replace("shared bore_r = 4", "shared bore_r = 4.5"));
    let grown = preview(&path, &text).unwrap();
    assert!(grown.controls.iter().all(|s| s.applied()), "{:?}", grown.controls);
    p.part(PLATE);

    // sizes act first; an edit after them in the list acts on the sized mesh
    let (c, e) = swappable_near(&sized, 20., 10.);
    let t = sized.mesh.triangles[c - 1];
    let (a, b) = (
        sized.mesh.points[t[e - 1] as usize],
        sized.mesh.points[t[e % 3] as usize],
    );
    let swap = Control {
        kind: Kind::Swap,
        at: Point3::new((a.x + b.x) / 2., (a.y + b.y) / 2., (a.z + b.z) / 2.),
    };
    let edited = preview(&path, &mesh_control::append(&text, &swap).unwrap()).unwrap();
    assert!(edited.controls[2].applied(), "{:?}", edited.controls[2]);

    // why not: no edge near, two edges equally near (a corner), a region off the sheet
    for (control, says) in [
        (
            Control {
                kind: Kind::EdgeSize { size: 2. },
                at: Point3::new(20., 16., z),
            },
            "no CAD edge within",
        ),
        (
            Control {
                kind: Kind::EdgeSize { size: 2. },
                at: Point3::new(0., 0., z),
            },
            "equally near",
        ),
        (
            Control {
                kind: Kind::Size { radius: 2., size: 1. },
                at: Point3::new(200., 16., z),
            },
            "no element within",
        ),
    ] {
        let view = preview(&path, &mesh_control::append(STUDY, &control).unwrap()).unwrap();
        match &view.controls[0].outcome {
            Outcome::NotAttached(why) => assert!(why.contains(says), "{why}"),
            Outcome::Applied(what) => panic!("{control:?} applied: {what}"),
        }
    }
    // a size past the meshing budget is refused with what to do
    let tiny = Control {
        kind: Kind::Size {
            radius: 30.,
            size: 0.005,
        },
        at: Point3::new(30., 16., z),
    };
    let err = preview(&path, &mesh_control::append(STUDY, &tiny).unwrap()).unwrap_err();
    assert!(err.contains("meshing budget"), "{err}");
    // read strictly
    for (bad, says) in [
        ("mesh_controls = [(\"size\", (1, 2, 3), 4)]", "radius, size"),
        (
            "mesh_controls = [(\"edge_size\", (1, 2, 3), 0)]",
            "must be positive",
        ),
    ] {
        let err = preview(&path, &format!("{STUDY}{bad}\n")).unwrap_err();
        assert!(err.contains(says), "{bad}: {err}");
    }
}
