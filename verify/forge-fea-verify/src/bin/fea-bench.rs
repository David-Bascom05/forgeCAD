//! fea-bench le1|le10|le11 [--quick] [--direct|--iterative]: one NAFEMS case at its reporting mesh, with the
//! wall-clock of the whole case and the process's peak resident memory, for before/after
//! comparisons of the solver. One case per process, so each peak is that case's own.
use forge_fea_verify::cases;
use std::time::Instant;

fn peak_kib() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    status
        .lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))
        .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let quick = args.iter().any(|a| a == "--quick");
    let method = if args.iter().any(|a| a == "--direct") {
        forge_fea::general::Method::Direct
    } else if args.iter().any(|a| a == "--iterative") {
        forge_fea::general::Method::Iterative
    } else {
        forge_fea::general::Method::Automatic
    };
    forge_fea_verify::set_method(method);
    let pick = |q: [usize; 3], f: [usize; 3]| if quick { q } else { f };
    let start = Instant::now();
    let case = match args.first().map(String::as_str) {
        Some("le1") => {
            let n = pick([8, 12, 0], [24, 36, 0]);
            cases::le1([n[0], n[1]], 0.05)
        }
        Some("le10") => cases::le10(pick([6, 8, 4], [16, 24, 8]), 0.05),
        Some("le11") => cases::le11(pick([4, 10, 6], [12, 30, 16]), 0.07),
        _ => {
            eprintln!("usage: fea-bench le1|le10|le11 [--quick]");
            std::process::exit(2);
        }
    };
    let wall = start.elapsed().as_secs_f64();
    match case {
        Ok(case) => {
            for c in &case.checks {
                println!(
                    "{} {} {:.6e} (target {:.6e})",
                    case.name, c.quantity, c.value, c.target
                );
            }
            let (dofs, stats) = forge_fea_verify::last_solve().unwrap_or((0, None));
            println!(
                "{} {method:?} unknowns {dofs} wall {:.3} s peak {:.1} MiB{}",
                case.name,
                wall,
                peak_kib().map_or(f64::NAN, |k| k as f64 / 1024.),
                stats.map_or(String::new(), |s| format!(
                    " · CG {} iterations to {:.1e}, linear level {} nodes",
                    s.iterations, s.relative_residual, s.coarse_nodes
                ))
            );
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
