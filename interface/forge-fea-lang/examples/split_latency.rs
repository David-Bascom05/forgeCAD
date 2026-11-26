//! Time the same guarded proposal, source edit and replay used by the planar shell editor.
use std::{env, fs, path::Path, time::Instant};

fn run() -> Result<(), String> {
    let args: Vec<_> = env::args().skip(1).collect();
    let [study, element, edge, repetitions] = args.as_slice() else {
        return Err("usage: split_latency STUDY.fg ELEMENT LOCAL_EDGE REPETITIONS".into());
    };
    let number = |s: &str| s.parse::<usize>().map_err(|e| e.to_string());
    let (element, edge, repetitions) = (number(element)?, number(edge)?, number(repetitions)?);
    if repetitions == 0 {
        return Err("at least one repetition is required".into());
    }
    let path = Path::new(study);
    let source = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut reference = None;
    println!("run,nodes,elements,first_pick_ms,repeat_pick_ms,author_ms,replay_ms");
    for run in 1..=repetitions {
        let preview = forge_fea_lang::preview(path, &source)?;
        let started = Instant::now();
        let first = preview.edge_split(element, edge)?;
        let first_pick = started.elapsed();
        let started = Instant::now();
        let again = preview.edge_split(element, edge)?;
        let repeated_pick = started.elapsed();
        if first.world_midpoint != again.world_midpoint || first.new_node != again.new_node {
            return Err("the retained preview returned a different midpoint".into());
        }
        let started = Instant::now();
        let revised = forge_fea_lang::append_edge_split(&source, &preview, element, edge)?;
        let author = started.elapsed();
        let started = Instant::now();
        let result = forge_fea_lang::preview(path, &revised)?;
        let replay = started.elapsed();
        let nodes = preview.mesh.points.len();
        let elements = preview.mesh.triangles.len();
        if result.mesh.points.len() != nodes + 1 || result.mesh.triangles.len() != elements + 2 {
            return Err("replay produced unexpected mesh counts".into());
        }
        let signature = result.signature();
        if reference.get_or_insert_with(|| signature.clone()) != &signature {
            return Err("repeated edits yielded different mesh signatures".into());
        }
        let ms = |t: std::time::Duration| t.as_secs_f64() * 1000.;
        println!(
            "{run},{nodes},{elements},{:.6},{:.6},{:.6},{:.6}",
            ms(first_pick),
            ms(repeated_pick),
            ms(author),
            ms(replay)
        );
    }
    Ok(())
}

fn main() -> std::process::ExitCode {
    if let Err(e) = run() {
        eprintln!("{e}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}
