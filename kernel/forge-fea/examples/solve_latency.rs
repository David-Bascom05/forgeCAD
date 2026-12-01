//! In-process release latency on a connected cantilever brick. Run with
//! `cargo run --release -p forge-fea --example solve_latency`.
//! Each sample returns either a newly prepared model or the full solved field.
//! Timings exclude mesh generation, output comparison, teardown and I/O. They
//! include allocations within the kernel. "Cold" means a new model for that
//! measurement, with the process already warm.
use forge_fea::{EDGES, Mesh, PreparedModel, ResultField, solve};
use forge_math::Vec3;
use std::hint::black_box;
use std::time::{Duration, Instant};

const YOUNG: f64 = 210_000.;
const POISSON: f64 = 0.3;
const FORCES: [Vec3; 4] = [
    Vec3::new(120., 0., 0.),
    Vec3::new(0., -85., 0.),
    Vec3::new(0., 0., 55.),
    Vec3::new(-90., 35., 57.),
];

// A connected 40 x 20 x 15 mm brick, clamped at x=0 and loaded on x=40.
// Each brick splits into six positive tetrahedra around its 000--111 diagonal.
// The shared quadratic nodes live on the half-step lattice.
fn brick(n: usize) -> Mesh {
    let side = 2 * n + 1;
    let index = |x, y, z| x + side * (y + side * z);
    let mut mesh = Mesh {
        points: Vec::new(),
        cells: Vec::new(),
        fixed: Vec::new(),
        loaded: Vec::new(),
    };
    for z in 0..side {
        for y in 0..side {
            for x in 0..side {
                if x == 0 {
                    mesh.fixed.push(index(x, y, z));
                }
                mesh.points
                    .push(Vec3::new(40. * x as f64, 20. * y as f64, 15. * z as f64) / (2 * n) as f64);
            }
        }
    }
    for z in 0..n {
        for y in 0..n {
            for x in 0..n {
                let corners: [usize; 8] = std::array::from_fn(|i| {
                    index(
                        2 * (x + (i & 1)),
                        2 * (y + ((i >> 1) & 1)),
                        2 * (z + ((i >> 2) & 1)),
                    )
                });
                for (a, b) in [(1, 3), (3, 2), (2, 6), (6, 4), (4, 5), (5, 1)] {
                    let tet = [0, a, b, 7].map(|i| corners[i]);
                    let mut cell = [0; 10];
                    cell[..4].copy_from_slice(&tet);
                    for (edge, (i, j)) in EDGES.into_iter().enumerate() {
                        cell[4 + edge] = (tet[i] + tet[j]) / 2;
                    }
                    mesh.cells.push(cell);
                }
                if x + 1 == n {
                    for triangle in [[1, 3, 7], [1, 7, 5]] {
                        let [a, b, c] = triangle.map(|i| corners[i]);
                        mesh.loaded.push([a, b, c, (a + b) / 2, (b + c) / 2, (c + a) / 2]);
                    }
                }
            }
        }
    }
    mesh
}

fn field_bits(field: &ResultField) -> Vec<u64> {
    let xyz = |v: Vec3| [v.x, v.y, v.z].map(f64::to_bits);
    let mut bits: Vec<_> = field.u.iter().flat_map(|&v| xyz(v)).collect();
    bits.extend(xyz(field.reaction));
    bits.extend(xyz(field.moment_error));
    bits.extend([field.loaded_area, field.volume, field.mean_inward_mm].map(f64::to_bits));
    bits.extend(field.stress.iter().flat_map(|s| s.map(f64::to_bits)));
    bits.extend(xyz(field.mean_loaded_u));
    bits.extend(field.axial_mpa.iter().map(|s| s.to_bits()));
    bits.push(field.free_residual_n.to_bits());
    bits
}

fn measure<T>(work: impl FnOnce() -> T) -> (T, Duration) {
    let start = Instant::now();
    let result = black_box(work());
    (result, start.elapsed())
}

fn percentiles(mut values: Vec<Duration>) -> [f64; 2] {
    values.sort_unstable();
    [50, 95].map(|percent| {
        let rank = (percent * values.len()).div_ceil(100);
        values[rank - 1].as_secs_f64() * 1000.
    })
}

const RUNS_PER_FORCE: usize = 10;

fn compare(field: &ResultField, expected: &[u64], divisions: usize, load: usize) {
    let actual = field_bits(field);
    assert_eq!(
        actual.len(),
        expected.len(),
        "field length at n={divisions}, load {load}"
    );
    if let Some(index) = actual.iter().zip(expected).position(|(a, b)| a != b) {
        panic!(
            "n={divisions}, load {load}, field word {index}: got {:016x}, expected {:016x}",
            actual[index], expected[index],
        );
    }
}

fn benchmark(n: usize) -> Result<(), String> {
    let mesh = brick(n);
    let retained = PreparedModel::new(&mesh, YOUNG, POISSON)?;
    let mut expected = Vec::new();
    for (load, force) in FORCES.into_iter().enumerate() {
        let cold = solve(&mesh, YOUNG, POISSON, force)?;
        assert_eq!(cold.u.len(), mesh.points.len());
        assert_eq!(cold.axial_mpa.len(), mesh.cells.len());
        assert!((cold.loaded_area - 300.).abs() < 1e-9);
        assert!((cold.volume - 12_000.).abs() < 1e-7);
        let reference = field_bits(&cold);
        compare(&retained.solve_force(force)?, &reference, n, load);
        expected.push(reference);
    }

    let mut prep_times = Vec::new();
    let mut replay_times = Vec::new();
    let mut cold_times = Vec::new();
    for round in 0..RUNS_PER_FORCE {
        for offset in 0..FORCES.len() {
            // Rotate both the load and the order of the three measurements.
            let load = (round + offset) % FORCES.len();
            let force = FORCES[load];
            for step in 0..3 {
                match (round + offset + step) % 3 {
                    0 => {
                        let (model, elapsed) = measure(|| PreparedModel::new(&mesh, YOUNG, POISSON));
                        drop(model?);
                        prep_times.push(elapsed);
                    }
                    1 => {
                        let (field, elapsed) = measure(|| retained.solve_force(force));
                        compare(&field?, &expected[load], n, load);
                        replay_times.push(elapsed);
                    }
                    _ => {
                        let (field, elapsed) = measure(|| solve(&mesh, YOUNG, POISSON, force));
                        compare(&field?, &expected[load], n, load);
                        cold_times.push(elapsed);
                    }
                }
            }
        }
    }
    let [prep50, prep95] = percentiles(prep_times);
    let [replay50, replay95] = percentiles(replay_times);
    let [cold50, cold95] = percentiles(cold_times);
    println!(
        "{n},{},{},{},{},{},{prep50:.3},{prep95:.3},{replay50:.3},{replay95:.3},{cold50:.3},{cold95:.3}",
        mesh.cells.len(),
        mesh.points.len(),
        3 * (mesh.points.len() - mesh.fixed.len()),
        FORCES.len(),
        RUNS_PER_FORCE * FORCES.len(),
    );
    Ok(())
}

fn main() -> Result<(), String> {
    println!("# nearest-rank p50/p95 in milliseconds");
    for force in FORCES {
        println!("# tip-face force in N = ({}, {}, {})", force.x, force.y, force.z);
    }
    println!(
        "subdivisions,cells,nodes,free_dof,force_variants,samples_per_phase,prep_p50_ms,prep_p95_ms,replay_p50_ms,replay_p95_ms,cold_p50_ms,cold_p95_ms"
    );
    for n in [1, 2, 3, 4] {
        benchmark(n)?;
    }
    Ok(())
}
