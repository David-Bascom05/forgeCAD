//! Forge ids from another system's names: a FreeCAD object's Label (what its user sees), else its
//! Name, else the role it plays, written lower_snake, never a keyword or a built-in, each once.
//! The same file always gives the same ids: nothing here depends on anything but the names and
//! the order they are asked for.

use std::collections::HashSet;

/// `s` as a Forge name, or None where nothing of it is left: `BaseFlange` `base_flange`,
/// `Pad001` `pad001`, `Fillet (copy)` `fillet_copy`, `2nd boss` `n2nd_boss`. Letters are ASCII
/// only: any other letter is a break between words.
pub fn ident(s: &str) -> Option<String> {
    let cs: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut gap = false;
    for (i, &c) in cs.iter().enumerate() {
        if !c.is_ascii_alphanumeric() {
            gap = !out.is_empty();
            continue;
        }
        let prev = i.checked_sub(1).map(|j| cs[j]);
        let next = cs.get(i + 1).copied();
        // a word starts at an upper-case letter after a lower-case one or a digit, or at the last
        // capital of a run that a lower-case letter follows (`HTMLParser` html_parser)
        let starts = c.is_ascii_uppercase()
            && prev.is_some_and(|p| {
                p.is_ascii_lowercase()
                    || p.is_ascii_digit()
                    || (p.is_ascii_uppercase() && next.is_some_and(|n| n.is_ascii_lowercase()))
            });
        if !out.is_empty() && (gap || starts) && !out.ends_with('_') {
            out.push('_');
        }
        gap = false;
        out.push(c.to_ascii_lowercase());
    }
    if out.is_empty() {
        return None;
    }
    if out.starts_with(|c: char| c.is_ascii_digit()) {
        out.insert(0, 'n');
    }
    Some(out)
}

/// A name the program may not bind: a keyword, a built-in function or constant.
pub fn reserved(s: &str) -> bool {
    forge_lang::syntax::KEYWORDS.contains(&s)
        || forge_lang::builtins::builtin(s).is_some()
        || forge_lang::builtins::constant(s).is_some()
}

/// The ids a program has bound, so that each is bound once.
#[derive(Clone, Debug, Default)]
pub struct Ids {
    taken: HashSet<String>,
}

impl Ids {
    /// Names the program binds itself (its prelude, the params it writes): never given out.
    pub fn with(words: &[&str]) -> Ids {
        Ids {
            taken: words.iter().map(|w| w.to_string()).collect(),
        }
    }

    pub fn has(&self, s: &str) -> bool {
        self.taken.contains(s)
    }

    /// The first of `tries` that is a name, made free: a reserved one takes a `_` (`fillet_`),
    /// a taken one a count (`pad_2`, `pad_3`). `tries` ends with a word that is always a name.
    pub fn claim(&mut self, tries: &[&str]) -> String {
        self.claim_avoiding(tries, &|_| false)
    }

    /// As `claim`, treating names `also` holds as reserved too.
    pub fn claim_avoiding(&mut self, tries: &[&str], also: &dyn Fn(&str) -> bool) -> String {
        let bad = |s: &str| reserved(s) || also(s);
        let base = tries.iter().find_map(|t| ident(t)).unwrap_or_else(|| "f".into());
        let base = if bad(&base) { format!("{base}_") } else { base };
        let mut out = base.clone();
        let mut k = 1;
        // a count makes any name free of `also`'s pattern in a few tries; past that, a plain word
        while self.taken.contains(&out) || bad(&out) {
            if k > 1000 {
                return self.claim_avoiding(&["value"], &|_| false);
            }
            k += 1;
            out = if base.ends_with('_') {
                format!("{base}{k}")
            } else {
                format!("{base}_{k}")
            };
        }
        self.taken.insert(out.clone());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_become_lower_snake() {
        for (a, b) in [
            ("BaseFlange", "base_flange"),
            ("Pad001", "pad001"),
            ("Pad", "pad"),
            ("Fillet (copy)", "fillet_copy"),
            ("HTMLParser", "html_parser"),
            ("2nd boss", "n2nd_boss"),
            ("Körper", "k_rper"),
            ("  a--b  ", "a_b"),
            ("Sketch.Constraints.height", "sketch_constraints_height"),
        ] {
            assert_eq!(ident(a).as_deref(), Some(b), "{a}");
        }
        assert_eq!(ident("§§"), None);
    }

    #[test]
    fn claims_avoid_keywords_builtins_and_each_other() {
        let mut ids = Ids::with(&["ref"]);
        assert_eq!(ids.claim(&["Fillet"]), "fillet_");
        assert_eq!(ids.claim(&["Fillet"]), "fillet_2");
        assert_eq!(ids.claim(&["Pad"]), "pad");
        assert_eq!(ids.claim(&["pad"]), "pad_2");
        assert_eq!(ids.claim(&["ref"]), "ref_2");
        assert_eq!(ids.claim(&["sketch"]), "sketch_");
        assert_eq!(ids.claim(&["§", "Pocket001"]), "pocket001");
        assert_eq!(ids.claim(&["§", "pocket"]), "pocket");
        // a pattern that holds every count still ends
        assert_eq!(ids.claim_avoiding(&["l2"], &|s| s.starts_with('l')), "value");
        let digits = |s: &str| s.ends_with(|c: char| c.is_ascii_digit());
        assert_eq!(ids.claim_avoiding(&["l2"], &digits), "l2_");
    }
}
