//! examples/machined/shaft_turn.fg: every op certified on the posted path, G5 in full, the
//! program written; and a turning document is told apart from a milling one.
use std::path::Path;

fn dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/machined")
}

#[test]
fn the_shaft_turns() {
    let d = dir();
    let src = std::fs::read_to_string(d.join("shaft_turn.fg")).unwrap();
    assert!(forge_turn_lang::is_turning(&src));
    let cam = forge_turn_lang::run(&src, &d);
    assert!(cam.ok, "{:?} {:?}", cam.errors, cam.ops);
    assert_eq!(cam.certification(), "full");
    assert_eq!(cam.ops.len(), 5);
    assert!(cam.ops.iter().all(|o| o.status == "built"));
    let text = cam.program_text().unwrap();
    assert_eq!(cam.report.as_ref().unwrap().stock_model, "columns");
    // and with the exact stock: the same verdicts, and the leftover (the shoulder's corner)
    let exact = forge_turn_lang::run_checked(&src, &d);
    assert!(exact.ok && exact.report.as_ref().unwrap().leftover_done);
    assert_eq!(exact.report.as_ref().unwrap().leftover.len(), 1);
    assert!(text.contains("G32") && text.contains("G96") && text.contains("T0505"));
}

#[test]
fn a_milling_document_is_not_turning() {
    let src = std::fs::read_to_string(dir().join("flange_cam.fg")).unwrap();
    assert!(!forge_turn_lang::is_turning(&src));
}

#[test]
fn a_groove_the_part_does_not_have_is_refused_and_no_program_is_written() {
    let d = dir();
    let src = std::fs::read_to_string(d.join("shaft_turn.fg"))
        .unwrap()
        .replace("(2, 0, 0), (4, 0, 0)", "(2, 0, 0), (3, 0, 0), (4, 0, 0)")
        .replace(
            "cut   = part_off(",
            "t3 = lathe_tool(\"groove-3\", t: 3)\ngr = turn_groove(op1, tool: t3, from: -20, to: -16, r: 8)\ncut   = part_off(",
        );
    let cam = forge_turn_lang::run(&src, &d);
    assert!(!cam.ok);
    assert_eq!(cam.certification(), "refused");
    assert!(cam.program_text().is_none());
    let g = cam.ops.iter().find(|o| o.name == "gr").unwrap();
    assert_eq!(g.status, "refused");
    assert!(g.refusal.as_ref().unwrap().starts_with("part"), "{:?}", g.refusal);
}

#[test]
fn a_negative_leave_is_refused() {
    let d = dir();
    let src = std::fs::read_to_string(d.join("shaft_turn.fg"))
        .unwrap()
        .replace("tool: t2, to: -55)", "tool: t2, leave: -0.1, to: -55)");
    let cam = forge_turn_lang::run(&src, &d);
    assert!(
        !cam.ok && cam.errors.iter().any(|e| e.contains("leave")),
        "{:?}",
        cam.errors
    );
}

#[test]
fn the_nut_is_bored_grooved_and_threaded_inside() {
    let d = dir();
    let src = std::fs::read_to_string(d.join("nut_turn.fg")).unwrap();
    let cam = forge_turn_lang::run(&src, &d);
    assert!(cam.ok, "{:?} {:?}", cam.errors, cam.ops);
    assert_eq!(cam.certification(), "full");
    assert_eq!(cam.ops.len(), 6);
    let text = cam.program_text().unwrap();
    // the relief groove to Ø32 and the thread's last pass at the major diameter, on the
    // imaginary tip
    assert!(
        text.contains("X32. F0.04") && text.contains("G32 X30. Z-20.5 F1.5"),
        "{text}"
    );
    // finishing the bore on through the relief groove: the boring insert's trailing edge would
    // run up through the groove's top wall
    let through = src.replace("to: -18.5", "to: -30");
    let cam = forge_turn_lang::run(&through, &d);
    assert!(!cam.ok && cam.ops.iter().any(|o| o.name == "fin" && o.status == "refused"));
}

#[test]
fn the_collar_back_chamfer_is_finished_left_hand() {
    let d = dir();
    let src = std::fs::read_to_string(d.join("collar_turn.fg")).unwrap();
    let cam = forge_turn_lang::run(&src, &d);
    assert!(cam.ok, "{:?} {:?}", cam.errors, cam.ops);
    assert_eq!(cam.certification(), "full");
    let text = cam.program_text().unwrap();
    assert!(text.contains("T0909") && text.contains("Z-15.6"), "{text}");
    // the right-hand profiling tool on down the chamfer instead: its trailing edge meets the collar
    let rh = src.replace("to: -16)\nneck", "to: -21)\nneck");
    assert_ne!(rh, src);
    let cam = forge_turn_lang::run(&rh, &d);
    assert!(!cam.ok && cam.ops.iter().any(|o| o.name == "fin" && o.status == "refused"));
}

#[test]
fn a_view_reads_the_profile_the_setup_and_the_paths() {
    let d = dir();
    let src = std::fs::read_to_string(d.join("shaft_turn.fg")).unwrap();
    let cam = forge_turn_lang::run(&src, &d);
    assert_eq!(cam.parts().len(), 1);
    let (name, s) = &cam.setups()[0];
    assert_eq!((name.as_str(), s.bar_r, s.bar_front), ("op1", 16.0, 2.0));
    assert!(!s.chuck_region().loops.is_empty());
    let names: Vec<&str> = cam.paths().iter().map(|p| p.0.as_str()).collect();
    assert_eq!(names, ["face", "rough", "fin", "thr", "cut"]);
    assert!(cam.paths().iter().all(|p| p.1 == 0 && !p.2.steps.is_empty()));
}

#[test]
fn an_unnamed_operation_is_an_error() {
    let d = dir();
    let src = std::fs::read_to_string(d.join("shaft_turn.fg"))
        .unwrap()
        .replace("thr   = turn_thread(", "turn_thread(");
    let cam = forge_turn_lang::run(&src, &d);
    assert!(!cam.ok);
    assert!(
        cam.errors
            .iter()
            .any(|e| e.contains("an operation needs a name: `name = turn_thread(..)`")),
        "{:?}",
        cam.errors
    );
}

#[test]
fn maker_and_project_tooling_reach_turning_through_the_library() {
    let d = dir();
    let src = std::fs::read_to_string(d.join("shaft_turn.fg")).unwrap();
    // the rough and face tool from the makers' records: a Korloy PCLNR2525M12 with a Sumitomo
    // CNMG120408
    let makers = src.replace(
        "lathe_tool(\"od-rough-cnmg\", t: 1)",
        "lathe_tool(holder: \"korloy-PCLNR2525-M12\", insert: \"sumitomo-CNMG120408N-GU\", t: 1)",
    );
    assert_ne!(makers, src);
    let cam = forge_turn_lang::run(&makers, &d);
    assert!(cam.ok, "{:?} {:?}", cam.errors, cam.ops);
    // a project's own insert (a shop record, not built in): unknown to `run`, used through the
    // library the levels make
    let shop = makers.replace("sumitomo-CNMG120408N-GU", "shop-cnmg-0408");
    let cam = forge_turn_lang::run(&shop, &d);
    assert!(
        !cam.ok && cam.errors.iter().any(|e| e.contains("shop-cnmg-0408")),
        "{:?}",
        cam.errors
    );
    let mut lib = forge_tooling::Library::builtin();
    lib.add(
        "project/cam/turning/shop.toml",
        "[[insert]]\nid = \"shop-cnmg-0408\"\ncode = \"CNMG120408\"\nic = 12.7\ns = 4.76\nre = 0.8\nmaker = \"shop\"\nsource = \"shop\"\ntaken = \"2026-11-24\"\n",
    )
    .unwrap();
    let cam = forge_turn_lang::run_with_library(&shop, &d, false, lib);
    assert!(cam.ok, "{:?} {:?}", cam.errors, cam.ops);
    assert_eq!(cam.certification(), "full");
}

#[test]
fn the_hub_certifies_in_full() {
    // CAM-CORE's shop test part: a hollow hub, 14 ops covering every turning op
    let d = dir();
    let src = std::fs::read_to_string(d.join("hub_turn.fg")).unwrap();
    let cam = forge_turn_lang::run(&src, &d);
    assert!(cam.ok, "{:?} {:?}", cam.errors, cam.ops);
    assert_eq!(cam.certification(), "full");
    assert_eq!(cam.ops.len(), 14);
    // the finishes without their groove bridges dive into the relief grooves: refused
    let dive = src
        .replace(", skip: ((-23, -20), (-56, -52)))", ")")
        .replace(", skip: (-25, -22))", ")");
    assert_ne!(dive, src);
    let cam = forge_turn_lang::run(&dive, &d);
    assert!(
        cam.ops.iter().any(|o| o.name == "fin" && o.status == "refused")
            && cam.ops.iter().any(|o| o.name == "bfin" && o.status == "refused"),
        "{:?}",
        cam.ops
    );
    // a blade too short for the bar is refused with the library's blades that reach
    let short = src.replace(
        "lathe_tool(blade: \"tungaloy-CGP32-3D\", insert: \"tungaloy-SGM3-020\", block: \"tungaloy-CTBU25-32\", t: 10)",
        "lathe_tool(\"part-3\", t: 10)",
    );
    assert_ne!(short, src);
    let cam = forge_turn_lang::run(&short, &d);
    assert!(
        cam.errors.iter().any(|e| e.contains("part-3-deep (reach 40)")),
        "{:?}",
        cam.errors
    );
}

/// A part that names its stock turns at cited cutting data: a maker's insert from the library
/// takes its own row for the stock (Insert::preset_for), a built-in turning tool takes the
/// group's generic class (the 10th percentile of the makers' insert rows); threading and
/// part-off keep their own data. A part that names no stock keeps every tool's own data.
#[test]
fn a_named_stock_turns_at_cited_cutting_data() {
    let d = dir();
    let src = std::fs::read_to_string(d.join("shaft_turn.fg")).unwrap().replace(
        "lathe_tool(\"od-rough-cnmg\", t: 1)",
        "lathe_tool(holder: \"korloy-PCLNR2525-M12\", insert: \"sumitomo-CNMG120408N-GU\", t: 1)",
    );
    let plain = forge_turn_lang::run(&src, &d);
    assert!(plain.ok && plain.ops.iter().all(|o| o.cutting.is_none()));
    let lib = forge_tooling::Library::builtin();
    let ins = lib
        .inserts
        .iter()
        .find(|i| i.id == "sumitomo-CNMG120408N-GU")
        .unwrap();
    for stock in ["material: \"1045 cold drawn\"", "group: \"P\""] {
        let named = src.replace("part(\"shaft.fg\")", &format!("part(\"shaft.fg\", {stock})"));
        let cam = forge_turn_lang::run(&named, &d);
        assert!(cam.ok, "{stock}: {:?} {:?}", cam.errors, cam.ops);
        let op = |n: &str| cam.ops.iter().find(|o| o.name == n).unwrap();
        let rough = op("rough").cutting.clone().unwrap();
        assert!(
            ins.presets.iter().any(|p| p.group == "P" && p.vc == rough.vc),
            "{stock}: {rough:?}"
        );
        // the op's step is the ap it reports (shaft_turn: face step 1, rough step 2)
        assert_eq!(rough.ap, 2.0);
        let face = op("face").cutting.clone().unwrap();
        assert_eq!((face.vc, face.f, face.ap), (rough.vc, rough.f, 1.0));
        let fin = op("fin").cutting.clone().unwrap();
        assert!(fin.source.contains("10th percentile"), "{}", fin.source);
        assert!(op("thr").cutting.is_none() && op("cut").cutting.is_none());
        assert!(cam.json().to_string().contains("\"cutting\""));
    }
    let bad = src.replace(
        "part(\"shaft.fg\")",
        "part(\"shaft.fg\", material: \"unobtainium\")",
    );
    let cam = forge_turn_lang::run(&bad, &d);
    assert!(!cam.ok && cam.errors.iter().any(|e| e.contains("unobtainium")));
}

/// Every number of a word `letter` in the text (comments out).
fn words(text: &str, letter: char) -> Vec<f64> {
    text.lines()
        .flat_map(|l| {
            l.split('(')
                .next()
                .unwrap_or("")
                .split_whitespace()
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .filter_map(|w| w.strip_prefix(letter).and_then(|r| r.parse::<f64>().ok()))
        .collect()
}

#[test]
fn an_inch_lathe_program_is_the_mm_one_in_inches_and_certifies_the_same() {
    // every shipped turning document, on every lathe dialect: G20 for G21, X and Z within half
    // an inch step of the mm numbers, the lead in inches, the surface speed in ft/min; read back
    // to mm and certified, with the mm program's verdicts
    let d = dir();
    for name in ["shaft_turn.fg", "collar_turn.fg", "hub_turn.fg", "nut_turn.fg"] {
        // at a tolerance the inch step (0.0001 in = 0.00254 mm) can meet: at the default 0.002
        // mm a finish exact in mm may post past it in inches, refused (the next test)
        let src = std::fs::read_to_string(d.join(name))
            .unwrap()
            .replace("lathe_setup(f,", "lathe_setup(f, tol: 0.006,");
        for (post, _) in forge_turn::post::DIALECTS {
            let src = src.replace("post: \"fanuc-lathe\"", &format!("post: \"{post}\""));
            let mm = forge_turn_lang::run(&src, &d);
            let inch_src = src.replace(
                &format!("post: \"{post}\""),
                &format!("post: \"{post}\", units: \"inch\""),
            );
            assert_ne!(inch_src, src, "{name}: no lathe_program to post");
            let inch = forge_turn_lang::run(&inch_src, &d);
            assert_eq!(
                mm.certification(),
                inch.certification(),
                "{name} {post}: {:?} {:?}",
                inch.errors,
                inch.ops.iter().map(|o| (&o.name, &o.refusal)).collect::<Vec<_>>()
            );
            for (a, b) in mm.ops.iter().zip(&inch.ops) {
                assert_eq!(a.status, b.status, "{name} {post} {}", a.name);
            }
            let (Some(tm), Some(ti)) = (mm.program_text(), inch.program_text()) else {
                assert!(
                    mm.program_text().is_none() && inch.program_text().is_none(),
                    "{name} {post}"
                );
                continue;
            };
            assert!(tm.contains("G21") && !tm.contains("G20"), "{name} {post}");
            assert!(ti.contains("G20") && !ti.contains("G21"), "{name} {post}");
            for c in ['X', 'Z'] {
                let (a, b) = (words(tm, c), words(ti, c));
                assert_eq!(a.len(), b.len(), "{name} {post} {c}");
                for (x, y) in a.iter().zip(&b) {
                    // the mm text's own rounding (half of 0.001 mm) and the inch text's (half of
                    // 0.0001 in); a diameter's X is twice the radius, rounded once
                    assert!(
                        (x / 25.4 - y).abs() <= 0.5e-4 + 0.5e-3 / 25.4 + 1e-9,
                        "{name} {post} {c}: {x} mm, {y} in"
                    );
                }
            }
            let (sa, sb) = (words(tm, 'S'), words(ti, 'S'));
            assert_eq!(sa.len(), sb.len());
            for (x, y) in sa.iter().zip(&sb) {
                // a surface speed (m/min to ft/min) or a spindle speed (rpm either way)
                assert!(
                    (x - y).abs() < 0.5 || (x / 0.3048 - y).abs() <= 0.5 + 0.5 / 0.3048,
                    "{name} {post} S: {x}, {y}"
                );
            }
        }
    }
}

#[test]
fn a_lathe_program_takes_mm_or_inch() {
    let d = dir();
    let src = std::fs::read_to_string(d.join("shaft_turn.fg"))
        .unwrap()
        .replace("post: \"fanuc-lathe\"", "post: \"fanuc-lathe\", units: \"cubit\"");
    let cam = forge_turn_lang::run(&src, &d);
    assert!(!cam.ok);
    assert!(
        cam.errors.iter().any(|e| e.contains("units: \"mm\" or \"inch\"")),
        "{:?}",
        cam.errors
    );
}

#[test]
fn an_inch_step_coarser_than_the_tolerance_is_said_and_a_finish_past_it_refused() {
    // the shaft at the default tol (0.002 mm): its finish, exact in mm, posts in inches up to
    // half a step (0.00127 mm) further along Z at the shoulder, past the tolerance: refused, as
    // it must be, with a warning that names the step and the fixes
    let d = dir();
    let src = std::fs::read_to_string(d.join("shaft_turn.fg"))
        .unwrap()
        .replace("post: \"fanuc-lathe\"", "post: \"fanuc-lathe\", units: \"inch\"");
    let cam = forge_turn_lang::run(&src, &d);
    assert_eq!(cam.certification(), "refused");
    assert_eq!(
        cam.ops.iter().find(|o| o.name == "fin").unwrap().status,
        "refused"
    );
    assert!(
        cam.warnings
            .iter()
            .any(|w| w.contains("0.00254") && w.contains("units: \"mm\"")),
        "{:?}",
        cam.warnings
    );
}

#[test]
fn an_op_takes_its_own_feed_speed_and_coolant() {
    // the shaft's rough at its own feed and surface speed, flooded; its face at a fixed 800 rpm
    let d = dir();
    let src = std::fs::read_to_string(d.join("shaft_turn.fg"))
        .unwrap()
        .replace(
            "rough = turn_rough(op1, tool: t1, leave: 0.3, step: 2, to: -56)",
            "rough = turn_rough(op1, tool: t1, leave: 0.3, step: 2, to: -56, feed: 0.21, vc: 151, coolant: \"flood\")",
        )
        .replace("face  = turn_face(op1, tool: t1, to: 0, step: 1)", "face  = turn_face(op1, tool: t1, to: 0, step: 1, rpm: 800)");
    assert!(src.contains("feed: 0.21") && src.contains("rpm: 800"));
    let cam = forge_turn_lang::run(&src, &d);
    assert!(cam.ok, "{:?} {:?}", cam.errors, cam.ops);
    assert_eq!(cam.certification(), "full");
    let t = cam.program_text().unwrap();
    assert!(t.contains("G97 S800 M03"), "{t}");
    assert!(t.contains("G96 S151 M03"), "{t}");
    assert!(t.contains("F0.21"), "{t}");
    let i8 = t.find("M08").expect("flood on");
    let i9 = t.find("M09").expect("flood off");
    assert!(i8 < i9);
    // the reply's cutting data says the op set them
    let rough = cam.ops.iter().find(|o| o.name == "rough").unwrap();
    let c = rough.cutting.as_ref().unwrap();
    assert_eq!((c.f, c.vc), (0.21, 151.0));
    assert!(c.source.contains("the op's feed"), "{}", c.source);
    // every lathe dialect reads its coolant back
    for (post, _) in forge_turn::post::DIALECTS {
        let s = src.replace("post: \"fanuc-lathe\"", &format!("post: \"{post}\""));
        let cam = forge_turn_lang::run(&s, &d);
        assert!(cam.program_text().is_some(), "{post}: {:?}", cam.errors);
    }
}

#[test]
fn a_coolant_the_machine_or_post_lacks_is_refused() {
    let d = dir();
    let base = std::fs::read_to_string(d.join("shaft_turn.fg")).unwrap();
    let src = base.replace(
        "rough = turn_rough(op1, tool: t1, leave: 0.3, step: 2, to: -56)",
        "rough = turn_rough(op1, tool: t1, leave: 0.3, step: 2, to: -56, coolant: \"through\")",
    );
    let cam = forge_turn_lang::run(&src, &d);
    assert!(!cam.ok);
    assert!(
        cam.errors.iter().any(|e| e.contains("through")),
        "{:?}",
        cam.errors
    );
    let src = base.replace(
        "rough = turn_rough(op1, tool: t1, leave: 0.3, step: 2, to: -56)",
        "rough = turn_rough(op1, tool: t1, leave: 0.3, step: 2, to: -56, feed: -1)",
    );
    let cam = forge_turn_lang::run(&src, &d);
    assert!(
        cam.errors
            .iter()
            .any(|e| e.contains("`feed:` is a number above 0")),
        "{:?}",
        cam.errors
    );
}
