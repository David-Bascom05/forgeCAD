//! A posted program's op paths by line (ProgramOut::path_lines, forge_post::print_mapped): each
//! from its first motion to its last, so the release gate holds a tool's contact with the
//! workholding's box only on a path's lines. clamp_bar_cam.fg (the Haas Mini Mill, Haas's 4 in
//! vise): its contour passes over the fixed jaw's box, and every such contact is on the
//! contour's lines; no tool change is on any path's.
use std::path::Path;

#[test]
fn clamp_bar_s_jaw_contacts_are_on_its_contour_s_lines_and_no_tool_change_is_on_a_path() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/machined");
    let cam = forge_cam_lang::run(
        &std::fs::read_to_string(dir.join("clamp_bar_cam.fg")).unwrap(),
        &dir,
    );
    assert!(cam.ok, "{:?}", cam.errors);
    let p = &cam.programs[0];
    let text = p.text.as_deref().unwrap();
    let lines: Vec<&str> = text.lines().collect();
    // one range per path, in the program's order, apart and within the text
    assert!(p.path_lines.len() >= p.ops.len(), "{:?}", p.path_lines);
    assert!(
        p.path_lines.windows(2).all(|w| w[0].2 < w[1].1),
        "{:?}",
        p.path_lines
    );
    assert!(
        p.path_lines
            .iter()
            .all(|&(_, a, b)| 1 <= a && a <= b && b <= lines.len())
    );
    let in_path = |l: usize| p.path_lines.iter().any(|&(_, a, b)| a <= l && l <= b);
    for (i, l) in lines.iter().enumerate() {
        if l.contains("M6") || l.contains("M06") || l.contains("G28") {
            assert!(!in_path(i + 1), "line {}: {l}", i + 1);
        }
    }
    // the contour's jaw contacts: on its own lines
    let prof = cam.ops.iter().position(|o| o.name == "prof").unwrap();
    let ranges: Vec<_> = p.path_lines.iter().filter(|r| r.0 == prof).collect();
    let run = cam.machine_run(0).unwrap();
    let fixture: Vec<&str> = run.work.iter().map(|w| w.name.as_str()).collect();
    let jaw: Vec<usize> = run
        .contacts
        .contacts
        .iter()
        .filter(|c| c.a.starts_with('T') && fixture.contains(&c.b.as_str()))
        .map(|c| c.line)
        .collect();
    assert!(!jaw.is_empty(), "the contour passes over the jaw's box");
    for l in jaw {
        assert!(
            ranges.iter().any(|&&(_, a, b)| a <= l && l <= b),
            "line {l}: {ranges:?}"
        );
    }
}

/// The same plan posted with a dialect that writes no work offset word (Heidenhain's `wcs = ""`:
/// quantize drops the record) holds exactly the contacts it holds on Haas and Fanuc: the
/// paths' lines are found through quantize's record map, not by counting records. (Heidenhain's
/// own dialect refuses this plan's machine-home retract, so the dialect here is Fanuc's with no
/// work offset word, a project's post.)
#[test]
fn clamp_bar_holds_the_same_jaw_contacts_where_the_work_offset_record_is_dropped() {
    let machined = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/machined");
    let dir = forge_dirs::temp_dir().join(format!("fg-path-lines-{}", forge_dirs::process_id()));
    std::fs::create_dir_all(dir.join("cam/posts")).unwrap();
    for f in ["clamp_bar_cam.fg", "clamp_bar.fg"] {
        std::fs::copy(machined.join(f), dir.join(f)).unwrap();
    }
    let fanuc = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../kernel/forge-post/data/fanuc.toml"),
    )
    .unwrap();
    let nowcs =
        fanuc
            .replace("wcs = \"G{n}\"", "wcs = \"\"")
            .replacen("name = \"fanuc\"", "name = \"nowcs\"", 1);
    assert_ne!(nowcs, fanuc);
    std::fs::write(dir.join("cam/posts/nowcs.toml"), nowcs).unwrap();
    let src = std::fs::read_to_string(dir.join("clamp_bar_cam.fg")).unwrap();
    assert!(src.contains("post: \"haas\""));
    let held = |post: &str| -> (usize, u8) {
        let cam = forge_cam_lang::run(&src.replace("post: \"haas\"", &format!("post: \"{post}\"")), &dir);
        let p = &cam.programs[0];
        assert!(p.text.is_some(), "{post}: {:?}", p.error);
        assert!(!p.path_lines.is_empty(), "{post}");
        let r = forge_cam_lang::release::of_milling(&cam, "clamp_bar_cam.fg".into());
        let n = r
            .not_checked
            .iter()
            .find(|n| n.contains("moves of a tool body near the workholding's boxes"))
            .and_then(|n| n.split_whitespace().nth(2)?.parse().ok())
            .unwrap_or(0);
        (n, r.exit(false))
    };
    let haas = held("haas");
    assert!(haas.0 > 0 && haas.1 == 0, "{haas:?}");
    assert_eq!(held("fanuc"), haas);
    let nowcs = held("nowcs");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(nowcs, haas);
}
