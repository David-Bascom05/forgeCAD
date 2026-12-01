//! The editor's CalculiX comparison: the study's own deck (`forgecad fea --solid-deck`'s) run by
//! a CalculiX installed on this computer, as a separate process, and its nodal displacements and
//! support reaction set against ours. CalculiX is never linked; where no process can be started
//! (the browser), the comparison says so.
use super::{Study, deck, results::Results};
use forge_fea::Mesh;
use forge_math::Vec3;

/// Our solve against CalculiX's, on the same mesh and case.
#[derive(Clone, Debug, PartialEq)]
pub struct Comparison {
    pub nodes: usize,
    /// The largest displacement magnitude of our solve, mm.
    pub peak_mm: f64,
    /// The largest difference between the two displacements at one node, mm.
    pub max_difference_mm: f64,
    /// The root-sum-square of the differences over that of our displacements.
    pub relative_l2: f64,
    /// The support reaction each solve reports, N.
    pub reaction: Vec3,
    pub reaction_ccx: Vec3,
    /// CalculiX's wall-clock, seconds.
    pub seconds: f64,
}

impl Comparison {
    /// The largest nodal difference over the peak displacement.
    pub fn max_over_peak(&self) -> f64 {
        if self.peak_mm > 0. {
            self.max_difference_mm / self.peak_mm
        } else {
            self.max_difference_mm
        }
    }
}

/// The nodal displacements and nodal forces (by node, from 0) of a CalculiX `.dat` with
/// `*NODE PRINT U,RF` over every node.
pub fn parse(dat: &str, nodes: usize) -> Result<(Vec<Vec3>, Vec<Vec3>), String> {
    let mut u: Vec<Option<Vec3>> = vec![None; nodes];
    let mut rf: Vec<Option<Vec3>> = vec![None; nodes];
    #[derive(PartialEq)]
    enum Block {
        None,
        U,
        Rf,
        Other,
    }
    let mut block = Block::None;
    for row in dat.lines() {
        let fields: Vec<&str> = row.split_whitespace().collect();
        let Some(&first) = fields.first() else { continue };
        match first {
            "displacements" => block = Block::U,
            "forces" => block = Block::Rf,
            "stresses" => block = Block::Other,
            _ if first.bytes().all(|b| b.is_ascii_digit()) && block != Block::None => {
                if block == Block::Other {
                    continue;
                }
                let node: usize = first
                    .parse()
                    .map_err(|_| format!("CalculiX output: bad node {first}"))?;
                let v: Vec<f64> = fields[1..].iter().filter_map(|f| f.parse().ok()).collect();
                if v.len() != 3 || v.iter().any(|x| !x.is_finite()) || node == 0 || node > nodes {
                    return Err(format!("CalculiX output: unreadable row for node {node}"));
                }
                let v = Vec3::new(v[0], v[1], v[2]);
                let slot = if block == Block::U {
                    &mut u[node - 1]
                } else {
                    &mut rf[node - 1]
                };
                if slot.replace(v).is_some() {
                    return Err(format!("CalculiX output: node {node} printed twice"));
                }
            }
            _ => block = Block::None,
        }
    }
    let (us, rfs) = (u.iter().flatten().count(), rf.iter().flatten().count());
    if us != nodes || rfs != nodes {
        return Err(format!(
            "CalculiX output covers {us} of {nodes} nodes' displacements and {rfs} of their forces"
        ));
    }
    Ok((
        u.into_iter().flatten().collect(),
        rf.into_iter().flatten().collect(),
    ))
}

/// The support reaction: the nodal forces summed over the restrained directions, as our solve
/// sums its own (a direction is free where its bit, x 1, y 2, z 4, is set in `free`).
pub fn reaction(forces: &[Vec3], mesh: &Mesh, restraints: Option<&(Vec<u8>, Vec<usize>)>) -> Vec3 {
    let mut free = vec![7_u8; forces.len()];
    match restraints {
        Some((mask, _)) => free.iter_mut().zip(mask).for_each(|(f, &m)| *f = m),
        None => {
            for &n in &mesh.fixed {
                if let Some(f) = free.get_mut(n) {
                    *f = 0;
                }
            }
        }
    }
    let mut r = Vec3::ZERO;
    for (f, &m) in forces.iter().zip(&free) {
        r += Vec3::new(
            if m & 1 == 0 { f.x } else { 0. },
            if m & 2 == 0 { f.y } else { 0. },
            if m & 4 == 0 { f.z } else { 0. },
        );
    }
    r
}

/// Our results against CalculiX's displacements and reaction.
pub fn compare(ours: &Results, theirs: &[Vec3], reaction_ccx: Vec3, seconds: f64) -> Comparison {
    let (mut peak, mut max, mut diff2, mut norm2) = (0_f64, 0_f64, 0., 0.);
    for (a, b) in ours.u.iter().zip(theirs) {
        let d = (*a - *b).length();
        peak = peak.max(a.length());
        max = max.max(d);
        diff2 += d * d;
        norm2 += a.dot(*a);
    }
    Comparison {
        nodes: theirs.len(),
        peak_mm: peak,
        max_difference_mm: max,
        relative_l2: if norm2 > 0. {
            (diff2 / norm2).sqrt()
        } else {
            diff2.sqrt()
        },
        reaction: ours.reaction,
        reaction_ccx,
        seconds,
    }
}

/// The CalculiX program to run: `FORGE_CCX`, else `ccx` on `PATH`; none in the browser.
pub fn program() -> Option<std::path::PathBuf> {
    #[cfg(target_arch = "wasm32")]
    {
        None
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        if let Some(p) = std::env::var_os("FORGE_CCX").filter(|p| !p.is_empty()) {
            return Some(p.into());
        }
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path)
            .map(|d| d.join("ccx"))
            .find(|p| p.is_file())
    }
}

/// Write the study's deck, run CalculiX on it in a scratch folder, and compare its answer with
/// ours. One thread, so a repeat gives the same numbers.
pub fn run(
    study: &Study,
    mesh: &Mesh,
    restraints: Option<&(Vec<u8>, Vec<usize>)>,
    ours: &Results,
) -> Result<Comparison, String> {
    let text = deck::text(mesh, study, restraints.map(|(f, t)| (f.as_slice(), t.as_slice())))?;
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (text, ours);
        Err("CalculiX runs only in the desktop app".into())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::sync::atomic::{AtomicU32, Ordering};
        static RUN: AtomicU32 = AtomicU32::new(0);
        let ccx = program().ok_or("CalculiX (ccx) is not installed; set FORGE_CCX to its program")?;
        let dir = forge_dirs::temp_dir().join(format!(
            "forge-ccx-{}-{}",
            forge_dirs::process_id(),
            RUN.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).map_err(|e| format!("CalculiX scratch folder: {e}"))?;
        let outcome = (|| {
            std::fs::write(dir.join("study.inp"), text).map_err(|e| format!("CalculiX deck: {e}"))?;
            let start = std::time::Instant::now();
            let out = std::process::Command::new(&ccx)
                .args(["-i", "study"])
                .current_dir(&dir)
                .env("OMP_NUM_THREADS", "1")
                .env("CCX_NPROC_RESULTS", "1")
                .output()
                .map_err(|e| format!("CalculiX did not start ({}): {e}", ccx.display()))?;
            let seconds = start.elapsed().as_secs_f64();
            let log = String::from_utf8_lossy(&out.stdout);
            if let Some(line) = log.lines().find(|l| l.contains("*ERROR")) {
                return Err(format!("CalculiX: {}", line.trim()));
            }
            if !out.status.success() || !log.contains("Job finished") {
                return Err(format!("CalculiX stopped ({})", out.status));
            }
            let dat = std::fs::read_to_string(dir.join("study.dat"))
                .map_err(|e| format!("CalculiX output: {e}"))?;
            let (u, forces) = parse(&dat, mesh.points.len())?;
            Ok(compare(ours, &u, reaction(&forces, mesh, restraints), seconds))
        })();
        let _ = std::fs::remove_dir_all(&dir);
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAT: &str = "

 displacements (vx,vy,vz) for set NALL and time  0.1000000E+01

         1  1.000000E-03  0.000000E+00  0.000000E+00
         2  2.000000E-03 -1.000000E-03  0.000000E+00

 forces (fx,fy,fz) for set NALL and time  0.1000000E+01

         1 -5.000000E+00  0.000000E+00  0.000000E+00
         2  0.000000E+00  0.000000E+00  0.000000E+00

 stresses (elem, integ.pnt.,sxx,syy,szz,sxy,sxz,syz) for set SOLID and time  0.1000000E+01

         1   1  1.0E+00  0.0E+00  0.0E+00  0.0E+00  0.0E+00  0.0E+00
";

    #[test]
    fn reads_displacements_and_forces() {
        let (u, f) = parse(DAT, 2).unwrap();
        assert_eq!(u, vec![Vec3::new(1e-3, 0., 0.), Vec3::new(2e-3, -1e-3, 0.)]);
        assert_eq!(f[0], Vec3::new(-5., 0., 0.));
        let mesh = Mesh {
            points: vec![Vec3::ZERO; 2],
            cells: vec![],
            fixed: vec![0],
            loaded: vec![],
        };
        assert_eq!(reaction(&f, &mesh, None), Vec3::new(-5., 0., 0.));
        assert!(parse(DAT, 3).unwrap_err().contains("2 of 3"));
    }

    #[test]
    fn compares_against_our_peak() {
        let ours = Results {
            u: vec![Vec3::new(1e-3, 0., 0.), Vec3::new(2e-3, 0., 0.)],
            stress: vec![],
            von_mises: vec![],
            reaction: Vec3::new(-5., 0., 0.),
            applied: Vec3::new(5., 0., 0.),
            free_residual_n: 0.,
            iterative: None,
            unknowns: 6,
            seconds: 0.,
        };
        let c = compare(
            &ours,
            &[Vec3::new(1e-3, 0., 0.), Vec3::new(2e-3, 1e-6, 0.)],
            Vec3::new(-5., 0., 0.),
            0.,
        );
        assert_eq!(c.peak_mm, 2e-3);
        assert!((c.max_difference_mm - 1e-6).abs() < 1e-18);
        assert!((c.max_over_peak() - 5e-4).abs() < 1e-12);
    }
}
