//! The cut stock tinted by who and what cut it (research/cam/sim/face-colors.md): each column
//! records the cut that made its top (`ZMap::mark`: the sim's (op, tool) and the surface the
//! cutter's envelope left there, from its slope against the tool's axis), and the drawing tints
//! cut faces by tool, op or surface kind; the stock as it came stays plain, a gouge stays red.

use forge_render::camsim::draw::{self, StockColour, look};
use forge_render::camsim::timeline::push_path;
use forge_render::camsim::zmap::{Cutter, Surf, ZMap};
use forge_render::camsim::{Sim, timeline::Seg};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn machined() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/machined")
}

fn line(from: [f64; 3], to: [f64; 3]) -> Vec<Seg> {
    let p = forge_cam::ops::OpPath {
        tool: 0,
        start: from,
        moves: vec![forge_cam::ops::PMove::Line {
            to,
            f: 600.0,
            phase: forge_cam::ops::Phase::Cut,
        }],
        rpm: 1000.0,
        coolant: forge_post::Coolant::Off,
    };
    let mut segs = vec![];
    push_path(0, 0, &p, &mut segs, 0.0);
    segs
}

fn mark(z: &ZMap, p: [f64; 2]) -> Option<(usize, usize, Surf)> {
    let (i, j) = z.cell_of(p).unwrap();
    z.mark_of(j * z.nx + i)
}

/// A flat end mill's slot: its bottom is floor, marked with the paint cutting; the stock beside
/// it is unmarked; with no paint (0), nothing is recorded.
#[test]
fn a_flat_slots_bottom_is_floor_and_the_rest_is_plain() {
    let mut z = ZMap::new([0.0, 0.0, 0.0], [100.0, 40.0, 10.0], 40_000);
    z.tools = 3;
    // op 1, tool 2: id 1 × 3 + 2 + 1
    z.paint = 6;
    let segs = line([10.0, 20.0, 6.0], [90.0, 20.0, 6.0]);
    z.cut(&segs[0], 0.0, 1.0, &Cutter::flat(5.0));
    assert_eq!(mark(&z, [50.0, 20.0]), Some((1, 2, Surf::Floor)));
    assert_eq!(
        mark(&z, [50.0, 23.0]),
        Some((1, 2, Surf::Floor)),
        "the flat end, to its rim"
    );
    assert_eq!(mark(&z, [50.0, 30.0]), None, "uncut");
    let mut y = ZMap::new([0.0, 0.0, 0.0], [100.0, 40.0, 10.0], 40_000);
    y.cut(&segs[0], 0.0, 1.0, &Cutter::flat(5.0));
    assert!(y.mark.iter().all(|&m| m == 0), "no paint, no record");
}

/// A ball's groove: under its centre floor, up its sides blend in a 2.5D op and freeform in a
/// 3D one. Each class from the envelope's slope where it made the top (its rim's wall is
/// `a_balls_classes_follow_its_slope`'s).
#[test]
fn a_ball_groove_is_floor_then_blend_or_freeform_then_wall() {
    let segs = line([10.0, 20.0, 6.0], [90.0, 20.0, 6.0]);
    for free in [false, true] {
        let mut z = ZMap::new([0.0, 0.0, 0.0], [100.0, 40.0, 10.0], 400_000);
        z.paint = 1;
        z.freeform = free;
        z.cut(&segs[0], 0.0, 1.0, &Cutter::ball(3.0));
        assert_eq!(mark(&z, [50.0, 20.0]).unwrap().2, Surf::Floor);
        // 2 mm off: the ball's side leans 41.8° from the axis
        let side = if free { Surf::Freeform } else { Surf::Blend };
        assert_eq!(mark(&z, [50.0, 22.0]).unwrap().2, side);
        // 0.3 mm in from its rim: 64°, still between
        assert_eq!(mark(&z, [50.0, 22.7]).unwrap().2, side);
    }
}

/// The class follows the slope: a floor within 10° of square to the axis, a wall within 10° of
/// parallel, between them the tool's corner.
#[test]
fn a_balls_classes_follow_its_slope() {
    let ball = Cutter::ball(5.0);
    // probes clear of the thresholds by more than a sample's angle (64 samples: near the rim one
    // spans some degrees)
    for d in [0.0, 0.5, 0.8, 1.2, 2.5, 4.0, 4.7, 4.95, 4.99] {
        let (_, c) = ball.at_c(d).unwrap();
        let deg = forge_math::dmath::asin(d / 5.0).to_degrees();
        let want = if deg <= 9.5 {
            Some(Surf::Floor as u8)
        } else if deg >= 80.5 {
            Some(Surf::Wall as u8)
        } else if (10.5..=79.5).contains(&deg) {
            Some(Surf::Blend as u8)
        } else {
            None // within the samples' step of a threshold
        };
        if let Some(w) = want {
            assert_eq!(c, w, "at {d} mm ({deg:.1}°)");
        }
    }
}

/// The flange played to its end: every cut column carries an op and a tool the timeline says
/// cut together; each tool that cut is in the marks; the paint ids read back.
#[test]
fn the_flanges_marks_name_who_cut_them() {
    let src = std::fs::read_to_string(machined().join("flange_cam.fg")).unwrap();
    let mut sim = Sim::open(&src, &machined());
    let pairs: BTreeSet<(usize, usize)> = sim
        .tl
        .segs
        .iter()
        .map(|g| (g.op as usize, g.tool as usize))
        .collect();
    for g in sim.tl.segs.iter().take(50) {
        let (id, _) = sim.paint_of(g);
        assert_eq!(sim.paint_parts(id), (g.op as usize, g.tool as usize));
    }
    let end = sim.tl.total;
    sim.stock_at(end).unwrap();
    let (z, _) = sim.stock_shown().unwrap();
    let mut seen = BTreeSet::new();
    let mut cut = 0;
    for k in 0..z.nx * z.ny {
        if let Some((op, tool, _)) = z.mark_of(k) {
            assert!(pairs.contains(&(op, tool)), "({op}, {tool}) never cut together");
            seen.insert(tool);
            cut += 1;
        }
    }
    assert!(cut > 0);
    let cutting: BTreeSet<usize> = sim
        .tl
        .segs
        .iter()
        .filter(|g| g.kind != forge_render::camsim::timeline::Kind::Rapid)
        .map(|g| g.tool as usize)
        .collect();
    assert!(
        seen.len() >= 2 && seen.is_subset(&cutting),
        "{seen:?} of {cutting:?}"
    );
}

/// Drawn tinted: the stock as it came keeps the material's colour, a cut face takes its tool's
/// (op's, surface's) tint; the same triangles' places in every mode but Compare's runs.
#[test]
fn the_tinted_stock_is_drawn_by_mark() {
    let src = std::fs::read_to_string(machined().join("flange_cam.fg")).unwrap();
    let mut sim = Sim::open(&src, &machined());
    let end = sim.tl.total;
    sim.stock_at(end).unwrap();
    let (z, _) = sim.stock_shown().unwrap();
    let colours = |mode: StockColour| {
        let mut out = vec![];
        draw::stock(z, None, mode, 0.01, &mut out);
        out
    };
    let plain = colours(StockColour::Material);
    for mode in [StockColour::ByTool, StockColour::ByOp, StockColour::BySurface] {
        let out = colours(mode);
        assert!(!out.is_empty());
        // tinted faces are there, and they are lit tints, not the plain metal
        let tinted = out
            .iter()
            .filter(|v| {
                let c = v.colour;
                // a shaded grey has equal channels within the material's own tint
                (c[0] - c[2]).abs() > 0.02 || (c[1] - c[2]).abs() > 0.02
            })
            .count();
        assert!(tinted * 10 > out.len(), "{mode:?}: {tinted} of {}", out.len());
        // the stock's bottom and outer sides (never cut) stay plain
        let plain_left = out
            .iter()
            .filter(|v| {
                let c = v.colour;
                (c[0] - c[2]).abs() < 0.02 && (c[1] - c[2]).abs() < 0.02
            })
            .count();
        assert!(plain_left > 0, "{mode:?}: the uncut stock is plain");
    }
    assert!(plain.iter().all(|v| (v.colour[0] - v.colour[2]).abs() < 0.02));
    // the legend's tints are distinct, and none is the gouge's red or the selection's blue
    for (i, a) in look::TINTS.iter().enumerate() {
        assert_ne!(*a, look::GOUGE);
        assert_ne!(*a, look::SELECTED);
        for b in &look::TINTS[i + 1..] {
            assert_ne!(a, b);
        }
    }
}

/// The mould core's 3D finishing: its tool's corner leaves freeform, its flats floor.
#[test]
fn the_mould_cores_finish_is_freeform() {
    let src = std::fs::read_to_string(machined().join("mold_core_finish_cam.fg")).unwrap();
    let mut sim = Sim::open(&src, &machined());
    let end = sim.tl.total;
    sim.stock_at(end).unwrap();
    let (z, _) = sim.stock_shown().unwrap();
    let mut by = [0usize; 4];
    for k in 0..z.nx * z.ny {
        if let Some((_, _, s)) = z.mark_of(k) {
            by[s as usize] += 1;
        }
    }
    eprintln!(
        "floor {} wall {} blend {} freeform {}",
        by[0], by[1], by[2], by[3]
    );
    assert!(by[Surf::Freeform as usize] > 0, "{by:?}");
    assert!(by[Surf::Floor as usize] > 0, "{by:?}");
}
