//! Bind a material boundary by an interior point on its trimmed CAD geometry.
//! Selected faces carry their actual topology IDs, including after a STEP round trip.
use forge_bool::{Index, Where};
use forge_geom::{Surface, SurfaceGeom};
use forge_math::{Point3, UnitVec3, Vec3, tol};
use forge_topo::{Body, Face, FaceId};
use std::collections::BTreeSet;

pub(super) enum Selector {
    Plane {
        normal: UnitVec3,
        point: Point3,
    },
    Cylinder {
        axis: UnitVec3,
        radius: f64,
        point: Point3,
    },
}

impl Selector {
    pub(super) fn parse(source: &str) -> Result<Option<Self>, String> {
        let kind = source.split('(').next().unwrap_or("").trim();
        let count = match kind {
            "plane_at" => 6,
            "cylinder_at" => 7,
            _ => return Ok(None),
        };
        let syntax = if count == 6 {
            "plane_at(nx,ny,nz,x,y,z)"
        } else {
            "cylinder_at(ax,ay,az,r,x,y,z)"
        };
        let invalid =
            || format!("invalid geometric selection {source}; expected {syntax} in world coordinates");
        let args = source
            .trim()
            .strip_prefix(kind)
            .and_then(|s| s.trim().strip_prefix('('))
            .and_then(|s| s.strip_suffix(')'))
            .ok_or_else(invalid)?;
        let mut values = [0.; 7];
        let mut args = args.split(',');
        for value in &mut values[..count] {
            *value = args
                .next()
                .and_then(|s| s.trim().parse::<f64>().ok())
                .filter(|v| v.is_finite())
                .ok_or_else(invalid)?;
        }
        if args.next().is_some() {
            return Err(invalid());
        }
        let n = Vec3::new(values[0], values[1], values[2]);
        let axis = (n / n.abs_max()).normalize().ok_or_else(invalid)?;
        let point = Point3::new(values[count - 3], values[count - 2], values[count - 1]);
        Ok(Some(if count == 6 {
            Self::Plane { normal: axis, point }
        } else {
            let radius = values[3];
            if radius <= 0. {
                return Err(invalid());
            }
            Self::Cylinder { axis, radius, point }
        }))
    }

    fn point(&self) -> Point3 {
        match *self {
            Self::Plane { point, .. } | Self::Cylinder { point, .. } => point,
        }
    }

    fn matches(&self, face: &Face) -> bool {
        match (self, &face.surface) {
            (Self::Plane { normal, point }, Surface::Plane(plane)) => {
                let out = if face.same_sense {
                    plane.frame.z()
                } else {
                    -plane.frame.z()
                };
                out.dot(*normal) > 0.
                    && out.cross(*normal).length() <= tol::ANGULAR
                    && out.dot(*point - plane.frame.origin).abs() <= tol::LINEAR
            }
            (Self::Cylinder { axis, radius, point }, Surface::Cylinder(cyl)) => {
                cyl.frame.z().cross(*axis).length() <= tol::ANGULAR
                    && (radius - cyl.radius).abs() <= tol::LINEAR
                    && ((*point - cyl.frame.origin).cross(cyl.frame.z().get()).length() - cyl.radius).abs()
                        <= tol::LINEAR
            }
            _ => false,
        }
    }

    // Compare against the seed surface, not the previous face in the walk.
    // Otherwise a chain of nearly coincident patches could drift away from it.
    fn same_patch(&self, seed: &Face, face: &Face) -> bool {
        if !self.matches(face) {
            return false;
        }
        match (&seed.surface, &face.surface) {
            (Surface::Plane(a), Surface::Plane(b)) => {
                a.frame.z().cross(b.frame.z()).length() <= tol::ANGULAR
                    && a.frame.z().dot(b.frame.origin - a.frame.origin).abs() <= tol::LINEAR
            }
            (Surface::Cylinder(a), Surface::Cylinder(b)) => {
                let p = self.point();
                let radial = |c: &forge_geom::Cylinder| {
                    let v = p - c.frame.origin;
                    v - c.frame.z() * c.frame.z().dot(v)
                };
                seed.same_sense == face.same_sense
                    && (a.radius - b.radius).abs() <= tol::LINEAR
                    && a.frame.z().cross(b.frame.z()).length() <= tol::ANGULAR
                    && (radial(a) - radial(b)).length() <= tol::LINEAR
            }
            _ => false,
        }
    }

    pub(super) fn resolve(
        &self,
        source: &str,
        body: &Body,
        index: &Index<'_>,
    ) -> Result<BTreeSet<FaceId>, String> {
        let point = self.point();
        let mut seed = None;
        for id in body.face_ids() {
            let face = body.face(id);
            if !index.face_box(id).grow(tol::LINEAR).contains(point) || !self.matches(face) {
                continue;
            }
            let on_surface = face.surface.eval(face.surface.project(point));
            match index.point_in_face(id, on_surface) {
                Where::Inside => {
                    if seed.replace(id).is_some() {
                        return Err(format!(
                            "geometric selection {source} is ambiguous on the finished solid"
                        ));
                    }
                }
                Where::On => {
                    return Err(format!(
                        "geometric selection {source} touches a trim edge or seam; choose a point inside the face"
                    ));
                }
                Where::Outside => (),
            }
        }
        let seed = seed.ok_or_else(|| {
            format!("geometric selection {source} matches no trimmed face interior on the finished solid")
        })?;
        let mut selected = BTreeSet::from([seed]);
        let mut pending = vec![seed];
        while let Some(id) = pending.pop() {
            for &ring in &body.face(id).loops {
                for usage in body.lp(ring).coedges() {
                    let Some(other) = body.partner(usage) else {
                        continue;
                    };
                    let neighbor = body.coedge_face(other);
                    if !selected.contains(&neighbor) && self.same_patch(body.face(seed), body.face(neighbor))
                    {
                        selected.insert(neighbor);
                        pending.push(neighbor);
                    }
                }
            }
        }
        Ok(selected)
    }
}
