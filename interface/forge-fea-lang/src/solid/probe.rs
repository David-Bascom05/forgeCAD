//! Bind the legacy bore-relative stress sample independently of the volume mesher.
use super::BoreProbe;
use forge_bool::{Index, Where};
use forge_geom::{Curve, Surface};
use forge_lang::build::Cache;
use forge_math::{Box3, Frame, Vec3, tol};
use forge_model::Feature;
use forge_topo::{Body, FaceId};
use std::collections::BTreeSet;

pub(super) fn samples(
    probe: &BoreProbe,
    body: &Body,
    faces: &BTreeSet<FaceId>,
    cache: &Cache,
) -> Result<(Vec3, [Vec3; 8]), String> {
    let reference = faces.first().ok_or("empty bore probe selection")?;
    let Surface::Cylinder(axis) = &body.face(*reference).surface else {
        return Err("probe_wall requires a cylindrical wall".into());
    };
    let z = axis.frame.z().get();
    let mut levels = Vec::new();
    for &id in faces {
        let f = body.face(id);
        let Surface::Cylinder(c) = &f.surface else {
            return Err("bore probe spans different surfaces".into());
        };
        if f.same_sense
            || c.frame.z().cross(z).length() > 1e-12
            || (axis.radius - c.radius).abs() > tol::LINEAR
            || (c.frame.origin - axis.frame.origin).cross(z).length() > tol::LINEAR
        {
            return Err("probe_wall must select one inward cylindrical wall".into());
        }
        for &lp in &f.loops {
            for ce in body.lp(lp).coedges() {
                if let Curve::Circle(circle) = &body.edge(body.coedge(ce).edge).curve
                    && circle.frame.z().cross(z).length() < 1e-12
                {
                    levels.push((circle.frame.origin - axis.frame.origin).dot(z));
                }
            }
        }
    }
    levels.sort_by(f64::total_cmp);
    levels.dedup_by(|a, b| (*a - *b).abs() <= tol::LINEAR);
    let [lo, hi] = levels.as_slice() else {
        return Err("bore-relative stress probe requires two distinct circular rim levels".into());
    };
    // Existing studies define positive radial offset along the source sketch Y axis.
    let frame = cache
        .history()
        .0
        .iter()
        .find_map(|f| {
            if let Feature::Extrude { profile, .. } = f {
                Some(profile.plane)
            } else {
                None
            }
        })
        .unwrap_or(Frame::WORLD);
    let radial = (frame.y().get() - z * frame.y().dot(z))
        .normalize()
        .ok_or("probe reference Y is parallel to the bore axis")?
        .get();
    let centre = axis.frame.origin + z * (0.5 * (lo + hi)) + radial * (axis.radius + probe.offset);
    let half = probe.width / 2.;
    let radius = half * 3_f64.sqrt() + tol::LINEAR;
    let bbox = Box3::from_point(centre).grow(radius);
    let index = Index::new(body);
    if index.classify(centre) != Where::Inside {
        return Err("bore probe lies outside material".into());
    }
    for id in body.face_ids().filter(|&f| index.face_box(f).overlaps(&bbox)) {
        let distance = match &body.face(id).surface {
            Surface::Plane(p) => p.signed_distance(centre).abs(),
            Surface::Cylinder(c) => {
                ((centre - c.frame.origin).cross(c.frame.z().get()).length() - c.radius).abs()
            }
            Surface::Sphere(s) => (centre.distance(s.frame.origin) - s.radius).abs(),
            _ => return Err("cannot certify probe clearance from nearby curved face".into()),
        };
        if distance <= radius {
            return Err("bore probe has insufficient clearance from a boundary".into());
        }
    }
    let d = half / 3_f64.sqrt();
    Ok((
        centre.to_vec(),
        std::array::from_fn(|i| {
            let coord = |bit: usize| if i & (1 << bit) == 0 { -d } else { d };
            centre.to_vec() + frame.vec_to_world(Vec3::new(coord(0), coord(1), coord(2)))
        }),
    ))
}
