//! Rebase: an op made on the text at `base` brought to the head.
//!
//! Measured on 251 documents (research/hosted/MEASUREMENTS.md §c), every op pair on different
//! targets either commutes exactly or differs only by list position (server order decides) —
//! except a Rename committed before an op that still uses the old name. So the only transform is
//! Rename's **name substitution**. A stale edit cannot use another client's newly introduced
//! binding as its optimistic target. The resulting op is validated on the head with
//! `apply_checked` (for example, Delete versus Replace of one feature).
//!
//! Same-target rules (DESIGN.md §4.2): SetParam vs SetParam: the later wins (it applies on the
//! head; `setLit_lww`). Rename vs Rename of one name: the later is refused (`RenameConflict`).
//! Ops addressed by byte span (LiftLiteral, Respell) are valid only on the text they were made
//! on: refused (`StaleSpan`) when another author's op landed after their base.

use crate::{Entry, Refusal};
use forge_lang::edit_ops::apply_rename;
use forge_lang::error::{Op, ParamKey, Scope};
use forge_lang::syntax::Seg;

/// `op`, made on the text at its base by `client`, brought through `since` (the entries committed
/// after its base, in seq order). The client's own entries are skipped: it had applied them
/// locally before it made `op`, so `op` already reads their names.
pub fn rebase<'a>(op: &Op, client: &str, since: impl IntoIterator<Item = &'a Entry>) -> Result<Op, Refusal> {
    let others: Vec<&Entry> = since.into_iter().filter(|e| e.client != client).collect();
    rebase_through(op, &others, &[])
}

/// `op` brought through `others` (other clients' entries, in seq order). `own` are the names the
/// op's group introduced before it (DESIGN.md §4.2): `op` reads such a name as the group's new
/// binding, not the one an earlier Rename of that name moved, so those Renames pass it by.
fn rebase_through(op: &Op, others: &[&Entry], own: &[ParamKey]) -> Result<Op, Refusal> {
    let mut op = op.clone();
    for e in others {
        if span_op(&op) {
            return Err(Refusal::StaleSpan);
        }
        for committed in e.op.ops() {
            // A name supplied by another client after our base cannot identify the
            // object we edited locally. This also covers a queued edit following a
            // refused optimistic introduction, even when the refused op was never logged.
            for key in introduced_keys(committed) {
                if addresses(&op, &key) {
                    return Err(Refusal::Lang {
                        kind: "NameTaken".into(),
                        text: format!("{key} was introduced by {}'s edit at seq {}", e.author, e.seq),
                    });
                }
            }
            if let Op::Rename { from, to } = committed
                && !own.iter().any(|k| k.is_shared() && &k.name == from)
            {
                op = rename_in(&op, from, to)?;
            }
        }
    }
    Ok(op)
}

pub(crate) fn introduced_keys(op: &Op) -> Vec<ParamKey> {
    let local = |owner: &[Seg], name: &str| ParamKey {
        owner: owner.to_vec(),
        name: name.into(),
    };
    match op {
        Op::Rename { to, .. } => vec![ParamKey::shared(to)],
        Op::MakeShared { param } => vec![ParamKey::shared(&param.name)],
        Op::AddLocalParam { feature, name, .. } => vec![local(feature, name)],
        Op::SplitInstance { id, param } => vec![local(id, &param.name)],
        Op::LiftLiteral { name, scope, .. } => vec![match scope {
            Scope::Shared => ParamKey::shared(name),
            Scope::Local(owner) => local(owner, name),
        }],
        Op::AddFeature { text, .. } => forge_lang::syntax::parse(text)
            .map(|p| {
                let mut keys: Vec<_> = forge_lang::edit::bound(&p)
                    .iter()
                    .map(|n| ParamKey::shared(n))
                    .collect();
                keys.extend(p.iter().filter_map(|stmt| match &stmt.kind {
                    forge_lang::syntax::StmtKind::Param { owner, name, .. } => Some(local(owner, name)),
                    _ => None,
                }));
                keys
            })
            .unwrap_or_default(),
        _ => vec![],
    }
}

fn addresses(op: &Op, key: &ParamKey) -> bool {
    if key.is_shared() {
        // An identifier cannot be empty. Use the ordinary rename rules to recognize
        // both structured paths and reads in expression text.
        return rename_in(op, &key.name, "").as_ref() != Ok(op);
    }
    match op {
        Op::SetParam { param, .. } | Op::SetParamText { param, .. } | Op::MakeShared { param } => {
            param == key
        }
        Op::SplitInstance { param, id } => param == key || (id == &key.owner && param.name == key.name),
        Op::AddLocalParam { feature, name, .. } => feature == &key.owner && name == &key.name,
        _ => false,
    }
}

/// An edit brought to the head: one op as [`rebase`]; a group (apply-all, DESIGN.md §4.2) op by
/// op, each through the other clients' entries since the group's base and never through the
/// group itself (its later ops were made after its earlier ones, on the author's own text). A
/// name an op of the group introduces is the group's from there on (see
/// [`rebase_through`]). Any op refused refuses the group: it commits whole or not at all.
pub fn rebase_edit<'a>(
    edit: &crate::Edit,
    client: &str,
    since: impl IntoIterator<Item = &'a Entry>,
) -> Result<crate::Edit, Refusal> {
    let others: Vec<&Entry> = since.into_iter().filter(|e| e.client != client).collect();
    match edit {
        crate::Edit::One(op) => rebase_through(op, &others, &[]).map(crate::Edit::One),
        crate::Edit::Batch(ops) => {
            let mut own = vec![];
            let mut out = Vec::with_capacity(ops.len());
            for op in ops {
                // (its own new names too: `Delete a, Add a` adds a new `a`, which a Rename
                // of the old one must not move)
                own.extend(introduced_keys(op));
                out.push(rebase_through(op, &others, &own)?);
            }
            Ok(crate::Edit::Batch(out))
        }
    }
}

/// An op that addresses bytes, not names: valid only on its base text.
pub fn span_op(op: &Op) -> bool {
    matches!(op, Op::LiftLiteral { .. } | Op::Respell { .. })
}

/// `op` as it reads after `Rename {from, to}`: every top-level name `from` it mentions written
/// `to`. A Rename of the same name is a conflict (DESIGN.md §4.2: the later one is refused).
pub fn rename_in(op: &Op, from: &str, to: &str) -> Result<Op, Refusal> {
    let n = |s: &String| if s == from { to.to_string() } else { s.clone() };
    // a feature path or id: its first segment is the top-level name (`bolt[2].hub`: `bolt`)
    let id = |s: &String| {
        let cut = s.find(['.', '[']).unwrap_or(s.len());
        if &s[..cut] == from {
            format!("{to}{}", &s[cut..])
        } else {
            s.clone()
        }
    };
    let path = |p: &Vec<Seg>| {
        let mut p = p.clone();
        if let Some(first) = p.first_mut() {
            first.name = n(&first.name);
        }
        p
    };
    // a param's owner is a feature (its first segment); a shared param's own name is top level
    let key = |k: &ParamKey| {
        if k.owner.is_empty() {
            ParamKey {
                owner: vec![],
                name: n(&k.name),
            }
        } else {
            ParamKey {
                owner: path(&k.owner),
                name: k.name.clone(),
            }
        }
    };
    // a statement or expression's text: every use and binding of the name (forge-lang's own
    // rename, the one the Rename op applies); text that does not lex is left for validation
    let text = |t: &String| apply_rename(t, from, to).unwrap_or_else(|_| t.clone());
    Ok(match op {
        Op::SetParam { param, value } => Op::SetParam {
            param: key(param),
            value: *value,
        },
        Op::SetParamText { param, text: t } => Op::SetParamText {
            param: key(param),
            text: text(t),
        },
        Op::AddLocalParam { feature, name, value } => Op::AddLocalParam {
            feature: path(feature),
            name: name.clone(),
            value: *value,
        },
        Op::MakeShared { param } => Op::MakeShared { param: key(param) },
        Op::SplitInstance { id: p, param } => Op::SplitInstance {
            id: path(p),
            param: key(param),
        },
        Op::AddFeature { before, text: t } => Op::AddFeature {
            before: before.as_ref().map(id),
            text: text(t),
        },
        Op::DeleteFeature { id: i } => Op::DeleteFeature { id: id(i) },
        Op::ReplaceFeature { id: i, text: t } => Op::ReplaceFeature {
            id: id(i),
            text: text(t),
        },
        Op::MoveFeature { id: i, before } => Op::MoveFeature {
            id: id(i),
            before: before.as_ref().map(id),
        },
        Op::SetArg { id: i, arg, text: t } => Op::SetArg {
            id: id(i),
            arg: arg.clone(),
            text: text(t),
        },
        Op::Rename { from: f, to: t } => {
            if f == from {
                return Err(Refusal::RenameConflict { name: f.clone() });
            }
            Op::Rename {
                from: f.clone(),
                to: t.clone(),
            }
        }
        Op::SetProperty { key: k, text: t } => Op::SetProperty {
            key: k.clone(),
            text: t.as_ref().map(text),
        },
        Op::Suppress { id: i } => Op::Suppress { id: id(i) },
        Op::Unsuppress { id: i } => Op::Unsuppress { id: id(i) },
        Op::LiftLiteral { span, name, scope } => Op::LiftLiteral {
            span: *span,
            name: name.clone(),
            scope: match scope {
                Scope::Shared => Scope::Shared,
                Scope::Local(p) => Scope::Local(path(p)),
            },
        },
        Op::Respell { .. } => op.clone(),
        Op::ReplaceOccurrence { id: i, file, remap } => Op::ReplaceOccurrence {
            id: id(i),
            file: file.clone(),
            remap: remap.clone(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_lang::edit::apply;

    fn e(client: &str, op: Op) -> Entry {
        Entry {
            seq: 1,
            author: client.into(),
            client: client.into(),
            id: 1,
            base: 0,
            op: op.into(),
            inv: None,
            th: 0,
        }
    }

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
    fn rename_then_late_ops_reach_the_renamed_feature() {
        let r = Op::Rename {
            from: "boss".into(),
            to: "hub".into(),
        };
        let head = apply(DOC, &r).unwrap();
        let late = [
            Op::SetParam {
                param: ParamKey::parse("boss.d").unwrap(),
                value: forge_lang::error::Literal {
                    value: 6.0,
                    dim: forge_lang::values::Dim::Length,
                },
            },
            Op::DeleteFeature { id: "boss".into() },
            Op::MoveFeature {
                id: "boss".into(),
                before: None,
            },
        ];
        for op in late {
            let on_base = apply(DOC, &op).unwrap();
            let moved = rebase(&op, "b", [&e("a", r.clone())]).unwrap();
            // rebased on the head = the op on the base, then the rename (the transform lemma)
            // (a deleted feature cannot be renamed after: then the rename's text is the delete's)
            let want = apply(&on_base, &r).unwrap_or(on_base);
            assert_eq!(apply(&head, &moved).unwrap(), want, "{op:?}");
        }
    }

    #[test]
    fn own_entries_are_not_transformed() {
        let r = Op::Rename {
            from: "boss".into(),
            to: "hub".into(),
        };
        // the client renamed, then (seeing `hub`) added a new `boss`: it must stay `boss`
        let add = Op::AddFeature {
            before: None,
            text: "boss = box(1, 1, 1)".into(),
        };
        assert_eq!(rebase(&add, "a", [&e("a", r.clone())]).unwrap(), add);
        // another client's identical add, made before the rename, does refer to the old one
        assert!(
            matches!(rebase(&add, "b", [&e("a", r)]).unwrap(), Op::AddFeature { text, .. } if text.starts_with("hub"))
        );
    }

    #[test]
    fn rename_race_is_a_conflict_and_span_ops_go_stale() {
        let r = Op::Rename {
            from: "boss".into(),
            to: "hub".into(),
        };
        let r2 = Op::Rename {
            from: "boss".into(),
            to: "post".into(),
        };
        assert!(matches!(
            rebase(&r2, "b", [&e("a", r.clone())]),
            Err(Refusal::RenameConflict { .. })
        ));
        let sp = Op::Respell {
            span: forge_lang::syntax::Span { lo: 0, hi: 1 },
            to: "x".into(),
        };
        assert_eq!(rebase(&sp, "b", [&e("a", r.clone())]), Err(Refusal::StaleSpan));
        assert_eq!(rebase(&sp, "a", [&e("a", r)]).unwrap(), sp);
    }
}
