//! A STEP file's assembly as Forge documents: one part file per product holding solids, one
//! assembly file per product using others, and each use an occurrence where the file places it.
//! The part files import the file's solids by entity (`import(FILE, solids: [..])`), so each
//! product's solids are read once, in their own coordinates, however many times it is used.
//!
//! Nothing is guessed: a file whose placements could not all be read, or whose uses go round, is
//! not written as an assembly (the caller says why); a product none of whose solids reads is left
//! out, with its uses, and named as refused.

use forge_math::{Frame, Point3, Vec3};
use forge_step::{Imported, Product};
use std::collections::BTreeSet;

/// The documents to write, by file name, the top first.
pub struct Documents {
    pub files: Vec<(String, String)>,
    /// Products (with their uses) left out, and why.
    pub refused: Vec<String>,
    /// Uses written (occurrences of part files, at every level).
    pub uses: usize,
    /// Distinct part files written.
    pub parts: usize,
}

/// Why a file's assembly is not written as one.
#[derive(Clone, Debug, PartialEq)]
pub enum NotAssembly {
    /// No product uses another: a part, as before.
    NoUses,
    /// The occurrence walk skipped a use or ran into its bound.
    Incomplete,
    /// A product uses itself, directly or through others.
    Cycle(String),
}

/// `imp`'s assembly, the STEP file named `model` beside the documents, the top as `stem.fg`.
pub fn documents(imp: &Imported, model: &str, stem: &str) -> Result<Documents, NotAssembly> {
    let ps = &imp.products;
    if ps.iter().all(|p| p.uses.is_empty()) {
        return Err(NotAssembly::NoUses);
    }
    if imp.stats.incomplete_placements {
        return Err(NotAssembly::Incomplete);
    }
    if let Some(p) = cycle(ps) {
        return Err(NotAssembly::Cycle(ps[p].name.clone()));
    }
    let read: BTreeSet<u32> = imp.solids.iter().map(|s| s.entity).collect();
    let solids_of =
        |p: &Product| -> Vec<u32> { p.solids.iter().copied().filter(|s| read.contains(s)).collect() };
    // which products hold anything: their own solids read, or a use of one that does (found from
    // those up: a chain of products can be any length)
    let own = |p: &Product| !solids_of(p).is_empty();
    let mut used_by = vec![Vec::new(); ps.len()];
    for (i, p) in ps.iter().enumerate() {
        for u in &p.uses {
            used_by[u.child].push(i);
        }
    }
    let mut holds: Vec<bool> = ps.iter().map(own).collect();
    let mut todo: Vec<usize> = (0..ps.len()).filter(|&i| holds[i]).collect();
    while let Some(i) = todo.pop() {
        for &p in &used_by[i] {
            if !holds[p] {
                holds[p] = true;
                todo.push(p);
            }
        }
    }
    let holds = |i: usize| holds[i];
    let mut refused = Vec::new();
    for (i, p) in ps.iter().enumerate() {
        if !holds(i) {
            let why: Vec<String> = imp
                .refusals
                .iter()
                .filter(|r| p.solids.contains(&r.entity))
                .map(|r| format!("{} #{}: {}", r.kind, r.entity, r.why))
                .collect();
            refused.push(format!(
                "product {:?}: no solid read{}",
                p.name,
                if why.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", why.join("; "))
                }
            ));
        }
    }
    // each product's file names: assemblies `stem-NAME.fg`, parts the same (an assembly that holds
    // solids of its own as well: `stem-NAME-solids.fg` for them)
    let tops: Vec<usize> = (0..ps.len()).filter(|&i| ps[i].top && holds(i)).collect();
    let mut taken: BTreeSet<String> = BTreeSet::new();
    taken.insert(format!("{stem}.fg"));
    let mut file_of = |name: &str| -> String {
        let base = format!("{stem}-{}", file_word(short(name)));
        let mut f = format!("{base}.fg");
        let mut k = 2;
        while !taken.insert(f.clone()) {
            f = format!("{base}-{k}.fg");
            k += 1;
        }
        f
    };
    let (mut part_file, mut asm_file) = (vec![None; ps.len()], vec![None; ps.len()]);
    for (i, p) in ps.iter().enumerate() {
        if !holds(i) {
            continue;
        }
        let assembly = p.uses.iter().any(|u| holds(u.child));
        if assembly {
            asm_file[i] = Some(if tops == [i] {
                format!("{stem}.fg")
            } else {
                file_of(&p.name)
            });
            if own(p) {
                part_file[i] = Some(file_of(&format!("{}-solids", short(&p.name))));
            }
        } else {
            part_file[i] = Some(file_of(&p.name));
        }
    }
    let mut files = Vec::new();
    // the top: the one top assembly itself, else one placing every top where it stands
    if tops.len() != 1 || asm_file[tops[0]].is_none() {
        let mut taken = reserved();
        let mut lines = vec![
            "assembly".to_string(),
            String::new(),
            format!("# {model}: {} top product(s)", tops.len()),
        ];
        for &t in &tops {
            lines.push(occurrence(
                short(&ps[t].name),
                &Frame::WORLD,
                &asm_file[t],
                &part_file[t],
                &mut taken,
            ));
        }
        files.push((format!("{stem}.fg"), lines.join("\n") + "\n"));
    }
    for (i, p) in ps.iter().enumerate() {
        if let Some(f) = &asm_file[i] {
            let mut taken = reserved();
            let mut lines = vec![
                "assembly".to_string(),
                String::new(),
                format!("# {} from {model}", short(&p.name)),
            ];
            if let Some(own) = &part_file[i] {
                lines.push(occurrence(
                    &format!("{}_solids", short(&p.name)),
                    &Frame::WORLD,
                    &None,
                    &Some(own.clone()),
                    &mut taken,
                ));
            }
            for u in p.uses.iter().filter(|u| holds(u.child)) {
                let name = use_name(&u.name, &ps[u.child].name);
                lines.push(occurrence(
                    name,
                    &u.frame,
                    &asm_file[u.child],
                    &part_file[u.child],
                    &mut taken,
                ));
            }
            let text = lines.join("\n") + "\n";
            if *f == format!("{stem}.fg") {
                files.insert(0, (f.clone(), text));
            } else {
                files.push((f.clone(), text));
            }
        }
        if let Some(f) = &part_file[i] {
            let s = solids_of(p);
            let list: Vec<String> = s.iter().map(u32::to_string).collect();
            files.push((
                f.clone(),
                format!(
                    "# {} from {model}: its solid(s) {}, where the file's product has them\nbody = import({}, solids: [{}])\n",
                    short(&p.name).replace('\n', " "),
                    s.iter().map(|e| format!("#{e}")).collect::<Vec<_>>().join(", "),
                    quote(model),
                    list.join(", ")
                ),
            ));
        }
    }
    // the occurrences of part files the top comes to: a subassembly's count once per use of it
    let mut per_doc = vec![0usize; ps.len()];
    fn leaves(
        i: usize,
        ps: &[Product],
        asm: &[Option<String>],
        own: &[Option<String>],
        memo: &mut [Option<usize>],
    ) -> usize {
        if let Some(n) = memo[i] {
            return n;
        }
        let n = if asm[i].is_none() {
            usize::from(own[i].is_some())
        } else {
            usize::from(own[i].is_some())
                + ps[i]
                    .uses
                    .iter()
                    .filter(|u| asm[u.child].is_some() || own[u.child].is_some())
                    .map(|u| leaves(u.child, ps, asm, own, memo))
                    .sum::<usize>()
        };
        memo[i] = Some(n);
        n
    }
    let mut memo = vec![None; ps.len()];
    for (i, n) in per_doc.iter_mut().enumerate() {
        *n = leaves(i, ps, &asm_file, &part_file, &mut memo);
    }
    let uses = tops.iter().map(|&t| per_doc[t]).sum();
    let parts = part_file.iter().flatten().count();
    Ok(Documents {
        files,
        refused,
        uses,
        parts,
    })
}

/// Names an occurrence never takes: the calls this document makes.
fn reserved() -> BTreeSet<String> {
    [
        "part",
        "subassembly",
        "pose",
        "ground",
        "import",
        "std",
        "assembly",
    ]
    .map(String::from)
    .into()
}

/// A product that uses itself, if any.
fn cycle(ps: &[Product]) -> Option<usize> {
    // 0 unseen, 1 on the path, 2 done
    let mut state = vec![0u8; ps.len()];
    for start in 0..ps.len() {
        if state[start] != 0 {
            continue;
        }
        let mut stack = vec![(start, 0usize)];
        state[start] = 1;
        while let Some(&mut (i, ref mut k)) = stack.last_mut() {
            if let Some(u) = ps[i].uses.get(*k) {
                *k += 1;
                match state[u.child] {
                    1 => return Some(u.child),
                    0 => {
                        state[u.child] = 1;
                        stack.push((u.child, 0));
                    }
                    _ => {}
                }
            } else {
                state[i] = 2;
                stack.pop();
            }
        }
    }
    None
}

/// One occurrence's line: a part file's or a subassembly's, grounded where the file places it.
fn occurrence(
    name: &str,
    f: &Frame,
    asm: &Option<String>,
    part: &Option<String>,
    taken: &mut BTreeSet<String>,
) -> String {
    let b = binding(name, taken);
    let at = if *f == Frame::WORLD {
        String::new()
    } else {
        format!(", at: {}", pose(f))
    };
    match (asm, part) {
        (Some(a), _) => format!("{b} = subassembly({}, ground: true{at})", quote(a)),
        (None, Some(p)) => format!("{b} = part({}, ground: true{at})", quote(p)),
        (None, None) => unreachable!("only products that hold something are placed"),
    }
}

/// A product's name as a person reads it: a path's last part (ForgeCAD writes a document's path),
/// without its `.fg` and its `#body`.
fn short(n: &str) -> &str {
    let n = n.trim();
    let n = n.rsplit(['/', '\\']).next().unwrap_or(n);
    let n = match n.rsplit_once('#') {
        Some((a, b)) if !a.is_empty() && b.chars().all(|c| c.is_ascii_digit()) => a,
        _ => n,
    };
    let n = n.strip_suffix(".fg").unwrap_or(n);
    if n.is_empty() { "part" } else { n }
}

/// A use's name, where it names more than a number (ForgeCAD writes an instance's id), else its
/// product's.
fn use_name<'a>(u: &'a str, product: &'a str) -> &'a str {
    if u.is_empty() || u.chars().all(|c| c.is_ascii_digit()) {
        short(product)
    } else {
        u
    }
}

/// A file name's word for a product: letters, digits, `-` and `_`, the rest `_`.
fn file_word(n: &str) -> String {
    let w: String = n
        .chars()
        .take(48)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if w.is_empty() { "part".into() } else { w }
}

fn num(x: f64) -> String {
    if x == 0.0 { "0".into() } else { format!("{x}") }
}

fn tuple(v: Vec3) -> String {
    format!("({}, {}, {})", num(v.x), num(v.y), num(v.z))
}

/// `pose(at:, z:, x:)`, exactly: every digit Rust's shortest round trip gives.
fn pose(f: &Frame) -> String {
    let o = f.origin - Point3::ORIGIN;
    format!(
        "pose(at: {}, z: {}, x: {})",
        tuple(o),
        tuple(f.z().get()),
        tuple(f.x().get())
    )
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// A name the document can bind: the product's or use's, with anything else as `_`, never a
/// keyword, never one taken already in this document.
fn binding(n: &str, taken: &mut BTreeSet<String>) -> String {
    let mut b: String = n
        .chars()
        .take(48)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    if b.is_empty() || b.starts_with(|c: char| c.is_ascii_digit()) {
        b.insert(0, '_');
    }
    if forge_lang::syntax::parse(&format!("{b} = 1\n")).is_err() {
        b.push_str("_p");
    }
    let mut out = b.clone();
    let mut k = 2;
    while !taken.insert(out.clone()) {
        out = format!("{b}_{k}");
        k += 1;
    }
    out
}
