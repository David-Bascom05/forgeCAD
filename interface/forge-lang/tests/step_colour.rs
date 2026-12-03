//! A part's STEP carries its material's colour (the iProperty material, as ForgeCAD's library
//! colours it), read back onto the solid; a part naming no material writes no colour.

const PART: &str = "sketch s(on: xy) {
  r = rect(corner: (0, 0), size: (40, 20))
}
plate = extrude(s, 5)
";

fn step(src: &str) -> String {
    let (run, _) = forge_lang::run(src, forge_lang::Options::default(), Default::default());
    forge_lang::export::step(&run, "plate").unwrap().remove(0).text
}

#[test]
fn the_materials_colour_goes_into_the_step() {
    let with = format!("properties(material: \"6061-T6\")\n{PART}");
    let text = step(&with);
    let want = forge_material::find("6061-T6")
        .unwrap()
        .colour
        .map(|c| f64::from(c) / 255.0);
    let back = forge_step::import(text.as_bytes(), &forge_step::Limits::default()).unwrap();
    let got = back.solids[0].colour.expect("a colour");
    for k in 0..3 {
        assert!((got[k] - want[k]).abs() < 1e-6, "{got:?} {want:?}");
    }
    // none named: none written
    assert!(!step(PART).contains("COLOUR_RGB"));
}
