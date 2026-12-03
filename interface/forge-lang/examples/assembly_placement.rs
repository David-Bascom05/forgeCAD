//! In-process native assembly placement timing. Pass the primary .fg file, a
//! text revision with different placements and the number of measured runs.
//! Both texts resolve relative references from the primary document's directory.
use forge_lang::{Options, Run, asm::AsmOut, build::Cache};
use forge_math::{Frame, hash::Hash128};
use std::{env, fs, path::PathBuf, time::Instant};

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Fresh,
    Unchanged,
    Edit,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::Fresh => "fresh application cache",
            Self::Unchanged => "retained unchanged",
            Self::Edit => "retained placement edit",
        }
    }
}

struct Sample {
    parse: f64,
    load: f64,
    anchors: f64,
    solve: f64,
    document: f64,
}

fn report(samples: &[Sample], label: &str, metric: fn(&Sample) -> f64) {
    let mut values = samples.iter().map(metric).collect::<Vec<_>>();
    values.sort_unstable_by(f64::total_cmp);
    let n = values.len();
    let median = (values[(n - 1) / 2] + values[n / 2]) / 2.;
    let p95 = values[n - n / 20 - 1]; // nearest-rank 95th percentile
    println!("{label:<15} {median:>10.3} {p95:>10.3}");
}

type Occurrence = (String, String, Frame);

// Use raw bits even for signed zero. Assembly timing starts after the fresh
// references are built and stops before any comparison or fingerprinting.
fn frame_bits(f: &Frame) -> [u64; 12] {
    let p = f.origin;
    let x = f.x().get();
    let y = f.y().get();
    let z = f.z().get();
    [p.x, p.y, p.z, x.x, x.y, x.z, y.x, y.y, y.z, z.x, z.y, z.z].map(f64::to_bits)
}

fn placement_signature(occurrences: &[Occurrence]) -> u128 {
    let mut hash = Hash128::new();
    hash.str("forgecad.placements/1");
    hash.word(occurrences.len() as u64);
    for (name, definition, pose) in occurrences {
        hash.str(name);
        hash.str(definition);
        for bits in frame_bits(pose) {
            hash.word(bits);
        }
    }
    hash.finish()
}

fn solved(run: Run) -> Result<AsmOut, String> {
    if !run.ok() {
        return Err(run.errors.iter().map(|e| e.text()).collect::<Vec<_>>().join("\n"));
    }
    run.asm.ok_or_else(|| "expected a solved assembly".into())
}

fn measure(
    mode: Mode,
    sources: [&str; 2],
    expected: [&[Occurrence]; 2],
    opts: &Options,
    count: usize,
) -> Result<(), String> {
    let mut cache = Cache::default();
    let mut samples = Vec::new();
    let mut incremental = 0;
    let mut ground_pose_updates = 0;
    let mut under_budget = 0;
    // Warm code and filesystem pages; fresh runs still start with an empty application cache.
    for i in 0..count + 2 {
        let which = usize::from(mode == Mode::Edit && i % 2 == 1);
        let input = std::mem::take(&mut cache);
        let options = opts.clone();
        let start = Instant::now();
        let (run, next) = forge_lang::run(sources[which], options, input);
        let document = start.elapsed().as_secs_f64() * 1000.;
        let parse = run.timings.parse_ms;
        let assembly = solved(run)?;
        if assembly.occurrences.len() != expected[which].len()
            || assembly.occurrences.iter().zip(expected[which]).any(
                |((name, definition, pose), (expected_name, expected_definition, expected_pose))| {
                    name != expected_name
                        || definition != expected_definition
                        || frame_bits(pose) != frame_bits(expected_pose)
                },
            )
        {
            return Err(format!(
                "{}: occurrence inventory or solved frame differs from its fresh solve",
                mode.name()
            ));
        }
        let t = &assembly.timings;
        if i >= 2 {
            incremental += usize::from(t.incremental);
            ground_pose_updates += usize::from(t.ground_pose_update);
            under_budget += usize::from(t.anchors_ms + t.solve_ms < 16.);
            samples.push(Sample {
                parse,
                load: t.load_ms,
                anchors: t.anchors_ms,
                solve: t.solve_ms,
                document,
            });
        }
        if mode != Mode::Fresh {
            cache = next;
        }
    }
    println!(
        "{}: {count} measured, {incremental} incremental, {under_budget} anchor + solve under 16 ms",
        mode.name()
    );
    if mode == Mode::Edit {
        println!("Updated existing ground placements in {ground_pose_updates} of {count} edits");
    }
    println!("{:<15} {:>10} {:>10}", "wall time (ms)", "p50", "p95");
    report(&samples, "root parse", |s| s.parse);
    report(&samples, "assembly load", |s| s.load);
    report(&samples, "anchors", |s| s.anchors);
    report(&samples, "solve", |s| s.solve);
    report(&samples, "anchors + solve", |s| s.anchors + s.solve);
    report(&samples, "document", |s| s.document);
    Ok(())
}

fn main() -> Result<(), String> {
    let usage = "usage: assembly_placement MAIN.fg ALTERNATE.fg [SAMPLES]";
    let mut args = env::args_os().skip(1);
    let main = PathBuf::from(args.next().ok_or(usage)?);
    let alternate = PathBuf::from(args.next().ok_or(usage)?);
    let count = args
        .next()
        .map_or(Ok(32), |s| s.to_string_lossy().parse::<usize>())
        .map_err(|e| format!("samples: {e}"))?;
    if args.next().is_some() || count == 0 || count > usize::MAX - 2 {
        return Err(usage.into());
    }
    // Reading the top-level texts is outside the timer. Assembly dependency
    // reads, allocations and result construction are inside the document timer.
    let read = |path: &PathBuf| fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()));
    let source = read(&main)?;
    let revised = read(&alternate)?;
    let opts = Options {
        dir: main.parent().map(|p| p.to_owned()),
        render: false,
        comp_anchors: false,
        meshes: false,
        checks: false,
        overlap: false,
        expects: false,
        ..Default::default()
    };
    // Build independent references, then check every measured result after its timer.
    let reference = |text: &str| {
        solved(forge_lang::run(text, opts.clone(), Cache::default()).0).map(|assembly| assembly.occurrences)
    };
    let before = reference(&source)?;
    let after = reference(&revised)?;
    if before.len() != after.len()
        || before
            .iter()
            .zip(&after)
            .any(|((n, d, _), (m, e, _))| n != m || d != e)
    {
        return Err("alternate changes occurrence names, definitions or order".into());
    }
    let changed = before
        .iter()
        .zip(&after)
        .filter(|(a, b)| frame_bits(&a.2) != frame_bits(&b.2))
        .count();
    if changed == 0 {
        return Err("alternate moves no solved occurrence".into());
    }
    println!("Original placements {:032x}", placement_signature(&before));
    println!("Revised placements {:032x}", placement_signature(&after));
    println!("Changed placements {changed} of {}", before.len());
    for mode in [Mode::Fresh, Mode::Unchanged, Mode::Edit] {
        measure(mode, [&source, &revised], [&before, &after], &opts, count)?;
    }
    Ok(())
}
