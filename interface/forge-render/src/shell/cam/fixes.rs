//! A run's typed refusals read for the app: which statement and which of its fields each is
//! about, the refusal in words, and its fix as an edit of the document's text (the language's own
//! `SetArg`, or the argument left out for its default), so the panels show the refusal, the fix
//! as a button, and the field highlighted in its dialog.
//!
//! The refusals read here are the CAM safety checks': `BadLimit` (a clearance or tolerance that
//! is not a length the checks may use), `BadValue` (an op's number, a chuck's size), `BadWcs`,
//! `SameWorkOffset`, `NoWorkOffsets`, `NoProgramStop`, `LowClear`, `IndexNotClear` and
//! `SetupSequence`. Each names its fix as `SetArg KEY: VALUE` in its words.

use super::doc::{Edit, Stmt};
use super::run::Run;

/// The codes this module reads.
pub const CODES: [&str; 9] = [
    "BadLimit",
    "BadValue",
    "BadWcs",
    "SameWorkOffset",
    "NoWorkOffsets",
    "NoProgramStop",
    "LowClear",
    "IndexNotClear",
    "SetupSequence",
];

/// One refusal, for the app.
#[derive(Clone, Debug, PartialEq)]
pub struct Fix {
    pub code: String,
    /// The statement whose field it is about (a setup, an op, a program).
    pub stmt: String,
    /// The field: the statement's keyword argument (the one holding it, when the value is inside
    /// another call: a vise's clearance is the setup's `fixture`).
    pub field: String,
    /// The refusal in words, its code and statement prefix off.
    pub why: String,
    /// What the button does; None where the refusal names no one value (the field is shown).
    pub edit: Option<Edit>,
    /// The button's words.
    pub label: String,
    /// Where the run says it: its error (by index), or a program's error (by name).
    pub error: Option<usize>,
    pub program: Option<String>,
}

/// The code at the head of an error's words (`line 3, `op1` (setup): BadLimit: ..`), if any.
pub fn code_in(e: &str) -> Option<&str> {
    let words = strip_who(e).1;
    let (head, _) = words.split_once(": ")?;
    (CODES.contains(&head)).then_some(head)
}

/// (`name` of the statement, the words after its prefix) of `line N, `name` (func): words`.
fn strip_who(e: &str) -> (Option<&str>, &str) {
    let Some(rest) = e.strip_prefix("line ") else {
        return (None, e);
    };
    let Some((head, words)) = rest.split_once(": ") else {
        return (None, e);
    };
    let name = head.split('`').nth(1);
    (name, words)
}

/// `SetArg KEY: VALUE` in `words`: the key, and the value when it is one literal (a number, a
/// quoted string), else None (the words describe it: "a value over 0").
fn set_arg(words: &str) -> Option<(String, Option<String>)> {
    let at = words.find("SetArg ")?;
    let rest = &words[at + "SetArg ".len()..];
    let (k, v) = rest.split_once(": ")?;
    if k.is_empty() || !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let v = v.trim();
    let lit: String = if v.starts_with('"') {
        v.chars()
            .enumerate()
            .take_while(|(i, c)| *i == 0 || *c != '"')
            .map(|x| x.1)
            .chain(std::iter::once('"'))
            .collect()
    } else {
        v.chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
            .collect()
    };
    let lit = lit.trim_end_matches('.').to_string();
    let ok = lit.starts_with('"') || lit.parse::<f64>().is_ok();
    Some((k.to_string(), ok.then_some(lit)))
}

/// The keyword argument of `s` that holds `key: ..`: `key` itself, or the argument whose call
/// writes it (a vise's `clearance:` inside the setup's `fixture`, a chuck's sizes).
fn holder(s: &Stmt, key: &str, old: Option<&str>) -> Option<String> {
    // the statement's own, unless the refused value is another's (a setup's clearance is fine
    // and its vise's is not)
    if s.arg(key).is_some_and(|t| old.is_none_or(|o| same_number(t, o))) {
        return Some(key.to_string());
    }
    let pat = format!("{key}:");
    s.args
        .iter()
        .find(|a| a.key.is_some() && a.text.contains(&pat))
        .and_then(|a| a.key.clone())
}

/// Whether `a` (as written) and `b` (as printed) are the same number, or the same text.
fn same_number(a: &str, b: &str) -> bool {
    match (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
        (Ok(x), Ok(y)) => x == y,
        _ => a.trim() == b.trim(),
    }
}

/// The refused value as the words quote it: `key: VALUE`.
fn quoted(words: &str, key: &str) -> Option<String> {
    let pat = format!("`{key}: ");
    let i = words.find(&pat)? + pat.len();
    words[i..].split('`').next().map(str::to_string)
}

/// `text` (a call's text) with its `key: ..` argument's value replaced by `new`.
pub fn replace_kw(text: &str, key: &str, new: &str) -> Option<String> {
    let pat = format!("{key}:");
    let mut from = 0;
    while let Some(i) = text[from..].find(&pat) {
        let i = from + i;
        // a whole keyword (not the tail of another)
        let before_ok = text[..i]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
        if !before_ok {
            from = i + pat.len();
            continue;
        }
        let vs = i + pat.len();
        // the value: to the next comma or closing bracket at its own depth
        let (mut depth, mut end) = (0i32, text.len());
        for (k, c) in text[vs..].char_indices() {
            match c {
                '(' | '[' => depth += 1,
                ')' | ']' if depth == 0 => {
                    end = vs + k;
                    break;
                }
                ')' | ']' => depth -= 1,
                ',' if depth == 0 => {
                    end = vs + k;
                    break;
                }
                _ => {}
            }
        }
        return Some(format!("{} {new}{}", &text[..vs], &text[end..]));
    }
    None
}

fn fix_for(code: &str, stmts: &[Stmt], stmt: &str, words: &str) -> Option<Fix> {
    let s = stmts.iter().find(|s| s.name == stmt)?;
    let (key, val) = set_arg(words)?;
    let old = quoted(words, &key);
    let field = holder(s, &key, old.as_deref()).unwrap_or_else(|| key.clone());
    let edit = match &val {
        Some(v) if field == key => Some(Edit::Set {
            id: stmt.into(),
            arg: key.clone(),
            text: v.clone(),
        }),
        Some(v) => s
            .arg(&field)
            .and_then(|t| replace_kw(t, &key, v))
            .map(|t| Edit::Set {
                id: stmt.into(),
                arg: field.clone(),
                text: t,
            }),
        // an op's number with no one value to set: left out, for its default
        None if code == "BadValue" && s.arg(&key).is_some() && field == key => Some(Edit::Unset {
            id: stmt.into(),
            arg: key.clone(),
        }),
        None => None,
    };
    let label = match (&edit, &val) {
        (Some(Edit::Unset { .. }), _) => format!("Use the default {}", words_of(&key)),
        (Some(_), Some(v)) if key == "wcs" => {
            format!("Use G{} for {stmt}", 54 + v.parse::<u32>().unwrap_or(0))
        }
        (Some(_), Some(v)) => format!("Set {} to {}", words_of(&key), v.trim_matches('"')),
        _ => format!("Show {}", words_of(&key)),
    };
    Some(Fix {
        code: code.into(),
        stmt: stmt.into(),
        field,
        why: words.trim_start_matches(&format!("{code}: ")).to_string(),
        edit,
        label,
        error: None,
        program: None,
    })
}

/// Every refusal of the run that this module reads, with its fix: the statements' errors, then
/// the programs'.
pub fn of_run(run: &Run) -> Vec<Fix> {
    let mut out = vec![];
    for (k, e) in run.errors.iter().enumerate() {
        let (who, words) = strip_who(e);
        let code = run
            .error_codes
            .iter()
            .find(|(i, _)| *i == k)
            .map(|x| x.1.as_str())
            .or_else(|| code_in(e));
        let (Some(who), Some(code)) = (who, code) else {
            continue;
        };
        if !CODES.contains(&code) {
            continue;
        }
        if let Some(mut f) = fix_for(code, &run.stmts, who, words) {
            f.error = Some(k);
            out.push(f);
        }
    }
    for p in &run.programs {
        let (Some(code), Some(e)) = (p.code.as_deref(), p.error.as_deref()) else {
            continue;
        };
        let prog = p.name.split('/').next().unwrap_or(&p.name).to_string();
        // the statement the fix is on: a setup the words name (`setup `X``), else the program
        let named = |w: &str| -> Option<String> {
            let i = w
                .find("on setup `")
                .map(|i| i + "on setup `".len())
                .or_else(|| w.strip_prefix("Setup `").map(|_| "Setup `".len()))?;
            w[i..].split('`').next().map(str::to_string)
        };
        match code {
            "SameWorkOffset" | "LowClear" => {
                if let Some(su) = named(e).or_else(|| p.setups.first().cloned())
                    && let Some(mut f) = fix_for(code, &run.stmts, &su, e)
                {
                    f.program = Some(p.name.clone());
                    out.push(f);
                }
            }
            "NoWorkOffsets" | "NoProgramStop" => out.push(Fix {
                code: code.into(),
                stmt: prog.clone(),
                field: "split".into(),
                why: e.to_string(),
                edit: Some(Edit::Set {
                    id: prog.clone(),
                    arg: "split".into(),
                    text: "\"setup\"".into(),
                }),
                label: "Post each setup as its own program".into(),
                error: None,
                program: Some(p.name.clone()),
            }),
            "SetupSequence" => out.push(Fix {
                code: code.into(),
                stmt: prog.clone(),
                field: String::new(),
                why: e.to_string(),
                edit: None,
                label: String::new(),
                error: None,
                program: Some(p.name.clone()),
            }),
            _ => {}
        }
    }
    out
}

/// A field's keyword in words, for a button.
pub fn words_of(key: &str) -> &str {
    match key {
        "wcs" => "work offset",
        "tol" => "tolerance",
        "clear" => "clear height",
        "retract" => "retract height",
        "holder_clearance" => "holder clearance",
        "rapid_clearance" => "rapid clearance",
        "fixture" => "workholding",
        "stepover" => "stepover",
        k => k,
    }
}

/// A refusal's words for a person: the sentence, its `SetArg ..` syntax left for the hover (the
/// fix's button says it in words).
pub fn plain(why: &str) -> &str {
    why.split(" SetArg ").next().unwrap_or(why).trim_end()
}

/// The fields of statement `stmt` the run refuses, each with its refusal's words.
pub fn flags(run: &Run, stmt: &str) -> Vec<(String, String)> {
    of_run(run)
        .into_iter()
        .filter(|f| f.stmt == stmt && !f.field.is_empty())
        .map(|f| (f.field, plain(&f.why).to_string()))
        .collect()
}

/// The setup dialog's tab that holds `field` (milling; a lathe setup's: `lathe`).
pub fn setup_tab(field: &str, lathe: bool) -> usize {
    match (lathe, field) {
        (false, "tol" | "clearance" | "clear" | "retract") => 2,
        (false, "stock" | "margin" | "below" | "min" | "max") => 1,
        (true, "bar" | "front") => 1,
        (true, "tol" | "clearance" | "holder_clearance" | "rapid_clearance") => 2,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_keyword_inside_a_call_is_replaced_alone() {
        let t = "vise(\"generic-vise-150\", across: \"x\", clamp: 4, clearance: -50)";
        assert_eq!(
            replace_kw(t, "clearance", "1").unwrap(),
            "vise(\"generic-vise-150\", across: \"x\", clamp: 4, clearance: 1)"
        );
        assert_eq!(
            replace_kw("chuck(face: -70, grip: 30, jaw: -15)", "jaw", "15").unwrap(),
            "chuck(face: -70, grip: 30, jaw: 15)"
        );
        assert!(replace_kw("f(xclearance: 2)", "clearance", "1").is_none());
    }

    #[test]
    fn the_fix_is_read_from_the_words() {
        assert_eq!(
            set_arg("x. SetArg clearance: 1"),
            Some(("clearance".into(), Some("1".into())))
        );
        assert_eq!(
            set_arg("SetArg tol: 0.01 (the setup's)"),
            Some(("tol".into(), Some("0.01".into())))
        );
        assert_eq!(
            set_arg("SetArg wcs: 1 on setup `opj` (G55)"),
            Some(("wcs".into(), Some("1".into())))
        );
        assert_eq!(
            set_arg("SetArg step: a value over 0"),
            Some(("step".into(), None))
        );
        assert_eq!(
            code_in("line 5, `op1` (setup): BadLimit: `clearance: -50` .."),
            Some("BadLimit")
        );
        assert_eq!(code_in("line 5, `op1` (setup): something else"), None);
    }
}
