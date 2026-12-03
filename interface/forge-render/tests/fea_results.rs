//! A solid study solved in the editor: Solve, the von Mises and displacement contours with
//! their legend, the deformed shape, a probed node, and the numbers in the sheet, which are
//! the ones a direct solve of the same study gives, and, where CalculiX is installed, its
//! comparison, and the saved report. `FORGE_UI_SHOTS=DIR` keeps
//! native-fea-results-*.png at the three review sizes.
use forge_render::gui::Headless;
use std::{fs, path::Path};

const POCKET: &str = include_str!("../../../examples/structural/general_solid/blind_pocket.fg");
const STUDY: &str = include_str!("../../../examples/structural/general_solid/blind_pocket_study.fg");

fn click(h: &mut Headless, name: &str) {
    assert!(
        h.until(|g| g.shell.place(name).is_some()),
        "missing {name}: {}",
        h.gui.shell.status
    );
    assert!(h.click(name), "missing {name}: {}", h.gui.shell.status);
    h.step();
}

fn shot(h: &mut Headless, name: &str, size: (f32, f32)) {
    for _ in 0..8 {
        h.step();
    }
    if let Ok(dir) = std::env::var("FORGE_UI_SHOTS") {
        fs::create_dir_all(&dir).unwrap();
        let file = format!(
            "native-fea-results-{name}-{}x{}.png",
            size.0 as u32, size.1 as u32
        );
        fs::write(Path::new(&dir).join(file), h.png().unwrap()).unwrap();
    }
}

#[test]
fn a_solid_study_solves_and_shows_its_contours_deformed_shape_and_probes() {
    for size in [(1400., 860.), (1600., 1000.), (1024., 700.)] {
        let Ok(mut h) = Headless::new(size, 1.) else {
            eprintln!("no GPU adapter: skipped");
            return;
        };
        // every click's frame runs twice, the second pass with no input
        h.discard_on_release();
        let dir = forge_dirs::temp_dir().join(format!(
            "forge-fea-results-{}-{}",
            forge_dirs::process_id(),
            size.0
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("blind_pocket.fg"), POCKET).unwrap();
        let path = dir.join("study.fg");
        fs::write(&path, STUDY).unwrap();
        h.gui.open(path.to_str().unwrap());
        assert!(h.until(|g| g.fea_mesh_signature().is_some() && g.shell.place("fea:sample").is_some()));

        // the same solve, outside the editor
        let preview = forge_fea_lang::solid::prepare(&path, STUDY).unwrap();
        let direct = forge_fea_lang::solid::results::solve(&preview.study, &preview.domain).unwrap();
        let vm = direct.von_mises.iter().fold(0., |m: f64, &v| m.max(v));

        click(&mut h, "fea:solve");
        assert!(
            h.until(|g| g.shell.place("fea:result-max-stress").is_some()),
            "{}",
            h.gui.shell.status
        );
        assert!(
            h.gui.shell.status.starts_with("Solved in"),
            "{}",
            h.gui.shell.status
        );
        let shown = h.gui.fea_solid_max_von_mises().expect("results in the sheet");
        assert_eq!(
            shown.to_bits(),
            vm.to_bits(),
            "the editor and a direct solve differ"
        );
        click(&mut h, "fea:show-von-mises");
        assert!(h.until(|g| g.shell.place("fea:legend").is_some()));
        shot(&mut h, "von-mises", size);

        click(&mut h, "fea:show-displacement");
        click(&mut h, "fea:deformed");
        shot(&mut h, "deformed", size);

        // probe: Nodes, then the part
        click(&mut h, "fea:nodes");
        click(&mut h, "fea:sample");
        assert!(
            h.until(|g| g.shell.place("fea:probe").is_some()),
            "{}",
            h.gui.shell.status
        );
        shot(&mut h, "probe", size);

        // CalculiX, where installed: the same deck run as a separate program agrees
        if forge_fea_lang::solid::calculix::program().is_some() {
            click(&mut h, "fea:compare-calculix");
            assert!(
                h.until(|g| g.shell.place("fea:calculix-result").is_some()),
                "{}",
                h.gui.shell.status
            );
            let c = h.gui.fea_solid_calculix().expect("a comparison").clone();
            assert!(c.max_over_peak() < 1e-5 && c.relative_l2 < 1e-5, "{c:?}");
            assert_eq!(c.reaction, direct.reaction);
            shot(&mut h, "calculix", size);
        } else {
            eprintln!("no CalculiX: comparison skipped");
        }

        // the report, beside the study
        click(&mut h, "fea:save-report");
        assert!(
            h.gui.shell.status.starts_with("Saved report"),
            "{}",
            h.gui.shell.status
        );
        let report = fs::read_to_string(dir.join("study_report.md")).unwrap();
        let row = format!(
            "| Max von Mises stress | {} MPa |",
            forge_fea_lang::solid::results::sig(vm)
        );
        assert!(report.contains(&row), "{report}");
        assert_eq!(
            report.contains("## CalculiX"),
            forge_fea_lang::solid::calculix::program().is_some()
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
