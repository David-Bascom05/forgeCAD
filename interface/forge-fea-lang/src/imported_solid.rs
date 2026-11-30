//! Geometrically bind a constant-section STEP solid without relying on entity IDs.
use crate::imported_plate::{self, Bore, Plate};
use forge_geom::Surface;
use forge_math::{Frame, Point2, Point3, UnitVec3, Vec3, tol};
use forge_topo::{Body, FaceId, mass::MassProps};

pub(crate) struct Prism {
    // Frame starts at the bottom cap, with +Z pointing toward the positive cap.
    pub frame: Frame,
    pub thickness: f64,
    pub corners: [Point2; 4],
    pub sides: [FaceId; 4],
    pub caps: [FaceId; 2],
    pub bores: Vec<Bore>,
}

enum Selector {
    Side(UnitVec3),
    Cap(UnitVec3),
    Bore(Point3),
}

impl Selector {
    fn parse(source: &str) -> Result<Self, String> {
        let invalid =
            || format!("invalid selector {source}; use side(nx,ny,nz), cap(nx,ny,nz) or bore(x,y,z)");
        let (kind, tuple) = source.trim().split_once('(').ok_or_else(invalid)?;
        let mut words = tuple.strip_suffix(')').ok_or_else(invalid)?.split(',');
        let mut values = [0.; 3];
        for value in &mut values {
            *value = words
                .next()
                .and_then(|word| word.trim().parse::<f64>().ok())
                .filter(|number| number.is_finite())
                .ok_or_else(invalid)?;
        }
        if words.next().is_some() {
            return Err(invalid());
        }
        let [x, y, z] = values;
        match kind.trim() {
            "side" | "cap" => {
                let n = Vec3::new(x, y, z).normalize().ok_or_else(invalid)?;
                if kind.trim() == "side" {
                    Ok(Self::Side(n))
                } else {
                    Ok(Self::Cap(n))
                }
            }
            "bore" => Ok(Self::Bore(Point3::new(x, y, z))),
            _ => Err(invalid()),
        }
    }

    fn matches(&self, prism: &Prism, body: &Body) -> Vec<FaceId> {
        match self {
            Self::Side(direction) | Self::Cap(direction) => (if matches!(self, Self::Side(_)) {
                prism.sides.as_slice()
            } else {
                prism.caps.as_slice()
            })
            .iter()
            .copied()
            .filter(|&id| {
                let face = body.face(id);
                let Surface::Plane(plane) = face.surface else {
                    unreachable!("certified prism side")
                };
                let normal = if face.same_sense {
                    plane.frame.z()
                } else {
                    -plane.frame.z()
                };
                normal.dot(*direction) > 0. && normal.cross(*direction).length() <= tol::ANGULAR
            })
            .collect(),
            Self::Bore(center) => prism
                .bores
                .iter()
                .filter(|bore| bore.center.distance(*center) <= tol::LINEAR)
                .map(|bore| bore.side)
                .collect(),
        }
    }
}

impl Prism {
    fn new(plate: Plate) -> Self {
        let frame = Frame::from_z(
            plate.frame.origin - plate.frame.z() * plate.thickness,
            plate.frame.z(),
        );
        let [a, b, c, d] = plate.perimeter.map(|(v, _)| frame.point_to_local(v));
        let points = [a, b, c, d].map(|p| Point2::new(p.x, p.y));
        let ccw = (points[1] - points[0]).cross(points[3] - points[0]) > 0.;
        let origin = (0..4)
            .min_by(|&i, &j| {
                points[i]
                    .x
                    .total_cmp(&points[j].x)
                    .then(points[i].y.total_cmp(&points[j].y))
            })
            .unwrap();
        let corner = |i| {
            if ccw {
                (origin + i) % 4
            } else {
                (origin + 4 - i) % 4
            }
        };
        Self {
            frame,
            thickness: plate.thickness,
            corners: std::array::from_fn(|i| points[corner(i)]),
            sides: std::array::from_fn(|i| plate.perimeter[corner(if ccw { i } else { i + 1 })].1),
            caps: [plate.bottom, plate.skin],
            bores: plate.bores,
        }
    }
}

/// Resolve every selector on one exact sweep. For an unbored box choose the
/// shortest compatible axis, with a deterministic tie-break for equal gauges.
pub(crate) fn bind(body: &Body, mass: &MassProps, sources: &[&str]) -> Result<(Prism, Vec<FaceId>), String> {
    let selectors = sources
        .iter()
        .map(|source| Selector::parse(source))
        .collect::<Result<Vec<_>, _>>()?;
    let mut axes = imported_plate::collect_axes(body, mass, false)?;
    axes.sort_by(|a, b| {
        let x = a.frame.z().get();
        let y = b.frame.z().get();
        a.thickness
            .total_cmp(&b.thickness)
            .then(x.x.total_cmp(&y.x))
            .then(x.y.total_cmp(&y.y))
            .then(x.z.total_cmp(&y.z))
    });
    let mut missing = None;
    for prism in axes.into_iter().map(Prism::new) {
        let mut selected = Vec::with_capacity(selectors.len());
        for (selector, &source) in selectors.iter().zip(sources) {
            let matched = selector.matches(&prism, body);
            if let [face] = matched.as_slice() {
                selected.push(*face);
            } else {
                missing.get_or_insert(source);
                break;
            }
        }
        if selected.len() == selectors.len() {
            return Ok((prism, selected));
        }
    }
    let source = missing.unwrap_or("requested boundary");
    Err(format!(
        "{source} did not match one face on a common imported prism sweep; check face directions and bore centers"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(source: &str, dir: Option<std::path::PathBuf>) -> Body {
        let (run, _) = forge_lang::run(
            source,
            forge_lang::Options {
                dir,
                ..Default::default()
            },
            Default::default(),
        );
        assert!(run.ok(), "{:?}", run.errors);
        run.body.unwrap()
    }

    #[test]
    fn binds_real_step_faces_without_persistent_entity_ids() {
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/structural/imported_plate");
        let body = body("plate = import(\"plate.step\")\n", Some(dir));
        let mass = forge_topo::mass::mass(&body).unwrap();
        let (prism, faces) = bind(&body, &mass, &["side(-1,0,0)", "bore(29,6,1.5)"]).unwrap();
        assert!((prism.thickness - 3.).abs() < 1e-9);
        assert!(prism.sides.contains(&faces[0]));
        assert_eq!(prism.bores[0].side, faces[1]);
        assert_eq!(prism.bores[0].center, Point3::new(29., 6., 1.5));
        assert!((prism.bores[0].radius - 4.).abs() < 1e-9);
        assert!(bind(&body, &mass, &["bore(29,9,1.5)"]).is_err());
        assert!(bind(&body, &mass, &["side(0,0,1)"]).is_err());
    }

    #[test]
    fn box_sweep_prefers_a_compatible_axis_without_requiring_a_sheet_gauge() {
        let body = body(
            "sketch plan(on: xy) { r = rect(corner: (0,0), size: (12,12)) }\nbox = extrude(plan, 12)\n",
            None,
        );
        let mass = forge_topo::mass::mass(&body).unwrap();
        let (prism, faces) = bind(&body, &mass, &["side(0,-1,0)", "side(0,0,1)"]).unwrap();
        assert!((prism.thickness - 12.).abs() < 1e-9);
        assert!(prism.frame.z().dot(Vec3::X) > 1. - 1e-12);
        assert!(faces.iter().all(|f| prism.sides.contains(f)));
    }
}
