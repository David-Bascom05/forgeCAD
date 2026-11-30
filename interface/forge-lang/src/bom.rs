//! An assembly's bill of materials as a table: the columns and level a document asks for
//! (`bom(columns: [..], level: "top" | "flat")`), its rows from the solved assembly, and the two
//! files it is exported as, CSV and XLSX. The XLSX is a minimal SpreadsheetML workbook written here
//! and zipped by `forge_mesh::zip`: no crate.

use crate::asm::AsmOut;
use crate::props::{FIELDS, Props};
use crate::syntax::Span;

/// The column words besides the iProperties' (`props::FIELDS`) and `custom.NAME`.
pub const WORDS: &[&str] = &["item", "qty", "file", "material", "mass"];

/// The levels: the top document's own lines (a subassembly one line), or every part multiplied
/// out through subassemblies.
pub const LEVELS: &[&str] = &["top", "flat"];

/// The columns a BOM has when its document names none.
pub const DEFAULT: &[&str] = &[
    "item",
    "qty",
    "part_number",
    "description",
    "material",
    "mass",
    "file",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Column {
    Item,
    Qty,
    File,
    Material,
    /// One part's mass, kg.
    Mass,
    /// An iProperty by its key in `props::FIELDS`.
    Field(&'static str),
    /// A custom property by its name.
    Custom(String),
}

impl Column {
    /// The column a word names, or None.
    pub fn of(word: &str) -> Option<Column> {
        Some(match word {
            "item" => Column::Item,
            "qty" => Column::Qty,
            "file" => Column::File,
            "material" => Column::Material,
            "mass" => Column::Mass,
            w => match w.strip_prefix("custom.") {
                Some(n) if !n.is_empty() => Column::Custom(n.to_string()),
                _ => Column::Field(FIELDS.iter().find(|f| f.0 == w)?.0),
            },
        })
    }

    /// The word a document writes for it.
    pub fn word(&self) -> String {
        match self {
            Column::Item => "item".into(),
            Column::Qty => "qty".into(),
            Column::File => "file".into(),
            Column::Material => "material".into(),
            Column::Mass => "mass".into(),
            Column::Field(k) => (*k).into(),
            Column::Custom(n) => format!("custom.{n}"),
        }
    }

    /// Its heading in a table and a file.
    pub fn heading(&self) -> String {
        match self {
            Column::Item => "Item".into(),
            Column::Qty => "Qty".into(),
            Column::File => "File".into(),
            Column::Material => "Material".into(),
            Column::Mass => "Mass (kg)".into(),
            Column::Field(k) => FIELDS.iter().find(|f| f.0 == *k).map_or(*k, |f| f.1).into(),
            Column::Custom(n) => n.clone(),
        }
    }

    /// Every word a column can be named by, for a refusal's list and the app's picker.
    pub fn words() -> Vec<String> {
        WORDS
            .iter()
            .map(|w| w.to_string())
            .chain(FIELDS.iter().map(|f| f.0.to_string()))
            .collect()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    #[default]
    Flat,
    Top,
}

impl Level {
    pub fn word(self) -> &'static str {
        match self {
            Level::Flat => "flat",
            Level::Top => "top",
        }
    }
}

/// What a document's `bom(..)` asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spec {
    pub columns: Vec<Column>,
    pub level: Level,
    /// The statement, if the document has one.
    pub span: Option<Span>,
    /// The name it is bound to (`bill = bom(..)`), what an edit of it is by.
    pub id: Option<String>,
}

impl Default for Spec {
    fn default() -> Spec {
        Spec {
            columns: DEFAULT.iter().filter_map(|w| Column::of(w)).collect(),
            level: Level::Flat,
            span: None,
            id: None,
        }
    }
}

impl Spec {
    /// The statement that asks for it, as the app writes it.
    pub fn text(&self) -> String {
        let cols: Vec<String> = self.columns.iter().map(|c| format!("\"{}\"", c.word())).collect();
        format!(
            "bom(columns: [{}], level: \"{}\")",
            cols.join(", "),
            self.level.word()
        )
    }
}

/// One line of a BOM before its columns are picked.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub file: String,
    pub qty: usize,
    pub props: Props,
    pub material: Option<String>,
    pub mass: Option<f64>,
    /// A subassembly's line (level top).
    pub sub: bool,
}

/// The lines at a level: flat is `AsmOut::bom` as it is; top counts each top-level occurrence,
/// a subassembly once, a part by its BOM key.
pub fn lines(out: &AsmOut, level: Level) -> Vec<Line> {
    let part = |file: &str, qty: usize| {
        let sum = out.part_docs.get(file);
        Line {
            file: file.to_string(),
            qty,
            props: sum.map(|s| s.props.clone()).unwrap_or_default(),
            material: sum.and_then(|s| s.solids.iter().find_map(|x| x.1.as_ref().map(|m| m.name.clone()))),
            mass: sum.and_then(|s| s.physical().ok()).and_then(|p| p.mass),
            sub: false,
        }
    };
    match level {
        Level::Flat => out.bom.iter().map(|(f, n)| part(f, *n)).collect(),
        Level::Top => {
            let subs: std::collections::BTreeMap<&str, &str> = out
                .insts
                .iter()
                .filter(|i| i.sub && !i.path.contains('.'))
                .map(|i| (i.path.as_str(), i.file.as_str()))
                .collect();
            let mut keys: Vec<(String, bool)> = vec![];
            let mut counts: std::collections::BTreeMap<(String, bool), usize> = Default::default();
            let mut seen_sub = std::collections::BTreeSet::new();
            for (k, (path, file, _)) in out.occurrences.iter().enumerate() {
                if out.occ_body.get(k).is_some_and(|b| b.1) {
                    continue;
                }
                let top = path.split('.').next().unwrap_or(path);
                let key = match subs.get(top) {
                    Some(f) if path.contains('.') => {
                        if !seen_sub.insert(top.to_string()) {
                            continue;
                        }
                        (f.to_string(), true)
                    }
                    _ => (crate::asm::bom_key(file), false),
                };
                if !counts.contains_key(&key) {
                    keys.push(key.clone());
                }
                *counts.entry(key).or_default() += 1;
            }
            keys.sort();
            keys.into_iter()
                .map(|k| {
                    let n = counts[&k];
                    if k.1 {
                        Line {
                            file: k.0,
                            qty: n,
                            props: Props::default(),
                            material: None,
                            mass: None,
                            sub: true,
                        }
                    } else {
                        part(&k.0, n)
                    }
                })
                .collect()
        }
    }
}

/// A BOM as its columns show it: headings, then a row of cells per line.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub headings: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Text(String),
    Num(f64),
    Empty,
}

impl Cell {
    pub fn text(&self) -> String {
        match self {
            Cell::Text(s) => s.clone(),
            Cell::Num(v) => crate::units::trim(*v),
            Cell::Empty => String::new(),
        }
    }
}

pub fn table(out: &AsmOut, spec: &Spec) -> Table {
    table_of(&lines(out, spec.level), spec)
}

/// The table of lines already counted at `spec`'s level.
pub fn table_of(lines: &[Line], spec: &Spec) -> Table {
    let rows = lines
        .iter()
        .enumerate()
        .map(|(i, l)| spec.columns.iter().map(|c| cell(c, i, l)).collect())
        .collect();
    Table {
        headings: spec.columns.iter().map(Column::heading).collect(),
        rows,
    }
}

/// A line's cell in a column; `i` its place in the list (the item number less one).
pub fn cell(c: &Column, i: usize, l: &Line) -> Cell {
    match c {
        Column::Item => Cell::Num((i + 1) as f64),
        Column::Qty => Cell::Num(l.qty as f64),
        Column::File => Cell::Text(l.file.clone()),
        Column::Material => l.material.clone().map_or(Cell::Empty, Cell::Text),
        Column::Mass => l.mass.map_or(Cell::Empty, |m| Cell::Num(round(m, 4))),
        Column::Field(k) => l.props.get(k).map_or(Cell::Empty, |v| Cell::Text(v.into())),
        Column::Custom(n) => l
            .props
            .custom
            .iter()
            .find(|c| &c.0 == n)
            .map_or(Cell::Empty, |c| Cell::Text(c.1.clone())),
    }
}

fn round(v: f64, places: u32) -> f64 {
    let k = 10u32.pow(places) as f64;
    (v * k).round() / k
}

/// The table as CSV (RFC 4180: a field with a comma, quote or line break is quoted, quotes
/// doubled; lines end CRLF).
pub fn csv(t: &Table) -> String {
    let field = |s: &str| {
        if s.contains([',', '"', '\n', '\r']) {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s.to_string()
        }
    };
    let mut out = String::new();
    let line = |out: &mut String, cells: Vec<String>| {
        out.push_str(&cells.iter().map(|c| field(c)).collect::<Vec<_>>().join(","));
        out.push_str("\r\n");
    };
    line(&mut out, t.headings.clone());
    for r in &t.rows {
        line(&mut out, r.iter().map(Cell::text).collect());
    }
    out
}

fn xml(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            // XML 1.0 has no other control characters
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => o.push(c),
        }
    }
    o
}

/// A column's letters (0 → A, 26 → AA).
fn col(mut k: usize) -> String {
    let mut s = Vec::new();
    loop {
        s.push(b'A' + (k % 26) as u8);
        if k < 26 {
            break;
        }
        k = k / 26 - 1;
    }
    s.reverse();
    String::from_utf8(s).unwrap_or_default()
}

/// The table as an XLSX workbook of one sheet named `sheet`: the headings bold on a frozen first
/// row, numbers as numbers, text inline (no shared-strings part).
pub fn xlsx(t: &Table, sheet: &str) -> Vec<u8> {
    const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
    let types = format!(
        "{HEAD}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>\
<Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>\
<Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>\
</Types>"
    );
    let rels = format!(
        "{HEAD}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/>\
</Relationships>"
    );
    // a sheet's name: at most 31 characters, none of []:*?/\
    let name: String = sheet
        .chars()
        .filter(|c| !matches!(c, '[' | ']' | ':' | '*' | '?' | '/' | '\\'))
        .take(31)
        .collect();
    let name = if name.trim().is_empty() {
        "BOM".to_string()
    } else {
        name
    };
    let book = format!(
        "{HEAD}<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" \
xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
<sheets><sheet name=\"{}\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>",
        xml(&name)
    );
    let book_rels = format!(
        "{HEAD}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet1.xml\"/>\
<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>\
</Relationships>"
    );
    let styles = format!(
        "{HEAD}<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">\
<fonts count=\"2\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font><font><b/><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts>\
<fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill></fills>\
<borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders>\
<cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs>\
<cellXfs count=\"2\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/>\
<xf numFmtId=\"0\" fontId=\"1\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyFont=\"1\"/></cellXfs>\
</styleSheet>"
    );
    let mut rows = String::new();
    let mut row = |r: usize, cells: Vec<Cell>, style: u8| {
        rows.push_str(&format!("<row r=\"{r}\">"));
        for (k, c) in cells.iter().enumerate() {
            let at = format!("{}{r}", col(k));
            let s = if style > 0 {
                format!(" s=\"{style}\"")
            } else {
                String::new()
            };
            match c {
                Cell::Empty => {}
                Cell::Num(v) => {
                    rows.push_str(&format!("<c r=\"{at}\"{s}><v>{}</v></c>", crate::units::trim(*v)))
                }
                Cell::Text(t) => rows.push_str(&format!(
                    "<c r=\"{at}\"{s} t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                    xml(t)
                )),
            }
        }
        rows.push_str("</row>");
    };
    row(1, t.headings.iter().cloned().map(Cell::Text).collect(), 1);
    for (i, r) in t.rows.iter().enumerate() {
        row(i + 2, r.clone(), 0);
    }
    let sheet1 = format!(
        "{HEAD}<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">\
<sheetViews><sheetView workbookViewId=\"0\"><pane ySplit=\"1\" topLeftCell=\"A2\" activePane=\"bottomLeft\" state=\"frozen\"/></sheetView></sheetViews>\
<sheetData>{rows}</sheetData></worksheet>"
    );
    forge_mesh::zip::write(&[
        ("[Content_Types].xml", types.as_bytes()),
        ("_rels/.rels", rels.as_bytes()),
        ("xl/workbook.xml", book.as_bytes()),
        ("xl/_rels/workbook.xml.rels", book_rels.as_bytes()),
        ("xl/styles.xml", styles.as_bytes()),
        ("xl/worksheets/sheet1.xml", sheet1.as_bytes()),
    ])
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t() -> Table {
        Table {
            headings: vec!["Item".into(), "Qty".into(), "Description".into()],
            rows: vec![
                vec![
                    Cell::Num(1.0),
                    Cell::Num(4.0),
                    Cell::Text("bolt, M5 \"long\"".into()),
                ],
                vec![Cell::Num(2.0), Cell::Num(1.0), Cell::Empty],
            ],
        }
    }

    #[test]
    fn csv_quotes_what_it_must() {
        assert_eq!(
            csv(&t()),
            "Item,Qty,Description\r\n1,4,\"bolt, M5 \"\"long\"\"\"\r\n2,1,\r\n"
        );
    }

    #[test]
    fn columns_are_lettered_as_a_spreadsheet_does() {
        assert_eq!(col(0), "A");
        assert_eq!(col(25), "Z");
        assert_eq!(col(26), "AA");
        assert_eq!(col(27), "AB");
        assert_eq!(col(701), "ZZ");
        assert_eq!(col(702), "AAA");
    }

    #[test]
    fn an_xlsx_is_a_zip_of_its_parts_with_the_cells_in_it() {
        let z = xlsx(&t(), "Bracket <A>");
        let files = forge_mesh::zip::read(&z, 1 << 20).unwrap();
        let names: Vec<&str> = files.iter().map(|f| f.0.as_str()).collect();
        assert!(names.contains(&"[Content_Types].xml"));
        assert!(names.contains(&"xl/worksheets/sheet1.xml"));
        let sheet = &files
            .iter()
            .find(|f| f.0 == "xl/worksheets/sheet1.xml")
            .unwrap()
            .1;
        let sheet = std::str::from_utf8(sheet).unwrap();
        assert!(sheet.contains("<c r=\"B2\"><v>4</v></c>"), "{sheet}");
        assert!(sheet.contains("bolt, M5 &quot;long&quot;"), "{sheet}");
        let book = &files.iter().find(|f| f.0 == "xl/workbook.xml").unwrap().1;
        assert!(
            std::str::from_utf8(book)
                .unwrap()
                .contains("name=\"Bracket &lt;A&gt;\"")
        );
    }

    #[test]
    fn a_column_word_round_trips() {
        for w in Column::words()
            .iter()
            .map(String::as_str)
            .chain(["custom.finish"])
        {
            assert_eq!(Column::of(w).unwrap().word(), w);
        }
        assert_eq!(Column::of("colour"), None);
        assert_eq!(Column::of("custom."), None);
    }
}
