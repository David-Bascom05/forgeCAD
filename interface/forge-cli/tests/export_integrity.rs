//! A build that failed, or a body that is not a valid solid, never exports and never reports
//! success (research/kernel-audit/export-integrity.md): every `export` format on the command line
//! refuses with a typed error naming the failed feature and the build's fixes, writes nothing
//! (not even over a file already there), and exits non-zero; over `serve` and MCP the same
//! refusal comes back as an error with no file. And the crossing bores the owner reported: their
//! fillet is refused (typed, the edge named, with a fix), not built into an invalid solid.
//! Native only: they start `forgecad` as a process.
#![cfg(not(target_os = "wasi"))]

use forge_agent::json::Json;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn scratch(name: &str) -> PathBuf {
    let d = forge_dirs::temp_dir().join(format!("forgecad-integrity-{name}-{}", forge_dirs::process_id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::canonicalize(d).unwrap()
}

/// Two bores of one size crossing (their axes meet), and a round on the first's edges: the
/// crossing curves' faces turn tangent where the bores touch, so the round shrinks to nothing.
const CROSSING: &str = r#"shared L = 40
shared t = 20
param h1.d = 8
param h2.d = 8
param round.r = 2

sketch plan(on: xy) {
  outline = rect(corner: (0, 0), size: (L, L))
}
base = extrude(plan, t)
sketch s1(on: base.side(plan.outline[0])) {
  p = pt(L / 2, t / 2)
}
h1 = hole(at: s1.p, d: d, depth: thru)
sketch s2(on: base.side(plan.outline[1])) {
  p = pt(L / 2, t / 2)
}
h2 = hole(at: s2.p, d: d, depth: thru)
round = fillet(edges(of: h1, crease: "convex"), r)
"#;

/// The sheet-metal L bracket, with an expectation it fails: the build fails, its sheet still
/// has a flat pattern (the owner's DXF bug).
fn failed_sheet(dir: &Path) -> PathBuf {
    let src = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../forge-lang/parts/sheet/l.fg"
    ))
    .unwrap();
    let f = dir.join("l.fg");
    std::fs::write(
        &f,
        format!("{src}\nshared wrong = 1\nexpect volume = wrong +- 1%\n"),
    )
    .unwrap();
    f
}

fn crossing(dir: &Path) -> PathBuf {
    let f = dir.join("cross.fg");
    std::fs::write(&f, CROSSING).unwrap();
    f
}

/// `forgecad ARGS.. --json`: exit success, the reply.
fn cli(args: &[&str]) -> (bool, Json) {
    let o = Command::new(env!("CARGO_BIN_EXE_forgecad"))
        .args(args)
        .arg("--json")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&o.stdout);
    let j = Json::parse(text.trim()).unwrap_or_else(|e| panic!("{e}: {text}"));
    (o.status.success(), j)
}

/// Every file in `dir` (by name), to see that nothing was written.
fn files(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

/// Each format refused: exit non-zero, `ok: false`, an `ExportRefused` error of `reason` that
/// names `feature`, no file made, and a file already at the output left as it was.
fn every_format_refuses(part: &Path, reason: &str, feature: Option<&str>) {
    let dir = part.parent().unwrap();
    let before = files(dir);
    let p = part.to_str().unwrap();
    for words in [
        vec![],
        vec!["ap214"],
        vec!["ap242"],
        vec!["stl"],
        vec!["3mf"],
        vec!["obj"],
        vec!["dxf"],
        vec!["dwg"],
        vec!["urdf", "--placeholder-limits"],
    ] {
        let mut args = vec!["export", p];
        args.extend(&words);
        let (ok, j) = cli(&args);
        assert!(!ok, "{words:?} exited 0: {j}");
        assert_eq!(j.get("ok"), Some(&Json::Bool(false)), "{words:?}: {j}");
        assert_eq!(files(dir), before, "{words:?} wrote a file");
        if words.first() == Some(&"urdf") {
            continue; // URDF's own typed refusal (UrdfError), the same words
        }
        let e = j.get("error").unwrap_or_else(|| panic!("{j}"));
        assert_eq!(
            e.get("kind").and_then(Json::str),
            Some("ExportRefused"),
            "{words:?}: {j}"
        );
        assert_eq!(
            e.get("reason").and_then(Json::str),
            Some(reason),
            "{words:?}: {j}"
        );
        assert_eq!(e.get("feature").and_then(Json::str), feature, "{words:?}: {j}");
        if reason == "InvalidSolid" {
            let Some(Json::Arr(problems)) = e.get("problems") else {
                panic!("{j}")
            };
            assert!(!problems.is_empty(), "{j}");
        }
    }
    // `-o` over a file already there: left whole
    let out = dir.join("kept.step");
    std::fs::write(&out, "ISO-10303-21; an earlier export").unwrap();
    let (ok, _) = cli(&["export", p, "-o", out.to_str().unwrap()]);
    assert!(!ok);
    assert_eq!(
        std::fs::read_to_string(&out).unwrap(),
        "ISO-10303-21; an earlier export"
    );
    std::fs::remove_file(&out).unwrap();
}

#[test]
fn crossing_bores_of_one_size_refuse_their_round_typed_naming_the_edge() {
    let dir = scratch("cross");
    let part = crossing(&dir);
    let (ok, j) = cli(&["build", part.to_str().unwrap()]);
    assert!(!ok, "{j}");
    assert_eq!(j.get("ok"), Some(&Json::Bool(false)));
    let Some(Json::Arr(errors)) = j.get("errors") else {
        panic!("{j}")
    };
    let e = &errors[0];
    assert_eq!(e.get("id").and_then(Json::str), Some("round"), "{j}");
    let text = e.get("text").and_then(Json::str).unwrap();
    assert!(text.contains("tangency"), "{text}");
    // the edge named: a handle on the part before the round, that selects one edge there
    let Some(Json::Arr(edges)) = e.get("edges") else {
        panic!("{e}")
    };
    let h = edges[0].str().unwrap();
    assert!(h.starts_with("@e"), "{h}");
    let (ok, m) = cli(&["measure", part.to_str().unwrap(), h, "--at", "h2"]);
    assert!(ok, "{h}: {m}");
    // the fix the build gives: the part without the round, which builds and is valid
    let Some(Json::Arr(fixes)) = e.get("fixes") else {
        panic!("{e}")
    };
    assert!(!fixes.is_empty(), "{e}");
    let mut fix = String::new();
    fixes[0].write(&mut fix);
    let (ok, edited) = cli(&["edit", part.to_str().unwrap(), &fix]);
    assert!(ok, "{edited}");
    assert_eq!(edited.get("valid"), Some(&Json::Bool(true)), "{edited}");
    // bores of two sizes cross with no tangency: the round builds, valid
    std::fs::write(&part, CROSSING.replace("param h2.d = 8", "param h2.d = 6")).unwrap();
    let (ok, j) = cli(&["build", part.to_str().unwrap()]);
    assert!(ok, "{j}");
    assert_eq!(j.get("valid"), Some(&Json::Bool(true)), "{j}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_part_whose_fillet_is_refused_exports_nothing_in_any_format() {
    let dir = scratch("cross-export");
    let part = crossing(&dir);
    every_format_refuses(&part, "BuildFailed", Some("round"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_sheet_part_writes_no_flat_pattern() {
    let dir = scratch("sheet");
    let part = failed_sheet(&dir);
    let (ok, j) = cli(&["build", part.to_str().unwrap()]);
    assert!(!ok, "{j}");
    // the failure is an expectation, not a feature: no feature named, the build's error carried
    let p = part.to_str().unwrap();
    for fmt in ["dxf", "dwg"] {
        let (ok, j) = cli(&["export", p, fmt]);
        assert!(!ok, "{fmt}: {j}");
        let e = j.get("error").unwrap();
        assert_eq!(e.get("reason").and_then(Json::str), Some("BuildFailed"), "{j}");
        assert_eq!(
            e.get("cause").and_then(|c| c.get("kind")).and_then(Json::str),
            Some("ExpectFailed"),
            "{j}"
        );
    }
    assert_eq!(files(&dir), vec!["l.fg".to_string()]);
    let _ = std::fs::remove_dir_all(&dir);
}

struct Server {
    child: std::process::Child,
    to: std::process::ChildStdin,
    from: BufReader<std::process::ChildStdout>,
    id: usize,
}

impl Server {
    fn start(mode: &str, root: &Path) -> Server {
        let mut child = Command::new(env!("CARGO_BIN_EXE_forgecad"))
            .args([mode, "--root", root.to_str().unwrap(), "--writable"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let to = child.stdin.take().unwrap();
        let from = BufReader::new(child.stdout.take().unwrap());
        Server {
            child,
            to,
            from,
            id: 0,
        }
    }

    fn ask(&mut self, method: &str, params: Json) -> Json {
        self.id += 1;
        let req = Json::obj(vec![
            ("jsonrpc", "2.0".into()),
            ("id", self.id.into()),
            ("method", method.into()),
            ("params", params),
        ]);
        writeln!(self.to, "{req}").unwrap();
        self.to.flush().unwrap();
        let mut line = String::new();
        self.from.read_line(&mut line).unwrap();
        let reply = Json::parse(&line).unwrap();
        assert!(reply.get("error").is_none(), "{line}");
        reply.get("result").cloned().unwrap()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn serve_and_mcp_refuse_the_export_and_write_no_out_file() {
    let dir = scratch("mcp");
    let part = crossing(&dir);
    let sheet = failed_sheet(&dir);
    let before = files(&dir);
    let mut s = Server::start("serve", &dir);
    for (f, what) in [(&part, None), (&part, Some("stl")), (&sheet, Some("dxf"))] {
        let mut args = vec![("file", f.to_str().unwrap().into()), ("out", "out.bin".into())];
        if let Some(w) = what {
            args.push(("format", w.into()));
        }
        let r = s.ask("export", Json::obj(args));
        assert_eq!(r.get("ok"), Some(&Json::Bool(false)), "{what:?}: {r}");
        assert!(
            r.get("png").is_none(),
            "{what:?}: a refused export carries bytes: {r}"
        );
    }
    assert_eq!(files(&dir), before);
    let mut m = Server::start("mcp", &dir);
    m.ask("initialize", Json::obj(vec![]));
    for (f, what) in [(&part, "step"), (&part, "3mf"), (&sheet, "dxf")] {
        let r = m.ask(
            "tools/call",
            Json::obj(vec![
                ("name", "export".into()),
                (
                    "arguments",
                    Json::obj(vec![
                        ("file", f.to_str().unwrap().into()),
                        ("format", what.into()),
                        ("out", "out.bin".into()),
                    ]),
                ),
            ]),
        );
        assert_eq!(r.get("isError"), Some(&Json::Bool(true)), "{what}: {r}");
        let Some(Json::Arr(content)) = r.get("content") else {
            panic!("{r}")
        };
        assert!(
            content
                .iter()
                .all(|c| c.get("type").and_then(Json::str) != Some("resource")),
            "{what}: a refused export carries a file: {r}"
        );
    }
    assert_eq!(files(&dir), before);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A part that builds an invalid solid today (a round whose spring runs tangent to a hole's rim,
/// research/fillets/conic/LEFT.md): `build` fails with `valid: false`, and every format refuses it
/// as `InvalidSolid`, its check problems listed.
#[test]
fn an_invalid_solid_fails_its_build_and_exports_nothing_in_any_format() {
    let dir = scratch("invalid");
    let part = dir.join("spring.fg");
    std::fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../research/fillets/conic/repro/spring_touches_hole.fg"
        ),
        &part,
    )
    .unwrap();
    let (ok, j) = cli(&["build", part.to_str().unwrap()]);
    assert!(!ok, "{j}");
    assert_eq!(j.get("ok"), Some(&Json::Bool(false)), "{j}");
    assert_eq!(j.get("valid"), Some(&Json::Bool(false)), "{j}");
    every_format_refuses(&part, "InvalidSolid", None);
    let _ = std::fs::remove_dir_all(&dir);
}
