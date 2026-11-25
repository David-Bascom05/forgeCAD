//! Portable, on-demand comparison of the published FE mesh, its CAD sets and solved placements.
//! This fingerprint is diagnostic. Assignment and cache validation use the actual source and bodies.
use crate::{AssemblyPreview, Preview};
use forge_math::hash::Hash128;

impl Preview {
    fn mesh_bits(&self) -> u128 {
        let mut h = Hash128::new();
        h.str("forgecad.shell/1");
        h.str(&self.sheet);
        h.word(self.mesh.points.len() as u64);
        for p in &self.mesh.points {
            h.f64(p.x);
            h.f64(p.y);
            h.f64(p.z);
        }
        h.word(self.mesh.triangles.len() as u64);
        for triangle in &self.mesh.triangles {
            for &node in triangle {
                h.word(u64::from(node));
            }
        }
        h.word(self.qualities.len() as u64);
        for &quality in &self.qualities {
            h.f64(quality);
        }
        for value in self.mesh.material {
            h.f64(value);
        }
        h.word(self.mesh.loops as u64);
        h.word(self.mesh.sets.len() as u64);
        for (name, nodes) in &self.mesh.sets {
            h.str(name);
            h.word(nodes.len() as u64);
            for &node in nodes {
                h.word(u64::from(node));
            }
        }
        h.word(self.patches.len() as u64);
        for patch in &self.patches {
            h.str(&patch.feature);
            h.word(u64::from(patch.bend));
            h.word(patch.elements.start as u64);
            h.word(patch.elements.end as u64);
        }
        h.f64(self.size_mm);
        h.f64(self.hole_size_mm);
        h.str(self.hole_feature.as_deref().unwrap_or(""));
        h.f64(self.minimum_quality);
        h.word(self.worst_element as u64);
        h.word(u64::from(self.quality_issue.is_some()));
        h.finish()
    }

    pub fn signature(&self) -> String {
        format!("forgecad.shell/1 {:032x}", self.mesh_bits())
    }
}

impl AssemblyPreview {
    pub fn signature(&self) -> String {
        let mut h = Hash128::new();
        h.str("forgecad.shell-assembly/1");
        // Absolute mount paths and allocator/inventory order differ across hosts. Labels and
        // occurrence paths are authored identities, and a rigid frame includes all three axes.
        let mut definitions: Vec<_> = self.definitions.iter().collect();
        definitions.sort_unstable_by(|a, b| a.label.cmp(&b.label));
        h.word(definitions.len() as u64);
        for def in definitions {
            h.str(&def.label);
            h.u128(def.preview.mesh_bits());
        }
        let mut occurrences: Vec<_> = self.occurrences.iter().collect();
        occurrences.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        h.word(occurrences.len() as u64);
        for occurrence in occurrences {
            h.str(&occurrence.name);
            h.str(&self.definitions[occurrence.definition].label);
            let f = occurrence.pose;
            h.f64(f.origin.x);
            h.f64(f.origin.y);
            h.f64(f.origin.z);
            for v in [f.x(), f.y(), f.z()] {
                let v = v.get();
                h.f64(v.x);
                h.f64(v.y);
                h.f64(v.z);
            }
        }
        h.word(self.unassigned as u64);
        h.word(self.reference as u64);
        h.word(self.suppressed as u64);
        format!("forgecad.shell-assembly/1 {:032x}", h.finish())
    }
}
