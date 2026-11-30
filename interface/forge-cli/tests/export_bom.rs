//! `forgecad export F bom [csv|xlsx] [top|flat]`: an assembly's bill of materials written as
//! CSV or as a workbook, with its document's `bom(..)` columns; a part is refused.
#![cfg(not(target_os = "wasi"))]

use std::process::Command;

fn forgecad(dir: &std::path::Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_forgecad"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text)
}

#[test]
fn an_assemblys_bom_is_written_as_csv_and_xlsx() {
    let d = forge_dirs::temp_dir().join(format!("forgecad-export-bom-{}", forge_dirs::process_id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(
        d.join("pin.fg"),
        "properties(part_number: \"PN-5\", description: \"Pin, 8 mm\")\nsketch s(on: xy) {\n  c = circle((0, 0), 4)\n}\npin = extrude(s.c, 20)\n",
    )
    .unwrap();
    std::fs::write(
        d.join("top.fg"),
        "a = part(\"pin.fg\", ground: true)\nb = part(\"pin.fg\", at: (20, 0, 0), ground: true)\nbill = bom(columns: [\"qty\", \"part_number\", \"description\"])\n",
    )
    .unwrap();
    let (ok, text) = forgecad(&d, &["export", "top.fg", "bom"]);
    assert!(ok, "{text}");
    let csv = std::fs::read_to_string(d.join("top-bom.csv")).unwrap();
    assert_eq!(csv, "Qty,Part Number,Description\r\n2,PN-5,\"Pin, 8 mm\"\r\n");
    let (ok, text) = forgecad(&d, &["export", "top.fg", "bom", "xlsx", "-o", "b.xlsx"]);
    assert!(ok, "{text}");
    let x = std::fs::read(d.join("b.xlsx")).unwrap();
    assert_eq!(&x[..2], b"PK");
    let (ok, text) = forgecad(&d, &["export", "pin.fg", "bom"]);
    assert!(
        !ok && text.contains("a bill of materials is an assembly's"),
        "{text}"
    );
}
