//! A three-way merge of a Forge file by its statements (research/gaps/branch-merge.md). Each
//! top-level statement is keyed: a param by its name, a feature or block by its name, any other
//! line by its text. A key one side changed takes that side; both changing it alike takes that;
//! both changing it differently is a conflict, written as ours. The order is ours, with theirs'
//! new statements after the one they follow in theirs. The merged text is then run where the file
//! is: what doesn't build is the conflict `Broken`. A statement is never split, so the merge
//! always parses.

use crate::syntax::{self, Stmt, StmtKind};

/// Why a statement couldn't be merged on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictKind {
    /// Both sides changed it, differently.
    BothChanged,
    /// Ours removed it; theirs changed it.
    RemovedChanged,
    /// Ours changed it; theirs removed it.
    ChangedRemoved,
    /// Both added it, differently.
    BothAdded,
    /// The merged file doesn't build (a name one side removed that the other still reads).
    Broken,
}

impl ConflictKind {
    pub fn word(self) -> &'static str {
        match self {
            ConflictKind::BothChanged => "BothChanged",
            ConflictKind::RemovedChanged => "RemovedChanged",
            ConflictKind::ChangedRemoved => "ChangedRemoved",
            ConflictKind::BothAdded => "BothAdded",
            ConflictKind::Broken => "Broken",
        }
    }
}

/// One conflict: its statement's key, and its text in each (`None`: not there).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub kind: ConflictKind,
    pub key: String,
    pub base: Option<String>,
    pub ours: Option<String>,
    pub theirs: Option<String>,
    /// For `Broken`: what the run said.
    pub why: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Merged {
    pub text: String,
    pub conflicts: Vec<Conflict>,
}

/// Why a side can't be merged at all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeError {
    /// That side doesn't parse: `base`, `ours` or `theirs`.
    Unparsed(&'static str, String),
}

/// A file's statements in order: each one's key and its text, the comments and blank lines above
/// it included; the text before the first (a header, a heading comment) keyed `#head`.
fn chunks(src: &str) -> Result<Vec<(String, String)>, String> {
    let prog = syntax::parse(src).map_err(|e| e.text())?;
    let mut out: Vec<(String, String)> = Vec::new();
    let mut seen: std::collections::HashMap<String, usize> = Default::default();
    let mut at = 0usize;
    // a header word (`assembly`, `drawing`) and what's above the first statement
    let first = prog.first().map_or(src.len(), |s| s.span.lo as usize);
    let head_end = src[..first].rfind('\n').map_or(0, |i| i + 1);
    if head_end > 0 {
        out.push(("#head".into(), src[..head_end].to_string()));
        at = head_end;
    }
    for s in &prog {
        let end = (s.full.hi as usize).max(s.span.hi as usize).min(src.len());
        if end <= at {
            continue;
        }
        let text = src[at..end].to_string();
        let base = key_of(s, src);
        let n = seen.entry(base.clone()).or_default();
        *n += 1;
        let key = if *n == 1 { base } else { format!("{base}#{n}") };
        out.push((key, text));
        at = end;
    }
    if at < src.len() {
        out.push(("#tail".into(), src[at..].to_string()));
    }
    Ok(out)
}

fn key_of(s: &Stmt, src: &str) -> String {
    match &s.kind {
        StmtKind::Shared { name, .. } => format!("shared {name}"),
        StmtKind::Param { owner, name, .. } => {
            let o: Vec<&str> = owner.iter().map(|g| g.name.as_str()).collect();
            format!("param {}.{name}", o.join("."))
        }
        StmtKind::Fn { name, .. } => format!("fn {name}"),
        StmtKind::Block { name, .. } | StmtKind::Assign { name, .. } => name.clone(),
        _ => src[s.span.lo as usize..s.span.hi as usize].trim().to_string(),
    }
}

/// `ours` and `theirs` merged against their common `base`, then run where the file is (`dir`)
/// to say whether it builds.
pub fn merge(
    base: &str,
    ours: &str,
    theirs: &str,
    dir: Option<&std::path::Path>,
) -> Result<Merged, MergeError> {
    let b = chunks(base).map_err(|e| MergeError::Unparsed("base", e))?;
    let o = chunks(ours).map_err(|e| MergeError::Unparsed("ours", e))?;
    let t = chunks(theirs).map_err(|e| MergeError::Unparsed("theirs", e))?;
    let get = |v: &[(String, String)], k: &str| v.iter().find(|x| x.0 == k).map(|x| x.1.clone());
    let norm = |s: &Option<String>| s.as_ref().map(|x| x.trim().to_string());
    let mut conflicts = Vec::new();
    // what each of ours' keys becomes
    let mut merged: Vec<(String, String)> = Vec::new();
    for (k, ours_text) in &o {
        let (bt, tt) = (get(&b, k), get(&t, k));
        let ot = Some(ours_text.clone());
        let take = match (norm(&bt), norm(&ot), norm(&tt)) {
            (_, x, y) if x == y => ot.clone(),
            (b0, x, y) if b0 == x => y.map(|_| tt.clone().unwrap_or_default()),
            (b0, _, y) if b0 == y => ot.clone(),
            (None, _, Some(_)) => {
                conflicts.push(conflict(ConflictKind::BothAdded, k, &bt, &ot, &tt));
                ot.clone()
            }
            (Some(_), _, None) => {
                conflicts.push(conflict(ConflictKind::ChangedRemoved, k, &bt, &ot, &tt));
                ot.clone()
            }
            _ => {
                conflicts.push(conflict(ConflictKind::BothChanged, k, &bt, &ot, &tt));
                ot.clone()
            }
        };
        if let Some(text) = take {
            merged.push((k.clone(), text));
        }
    }
    // theirs' statements ours hasn't: new in theirs (placed after their predecessor), or removed
    // by ours (gone, unless theirs changed them)
    for (i, (k, tt)) in t.iter().enumerate() {
        if o.iter().any(|x| &x.0 == k) {
            continue;
        }
        let bt = get(&b, k);
        match &bt {
            Some(b0) if b0.trim() == tt.trim() => continue,
            Some(_) => {
                conflicts.push(conflict(
                    ConflictKind::RemovedChanged,
                    k,
                    &bt,
                    &None,
                    &Some(tt.clone()),
                ));
                continue;
            }
            None => {}
        }
        let after = t[..i]
            .iter()
            .rev()
            .find_map(|(pk, _)| merged.iter().position(|m| &m.0 == pk));
        let at = after.map_or(merged.len(), |p| p + 1);
        merged.insert(at, (k.clone(), tt.clone()));
    }
    let mut text: String = merged.iter().map(|m| m.1.as_str()).collect();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    // it must build: else say what it says
    let opts = crate::Options {
        dir: dir.map(std::path::Path::to_path_buf),
        ..crate::Options::default()
    };
    let (run, _) = crate::run(&text, opts, Default::default());
    if let Some(e) = run.errors.first() {
        conflicts.push(Conflict {
            kind: ConflictKind::Broken,
            key: String::new(),
            base: None,
            ours: None,
            theirs: None,
            why: format!("{}: {}", e.kind(), e.text()),
        });
    }
    Ok(Merged { text, conflicts })
}

fn conflict(
    kind: ConflictKind,
    key: &str,
    b: &Option<String>,
    o: &Option<String>,
    t: &Option<String>,
) -> Conflict {
    let trim = |s: &Option<String>| s.as_ref().map(|x| x.trim().to_string());
    Conflict {
        kind,
        key: key.to_string(),
        base: trim(b),
        ours: trim(o),
        theirs: trim(t),
        why: String::new(),
    }
}
