//! Configurations: a part family as one file. `configs(default: "small", small: {L: 40, ..},
//! large: {L: 80, ..})` is a table of rows, each a keyed map of the same keys; it evaluates to
//! the chosen row, so `shared L = size.L` reads that row's L. The row is chosen in the text:
//! `default:` names it, and choosing another (`fg build F --config large`, an assembly's
//! `part(F, config: "large")`) writes that name there (`choose`), as `with:` writes params.

use crate::error::Error;
use crate::eval::{Eval, R, Value};
use crate::syntax::{Arg, ExprKind, Span, StmtKind};

/// Row keys that are a model state, not values: features taken out of the build, and assembly
/// occurrences suppressed or hidden.
pub const STATE_KEYS: &[&str] = &["suppress", "instances"];

/// A part's table of configurations: its rows' names in order, and the one it was built as.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub rows: Vec<String>,
    pub chosen: String,
    /// Each row's values, by key, as text (a BOM's or a family table's columns); state keys apart.
    pub values: Vec<Vec<(String, String)>>,
    /// Each row's model state: the ids its `suppress:` takes out, and its `instances:`
    /// (occurrence id, "suppressed" or "hidden").
    pub suppressed: Vec<Vec<String>>,
    pub instances: Vec<Vec<(String, String)>>,
    pub span: Span,
}

impl Table {
    fn at(&self) -> usize {
        self.rows.iter().position(|r| *r == self.chosen).unwrap_or(0)
    }
    /// What the chosen row's `suppress:` takes out.
    pub fn suppress(&self) -> &[String] {
        &self.suppressed[self.at()]
    }
    /// The chosen row's hidden occurrences (a view's or Simplify's exclusions).
    pub fn hidden(&self) -> Vec<String> {
        self.instances[self.at()]
            .iter()
            .filter(|i| i.1 == "hidden")
            .map(|i| i.0.clone())
            .collect()
    }
}

/// What the chosen configuration's `instances:` says of occurrence `id`.
pub fn instance_state<'a>(ev: &'a Eval, id: &str) -> Option<&'a str> {
    let t = ev.props.configs.as_ref()?;
    t.instances[t.at()]
        .iter()
        .find(|i| i.0 == id)
        .map(|i| i.1.as_str())
}

/// Whether statement `s` is out of the build in the chosen state: it binds an id `suppress:`
/// names, or reads a name taken out (the Suppress op's closure); what it binds is then out too.
pub fn skips(ev: &mut Eval, s: &crate::syntax::Stmt) -> bool {
    let out: Vec<String> = ev
        .props
        .configs
        .as_ref()
        .map_or(vec![], |t| t.suppress().to_vec());
    let binds = crate::edit::bound(std::slice::from_ref(s));
    let mut take = binds.iter().any(|b| out.contains(b));
    if let StmtKind::Param { owner, .. } = &s.kind {
        take |= owner
            .first()
            .is_some_and(|o| out.contains(&o.name) || ev.state_skipped.contains(&o.name));
    }
    if !take && !ev.state_skipped.is_empty() {
        crate::syntax::walk_exprs(std::slice::from_ref(s), &mut |e| {
            if let ExprKind::Name(n) = &e.kind {
                take |= ev.state_skipped.contains(n);
            }
        });
    }
    if take {
        ev.state_skipped.extend(binds);
    }
    take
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
            Value::Map(m) => m
                .iter()
                .map(|(k, _)| k.to_string())
                .filter(|k| !STATE_KEYS.contains(&k.as_str()))
                .collect(),
            _ => vec![],
        }
    };
    // each row's state: `suppress: ["id", ..]`, `instances: {occ: "suppressed" | "hidden"}`
    let mut suppressed = vec![];
    let mut instances = vec![];
    for (name, sp, v) in &rows {
        let Value::Map(m) = v else {
            unreachable!("checked a map")
        };
        let get = |k: &str| m.iter().find(|x| x.0.to_string() == k).map(|x| x.1.clone());
        let bad = |why: String| Error::Configs { span: *sp, why };
        let mut sup = vec![];
        match get("suppress") {
            None => {}
            Some(Value::List(xs)) => {
                for x in xs.iter() {
                    let Value::Str(id) = x else {
                        return Err(bad(format!(
                            "row {name}'s suppress: lists ids as strings: [\"boss\", ..]"
                        )));
                    };
                    sup.push(id.to_string());
                }
            }
            Some(_) => {
                return Err(bad(format!(
                    "row {name}'s suppress: is a list of ids: [\"boss\", ..]"
                )));
            }
        }
        let mut ins = vec![];
        match get("instances") {
            None => {}
            Some(Value::Map(xs)) => {
                for (k, x) in xs.iter() {
                    match x {
                        Value::Str(w) if matches!(&**w, "suppressed" | "hidden") => {
                            ins.push((k.to_string(), w.to_string()))
                        }
                        _ => {
                            return Err(bad(format!(
                                "row {name}'s instances: says \"suppressed\" or \"hidden\" of each occurrence"
                            )));
                        }
                    }
                }
            }
            Some(_) => {
                return Err(bad(format!(
                    "row {name}'s instances: is a map: {{occ: \"suppressed\" | \"hidden\"}}"
                )));
            }
        }
        suppressed.push(sup);
        instances.push(ins);
    }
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
            Value::Map(m) => m
                .iter()
                .filter(|(k, _)| !STATE_KEYS.contains(&k.to_string().as_str()))
                .map(|(k, v)| (k.to_string(), text(v)))
                .collect(),
            _ => vec![],
        })
        .collect();
    ev.props.configs = Some(Box::new(Table {
        rows: rows.iter().map(|r| r.0.clone()).collect(),
        chosen,
        values,
        suppressed,
        instances,
        span,
    }));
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

/// Choosing row `row` of `src`'s table as a typed op: the table's statement's right side written
/// with it (`SetParamText` for `shared T = configs(..)`), or its `default:` set (`SetArg` for
/// `T = configs(..)`).
pub fn choose_op(src: &str, row: &str) -> Result<crate::error::Op, ChooseError> {
    use crate::error::{Op, ParamKey};
    let chosen = choose(src, row)?;
    let prog = crate::syntax::parse(&chosen).map_err(|_| ChooseError::Unparsed)?;
    let is_table = |e: &crate::syntax::Expr| matches!(&e.kind, ExprKind::Call(f, _) if matches!(&f.kind, ExprKind::Name(n) if n == "configs"));
    for s in &prog {
        match &s.kind {
            StmtKind::Shared { name, value } if is_table(value) => {
                return Ok(Op::SetParamText {
                    param: ParamKey::shared(name),
                    text: chosen[value.span.lo as usize..value.span.hi as usize].to_string(),
                });
            }
            StmtKind::Assign { name, value } if is_table(value) => {
                return Ok(Op::SetArg {
                    id: name.clone(),
                    arg: "default".into(),
                    text: format!("{row:?}"),
                });
            }
            _ => {}
        }
    }
    Err(ChooseError::NoTable)
}

/// A source named with its configuration, `"plate.fg#large"`: the file and the row.
pub fn source(named: &str) -> (&str, Option<&str>) {
    match named.rsplit_once('#') {
        Some((f, row)) if !f.is_empty() && !row.is_empty() => (f, Some(row)),
        _ => (named, None),
    }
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
