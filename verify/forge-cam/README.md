# verify/forge-cam: CAM's L1

This folder proves the obligations G1–G6 of research/cam/design.md §5.2 in Lean 4.36.0 with Mathlib
v4.36.0, over ℝ. The executable parts run over ℚ or ℤ. There is no `sorry`, no `native_decide`,
and only the standard axioms (`lake env lean Axioms.lean`). CI: .github/workflows/forge-cam.yml.

```
lake exe cache get && lake build && lake env lean Axioms.lean
```

| file | what it proves |
|---|---|
| ForgeCam/SignedDist.lean | `sd`, the signed distance; `sd_translate`; `sd_le_sd_add_dist` (sd is 1-Lipschitz, for the lowering's μ). **`clear_of_frontier`**: take a connected body X and a closed set A. If X is at signed distance ≥ c > 0 from every frontier point of A, and some point of X is outside A, then every point of X is ≥ c from A. |
| ForgeCam/Hypograph.lean | **`sd_hyp_mono`, the lemma the 2.5D checker rests on**: for a body {z ∈ Z, ρ ≤ w(z)}, the signed distance is non-decreasing in ρ at fixed z. `sd_hyp_eq_sdRZ`: it depends only on (ρ, z). `sdRZ_le_sd`: a lower bound D on ρ gives sd ≥ sdRZ(D, z). Z and w are arbitrary. |
| ForgeCam/Spec.lean | **`G1in`**, no gouge deeper than ε_in: the cutter's ε_in-core never meets the part. Unlike G1, which is stated with the unsigned distance and says nothing at δ ≤ ε_in (a finish), it holds a finish to the tolerance. **`core_disjoint_of_frontier`** / `G1in_of_frontier` derive it from the runtime face check at −tol, given a connected core that reaches outside the part (forge-cam refuses a cutter no wider than the tolerance). `near_section_cthickening` and `near_section_sqrt`: G4's three-dimensional near-face rule, a section at z′ grown by √(g² − dz²), stays within g of P. The definitions of G1 (with ε_in), G2 (corrected, §7b, open form: T ∪ N stays out of the open c-neighbourhood of F on every piece; N misses int S); G2closed and G3. Declared removals: `target P Δ = P ∖ Δ`, `G1_target_iff`. `G4_held`: the leftover split exactly into "held by fixture" (inside the clamped region K) and "uncut". G4: `G4_lower` (P's (δ − ε)-thickening survives, from G1), `G4_part`, `G4_upper` (the leftover L = S_end ∖ cthickening covers the excess, is disjoint from the grown part, and is the least such set) and `leftover_slice` (per z band). |
| ForgeCam/Prism.lean | **The closed-form checker's soundness**: prism faces {σ ∈ S, h ∈ H}; planar or vertical moves (tip at (γ(s), ζ(s)), ζ(s) ∈ Zt; γ any curve). `clearFace_sound` covers one face. `Certified` packages what the checker establishes for one body against one closed set: its top is above the set, and each face lies within μ of a lowered face answered with lower ≥ c + μ. `certified_clear` turns that into clearance, and `hyp_preconnected` shows the tool bodies are connected. `G1_of_closedForm`, `G2closed_of_closedForm` (the closed form of G2, with a margin c' > c) and `G3_of_closedForm` give the obligations. |
| ForgeCam/Vise.lean | The vise as fixture.rs builds it (3e8a91d), a union of boxes. `frontier_box_subset` and `frontier_fixture_faces`: its frontier lies in its boxes' six prism faces each. `certified_vise`: the per-face verdicts make it `Certified`. `G2open_of_closedForm`: certified at exactly the clearance c, as forge-cam does it, the whole tool misses the open c-neighbourhood of the fixture; G2 is this open form (the master's decision); the closed F ⊕ B_c needs c' > c (`G2closed_of_closedForm`). `held_band`, `uncut_band`, `band_split`: G4's bands against the jaws' top. |
| ForgeCam/Fixture.lean | Soft jaws as forge-cam cuts them (5b32f0a): `softJaw = blank ∖ (M × [seat, top])`. `softJaw_seat`: if the held body is a stack of prisms whose sections each lie in M (forge-cam's exact seating check), and it meets the blank only within the grip heights, it misses the jaws. `softJaw_needs_grip` shows that last condition is needed. The earlier model: `jaw = blank ∖ ((H ⊕ B_k) ∩ slab)`. `jaw_seat` proves the held body misses the jaw, for any k, provided H meets the blank only inside the grip slab. `jaw_seat_needs_slab` shows that proviso is needed. |
| ForgeCam/Pocket.lean | **Pocket coverage** (`passes_cover`): offset passes at depths r + k·s from the original boundary, with 0 < s ≤ r, put every point of the opening R ∘ B_r within r of a pass. This is the void stock.rs assumes. |
| ForgeCam/PocketDrop.lean | **Dropping pass loops** (`drop_cover`, H.dropLoop): whatever `pocket_in` leaves out of pass k, if each dropped point's band within the stock box S lies in {depth ≥ r + (k+1)·s} ⊕ B_r, the kept passes still put every point of R ∘ B_r inside S within r of a pass; `passes_cover_from m` (passes j ≥ m cover what lies within r of depth ≥ r + m·s). |
| ForgeCam/Dist2.lean | **slab::dist's segment–segment candidates, exact** (over any ordered field, so they run over ℚ). `ptSegSq_le` / `ptSegSq_attained`: the end-or-perpendicular candidate is the least squared distance from a point to a segment. `segSegLo_le`: the low end (the four end-to-segment candidates if apart, else 0) is a lower bound for every pair of points. `segSegLo_attained`: when the segments are apart, it is attained. `clearFace_segSeg`: for a segment move against a wall over a segment, hypothesis (i) of `ClearFace` is proven, not assumed. `segSegLo_le_all` and `clearFace_segSeg_all` include degenerate segments (points: plunges and drill moves project to them). |
| ForgeCam/DistArc.lean | **slab::dist's candidates with arcs, sound over ℝ.**
- `dot_le_max_of_not_inSector`, the cone lemma: for a direction outside the sector, the nearer arc end is nearest. Proven by algebra, with no angles.
- `ptArcSq_le`: the point–arc candidate is a lower bound.
- `cross_eq_zero_of_arc_min`: first order on an arc.
- `segArcLo_le`: segment–arc (the end candidates, the centre's foot, the crossing).
- `arcArcLo_le`: arc–arc (the end candidates, the four line-of-centres candidates, the crossing, and |r1 − r2| for concentric arcs).
- `clearFace_segArc` and `arcArc_D` discharge `ClearFace` (i). |
| ForgeCam/Trim.lean | **The point-in-trim test and `dist_region`** (CAM 787239e). The trim's pieces: lines, and per arc its circle part plus two radial end pieces.
- `lineDec_sound`, `radial_misses`, `arcDec_sound`: each piece's decided `ray_side` count is the true number of meetings. Radial pieces are never met outside the gap, and decided rays meet no piece end and are tangent to no arc.
- `raySide_sound`, `raySide_classifies`, `pointSide_sound`: under the even-odd rule (`EvenOdd`, the region's meaning, assumed), a decided `classify` is exact.
- `distRegion_lower`: with the start classified outside and the frontier in the pieces, a piece bound is a region bound.
- `arcPiece_lower`: an arc's circle-part bound less the gap bounds its radial pieces.
- `clearFace_region` closes ClearFace (i) for flat faces.
- The stored ends (CAM 3a388e5): `segArcLo_shift` and `arcArcLo_shift` show that moving an arc's ends along their rays by at most g raises √lo by at most g. So `segArc_trim` and `arcArc_trim`: slab's max(0, √lo − 2g per arc) bounds the distance to the trim piece, radial pieces included. |
| ForgeCam/Shadow.lean | **The closed forms by symmetry** (shadow.rs, CAM 007ce37), S1–S4.
- `shadow_point`: a horizontal-distance bound into `sdRZ`.
- Plane: `frame_orthonormal`, `frame_gap` (the gap across and along), `plane_coord`, `line_coord`, `arc_coord`.
- Cone: `cone_factor` (the |c x + s y|² enclosure), `cone_radius`, `axis_gap`, `line_far`, `arc_far`, and `arc_near` (point–arc less the gap).
- Search: `shadow_cover`, `shadow_face`.
- `certified_clear_gen` carries a per-face bound of any face kind into the clearance. |
| ForgeCam/Halfspace.lean | `sd_ge_of_halfspace`: a tool lying in {D ≤ ⟪N, x⟫ − c} (N unit) has signed distance ≥ D from every point of the plane ⟪N, x⟫ = c, D of either sign: shadow.rs's `halfspace_bound` for plane faces, per piece of the move. |
| ForgeCam/Heights.lean | `apart_of_heights`, `setDist_of_heights`: a body at least c above a height T is at least c from anything at or under T; why forge-cam-lang skips building the staged stock when every checked body stays the clearance above the stock's top. |
| ForgeCam/PathEnds.lean | H.pathends, the metric core of `Move::path_gap`: `proj_near` (the stored end's ray meets the circle within 2ε of the true end), `chord_mono` (a circle point in the cone between the true end and that point is no farther from it). The cone decomposition of the whole arc is argued in the code (hyp). |
| ForgeCam/Turn.lean | **Turning (kernel/forge-turn)**: why a clearance in the (ρ, z) half-plane bounds the 3D one. `pi_lipschitz` (π(x, y, z) = (√(x² + y²), z) is 1-Lipschitz) and `turn_clear3` (a body whose π-image keeps d from H keeps d from the part of revolution π⁻¹H). `smear_le`, `smear_anti`, `abs_le_rho`: a body point at depth \|y\| ≤ t below centre height, at x ≥ xm ≥ 0, has ρ − x ≤ √(xm² + t²) − xm (check.rs's smear). `fold_clear`, `fold_sigma`, `sigma_mem`: the checks against the full section H ∪ mirror(H). `sep_axis_hull` (with `sep_axis`, `zono_eq_hull`): check.rs's one distance bound, a separating axis between the swept core's hull and an obstacle piece's hull. `rect_in_convex`: the in-process stock as columns stays a superset. `smear_hull`, `eroded_gap`: the smear vertex by vertex and eroded slabs. `turn_clear`, `turn_clear_ball`: the assembly through `clear_of_frontier`. Open: H.arc, T.model, T.cut, T.pieces (research/cam/turning.md). |
| ForgeCam/Machine.lean | G5 for 3-axis. `G5_line_iff`: a line move is within travel iff its ends are. `G5_arc`: an arc or helix is within travel if its circle's box is. `lineOkQ_iff`: the ℚ Bool check equals the ℝ spec. `G5rt_of_check`: the runtime check (posted F words against an outward-rounded lower end of max_feed · 10^k, S words in the rpm range) gives G5's runtime half. |
| ForgeCam/Post.lean | G6 for forge-post's motion subset. The printer is modal: G only on a mode change, an axis only when it changes, F only when the feed changes, and a null move is dropped. **`round_trip`**: `read (print p) = normalize (motions p)`. `G6` adds quantisation, with error ≤ ½·10^−d (`roundEven_isQuant`, ties to even). **`faulty_counterexample`**: the printer as of 155e2f2 reads a plunge back as a rapid. Work offsets and program stops (`wcs`, `stop`) are records too, and **`marks_round_trip`**: the text read back has exactly the program's offsets and stops, in order (what forge-cam-lang's `setup_records` checks on the records). Arc semantics: `arcFull_agrees` (the meant `full` equals the control's reading on every posted arc, as forge-post 4bfe2a2 compares), `arc2_safe` (with X, Y compared, a posted arc read as a full circle was planned as a full turn or more than a half turn) and `arc3_unsafe` (with all three compared, as in 0a4c189, a short helical arc is read as a full helical turn). |
| ForgeCam/Units.lean | Inch output. A word q at k decimals means q · u mm, u = 10^−k or 254/(10·10^k) in inches (`toMm`; `toMm_mm`: for mm the division by 10^k the read-back always did). `inch_within`, `mm_within`: the nearest word posts a length within half a unit (`inch4`: 0.00127 mm at 4 inch decimals). `inch_feed_ok_iff`: forge-cam-lang's integer test q·254 ≤ fmax·10^(k+1) is the feed limit in mm/min; `inch_feed_ok_of_enclosure`: its interval fallback is sound. `css_within`: a lathe's surface speed posted in whole ft/min is within 381/2500 m/min. |
| ForgeCam/UserPost.lean | A project's own post (data only). `released_reads_back`, `refused_unless_reads_back`, `certified_is_read`: for any printer and reader, a user's included, the gate releases a text only when it reads back as the program's motions, so the certified path is the one the released text means. `fill_known`: a template whose holes all have values is filled whole; `fill_unknown_verbatim`, `unfilled_of_unknown`: a hole with no value is printed as written, which is why `Dialect::user` refuses any placeholder no post fills. |
| ForgeCam/Overrides.lean | An op's own coolant and cutting data. `effective_op`, `effective_program`, `effective_default`: a path's coolant is the op's, else the program's, else its own. `posted_on_machine`: with each passed by `coolant_of`'s check, only off or a coolant the machine has is posted. `rpm_override_G5`: a lathe op's fixed rpm is held to the spindle's range by G5's runtime half (Machine.lean's `G5rt`). |
| ForgeCam/Comp.lean | Cutter radius compensation in wear mode: the certifier's grown pass. `shifted_sub_grown`: a body slice moved sideways by at most d lies in it grown by d. `resized_shifted_sub_grown`: resized by at most d' as well, in it grown by d + d' (the cutter by 2w, the rest by w). `clear_of_grown`: a clearance the grown body keeps is kept by every placement the wear register can make. |
| ForgeCam/Stops.lean | Stops the user places before an op. `motions_insert_stop`: a program or optional stop placed anywhere leaves the certified motions unchanged. `optional_never_separates`: an optional stop (M01) never satisfies the setup check's stop between setups; `program_stop_separates`: a program stop (M00) does. |
| ForgeCam/Chains.lean | A contour's chain of the part's own edges. `join_closed`: the loop the greedy join returns is closed (each segment starts where the one before ends, the last ends at the first's start); `join_length`: every named edge is used; `closed_reverse`, `closed_map`: turning the loop counter-clockwise and turning a part over keep it closed. |
| ForgeCam/Pose.lean | A side-face setup's pose, a signed permutation of the axes. `dist_pose`: it keeps every distance, so a check made in the setup's frame says the same of the part; `pose_injective`. `box_only_superset`, `clear_of_superset`: the stock carried across a side turn as its box alone is more material than is there, so a body clear of it is clear of the real stock. |
| ForgeCam/Rotated.lean | A part moved by a rotation that is not a quarter turn (a live tool's C angle, an indexed setup's tilt), in floating point. `near_trans`: within e of within m is within e + m; `clear_of_true`: if every point of the true moved part is within ε of the computed one and a body keeps k + ε from the computed one, it keeps k from the true one (the faces' mu grown by `Turn::eps`); `near_refl`. |
| ForgeCam/Patch.lean | Freeform faces as patches. `implicit_le_dist`: a 1-Lipschitz implicit zero on the surface bounds the distance from below; `cell_lower`: over a cell, its value at the centre less the cell's radius bounds every point's; `capsule_clear`: a ball cutter's swept capsule clear of the surface by the bound. |
| ForgeCam/Indexed.lean | An indexed setup (3+2, a 4th axis): G5 over every joint. `G5ix_line_iff`: in the machine's own frame at the held rotaries, a line move is within travel iff both ends are and every held rotary is; `swing_within_iff`: the index moves each rotary linearly, within its travel iff both ends are; `dc_short`: SINUMERIK's DC (a modulo axis to a position on the shortest path) reaches the position mod a turn and turns at most half a turn, as the reader plays it (`dcStep`, checked). |
| ForgeCam/TurnSecond.lean | A lathe's second operation. `flip_involutive`, `flip_dist`: turning the piece end for end keeps distances; `grown_holds`, `clear_of_carried`: the first's stock grown by more than the posted rounding holds the real piece, so a body clear of it is clear of the real stock; `grip_within`: the jaws close on a diameter within tol of the part. |

## The ℚ oracle (L6)

`lake env lean --run Oracle.lean < cases` answers `segseg`, `ptseg` and `apart` lines, exactly,
with the definitions proven in Dist2.lean. Numbers are written `n` or `n/d`, and an f64 as
m/2^k. Oracle.lean gives the format; tests/oracle.in and tests/oracle.out are checked in CI.
It runs interpreted: a native executable would compile all of Mathlib.

## What the checker's verdict means here

For one face, slab.rs answers `Clear { lower }` when two things hold:
- 0 ≤ D ≤ |σ − γ(s)| for every instant and section point, where D is the low end of
  `slab::dist`'s interval;
- lower ≤ sdRZ(D, h − z_t) for every height h of the face, which the Δ branch and bound gives.

`ClearFace` is exactly these two facts. Only D's low end matters, because of the monotonicity.

## Hypotheses, stated

- **The tool's body** is `hyp Z w` with Z an interval and w ≥ 0 on Z. tool.rs's rising side gives
  this.
- **The frontier** of the part, stock or fixture lies within μ of the checked (lowered) faces,
  and each verdict holds with lower ≥ c + μ (design.md §5.2's mu).
- **`TopAbove`**: the tool has an axis point whose height lies above the set, at every instant.
  Without it, a body wholly inside the set touches no face, and the face checks see nothing.
  ops::certify checks it on every move (`containment`, 01f0a30).
- **G2 and G3** are checked against the stock S₀ as it stood before the piece (S(s) ⊆ S₀),
  which is sound.

## Not covered yet

- ClearFace (i) is now proven for every face kind: segment–segment (Dist2); segment–arc and
  arc–arc (DistArc); flat regions (Trim). There are two stated conditions.
  - The even-odd rule (`EvenOdd`): the trim region's meaning, a Jordan-curve fact.
  - Arc ends: none needed beyond Piece.ok. Stored ends off the circle are covered by slab's
    lo − 2·gap (3a388e5), proven in `segArc_trim` and `arcArc_trim`.
- The arc forms have no ℚ executable: they need ℚ(√d).
- The interval arithmetic (L5) and the B&B checker for non-prism faces.
- The character level of G-code text: words to digits, and the dialect's templates.
- The Aeneas translation of forge-cam-geom and forge-post (L4).
