use super::*;

fn prog(with_tap: bool) -> Program {
    sample_program(with_tap)
}

#[test]
fn quantisation_is_exact() {
    assert_eq!(quant(2.5, 0).unwrap(), 2);
    assert_eq!(quant(3.5, 0).unwrap(), 4);
    assert_eq!(quant(-2.5, 0).unwrap(), -2);
    // 0.0005 is just above 5e-4 as a double: it rounds up at 3 digits
    assert_eq!(quant(0.0005, 3).unwrap(), 1);
    // 1.0005 is just below as a double: down
    assert_eq!(quant(1.0005, 3).unwrap(), 1000);
    assert_eq!(quant(0.1 + 0.2, 3).unwrap(), 300);
    assert_eq!(quant(-1.0 / 3.0, 4).unwrap(), -3333);
    assert_eq!(digits(10000, 3, Point::Always), "10.");
    assert_eq!(digits(-500, 3, Point::Always), "-0.5");
    assert_eq!(digits(10000, 3, Point::Never), "10");
    assert_eq!(digits(10500, 3, Point::Full), "10.500");
    assert!(quant(f64::NAN, 3).is_err());
}

fn prog_for(d: &Dialect, tap: bool) -> Program {
    sample_for(d, tap)
}

#[test]
fn every_dialect_round_trips() {
    for (name, _) in DIALECTS {
        let d = Dialect::get(name).unwrap();
        let mut p = prog_for(&d, false);
        if !d.lines("retract_home").is_empty() {
            p.recs.push(Rec::Home);
        }
        let q = quantize(&p, &d).unwrap();
        let (txt, back) = round_trip(&q, &d).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(back.len() > 20, "{name}");
        // the same text everywhere: no float formatting was involved
        assert_eq!(txt, print(&q, &d).unwrap());
        if name == "fanuc" {
            assert!(txt.contains("G98 G83 X30. Y0. Z-14. R2. Q4. F150."), "{txt}");
            assert!(txt.starts_with("%\nN10 O1001 (flange op 1)\n"), "{txt}");
        }
        if name == "grbl" {
            assert!(!txt.contains("G83") && !txt.contains("G81"), "{txt}");
        }
    }
}

#[test]
fn refusals_are_typed() {
    let g = Dialect::get("grbl").unwrap();
    let q = quantize(&prog(true), &g).unwrap();
    assert!(matches!(print(&q, &g), Err(PostError::Unsupported { .. })));
    let f = Dialect::get("fanuc").unwrap();
    let q = quantize(&prog(true), &f).unwrap();
    assert!(round_trip(&q, &f).is_ok());
    assert!(matches!(
        Dialect::get("no-such-control"),
        Err(PostError::UnknownDialect { .. })
    ));
    // a real control whose manual is not open: refused with the reason
    for (n, _) in UNAVAILABLE {
        assert!(
            matches!(Dialect::get(n), Err(PostError::Unavailable { .. })),
            "{n}"
        );
    }
    // a cycle not started over its first hole
    let mut p = prog(false);
    p.recs.retain(|r| !matches!(r, Rec::Rapid(v) if v[0] == 30.0));
    let q = quantize(&p, &f).unwrap();
    assert!(matches!(print(&q, &f), Err(PostError::Unsupported { .. })));
}

#[test]
fn reader_refuses_what_is_not_ours() {
    let f = Dialect::get("fanuc").unwrap();
    assert!(read("G0 X1.2345\n", &f).is_err());
    // compensation is read only where the dialect cites it (haas does not)
    assert!(read("G41 D1\n", &Dialect::get("haas").unwrap()).is_err());
    assert!(read("G0 X1. Y1. Z1.\nG1 X2. F100.\n", &f).is_ok());
}

#[test]
fn a_dropped_null_move_leaves_no_mode_behind() {
    // found by the Lean model of G6: a null feed after a rapid must not make the next feed a rapid
    // (nor a null rapid after a feed make the next retract a feed)
    for (name, _) in DIALECTS {
        let d = Dialect::get(name).unwrap();
        for null_rapid in [false, true] {
            let mut recs = vec![
                Rec::ToolChange {
                    t: 1,
                    h: 1,
                    name: "x".into(),
                },
                Rec::Rapid([0.0, 0.0, 5.0]),
                Rec::Line([0.0, 0.0, 0.0], 100.0),
                Rec::Rapid([0.0, 0.0, 5.0]),
            ];
            if null_rapid {
                recs.push(Rec::Line([0.0, 0.0, -3.0], 100.0));
                recs.push(Rec::Rapid([0.0, 0.0, -3.0]));
                recs.push(Rec::Line([0.0, 0.0, 5.0], 100.0));
            } else {
                recs.push(Rec::Line([0.0, 0.0, 5.0], 100.0));
                recs.push(Rec::Line([0.0, 0.0, -3.0], 100.0));
            }
            let q = quantize(
                &Program {
                    number: 1,
                    title: "t".into(),
                    recs,
                },
                &d,
            )
            .unwrap();
            round_trip(&q, &d).unwrap_or_else(|e| panic!("{name} {null_rapid}: {e}"));
            // the plunge to z −3 reads back as a feed, never a rapid
            let txt = print(&q, &d).unwrap();
            let back = read(&txt, &d).unwrap();
            let plunge = back
                .iter()
                .find(|m| matches!(m, Motion::Feed(p, _) | Motion::Rapid(p) if p[2] < 0))
                .expect("the plunge");
            assert!(
                matches!(plunge, Motion::Feed(..)),
                "{name} {null_rapid}: {plunge:?}\n{txt}"
            );
        }
    }
}

#[test]
fn a_vanishing_arc_is_not_a_full_circle() {
    // an arc of 1e-13 rad: its end rounds onto its start; G-code would read a full circle
    let d = Dialect::get("fanuc").unwrap();
    let s = [73.0, 34.0, 1.0];
    let to = [73.00000000000004, 33.999999999999964, 1.0];
    let p = Program {
        number: 1,
        title: "t".into(),
        recs: vec![
            Rec::Rapid(s),
            Rec::Arc {
                to,
                c: [70.0, 30.0],
                cw: true,
                f: 500.0,
            },
            Rec::Line([80.0, 34.0, 1.0], 500.0),
        ],
    };
    let q = quantize(&p, &d).unwrap();
    assert!(
        !q.recs.iter().any(|r| matches!(r, QRec::Arc { .. })),
        "{:?}",
        q.recs
    );
    let txt = print(&q, &d).unwrap();
    assert!(!txt.split_whitespace().any(|w| w == "G2" || w == "G3"), "{txt}");
    // a full circle stays one
    let p = Program {
        number: 1,
        title: "t".into(),
        recs: vec![
            Rec::Rapid(s),
            Rec::Arc {
                to: s,
                c: [70.0, 30.0],
                cw: true,
                f: 500.0,
            },
        ],
    };
    assert!(
        quantize(&p, &d)
            .unwrap()
            .recs
            .iter()
            .any(|r| matches!(r, QRec::Arc { .. }))
    );
}

#[test]
fn a_vanishing_helix_piece_is_not_a_full_helix() {
    // found by the Lean model (7a47f6a): X and Y round onto the start while Z moves; a control
    // decides a full circle from X and Y alone, so the old rule (all three equal) posted a 360°
    // helix in place of a 0.0002 mm piece
    for (name, _) in DIALECTS {
        let d = Dialect::get(name).unwrap();
        let s = [5.0, 0.0, 0.0];
        let to = [5.0 - 1e-9, 0.00004, -0.5];
        let p = Program {
            number: 1,
            title: "t".into(),
            recs: vec![
                Rec::ToolChange {
                    t: 1,
                    h: 1,
                    name: "x".into(),
                },
                Rec::Rapid([5.0, 0.0, 5.0]),
                Rec::Line(s, 100.0),
                Rec::Arc {
                    to,
                    c: [0.0, 0.0],
                    cw: false,
                    f: 100.0,
                },
                Rec::Line([6.0, 0.0, -0.5], 100.0),
            ],
        };
        let q = quantize(&p, &d).unwrap();
        assert!(
            !q.recs.iter().any(|r| matches!(r, QRec::Arc { .. })),
            "{name}: {:?}",
            q.recs
        );
        let (txt, back) = round_trip(&q, &d).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(
            !txt.split_whitespace().any(|w| w == "G2" || w == "G3"),
            "{name}: {txt}"
        );
        assert!(
            back.iter().any(|m| matches!(m, Motion::Feed(p, _) if p[2] < 0)),
            "{name}"
        );
        // a whole helical turn, meant, stays one
        let p = Program {
            number: 1,
            title: "t".into(),
            recs: vec![
                Rec::ToolChange {
                    t: 1,
                    h: 1,
                    name: "x".into(),
                },
                Rec::Rapid([5.0, 0.0, 5.0]),
                Rec::Line(s, 100.0),
                Rec::Arc {
                    to: [5.0, 0.0, -0.5],
                    c: [0.0, 0.0],
                    cw: false,
                    f: 100.0,
                },
            ],
        };
        let q = quantize(&p, &d).unwrap();
        let (_, back) = round_trip(&q, &d).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(
            back.iter().any(|m| matches!(m, Motion::Arc { full: true, .. })),
            "{name}"
        );
    }
}

#[test]
fn round_trip_compares_what_the_control_executes() {
    // an arc meant as a part of a turn whose X and Y nevertheless print equal is a full circle
    // to the control: the round trip refuses it (by motion, not by text)
    let d = Dialect::get("fanuc").unwrap();
    let q = QProgram {
        inch: false,
        number: 1,
        title: "t".into(),
        recs: vec![
            QRec::Rapid([5000, 0, 0]),
            QRec::Arc {
                to: [5000, 0, -500],
                c: [0, 0],
                cw: false,
                f: 1000,
                full: false,
            },
        ],
        decimals: d.decimals,
        feed_decimals: d.feed_decimals,
    };
    let e = round_trip(&q, &d).unwrap_err();
    assert!(e.contains("differs"), "{e}");
}

/// Haas (research/cam/machines/haas-dialect-audit.md): dwell P in whole milliseconds (a P with a
/// decimal point would be seconds on Haas), through-tool coolant M88/M89, and mist refused: no
/// Haas M-code list has M07.
#[test]
fn haas_dwell_coolant_and_no_mist() {
    let h = Dialect::get("haas").unwrap();
    let mut p = prog(false);
    p.recs.push(Rec::Dwell(0.5));
    p.recs.push(Rec::Coolant(Coolant::Through));
    p.recs.push(Rec::Coolant(Coolant::Off));
    let txt = print(&quantize(&p, &h).unwrap(), &h).unwrap();
    assert!(txt.contains("G04 P500\n"), "{txt}");
    assert!(txt.contains("M88\n"), "{txt}");
    p.recs.push(Rec::Coolant(Coolant::Mist));
    match print(&quantize(&p, &h).unwrap(), &h) {
        Err(PostError::Unsupported { what, fix }) => {
            assert_eq!(what, "coolant Mist");
            assert!(fix.contains("haas") && fix.contains("coolant_mist"), "{fix}");
        }
        r => panic!("{r:?}"),
    }
}

/// G187 is opt-in: `haas` posts none (an option-less control may alarm on it), `haas-hsm` posts
/// G187 P2 and is otherwise the same dialect line for line.
#[test]
fn g187_only_with_the_hsm_option() {
    let (h, s) = (Dialect::get("haas").unwrap(), Dialect::get("haas-hsm").unwrap());
    let p = prog(false);
    let th = print(&quantize(&p, &h).unwrap(), &h).unwrap();
    let ts = print(&quantize(&p, &s).unwrap(), &s).unwrap();
    assert!(!th.contains("G187"), "{th}");
    assert!(ts.contains("G187 P2\n"), "{ts}");
    // the same program apart from that block (and the line numbers after it)
    let strip = |t: &str| -> Vec<String> {
        t.lines()
            .filter(|l| !l.contains("G187"))
            .map(|l| {
                l.split_once(' ')
                    .map_or(l, |(n, rest)| if n.starts_with('N') { rest } else { l })
                    .to_string()
            })
            .collect()
    };
    assert_eq!(strip(&th), strip(&ts));
    let src = |n: &str| DIALECTS.iter().find(|d| d.0 == n).unwrap().1;
    let keys = |t: &str| -> Vec<String> {
        t.lines()
            .filter(|l| !l.starts_with('#') && !l.starts_with("name") && !l.starts_with("safe_start"))
            .map(str::to_string)
            .collect()
    };
    assert_eq!(keys(src("haas")), keys(src("haas-hsm")));
}

/// The data-driven extras a non-Fanuc control needs: an end-of-line comment, a block terminator,
/// a `%` header, a dwell in another word, G codes that carry no motion; and per-code citations.
const EXTRAS: &str = r#"
[dialect]
name = "extras"
decimals = 3
feed_decimals = 0
point = "always"
program_open = ["%P{num} G71", "G15 H1"]
program_close = ["M30"]
comment = "; {text}"
comment_eol = ";"
comment_strip = ";"
block_end = " *"
line_numbers = true
safe_start = ["G90 G17 G94"]
tool_change = ["T{t} M06"]
length_comp = "G56 H{h}"
spindle_cw = "S{rpm} M03"
spindle_ccw = "S{rpm} M04"
spindle_stop = "M05"
wcs = "G15 H{n}"
wcs_first = 1
wcs_count = 6
arc = "ijk"
retract_home = ["G53 Z0."]
coolant_flood = "M08"
coolant_mist = "M07"
coolant_off = "M09"
dwell = "G04 F{s}"
cycle_drill = "expand"
cycle_dwell = "expand"
cycle_peck = "expand"
cycle_chipbreak = "expand"
cycle_tap = "refuse"
cycle_ream = "expand"
read_g_ignore = [15, 71]
read_g_skip = [56]
"#;

#[test]
fn data_driven_extras_round_trip() {
    let d = Dialect::parse(EXTRAS).unwrap();
    let mut p = prog(false);
    p.recs.push(Rec::Home);
    let q = quantize(&p, &d).unwrap();
    let (txt, back) = round_trip(&q, &d).unwrap_or_else(|e| panic!("{e}"));
    assert!(back.len() > 20);
    assert!(txt.starts_with("%P1001 G71\nN10 G15 H1 *\n"), "{txt}");
    // a comment runs to the end of its line: no terminator after it
    assert!(txt.contains("N30 ; op1 (face)\n"), "{txt}");
    assert!(txt.contains("G04 F0.5 *"), "{txt}");
    // a comment after a block is dropped by the reader, the terminator too
    assert!(read("G0 X1. Y1. Z1. ; here *\nG1 X2. F100 *\n", &d).is_ok());
    // what the dialect does not list is still refused
    assert!(read("G0 X1. Y1. Z1. *\nG41 D1 *\n", &d).is_err());
}

#[test]
fn a_cited_dialect_cites_every_code_it_sets() {
    let uncited = format!("{EXTRAS}cite_required = true\n");
    assert!(matches!(Dialect::parse(&uncited), Err(PostError::Dialect(_))));
    // every key cited: accepted, and the cites are kept
    let mut cited = uncited.clone();
    let keys: Vec<&str> = KEYS
        .iter()
        .copied()
        .filter(|k| EXTRAS.contains(&format!("\n{k} =")))
        .collect();
    for k in &keys {
        cited.push_str(&format!(
            "[[dialect.cite]]\nkey = \"{k}\"\nsource = \"https://example.org/manual.pdf\"\ntaken = \"2026-11-23\"\nwhere = \"p. 1\"\n"
        ));
    }
    let d = Dialect::parse(&cited).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(d.cites.len(), keys.len());
    // a published cite without its source is refused
    let bad = format!("{cited}[[dialect.cite]]\nkey = \"dwell\"\n");
    assert!(Dialect::parse(&bad).is_err());
}

#[test]
fn siemens_iso_program_reads_as_the_manual_says() {
    let d = Dialect::get("siemens").unwrap();
    assert!(d.cites.len() >= 25);
    let mut p = prog(true);
    p.recs.push(Rec::Home);
    let q = quantize(&p, &d).unwrap();
    let (txt, _) = round_trip(&q, &d).unwrap();
    // ISO mode selected alone in the first block, metric in its own block, G43 under G00
    assert!(txt.starts_with("N10 G291\nN20 (flange op 1)\nN30 G21\n"), "{txt}");
    assert!(txt.contains("G00 G43 H1"), "{txt}");
    assert!(txt.contains("G04 X0.5"), "{txt}");
    assert!(txt.contains("G98 G82 X0. Y-30. Z-3. R2. P250 F120."), "{txt}");
    // peck and chip-break retracts are GUD settings: posted as moves
    assert!(!txt.contains("G83") && !txt.contains("G73"), "{txt}");
    eprintln!("{txt}");
}

#[test]
fn heidenhain_iso_program_reads_as_the_manual_says() {
    let d = Dialect::get("heidenhain").unwrap();
    let q = quantize(&prog(false), &d).unwrap();
    let (txt, _) = round_trip(&q, &d).unwrap();
    assert!(
        txt.starts_with("%P1001 G71 *\nN10 G40 G90*\nN20 ;op1 (face)\n"),
        "{txt}"
    );
    assert!(txt.ends_with("M30*\nN99999999 %P1001 G71 *\n"), "{txt}");
    // tool call by T (no M6), speed in a bare T block, centre-first arcs, signed words
    assert!(
        txt.contains("T1 G17*") && txt.contains("T G17 S9549*") && txt.contains("M3*"),
        "{txt}"
    );
    assert!(
        txt.contains("I+43 J-40*\nN") && txt.contains("G03 X+46 Y-40"),
        "{txt}"
    );
    assert!(txt.contains("G04 F0.25*"), "{txt}");
    assert!(
        !txt.contains("G81") && !txt.contains("G83") && !txt.contains("M6"),
        "{txt}"
    );
    // tapping and a machine-home retract are refused, a second work offset too
    let mut p = prog(true);
    let qt = quantize(&p, &d).unwrap();
    assert!(matches!(print(&qt, &d), Err(PostError::Unsupported { .. })));
    p = prog(false);
    p.recs.push(Rec::Home);
    assert!(matches!(
        print(&quantize(&p, &d).unwrap(), &d),
        Err(PostError::Unsupported { .. })
    ));
    p = prog(false);
    p.recs.insert(0, Rec::Wcs(1));
    assert!(matches!(
        print(&quantize(&p, &d).unwrap(), &d),
        Err(PostError::Unsupported { .. })
    ));
    eprintln!("{txt}");
}

#[test]
fn machine_configured_codes_are_refused_not_guessed() {
    // Mach3: the dwell unit and the flood/mist outputs are settings the program cannot see
    let d = Dialect::get("mach3").unwrap();
    let mut p = prog(false);
    p.recs.retain(|r| !matches!(r, Rec::Coolant(_)));
    assert!(matches!(
        print(&quantize(&p, &d).unwrap(), &d),
        Err(PostError::Unsupported { .. })
    ));
    let p = prog_for(&d, false);
    let mut with_flood = p.clone();
    with_flood.recs.insert(3, Rec::Coolant(Coolant::Flood));
    assert!(matches!(
        print(&quantize(&with_flood, &d).unwrap(), &d),
        Err(PostError::Unsupported { .. })
    ));
    assert!(print(&quantize(&p, &d).unwrap(), &d).is_ok());
    // PathPilot's G84 dwells by default when P is left out: refused; MASSO has no G84
    for n in ["pathpilot", "masso"] {
        let d = Dialect::get(n).unwrap();
        let q = quantize(&prog_for(&d, true), &d).unwrap();
        assert!(matches!(print(&q, &d), Err(PostError::Unsupported { .. })), "{n}");
    }
    // Centroid: parentheses are expressions there, so no comment is written with them
    let d = Dialect::get("centroid-cnc12").unwrap();
    let txt = print(&quantize(&prog(false), &d).unwrap(), &d).unwrap();
    assert!(!txt.contains('(') && txt.contains("; op1 face"), "{txt}");
    // every dialect restated from a maker's manual cites every code it sets
    for n in [
        "siemens",
        "heidenhain",
        "pathpilot",
        "mach3",
        "mach4",
        "centroid-cnc12",
        "masso",
    ] {
        assert!(!Dialect::get(n).unwrap().cites.is_empty(), "{n}");
    }
}

/// A dialect's decimals and feed_decimals are whole numbers from 0 to MAX_DECIMALS (6), where 10^k
/// is exact in f64; more, a fraction or a negative is refused naming the limit.
#[test]
fn a_dialects_decimals_are_whole_and_at_most_six() {
    // the first dialect with inch output, so its inch decimals are read too
    let (name, src) = DIALECTS
        .iter()
        .find(|d| d.1.lines().any(|l| l.trim_start().starts_with("inch_decimals =")))
        .expect("a dialect with inch decimals");
    let inch = PostOptions {
        inch: true,
        ..PostOptions::default()
    };
    for key in ["decimals", "feed_decimals", "inch_decimals", "inch_feed_decimals"] {
        let line = src
            .lines()
            .find(|l| l.trim_start().starts_with(&format!("{key} =")))
            .unwrap_or_else(|| panic!("{key} in {name}"));
        for (k, ok) in [
            ("0", true),
            ("6", true),
            ("7", false),
            ("23", false),
            ("2.5", false),
            ("-1", false),
        ] {
            let r = Dialect::parse(&src.replacen(line, &format!("{key} = {k}"), 1)).and_then(|d| {
                if key.starts_with("inch") {
                    d.with(&inch)
                } else {
                    Ok(d)
                }
            });
            match (ok, r) {
                (true, Ok(_)) => {}
                (false, Err(PostError::Dialect(why))) => {
                    assert!(
                        why.contains(key) && why.contains("from 0 to 6"),
                        "{key} = {k}: {why}"
                    )
                }
                (_, r) => panic!("{key} = {k}: {r:?}"),
            }
        }
    }
    assert_eq!(MAX_DECIMALS, 6);
}

/// A post's options, applied to every dialect: what each allows round-trips (the certified text is
/// the one written), and what it does not is refused with a fix.
#[test]
fn post_options_round_trip_or_are_refused() {
    for (name, _) in DIALECTS {
        let d = Dialect::get(name).unwrap();
        let p = prog_for(&d, false);
        // no options: the dialect itself
        assert_eq!(d.with(&PostOptions::default()).unwrap(), d, "{name}");
        // coarser numbers, lines on and off, no safe start: each round-trips
        let mut cases = vec![
            PostOptions {
                decimals: Some(d.decimals.saturating_sub(1)),
                feed_decimals: Some(0),
                ..Default::default()
            },
            PostOptions {
                safe_start: Some(false),
                ..Default::default()
            },
            PostOptions {
                line_numbers: Some(true),
                ..Default::default()
            },
        ];
        let required = d.t.get("line_numbers_required") == Some(&toml::Val::Bool(true));
        if !required {
            cases.push(PostOptions {
                line_numbers: Some(false),
                ..Default::default()
            });
        }
        for o in &cases {
            let dw = d.with(o).unwrap();
            let q = quantize(&p, &dw).unwrap();
            let (txt, back) = round_trip(&q, &dw).unwrap_or_else(|e| panic!("{name} {o:?}: {e}"));
            assert!(back.len() > 20, "{name} {o:?}");
            if o.line_numbers == Some(false) {
                assert!(!txt.lines().any(|l| l.starts_with('N')), "{name}: {txt}");
            }
            if o.line_numbers == Some(true) {
                assert!(txt.lines().any(|l| l.starts_with('N')), "{name}: {txt}");
            }
            if o.safe_start == Some(false) {
                assert_eq!(dw.assumes_modes, d.lines("safe_start"), "{name}");
                for l in d.lines("safe_start") {
                    assert!(
                        !txt.lines().any(|t| t.contains(l.as_str())),
                        "{name}: `{l}` in {txt}"
                    );
                }
            } else {
                assert!(dw.assumes_modes.is_empty());
            }
        }
        // finer than the control's increment, numbers off where every block is numbered, inch
        let finer = d.with(&PostOptions {
            decimals: Some(d.decimals + 1),
            ..Default::default()
        });
        assert!(matches!(finer, Err(PostError::Unsupported { .. })), "{name}");
        let ffiner = d.with(&PostOptions {
            feed_decimals: Some(d.feed_decimals + 1),
            ..Default::default()
        });
        assert!(matches!(ffiner, Err(PostError::Unsupported { .. })), "{name}");
        let off = d.with(&PostOptions {
            line_numbers: Some(false),
            ..Default::default()
        });
        assert_eq!(off.is_err(), required, "{name}");
        // inch: where the dialect has a cited inch code, the program round-trips in inches with
        // that code and not the mm one; elsewhere it is refused
        let inch = d.with(&PostOptions {
            inch: true,
            ..Default::default()
        });
        let can = !d.s("units_inch").is_empty()
            && !d
                .cites
                .iter()
                .any(|c| c.key == "units_inch" && c.status == "refused");
        assert_eq!(inch.is_ok(), can, "{name}: {inch:?}");
        if let Ok(di) = inch {
            let q = quantize(&p, &di).unwrap();
            assert!(q.inch);
            let (txt, back) = round_trip(&q, &di).unwrap_or_else(|e| panic!("{name} inch: {e}"));
            assert!(back.len() > 20);
            let (mm, inc) = (d.s("units_mm"), d.s("units_inch"));
            assert!(txt.contains(inc) && !txt.contains(mm), "{name}: {txt}");
            // the mm reading of the inch text is refused, and the inch reading of the mm text
            assert!(read(&txt, &d).is_err(), "{name}");
            let qm = quantize(&p, &d).unwrap();
            assert!(read(&print(&qm, &d).unwrap(), &di).is_err(), "{name}");
            // a length's units: 25.4 mm is 1 inch exactly
            assert_eq!(q.mm_per_unit(), (254, 10i64.pow(di.decimals + 1)));
            // the limits are the inch ones: its own decimals allowed, one more refused
            let o = PostOptions {
                inch: true,
                decimals: Some(di.decimals),
                feed_decimals: Some(di.feed_decimals),
                ..Default::default()
            };
            assert!(d.with(&o).is_ok(), "{name}");
            let more = PostOptions {
                feed_decimals: Some(di.feed_decimals + 1),
                ..o
            };
            assert!(d.with(&more).is_err(), "{name}");
        }
    }
    // the control that numbers every block
    let h = Dialect::get("heidenhain").unwrap();
    assert!(h.t.get("line_numbers_required") == Some(&toml::Val::Bool(true)));
}

/// mm to inches exactly: x · 10^k / 25.4 to the nearest, ties to even.
#[test]
fn inch_quantisation_is_exact() {
    assert_eq!(quant_ratio(25.4, 4, 10, 254).unwrap(), 10000);
    assert_eq!(quant_ratio(-25.4, 4, 10, 254).unwrap(), -10000);
    assert_eq!(quant_ratio(1.0, 4, 10, 254).unwrap(), 394); // 0.03937.. in
    assert_eq!(quant_ratio(0.0, 4, 10, 254).unwrap(), 0);
    assert_eq!(quant_ratio(12.7, 0, 10, 254).unwrap(), 0); // 0.5 in: a tie, to even (if exact)
    // agrees with the plain quantiser on mm (num = den)
    for v in [0.1 + 0.2, 1.0 / 3.0, -1.0005, 12345.678, 2.5e-7] {
        assert_eq!(quant_ratio(v, 3, 1, 1).unwrap(), quant(v, 3).unwrap());
    }
}

/// A contour with cutter compensation (wear): on before the lead line, off before the lead-out
/// line. A dialect without cited comp keys and corner behaviour refuses it; one with them
/// prints G41 D / G40 and reads them back as the same events.
fn comp_prog() -> Program {
    Program {
        number: 1,
        title: "comp".into(),
        recs: vec![
            Rec::ToolChange {
                t: 3,
                h: 3,
                name: "flat-10".into(),
            },
            Rec::Spindle {
                rpm: 5000.0,
                cw: true,
            },
            Rec::Rapid([-20.0, -20.0, 5.0]),
            Rec::Line([-20.0, -20.0, -2.0], 300.0),
            Rec::Comp(Some((CompSide::Left, 3))),
            Rec::Line([-10.0, -10.0, -2.0], 800.0),
            Rec::Line([10.0, -10.0, -2.0], 800.0),
            Rec::Comp(None),
            Rec::Line([20.0, -20.0, -2.0], 800.0),
            Rec::Rapid([20.0, -20.0, 5.0]),
        ],
    }
}

#[test]
fn cutter_comp_rules_print_and_read() {
    // a dialect that cites no compensation codes (haas): refused, with the fix
    let haas = Dialect::get("haas").unwrap();
    let q = quantize(&comp_prog(), &haas).unwrap();
    match print(&q, &haas) {
        Err(PostError::Unsupported { what, .. }) => assert!(what.contains("cutter compensation"), "{what}"),
        r => panic!("{r:?}"),
    }
    // every dialect: one that sets and cites the five keys round-trips the events; any other
    // refuses
    for (name, _) in DIALECTS {
        let d = Dialect::get(name).unwrap();
        let q = quantize(&comp_prog(), &d).unwrap();
        let full = ["comp_left", "comp_right", "comp_off", "comp_corner", "comp_entry"]
            .iter()
            .all(|k| !d.s(k).is_empty() && !d.cites.iter().any(|c| c.key == *k && c.status == "refused"));
        if full {
            let (_, back) = round_trip(&q, &d).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(
                back.iter().filter(|m| matches!(m, Motion::Comp(_))).count(),
                2,
                "{name}"
            );
        } else {
            assert!(
                matches!(print(&q, &d), Err(PostError::Unsupported { .. })),
                "{name}"
            );
        }
    }
    // LinuxCNC cites all five (its interpreter's source), the generic Fanuc table NIST IR 6556
    // (RS274/NGC v3, which it restates): posted; Haas cites no corner behaviour: refused
    for name in ["linuxcnc", "fanuc"] {
        let d = Dialect::get(name).unwrap();
        let txt = print(&quantize(&comp_prog(), &d).unwrap(), &d).unwrap();
        assert!(txt.lines().any(|l| l.contains("G41 D3")), "{name}: {txt}");
    }
    let haas = Dialect::get("haas").unwrap();
    assert!(matches!(
        print(&quantize(&comp_prog(), &haas).unwrap(), &haas),
        Err(PostError::Unsupported { .. })
    ));
    // a dialect with the keys (fanuc, cited)
    let d = Dialect::get("fanuc").unwrap();
    let q = quantize(&comp_prog(), &d).unwrap();
    let (txt, back) = round_trip(&q, &d).unwrap();
    assert!(txt.lines().any(|l| l.contains("G41 D3")), "{txt}");
    assert!(txt.lines().any(|l| l.ends_with("G40")), "{txt}");
    assert_eq!(back.iter().filter(|m| matches!(m, Motion::Comp(_))).count(), 2);
    // the rules
    let mut p = comp_prog();
    p.recs[5] = Rec::Arc {
        to: [-10.0, -10.0, -2.0],
        c: [-15.0, -15.0],
        cw: false,
        f: 800.0,
    };
    assert!(quantize(&p, &d).is_err(), "an arc after G41");
    let mut p = comp_prog();
    p.recs.truncate(8);
    p.recs.remove(7);
    assert!(quantize(&p, &d).is_err(), "on at the end");
    let mut p = comp_prog();
    p.recs.insert(6, Rec::Home);
    assert!(quantize(&p, &d).is_err(), "home while on");
}

fn probe_prog() -> Program {
    Program {
        number: 1,
        title: "probe".into(),
        recs: vec![
            Rec::Wcs(0),
            Rec::Rapid([10.0, 20.0, 5.0]),
            Rec::Probe {
                to: [10.0, 20.0, -10.0],
                f: 100.0,
            },
            Rec::Rapid([10.0, 20.0, 5.0]),
            Rec::Line([12.0, 20.0, 5.0], 500.0),
        ],
    }
}

#[test]
fn a_probe_move_posts_only_where_cited_and_round_trips() {
    for name in ["linuxcnc", "grbl"] {
        let d = Dialect::get(name).unwrap();
        let q = quantize(&probe_prog(), &d).unwrap();
        let (txt, back) = round_trip(&q, &d).unwrap();
        assert!(txt.contains("G38.2 X10"), "{name}: {txt}");
        // after the probe every axis and the motion are written again
        let after = txt.lines().skip_while(|l| !l.contains("G38.2")).nth(1).unwrap();
        assert!(
            after.contains("G0") && after.contains('X') && after.contains('Y') && after.contains('Z'),
            "{name}: {after}"
        );
        assert!(back.iter().any(|m| matches!(m, Motion::Probe(..))));
    }
    for name in ["fanuc", "haas", "haas-hsm", "siemens"] {
        let d = Dialect::get(name).unwrap();
        let q = quantize(&probe_prog(), &d).unwrap();
        match print(&q, &d) {
            Err(PostError::Unsupported { what, .. }) => {
                assert!(what.contains("probe move"), "{name}: {what}")
            }
            other => panic!("{name}: {other:?}"),
        }
    }
}

#[test]
fn haas_writes_the_inspection_plus_macros_and_reads_them_back() {
    let p = Program {
        number: 1,
        title: "probe".into(),
        recs: vec![
            Rec::Wcs(0),
            Rec::ToolChange {
                t: 20,
                h: 20,
                name: "probe".into(),
            },
            Rec::Rapid([-40.0, 20.0, 100.0]),
            Rec::ProbeOn(true),
            Rec::ProbeProtected {
                to: [-40.0, 20.0, -8.0],
                f: 3000.0,
            },
            Rec::ProbeSurface {
                axis: 0,
                at: -50.0,
                q: 10.0,
                wcs: Some(54),
            },
            Rec::ProbeProtected {
                to: [-40.0, 20.0, 100.0],
                f: 3000.0,
            },
            Rec::ProbeOn(false),
            Rec::Home,
            Rec::Rapid([0.0, 0.0, 100.0]),
        ],
    };
    // the off macro's rules: a home return next, no tool change while on
    let mut no_home = p.clone();
    no_home.recs.retain(|r| *r != Rec::Home);
    let mut change = p.clone();
    change.recs.insert(
        4,
        Rec::ToolChange {
            t: 1,
            h: 1,
            name: "x".into(),
        },
    );
    for (bad, want) in [(no_home, "not a home return"), (change, "tool change while")] {
        match quantize(&bad, &Dialect::get("haas").unwrap()) {
            Err(PostError::Unsupported { what, .. }) => assert!(what.contains(want), "{what}"),
            other => panic!("{other:?}"),
        }
    }
    let d = Dialect::get("haas").unwrap();
    let q = quantize(&p, &d).unwrap();
    let (txt, back) = round_trip(&q, &d).unwrap();
    for want in [
        "G65 P9832",
        "G65 P9810 X-40. Y20. Z-8. F3000.",
        "G65 P9811 X-50. Q10. S1",
        "G65 P9833",
    ] {
        assert!(txt.contains(want), "{want}: {txt}");
    }
    assert!(back.contains(&Motion::ProbeSurface {
        axis: 0,
        at: -50000,
        q: 10000,
        wcs: Some(54)
    }));
    // after the probe is switched off, Z goes home
    let after = txt.lines().skip_while(|l| !l.contains("P9833")).nth(1).unwrap();
    assert!(after.contains("G28"), "{after}");
    // a control with no cited macros refuses each
    let f = Dialect::get("fanuc").unwrap();
    let qf = quantize(&p, &f).unwrap();
    match print(&qf, &f) {
        Err(PostError::Unsupported { what, .. }) => assert!(what.contains("probe_on"), "{what}"),
        other => panic!("{other:?}"),
    }
}

/// A built-in's table under a name of the user's own.
fn shop(src: &str, name: &str) -> String {
    let line = src
        .lines()
        .find(|l| l.trim_start().starts_with("name ="))
        .unwrap();
    src.replacen(line, &format!("name = \"{name}\""), 1)
}

#[test]
fn a_users_post_is_read_as_data_and_round_trips() {
    for (n, src) in DIALECTS {
        let d = Dialect::user(&shop(src, &format!("shop-{n}"))).unwrap_or_else(|e| panic!("{n}: {e:?}"));
        assert!(d.user && !Dialect::get(n).unwrap().user);
        let txt = check_user(&d).unwrap_or_else(|e| panic!("{n}: {e}"));
        // the same text as the built-in it copies (its name is in no template)
        let b = Dialect::get(n).unwrap();
        assert_eq!(txt, check_user(&b).unwrap(), "{n}");
    }
}

#[test]
fn a_users_post_is_sandboxed() {
    let src = DIALECTS[0].1;
    // a built-in's name
    assert!(matches!(Dialect::user(src), Err(PostError::Dialect(w)) if w.contains("built-in")));
    assert!(
        matches!(Dialect::user(&shop(src, "brother")), Err(PostError::Dialect(w)) if w.contains("built-in"))
    );
    let mine = shop(src, "shop");
    // a key no post reads
    let k = mine.replacen("[dialect]\n", "[dialect]\nrun = \"rm -rf /\"\n", 1);
    assert!(matches!(Dialect::user(&k), Err(PostError::Dialect(w)) if w.contains("`run` is not a post key")));
    // a placeholder no post fills
    let h = mine.replacen(
        "tool_change = [\"T{t} M06\"]",
        "tool_change = [\"T{t} M06 {env}\"]",
        1,
    );
    assert_ne!(h, mine);
    assert!(matches!(Dialect::user(&h), Err(PostError::Dialect(w)) if w.contains("{env}")));
    // too big
    let big = format!("{mine}\n#{}\n", "x".repeat(USER_MAX));
    assert!(matches!(Dialect::user(&big), Err(PostError::Dialect(w)) if w.contains("bytes")));
    // a post whose text does not read back as its program is refused by its check: its
    // spindle stop written as the flood coolant's code
    let m = mine.replacen("spindle_stop = \"M05\"", "spindle_stop = \"M08\"", 1);
    assert_ne!(m, mine);
    let d = Dialect::user(&m).unwrap();
    assert!(check_user(&d).is_err(), "{:?}", check_user(&d));
}

#[test]
fn docs_posts_md_names_every_key_and_placeholder() {
    let doc = include_str!("../../../docs/posts.md");
    let (keys, holes) = builtin_words();
    for k in keys.iter().filter(|k| k.as_str() != "cite") {
        assert!(
            doc.contains(&format!("`{k}`")),
            "docs/posts.md does not name the key `{k}`"
        );
    }
    for h in holes {
        assert!(
            doc.contains(&format!("`{{{h}}}`")),
            "docs/posts.md does not name the placeholder {{{h}}}"
        );
    }
}

/// `print_mapped` writes `print`'s text byte for byte, and says where each record begins: in
/// order, one per record and one past the last, a record's output on the lines from its start
/// to the next's (a comment's text on its first line, a tool change's T word in its lines).
#[test]
fn print_mapped_maps_each_record_to_its_lines() {
    for (name, _) in DIALECTS {
        let d = Dialect::get(name).unwrap();
        let mut p = prog_for(&d, false);
        p.recs.insert(0, Rec::Comment("mapped here".into()));
        if !d.lines("retract_home").is_empty() {
            p.recs.push(Rec::Home);
        }
        let q = quantize(&p, &d).unwrap();
        let (txt, starts) = print_mapped(&q, &d).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(txt, print(&q, &d).unwrap(), "{name}");
        assert_eq!(starts.len(), q.recs.len() + 1, "{name}");
        assert!(starts.windows(2).all(|w| w[0] <= w[1]), "{name}: {starts:?}");
        let lines: Vec<&str> = txt.lines().collect();
        assert!(*starts.last().unwrap() <= lines.len() + 1, "{name}");
        for (i, r) in q.recs.iter().enumerate() {
            let own = &lines[starts[i] - 1..starts[i + 1] - 1];
            match r {
                // (a dialect that writes no comments, Mach4's, writes nothing for it)
                QRec::Comment(c) if c == "mapped here" && txt.contains("mapped here") => {
                    assert!(
                        own.first().is_some_and(|l| l.contains("mapped here")),
                        "{name}: {own:?}"
                    );
                }
                QRec::Comment(c) if c == "mapped here" => assert!(own.is_empty(), "{name}: {own:?}"),
                QRec::ToolChange { t, .. } => {
                    // a T word, or (GRBL: changed by hand) the comment naming the tool
                    assert!(
                        own.iter()
                            .any(|l| l.contains(&format!("T{t}")) || l.contains(&format!("TOOL {t}"))),
                        "{name} T{t}: {own:?}"
                    );
                }
                _ => {}
            }
        }
    }
}

/// `quantize_mapped` says where each record went: one for one, but a record the dialect writes
/// as nothing (Heidenhain's `Wcs(0)`: it has no work offset word) maps to the next one written,
/// and the records after it still map to their own.
#[test]
fn quantize_mapped_maps_a_dropped_record_to_the_next() {
    for name in ["fanuc", "heidenhain"] {
        let d = Dialect::get(name).unwrap();
        let mut p = prog_for(&d, false);
        p.recs.insert(0, Rec::Wcs(0));
        p.recs.insert(1, Rec::Comment("after the offset".into()));
        let (q, map) = quantize_mapped(&p, &d).unwrap();
        assert_eq!(q, quantize(&p, &d).unwrap(), "{name}");
        assert_eq!(map.len(), p.recs.len() + 1, "{name}");
        assert_eq!(*map.last().unwrap(), q.recs.len(), "{name}");
        // the map a reader expects: each record where the next written one goes, Heidenhain's
        // `Wcs(0)` written as nothing
        let drops = |r: &Rec| name == "heidenhain" && matches!(r, Rec::Wcs(0));
        let mut want = vec![];
        let mut at = 0;
        for r in &p.recs {
            want.push(at);
            if !drops(r) {
                at += 1;
            }
        }
        want.push(at);
        assert_eq!(map, want, "{name}");
        assert_eq!(q.recs.len(), at, "{name}");
        assert!(
            name != "heidenhain" || map[0] == map[1],
            "{name}: the offset written as nothing"
        );
        assert!(
            matches!(&q.recs[map[1]], QRec::Comment(c) if c == "after the offset"),
            "{name}"
        );
    }
}
