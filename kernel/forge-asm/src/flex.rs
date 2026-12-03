//! Flexible subassemblies (`Assembly::flexible`): a subassembly the parent solves, not placed
//! rigid. Before the parent is planned, each flexible instance is inlined: its instances become
//! bodies of the parent's level, placed where the subassembly put them; its joints, constraints
//! and relations become the parent's, their ends rewritten to the inlined bodies; and the
//! parent's ends into it (the subassembly as a whole, or an occurrence inside it) are rewritten
//! to match. So the parent's joints can move what the subassembly's own joints leave free.
//!
//! What it keeps: every inlined body's occurrence keeps its path through the subassembly
//! (`door.leaf` stays `[door, leaf]`, `Plan::paths`), so the BOM, the browser and drawings see
//! the occurrences they saw; and with nothing in the parent moving it, every pose is the rigid
//! placement's (the subassembly's own solve already satisfies its joints).
//!
//! The subassembly's ground: with the instance grounded in the parent, its grounded instances
//! stay grounded where it puts them. Otherwise the first of them carries it: free, and the
//! parent's ends on the subassembly as a whole are moved onto it; any other grounded instance is
//! fastened to it. A subassembly with nothing grounded, missing, or cyclic stays rigid, said by a
//! diagnostic.

use crate::diag::Diagnostic;
use crate::model::*;
use forge_math::Frame;
use std::collections::BTreeMap;

/// An inlined body's or joint's id: its subassembly instance's and its own, mixed.
fn mix(outer: u64, inner: u64, salt: u8) -> u64 {
    let mut b = [0u8; 17];
    b[..8].copy_from_slice(&outer.to_le_bytes());
    b[8..16].copy_from_slice(&inner.to_le_bytes());
    b[16] = salt;
    forge_math::hash::hash128(&b) as u64
}

/// An assembly with its flexible subassemblies inlined.
#[derive(Clone, Debug, Default)]
pub(crate) struct Inlined {
    pub asm: Assembly,
    /// Each inlined body's occurrence path, through the subassemblies it came from.
    pub paths: BTreeMap<InstanceId, Path>,
    /// Each inlined subassembly instance: its carrier's id, and the carrier's pose in it (the
    /// subassembly's pose is the carrier's, moved back by that).
    pub wholes: Vec<(InstanceId, InstanceId, Frame)>,
}

/// `asm` with its flexible subassemblies inlined; `None` when it has none. Each inlined body
/// starts at `start`'s pose for its occurrence path if there is one (where the parent solved
/// rigid put it), else where its subassembly's placement puts it.
pub(crate) fn inline<P: Parts>(
    asm: &Assembly,
    parts: &P,
    diags: &mut Vec<Diagnostic>,
    start: &BTreeMap<Path, Frame>,
) -> Option<Inlined> {
    if asm.flexible.is_empty() {
        return None;
    }
    let mut out = asm.clone();
    out.flexible.clear();
    let mut paths: BTreeMap<InstanceId, Path> = BTreeMap::new();
    let mut wholes = Vec::new();
    let mut next_rank = asm.rank.values().copied().max().map_or(0, |r| r + 1);
    for s in asm
        .instances
        .iter()
        .filter(|i| asm.flexible.contains(&i.id) && !i.suppressed)
    {
        let Component::Assembly(doc) = &s.of else {
            diags.push(Diagnostic::FlexibleRigid {
                id: s.id,
                why: "it is a part, not a subassembly",
            });
            continue;
        };
        let Some(sub) = parts.assembly(doc) else { continue };
        // its own flexible subassemblies first
        let mut inner_diags = Vec::new();
        let (sub, inner_paths) = match inline(sub, parts, &mut inner_diags, &BTreeMap::new()) {
            Some(x) => (x.asm, x.paths),
            None => (sub.clone(), BTreeMap::new()),
        };
        let grounds: Vec<&Instance> = sub
            .instances
            .iter()
            .filter(|i| i.ground && !i.suppressed)
            .collect();
        let Some(carrier) = grounds.first().copied() else {
            diags.push(Diagnostic::FlexibleRigid {
                id: s.id,
                why: "nothing in it is grounded",
            });
            continue;
        };
        let new_id = |i: InstanceId| InstanceId(mix(s.id.0, i.0, 0));
        let new_joint = |j: u64| mix(s.id.0, j, 1);
        // the subassembly's instance out, its instances in
        out.instances.retain(|i| i.id != s.id);
        for i in &sub.instances {
            let id = new_id(i.id);
            // grounded in the parent: its grounds stay; else the carrier is free
            let ground = i.ground && s.ground;
            let mut path = vec![s.id];
            path.extend(inner_paths.get(&i.id).cloned().unwrap_or_else(|| vec![i.id]));
            // a subassembly inside it: its pose is its first occurrence's, moved back
            let pose = match (&i.of, start.get(&path)) {
                (Component::Part(_), Some(f)) => *f,
                _ => s.pose.compose(&i.pose),
            };
            out.instances.push(Instance {
                id,
                of: i.of.clone(),
                pose,
                ground,
                suppressed: i.suppressed || s.suppressed,
                reference: i.reference || s.reference,
            });
            paths.insert(id, path);
        }
        // not grounded in the parent: the other grounds held to the carrier
        if !s.ground {
            for g in grounds.iter().skip(1) {
                let id = mix(s.id.0, g.id.0, 2);
                let at = |inst: &Instance, f: Frame| End {
                    path: vec![new_id(inst.id)],
                    anchor: AnchorRef::Local(Reference {
                        kind: RefKind::Frame,
                        frame: f,
                    }),
                };
                // the same world frame, in each one's coordinates
                let rel = carrier.pose.inverse().compose(&g.pose);
                out.joints.push(Joint::new(
                    id,
                    JointKind::Fastened,
                    at(g, Frame::WORLD),
                    at(carrier, rel),
                ));
                out.rank.insert(id, next_rank);
                next_rank += 1;
            }
        }
        // an end inside the subassembly, from the subassembly's view
        let inside = |e: &End| -> End {
            let mut path = e.path.clone();
            if let Some(first) = path.first_mut() {
                *first = new_id(*first);
            }
            End {
                path,
                anchor: e.anchor.clone(),
            }
        };
        for j in &sub.joints {
            let id = new_joint(j.id.0);
            let mut n = j.clone();
            n.id = JointId(id);
            n.a = inside(&j.a);
            n.b = inside(&j.b);
            out.joints.push(n);
            out.rank
                .insert(id, next_rank + sub.rank.get(&j.id.0).copied().unwrap_or(0));
        }
        for c in &sub.constraints {
            let id = new_joint(c.id);
            let mut n = c.clone();
            n.id = id;
            n.a = inside(&c.a);
            n.b = inside(&c.b);
            out.constraints.push(n);
            let r = next_rank + sub.rank.get(&c.id).copied().unwrap_or(0);
            out.rank.insert(id, r);
        }
        for r in &sub.relations {
            let id = new_joint(r.id.0);
            let mut n = r.clone();
            n.id = RelationId(id);
            n.leader.joint = JointId(new_joint(r.leader.joint.0));
            n.follower.joint = JointId(new_joint(r.follower.joint.0));
            out.relations.push(n);
            let rk = next_rank + sub.rank.get(&r.id.0).copied().unwrap_or(0);
            out.rank.insert(id, rk);
        }
        next_rank += sub.rank.values().copied().max().map_or(0, |r| r + 1);
        // the parent's ends into it; a path through the subassembly's own inlined subassemblies
        // names their bodies by the ids it gave them
        let rev: BTreeMap<Path, InstanceId> = inner_paths.iter().map(|(id, p)| (p.clone(), *id)).collect();
        let carrier_id = new_id(carrier.id);
        wholes.push((s.id, carrier_id, carrier.pose));
        let to_carrier = carrier.pose.inverse();
        let outer = |e: &mut End| {
            if e.path.first() != Some(&s.id) {
                return;
            }
            if e.path.len() == 1 {
                // the subassembly as a whole: its frame is the carrier's, moved by its pose
                e.path = vec![carrier_id];
                if let AnchorRef::Local(r) = &mut e.anchor {
                    r.frame = to_carrier.compose(&r.frame);
                }
            } else {
                // the longest start of the rest that names a body of the inlined subassembly
                let rest = &e.path[1..];
                let k = (1..=rest.len())
                    .rev()
                    .find(|&k| k == 1 || rev.contains_key(&rest[..k]))
                    .unwrap_or(1);
                let head = rev.get(&rest[..k]).copied().unwrap_or_else(|| rest[0]);
                let mut path = vec![new_id(head)];
                path.extend_from_slice(&rest[k..]);
                e.path = path;
            }
        };
        for j in out.joints.iter_mut() {
            outer(&mut j.a);
            outer(&mut j.b);
        }
        for c in out.constraints.iter_mut() {
            outer(&mut c.a);
            outer(&mut c.b);
        }
        for d in inner_diags {
            diags.push(Diagnostic::Inside {
                path: vec![s.id],
                diagnostic: Box::new(d),
            });
        }
    }
    Some(Inlined {
        asm: out,
        paths,
        wholes,
    })
}
