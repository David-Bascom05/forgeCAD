//! One per-layer broad phase for electrical contact, copper spacing and film checks.
use super::{artwork::Mark, *};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn pairs(items: &[Mark<'_>], gap: i64, mut visit: impl FnMut(usize, usize)) {
    let mut bounds: Vec<_> = items
        .iter()
        .enumerate()
        .map(|(i, m)| (m.shape.bounds2(), i))
        .collect();
    bounds.sort_by_key(|(b, _)| b[0][0]);
    // each box's reach worked out once, not per candidate: the same tests (integer nm, far from
    // overflow), in the same order
    let g2 = 2 * gap;
    for (k, (a, i)) in bounds.iter().enumerate() {
        let (reach, low, high) = (a[1][0] + g2, a[0][1] - g2, a[1][1] + g2);
        for (b, j) in &bounds[k + 1..] {
            if b[0][0] > reach {
                break;
            }
            if low <= b[1][1] && b[0][1] <= high {
                visit(*i, *j);
            }
        }
    }
}
fn root(parents: &mut [usize], mut i: usize) -> usize {
    while parents[i] != i {
        parents[i] = parents[parents[i]];
        i = parents[i];
    }
    i
}
pub(super) type Islands<'a> = BTreeMap<&'a str, Vec<Vec<&'a str>>>;

pub(super) fn inspect<'a>(board: &'a Board, report: &mut Check<'a>) -> Islands<'a> {
    let process_gap = board.process.as_ref().map_or(0, |p| p.min_spacing_nm);
    let broad_gap = board
        .classes
        .values()
        .map(|c| c.min_spacing_nm)
        .max()
        .unwrap_or(0)
        .max(process_gap);
    let mut ids = BTreeMap::new();
    let mut parents = Vec::new();
    let mut nets = BTreeMap::new();
    // what every copper item is held against, made once for the board (not per item): the
    // outline's sides, cutouts, holes and keep-out areas as shapes, and their gaps
    let edge_gap = board.process.as_ref().and_then(|p| p.min_edge_nm);
    let edges: Vec<Shape> = geometry::sides(&board.outline)
        .map(|axis| Shape::Stroke { axis, width: 0 })
        .collect();
    let cuts: Vec<(&String, Shape)> = board
        .layout
        .cutouts
        .iter()
        .map(|(id, cut)| (id, Shape::Region(cut.clone())))
        .collect();
    let hole_gap = board.process.as_ref().and_then(|p| p.hole_clearance_nm);
    let holes: Vec<(&String, Shape)> = board
        .layout
        .holes
        .iter()
        .map(|(id, h)| {
            let axis = [h.at, h.to.unwrap_or(h.at)];
            (id, Shape::Stroke { axis, width: h.drill })
        })
        .collect();
    let keepouts: Vec<(&String, &_, Shape)> = board
        .layout
        .areas
        .iter()
        .map(|(id, area)| (id, area, Shape::Region(area.polygon.clone())))
        .collect();
    for layer in board
        .layers
        .iter()
        .filter(|l| matches!(l.material, LayerMaterial::Copper { .. }))
    {
        let items = board.copper(&layer.id);
        // each item's union-find index, as the entry gives it: one id, one index, so equal
        // indices are equal ids (the pairs compare these, not the ids' text)
        let mut index = Vec::with_capacity(items.len());
        for a in &items {
            index.push(*ids.entry(a.id).or_insert_with(|| {
                let n = parents.len();
                parents.push(n);
                n
            }));
            nets.insert(a.id, a.net.unwrap());
            if (board.layout.pads.contains_key(a.id) || board.layout.areas.contains_key(a.id))
                && !a.shape.within(&board.outline)
            {
                report.outside(a.id, a.span, a.segment);
            }
            if let Some(gap) = edge_gap
                && edges.iter().any(|e| a.shape.near(e, gap, false))
            {
                report.pair(Rule::MinEdgeClearance, a, "perimeter", &layer.id);
            }
            for (id, g) in &board.layout.layer_graphics {
                if g.layer == PlotLayer::Drawing(DrawingRole::Margin)
                    && g.shapes.iter().any(|s| {
                        let gap = edge_gap.unwrap_or(0);
                        a.shape.near(s, gap, gap == 0)
                    })
                {
                    report.pair(Rule::MinEdgeClearance, a, id, &layer.id);
                }
            }
            for (id, cut) in &cuts {
                if a.shape.near(cut, edge_gap.unwrap_or(0), edge_gap.is_none()) {
                    report.pair(Rule::CopperInCutout, a, id, &layer.id);
                }
            }
            for (id, hole) in &holes {
                if a.shape.near(hole, hole_gap.unwrap_or(0), hole_gap.is_none()) {
                    report.pair(Rule::CopperAtHole, a, id, &layer.id);
                }
            }
            let object = if board.tracks.contains_key(a.id) {
                CopperObject::Track
            } else if board.vias.contains_key(a.id) {
                CopperObject::Via
            } else if let Some(p) = board.layout.pads.get(a.id) {
                if p.drill.is_some() {
                    CopperObject::Pth
                } else {
                    CopperObject::Smd
                }
            } else if board.layout.fills.contains_key(a.id) {
                CopperObject::Pour
            } else {
                CopperObject::Region
            };
            for (id, area, region) in &keepouts {
                if (area.layer == layer.id || area.layer == "*")
                    && (area.restrict.is_empty() || area.restrict.contains(&object))
                    && area.net.is_none()
                    && a.shape.near(region, 0, true)
                {
                    report.pair(Rule::CopperInKeepout, a, id, &layer.id);
                }
            }
        }
        // an item's net's class spacing (a walk of every class), worked out once, the first time a
        // pair of different nets needs it, not for every pair
        let mut spacing: Vec<Option<i64>> = vec![None; items.len()];
        let mut spacing_of =
            |k: usize| *spacing[k].get_or_insert_with(|| board.class_spacing(items[k].net.unwrap()));
        pairs(&items, broad_gap, |i, j| {
            let (a, b) = (&items[i], &items[j]);
            if index[i] == index[j] {
                return;
            }
            if a.net == b.net {
                // (already joined: contact would join them again, and nothing else of it is used)
                let left = root(&mut parents, index[i]);
                let right = root(&mut parents, index[j]);
                if left != right && a.shape.near(&b.shape, 0, true) {
                    parents[right] = left;
                }
                return;
            }
            let gap = process_gap.max(spacing_of(i)).max(spacing_of(j));
            let contact = a.shape.near(&b.shape, 0, true);
            if contact || (gap > 0 && a.shape.near(&b.shape, gap, false)) {
                if contact {
                    report.pair(Rule::ShortCircuit, a, b.id, &layer.id);
                }
                if gap > 0 {
                    report.spacing(Rule::MinCopperSpacing, a, b, &layer.id, gap);
                }
            }
        });
    }
    let mut groups: BTreeMap<_, BTreeMap<_, Vec<_>>> = BTreeMap::new();
    for (id, index) in ids {
        groups
            .entry(nets[id])
            .or_default()
            .entry(root(&mut parents, index))
            .or_default()
            .push(id);
    }
    let mut result = BTreeMap::new();
    for (net, group) in groups {
        let mut islands: Vec<_> = group.into_values().collect();
        islands.sort();
        let reps: Vec<_> = islands
            .iter()
            .filter_map(|g| g.iter().find(|id| board.layout.pads.contains_key(**id)).copied())
            .collect();
        if let Some((first, rest)) = reps.split_first() {
            for id in rest {
                report.findings.push(Finding {
                    rule: Rule::UnroutedNet,
                    object: id,
                    span: board.layout.pads[*id].span,
                    witness: Witness::Disconnected { other: first, net },
                });
            }
        }
        result.insert(net, islands);
    }
    result
}
pub(super) fn surfaces<'a>(board: &'a Board, report: &mut Check<'a>) {
    for side in Side::BOTH {
        let mut masks = board.film(side, Film::Mask);
        let mask_count = masks.len();
        let mut seen = BTreeSet::new();
        let process = board.process.as_ref();
        let web = process.and_then(|p| p.min_mask_web_nm);
        let clearance = process.and_then(|p| p.silk_clearance_nm);
        masks.extend(board.film(side, Film::Silk));
        if web.is_some() || clearance.is_some() {
            pairs(&masks, web.max(clearance).unwrap_or(0), |i, j| {
                let (rule, gap) = match (i < mask_count, j < mask_count) {
                    (true, true) => (Rule::MinMaskWeb, web),
                    (false, false) => return,
                    _ => (Rule::SilkToMask, clearance),
                };
                let (a, b) = (&masks[i], &masks[j]);
                if let Some(gap) = gap
                    && a.id != b.id
                    && a.shape.near(&b.shape, gap, false)
                    && seen.insert((rule.name(), a.id.min(b.id), a.id.max(b.id)))
                {
                    report.spacing(rule, a, b, side.name(), gap);
                }
            });
        }
        masks.extend(board.film(side, Film::Paste));
        for a in &masks {
            if (!a.shape.within(&board.outline)
                || board
                    .layout
                    .cutouts
                    .values()
                    .any(|c| a.shape.near(&Shape::Region(c.clone()), 0, true)))
                && seen.insert(("outside", a.id, ""))
            {
                report.pair(Rule::ArtworkOutsideBoard, a, "perimeter", side.name());
            }
        }
    }
}

pub(super) fn overlapping_drills<'a>(drills: &[Mark<'a>], report: &mut Check<'a>) {
    pairs(drills, 0, |i, j| {
        if drills[i].shape.near(&drills[j].shape, 0, true) {
            report.pair(Rule::DrillOverlap, &drills[i], drills[j].id, "through");
        }
    });
}
