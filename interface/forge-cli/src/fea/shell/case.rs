//! Linear static shell cases in global mm, N coordinates.
use super::super::{Fields, force_vector, string};
use forge_lang::syntax::ExprKind;
use forge_math::{Point3, Vec3};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
};

pub(in crate::fea) struct Case {
    name: String,
    fixed: Vec<String>,
    forces: Vec<(String, Vec3)>,
}

fn map<'a>(v: &'a ExprKind, label: &str) -> Result<Fields<'a>, String> {
    let ExprKind::Map(entries) = v else {
        return Err(format!("{label} requires a map"));
    };
    let mut fields = BTreeMap::new();
    for (name, value) in entries {
        if fields.insert(name.as_str(), &value.kind).is_some() {
            return Err(format!("duplicate {label} field {name}"));
        }
    }
    Ok(fields)
}

pub(in crate::fea) fn parse(value: Option<&ExprKind>) -> Result<Vec<Case>, String> {
    let Some(value) = value else { return Ok(vec![]) };
    let mut cases = Vec::new();
    for (name, declaration) in map(value, "static_cases")? {
        if name.len() > 70 || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
            return Err(format!("invalid static case name {name}"));
        }
        let mut fields = map(declaration, name)?;
        let Some(ExprKind::List(supports)) = fields.remove("fixed_translations") else {
            return Err(format!("{name} requires a fixed_translations list"));
        };
        let fixed = supports
            .iter()
            .map(|v| string(&v.kind))
            .collect::<Result<Vec<_>, _>>()?;
        let Some(ExprKind::List(loads)) = fields.remove("rim_forces") else {
            return Err(format!("{name} requires a rim_forces list"));
        };
        if let Some(k) = fields.keys().next() {
            return Err(format!("unknown case field {k}"));
        }
        if fixed.is_empty() || loads.is_empty() {
            return Err(format!("{name} requires supports and loads"));
        }
        let mut forces = Vec::new();
        for load in loads {
            let mut props = map(&load.kind, "rim force")?;
            let on = string(props.remove("on").ok_or("rim force requires on")?)?;
            let total = force_vector(
                props.remove("total_n").ok_or("rim force requires total_n")?,
                "total_n",
            )?;
            if let Some(k) = props.keys().next() {
                return Err(format!("unknown rim force field {k}"));
            }
            if total == Vec3::ZERO {
                return Err(format!("{name} has a zero rim force on {on}"));
            }
            forces.push((on, total));
        }
        cases.push(Case {
            name: name.into(),
            fixed,
            forces,
        });
    }
    if cases.is_empty() {
        return Err("static_cases requires at least one case".into());
    }
    Ok(cases)
}

impl Case {
    pub(super) fn targets(&self) -> impl Iterator<Item = &String> {
        self.fixed.iter().chain(self.forces.iter().map(|(s, _)| s))
    }
}

fn set_name(target: &str) -> String {
    if target == "@outer" {
        "OUTER".into()
    } else {
        format!("CUT_{target}")
    }
}

// Retain low-order terms when opposing loads or moments cancel.
#[derive(Default)]
struct Sum {
    sum: [f64; 3],
    correction: [f64; 3],
}

impl Sum {
    fn add(&mut self, v: Vec3) {
        for (i, x) in [v.x, v.y, v.z].into_iter().enumerate() {
            let a = self.sum[i];
            let next = a + x;
            self.correction[i] += if a.abs() >= x.abs() {
                (a - next) + x
            } else {
                (x - next) + a
            };
            self.sum[i] = next;
        }
    }

    fn value(&self) -> Vec3 {
        Vec3::new(
            self.sum[0] + self.correction[0],
            self.sum[1] + self.correction[1],
            self.sum[2] + self.correction[2],
        )
    }
}

// Each physical loop is closed independently. A named group can contain several
// disjoint rims, so its exported node ordering cannot define the physical edges.
pub(super) fn prepare(
    cases: &[Case],
    selected: Option<&str>,
    points: &[Point3],
    sets: &[(String, Vec<u32>)],
    loop_count: usize,
    report: &mut String,
) -> Result<String, String> {
    prepare_with_sets(cases, selected, points, sets, loop_count, report, |target| {
        Ok(set_name(target))
    })
}

pub(in crate::fea) fn prepare_with_sets(
    cases: &[Case],
    selected: Option<&str>,
    points: &[Point3],
    sets: &[(String, Vec<u32>)],
    loop_count: usize,
    report: &mut String,
    resolve: impl Fn(&str) -> Result<String, String>,
) -> Result<String, String> {
    if let Some(name) = selected
        && !cases.iter().any(|c| c.name == name)
    {
        return Err(format!("unknown static case {name}"));
    }
    let mut cards = String::new();
    if cases.is_empty() {
        return Ok(cards);
    }
    let groups: BTreeMap<_, _> = sets.iter().map(|(name, ids)| (name.as_str(), ids)).collect();
    let mut length = BTreeMap::<u32, f64>::new();
    for (_, rim) in &sets[..loop_count] {
        for (&a, &b) in rim.iter().zip(rim.iter().cycle().skip(1)) {
            let half = 0.5 * points[a as usize].distance(points[b as usize]);
            if !half.is_finite() || half <= 0. {
                return Err("invalid shell rim edge length".into());
            }
            *length.entry(a).or_default() += half;
            *length.entry(b).or_default() += half;
        }
    }
    for case in cases {
        let emit = selected == Some(case.name.as_str());
        let mut fixed = BTreeSet::new();
        if emit {
            cards.push_str("*BOUNDARY\n");
        }
        for target in &case.fixed {
            let set = resolve(target)?;
            let ids = groups
                .get(set.as_str())
                .ok_or_else(|| format!("missing support {target}"))?;
            for &v in *ids {
                if !fixed.insert(v) {
                    return Err(format!("overlapping supports on {target} in {}", case.name));
                }
            }
            if emit {
                writeln!(cards, "{set}, 1, 3").unwrap();
            }
        }
        let mut nodal = BTreeMap::<u32, Sum>::new();
        let mut rim_forces = BTreeMap::<&str, Sum>::new();
        let mut expected = Sum::default();
        let mut scale = Vec3::ZERO;
        for (target, f) in &case.forces {
            rim_forces.entry(target).or_default().add(*f);
            expected.add(*f);
            scale = Vec3::new(
                scale.x.max(f.x.abs()),
                scale.y.max(f.y.abs()),
                scale.z.max(f.z.abs()),
            );
        }
        let mut loaded = BTreeSet::new();
        writeln!(report, "static case {}", case.name).unwrap();
        for (target, sum) in rim_forces {
            let total = sum.value();
            let set = resolve(target)?;
            let ids = groups
                .get(set.as_str())
                .ok_or_else(|| format!("missing load target {target}"))?;
            let mut perimeter = 0.;
            for &v in *ids {
                if fixed.contains(&v) {
                    return Err(format!(
                        "rim force on restrained node in {target} in {}",
                        case.name
                    ));
                }
                perimeter += length.get(&v).ok_or("load target off shell boundary")?;
            }
            if !perimeter.is_finite() || perimeter <= 0. {
                return Err(format!("invalid perimeter of {target}"));
            }
            loaded.insert(set);
            let mut actual = Sum::default();
            for &v in *ids {
                let f = total * (length[&v] / perimeter);
                actual.add(f);
                nodal.entry(v).or_default().add(f);
            }
            let actual = actual.value();
            if !total.is_finite()
                || !actual.is_finite()
                || [(actual.x, total.x), (actual.y, total.y), (actual.z, total.z)]
                    .iter()
                    .any(|&(a, b)| (a - b).abs() > 1e-10 * b.abs())
            {
                return Err(format!("unrepresentable rim force on {target}"));
            }
            writeln!(report, "  loaded rim {target} {perimeter:.8} mm").unwrap();
        }
        let mut force = Sum::default();
        let mut moment = Sum::default();
        if emit {
            cards.push_str("*STEP\n*STATIC\n");
        }
        let mut started_loads = false;
        let mut field = String::new();
        for (v, sum) in nodal {
            let mut f = sum.value();
            for (i, value) in [&mut f.x, &mut f.y, &mut f.z].into_iter().enumerate() {
                if *value == 0. {
                    continue;
                }
                field.clear();
                super::ccx::write_real(&mut field, *value)?;
                *value = field.parse().map_err(|_| "invalid serialized rim force")?;
                if emit {
                    if !started_loads {
                        cards.push_str("*CLOAD\n");
                        started_loads = true;
                    }
                    writeln!(cards, "{}, {}, {field}", v + 1, i + 1).unwrap();
                }
            }
            force.add(f);
            moment.add(points[v as usize].to_vec().cross(f));
        }
        let force = force.value();
        let moment = moment.value();
        let expected = expected.value();
        for (a, b, s) in [
            (force.x, expected.x, scale.x),
            (force.y, expected.y, scale.y),
            (force.z, expected.z, scale.z),
        ] {
            let tolerance = if b == 0. { 1e-10 * s } else { 1e-10 * b.abs() };
            if !b.is_finite() || (a - b).abs() > tolerance {
                return Err(format!(
                    "combined rim forces lose their resultant in {}",
                    case.name
                ));
            }
        }
        if !force.is_finite() || !moment.is_finite() {
            return Err(format!("nonfinite resultant in {}", case.name));
        }
        writeln!(
            report,
            "  resultant N ({:.12e}, {:.12e}, {:.12e})\n  moment about origin N mm ({:.12e}, {:.12e}, {:.12e})",
            force.x, force.y, force.z, moment.x, moment.y, moment.z
        )
        .unwrap();
        if emit {
            for set in loaded {
                writeln!(cards, "*NODE PRINT, NSET={set}\nU").unwrap();
            }
            for target in &case.fixed {
                writeln!(cards, "*NODE PRINT, NSET={},TOTALS=ONLY\nRF", resolve(target)?).unwrap();
            }
            cards.push_str("*END STEP\n");
        }
    }
    Ok(cards)
}
