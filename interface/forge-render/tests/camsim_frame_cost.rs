//! What the stock costs a frame while the simulation plays: the stock played to the frame's time
//! and its mesh built, as the app does each time the playhead moves (`gui_camsim::geometry`),
//! on the mould core's ball-end finishing and on the flange's posted program on the Haas VF-2
//! (its machine run playing). Printed per case: the whole program played from nothing, then
//! frames at a 30 fps clip's pace (mean, p99, worst). A frame of 60 fps has 16.7 ms in all.
//!
//! `cargo test --release --test camsim_frame_cost -- --nocapture --test-threads 1`

use forge_render::camsim::{Sim, draw};
use std::path::{Path, PathBuf};

fn machined() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/machined")
}

fn mould() -> Sim {
    let src = std::fs::read_to_string(machined().join("mold_core_finish_cam.fg")).unwrap();
    Sim::open(&src, &machined())
}

fn flange_vf2() -> Sim {
    let src = std::fs::read_to_string(machined().join("flange_cam.fg"))
        .unwrap()
        .replace("machine(\"generic-vmc3\")", "machine(\"haas-vf-2\")")
        .replace("post: \"fanuc\"", "post: \"haas\"")
        .replace("below: 3)", "below: 6)")
        .replace(
            ", at: (0, 0, -250))",
            ", fixture: vise(\"generic-vise-150\", across: \"y\", clamp: 3))",
        );
    let mut sim = Sim::open(&src, &machined());
    sim.set_source(Some(0)).expect("the VF-2 runs it");
    sim
}

/// (whole program from nothing ms, frame mean, p99, worst ms) for `frames` frames spread over
/// the program, each the stock played to its time and meshed in `colour`.
pub fn frame_costs(sim: &mut Sim, colour: draw::StockColour, frames: usize) -> (f64, f64, f64, f64) {
    let total = sim.tl.total;
    let cells = sim.cells();
    sim.set_cells(cells);
    let t0 = std::time::Instant::now();
    sim.stock_at(total).unwrap();
    let whole = t0.elapsed().as_secs_f64() * 1e3;
    sim.set_cells(cells);
    let mut ms = vec![];
    let mut out = vec![];
    for k in 0..frames {
        let t = total * (k as f64 + 0.5) / frames as f64;
        let f0 = std::time::Instant::now();
        let Some((_, s)) = sim.stock_at(t) else { continue };
        let pm = sim.part_maps.get(s).and_then(|m| m.clone());
        let (z, _) = sim.stock_shown().unwrap();
        out.clear();
        draw::stock(z, pm.as_ref(), colour, 0.01, &mut out);
        ms.push(f0.elapsed().as_secs_f64() * 1e3);
    }
    ms.sort_by(f64::total_cmp);
    let mean = ms.iter().sum::<f64>() / ms.len() as f64;
    let p99 = ms[((ms.len() - 1) as f64 * 0.99).ceil() as usize];
    (whole, mean, p99, ms[ms.len() - 1])
}

fn report(name: &str, sim: &mut Sim, colour: draw::StockColour) {
    let (whole, mean, p99, worst) = frame_costs(sim, colour, 240);
    eprintln!(
        "{name} {colour:?}: whole program {whole:.0} ms; a frame: mean {mean:.2} p99 {p99:.2} worst {worst:.2} ms ({} pieces, {} cells)",
        sim.tl.segs.len(),
        sim.cells()
    );
}

#[test]
fn the_stocks_cost_a_frame() {
    let mut m = mould();
    report("mould finish", &mut m, draw::StockColour::Material);
    report("mould finish", &mut m, draw::StockColour::ByTool);
    report("mould finish", &mut m, draw::StockColour::BySurface);
    let mut f = flange_vf2();
    report("flange on the VF-2", &mut f, draw::StockColour::Material);
    report("flange on the VF-2", &mut f, draw::StockColour::ByTool);
    report("flange on the VF-2", &mut f, draw::StockColour::BySurface);
}
