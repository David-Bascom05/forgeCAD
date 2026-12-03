//! Inverse ops, for hosted undo (DESIGN.md §4.6): undo = the inverse of the user's own last op,
//! rebased onto the head like any op, refused with its typed error if a collaborator's later op
//! made it invalid. Undo is never a rewind: other authors' edits stay.
//!
//! The inverse is computed when the op commits, from the text before and after, and kept only if
//! it is exact: `apply(after, inverse) == before`, byte for byte. An op with no exact inverse has
//! none (undo says so) rather than an approximate one.

use forge_lang::edit::{apply_with, bound};
use forge_lang::error::{Literal, Op, ParamKey};
use forge_lang::syntax;

/// The exact inverse of `op`, which took `before` to `after`, or None.
pub fn inverse(before: &str, op: &Op, after: &str) -> Option<Op> {
    inverse_known(before, op, after, None)
}

/// [`inverse`], `before`'s params read from `known` ([`forge_lang::edit::param_values`] of an
/// evaluation of it already made) instead of evaluating it again.
pub fn inverse_known(
    before: &str,
    op: &Op,
    after: &str,
    known: Option<&[(ParamKey, Option<Literal>)]>,
) -> Option<Op> {
    let cand = candidate(before, op, after, known)?;
    // exact is the same text: no dimension asked of an evaluation of `after` (a SetParam's
    // would cost one; the inverse is checked like any op when it is used)
    (apply_with(after, &cand, &|_| None).ok()? == before).then_some(cand)
}

fn candidate(
    before: &str,
    op: &Op,
    after: &str,
    known: Option<&[(ParamKey, Option<Literal>)]>,
) -> Option<Op> {
    Some(match op {
        // a number back as it was (from `known` where given: a component's evaluated value);
        // an equation written back as its text
        Op::SetParam { param, .. } | Op::SetParamText { param, .. } => {
            let value = match known {
                Some(k) => k.iter().find(|(p, _)| p == param)?.1,
                None => literal(before, param),
            };
            match value {
                Some(value) => Op::SetParam {
                    param: param.clone(),
                    value,
                },
                None => Op::SetParamText {
                    param: param.clone(),
                    text: rhs_text(before, param)?,
                },
            }
        }
        Op::Rename { from, to } => Op::Rename {
            from: to.clone(),
            to: from.clone(),
        },
        Op::Suppress { id } => Op::Unsuppress { id: id.clone() },
        Op::Unsuppress { id } => Op::Suppress { id: id.clone() },
        // the file it was placed from, every reference written back
        Op::ReplaceOccurrence { id, remap, .. } => {
            let was = forge_lang::replace::file_of(before, id)?;
            Op::ReplaceOccurrence {
                id: id.clone(),
                file: was,
                remap: remap.iter().map(|(a, b)| (b.clone(), a.clone())).collect(),
            }
        }
        Op::AddFeature { text, .. } => {
            // the one name the added statement binds
            let names = bound(&syntax::parse(text).ok()?);
            let mut it = names.into_iter();
            let id = it.next()?;
            if it.next().is_some() {
                return None;
            }
            Op::DeleteFeature { id }
        }
        Op::DeleteFeature { .. } => {
            let (lo, removed, _) = changed(before, after)?;
            Op::AddFeature {
                before: next_id(after, lo),
                text: removed.trim_end_matches('\n').to_string(),
            }
        }
        Op::ReplaceFeature { id, .. } => {
            let (_, old, _) = changed(before, after)?;
            Op::ReplaceFeature {
                id: id.clone(),
                text: old.trim_end_matches('\n').to_string(),
            }
        }
        Op::MoveFeature { id, .. } => {
            // where it was: above the statement that followed it before
            let prog = syntax::parse(before).ok()?;
            let k = prog
                .iter()
                .position(|s| bound(std::slice::from_ref(s)).contains(id))?;
            let next = prog[k + 1..]
                .iter()
                .find_map(|s| bound(std::slice::from_ref(s)).into_iter().next());
            Op::MoveFeature {
                id: id.clone(),
                before: next,
            }
        }
        Op::SetProperty { key, .. } => {
            let (_, old, _) = changed(before, after)?;
            // the old argument's text (`key: TEXT`), or none if it was not there
            let t = old.trim().trim_start_matches(',').trim();
            let text = t
                .strip_prefix(key.as_str())
                .and_then(|r| r.trim_start().strip_prefix(':'))
                .map(|v| v.trim().trim_end_matches(',').trim().to_string());
            Op::SetProperty {
                key: key.clone(),
                text,
            }
        }
        _ => return None,
    })
}

/// The literal a param is set to in `src`.
/// A param's right side as `src` writes it.
fn rhs_text(src: &str, key: &ParamKey) -> Option<String> {
    let prog = syntax::parse(src).ok()?;
    prog.iter().find_map(|s| match &s.kind {
        syntax::StmtKind::Shared { name, value } if key.owner.is_empty() && *name == key.name => src
            .get(value.span.lo as usize..value.span.hi as usize)
            .map(str::to_string),
        syntax::StmtKind::Param { owner, name, value } if *owner == key.owner && *name == key.name => src
            .get(value.span.lo as usize..value.span.hi as usize)
            .map(str::to_string),
        _ => None,
    })
}

fn literal(src: &str, key: &ParamKey) -> Option<forge_lang::error::Literal> {
    forge_lang::edit::handles(src)
        .into_iter()
        .find(|(k, _)| k == key)
        .map(|(_, l)| l)
}

/// The one changed region: (offset, the bytes `before` had there, the bytes `after` has).
fn changed<'a>(before: &'a str, after: &'a str) -> Option<(usize, &'a str, &'a str)> {
    let (a, b) = (before.as_bytes(), after.as_bytes());
    let mut p = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    // whole lines: an op takes out or puts in statements with their line breaks
    while p > 0 && a[p - 1] != b'\n' {
        p -= 1;
    }
    let max_s = a.len().min(b.len()) - p;
    let s = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take(max_s)
        .take_while(|(x, y)| x == y)
        .count();
    let (mut ea, mut eb) = (a.len() - s, b.len() - s);
    // the common tail is the same bytes in both: widen both ends to the end of the line
    while ea > p && ea < a.len() && a[ea - 1] != b'\n' {
        ea += 1;
        eb += 1;
    }
    Some((p, before.get(p..ea)?, after.get(p..eb)?))
}

/// The id of the first top-level statement at or after byte `at` of `src` that binds a name.
fn next_id(src: &str, at: usize) -> Option<String> {
    let prog = syntax::parse(src).ok()?;
    prog.iter()
        .filter(|s| s.span.lo as usize >= at)
        .find_map(|s| bound(std::slice::from_ref(s)).into_iter().next())
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_lang::edit::apply;
    use forge_lang::edit::apply_checked;

    const DOC: &str = "shared w = 40
shared h = 12
sketch plan(on: xy) {
  o = rect(center: (0, 0), size: (w, 30))
}
base = extrude(plan, h)
sketch ring(on: base.end) {
  c = circle((0, 0), 6)
}
param boss.d = 8
boss = extrude(ring, d)
sketch tab(on: xy) {
  o = rect(center: (40, 0), size: (8, 8))
}
param lid.t = 2
lid = extrude(tab, t, new: true)
post = extrude(tab, 9, new: true)
";

    #[test]
    fn a_replaced_occurrence_is_put_back_exactly() {
        let before = "a = part(\"pin.fg\", ground: true)\nj = fastened(a.pin.start, a.pin.end)\n";
        let op = Op::ReplaceOccurrence {
            id: "a".into(),
            file: "stem.fg".into(),
            remap: vec![("pin.start".into(), "stem.start".into())],
        };
        let after = forge_lang::edit::apply(before, &op).unwrap();
        assert_eq!(
            after,
            "a = part(\"stem.fg\", ground: true)\nj = fastened(a.stem.start, a.pin.end)\n"
        );
        let back = inverse(before, &op, &after).expect("exact");
        assert_eq!(forge_lang::edit::apply(&after, &back).unwrap(), before);
    }

    #[test]
    fn inverses_are_exact() {
        let ops = [
            Op::SetParam {
                param: ParamKey::parse("w").unwrap(),
                value: forge_lang::error::Literal {
                    value: 12.5,
                    dim: forge_lang::values::Dim::Length,
                },
            },
            Op::Rename {
                from: "lid".into(),
                to: "cap".into(),
            },
            Op::DeleteFeature { id: "lid".into() },
            Op::DeleteFeature { id: "post".into() },
            Op::MoveFeature {
                id: "post".into(),
                before: Some("lid".into()),
            },
            Op::MoveFeature {
                id: "lid".into(),
                before: None,
            },
            Op::ReplaceFeature {
                id: "post".into(),
                text: "post = extrude(tab, 5, new: true)".into(),
            },
            Op::AddFeature {
                before: None,
                text: "peg = extrude(plan, 1, new: true)".into(),
            },
        ];
        let run = |src: &str| {
            forge_lang::run(
                src,
                forge_lang::Options {
                    build: false,
                    ..Default::default()
                },
                Default::default(),
            )
            .0
        };
        let known = forge_lang::edit::param_values(&run(DOC));
        for op in ops {
            assert!(
                forge_lang::run(
                    DOC,
                    forge_lang::Options {
                        build: false,
                        ..Default::default()
                    },
                    Default::default()
                )
                .0
                .errors
                .is_empty()
            );
            let (after, _) = apply_checked(DOC, &op).unwrap_or_else(|e| panic!("{op:?}: {e:?}"));
            let inv = inverse(DOC, &op, &after).unwrap_or_else(|| {
                let c = candidate(DOC, &op, &after, None);
                let back = c.as_ref().map(|c| apply(&after, c));
                panic!("no inverse for {op:?}: candidate {c:?} gives {back:?}")
            });
            assert_eq!(apply(&after, &inv).unwrap(), DOC, "{op:?} / {inv:?}");
            // the head's params from its last evaluation: the same inverse, none made
            assert_eq!(inverse_known(DOC, &op, &after, Some(&known)), Some(inv), "{op:?}");
        }
    }

    /// Applying an op, and inverting it, with the head's params known asks no evaluation of the
    /// head: a `SetParam`'s dimension and old value are read from them. (Told a dimension the
    /// text does not have, the apply believes it: proof it did not evaluate.)
    #[test]
    fn known_params_are_read_not_evaluated() {
        let op = Op::SetParam {
            param: ParamKey::parse("w").unwrap(),
            value: forge_lang::error::Literal {
                value: 12.5,
                dim: forge_lang::values::Dim::Length,
            },
        };
        let at = forge_lang::edit::At::default();
        let told = |dim, value| {
            vec![(
                ParamKey::parse("w").unwrap(),
                Some(forge_lang::error::Literal { value, dim }),
            )]
        };
        let angle = told(forge_lang::values::Dim::Angle, 40.0);
        assert!(matches!(
            forge_lang::edit::apply_known(DOC, &op, &at, &angle),
            Err(forge_lang::error::Error::EditDim { .. })
        ));
        let length = told(forge_lang::values::Dim::Length, 40.0);
        let after = forge_lang::edit::apply_known(DOC, &op, &at, &length).unwrap();
        assert_eq!(after, apply(DOC, &op).unwrap());
        // the old value as told (an evaluation says 40): the candidate is the told one, and not
        // exact, so no inverse
        let wrong = told(forge_lang::values::Dim::Length, 39.0);
        assert_eq!(inverse_known(DOC, &op, &after, Some(&wrong)), None);
        assert!(inverse_known(DOC, &op, &after, Some(&length)).is_some());
    }
}
