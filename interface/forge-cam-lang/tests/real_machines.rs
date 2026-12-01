//! The examples on real machines (examples/machined: pump_cover on the Haas VF-2, clamp_bar on
//! the Haas Mini Mill, sensor_mount on the Haas UMC-750, each in Haas Tooling's vise): the plans
//! certify in full with the machine check run (machine_collision on the machines' real parts,
//! the vise seated on the table), and the crash plan is refused with the contact and its fix.
//! The makers' meshes (Git LFS) are drawing only: certification is the same with or without them,
//! and their absence is said.

use forge_cam_lang::run;
use std::path::{Path, PathBuf};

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
    // the machine's bodies are checked on their real parts (none left on its envelope)
    let (trees, left) = forge_machine_lang::real_trees(&run.def, None);
    assert!(left.is_empty(), "{file}: {left:?}");
    assert!(
        run.def
            .bodies
            .iter()
            .filter(|b| b.check)
            .all(|b| trees.contains_key(&b.name))
    );
    let own: Vec<&str> = run.def.bodies.iter().map(|b| b.name.as_str()).collect();
    let machine_contacts: Vec<_> = run
        .contacts
        .contacts
        .iter()
        .filter(|c| own.contains(&c.a.as_str()) || own.contains(&c.b.as_str()))
        .collect();
    assert!(machine_contacts.is_empty(), "{file}: {machine_contacts:?}");
    // what it was checked against, and what of the real machine that leaves out: the shipped
    // index's ledger, named (never a bare "certified")
    assert_eq!(cam.machines.len(), 1, "{file}");
    let n = &cam.machines[0];
    assert_eq!(
        (n.machine.as_str(), n.against.as_str()),
        (machine, "measured bodies")
    );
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
    assert_eq!(
        n.gaps.iter().map(|g| g.0.clone()).collect::<Vec<_>>(),
        ledger,
        "{file}"
    );
    assert!(
        !ledger.is_empty() && n.words().contains("known uncontained machine regions"),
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
    // the meshes: drawing only, their absence said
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
fn a_vise_into_the_table_is_refused_with_the_offset_that_seats_it() {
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
fn a_vise_above_the_table_is_a_warning_with_the_offset_that_seats_it() {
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
