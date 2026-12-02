//! A zipped project unpacked for writing into a project (research/hosted/HOME.md §3.5): every
//! member's path is checked first, and the whole archive is refused, in words, for one that
//! climbs out (`..`), starts at a root, or is a link. Members and their total are capped (the
//! zip reader caps what they inflate to).

use crate::zip::Zip;

/// The most members one archive may hold.
pub const ENTRIES_MAX: usize = 10_000;

/// The files of a zipped project, folders implied by their paths: (path, bytes), `/`-separated.
pub fn unpack(name: &str, data: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let z = Zip::new(data).map_err(|e| format!("{name}: {e}"))?;
    let names = z.names();
    if names.len() > ENTRIES_MAX {
        return Err(format!(
            "{name}: it holds {} files, past the {ENTRIES_MAX} a zipped project may",
            names.len()
        ));
    }
    let mut out = vec![];
    for m in names {
        let path = m.replace('\\', "/");
        if path.starts_with('/') || path.split('/').next().is_some_and(|p| p.ends_with(':')) {
            return Err(format!(
                "{name}: {m} starts at a root: a project's files are relative to it"
            ));
        }
        if path.split('/').any(|p| p == "..") {
            return Err(format!("{name}: {m} climbs out of the project (..)"));
        }
        if z.is_link(m) {
            return Err(format!("{name}: {m} is a link: links are never unpacked"));
        }
        if path.ends_with('/') {
            continue;
        }
        let bytes = z.read(m).ok_or_else(|| format!("{name}: {m} would not read"))?;
        let clean: Vec<&str> = path.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
        out.push((clean.join("/"), bytes));
    }
    Ok(out)
}
