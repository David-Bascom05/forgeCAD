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
    /// The refusal as the language says it, its code and statement prefix off: the hover.
    pub why: String,
    /// The refusal for a person (`person`): what the value is and what it must be, no syntax.
    pub person: String,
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

/// The statement an error is about (`line 3, `op1` (setup): ..` is op1), if it names one.
pub fn who_of(e: &str) -> Option<&str> {
    strip_who(e).0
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
        person: person(code, words),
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
                person: person(code, e),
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
                person: person(code, e),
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

/// A keyword's unit as a value of it is said, if any.
fn unit_of(key: &str) -> &'static str {
    match key {
        "feed" | "f" | "link_feed" | "plunge_feed" | "ramp_feed" | "lead_in_feed" | "min_feed"
        | "max_feed" => " mm/min",
        "vc" => " m/min",
        "rpm" => " rpm",
        "passes" | "wcs" => "",
        _ => " mm",
    }
}

/// A number as the words wrote it, for a person: a real minus sign.
fn signed(v: &str) -> String {
    match v.strip_prefix('-') {
        Some(r) => format!("\u{2212}{r}"),
        None => v.to_string(),
    }
}

/// `text` from `from` to the next `to`, if both are there.
fn between<'a>(text: &'a str, from: &str, to: &str) -> Option<&'a str> {
    let i = text.find(from)? + from.len();
    let j = text[i..].find(to)? + i;
    Some(&text[i..j])
}

/// The first `key: value` the words quote (`` `clearance: -1` `` or `chuck(.., jaw: -15)`).
fn quoted_kv(words: &str) -> Option<(&str, &str)> {
    let q = between(words, "`", "`").or_else(|| between(words, "(.., ", ")"))?;
    let (k, v) = q.split_once(": ")?;
    Some((k.trim(), v.trim()))
}

fn cap(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| {
        f.to_uppercase().collect::<String>() + c.as_str()
    })
}

/// A refusal for a person (UX-LEAD): what the value is and what it must be, in plain words, no
/// Forge syntax, no code, no reason the check gives (those stay on the hover: `why`).
pub fn person(code: &str, words: &str) -> String {
    let words = strip_who(words).1;
    let words = words.strip_prefix(&format!("{code}: ")).unwrap_or(words);
    match code {
        "BadLimit" | "BadValue" => {
            let Some((k, v)) = quoted_kv(words) else { return plain(words).to_string() };
            let label = cap(words_of(k));
            if v.parse::<f64>().map_or(true, |x| !x.is_finite()) {
                return format!("{label} is not a number. It must be a finite number.");
            }
            let unit = unit_of(k);
            let rule = if let Some(most) = between(words, "over 0 and at most ", " mm") {
                format!("It must be more than 0 and at most {most} mm.")
            } else if let Some(most) = between(words, "from 0 to ", " mm") {
                format!("It must be from 0 to {most} mm.")
            } else if words.contains("at least 0") {
                "It must be 0 or more.".to_string()
            } else {
                "It must be more than 0.".to_string()
            };
            format!("{label} is {}{unit}. {rule}", signed(v))
        }
        "BadWcs" => match quoted_kv(words) {
            Some((_, v)) => format!("Work offset {} doesn't exist. It must be 0 (G54) to 5 (G59).", signed(v)),
            None => plain(words).to_string(),
        },
        "SameWorkOffset" => {
            let names: Vec<&str> = words.split('`').skip(1).step_by(2).take(2).collect();
            let g = between(words, "both run in ", ":").unwrap_or("one work offset");
            match names.as_slice() {
                [a, b] => format!("{b} runs in {g}, as {a} does. Each setup in one program needs its own work offset."),
                _ => plain(words).to_string(),
            }
        }
        "LowClear" => {
            if let (Some(c), Some(r)) = (between(words, "(z = ", ")"), between(words, "reach z = ", ",")) {
                format!("The clear height is {c} mm, but the part, stock and workholding reach {r} mm. Tools come down from it after a tool change and between paths, so it must be higher.")
            } else if let (Some(c), Some(r)) = (between(words, "holes at z = ", ","), between(words, "must miss (z = ", ")")) {
                format!("Its drilling cycle moves between holes at {c} mm, below the work at {r} mm. The retract height must be higher.")
            } else {
                plain(words).to_string()
            }
        }
        "NoWorkOffsets" => "This post writes no work offsets, so these setups can't run in one program.".into(),
        "NoProgramStop" => "This post has no program stop to refixture the part, so these setups can't run in one program.".into(),
        "IndexNotClear" => "The tool-change point is too close to the work: the tools pass the part, bar or chuck on their way to it.".into(),
        "SetupSequence" => "The posted program doesn't keep its setups apart. This is a fault in the post, not in your document: please report it.".into(),
        _ => plain(words).to_string(),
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
        .map(|f| (f.field, f.person))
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
    fn refusals_read_for_a_person() {
        assert_eq!(
            person(
                "BadLimit",
                "`clearance: -1` must be a length over 0 and at most 1000 mm: a check never takes a negative, zero, infinite or NaN limit as slack. SetArg clearance: 0.1"
            ),
            "Clearance is \u{2212}1 mm. It must be more than 0 and at most 1000 mm."
        );
        assert_eq!(
            person(
                "BadLimit",
                "`tol: 5` must be a length from 0 to 0.5 mm: x. SetArg tol: 0.01"
            ),
            "Tolerance is 5 mm. It must be from 0 to 0.5 mm."
        );
        assert_eq!(
            person(
                "BadValue",
                "`step: 0` must be more than 0. SetArg step: a value over 0"
            ),
            "Step is 0 mm. It must be more than 0."
        );
        assert_eq!(
            person(
                "BadValue",
                "`step: NaN` is not a finite number. SetArg step: a number"
            ),
            "Step is not a number. It must be a finite number."
        );
        assert_eq!(
            person(
                "BadValue",
                "BadValue: chuck(.., jaw: -15) must be a length over 0 mm. SetArg jaw: the chuck's own"
            ),
            "Jaw is \u{2212}15 mm. It must be more than 0."
        );
        assert_eq!(
            person(
                "BadWcs",
                "`wcs: 6` is the work offset's number from 0 (G54) to 5 (G59). SetArg wcs: 0"
            ),
            "Work offset 6 doesn't exist. It must be 0 (G54) to 5 (G59)."
        );
        assert_eq!(
            person(
                "SameWorkOffset",
                "Setups `op1` and `opj` both run in G54: each setup of one program needs its own work offset, set where its part sits. SetArg wcs: 1 on setup `opj` (G55)"
            ),
            "opj runs in G54, as op1 does. Each setup in one program needs its own work offset."
        );
        assert!(person("LowClear", "Setup `op1`'s clear height (z = 17.5) is not above everything a tool must miss (the part, the stock and the workholding reach z = 20.001, with the clearance): x. SetArg clear: 1").starts_with("The clear height is 17.5 mm, but the part, stock and workholding reach 20.001 mm."));
        for (c, w) in [
            ("BadLimit", "`clearance: -1` must be .. SetArg clearance: 0.1"),
            ("SameWorkOffset", "Setups `a` and `b` both run in G54: x"),
        ] {
            let p = person(c, w);
            assert!(!p.contains('`') && !p.contains("SetArg") && !p.contains(c), "{p}");
        }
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
