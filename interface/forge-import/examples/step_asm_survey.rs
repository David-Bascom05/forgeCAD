//! `step_asm_survey FILE..`: one JSON line per STEP file, what its assembly comes to before and
//! after the importer places its uses. The files are read as data; nothing is written.
//!
//! - `uses`: next assembly usage occurrences the walk found; `asks`: placements that move a part or
//!   extra uses of one (`Stats::assembly`); `incomplete`: the walk skipped a use.
//! - `before`: the solids merged where each stands in its own product's coordinates, as the
//!   importer did: right only where nothing is asked (`asks == 0`).
//! - `after`: the file as one part (`import(FILE)`): every use placed; and as documents
//!   (`forgecad import`): `occurrences`, `parts`. `right_after`: the part valid wherever the merge
//!   was, or refused for a named reason (an incomplete walk), with as many solids as uses.
use forge_agent::json::Json;

fn main() {
    for path in std::env::args().skip(1) {
        let Ok(data) = std::fs::read(&path) else { continue };
        let name = std::path::Path::new(&path)
            .file_name()
            .map_or(String::new(), |n| n.to_string_lossy().into_owned());
        let mut f: Vec<(&str, Json)> = vec![("file", name.as_str().into())];
        match forge_step::import(&data, &forge_step::Limits::default()) {
            Err(e) => f.push(("error", e.to_string().as_str().into())),
            Ok(imp) => {
                let valid = |b: &forge_topo::Body| forge_topo::check::check(b).is_empty();
                let mut merged = forge_topo::Body::new();
                for s in &imp.solids {
                    merged.append(&s.body);
                }
                let asks = imp.stats.assembly;
                let before_valid = !imp.solids.is_empty() && valid(&merged);
                f.push(("solids", (imp.solids.len() as f64).into()));
                f.push((
                    "uses",
                    (imp.products.iter().map(|p| p.uses.len()).sum::<usize>() as f64).into(),
                ));
                f.push(("occurrences_read", (imp.occurrences.len() as f64).into()));
                f.push(("asks", (asks as f64).into()));
                f.push(("incomplete", imp.stats.incomplete_placements.into()));
                f.push(("before_valid", before_valid.into()));
                f.push(("right_before", (before_valid && asks == 0).into()));
                let after = forge_lang::media::whole(&imp);
                let after_valid = after.as_ref().is_ok_and(|b| !imp.solids.is_empty() && valid(b));
                f.push(("after_valid", after_valid.into()));
                if let Err(e) = &after {
                    f.push(("after_refused", format!("{e:?}").as_str().into()));
                }
                let placed = asks > 0 && !imp.occurrences.is_empty();
                let shells = after.as_ref().map_or(0, |b| b.shells.len());
                let want_shells: usize = if placed {
                    imp.occurrences
                        .iter()
                        .filter_map(|o| imp.solids.iter().find(|s| s.entity == o.solid))
                        .map(|s| s.body.shells.len())
                        .sum::<usize>()
                        + imp
                            .solids
                            .iter()
                            .filter(|s| !imp.occurrences.iter().any(|o| o.solid == s.entity))
                            .map(|s| s.body.shells.len())
                            .sum::<usize>()
                } else {
                    merged.shells.len()
                };
                f.push(("shells", (shells as f64).into()));
                f.push(("want_shells", (want_shells as f64).into()));
                match forge_import::step_asm::documents(&imp, &name, "x") {
                    Ok(d) => {
                        f.push(("occurrences", (d.uses as f64).into()));
                        f.push(("parts", (d.parts as f64).into()));
                        f.push(("refused_products", (d.refused.len() as f64).into()));
                    }
                    Err(e) => f.push(("documents", format!("{e:?}").as_str().into())),
                }
                let refused_for_a_reason = after.is_err() && imp.stats.incomplete_placements;
                let right_after = refused_for_a_reason
                    || (after.is_ok() && shells == want_shells && (after_valid || !before_valid));
                f.push(("right_after", right_after.into()));
            }
        }
        println!("{}", Json::obj(f));
    }
}
