//! A project's own post: `program(.., post: "NAME")` with no built-in of that name reads
//! `cam/posts/NAME.toml` beside the document, as data only (forge_post::Dialect::user), posts,
//! reads back and certifies as any post; the reply names its file and says its codes are the
//! user's. A file that is not a post, names itself otherwise, or writes a text that does not read
//! back is refused, typed. (The kept reference output: examples/machined/flange_shop_cam.nc,
//! tracked_nc.)
mod common;
use common::{dir, doc};

/// A scratch project: the flange and its part, and these posts in cam/posts.
fn project(tag: &str, posts: &[(&str, String)]) -> std::path::PathBuf {
    let d = forge_dirs::temp_dir().join(format!("forge-cam-posts-{tag}-{}", forge_dirs::process_id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("cam/posts")).unwrap();
    std::fs::copy(dir().join("flange.fg"), d.join("flange.fg")).unwrap();
    for (n, s) in posts {
        std::fs::write(d.join(format!("cam/posts/{n}.toml")), s).unwrap();
    }
    d
}

fn fanuc_as(name: &str) -> String {
    forge_post::Dialect::builtin_src("fanuc").unwrap().replacen(
        "name = \"fanuc\"",
        &format!("name = \"{name}\""),
        1,
    )
}

fn run(d: &std::path::Path, post: &str) -> forge_cam_lang::Cam {
    let src = doc(&format!(
        "skim = facing(op1, tool: t1, to: 18, step: 1)\np = program(op1, post: \"{post}\", number: 7)\n"
    ));
    forge_cam_lang::run(&src, d)
}

#[test]
fn a_projects_post_posts_reads_back_and_certifies() {
    let d = project(
        "ok",
        &[(
            "shop",
            fanuc_as("shop").replace("line_numbers = true", "line_numbers = false"),
        )],
    );
    let cam = run(&d, "shop");
    let p = &cam.programs[0];
    assert!(p.round_trip, "{:?}", p.error);
    assert_eq!(
        p.post_file.as_ref().map(|f| f.0.as_str()),
        Some("cam/posts/shop.toml")
    );
    let t = p.text.as_deref().unwrap();
    assert!(!t.contains("\nN20 ") && t.contains("G21"), "{t}");
    assert_eq!(cam.certification(), "full");
    assert!(
        cam.warnings
            .iter()
            .any(|w| w.contains("your own post cam/posts/shop.toml")),
        "{:?}",
        cam.warnings
    );
    let j = cam.json().to_string();
    assert!(j.contains("\"post_file\":\"cam/posts/shop.toml\""), "{j}");
    // the machine reads it with the user's post too
    let r = cam.machine_run(0).expect("machine run");
    assert!(r.contacts.contacts.is_empty() && r.tl.violations.is_empty());
}

#[test]
fn a_built_in_name_is_the_built_in() {
    // a project file named like a built-in is not read: the built-in posts
    let d = project(
        "builtin",
        &[(
            "fanuc",
            fanuc_as("fanuc").replace("line_numbers = true", "line_numbers = false"),
        )],
    );
    let cam = run(&d, "fanuc");
    assert!(cam.programs[0].post_file.is_none());
    assert!(cam.programs[0].text.as_deref().unwrap().contains("\nN20 "));
}

#[test]
fn a_bad_post_file_is_refused_typed() {
    let d = project(
        "bad",
        &[
            ("other", fanuc_as("elsewhere")),
            (
                "keys",
                fanuc_as("keys").replacen("[dialect]\n", "[dialect]\nshell = \"x\"\n", 1),
            ),
            (
                "stop",
                fanuc_as("stop").replacen("spindle_stop = \"M05\"", "spindle_stop = \"M08\"", 1),
            ),
        ],
    );
    // its name is not its file's
    let p = &run(&d, "other").programs[0];
    assert_eq!(p.code.as_deref(), Some("BadDialect"));
    assert!(
        p.error
            .as_deref()
            .unwrap()
            .contains("a post's name is its file's"),
        "{:?}",
        p.error
    );
    // a key no post reads
    let p = &run(&d, "keys").programs[0];
    assert_eq!(p.code.as_deref(), Some("BadDialect"));
    assert!(
        p.error.as_deref().unwrap().contains("`shell` is not a post key"),
        "{:?}",
        p.error
    );
    // a text that does not read back: refused, the fault named as the user's post's
    let p = &run(&d, "stop").programs[0];
    assert!(p.text.is_none());
    assert_eq!(p.code.as_deref(), Some("RoundTrip"));
    assert!(
        p.error
            .as_deref()
            .unwrap()
            .contains("your post cam/posts/stop.toml"),
        "{:?}",
        p.error
    );
    // no such post: the project's are listed with the built-ins
    let p = &run(&d, "nowhere").programs[0];
    assert_eq!(p.code.as_deref(), Some("UnknownPost"));
    assert!(p.error.as_deref().unwrap().contains("`keys`"), "{:?}", p.error);
}
