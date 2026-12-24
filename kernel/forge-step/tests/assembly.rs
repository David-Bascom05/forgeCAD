//! Where a file's assembly puts its solids, and how much of one is followed. (Next-assembly uses,
//! nested, turned and repeated: forge-asm's tests/step.rs, on its own writer's files.)
use forge_math::{Frame, Point2};
use forge_ops::{Profile, extrude};
use forge_step::{Limits, Options, export, import};

/// A 10 x 20 x 5 block's file, `extra` after its records; `rep` and `ctx` in it stand for the
/// block's shape representation and its context.
fn with(extra: &str) -> String {
    let profile = Profile {
        plane: Frame::WORLD,
        loops: vec![Profile::rectangle(Point2::new(0.0, 0.0), 10.0, 20.0, 0)],
    };
    let t = export(&extrude(&profile, 5.0, 1).unwrap(), &Options::default())
        .unwrap()
        .text;
    let rep = t
        .lines()
        .find(|l| l.contains("=ADVANCED_BREP_SHAPE_REPRESENTATION("))
        .unwrap();
    let id = rep.split('=').next().unwrap();
    let ctx = &rep[rep.rfind('#').unwrap()..rep.rfind(')').unwrap()];
    let extra = extra.replace("rep", id).replace("ctx", ctx);
    t.replacen("ENDSEC;\nEND-ISO", &format!("{extra}ENDSEC;\nEND-ISO"), 1)
}

/// Each placed solid's box, rounded. Err where a placement is not read or the copies are too many.
fn placed(t: &str) -> Result<Vec<[f64; 6]>, &'static str> {
    let imp = import(t.as_bytes(), &Limits::default()).expect("reads");
    if imp.stats.incomplete_placements {
        return Err("not all placed");
    }
    imp.copies_fit()?;
    let round = |x: f64| (x * 1e3).round() / 1e3;
    let mut boxes = Vec::new();
    for o in &imp.occurrences {
        let solid = imp.solids.iter().find(|s| s.entity == o.solid).expect("read");
        let mut b = [f64::MAX, f64::MAX, f64::MAX, f64::MIN, f64::MIN, f64::MIN];
        for v in &solid.body.vertices {
            let p = o.frame.point_to_world(v.point);
            for (k, x) in [p.x, p.y, p.z].into_iter().enumerate() {
                b[k] = b[k].min(round(x));
                b[k + 3] = b[k + 3].max(round(x));
            }
        }
        boxes.push(b);
    }
    Ok(boxes)
}

const PLACES: &str = "#9001=CARTESIAN_POINT('',(0.,0.,0.));\n#9002=CARTESIAN_POINT('',(1.,0.,2.));\n\
    #9003=DIRECTION('',(0.,0.,1.));\n#9004=DIRECTION('',(0.,1.,0.));\n\
    #9005=AXIS2_PLACEMENT_3D('',#9001,$,$);\n#9006=AXIS2_PLACEMENT_3D('',#9002,#9003,#9004);\n\
    #9007=REPRESENTATION_MAP(#9005,rep);\n#9008=MAPPED_ITEM('',#9007,#9005);\n\
    #9009=MAPPED_ITEM('',#9007,#9006);\n";
const PRODUCT: &str = "#9020=PRODUCT_DEFINITION_SHAPE('','',#9021);\n\
    #9021=PRODUCT_DEFINITION('top','',#9022,#9022);\n#9022=PRODUCT_DEFINITION_FORMATION('','',#9023);\n\
    #9023=PRODUCT('top','top','',());\n#9024=SHAPE_DEFINITION_REPRESENTATION(#9020,#9030);\n";

/// Without the block's own product, so that only the map says where it stands.
fn mapped(items: &str, ctx: &str) -> String {
    let t = with(&format!(
        "{PLACES}{PRODUCT}#9030=SHAPE_REPRESENTATION('',({items}),{ctx});\n"
    ));
    let own = t
        .lines()
        .find(|l| l.contains("=SHAPE_DEFINITION_REPRESENTATION(") && !l.starts_with("#9024"))
        .unwrap()
        .to_string();
    t.replace(&own, "")
}

#[test]
fn a_mapped_shape_stands_where_each_use_puts_it() {
    let t = mapped("#9008,#9009", "ctx");
    // a quarter turn about z, then (1, 0, 2)
    assert_eq!(
        placed(&t).expect("placed"),
        [
            [-19.0, 0.0, 2.0, 1.0, 10.0, 7.0],
            [0.0, 0.0, 0.0, 10.0, 20.0, 5.0]
        ]
    );
    // as products: the second a part of the block's shape, used where the item puts it
    let imp = import(t.as_bytes(), &Limits::default()).expect("reads");
    let top = imp.products.iter().find(|p| p.top).expect("a top");
    assert_eq!((top.solids.len(), top.uses.len()), (1, 1));
    let part = &imp.products[top.uses[0].child];
    assert_eq!((&part.solids, part.uses.len()), (&top.solids, 0));
}

#[test]
fn a_placement_counts_in_its_own_unit() {
    let cm = "#9040=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.CENTI.,.METRE.));\n\
        #9041=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#9040))REPRESENTATION_CONTEXT('',''));\n";
    let t = mapped("#9009", "#9041").replacen("#9030=", &format!("{cm}#9030="), 1);
    assert_eq!(
        placed(&t).expect("placed"),
        [[-10.0, 0.0, 20.0, 10.0, 10.0, 25.0]]
    );
}

#[test]
fn a_placement_not_read_is_refused_unless_it_places_nothing() {
    // the second use's axes gone
    let t = mapped("#9008,#9009", "ctx").replace("#9006=AXIS2_PLACEMENT_3D", "#9006=OTHER");
    assert!(placed(&t).is_err());
    // a representation mapped into itself
    let t = mapped("#9008,#9010", "ctx").replacen(
        "#9030=",
        "#9010=MAPPED_ITEM('',#9011,#9006);\n#9011=REPRESENTATION_MAP(#9005,#9030);\n#9030=",
        1,
    );
    assert!(placed(&t).is_err());
    // a part with no solid (a drawing's border, a point) used with no placement
    let part = "#9050=PRODUCT_DEFINITION('note','',#9022,#9022);\n\
        #9051=NEXT_ASSEMBLY_USAGE_OCCURRENCE('','','',#9021,#9050,$);\n";
    let t = mapped("#9008", "ctx").replacen("#9030=", &format!("{part}#9030="), 1);
    assert_eq!(placed(&t).expect("placed").len(), 1);
}

/// `n` representations from `#9100`, each mapping the next twice; `last` is what the last lists.
fn doubling(n: usize, last: &str) -> String {
    let mut t = String::new();
    for k in 0..n {
        let (rep, next) = (9100 + 10 * k, 9110 + 10 * k);
        t += &format!(
            "#{rep}=SHAPE_REPRESENTATION('',(#{},#{}),ctx);\n#{}=REPRESENTATION_MAP(#9005,#{next});\n\
             #{}=MAPPED_ITEM('',#{},#9005);\n#{}=MAPPED_ITEM('',#{},#9006);\n",
            rep + 2,
            rep + 3,
            rep + 1,
            rep + 2,
            rep + 1,
            rep + 3,
            rep + 1,
        );
    }
    t + &format!("#{}=SHAPE_REPRESENTATION('',({last}),ctx);\n", 9100 + 10 * n)
}

/// `n` products from `#9500`, each using the next twice, all but the top without a placement.
fn doubling_products(n: usize) -> String {
    let mut t = String::from("#9500=PRODUCT_DEFINITION('','',#9022,#9022);\n");
    for k in 0..n {
        let d = 9500 + 5 * k;
        t += &format!(
            "#{}=PRODUCT_DEFINITION('','',#9022,#9022);\n\
             #{}=NEXT_ASSEMBLY_USAGE_OCCURRENCE('','','',#{d},#{},$);\n\
             #{}=NEXT_ASSEMBLY_USAGE_OCCURRENCE('','','',#{d},#{},$);\n",
            d + 5,
            d + 1,
            d + 5,
            d + 2,
            d + 5,
        );
    }
    t
}

#[test]
fn an_assembly_that_doubles_without_solids_is_not_walked() {
    // 2^15 uses of nothing at each of 200 mapped items, then 2^60 of a product with no solid
    let items = ["#9008"]
        .into_iter()
        .chain(["#9013"; 200])
        .collect::<Vec<_>>()
        .join(",");
    let empty = format!(
        "#9012=REPRESENTATION_MAP(#9005,#9100);\n#9013=MAPPED_ITEM('',#9012,#9005);\n{}",
        doubling(15, "")
    );
    let t = with(&format!(
        "{PLACES}{PRODUCT}{empty}{}#9490=NEXT_ASSEMBLY_USAGE_OCCURRENCE('','','',#9021,#9500,$);\n\
         #9030=SHAPE_REPRESENTATION('',({items}),ctx);\n",
        doubling_products(60)
    ));
    let imp = import(t.as_bytes(), &Limits::default()).expect("reads");
    assert!(!imp.stats.incomplete_placements);
    assert_eq!(imp.occurrences.iter().filter(|o| &*o.path[0] == "top").count(), 1);
}

#[test]
fn copies_are_refused_before_they_are_made() {
    // 2^15 uses of the block, five times: some 100 entities and points each
    let many = |items: &str| {
        let maps = format!(
            "#9012=REPRESENTATION_MAP(#9005,#9100);\n#9013=MAPPED_ITEM('',#9012,#9005);\n{}",
            doubling(15, "BLOCK")
        );
        let t = mapped(items, "ctx").replacen("#9030=", &format!("{maps}#9030="), 1);
        let block = t
            .lines()
            .find(|l| l.contains("=MANIFOLD_SOLID_BREP("))
            .unwrap()
            .split('=')
            .next()
            .unwrap()
            .to_string();
        let ctx = t.lines().find(|l| l.starts_with("#9030=")).unwrap();
        let ctx = ctx[ctx.rfind('#').unwrap()..ctx.rfind(')').unwrap()].to_string();
        t.replace("BLOCK", &block).replace("ctx", &ctx)
    };
    let imp = import(many("#9013").as_bytes(), &Limits::default()).expect("reads");
    assert_eq!(imp.occurrences.len(), 1 << 15);
    let imp = import(many(&["#9013"; 5].join(",")).as_bytes(), &Limits::default()).expect("reads");
    assert!(!imp.stats.incomplete_placements && imp.occurrences.len() == 5 << 15);
    assert!(imp.copies_fit().is_err(), "too many copies");
    // and the walk itself stops
    let e = import(many(&["#9013"; 200].join(",")).as_bytes(), &Limits::default())
        .err()
        .expect("refused");
    assert!(e.to_string().contains("too many uses"), "{e}");
}

#[test]
fn a_product_used_many_times_is_read_once() {
    // a part whose shape is 2000 linked representations, used 5000 times under a long name
    let mut t = String::from(
        "#9500=PRODUCT_DEFINITION('','',#9501,#9022);\n#9501=PRODUCT_DEFINITION_FORMATION('','',#9502);\n\
         #9503=PRODUCT_DEFINITION_SHAPE('','',#9500);\n#9504=SHAPE_DEFINITION_REPRESENTATION(#9503,#20000);\n",
    );
    t += &format!("#9502=PRODUCT('p','{}','',());\n", "n".repeat(100_000));
    for k in 0..2000 {
        let (rep, at) = (20000 + k, 23000 + k);
        t += &format!("#{rep}=SHAPE_REPRESENTATION('',(),ctx);\n");
        let next = if k == 1999 {
            "rep".into()
        } else {
            format!("#{}", rep + 1)
        };
        t += &format!("#{at}=SHAPE_REPRESENTATION_RELATIONSHIP('','',#{rep},{next});\n");
    }
    t += "#9505=(REPRESENTATION_RELATIONSHIP('','',#20000,#9030)\
          REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#9506)SHAPE_REPRESENTATION_RELATIONSHIP());\n\
          #9506=ITEM_DEFINED_TRANSFORMATION('','',#9005,#9006);\n";
    for k in 0..5000 {
        let id = 30000 + 3 * k;
        t += &format!(
            "#{id}=NEXT_ASSEMBLY_USAGE_OCCURRENCE('','','',#9021,#9500,$);\n\
             #{}=PRODUCT_DEFINITION_SHAPE('','',#{id});\n\
             #{}=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#9505,#{});\n",
            id + 1,
            id + 2,
            id + 1
        );
    }
    let t = mapped("", "ctx").replacen("#9030=", &format!("{t}#9030="), 1);
    let (rep, ctx) = {
        let l = t
            .lines()
            .find(|l| l.contains("=ADVANCED_BREP_SHAPE_REPRESENTATION("))
            .unwrap();
        (
            l.split('=').next().unwrap().to_string(),
            l[l.rfind('#').unwrap()..l.rfind(')').unwrap()].to_string(),
        )
    };
    let t = t
        .replace(",ctx)", &format!(",{ctx})"))
        .replace(",rep)", &format!(",{rep})"));
    let imp = import(t.as_bytes(), &Limits::default()).expect("reads");
    assert!(!imp.stats.incomplete_placements);
    assert_eq!(imp.occurrences.len(), 5000);
    let (a, b) = (&imp.occurrences[0].path, &imp.occurrences[4999].path);
    assert_eq!(a[1].len(), 256);
    assert!(std::sync::Arc::ptr_eq(&a[1], &b[1]), "one name, shared");
}

#[test]
fn long_names_used_many_times_are_refused() {
    // the doubling products again, the last one the block's: 2^n uses under paths of n + 1 names
    let uses = |n: usize, name: &str| {
        let mut t = doubling_products(n).replace("#9022,#9022", "#9481,#9022");
        t += &format!(
            "#9481=PRODUCT_DEFINITION_FORMATION('','',#9482);\n#9482=PRODUCT('p','{name}','',());\n"
        );
        t += &format!(
            "#9483=PRODUCT_DEFINITION_SHAPE('','',#{});\n#9484=SHAPE_DEFINITION_REPRESENTATION(#9483,rep);\n",
            9500 + 5 * n
        );
        // (`rep` relates to itself, which places a use where it stands)
        t += "#9498=ITEM_DEFINED_TRANSFORMATION('','',#9005,#9005);\n\
              #9499=(REPRESENTATION_RELATIONSHIP('','',rep,rep)\
              REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#9498)SHAPE_REPRESENTATION_RELATIONSHIP());\n";
        for k in 0..n {
            for u in [9501 + 5 * k, 9502 + 5 * k] {
                let at = 40000 + 2 * u;
                t += &format!(
                    "#{at}=PRODUCT_DEFINITION_SHAPE('','',#{u});\n\
                     #{}=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#9499,#{at});\n",
                    at + 1
                );
            }
        }
        import(with(&format!("{PLACES}{t}")).as_bytes(), &Limits::default())
    };
    let imp = uses(12, "é").expect("reads");
    assert!(!imp.stats.incomplete_placements);
    assert_eq!(
        imp.occurrences.iter().filter(|o| o.path.len() == 13).count(),
        1 << 12
    );
    // cut in bytes, between letters
    let imp = uses(1, &format!("x{}", "é".repeat(5000))).expect("reads");
    assert_eq!(imp.occurrences[0].path[0].len(), 255);
    let e = uses(15, &"é".repeat(5000)).err().expect("refused");
    assert!(e.to_string().contains("names come to too much"), "{e}");
}
