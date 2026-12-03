//! Independent geometry and topology checks on the S3 file a downstream solver receives.
use super::Project;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
};
const PART: &str = include_str!("../../../../examples/structural/slotted_channel.fg");
const STUDY: &str = include_str!("../../../../examples/structural/slotted_channel_study.fg");

struct Deck {
    nodes: BTreeMap<u32, [f64; 3]>,
    triangles: Vec<[u32; 3]>,
    sets: BTreeMap<String, Vec<u32>>,
}
impl Deck {
    fn parse(deck: &str) -> Self {
        let mut out = Self {
            nodes: BTreeMap::new(),
            triangles: vec![],
            sets: BTreeMap::new(),
        };
        let mut section = "";
        for line in deck.lines() {
            if line.starts_with('*') {
                section = line;
                continue;
            }
            let v: Vec<_> = line.split(',').map(str::trim).collect();
            if section == "*NODE" {
                let id = v[0].parse().unwrap();
                assert!(
                    out.nodes
                        .insert(id, [1, 2, 3].map(|i| v[i].parse().unwrap()))
                        .is_none()
                );
            } else if section.starts_with("*ELEMENT,") {
                out.triangles.push([1, 2, 3].map(|i| v[i].parse().unwrap()));
            } else if let Some(name) = section.strip_prefix("*NSET, NSET=") {
                out.sets
                    .entry(name.into())
                    .or_default()
                    .extend(v.iter().map(|x| x.parse::<u32>().unwrap()));
            }
        }
        out
    }

    fn check(&self, lo: f64, width: f64) {
        let hi = lo + width;
        let rim = &self.sets["CUT_service_cut"];
        let mount = &self.sets["CUT_mount_cut"];
        let mut edges = BTreeMap::new();
        for tri in &self.triangles {
            for i in 0..3 {
                let (a, b) = (tri[i], tri[(i + 1) % 3]);
                edges.entry((a.min(b), a.max(b))).or_insert([0; 2])[usize::from(a > b)] += 1;
            }
        }
        let free: BTreeSet<_> = edges
            .iter()
            .filter_map(|(&(a, b), counts)| match *counts {
                [1, 1] => None,
                [1, 0] => Some((a, b)),
                [0, 1] => Some((b, a)),
                _ => panic!("invalid shell edge"),
            })
            .collect();
        let mut declared = BTreeSet::new();
        for ids in [&self.sets["OUTER"], rim, mount] {
            for (&a, &b) in ids.iter().zip(ids.iter().cycle().skip(1)) {
                assert!(declared.insert((a, b)));
            }
        }
        assert_eq!(declared, free);
        assert_eq!(
            self.nodes.len() as isize - edges.len() as isize + self.triangles.len() as isize,
            -1
        );

        // Bend about Y at (x,z) = (36,2); relief and mounting hole are on other edges.
        // The base tangent is x=36, the flange tangent z=2. K=0.4 gives a 2.8 mm
        // development radius, while the geometrical midsurface radius is 3 mm.
        let z_tip = 2. + 5. - 2.8 * std::f64::consts::FRAC_PI_2;
        let near = |a: f64, b: f64| (a - b).abs() < 1e-8;
        let mut has = [false; 4];
        for id in rim {
            let [x, y, z] = self.nodes[id];
            assert!(y >= lo - 1e-9 && y <= hi + 1e-9);
            if near(x, 35.) && near(z, -1.) {
                has[0] = true;
            } else if near(x, 39.) && near(z, z_tip) {
                has[1] = true;
            } else {
                assert!(near(y, lo) || near(y, hi));
                if z > -1. + 1e-8 && z < 2. - 1e-8 {
                    assert!(near((x - 36.) * (x - 36.) + (z - 2.) * (z - 2.), 9.));
                    has[if near(y, lo) { 2 } else { 3 }] = true;
                } else {
                    assert!(
                        (near(z, -1.) && (35. - 1e-8..=36. + 1e-8).contains(&x))
                            || (near(x, 39.) && (2. - 1e-8..=z_tip + 1e-8).contains(&z))
                    );
                }
            }
        }
        assert!(has.into_iter().all(|b| b));
        for id in mount {
            let [x, y, z] = self.nodes[id];
            assert!(near(y, 1.) && near((x - 46.) * (x - 46.) + (z - 12.) * (z - 12.), 4.));
        }

        let mut strips = [0; 2];
        for tri in &self.triangles {
            let pts = tri.map(|id| self.nodes[&id]);
            let first_bend = pts
                .iter()
                .any(|[x, _, z]| *x > 36. + 1e-8 && *x < 39. - 1e-8 && *z > -1. + 1e-8 && *z < 2. - 1e-8);
            if first_bend {
                if pts.iter().all(|p| p[1] <= lo + 1e-8) {
                    strips[0] += 1;
                } else if pts.iter().all(|p| p[1] >= hi - 1e-8) {
                    strips[1] += 1;
                } else {
                    panic!("bend triangle spans slot interior")
                }
            }
            // Normal at the descendant mounting hole must point along its reference skin.
            if tri.iter().filter(|v| mount.contains(v)).count() >= 2 {
                let [a, b, c] = pts;
                let normal_y = (b[2] - a[2]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2]);
                assert!(normal_y < -1e-10);
                assert!(pts.iter().all(|p| near(p[1], 1.)));
            }
        }
        assert!(strips.into_iter().all(|n| n > 0));
    }
}

fn area(report: &str, label: &str) -> f64 {
    report
        .lines()
        .find_map(|l| l.strip_prefix(label))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

#[test]
fn slot_and_descendant_flange_follow_revisions_and_ignore_bend_declaration_order() {
    let p = Project::new("slotted-channel");
    let export = || p.run(&["--shell-deck", "channel.inp"]);
    let mut previous = None;
    for (y, w) in [(8., 2.), (11., 3.)] {
        p.write(
            "slotted_channel.fg",
            &PART
                .replace("slot_start = 8", &format!("slot_start = {y}"))
                .replace("slot_width = 2", &format!("slot_width = {w}")),
        );
        p.write("study.fg", STUDY);
        let report = export().unwrap();
        assert!(report.contains("walls 3\nbends 2\n") && report.contains("holes 2\n"));
        let deck = fs::read_to_string(p.0.join("channel.inp")).unwrap();
        Deck::parse(&deck).check(y, w);
        p.write(
            "study.fg",
            &STUDY.replace("[\"raised\", \"returned\"]", "[\"returned\", \"raised\"]"),
        );
        assert_eq!(export().unwrap(), report);
        assert_eq!(fs::read_to_string(p.0.join("channel.inp")).unwrap(), deck);
        let cad = area(&report, "CAD midsurface area ");
        let mesh = area(&report, "mesh area ");
        if let Some((last_cad, last_mesh)) = previous {
            let removed = 6. + (3. - 2.8) * std::f64::consts::FRAC_PI_2;
            assert!(f64::abs(last_cad - cad - removed) < 2e-6);
            assert!(f64::abs(last_mesh - mesh - removed) < 0.01);
        }
        previous = Some((cad, mesh));
    }
}

#[test]
fn omitted_or_repeated_bends_and_partial_cut_groups_refuse_export() {
    let p = Project::new("slotted-refusal");
    p.write("slotted_channel.fg", PART);
    p.write("study.fg", STUDY);
    let export = || p.run(&["--shell-deck", "channel.inp"]);
    export().unwrap();
    let saved = fs::read(p.0.join("channel.inp")).unwrap();
    for (bad, reason) in [
        (
            STUDY.replace("[\"raised\", \"returned\"]", "[\"raised\"]"),
            "every ordinary bend",
        ),
        (
            STUDY.replace("[\"raised\", \"returned\"]", "[\"raised\", \"raised\"]"),
            "distinct flanges",
        ),
        (STUDY.replace("[\"service_cut\"]", "[\"raised\"]"), "exterior"),
    ] {
        p.write("study.fg", &bad);
        let err = export().unwrap_err();
        assert!(err.contains(reason), "{err}");
        assert_eq!(fs::read(p.0.join("channel.inp")).unwrap(), saved);
    }
    p.write("study.fg", STUDY);
    p.write(
        "slotted_channel.fg",
        &PART.replace("length_mm = 6", "length_mm = 2.5"),
    );
    let err = export().unwrap_err();
    assert!(err.contains("two straight tangent edges"), "{err}");
    assert_eq!(fs::read(p.0.join("channel.inp")).unwrap(), saved);
}

#[test]
fn independent_slots_in_one_bend_keep_separate_named_rims() {
    let p = Project::new("two-crossing-slots");
    let part = format!(
        "{PART}\nsketch second_s(on: base.top) {{ opening = rect(corner: (35, 13), size: (6, 2)) }}\nsecond_cut = cutout(second_s, wall: base, crosses_bend: true)\n"
    );
    p.write("slotted_channel.fg", &part);
    p.write(
        "study.fg",
        &STUDY.replace("[\"service_cut\"]", "[\"second_cut\", \"service_cut\"]"),
    );
    let report = p.run(&["--shell-deck", "channel.inp"]).unwrap();
    assert!(report.contains("holes 3\n"), "{report}");
    let deck = Deck::parse(&fs::read_to_string(p.0.join("channel.inp")).unwrap());
    let first: BTreeSet<_> = deck.sets["CUT_service_cut"].iter().copied().collect();
    let second: BTreeSet<_> = deck.sets["CUT_second_cut"].iter().copied().collect();
    assert!(first.is_disjoint(&second));
    for (ring, lo, hi) in [(&first, 8., 10.), (&second, 13., 15.)] {
        let y = ring.iter().map(|v| deck.nodes[v][1]);
        assert!((y.clone().fold(f64::INFINITY, f64::min) - lo).abs() < 1e-8);
        assert!((y.fold(f64::NEG_INFINITY, f64::max) - hi).abs() < 1e-8);
    }
    // The same two rim cycles can also belong to one authored cut operation.
    let grouped = PART.replace(
        "  opening = rect",
        "  second = rect(corner: (x, 13), size: (length_mm, slot_width))\n  opening = rect",
    );
    p.write("slotted_channel.fg", &grouped);
    p.write("study.fg", STUDY);
    let report = p.run(&["--shell-deck", "group.inp"]).unwrap();
    assert!(report.contains("holes 3\n"), "{report}");
    let group = Deck::parse(&fs::read_to_string(p.0.join("group.inp")).unwrap());
    let ids = &group.sets["CUT_service_cut"];
    let members: BTreeSet<_> = ids.iter().copied().collect();
    assert_eq!(members.len(), ids.len());
    assert_eq!(
        members,
        group.sets["LOOP_2"]
            .iter()
            .chain(&group.sets["LOOP_3"])
            .copied()
            .collect()
    );
}
