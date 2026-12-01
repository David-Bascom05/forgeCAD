//! Time the same guarded proposal, source edit and replay used by the planar shell editor.
use forge_fea_lang::{Preview, ShellEdgeEdit, append_edge_split, apply_edge_edit, preview};
use std::{
    env, fs,
    path::Path,
    time::{Duration, Instant},
};

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.
}

fn verify_replay(actual: &Preview, cold: &Preview) -> Result<(), String> {
    if actual.signature() != cold.signature()
        || actual.report != cold.report
        || actual.quality_issue != cold.quality_issue
    {
        return Err("the live mesh, report or quality diagnostic differs from a fresh reconstruction".into());
    }
    Ok(())
}

// Exercise the newly appended cells first, then look further if the study's quality threshold
// rules out another split in that patch. Correctness only: never time this search.
fn check_second_split(path: &Path, source: &str, actual: &mut Preview, cold: &Preview) -> Result<(), String> {
    let (element, edge) = (1..=actual.mesh.triangles.len())
        .rev()
        .flat_map(|id| (1..=3).map(move |edge| (id, edge)))
        .find(|&(id, edge)| actual.edge_split(id, edge).is_ok())
        .ok_or("fixture needs a second eligible edge")?;
    let expected = append_edge_split(source, cold, element, edge)?;
    let second = apply_edge_edit(actual, source, ShellEdgeEdit::Split, element, edge)?;
    if second != expected {
        return Err("second live edit authored different source from a fresh preview".into());
    }
    verify_replay(actual, &preview(path, &second)?)
}

fn live(path: &Path, source: &str, element: usize, edge: usize, repetitions: usize) -> Result<(), String> {
    let mut expected_source = None;
    println!("run,nodes,elements,first_pick_ms,click_apply_ms,replay_ms");
    for run in 1..=repetitions {
        let mut actual = preview(path, source)?;
        let nodes = actual.mesh.points.len();
        let elements = actual.mesh.triangles.len();
        // Match an editor click after the initial pick. Computing the expected recipe here
        // would warm the mesh fingerprint before the user actually asks to apply the edit.
        let started = Instant::now();
        actual.edge_split(element, edge)?;
        let first_pick = started.elapsed();
        let started = Instant::now();
        let edited = apply_edge_edit(&mut actual, source, ShellEdgeEdit::Split, element, edge)?;
        let applied = started.elapsed();
        let started = Instant::now();
        let cold = preview(path, &edited)?;
        let replay = started.elapsed();
        if actual.mesh.points.len() != nodes + 1 || actual.mesh.triangles.len() != elements + 2 {
            return Err("live split produced unexpected mesh counts".into());
        }
        verify_replay(&actual, &cold)?;
        if expected_source.is_none() {
            let oracle = preview(path, source)?;
            expected_source = Some(append_edge_split(source, &oracle, element, edge)?);
            check_second_split(path, &edited, &mut actual, &cold)?;
        }
        if expected_source.as_ref() != Some(&edited) {
            return Err("live edit authored different source from a fresh preview".into());
        }
        println!(
            "{run},{nodes},{elements},{:.6},{:.6},{:.6}",
            ms(first_pick),
            ms(applied),
            ms(replay)
        );
    }
    Ok(())
}

fn run() -> Result<(), String> {
    let args: Vec<_> = env::args().skip(1).collect();
    let live_mode = args.last().is_some_and(|flag| flag == "--live");
    let positional = &args[..args.len() - usize::from(live_mode)];
    let [study, element, edge, repetitions] = positional else {
        return Err("usage: split_latency STUDY.fg ELEMENT LOCAL_EDGE REPETITIONS [--live]".into());
    };
    let number = |s: &str| s.parse::<usize>().map_err(|e| e.to_string());
    let (element, edge, repetitions) = (number(element)?, number(edge)?, number(repetitions)?);
    if repetitions == 0 {
        return Err("at least one repetition is required".into());
    }
    let path = Path::new(study);
    let source = fs::read_to_string(path).map_err(|e| e.to_string())?;
    if live_mode {
        return live(path, &source, element, edge, repetitions);
    }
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
