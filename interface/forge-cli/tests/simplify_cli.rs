//! Simplify creates a new exact model and refreshes it through the saved recipe.
#![cfg(not(target_os = "wasi"))]
use forge_agent::json::Json;
use std::{fs, path::Path, process::Command};

const PLATE: &str = r#"
shared w = 40
shared h = 30
shared t = 6
shared r = 1
shared big = 3
shared x = 10
sketch plan(on: xy) {
  outline = rect(center: (0, 0), size: (w, h))
  small = circle((-x, 0), r)
  large = circle((x, 0), big)
}
plate = extrude(plan, t)
"#;

fn run(dir: &Path, args: &[&str]) -> (bool, Json) {
    let out = Command::new(env!("CARGO_BIN_EXE_forgecad"))
        .current_dir(dir)
        .args(args)
        .arg("--json")
        .output()
        .unwrap();
    let out_text = String::from_utf8_lossy(&out.stdout);
    let json = Json::parse(out_text.trim()).unwrap_or_else(|e| {
        panic!(
            "{args:?}: {e}: {out_text} {}",
            String::from_utf8_lossy(&out.stderr)
        )
    });
    (out.status.success(), json)
}

fn ok(dir: &Path, args: &[&str]) -> Json {
    let (success, json) = run(dir, args);
    assert!(success, "{args:?}: {json}");
    json
}

fn scratch(name: &str) -> std::path::PathBuf {
    let d = forge_dirs::temp_dir().join(format!("forgecad-simplify-{name}-{}", forge_dirs::process_id()));
    fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn linked_step_plate_refresh_is_repeatable_and_failures_keep_the_last_snapshot() {
    let d = scratch("step");
    fs::write(d.join("source.fg"), PLATE).unwrap();
    ok(&d, &["export", "source.fg", "-o", "source.step"]);
    let preview = ok(&d, &["simplify", "preview", "source.step", "--holes", "2"]);
    let Some(Json::Arr(changes)) = preview.get("changes") else {
        panic!("{preview}")
    };
    assert!(
        changes
            .iter()
            .any(|c| c.get("action").and_then(Json::str) == Some("fill bore")),
        "{preview}"
    );
    assert!(
        changes
            .iter()
            .any(|c| c.get("action").and_then(Json::str) == Some("keep bore")),
        "{preview}"
    );
    ok(
        &d,
        &[
            "simplify",
            "create",
            "source.step",
            "--holes",
            "2",
            "-o",
            "derived.fg",
        ],
    );
    ok(&d, &["build", "derived.fg"]);
    let first = fs::read_to_string(d.join("derived.fg")).unwrap();
    let snapshot = first.lines().nth(1).unwrap().split('"').nth(1).unwrap();
    let bytes = fs::read(d.join(snapshot)).unwrap();
    let solid = forge_step::import(&bytes, &forge_step::Limits::default()).unwrap();
    let volume = forge_topo::mass::mass(&solid.solids[0].body).unwrap().volume;
    let expected = (40.0 * 30.0 - 9.0 * forge_math::dmath::PI) * 6.0;
    assert!((volume - expected).abs() < 1e-5, "{volume} != {expected}");
    ok(&d, &["simplify", "refresh", "derived.fg"]);
    assert_eq!(first, fs::read_to_string(d.join("derived.fg")).unwrap());

    fs::write(d.join("source.fg"), PLATE.replace("shared t = 6", "shared t = 8")).unwrap();
    ok(&d, &["export", "source.fg", "-o", "revision.step"]);
    fs::copy(d.join("revision.step"), d.join("source.step")).unwrap();
    ok(&d, &["simplify", "pause", "derived.fg"]);
    assert!(!run(&d, &["simplify", "refresh", "derived.fg"]).0);
    ok(&d, &["simplify", "resume", "derived.fg"]);
    ok(&d, &["simplify", "refresh", "derived.fg"]);
    let revised = fs::read_to_string(d.join("derived.fg")).unwrap();
    assert_ne!(first, revised);
    assert_ne!(first.lines().nth(1), revised.lines().nth(1));
    fs::write(d.join("source.step"), "invalid STEP").unwrap();
    assert!(!run(&d, &["simplify", "refresh", "derived.fg"]).0);
    assert_eq!(revised, fs::read_to_string(d.join("derived.fg")).unwrap());
    ok(&d, &["build", "derived.fg"]);
    ok(&d, &["simplify", "detach", "derived.fg"]);
    assert!(!run(&d, &["simplify", "refresh", "derived.fg"]).0);
    ok(&d, &["build", "derived.fg"]);
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn source_rules_can_preserve_a_bore_or_create_a_solid_envelope() {
    let d = scratch("native");
    fs::write(d.join("source.fg"), PLATE).unwrap();
    let preview = ok(&d, &["simplify", "preview", "source.fg", "--holes", "2"]);
    let Some(Json::Arr(changes)) = preview.get("changes") else {
        panic!("{preview}")
    };
    let bore = changes
        .iter()
        .find(|c| c.get("action").and_then(Json::str) == Some("fill bore"))
        .unwrap();
    let Some(Json::Arr(faces)) = bore.get("faces") else {
        panic!("{bore}")
    };
    let keep = format!("part={}", faces[0].str().unwrap());
    let kept = ok(
        &d,
        &[
            "simplify",
            "preview",
            "source.fg",
            "--holes",
            "2",
            "--keep-face",
            &keep,
        ],
    );
    let Some(Json::Arr(changes)) = kept.get("changes") else {
        panic!("{kept}")
    };
    assert!(
        !changes
            .iter()
            .any(|c| c.get("action").and_then(Json::str) == Some("fill bore"))
    );
    let result = ok(
        &d,
        &[
            "simplify",
            "create",
            "source.fg",
            "--envelope",
            "part",
            "-o",
            "box.fg",
        ],
    );
    assert_eq!(result.get("faces").and_then(Json::num), Some(6.0));
    ok(&d, &["build", "box.fg"]);
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn native_assembly_refresh_watches_part_files_and_keeps_occurrence_placement() {
    let d = scratch("assembly");
    fs::write(d.join("source.fg"), PLATE).unwrap();
    fs::write(
        d.join("assembly.fg"),
        r#"
assembly
shared separation = 70
a = part("source.fg", ground: true)
b = part("source.fg", ground: true, at: pose(at: (separation, 0, 0)))
"#,
    )
    .unwrap();
    let preview = ok(
        &d,
        &[
            "simplify",
            "create",
            "assembly.fg",
            "--exclude",
            "a",
            "--envelope",
            "b",
            "-o",
            "clearance.fg",
        ],
    );
    assert_eq!(preview.get("faces").and_then(Json::num), Some(6.0));
    let before = fs::read_to_string(d.join("clearance.fg")).unwrap();
    ok(&d, &["build", "clearance.fg"]);
    fs::write(
        d.join("source.fg"),
        PLATE.replace("shared w = 40", "shared w = 46"),
    )
    .unwrap();
    ok(&d, &["simplify", "refresh", "clearance.fg"]);
    let after = fs::read_to_string(d.join("clearance.fg")).unwrap();
    assert_ne!(before.lines().nth(1), after.lines().nth(1));
    ok(&d, &["build", "clearance.fg"]);
    let file = after.lines().nth(1).unwrap().split('"').nth(1).unwrap();
    let bytes = fs::read(d.join(file)).unwrap();
    let read = forge_step::import(&bytes, &forge_step::Limits::default()).unwrap();
    let bounds = forge_topo::extent::exact_box(&read.solids[0].body);
    assert!((bounds.x.lo - 47.0).abs() < 1e-6, "{bounds:?}");
    assert!((bounds.x.hi - 93.0).abs() < 1e-6, "{bounds:?}");
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn repeated_step_product_paths_allow_selecting_each_solid_independently() {
    let d = scratch("repeated-step-product");
    fs::write(d.join("source.fg"), PLATE).unwrap();
    fs::write(
        d.join("assembly.fg"),
        r#"
assembly
shared separation = 70
a = part("source.fg", ground: true)
b = part("source.fg", ground: true, at: pose(at: (separation, 0, 0)))
"#,
    )
    .unwrap();
    ok(&d, &["simplify", "create", "assembly.fg", "-o", "combined.fg"]);
    ok(&d, &["export", "combined.fg", "-o", "repeated.step"]);
    let bytes = fs::read(d.join("repeated.step")).unwrap();
    let imported = forge_step::import(&bytes, &forge_step::Limits::default()).unwrap();
    assert_eq!(imported.occurrences.len(), 2);
    assert_eq!(imported.occurrences[0].path, imported.occurrences[1].path);
    let preview = ok(&d, &["simplify", "preview", "repeated.step"]);
    let Some(Json::Arr(changes)) = preview.get("changes") else {
        panic!("{preview}");
    };
    assert_eq!(changes.len(), 2);
    let first = changes[0].get("part").and_then(Json::str).unwrap();
    let second = changes[1].get("part").and_then(Json::str).unwrap();
    assert_ne!(first, second);
    let result = ok(
        &d,
        &[
            "simplify",
            "create",
            "repeated.step",
            "--exclude",
            first,
            "-o",
            "derived.fg",
        ],
    );
    assert_eq!(result.get("faces").and_then(Json::num), Some(8.0));
    let derived = ok(&d, &["build", "derived.fg"]);
    assert_eq!(
        derived.get("part").unwrap().get("bodies").and_then(Json::num),
        Some(1.0)
    );
    // Drop only the first use's placement; another use of the same part still resolves.
    let assembly = fs::read_to_string(d.join("assembly.fg")).unwrap();
    let options = forge_lang::Options {
        dir: Some(d.clone()),
        step: Some("uses".into()),
        ..Default::default()
    };
    let assembly_run = forge_lang::run(&assembly, options, Default::default()).0;
    let files = forge_lang::export::step(&assembly_run, "uses").unwrap();
    fs::write(d.join("uses.step"), &files[0].text).unwrap();
    ok(&d, &["simplify", "create", "uses.step", "-o", "linked.fg"]);
    let saved = fs::read(d.join("linked.fg")).unwrap();
    let text = fs::read_to_string(d.join("uses.step")).unwrap();
    assert_eq!(text.matches("CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(").count(), 2);
    let partial = text.replacen("CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(", "MISSING_PLACEMENT(", 1);
    let read = forge_step::import(partial.as_bytes(), &forge_step::Limits::default()).unwrap();
    assert_eq!(read.occurrences.len(), 1);
    assert!(read.stats.incomplete_placements);
    fs::write(d.join("uses.step"), partial).unwrap();
    let (success, reply) = run(&d, &["simplify", "refresh", "linked.fg"]);
    assert!(
        !success && reply.to_string().contains("unresolved placements"),
        "{reply}"
    );
    assert_eq!(fs::read(d.join("linked.fg")).unwrap(), saved);
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn automatic_planar_detail_rules_fill_pockets_and_remove_bosses() {
    let d = scratch("detail");
    fs::write(
        d.join("detail.fg"),
        r#"
shared w = 40
shared h = 30
shared t = 6
shared x = 10
shared s = 3
shared d = 2
sketch plan(on: xy) {
  outline = rect(center: (0, 0), size: (w, h))
}
plate = extrude(plan, t)
sketch cuts(on: plate.end) {
  outline = rect(center: (-x, 0), size: (s, s))
}
pocket = cut(cuts, d)
sketch additions(on: plate.end) {
  outline = rect(center: (x, 0), size: (s, s))
}
proud = extrude(additions, d)
"#,
    )
    .unwrap();
    let result = ok(
        &d,
        &[
            "simplify",
            "create",
            "detail.fg",
            "--pockets",
            "5",
            "--bosses",
            "5",
            "-o",
            "plain.fg",
        ],
    );
    let Some(Json::Arr(changes)) = result.get("changes") else {
        panic!("{result}")
    };
    for action in ["fill pocket", "remove boss"] {
        assert!(
            changes
                .iter()
                .any(|c| c.get("action").and_then(Json::str) == Some(action)),
            "{result}"
        );
    }
    assert_eq!(result.get("faces").and_then(Json::num), Some(6.0));
    ok(&d, &["build", "plain.fg"]);
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn agent_preview_and_creation_use_the_same_rules_and_the_project_fence() {
    use std::io::Write;
    use std::process::Stdio;

    let d = scratch("mcp");
    fs::write(d.join("source.fg"), PLATE).unwrap();
    let ask = |writable: bool, action: &str, file: &str| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_forgecad"));
        cmd.current_dir(&d)
            .args(["mcp", "--root", "."])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        if writable {
            cmd.arg("--writable");
        }
        let mut child = cmd.spawn().unwrap();
        let params = Json::obj(vec![
            ("action", action.into()),
            ("file", file.into()),
            (
                "out",
                if action == "create" {
                    "new.fg".into()
                } else {
                    Json::Null
                },
            ),
            ("rules", Json::Arr(vec!["--holes".into(), "2".into()])),
        ]);
        let mut stdin = child.stdin.take().unwrap();
        writeln!(stdin, r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"simplify","arguments":{params}}}}}"#).unwrap();
        drop(stdin);
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        Json::parse(String::from_utf8(output.stdout).unwrap().trim()).unwrap()
    };

    let preview = ask(false, "preview", "source.fg");
    assert!(preview.to_string().contains("fill bore"), "{preview}");
    let readonly = ask(false, "create", "source.fg");
    assert!(readonly.to_string().contains("read-only"), "{readonly}");
    assert!(!d.join("new.fg").exists());
    let outside = ask(true, "preview", env!("CARGO_MANIFEST_DIR"));
    assert!(
        outside.to_string().contains("under the project root"),
        "{outside}"
    );
    let create = ask(true, "create", "source.fg");
    assert!(d.join("new.fg").is_file(), "{create}");
    ok(&d, &["build", "new.fg"]);
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn changed_imported_face_picks_require_review_even_through_a_native_wrapper() {
    let d = scratch("review");
    fs::write(d.join("source.fg"), PLATE).unwrap();
    ok(&d, &["export", "source.fg", "-o", "source.step"]);
    fs::write(d.join("wrapped.fg"), "plate = import(\"source.step\")\n").unwrap();
    let preview = ok(&d, &["simplify", "preview", "wrapped.fg", "--faces"]);
    let Some(Json::Arr(faces)) = preview.get("source_faces") else {
        panic!("{preview}");
    };
    let name = faces[0].get("face").and_then(Json::str).unwrap();
    let pick = format!("part={name}");
    ok(
        &d,
        &[
            "simplify",
            "create",
            "wrapped.fg",
            "--keep-face",
            &pick,
            "-o",
            "linked.fg",
        ],
    );
    let before = fs::read_to_string(d.join("linked.fg")).unwrap();
    fs::write(d.join("source.fg"), PLATE.replace("shared t = 6", "shared t = 8")).unwrap();
    ok(&d, &["export", "source.fg", "-o", "revised.step"]);
    fs::copy(d.join("revised.step"), d.join("source.step")).unwrap();
    let (accepted, reply) = run(&d, &["simplify", "refresh", "linked.fg"]);
    assert!(!accepted && reply.to_string().contains("Review"), "{reply}");
    assert_eq!(before, fs::read_to_string(d.join("linked.fg")).unwrap());
    ok(
        &d,
        &[
            "simplify",
            "refresh",
            "linked.fg",
            "--replace-rules",
            "--holes",
            "2",
        ],
    );
    ok(&d, &["build", "linked.fg"]);
    fs::remove_dir_all(d).unwrap();
}

/// The plate with its top edges rounded and the small bore's rim rounded too.
const ROUNDED: &str = r#"
param round.r = 2
round = fillet(edges(of: plate.end, crease: "convex", shape: "line"), r)
param rim.r = 0.5
rim = fillet(edges(of: plate.end, crease: "convex", shape: "circle", r: 1), r)
"#;

fn actions(j: &Json) -> Vec<(String, f64)> {
    let Some(Json::Arr(changes)) = j.get("changes") else {
        panic!("{j}")
    };
    changes
        .iter()
        .filter_map(|c| {
            let a = c.get("action").and_then(Json::str)?;
            (a != "include").then(|| (a.to_string(), c.get("size_mm").and_then(Json::num).unwrap_or(0.0)))
        })
        .collect()
}

#[test]
fn fillets_up_to_a_radius_are_removed_before_holes() {
    let d = scratch("fillets");
    fs::write(d.join("source.fg"), format!("{PLATE}{ROUNDED}")).unwrap();
    fs::write(d.join("sharp.fg"), PLATE).unwrap();
    // the rim only; the larger rounds stay
    let small = ok(&d, &["simplify", "preview", "source.fg", "--fillets", "1"]);
    let acts = actions(&small);
    assert!(acts.contains(&("remove fillet".into(), 0.5)), "{small}");
    assert!(acts.contains(&("keep fillet".into(), 2.0)), "{small}");
    // all of them, then the bore the rim was on: what never rounding and filling gives
    let all = ok(
        &d,
        &[
            "simplify",
            "create",
            "source.fg",
            "--fillets",
            "2",
            "--holes",
            "2",
            "-o",
            "plain.fg",
        ],
    );
    assert!(actions(&all).contains(&("fill bore".into(), 2.0)), "{all}");
    let plain = ok(&d, &["build", "plain.fg"]);
    let sharp = ok(
        &d,
        &[
            "simplify",
            "create",
            "sharp.fg",
            "--holes",
            "2",
            "-o",
            "sharp-filled.fg",
        ],
    );
    assert_eq!(all.get("faces"), sharp.get("faces"));
    let volume = |j: &Json| {
        j.get("part")
            .and_then(|p| p.get("volume"))
            .and_then(Json::num)
            .unwrap()
    };
    assert_eq!(volume(&plain), volume(&ok(&d, &["build", "sharp-filled.fg"])));
    // the rule is saved and replays; a document without it reads back unchanged
    let text = fs::read_to_string(d.join("plain.fg")).unwrap();
    assert!(text.contains(r#""fillet_radius":"2""#), "{text}");
    ok(&d, &["simplify", "refresh", "plain.fg"]);
    assert_eq!(text, fs::read_to_string(d.join("plain.fg")).unwrap());
    assert!(
        !fs::read_to_string(d.join("sharp-filled.fg"))
            .unwrap()
            .contains("fillet_radius")
    );
    ok(&d, &["simplify", "refresh", "sharp-filled.fg"]);
    // read back from STEP, with the gaps a file carries, the rounds still come off
    ok(&d, &["export", "source.fg", "-o", "rounded.step"]);
    let read = ok(
        &d,
        &[
            "simplify",
            "create",
            "rounded.step",
            "--fillets",
            "2",
            "-o",
            "read.fg",
        ],
    );
    assert!(
        !actions(&read).iter().any(|(a, _)| a != "remove fillet"),
        "{read}"
    );
    let sharp = ok(&d, &["simplify", "create", "sharp.fg", "-o", "sharp-copy.fg"]);
    assert_eq!(read.get("faces"), sharp.get("faces"));
    let (a, b) = (
        volume(&ok(&d, &["build", "read.fg"])),
        volume(&ok(&d, &["build", "sharp-copy.fg"])),
    );
    assert!((a - b).abs() <= 1e-6 * b, "{a} {b}");
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn chamfers_up_to_a_size_are_removed() {
    let d = scratch("chamfers");
    let cut =
        format!("{PLATE}param edge.size = 1\nedge = chamfer(edges(of: plate.end, shape: \"line\"), size)\n");
    fs::write(d.join("source.fg"), cut).unwrap();
    fs::write(d.join("sharp.fg"), PLATE).unwrap();
    assert!(
        actions(&ok(
            &d,
            &["simplify", "preview", "source.fg", "--chamfers", "0.5"]
        ))
        .is_empty()
    );
    let made = ok(
        &d,
        &[
            "simplify",
            "create",
            "source.fg",
            "--chamfers",
            "1",
            "-o",
            "plain.fg",
        ],
    );
    assert_eq!(
        actions(&made),
        vec![("remove chamfer".to_string(), 1.0)],
        "{made}"
    );
    let sharp = ok(&d, &["simplify", "create", "sharp.fg", "-o", "copy.fg"]);
    assert_eq!(made.get("faces"), sharp.get("faces"));
    let volume = |j: &Json| {
        j.get("part")
            .and_then(|p| p.get("volume"))
            .and_then(Json::num)
            .unwrap()
    };
    assert_eq!(
        volume(&ok(&d, &["build", "plain.fg"])),
        volume(&ok(&d, &["build", "copy.fg"]))
    );
    let text = fs::read_to_string(d.join("plain.fg")).unwrap();
    assert!(
        text.contains(r#""chamfer_size":"1""#) && !text.contains("fillet_radius"),
        "{text}"
    );
    ok(&d, &["simplify", "refresh", "plain.fg"]);
    assert_eq!(text, fs::read_to_string(d.join("plain.fg")).unwrap());
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn hole_kinds_are_filled_by_their_own_rules() {
    let d = scratch("hole-kinds");
    let holes = format!(
        "{PLATE}sketch pts(on: plate.end) {{\n  a = pt(0, 10)\n  b = pt(0, -10)\n}}\nblind = hole(at: pts.a, d: 3, depth: 4)\ncb = hole(at: pts.b, d: 3, depth: thru, cbore: (6, 2))\n"
    );
    fs::write(d.join("source.fg"), holes).unwrap();
    fs::write(d.join("sharp.fg"), PLATE).unwrap();
    let blind = ok(&d, &["simplify", "preview", "source.fg", "--blind-holes", "3"]);
    assert_eq!(
        actions(&blind),
        vec![("fill blind hole".to_string(), 3.0)],
        "{blind}"
    );
    // the counterbore goes by its largest diameter
    assert!(
        actions(&ok(
            &d,
            &["simplify", "preview", "source.fg", "--counterbores", "5"]
        ))
        .is_empty()
    );
    let all = ok(
        &d,
        &[
            "simplify",
            "create",
            "source.fg",
            "--blind-holes",
            "3",
            "--counterbores",
            "6",
            "-o",
            "plain.fg",
        ],
    );
    let sharp = ok(&d, &["simplify", "create", "sharp.fg", "-o", "copy.fg"]);
    assert_eq!(all.get("faces"), sharp.get("faces"));
    let volume = |j: &Json| {
        j.get("part")
            .and_then(|p| p.get("volume"))
            .and_then(Json::num)
            .unwrap()
    };
    assert_eq!(
        volume(&ok(&d, &["build", "plain.fg"])),
        volume(&ok(&d, &["build", "copy.fg"]))
    );
    let text = fs::read_to_string(d.join("plain.fg")).unwrap();
    assert!(text.contains(r#""blind_hole_diameter":"3""#) && text.contains(r#""counterbore_diameter":"6""#));
    ok(&d, &["simplify", "refresh", "plain.fg"]);
    assert_eq!(text, fs::read_to_string(d.join("plain.fg")).unwrap());
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn curved_pockets_and_text_have_their_own_rules() {
    let d = scratch("curved");
    let shaped = format!(
        "{PLATE}sketch top(on: plate.end) {{\n  ob = hull(disc((-5, 8), 2), disc((5, 8), 2))\n  label = text(\"OS\", at: (-6, -12), size: 5, font: \"Open Sans\")\n}}\npocket = cut(top.ob, 2)\nengraved = cut(top.label, 0.5)\n"
    );
    fs::write(d.join("source.fg"), shaped).unwrap();
    // the flat rules do not reach curved details
    assert!(actions(&ok(&d, &["simplify", "preview", "source.fg", "--pockets", "100"])).is_empty());
    let pocket = ok(
        &d,
        &["simplify", "preview", "source.fg", "--curved-pockets", "20"],
    );
    let acts = actions(&pocket);
    assert!(acts.iter().any(|(a, _)| a == "fill pocket"), "{pocket}");
    let text = ok(
        &d,
        &[
            "simplify",
            "create",
            "source.fg",
            "--text",
            "10",
            "-o",
            "plain.fg",
        ],
    );
    assert_eq!(
        actions(&text).iter().filter(|(a, _)| a == "remove text").count(),
        2,
        "{text}"
    );
    let saved = fs::read_to_string(d.join("plain.fg")).unwrap();
    assert!(saved.contains(r#""text_size":"10""#), "{saved}");
    ok(&d, &["simplify", "refresh", "plain.fg"]);
    assert_eq!(saved, fs::read_to_string(d.join("plain.fg")).unwrap());
    fs::remove_dir_all(d).unwrap();
}

const HOLLOW: &str = r#"
sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (60, 30))
}
base = extrude(plan, 10)
sketch ins(on: offset(xy, 3)) {
  r = rect(corner: (10, 10), size: (20, 10))
}
core = extrude(ins, 4, new: true)
hollow = subtract(base, tools: core)
"#;

const CUBE: &str =
    "sketch plan(on: xy) {\n  outline = rect(corner: (0, 0), size: (10, 10))\n}\ncube = extrude(plan, 10)\n";
const PIP: &str =
    "sketch plan(on: xy) {\n  outline = rect(corner: (0, 0), size: (4, 4))\n}\npip = extrude(plan, 2)\n";

#[test]
fn voids_internal_parts_merge_and_cylinder_envelopes() {
    let d = scratch("assembly-rules");
    fs::write(d.join("hollow.fg"), HOLLOW).unwrap();
    fs::write(d.join("cube.fg"), CUBE).unwrap();
    fs::write(d.join("pip.fg"), PIP).unwrap();
    fs::write(
        d.join("asm.fg"),
        "a = part(\"hollow.fg\", ground: true)\nb = part(\"pip.fg\", ground: true, at: pose(at: (15, 12, 4)))\nc = part(\"cube.fg\", ground: true, at: pose(at: (100, 0, 0)))\nd = part(\"cube.fg\", ground: true, at: pose(at: (110, 0, 0)))\n",
    )
    .unwrap();
    let volume = |j: &Json| {
        j.get("part")
            .and_then(|p| p.get("volume"))
            .and_then(Json::num)
            .unwrap()
    };
    // the cavity filled: its 20 x 10 x 4 comes back
    let filled = ok(&d, &["simplify", "preview", "hollow.fg", "--fill-voids"]);
    assert!(
        actions(&filled).iter().any(|(a, _)| a == "fill voids"),
        "{filled}"
    );
    assert_eq!(filled.get("faces").and_then(Json::num), Some(6.0));
    // the pip inside the cavity is internal; the touching cubes fuse into one box
    let one = ok(
        &d,
        &[
            "simplify",
            "create",
            "asm.fg",
            "--remove-internal",
            "--merge",
            "-o",
            "one.fg",
        ],
    );
    let acts: Vec<String> = actions(&one).into_iter().map(|(a, _)| a).collect();
    assert!(
        acts.contains(&"remove internal".into()) && acts.contains(&"merge".into()),
        "{one}"
    );
    assert_eq!(one.get("faces").and_then(Json::num), Some(18.0));
    let built = ok(&d, &["build", "one.fg"]);
    assert!((volume(&built) - (17200.0 + 2000.0)).abs() < 1e-6, "{built}");
    let text = fs::read_to_string(d.join("one.fg")).unwrap();
    assert!(
        text.contains(r#""merge":true"#) && text.contains(r#""remove_internal":true"#),
        "{text}"
    );
    assert!(!text.contains("fill_voids") && !text.contains("cylinder_envelopes"));
    ok(&d, &["simplify", "refresh", "one.fg"]);
    assert_eq!(text, fs::read_to_string(d.join("one.fg")).unwrap());
    // a cube's bounding cylinder: the circle round its 10 x 10 face, grown by the mesh's bound
    let cyl = ok(
        &d,
        &[
            "simplify",
            "create",
            "cube.fg",
            "--envelope-cylinder",
            "part",
            "-o",
            "cyl.fg",
        ],
    );
    assert_eq!(cyl.get("faces").and_then(Json::num), Some(3.0));
    let r = 50f64.sqrt() + 0.01;
    let v = volume(&ok(&d, &["build", "cyl.fg"]));
    assert!((v - std::f64::consts::PI * r * r * 10.0).abs() < 0.06, "{v}");
    fs::remove_dir_all(d).unwrap();
}

/// A plate with a boss and a bore through it; the bare state has neither.
const STATES: &str = "shared state = configs(default: \"full\",
  full: {t: 4},
  bare: {t: 4, suppress: [\"boss\"]})
shared t = state.t
sketch plan(on: xy) {
  o = rect(corner: (0, 0), size: (40, 20))
}
base = extrude(plan, t)
sketch top(on: base.end) {
  c = circle((20, 10), 5)
}
boss = extrude(top.c, 6)
sketch bore(on: boss.end) {
  c = circle((20, 10), 2)
}
bore_cut = cut(bore.c, thru)
";

#[test]
fn a_model_state_is_a_source() {
    let d = scratch("states");
    fs::write(d.join("states.fg"), STATES).unwrap();
    let volume = |j: &Json| {
        j.get("part")
            .and_then(|p| p.get("volume"))
            .and_then(Json::num)
            .unwrap()
    };
    // the bare state, named after a hash or with --state: the plate alone
    let made = ok(&d, &["simplify", "create", "states.fg#bare", "-o", "bare.fg"]);
    assert_eq!(made.get("faces").and_then(Json::num), Some(6.0), "{made}");
    assert!((volume(&ok(&d, &["build", "bare.fg"])) - 3200.0).abs() < 1e-6);
    let same = ok(&d, &["simplify", "preview", "states.fg", "--state", "bare"]);
    assert_eq!(same.get("revision"), made.get("revision"));
    let full = ok(&d, &["simplify", "preview", "states.fg"]);
    assert_ne!(full.get("revision"), made.get("revision"));
    let text = fs::read_to_string(d.join("bare.fg")).unwrap();
    assert!(text.contains(r##""source":"states.fg#bare""##), "{text}");
    // refresh follows the state: the row no longer suppresses the boss
    ok(&d, &["simplify", "refresh", "bare.fg"]);
    assert_eq!(text, fs::read_to_string(d.join("bare.fg")).unwrap());
    fs::write(
        d.join("states.fg"),
        STATES.replace("suppress: [\"boss\"]", "suppress: [\"bore_cut\"]"),
    )
    .unwrap();
    ok(&d, &["simplify", "refresh", "bare.fg"]);
    let b = volume(&ok(&d, &["build", "bare.fg"]));
    // the report rounds for display
    assert!(
        (b - (3200.0 + std::f64::consts::PI * 25.0 * 6.0)).abs() < 0.06,
        "{b}"
    );
    // a state that does not exist, or one on a STEP source, is refused
    assert!(!run(&d, &["simplify", "preview", "states.fg#huge"]).0);
    ok(&d, &["export", "states.fg", "-o", "states.step"]);
    assert!(!run(&d, &["simplify", "preview", "states.step#bare"]).0);
    // the document's actions take no state
    assert!(!run(&d, &["simplify", "refresh", "bare.fg", "--state", "full"]).0);
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn an_assembly_state_hides_and_suppresses_occurrences() {
    let d = scratch("asm-states");
    fs::write(d.join("cube.fg"), CUBE).unwrap();
    fs::write(
        d.join("asm.fg"),
        "assembly\nshared view = configs(default: \"all\",\n  all: {},\n  lean: {instances: {b: \"suppressed\", c: \"hidden\"}})\na = part(\"cube.fg\", ground: true)\nb = part(\"cube.fg\", ground: true, at: pose(at: (0, 0, 50)))\nc = part(\"cube.fg\", ground: true, at: pose(at: (0, 0, 100)))\n",
    )
    .unwrap();
    let all = ok(&d, &["simplify", "preview", "asm.fg"]);
    assert_eq!(all.get("faces").and_then(Json::num), Some(18.0), "{all}");
    let lean = ok(&d, &["simplify", "preview", "asm.fg#lean"]);
    assert_eq!(lean.get("faces").and_then(Json::num), Some(6.0), "{lean}");
    let Some(Json::Arr(changes)) = lean.get("changes") else {
        panic!("{lean}")
    };
    let hidden = changes
        .iter()
        .find(|c| c.get("part").and_then(Json::str) == Some("c"))
        .unwrap();
    assert_eq!(hidden.get("action").and_then(Json::str), Some("exclude"));
    assert!(
        hidden
            .get("why")
            .and_then(Json::str)
            .unwrap()
            .contains("hidden in configuration lean")
    );
    assert!(
        !changes
            .iter()
            .any(|c| c.get("part").and_then(Json::str) == Some("b"))
    );
    fs::remove_dir_all(d).unwrap();
}
