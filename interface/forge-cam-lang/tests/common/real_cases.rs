// The examples on real machines (examples/machined: pump_cover on the Haas VF-2, clamp_bar on
// the Haas Mini Mill, sensor_mount on the Haas UMC-750, each in Haas Tooling's vise): the plans
// certify in full with the machine check run (machine_collision on the machines' collision
// geometry, the vise seated on the table), and the crash plan is refused with the contact and its
// fix. Included by tests/real_machines.rs (the makers' meshes where this checkout has them, Git
// LFS) and tests/real_machines_envelopes.rs (every machine's meshes withheld: the containing
// envelopes, as in a clone without LFS and on the web until a page supplies them); `MESHES` says
// which. Certification is the same either way.

use std::path::{Path, PathBuf};

const MACHINES: &[&str] = &["haas-vf-2", "haas-mini-mill", "haas-umc-750"];

/// forge_cam_lang::run with the meshes as this binary takes them.
fn run(src: &str, dir: &Path) -> forge_cam_lang::Cam {
    if !MESHES {
        for m in MACHINES {
            forge_machine_lang::supply_meshes(m, forge_machine_lang::HostMeshes::new());
        }
    }
    forge_cam_lang::run(src, dir)
}

/// What a machine is checked on here: its meshes where this binary takes them and they are
/// downloaded, else its containing envelopes.
fn on_meshes(machine: &str) -> bool {
    MESHES && !forge_machine_builder::models::shipped_meshes(machine).is_empty()
}

fn machined() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/machined")
}

fn doc(name: &str) -> String {
    std::fs::read_to_string(machined().join(name)).unwrap()
}

/// The machine's meshes are LFS pointers here (a normal clone, CI).
fn meshes_missing(machine: &str) -> bool {
    forge_machine_builder::models::not_downloaded(machine).is_some()
}

/// A good plan: every op certified, the program posted, certification full; the machine check
/// played the program on the named machine (no "unchecked" or "unfinished"), found no contact on
/// its real parts, and the vise seated on the table. (Each a whole real document: a corpus guard.)
fn certifies_against(file: &str, machine: &str) {
    let cam = run(&doc(file), &machined());
    assert!(cam.ok, "{file}: {:?}", cam.errors);
    assert_eq!(cam.certification(), "full", "{file}");
    for op in &cam.ops {
        assert_eq!(op.status, "built", "{file} {}: {:?}", op.name, op.refusal);
    }
    assert!(cam.program_text().is_some(), "{file}");
    assert!(
        !cam.warnings
            .iter()
            .any(|w| w.contains("machine_collision") || w.contains("above the table")),
        "{file}: {:?}",
        cam.warnings
    );
    let run = cam.machine_run(0).unwrap();
    assert_eq!(run.def.name, machine);
    assert!(run.wcs_given, "{file}: placed by its own `at:`");
    let seat = run.seat.expect("a library vise: its table plane known");
    assert!(seat.abs() <= forge_cam_lang::sim::SEAT_TOL, "{file}: seat {seat}");
    // every checked body of the machine on its collision geometry
    assert!(
        run.def
            .bodies
            .iter()
            .filter(|b| b.check)
            .all(|b| run.geometry.contains_key(&b.name)),
        "{file}: {:?}",
        run.geometry
    );
    let own: Vec<&str> = run.def.bodies.iter().map(|b| b.name.as_str()).collect();
    let machine_contacts: Vec<_> = run
        .contacts
        .contacts
        .iter()
        .filter(|c| own.contains(&c.a.as_str()) || own.contains(&c.b.as_str()))
        .collect();
    assert!(machine_contacts.is_empty(), "{file}: {machine_contacts:?}");
    // what it was checked against (never a bare "certified")
    assert_eq!(cam.machines.len(), 1, "{file}");
    let n = &cam.machines[0];
    assert_eq!(n.machine.as_str(), machine);
    // what it was checked on, said: the meshes grown by their sag, or the envelopes holding them
    let want = if on_meshes(machine) {
        "meshes, grown by their measured sag"
    } else {
        "containing envelopes"
    };
    assert!(n.against.starts_with(want), "{file}: {}", n.against);
    // each body with a containing envelope (a maker's model of it) on its mesh or that envelope;
    // one without (the UMC-750's left support, inside Haas's base model) on its part
    let run0 = cam.machine_run(0).unwrap();
    for (b, g) in &n.geometry {
        let enveloped = run0
            .def
            .bodies
            .iter()
            .any(|x| &x.name == b && !x.envelope.is_empty());
        let want = match (enveloped, on_meshes(machine)) {
            (true, true) => "mesh",
            (true, false) => "envelope",
            (false, _) => "part",
        };
        assert_eq!(g, want, "{file}: {b}: {:?}", n.geometry);
    }
    assert!(n.machine_label.starts_with("Haas "), "{}", n.machine_label);
    assert!(
        n.device_label.starts_with("Haas ") && n.device_label.contains("CrossOver vise"),
        "{}",
        n.device_label
    );
    let ledger: Vec<String> = forge_machine_builder::models::shipped_index(machine)
        .unwrap()
        .iter()
        .filter(|m| m.uncontained.is_some())
        .filter_map(|m| m.body.clone())
        .collect();
    // the real machine held whole: no known uncontained region left (the shipped index's ledger
    // is empty now that each body's envelope holds its mesh grown by its sag)
    assert!(ledger.is_empty(), "{file}: {ledger:?}");
    assert!(
        n.gaps.is_empty() && !n.words().contains("uncontained"),
        "{}",
        n.words()
    );
    // none of the plan near a known gap
    assert!(
        !cam.warnings
            .iter()
            .any(|w| w.contains("known uncontained region")),
        "{file}: {:?}",
        cam.warnings
    );
    // the meshes' absence said (a clone without Git LFS)
    let said = cam.warnings.iter().any(|w| w.contains("are not downloaded"));
    assert_eq!(said, meshes_missing(machine), "{file}: {:?}", cam.warnings);
}

#[test]
fn corpus_guard_pump_cover_certifies_on_the_vf2() {
    certifies_against("pump_cover_cam.fg", "haas-vf-2");
}

#[test]
fn corpus_guard_clamp_bar_certifies_on_the_mini_mill() {
    certifies_against("clamp_bar_cam.fg", "haas-mini-mill");
}

#[test]
fn corpus_guard_sensor_mount_certifies_on_the_umc750() {
    certifies_against("sensor_mount_cam.fg", "haas-umc-750");
}

/// The crash plan: the vise turned along Y and set 80 mm toward the right-hand trunnion support
/// of the UMC-750 is refused (a MachineCollision: its drive end into support-r, with the fix);
/// the same plan with the vise turned across the trunnions and centred (sensor_mount_cam.fg's
/// setup) certifies.
#[test]
fn corpus_guard_the_crash_plan_is_refused_and_its_correction_certifies() {
    let crash = doc("sensor_mount_crash_cam.fg");
    let cam = run(&crash, &machined());
    assert!(!cam.ok);
    assert_eq!(cam.certification(), "refused");
    // every op is certified on its own: it is the machine that refuses the program
    for op in &cam.ops {
        assert_eq!(op.status, "built", "{}: {:?}", op.name, op.refusal);
    }
    // the vise's drive end, and its base, into the right-hand trunnion support
    let refusals: Vec<&String> = cam
        .error_codes
        .iter()
        .filter(|(_, c)| c == "MachineCollision")
        .map(|(i, _)| &cam.errors[*i])
        .collect();
    assert!(refusals.len() >= 2, "{refusals:?}");
    for part in ["drive", "base"] {
        let e = refusals
            .iter()
            .find(|e| e.contains(&format!("the vise's {part} may reach")))
            .unwrap_or_else(|| panic!("the vise's {part}: {refusals:?}"));
        // in words, then the details (line, program, the document's syntax) in parentheses
        assert!(e.contains("into the machine's right trunnion support. Move the work along the table, or turn the vise across"), "{e}");
        assert!(
            e.contains("Haas UMC-750 (`haas-umc-750`)")
                && e.contains("`across:`")
                && e.contains("`support-r`"),
            "{e}"
        );
    }
    let p = &cam.programs[0];
    assert_eq!(p.code.as_deref(), Some("MachineCollision"));
    assert!(p.error.is_some());
    // its text kept: the simulation plays it and shows the contact
    assert!(p.text.is_some());
    // the correction, exactly the corrected plan's setup line
    let good = doc("sensor_mount_cam.fg");
    let setup = |s: &str| {
        s.lines()
            .find(|l| l.starts_with("op1  = setup("))
            .unwrap()
            .to_string()
    };
    let fixed = crash.replace(&setup(&crash), &setup(&good));
    let cam = run(&fixed, &machined());
    assert!(cam.ok, "{:?}", cam.errors);
    assert_eq!(cam.certification(), "full");
}

const AT: &str = "at: (-381, -211.6, -471.885)";

/// The work offset putting the vise 5 mm into the table is refused (its base inside the real
/// table), with the offset that seats it.
#[test]
fn corpus_guard_a_vise_into_the_table_is_refused_with_the_offset_that_seats_it() {
    let good = doc("pump_cover_cam.fg");
    assert!(good.contains(AT));
    let cam = run(&good.replace(AT, "at: (-381, -211.6, -476.885)"), &machined());
    assert!(!cam.ok);
    let i = cam
        .error_codes
        .iter()
        .find(|(_, c)| c == "WorkholdingOffTable")
        .map(|(i, _)| *i)
        .expect("refused: into the table");
    let e = &cam.errors[i];
    assert!(
        e.contains(
            "the vise's base is 5 mm into the table. Seat it on the table: raise the work offset 5 mm"
        ),
        "{e}"
    );
    assert!(e.contains(AT), "{e}");
}

/// Above the table it is a warning (the part held in the air: no contact), with the same fix.
#[test]
fn corpus_guard_a_vise_above_the_table_is_a_warning_with_the_offset_that_seats_it() {
    let good = doc("pump_cover_cam.fg");
    let cam = run(&good.replace(AT, "at: (-381, -211.6, -461.885)"), &machined());
    assert!(cam.ok, "{:?}", cam.errors);
    let w = cam
        .warnings
        .iter()
        .find(|w| w.contains("above the table"))
        .expect("a warning");
    assert!(
        w.contains("10 mm above the table") && w.contains("lower the work offset 10 mm") && w.contains(AT),
        "{w}"
    );
}
