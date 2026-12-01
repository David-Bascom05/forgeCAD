//! Replace a component: an occurrence's part file swapped for another, and its references
//! (`a.boss.end` in the joints and constraints) carried over. A reference the new part still
//! resolves stays as written; one it doesn't is remapped to the same face role (`end`, `bore`,
//! `side(..)`, ..) on the new part's only feature of the old one's kind; the rest are reported,
//! with the new part's features of that kind (or all of them) to pick from. Nothing is written
//! until the plan's op is applied (`Op::ReplaceOccurrence`).

use crate::error::{Error, Op};
use crate::syntax::{self, Expr, ExprKind, Span, Stmt, StmtKind};
use std::collections::BTreeMap;
use std::path::Path;

type R<T> = Result<T, Error>;

/// A reference of the occurrence's that the new part doesn't resolve and nothing remapped.
#[derive(Clone, Debug, PartialEq)]
pub struct Unmapped {
    /// What follows the occurrence's name (`lug.end`).
    pub reference: String,
    /// Each place it is written.
    pub spans: Vec<Span>,
    /// What it could be on the new part: the role on each feature of the old one's kind, else on
    /// every feature.
    pub candidates: Vec<String>,
}

/// What replacing an occurrence's file would do.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub id: String,
    pub from: String,
    pub to: String,
    /// Every reference the document makes into the occurrence, as written.
    pub kept: Vec<String>,
    /// References remapped, old to new.
    pub remapped: Vec<(String, String)>,
    pub unmapped: Vec<Unmapped>,
}

impl Plan {
    /// The op, with `picked` (old to new, the person's picks for unmapped ones) beside the
    /// remaps found.
    pub fn op(&self, picked: &[(String, String)]) -> Op {
        let mut remap = self.remapped.clone();
        remap.extend(picked.iter().cloned());
        Op::ReplaceOccurrence {
            id: self.id.clone(),
            file: self.to.clone(),
            remap,
        }
    }
}

/// The statement placing `id` and its file argument's expression.
fn placement<'a>(prog: &'a [Stmt], id: &str) -> R<(&'a Stmt, &'a Expr)> {
    let none = || Error::UnknownFeature { id: id.to_string() };
    let s = prog
        .iter()
        .find(|s| matches!(&s.kind, StmtKind::Assign { name, .. } if name == id))
        .ok_or_else(none)?;
    let StmtKind::Assign { value, .. } = &s.kind else {
        return Err(none());
    };
    let ExprKind::Call(head, args) = &value.kind else {
        return Err(none());
    };
    if !matches!(&head.kind, ExprKind::Name(n) if n == "part" || n == "subassembly") {
        return Err(none());
    }
    let file = args
        .iter()
        .find(|a| a.name.as_ref().is_some_and(|n| n.0 == "file"))
        .or_else(|| args.iter().find(|a| a.name.is_none()))
        .ok_or_else(none)?;
    Ok((s, &file.value))
}

/// The file `id` is placed from, as written.
pub fn file_of(src: &str, id: &str) -> Option<String> {
    let prog = syntax::parse(src).ok()?;
    let (_, f) = placement(&prog, id).ok()?;
    match &f.kind {
        ExprKind::Str(s) => Some(s.clone()),
        _ => None,
    }
}

/// Every reference made into `id`: the member path after it (`boss.end`) and, for each place,
/// the span of that path's text (after `id.`).
pub fn references(prog: &[Stmt], id: &str) -> BTreeMap<String, Vec<Span>> {
    let mut out: BTreeMap<String, Vec<Span>> = BTreeMap::new();
    let mut inner = std::collections::BTreeSet::new();
    // the longest chains only: a chain's own inner chains are skipped
    syntax::walk_exprs(prog, &mut |e: &Expr| {
        if inner.contains(&(e.span.lo, e.span.hi)) {
            return;
        }
        let mut segs = vec![];
        let mut at = e;
        while let ExprKind::Attr(base, name) = &at.kind {
            segs.push(name.clone());
            inner.insert((base.span.lo, base.span.hi));
            at = base;
        }
        if segs.is_empty() {
            return;
        }
        if let ExprKind::Name(n) = &at.kind
            && n == id
        {
            segs.reverse();
            out.entry(segs.join(".")).or_default().push(Span {
                lo: at.span.hi + 1,
                hi: e.span.hi,
            });
        }
    });
    out
}

/// The document's text with `id` placed from `file` and each reference in `remap` rewritten.
pub fn apply(src: &str, id: &str, file: &str, remap: &[(String, String)]) -> R<String> {
    let prog = syntax::parse(src)?;
    let (_, f) = placement(&prog, id)?;
    let mut edits: Vec<(u32, u32, String)> = vec![(f.span.lo, f.span.hi, format!("{file:?}"))];
    let refs = references(&prog, id);
    for (old, new) in remap {
        if !new
            .split('.')
            .all(|w| !w.is_empty() && w.chars().all(|c| c.is_alphanumeric() || c == '_'))
        {
            return Err(Error::NotARead {
                span: Span::default(),
                text: new.clone(),
            });
        }
        for sp in refs.get(old).into_iter().flatten() {
            edits.push((sp.lo, sp.hi, new.clone()));
        }
    }
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut out = src.to_string();
    for (lo, hi, t) in edits {
        out.replace_range(lo as usize..hi as usize, &t);
    }
    Ok(out)
}

/// The kinds of a part file's features, by name.
fn kinds(dir: Option<&Path>, file: &str) -> BTreeMap<String, &'static str> {
    let Some(text) = dir
        .map(|d| d.join(file))
        .and_then(|p| forge_dirs::fs::read(&p).ok())
        .and_then(|b| String::from_utf8(b).ok())
    else {
        return BTreeMap::new();
    };
    let opts = crate::Options {
        dir: dir.map(Path::to_path_buf),
        build: false,
        ..crate::Options::default()
    };
    crate::run(&text, opts, Default::default())
        .0
        .feats
        .iter()
        .filter(|f| f.top_level)
        .map(|f| (f.id.clone(), f.kind))
        .collect()
}

/// The references the document breaks once `id` is placed from `file`: those an error is
/// about (its span inside one, or its anchor naming one).
fn broken(src: &str, dir: Option<&Path>, id: &str) -> R<Vec<String>> {
    let prog = syntax::parse(src)?;
    let refs = references(&prog, id);
    let opts = crate::Options {
        dir: dir.map(Path::to_path_buf),
        ..crate::Options::default()
    };
    let run = crate::run(src, opts, Default::default()).0;
    // the new part itself doesn't build: nothing to plan on
    if let Some(e) = run
        .errors
        .iter()
        .find(|e| matches!(e, Error::Asm(n) if n.issue.kind() == "PartFile"))
    {
        return Err(e.clone());
    }
    let mut out = vec![];
    for (r, spans) in &refs {
        let full = format!("{id}.{r}");
        let hit = run.errors.iter().any(|e| {
            let inside = e
                .span()
                .is_some_and(|s| spans.iter().any(|x| s.lo <= x.hi && x.lo <= s.hi && s.hi > 0));
            let named = matches!(e, Error::Asm(_)) && {
                let t = e.text();
                t.contains(&format!("({full})")) || t.contains(&format!("({r})"))
            };
            inside || named
        });
        if hit {
            out.push(r.clone());
        }
    }
    Ok(out)
}

/// What replacing `id`'s file with `to` does to the document `src` (in `dir`).
pub fn plan(src: &str, dir: Option<&Path>, id: &str, to: &str) -> R<Plan> {
    let prog = syntax::parse(src)?;
    let (_, f) = placement(&prog, id)?;
    let ExprKind::Str(from) = &f.kind else {
        return Err(Error::UnknownFeature { id: id.to_string() });
    };
    let refs = references(&prog, id);
    let swapped = apply(src, id, to, &[])?;
    let broke = broken(&swapped, dir, id)?;
    let (old_kinds, new_kinds) = (kinds(dir, from), kinds(dir, to));
    let mut remapped = vec![];
    let mut unmapped = vec![];
    for r in &broke {
        let (feat, role) = r.split_once('.').unwrap_or((r.as_str(), ""));
        let same: Vec<&String> = match old_kinds.get(feat) {
            Some(k) => new_kinds
                .iter()
                .filter(|(_, nk)| *nk == k)
                .map(|(n, _)| n)
                .collect(),
            None => vec![],
        };
        let with = |n: &String| {
            if role.is_empty() {
                n.clone()
            } else {
                format!("{n}.{role}")
            }
        };
        if same.len() == 1 && same[0] != feat {
            remapped.push((r.clone(), with(same[0])));
        } else {
            let pool: Vec<String> = if same.is_empty() {
                new_kinds.keys().map(with).collect()
            } else {
                same.into_iter().map(with).collect()
            };
            unmapped.push(Unmapped {
                reference: r.clone(),
                spans: refs.get(r).cloned().unwrap_or_default(),
                candidates: pool,
            });
        }
    }
    // a remap that still doesn't resolve is the person's to pick
    if !remapped.is_empty() {
        let trial = apply(src, id, to, &remapped)?;
        let still = broken(&trial, dir, id)?;
        let mut keep = vec![];
        for (old, new) in remapped {
            if still.contains(&new) {
                let feat = old.split('.').next().unwrap_or(&old);
                let role = old.split_once('.').map_or("", |x| x.1);
                unmapped.push(Unmapped {
                    reference: old.clone(),
                    spans: refs.get(&old).cloned().unwrap_or_default(),
                    candidates: new_kinds
                        .keys()
                        .filter(|n| *n != feat)
                        .map(|n| {
                            if role.is_empty() {
                                n.clone()
                            } else {
                                format!("{n}.{role}")
                            }
                        })
                        .collect(),
                });
            } else {
                keep.push((old, new));
            }
        }
        remapped = keep;
    }
    Ok(Plan {
        id: id.to_string(),
        from: from.clone(),
        to: to.to_string(),
        kept: refs.keys().filter(|r| !broke.contains(r)).cloned().collect(),
        remapped,
        unmapped,
    })
}
