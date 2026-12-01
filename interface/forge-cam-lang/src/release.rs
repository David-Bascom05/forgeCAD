//! The release check (`forgecad cam F certify`, and the app's Release Check): a whole machining
//! document as a release gate.
//!
//! Every op certified on the path its posted text means (G1–G6, as `cam F`), every program
//! posted and read back, the turning documents with the exact in-process stock and the
//! leftover (`cam F check`), and each milling setup's posted program run on its machine
//! (forge-machine: travel, feeds, every body pair through every move). Any violation is a typed
//! entry; the reply is `forgecad.certify/1`. Exit 0: clean and certified in full; 3: clean but
//! certified only in part (a setup not placed: G5 checked the spans only; the leftover not
//! computed), which `--strict` counts as a violation (1); 1: any violation; 2: the document
//! could not be read.
use forge_agent::json::Json;

/// One violation: the rule, where (a setup, op or program), and what.
pub struct Violation {
    pub rule: String,
    pub at: String,
    pub what: String,
}

pub struct Release {
    pub file: String,
    pub process: &'static str,
    pub certification: String,
    pub violations: Vec<Violation>,
    /// What was not checked, and why (never counted as passed).
    pub not_checked: Vec<String>,
    /// Per setup run on its machine: (setup, program, body pairs, spans).
    pub machine: Vec<(String, String, usize, usize)>,
}

impl Release {
    /// Clean: no violation, and certified in full (or in part when not strict).
    pub fn exit(&self, strict: bool) -> u8 {
        if !self.violations.is_empty() {
            1
        } else if self.certification == "full" {
            0
        } else if strict {
            1
        } else {
            3
        }
    }

    pub fn json(&self, strict: bool) -> Json {
        let s = |x: &str| Json::Str(x.to_string());
        Json::obj(vec![
            ("schema", s("forgecad.certify/1")),
            ("file", s(&self.file)),
            ("process", s(self.process)),
            ("certification", s(&self.certification)),
            ("ok", Json::Bool(self.exit(strict) == 0)),
            ("strict", Json::Bool(strict)),
            ("exit", Json::Num(self.exit(strict) as f64)),
            (
                "violations",
                Json::Arr(
                    self.violations
                        .iter()
                        .map(|v| {
                            Json::obj(vec![("rule", s(&v.rule)), ("at", s(&v.at)), ("what", s(&v.what))])
                        })
                        .collect(),
                ),
            ),
            (
                "not_checked",
                Json::Arr(self.not_checked.iter().map(|x| s(x)).collect()),
            ),
            (
                "machine",
                Json::Arr(
                    self.machine
                        .iter()
                        .map(|(su, p, pairs, spans)| {
                            Json::obj(vec![
                                ("setup", s(su)),
                                ("program", s(p)),
                                ("pairs_checked", Json::Num(*pairs as f64)),
                                ("spans", Json::Num(*spans as f64)),
                            ])
                        })
                        .collect(),
                ),
            ),
        ])
    }

    pub fn text(&self, strict: bool) -> String {
        let mut t = format!(
            "{} ({}): certification {}\n",
            self.file, self.process, self.certification
        );
        for (su, p, pairs, _) in &self.machine {
            t.push_str(&format!(
                "  machine: setup {su}, program {p}: {pairs} body pairs, no contact\n"
            ));
        }
        for n in &self.not_checked {
            t.push_str(&format!("  not checked: {n}\n"));
        }
        for v in &self.violations {
            t.push_str(&format!("  VIOLATION {} at {}: {}\n", v.rule, v.at, v.what));
        }
        t.push_str(&match self.exit(strict) {
            0 => "certified: clean\n".to_string(),
            3 => "certified in part: no violation, but not every check ran (exit 3; --strict refuses)\n"
                .to_string(),
            _ => format!(
                "refused: {} violation(s){}\n",
                self.violations.len(),
                if self.violations.is_empty() {
                    " (certified only in part, --strict)"
                } else {
                    ""
                }
            ),
        });
        t
    }
}

/// A milling document's release check: every error, refused op and unposted program, and each
/// placed setup's posted program run on its machine (`Cam::machine_run`).
pub fn of_milling(cam: &crate::Cam, file: String) -> Release {
    let mut v = vec![];
    let push = |v: &mut Vec<Violation>, rule: &str, at: String, what: String| {
        v.push(Violation {
            rule: rule.into(),
            at,
            what,
        })
    };
    for e in &cam.errors {
        push(&mut v, "error", "document".into(), e.clone());
    }
    for o in &cam.ops {
        if o.status != "built" {
            push(
                &mut v,
                o.code.as_deref().unwrap_or("op"),
                format!("op {}", o.name),
                format!("{}: {}", o.status, o.refusal.clone().unwrap_or_default()),
            );
        }
    }
    for p in &cam.programs {
        if p.text.is_none() || !p.round_trip {
            push(
                &mut v,
                p.code.as_deref().unwrap_or("program"),
                format!("program {}", p.name),
                p.error.clone().unwrap_or_else(|| "not posted".into()),
            );
        }
    }
    if cam.programs.is_empty() {
        push(
            &mut v,
            "program",
            "document".into(),
            "no program(..): nothing is posted".into(),
        );
    }
    let mut not_checked = vec![];
    let mut machine = vec![];
    let mut unrun: Vec<String> = vec![];
    // each setup's posted program on its machine: every body pair through every move
    for (si, s) in cam.sim_setups().iter().enumerate() {
        if !cam
            .programs
            .iter()
            .any(|p| p.setups.contains(&si) && p.text.is_some())
        {
            continue;
        }
        match cam.machine_run(si) {
            // a setup with no `at:` is placed by the simulation (the stock on the table's datum),
            // not by the document: what it meets there says nothing of where the part will be
            // (G5 is already partial for it); its contacts are listed as not checked
            Ok(run) if !run.wcs_given => {
                not_checked.push(format!(
                    "setup {}: not placed (no `at:`): the machine run's placement is the simulation's own, so its {} contact(s) are not judged",
                    s.name,
                    run.contacts.contacts.len()
                ));
            }
            Ok(run) => {
                let mut covered = 0usize;
                let mut held = 0usize;
                // the rotary index blocks (G0 and A, B, C words alone): a swing is no
                // translation of the tool over the part, so G2/G3 do not cover it
                let swing: Vec<usize> = run
                    .text
                    .lines()
                    .enumerate()
                    .filter(|(_, l)| is_index_block(l))
                    .map(|(i, _)| i + 1)
                    .collect();
                // the posted program's op paths, by line (ProgramOut::path_lines)
                let paths: &[(usize, usize, usize)] = cam
                    .programs
                    .iter()
                    .find(|p| p.name == run.program && p.setups.contains(&si))
                    .map_or(&[], |p| &p.path_lines);
                for c in &run.contacts.contacts {
                    // a tool's body against the stock as first given (a superset of what is
                    // there: collide never claims a hit on it) is the certified checker's: G2/G3
                    // take every tool body against the in-process stock, proven, on every move
                    let tool = |n: &str| {
                        n.strip_prefix('T').is_some_and(|r| {
                            r.starts_with(|ch: char| ch.is_ascii_digit())
                                && (r.contains(" cutter") || r.contains(" body "))
                        })
                    };
                    let stock = |n: &str| n == "stock (as given)";
                    let on_swing = swing.contains(&c.line);
                    if !on_swing && ((tool(&c.a) && stock(&c.b)) || (stock(&c.a) && tool(&c.b))) {
                        covered += 1;
                        continue;
                    }
                    // a tool's body near the workholding's box (a superset of a modelled jaw: collide
                    // gives Near there, never Hit) is G2/G3's: every tool body keeps the fixture's
                    // clearance from the fixture as modelled, on every posted move. A Hit stays this
                    // gate's: collide and the certifier disagreeing is shown, never hidden.
                    let fixture = |n: &str| {
                        run.work
                            .iter()
                            .any(|w| w.name == n && w.role == forge_machine::collide::Role::Fixture)
                    };
                    if !on_swing
                        && ((tool(&c.a) && fixture(&c.b)) || (fixture(&c.a) && tool(&c.b)))
                        && held_by_g2g3(&c.verdict, c.line, paths)
                    {
                        held += 1;
                        continue;
                    }
                    let what = match &c.verdict {
                        forge_machine::collide::Verdict::Hit { witness, .. } => format!(
                            "{} hits {} (near ({:.3}, {:.3}, {:.3}))",
                            c.a, c.b, witness[0], witness[1], witness[2]
                        ),
                        forge_machine::collide::Verdict::Near { gap_lo, .. } => {
                            format!("{} and {} not proven clear (gap ≥ {gap_lo:.4} mm)", c.a, c.b)
                        }
                        forge_machine::collide::Verdict::Clear => continue,
                    };
                    let what = if on_swing {
                        format!(
                            "{what}, on the index swing: retract further before the index (a higher clear:), or index in another order"
                        )
                    } else {
                        what
                    };
                    push(
                        &mut v,
                        "machine_collision",
                        format!("setup {}, program {} line {}", s.name, run.program, c.line),
                        what,
                    );
                }
                if covered > 0 {
                    not_checked.push(format!(
                        "setup {}: {covered} moves of a tool body near the stock as first given, a superset: decided by G2/G3 against the in-process stock instead (certified)",
                        s.name
                    ));
                }
                if held > 0 {
                    not_checked.push(format!(
                        "setup {}: {held} moves of a tool body near the workholding's boxes (supersets of the jaws as modelled): decided by G2/G3 against the workholding as modelled instead (fixture_collision; certified)",
                        s.name
                    ));
                }
                for u in &run.contacts.unchecked {
                    not_checked.push(format!("setup {}: {u:?}", s.name));
                }
                machine.push((
                    s.name.clone(),
                    run.program.clone(),
                    run.contacts.pairs_checked,
                    run.contacts.spans,
                ));
            }
            Err(e) => {
                not_checked.push(format!("setup {}: machine run: {e}", s.name));
                unrun.push(s.name.clone());
            }
        }
    }
    // a setup whose program could not be run on its machine is certified only in part, never
    // passed as if it had been
    let mut certification = cam.certification().to_string();
    if !unrun.is_empty() && certification != "refused" {
        certification = format!(
            "{} except the machine run ({})",
            if certification == "full" {
                "full"
            } else {
                certification.as_str()
            },
            unrun.join(", ")
        );
    }
    Release {
        file,
        process: "milling",
        certification,
        violations: v,
        not_checked,
        machine,
    }
}

/// A turning document's release check, from its run with the exact stock (`run_checked`): its
/// errors, its ops (name, status, refusal) and programs (name, posted, why not).
pub fn of_turning(
    file: String,
    certification: &str,
    errors: &[String],
    ops: &[(String, String, Option<String>)],
    programs: &[(String, bool, Option<String>)],
) -> Release {
    let mut v = vec![];
    let mut push = |rule: &str, at: String, what: String| {
        v.push(Violation {
            rule: rule.into(),
            at,
            what,
        })
    };
    for e in errors {
        push("error", "document".into(), e.clone());
    }
    for (name, status, refusal) in ops {
        if status != "built" {
            push(
                "op",
                format!("op {name}"),
                format!("{status}: {}", refusal.clone().unwrap_or_default()),
            );
        }
    }
    for (name, posted, why) in programs {
        if !posted {
            push(
                "program",
                format!("program {name}"),
                why.clone().unwrap_or_else(|| "not posted".into()),
            );
        }
    }
    if programs.is_empty() {
        push(
            "program",
            "document".into(),
            "no lathe_program(..): nothing is posted".into(),
        );
    }
    Release {
        file,
        process: "turning",
        certification: certification.to_string(),
        violations: v,
        not_checked: vec!["machine bodies (turning: G5 travel only, no body collision run)".to_string()],
        machine: vec![],
    }
}

/// A rotary index block (an indexed setup's swing): a rapid with A, B or C words and no linear
/// one (line numbers and comments aside).
pub fn is_index_block(line: &str) -> bool {
    let mut t = String::new();
    let mut depth = 0;
    for ch in line.chars() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            ';' if depth == 0 => break,
            _ if depth == 0 => t.push(ch),
            _ => {}
        }
    }
    let ws: Vec<String> = t.split_whitespace().map(|w| w.to_ascii_uppercase()).collect();
    let rapid = ws.iter().any(|w| w == "G0" || w == "G00");
    let rot = ws.iter().any(|w| w.starts_with(['A', 'B', 'C']));
    rapid
        && rot
        && ws
            .iter()
            .all(|w| w.starts_with('N') || w == "G0" || w == "G00" || w.starts_with(['A', 'B', 'C']))
}

/// Whether a tool body's contact with the workholding's box on program line `line` is G2/G3's to
/// decide: only a Near (a Hit is collide and the certifier disagreeing: shown, never hidden), and
/// only on a line of an op's path (`paths`: ProgramOut::path_lines), where G2/G3 check every
/// move. A tool change, a machine home, a move between setups or a rotary index is outside every
/// path: its contact stays this gate's.
pub fn held_by_g2g3(
    verdict: &forge_machine::collide::Verdict,
    line: usize,
    paths: &[(usize, usize, usize)],
) -> bool {
    matches!(verdict, forge_machine::collide::Verdict::Near { .. })
        && paths
            .iter()
            .any(|&(_, first, last)| first <= line && line <= last)
}

#[cfg(test)]
mod tests {
    use super::held_by_g2g3;
    use forge_machine::collide::Verdict;

    /// Only a Near on a line of an op's path is G2/G3's: a Hit, or a Near on a tool change, a
    /// machine home or a move between setups (outside every path), stays the gate's.
    #[test]
    fn only_a_near_inside_an_ops_path_is_held() {
        let near = Verdict::Near {
            s0: 0.0,
            s1: 1.0,
            gap_lo: 0.5,
        };
        let hit = Verdict::Hit {
            s: 0.5,
            witness: [0.0; 3],
        };
        let paths = [(0, 12, 40), (1, 46, 90)];
        assert!(held_by_g2g3(&near, 12, &paths) && held_by_g2g3(&near, 90, &paths));
        // the tool change between the two paths, and before the first
        assert!(!held_by_g2g3(&near, 43, &paths) && !held_by_g2g3(&near, 5, &paths));
        assert!(!held_by_g2g3(&hit, 20, &paths));
        assert!(!held_by_g2g3(&near, 20, &[]));
    }
}
