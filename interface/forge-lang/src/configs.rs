//! Configurations: a part family as one file. `configs(default: "small", small: {L: 40, ..},
//! large: {L: 80, ..})` is a table of rows, each a keyed map of the same keys; it evaluates to
//! the chosen row, so `shared L = size.L` reads that row's L. The row is chosen in the text:
//! `default:` names it, and choosing another (`fg build F --config large`, an assembly's
//! `part(F, config: "large")`) writes that name there (`choose`), as `with:` writes params.

use crate::error::Error;
use crate::eval::{Eval, R, Value};
use crate::syntax::{Arg, ExprKind, Span, StmtKind};

/// A part's table of configurations: its rows' names in order, and the one it was built as.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub rows: Vec<String>,
    pub chosen: String,
    /// Each row's values, by key, as text (a BOM's or a family table's columns).
    pub values: Vec<Vec<(String, String)>>,
    pub span: Span,
}

/// `configs(default: ROW, ROW: {..}, ..)`.
pub fn configs(ev: &mut Eval, args: &[Arg], span: Span) -> R<Value> {
    if let Some(t) = &ev.props.configs
        && t.span != span
    {
        return Err(Error::Configs {
            span,
            why: "a part has one table of configurations".into(),
        });
    }
    let mut chosen = None;
    let mut rows: Vec<(String, Span, Value)> = vec![];
    for a in args {
        let Some((name, sp)) = &a.name else {
            return Err(Error::Configs {
                span: a.value.span,
                why: "each row is named: `small: {L: 40, ..}`".into(),
            });
        };
        let v = ev.expr(&a.value)?;
        crate::eval::collect_keys(&v, &mut ev.reads);
        if name == "default" {
            match v {
                Value::Str(s) => chosen = Some((s.to_string(), *sp)),
                o => {
                    return Err(Error::WrongType {
                        span: a.value.span,
                        what: "the default configuration",
                        want: crate::values::Ty::Str,
                        found: o.ty(),
                    });
                }
            }
            continue;
        }
        if !matches!(v, Value::Map(_)) {
            return Err(Error::WrongType {
                span: a.value.span,
                what: "a configuration (a keyed map: {L: 40, ..})",
                want: crate::values::Ty::Map,
                found: v.ty(),
            });
        }
        if rows.iter().any(|r| r.0 == *name) {
            return Err(Error::Configs {
                span: *sp,
                why: format!("two rows named {name}"),
            });
        }
        rows.push((name.clone(), *sp, v));
    }
    let Some((chosen, csp)) = chosen else {
        return Err(Error::MissingArg {
            span,
            func: "configs",
            arg: "default",
        });
    };
    if rows.is_empty() {
        return Err(Error::MissingArg {
            span,
            func: "configs",
            arg: "a row",
        });
    }
    let keys = |v: &Value| -> Vec<String> {
        match v {
            Value::Map(m) => m.iter().map(|(k, _)| k.to_string()).collect(),
            _ => vec![],
        }
    };
    let first = keys(&rows[0].2);
    for (name, sp, v) in &rows[1..] {
        let ks = keys(v);
        if let Some(k) = first
            .iter()
            .find(|k| !ks.contains(k))
            .or(ks.iter().find(|k| !first.contains(k)))
        {
            return Err(Error::Configs {
                span: *sp,
                why: format!(
                    "row {name} and row {} differ in key {k}: every row has the same keys",
                    rows[0].0
                ),
            });
        }
    }
    let Some(k) = rows.iter().position(|r| r.0 == chosen) else {
        return Err(Error::UnknownConfig {
            span: csp,
            name: chosen,
            rows: rows.iter().map(|r| r.0.clone()).collect(),
        });
    };
    let text = |v: &Value| match v {
        Value::Num(n) => forge_agent::short(n.v),
        Value::Str(s) => s.to_string(),
        o => format!("{o:?}"),
    };
    let values = rows
        .iter()
        .map(|r| match &r.2 {
            Value::Map(m) => m.iter().map(|(k, v)| (k.to_string(), text(v))).collect(),
            _ => vec![],
        })
        .collect();
    ev.props.configs = Some(Table {
        rows: rows.iter().map(|r| r.0.clone()).collect(),
        chosen,
        values,
        span,
    });
    Ok(rows.swap_remove(k).2)
}

/// `src` built as configuration `row`: its table's `default:` set to it. Refused (with the rows
/// it has) if it has no table or no such row.
pub fn choose(src: &str, row: &str) -> Result<String, ChooseError> {
    let prog = crate::syntax::parse(src).map_err(|_| ChooseError::Unparsed)?;
    let mut found: Option<(Span, Vec<String>)> = None;
    crate::syntax::walk(&prog, &mut |s| {
        let (StmtKind::Shared { value, .. } | StmtKind::Assign { value, .. }) = &s.kind else {
            return;
        };
        let ExprKind::Call(f, args) = &value.kind else {
            return;
        };
        if !matches!(&f.kind, ExprKind::Name(n) if n == "configs") || found.is_some() {
            return;
        }
        let rows = args
            .iter()
            .filter_map(|a| a.name.as_ref().map(|n| n.0.clone()))
            .filter(|n| n != "default")
            .collect();
        if let Some(d) = args
            .iter()
            .find(|a| a.name.as_ref().is_some_and(|n| n.0 == "default"))
        {
            found = Some((d.value.span, rows));
        }
    });
    let Some((at, rows)) = found else {
        return Err(ChooseError::NoTable);
    };
    if !rows.iter().any(|r| r == row) {
        return Err(ChooseError::NoRow {
            row: row.into(),
            rows,
        });
    }
    let (lo, hi) = (at.lo as usize, at.hi as usize);
    Ok(format!("{}{:?}{}", &src[..lo], row, &src[hi..]))
}

/// Why a configuration could not be chosen.
#[derive(Clone, Debug, PartialEq)]
pub enum ChooseError {
    Unparsed,
    /// The file has no `configs(..)` with a `default:`.
    NoTable,
    NoRow {
        row: String,
        rows: Vec<String>,
    },
}

impl std::fmt::Display for ChooseError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            ChooseError::Unparsed => write!(f, "the file does not parse"),
            ChooseError::NoTable => write!(f, "the file has no configurations (`configs(default: .., ..)`)"),
            ChooseError::NoRow { row, rows } => {
                write!(f, "no configuration {row}: it has {}", rows.join(", "))
            }
        }
    }
}
