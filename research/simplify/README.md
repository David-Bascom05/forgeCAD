# Simplify: removing details from a finished solid

Simplify (`forgecad simplify preview|create SOURCE RULES`, forge-lang `simplify::Rules`) recognizes
details on the evaluated B-rep, independent of how it was modelled, and removes them with the
direct-edit healer (`forge_ops::delete_faces`, `forge_ops::delete_blends`). This folder holds how
each capability was measured. No dataset file is in the repository: the STEP sets are staged
outside it (`~/forgecad-data/...`) as research/fillets/HANDOFF.md describes.

## Fillets (`--fillets R`, `Rules::fillet_radius`)

**Recognition** (`forge_simplify::blends`). A face is a blend when its surface is a cylinder, a
torus or a kernel blend (`Pipe`, `ConicPipe`, `VarBlend`) and it meets two or more neighbours
tangentially along springs of the right kind: rulings of the cylinder, circles of latitude of the
torus, any edge of a kernel blend. Tangency is the fillet's own rule (fillet.rs `is_smooth`): the
normals agree within LINEAR over the radius, here at five points through the edge. A sphere or a
kernel corner patch whose every edge meets such a blend tangentially is a corner. A full round
(springs facing opposite ways: a slot's end, a rib's crown) has no corner to restore and is not a
blend. Blends are grouped by shared edges, small (radius at most R) and large apart, so a larger
blend is a support of the smaller ones on it.

**Healing** (`forge_ops::delete_blends`). Each blend's two springs (its edges to kept faces met
tangentially) collapse into one edge where the supports meet; its other edges are ends, which go,
the vertices on them meeting; a corner patch collapses to one point. Blends may meet one another
(tangent chains, mitres, ball corners) and a ring (a round at a boss's foot or a bore's rim, its
springs closed, its seam an end) collapses the same way. The moved vertices and edges are solved
again from the supports' own surfaces, so every kept face keeps its exact surface. On an imported
body the vertices and edges nothing touched keep the tolerances they were read with. Anything that
does not close into a valid solid is refused, naming a face.

**Order and checks** (forge-lang `remove_blends`). Smallest radius first, recognizing again after
each radius (a larger blend is the support of the smaller ones on it until they are gone). Within a
radius all groups go at once where that heals, else group by group. Every removal is checked: a
valid solid (`forge_topo::check`), every face outside the groups' regions (the groups and the faces
sharing an edge with them) bit-identical, every kept face on its own surface, and the volume change
(exact mass properties) equal to what the regions' faces account for (`mass::faces_volume`). A group
that fails is refused by name with the reason; three groups in a row failing word for word stop the
retries (the cause is the body's). Fillets go before holes and pockets, which are then recognized
on the healed solid (a filleted bore becomes a through bore).

### Oracle on .fg parts (`fillet_oracle.py`)

Removing the fillets must give what never making them gives: Simplify(part) against
Simplify(part with its fillet features deleted), same rule, compared by the built result's volume
and face count. Every .fg part in the repository with a fillet feature (62), R = 1000:

| label | parts | |
|---|---:|---|
| right | 14 | same solid as never filleting |
| differs | 0 | (a wrong removal would land here) |
| refused | 9 | some groups refused by name; the rest removed and checked |
| none | 7 | 6 conic fillets (exact conic sections, `extruded spline`: not recognized yet), 1 part whose fillet a later cut consumes |
| skipped | 32 | no oracle: the variant without fillets does not build (a later feature names the fillet), or the source is not one valid solid (thermoform sheets) |

Removal's own cost (preview with the rule less preview without, release, one core): median 5 ms,
largest 0.55 s (bench/gearbox.fg, 191 faces, 30 groups with 10 refused).

Refusal reasons seen: springs that are not two single edges (a blend crossing a support's seam or
running over two support faces), blends on tube junctions whose supports do not meet in the
healer's vertex solve, a heal whose faces would cross (clamp.fg's weld under the jaw's rounds).

### STEP parts, OCCT's defeaturing as an outside oracle (`step_corpus.py`)

CADFS (Onshape/Parasolid AP242), `sorted(unique_models.json)[::200]`, 1914 parts, R = 1000. OCCT
(OCP, a separate Python process) reads the same STEP, finds the removed faces by the points the
preview reports (`--faces` gives each face's `at`), removes them with `BRepAlgoAPI_Defeaturing`,
and the volumes are compared.

Fillets, R = 1000 (every blend), 1914 parts:

| | parts |
|---|---:|
| nothing within the rule recognized | 1282 |
| groups removed (4122 groups on 477 parts), OCCT agrees on the change in volume | 286 |
| groups removed, OCCT disagrees or could not be compared (below) | 186 |
| groups refused by name, none removed | 85 |
| error | 75 |

- **Errors: 0 introduced.** Every one is an error Simplify gives the part with no rules: import
  refusals (sheets, closed spline faces), sources failing the topology check, the 64 MB snapshot
  limit, snapshots that do not reopen.
- **Where OCCT could not be compared** (112): the face lookup by the preview's rounded points
  found none or two faces.
- **Where OCCT disagrees** (74): OCCT leaves the part as it was (16), returns an invalid solid (6)
  or one far from any removal (a part five times over, 8), or a different volume (44).
  - Of the 44, 13 agree once both changes are taken exactly: the report's rounding hid it, and
    each part's `include` entry now carries its exact change.
  - Every disagreement inspected was OCCT's: a lug's rounded end extended to the walls' meeting
    edge (ours) where OCCT changes nothing; sheet-metal bends; and corner rounds where ours adds
    exactly r²(1 − π/4) t per corner (134.126, 26.825, 53.65 for t = 25, 5, 10) and OCCT is off by
    0.9 %.
- **Refusals** (2141 groups): springs not two single edges, vertex solves that do not converge on
  the supports, heals whose faces would cross. Each is named, with its reason, and the part is
  otherwise simplified.
- **Removal cost** (the whole preview, import included): median 6 ms per part, 95th percentile
  0.5 s, 99th 3.1 s, largest 17 s (97 % under 1 s).

**Every rule at once** (`--fillets --chamfers --blind-holes --counterbores --countersinks
--curved-pockets --curved-bosses --text` at 1000 mm, `--fill-voids`), the same 1914 parts:

| action | count |
|---|---:|
| remove fillet / refuse fillet | 4122 / 2141 |
| remove chamfer / refuse chamfer | 1712 / 2084 |
| fill blind hole / fill counterbore / fill countersink / refuse hole | 637 / 181 / 7 / 9 |
| fill pocket / remove boss / refuse detail | 174 / 216 / 45 |
| remove text | 776 |
| fill voids | 4 |

- 903 parts had something removed. **Errors: 0 introduced**: the 76 errors all occur with no
  rules too (the 3 not seen in the fillet run are snapshots over the 64 MB limit or not
  reopening, which `create` hits with no rules as well).
- OCCT agrees on the change in volume on 341 parts. It could not be compared on 439 (the face
  lookup by rounded points: with chamfers and holes many faces sit close together), and
  disagrees on 116, as above.
- At 1000 mm `--text` takes every set of two or more prismatic details on a face, so most of
  the 776 are ordinary pockets and bosses; at a lettering size it takes lettering.
- Cost (whole preview, import included): median 7 ms, 95th percentile 1.2 s, 99th 7.3 s. The
  largest, 240 s (00381548: one pocket in 63 refused, after which each of the 62 others was healed
  and checked on its own), led to halving the batch instead: 33 s, the same result.

A first run found the healer dropping an imported body's read tolerances, after which every heal
of some parts failed on the import's own gaps (one part spent 176 s refusing 68 groups); kept now,
those parts heal.

## Chamfers (`--chamfers S`, `Rules::chamfer_size`)

**Recognition** (`forge_simplify::chamfers`). A chamfer is a strip on a plane or a cone (a bore's
or boss's rim) cut across an edge: two of its edges, sharing no vertex (or both closed), run along
two other faces with creases of the same kind (both convex, or both concave), and each of those
faces' normals is turned less than a right angle from the strip's. Its size is the chamfer
distance: how far each of those edges lies from the other face's surface (exact projection), at
most S. A box's own face, a rib's crown or a slot's floor (supports at right angles or parallel) is
not a chamfer; nor is a strip whose support is itself a strip. A plane face of three edges, each
to a chamfer, is a corner between them. Chamfers are grouped by shared edges.

**Healing** (`forge_ops::delete_strips`): `delete_blends` with each strip's two faces given rather
than found by tangency. Fillets go first, then chamfers, then holes and pockets. Each removal has
the fillets' checks, and the material must come back on a convex edge and go on a concave one.

**Oracle on .fg parts**, the same harness (`fillet_oracle.py --kind chamfer`), every .fg part with
a chamfer feature (11), S = 1000: right 5, **differs 0**, refused 5 (some groups refused by name,
the oracle's solid reached all the same), skipped 1 (heatsink: the variant does not build).

## Holes (`--blind-holes D`, `--counterbores D`, `--countersinks D`)

**Recognition** (`forge_simplify::holes`). From a cylinder facing its axis, flood across the
faces of the hole: cylinders and cones on the same axis facing in (the material outside), and
planes across the axis whose outer loop is all hole wall (a flat bottom, or a counterbore's step).
A plane across the axis that the hole reaches through one of its inner loops is a mouth. Anything
else meeting the walls (a cross hole, a slot, a wall that is not on the axis) leaves the hole
unrecognized. A hole has one mouth (blind: a flat bottom, or a cone closing to its apex, the
drill point) or two (through), each a whole loop of its face opening onto the hole alone. With
a step it is a counterbore (a spotface is a shallow one), with a cone at a mouth a countersink;
its size is its largest diameter. Plain through bores stay `--holes`' (`through_bores`).

**Healing**: `delete_faces`, each hole's faces at once: the mouths' loops close over with their
faces' own surfaces. The fillets' checks, and filling must add material.

**Oracle on .fg parts** (`fillet_oracle.py --kind hole`: every hole rule against the part with
its `hole(` features, and everything patterned from them, deleted), 39 parts with holes, 1000 mm:
right 20, **differs 0**, partial 7 (holes left in place, not recognized: holes in curved faces,
holes meeting other holes), none 4 (threaded and crossing holes), skipped 8.

## Curved pockets and bosses, text (`--curved-pockets D`, `--curved-bosses D`, `--text S`)

**Recognition** (`forge_simplify::details`). For each inner loop of each face (its support, on any
surface), the faces reached from the loop without crossing the support again: a region touching
the support anywhere else (a through cut, a detail running off the support's edge) is not a
detail, nor one of more than half the body's faces. It is a pocket or a boss by the side of the
support its farthest point lies on, sized by the diagonal of its box. Nested details go with the
one round them; an island inside a letter (an O's counter) is part of it. A detail with a curved
face, edge or support is the curved rules'; flat ones stay `--pockets`/`--bosses`' (their rules and
results are unchanged). A hole the hole rules recognize is never a pocket here.

**Text**: a prismatic detail (walls standing straight up from a flat support, every other face
parallel to it) is a letter when two or more of them, each at most S, share a support: engraved
or embossed lettering, whatever the outline (a sketch's `text`, or an imported part's). One alone
is not text.

**Healing**: `delete_faces` with the same checks; a pocket must add material, a boss take it.
Tested on exact cases (forge-lang `simplify_fillets`): an obround pocket and a round boss, engraved
"AB-1" and embossed "XO", each back to the box bit for bit.

## Envelopes, merge, voids, internal parts

- **Cylinder envelopes** (`cylinder_envelopes`, `--envelope-cylinder COMP`; the box envelope stays
  `--envelope`). Along the part's x, y or z, whichever holds it in the least volume: the smallest
  circle round its mesh's vertices seen along that axis (Welzl's, in a fixed order), grown by the
  mesher's chord bound (`Quality::chord`, 0.01 mm), so it holds the part itself: a point of the
  part lies within the chord bound of a triangle, and a triangle's distance from the axis is
  greatest at a vertex. Its extent along the axis is the part's exact box. Reported as
  `envelope cylinder` with the diameter and the axis.
- **Merge** (`merge`, `--merge`): the kept components' union, touching bodies fused, as one solid
  `merged` (`forge_bool` union; each occurrence's names qualified by its id first, as one part file
  placed twice has the same names).
- **Fill voids** (`fill_voids`, `--fill-voids`): a part's inner shells (shells bounding negative
  volume) go, their faces reported.
- **Remove internal parts** (`remove_internal`, `--remove-internal`): a component is internal when
  taking away the union of the others, their cavities filled, leaves nothing of it: it is inside
  their material or inside a cavity they close, so nothing of it shows. Reported as
  `remove internal`.

Tested with exact numbers (forge-cli `voids_internal_parts_merge_and_cylinder_envelopes`).

## Model states and view representations: what exists, what Simplify would need

forgeCAD has no named configurations, model states or view representations. What it has:
- feature suppression, an edit (`Suppress {id}` comments the statement and its dependants out,
  `Unsuppress` puts them back): a different file, which Simplify takes as its source like any;
- `part(FILE, suppressed: true)` in an assembly: Simplify already leaves such an instance out
  (Model::of has no body for it);
- `part(FILE, reference: true)`: checked, not in the BOM; Simplify includes it today (unchanged).

To take a model state as input, the language would first need named states in the document, say
`state NAME { suppress: [ids], params: {..}, instances: {occ: suppressed|visible}, view: {..} }`,
evaluated by the build as a variant of the document (as `schematic F erc VARIANT` does for
electronics), with a `--state NAME` on build and query. Simplify would then take `source:
"F.fg#NAME"`, record the state in the recipe, and refresh against that state's revision. A view
representation's hidden components would map to `exclude` picks. Not built here: it is a language
decision, reported to the coordinator.

Rerun:

    ~/occt-venv/bin/python research/simplify/step_corpus.py target/release/forgecad "--fillets 1000" OUT.jsonl STEP..
    python3 research/simplify/fillet_oracle.py target/release/forgecad 1000 $(git grep -l "fillet(" -- '*.fg')
    python3 research/simplify/fillet_oracle.py target/release/forgecad 1000 $(git grep -l "chamfer(" -- '*.fg') --kind chamfer
    python3 research/simplify/fillet_oracle.py target/release/forgecad 1000 $(git grep -l "hole(" -- '*.fg') --kind hole
