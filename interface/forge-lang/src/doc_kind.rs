//! What kind of document a file is, from its header (research/hosted/HOME.md §3.2): one rule for
//! the app's dispatch, its tab icons, Home's listing and the file tools' where-used. A declared
//! kind is the first non-comment line, one word (`drawing`, `urdf`, `machining`, `structural`, `pcb`,
//! `footprint_library`, `schematic`, `symbol_library`, `assembly`), read without parsing the file.
//! Only an undeclared `.fg` is parsed, to tell an assembly (it places components) and sheet metal
//! (it calls `sheet`) from a part; nothing is ever evaluated.

use crate::syntax::{Expr, ExprKind, Stmt, StmtKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DocKind {
    Part,
    SheetMetal,
    Assembly,
    Drawing,
    Schematic,
    SymbolLibrary,
    Pcb,
    FootprintLibrary,
    /// A URDF setup (`urdf`, forge_lang::urdf).
    Urdf,
    Machining,
    /// A structural study (`structural`, forge-fea-lang).
    Structural,
    Dwg,
    Dxf,
    Step,
    Mesh,
    /// Not a document the app opens.
    Other,
}

impl DocKind {
    /// The word a person reads for it.
    pub fn word(self) -> &'static str {
        match self {
            DocKind::Part => "Part",
            DocKind::SheetMetal => "Sheet metal part",
            DocKind::Assembly => "Assembly",
            DocKind::Drawing => "Drawing",
            DocKind::Schematic => "Schematic",
            DocKind::SymbolLibrary => "Symbol library",
            DocKind::Pcb => "PCB",
            DocKind::FootprintLibrary => "Footprint library",
            DocKind::Urdf => "URDF setup",
            DocKind::Machining => "Machining",
            DocKind::Structural => "Structural study",
            DocKind::Dwg => "DWG drawing",
            DocKind::Dxf => "DXF drawing",
            DocKind::Step => "STEP model",
            DocKind::Mesh => "Mesh",
            DocKind::Other => "File",
        }
    }
    /// A `.fg` the app opens as Forge text (not a DWG, STEP or mesh).
    pub fn is_forge(self) -> bool {
        !matches!(
            self,
            DocKind::Dwg | DocKind::Dxf | DocKind::Step | DocKind::Mesh | DocKind::Other
        )
    }
}

/// The first non-comment line, trimmed: a declared document's one-word header.
fn first_line(src: &str) -> Option<&str> {
    src.lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
        .find(|l| !l.is_empty())
}

/// The kind a `.fg` declares in its header, if it declares one; never parses.
pub fn declared(src: &str) -> Option<DocKind> {
    Some(match first_line(src)? {
        "pcb" => DocKind::Pcb,
        "footprint_library" => DocKind::FootprintLibrary,
        "schematic" => DocKind::Schematic,
        "symbol_library" => DocKind::SymbolLibrary,
        "drawing" => DocKind::Drawing,
        crate::urdf::HEADER => DocKind::Urdf,
        "machining" => DocKind::Machining,
        "structural" => DocKind::Structural,
        "assembly" => DocKind::Assembly,
        _ => return None,
    })
}

/// A `.fg` source's kind: its header, else (parsed, not evaluated) an assembly if it places
/// components, sheet metal if it calls `sheet`, otherwise a part. A text that does not parse is a
/// part (it opens as one, with its error).
pub fn doc_kind(src: &str) -> DocKind {
    if let Some(k) = declared(src) {
        return k;
    }
    let Ok(prog) = crate::syntax::parse(src) else {
        return DocKind::Part;
    };
    if crate::asm::has_components(&prog) {
        DocKind::Assembly
    } else if calls_sheet(&prog) {
        DocKind::SheetMetal
    } else {
        DocKind::Part
    }
}

fn calls_sheet(prog: &[Stmt]) -> bool {
    prog.iter().any(|s| match &s.kind {
        StmtKind::Assign { value: e, .. } | StmtKind::Expr(e) => is_sheet_call(e),
        _ => false,
    })
}

fn is_sheet_call(e: &Expr) -> bool {
    matches!(&e.kind, ExprKind::Call(f, _) if matches!(&f.kind, ExprKind::Name(n) if n == "sheet"))
}

/// A file's kind from its name and its first bytes (`head`: enough for a header, e.g. 4 KB): a
/// `.fg` by [`doc_kind`] on what was read, anything else by its extension.
pub fn doc_kind_of(path: &str, head: &[u8]) -> DocKind {
    let ext = path
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "fg" => doc_kind(&String::from_utf8_lossy(head)),
        "dwg" => DocKind::Dwg,
        "dxf" => DocKind::Dxf,
        "step" | "stp" => DocKind::Step,
        "stl" | "3mf" | "obj" => DocKind::Mesh,
        _ => DocKind::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_are_read_not_parsed() {
        // a header with a broken body is still its kind: nothing was parsed
        assert_eq!(doc_kind("# a sheet\ndrawing\nsheet(((\n"), DocKind::Drawing);
        assert_eq!(doc_kind("  urdf  # the arm\n"), DocKind::Urdf);
        assert_eq!(doc_kind("machining\n"), DocKind::Machining);
        assert_eq!(doc_kind("structural  # the bracket\n"), DocKind::Structural);
        assert_eq!(doc_kind("pcb\n"), DocKind::Pcb);
        assert_eq!(doc_kind("symbol_library\n"), DocKind::SymbolLibrary);
        assert_eq!(doc_kind("assembly\n"), DocKind::Assembly);
        // a name that merely starts like a header is not one
        assert_eq!(doc_kind("drawing_w = 3\n"), DocKind::Part);
    }

    #[test]
    fn undeclared_documents_are_told_by_what_they_call() {
        let part = "shared w = 40\nsketch plan(on: xy) {\n  o = rect(center: (0, 0), size: (w, 30))\n}\nbase = extrude(plan, 10)\n";
        assert_eq!(doc_kind(part), DocKind::Part);
        assert_eq!(doc_kind("p = part(\"plate.fg\")\n"), DocKind::Assembly);
        assert_eq!(
            doc_kind(
                "sketch plan(on: xy) {\n  o = rect(corner: (0, 0), size: (60, 30))\n}\nbase = sheet(plan, t: 2)\n"
            ),
            DocKind::SheetMetal
        );
        assert_eq!(doc_kind("this does not parse ((("), DocKind::Part);
    }

    #[test]
    fn other_files_go_by_extension() {
        assert_eq!(doc_kind_of("a/B.DWG", b""), DocKind::Dwg);
        assert_eq!(doc_kind_of("m.step", b""), DocKind::Step);
        assert_eq!(doc_kind_of("m.3mf", b""), DocKind::Mesh);
        assert_eq!(doc_kind_of("notes.txt", b""), DocKind::Other);
        assert_eq!(doc_kind_of("d.fg", b"drawing\n"), DocKind::Drawing);
    }

    /// The header rule agrees with each kind's own check on every `.fg` in the repository.
    #[test]
    fn agrees_with_each_kinds_check_on_every_file_here() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut stack = vec![root];
        let mut seen = 0;
        while let Some(d) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                let name = e.file_name();
                let name = name.to_string_lossy();
                if p.is_dir() {
                    if !name.starts_with('.') && name != "target" && name != "node_modules" {
                        stack.push(p);
                    }
                    continue;
                }
                if !name.ends_with(".fg") {
                    continue;
                }
                let Ok(src) = std::fs::read_to_string(&p) else {
                    continue;
                };
                seen += 1;
                let k = doc_kind(&src);
                let at = p.display();
                assert_eq!(crate::pcb::is_board(&src), k == DocKind::Pcb, "{at}");
                assert_eq!(
                    crate::schematic::is_document(&src),
                    matches!(k, DocKind::Schematic | DocKind::SymbolLibrary),
                    "{at}"
                );
                // the parsing checks see a kind only when the whole text parses
                if crate::syntax::parse(&src).is_ok() {
                    assert_eq!(crate::drawing::is_drawing(&src), k == DocKind::Drawing, "{at}");
                    assert_eq!(crate::urdf::is_setup(&src), k == DocKind::Urdf, "{at}");
                }
            }
        }
        assert!(seen > 100, "only {seen} .fg files found");
    }
}
