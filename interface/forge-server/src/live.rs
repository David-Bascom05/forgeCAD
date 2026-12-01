//! What the server knows right now beside the files, for Home's listing (research/hosted/HOME.md
//! §3.2, §3.5): who has each document open (`here`), and who last changed it (`by`), as seen
//! since the server started. Shared by every connection's thread, each document's actor and the
//! HTTP API, under short locks (never held across I/O).

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

/// The most documents `by` remembers (a server's own documents; past it, the oldest forgotten).
pub const BY_KEPT: usize = 100_000;

#[derive(Default, Debug)]
pub struct Live {
    /// document → account name → that account's connections to it.
    open: Mutex<HashMap<String, HashMap<String, usize>>>,
    by: Mutex<Edits>,
}

/// Who last changed each document.
#[derive(Default, Debug)]
struct Edits {
    /// document → (the account whose op was committed last, when: `n` then).
    last: HashMap<String, (String, u64)>,
    /// Ops seen (orders `last`, to forget the oldest past [`BY_KEPT`]).
    n: u64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Live {
    /// `who` opened `doc`: present until the returned guard is dropped (however the connection
    /// ends).
    pub fn join<'a>(&'a self, doc: &str, who: &str) -> Here<'a> {
        *lock(&self.open)
            .entry(doc.to_string())
            .or_default()
            .entry(who.to_string())
            .or_insert(0) += 1;
        Here {
            live: self,
            doc: doc.to_string(),
            who: who.to_string(),
        }
    }

    fn leave(&self, doc: &str, who: &str) {
        let mut m = lock(&self.open);
        if let Some(people) = m.get_mut(doc) {
            if let Some(n) = people.get_mut(who) {
                *n = n.saturating_sub(1);
                if *n == 0 {
                    people.remove(who);
                }
            }
            if people.is_empty() {
                m.remove(doc);
            }
        }
    }

    /// The people (accounts, not connections) with `doc` open now.
    pub fn here(&self, doc: &str) -> usize {
        lock(&self.open).get(doc).map_or(0, HashMap::len)
    }

    /// The people with any document under `folder` open that `visible` lets the caller know of.
    pub fn here_under(&self, folder: &str, visible: impl Fn(&str) -> bool) -> usize {
        let m = lock(&self.open);
        let mut people: std::collections::HashSet<&str> = Default::default();
        for (doc, who) in m.iter() {
            if crate::sharing::contains(folder, doc) && doc != folder && visible(doc) {
                people.extend(who.keys().map(String::as_str));
            }
        }
        people.len()
    }

    /// The people (account names, sorted) with `path` open, or a document under it.
    pub fn people_at(&self, path: &str) -> Vec<String> {
        let m = lock(&self.open);
        let mut v: Vec<String> = m
            .iter()
            .filter(|(doc, _)| doc.as_str() == path || crate::sharing::contains(path, doc))
            .flat_map(|(_, who)| who.keys().cloned())
            .collect();
        v.sort();
        v.dedup();
        v
    }

    /// `who`'s op on `doc` was committed.
    pub fn changed(&self, doc: &str, who: &str) {
        let mut g = lock(&self.by);
        g.n += 1;
        let at = g.n;
        g.last.insert(doc.to_string(), (who.to_string(), at));
        if g.last.len() > BY_KEPT {
            let oldest = g.last.iter().min_by_key(|x| x.1.1).map(|x| x.0.clone());
            if let Some(k) = oldest {
                g.last.remove(&k);
            }
        }
    }

    /// Who last changed `doc`, if the server saw it.
    pub fn by(&self, doc: &str) -> Option<String> {
        lock(&self.by).last.get(doc).map(|x| x.0.clone())
    }
}

/// One connection's presence in a document (ends when dropped).
pub struct Here<'a> {
    live: &'a Live,
    doc: String,
    who: String,
}

impl Drop for Here<'_> {
    fn drop(&mut self) {
        self.live.leave(&self.doc, &self.who);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_not_connections_and_gone_when_dropped() {
        let l = Live::default();
        let a = l.join("acme/a.fg", "ada");
        let a2 = l.join("acme/a.fg", "ada");
        let b = l.join("acme/a.fg", "bo");
        let c = l.join("acme/secret/c.fg", "cy");
        assert_eq!(l.here("acme/a.fg"), 2);
        assert_eq!(l.here_under("acme", |_| true), 3);
        assert_eq!(l.here_under("acme", |d| !d.contains("secret")), 2);
        drop((a, b, c));
        assert_eq!(l.here("acme/a.fg"), 1, "ada's second connection");
        drop(a2);
        assert_eq!(l.here("acme/a.fg"), 0);
        l.changed("acme/a.fg", "bo");
        assert_eq!(l.by("acme/a.fg").as_deref(), Some("bo"));
        assert_eq!(l.by("acme/b.fg"), None);
    }
}
