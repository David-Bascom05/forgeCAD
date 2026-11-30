/-
CAM's L1 (research/cam/design.md §5.2): the obligations G1–G4 for one operation, over ℝ³.
G5 is in ForgeCam/Machine.lean, G6 in ForgeCam/Post.lean.

- T: the cutter (the flutes). N: the non-cutting part (neck, shank, holder). Both are sets of
  points in the tool's frame (tip at the origin, axis +z).
- g s: the tool's placement at instant s ∈ [0, 1], a map of space (a translation for 3-axis).
- P: the target part. δ: the stock to leave. ε_in, ε_out: the tolerances.
- S s: the in-process stock at s. F s: the fixture and machine bodies at s.
-/
import ForgeCam.Hypograph

open Metric Set

namespace ForgeCam

/-- The instants of a piece. -/
abbrev I01 : Set ℝ := Icc 0 1

/-- The swept set Sw(X, g) = ⋃_{s ∈ [0,1]} g(s)·X. -/
def swept (X : Set E3) (g : ℝ → E3 → E3) : Set E3 := ⋃ s ∈ I01, g s '' X

/-- **G1, no gouge**, with the inner tolerance: every point the cutter reaches is at least
δ − ε_in from the part. -/
def G1 (T P : Set E3) (g : ℝ → E3 → E3) (δ εin : ℝ) : Prop :=
  ∀ s ∈ I01, ∀ x ∈ g s '' T, ∀ y ∈ P, δ - εin ≤ dist x y

/-- **G2 (corrected, design.md §7b; the open form, the master's decision 2026-11-23)**: on every
piece kind, the whole tool T ∪ N stays out of the open c-neighbourhood of the fixture,
{x | dist(x, F(s)) < c}; and the non-cutting part never meets the stock's interior. -/
def G2 (T N : Set E3) (S F : ℝ → Set E3) (g : ℝ → E3 → E3) (c : ℝ) : Prop :=
  ∀ s ∈ I01, Disjoint (g s '' (T ∪ N)) (thickening c (F s)) ∧ Disjoint (g s '' N) (interior (S s))

/-- The stronger closed form: out of F(s) ⊕ B_c itself (no graze at exactly c). -/
def G2closed (T N : Set E3) (S F : ℝ → Set E3) (g : ℝ → E3 → E3) (c : ℝ) : Prop :=
  ∀ s ∈ I01, Disjoint (g s '' (T ∪ N)) (cthickening c (F s)) ∧ Disjoint (g s '' N) (interior (S s))

/-- **G3, no cutting on a non-cutting move** (rapids and links). -/
def G3 (T : Set E3) (S : ℝ → Set E3) (g : ℝ → E3 → E3) : Prop :=
  ∀ s ∈ I01, Disjoint (g s '' T) (interior (S s))

/-- The in-process stock after a piece: S₀ less the interior of what the cutter swept. -/
def stockAfter (S₀ : Set E3) (T : Set E3) (g : ℝ → E3 → E3) : Set E3 :=
  S₀ \ interior (swept T g)

/-- The ε-core of a body: its points deeper than ε inside it. -/
def core (X : Set E3) (ε : ℝ) : Set E3 := {x ∈ X | ε < infDist x Xᶜ}

/-- **G1in, no gouge deeper than ε_in**, the statement that still says something on a finish.
`G1` reads `δ − ε_in ≤ dist x y` with the unsigned distance, so at δ ≤ ε_in (leave 0, a finish) it
holds for every path. G1in says where the cutter overlaps the part, it does so only within ε_in of
its own surface: the cutter's ε_in-core never meets P. A cutter plunged deeper than ε_in into the
part fails it. -/
def G1in (T P : Set E3) (g : ℝ → E3 → E3) (εin : ℝ) : Prop :=
  ∀ s ∈ I01, Disjoint (core (g s '' T) εin) P

/-- **G1in from the face checks.** Take the placed cutter X and a closed part P whose frontier lies
in the checked faces F. Suppose X's ε-core is connected and reaches outside P, and every face point
is at signed distance at least −ε from X: no face point lies more than ε deep in X (the runtime
check at limit −tol). Then the core misses P. No connectivity of X itself is needed, only of its
core. The runtime half: a rising-side cutter (tool.rs) wider than 2ε has a connected core, and
forge-cam refuses a cutter no wider than the tolerance (`bad_limit`, ops.rs). -/
theorem core_disjoint_of_frontier {X P F : Set E3} {ε : ℝ} (hP : IsClosed P)
    (hF : frontier P ⊆ F) (hcore : IsPreconnected (core X ε)) (hout : ∃ x ∈ core X ε, x ∉ P)
    (hcl : ∀ f ∈ F, -ε ≤ sd X f) : Disjoint (core X ε) P := by
  -- no core point is on P's frontier (it would be more than ε deep in X)
  have hfr : ∀ f ∈ frontier P, f ∉ core X ε := by
    intro f hf hfc
    have h1 := hcl f (hF hf)
    have : sd X f = -infDist f Xᶜ := by simp [sd, hfc.1]
    have h2 := hfc.2
    linarith
  -- so the core, connected and reaching outside P, lies outside P
  have hsplit : core X ε ⊆ interior P ∪ Pᶜ := by
    intro z hz
    by_cases hzP : z ∈ P
    · left
      by_contra hzi
      have hzf : z ∈ frontier P := by rw [frontier, hP.closure_eq]; exact ⟨hzP, hzi⟩
      exact hfr z hzf hz
    · right; exact hzP
  obtain ⟨y, hy, hyP⟩ := hout
  have hin : core X ε ⊆ Pᶜ := hcore.subset_right_of_subset_union isOpen_interior
    hP.isOpen_compl (disjoint_compl_right.mono_left interior_subset) hsplit ⟨y, hy, hyP⟩
  exact Set.disjoint_left.mpr fun x hx hxP => hin hx hxP

/-- G1in for a piece from the checks at each instant. -/
theorem G1in_of_frontier {T P F : Set E3} {g : ℝ → E3 → E3} {εin : ℝ} (hP : IsClosed P)
    (hF : frontier P ⊆ F)
    (hcore : ∀ s ∈ I01, IsPreconnected (core (g s '' T) εin))
    (hout : ∀ s ∈ I01, ∃ x ∈ core (g s '' T) εin, x ∉ P)
    (hcl : ∀ s ∈ I01, ∀ f ∈ F, -εin ≤ sd (g s '' T) f) : G1in T P g εin :=
  fun s hs => core_disjoint_of_frontier hP hF (hcore s hs) (hout s hs) (hcl s hs)

/-- G1 in its swept-set form: the swept cutter misses the open (δ − ε)-thickening of P. -/
theorem G1_iff_swept {T P : Set E3} {g : ℝ → E3 → E3} {δ εin : ℝ} :
    G1 T P g δ εin ↔ ∀ x ∈ swept T g, ∀ y ∈ P, δ - εin ≤ dist x y := by
  simp only [G1, swept, mem_iUnion]
  constructor
  · rintro h x ⟨s, hs, hx⟩ y hy; exact h s hs x hx y hy
  · intro h s hs x hx y hy; exact h x ⟨s, hs, hx⟩ y hy

/-- **G4, the lower half**: what G1 promises about the result. If the open (δ − ε)-thickening of
P was in the stock, it is still there after the piece; so is P. -/
theorem G4_lower {S₀ T P : Set E3} {g : ℝ → E3 → E3} {δ εin : ℝ} (h1 : G1 T P g δ εin)
    (hS : thickening (δ - εin) P ⊆ S₀) : thickening (δ - εin) P ⊆ stockAfter S₀ T g := by
  intro z hz
  refine ⟨hS hz, fun hzi => ?_⟩
  obtain ⟨y, hy, hd⟩ := mem_thickening_iff.mp hz
  have := (G1_iff_swept.mp h1) z (interior_subset hzi) y hy
  linarith

theorem G4_part {S₀ T P : Set E3} {g : ℝ → E3 → E3} {δ εin : ℝ} (h1 : G1 T P g δ εin)
    (hpos : 0 < δ - εin) (hS : P ⊆ S₀) : P ⊆ stockAfter S₀ T g := by
  intro z hz
  refine ⟨hS hz, fun hzi => ?_⟩
  have := (G1_iff_swept.mp h1) z (interior_subset hzi) z hz
  simp at this; linarith

/-- The leftover: what of the result lies beyond P grown by δ + ε_out. -/
noncomputable def leftover (Send P : Set E3) (r : ℝ) : Set E3 := Send \ cthickening r P

/-- **G4, the upper half**: S_end ⊆ (P ⊕ B_r) ∪ L, and the reported L is exact. It covers
every excess point, it holds no point within r of P, and it is the least set that covers. -/
theorem G4_upper (Send P : Set E3) (r : ℝ) :
    Send ⊆ cthickening r P ∪ leftover Send P r ∧
    Disjoint (leftover Send P r) (cthickening r P) ∧
    ∀ L, Send ⊆ cthickening r P ∪ L → leftover Send P r ⊆ L := by
  refine ⟨fun x hx => ?_, disjoint_sdiff_left, fun L hL x hx => ?_⟩
  · by_cases h : x ∈ cthickening r P
    · exact Or.inl h
    · exact Or.inr ⟨hx, h⟩
  · rcases hL hx.1 with h | h
    · exact absurd h hx.2
    · exact h

/-- G4 by z bands (how the 2.5D stock reports it): the leftover's slice at each height is the
result's slice less the grown part's slice, so a per-band exact computation is the exact L. -/
theorem leftover_slice (Send P : Set E3) (r z : ℝ) :
    {p ∈ leftover Send P r | p 2 = z} = {p ∈ Send | p 2 = z} \ cthickening r P := by
  ext p; simp only [leftover, mem_ofPred_eq, mem_sdiff]; tauto

/-! ### Declared removals and the fixture (design.md §7b) -/

/-- The part less its declared removals Δ (an edge break, a cosmetic thread): G1 and G4 are
stated for P' = P ∖ Δ, never with a blanket tolerance. -/
def target (P Δ : Set E3) : Set E3 := P \ Δ

/-- G1 for a smaller part is weaker. So G1 for P implies it for P', and removing Δ relaxes G1
exactly on Δ: every point of P outside Δ keeps its full clearance. -/
theorem G1_mono_part {T P P' : Set E3} {g : ℝ → E3 → E3} {δ εin : ℝ} (h : P' ⊆ P)
    (h1 : G1 T P g δ εin) : G1 T P' g δ εin :=
  fun s hs x hx y hy => h1 s hs x hx y (h hy)

theorem G1_target_iff {T P Δ : Set E3} {g : ℝ → E3 → E3} {δ εin : ℝ} :
    G1 T (target P Δ) g δ εin ↔
      ∀ s ∈ I01, ∀ x ∈ g s '' T, ∀ y ∈ P, y ∉ Δ → δ - εin ≤ dist x y := by
  simp only [G1, target, Set.mem_sdiff]
  constructor
  · intro h s hs x hx y hy hyΔ; exact h s hs x hx y ⟨hy, hyΔ⟩
  · intro h s hs x hx y ⟨hy, hyΔ⟩; exact h s hs x hx y hy hyΔ

/-- The leftover split by its reason: the region K held in the fixture ("held by fixture"),
and the rest ("uncut"). -/
noncomputable def leftoverHeld (Send P : Set E3) (r : ℝ) (K : Set E3) : Set E3 := leftover Send P r ∩ K
noncomputable def leftoverUncut (Send P : Set E3) (r : ℝ) (K : Set E3) : Set E3 := leftover Send P r \ K

/-- **G4 with the clamped region.** The two lists together are the exact leftover, they do not
overlap, and the held list is exactly the excess inside the clamped region. -/
theorem G4_held (Send P : Set E3) (r : ℝ) (K : Set E3) :
    Send ⊆ cthickening r P ∪ (leftoverHeld Send P r K ∪ leftoverUncut Send P r K) ∧
    leftoverHeld Send P r K ∪ leftoverUncut Send P r K = leftover Send P r ∧
    Disjoint (leftoverHeld Send P r K) (leftoverUncut Send P r K) ∧
    leftoverHeld Send P r K = (Send ∩ K) \ cthickening r P := by
  have hu : leftoverHeld Send P r K ∪ leftoverUncut Send P r K = leftover Send P r :=
    Set.inter_union_sdiff _ _
  refine ⟨?_, hu, ?_, ?_⟩
  · rw [hu]; exact (G4_upper Send P r).1
  · exact Set.disjoint_left.mpr fun x h1 h2 => h2.2 h1.2
  · ext x; simp only [leftoverHeld, leftover, Set.mem_inter_iff, Set.mem_sdiff]; tauto

/-! ### G4 near faces: the three-dimensional rule (forge-cam-lang, 3bb5cd3) -/

/-- **A section at another height, grown by √(g² − dz²), stays within g of the part.** If a point
is within dz of height z′ and its xy is within ρ of a point (x, y, z′) of P, with ρ² + dz² ≤ g²,
then it is within g of P. forge-cam uses this to cover a band's material from a section taken at
z′ just past the band (dz the band's farthest height from z′): the leftover it reports is then
an exact superset, as G4_upper needs. -/
theorem near_section_cthickening {P : Set E3} {p q : E3} {g ρ dz : ℝ} (hq : q ∈ P)
    (hz : |p 2 - q 2| ≤ dz) (hxy : (p 0 - q 0) ^ 2 + (p 1 - q 1) ^ 2 ≤ ρ ^ 2)
    (_hρ : 0 ≤ ρ) (_hdz : 0 ≤ dz) (hg : ρ ^ 2 + dz ^ 2 ≤ g ^ 2) (hg0 : 0 ≤ g) :
    p ∈ cthickening g P := by
  refine mem_cthickening_of_dist_le p q g P hq ?_
  rw [dist3]
  have h2 : (p 2 - q 2) ^ 2 ≤ dz ^ 2 := by
    rw [← sq_abs]; exact pow_le_pow_left₀ (abs_nonneg _) hz 2
  calc √((p 0 - q 0) ^ 2 + (p 1 - q 1) ^ 2 + (p 2 - q 2) ^ 2) ≤ √(g ^ 2) :=
        Real.sqrt_le_sqrt (by linarith)
    _ = g := Real.sqrt_sq hg0

/-- The form forge-cam computes: ρ = √(g² − dz²). -/
theorem near_section_sqrt {P : Set E3} {p q : E3} {g dz : ℝ} (hq : q ∈ P)
    (hz : |p 2 - q 2| ≤ dz) (hdz : 0 ≤ dz) (hgd : dz ≤ g)
    (hxy : (p 0 - q 0) ^ 2 + (p 1 - q 1) ^ 2 ≤ (√(g ^ 2 - dz ^ 2)) ^ 2) :
    p ∈ cthickening g P := by
  have hg0 : 0 ≤ g := hdz.trans hgd
  have hs : (√(g ^ 2 - dz ^ 2)) ^ 2 = g ^ 2 - dz ^ 2 :=
    Real.sq_sqrt (by nlinarith)
  exact near_section_cthickening hq hz hxy (Real.sqrt_nonneg _) hdz (by rw [hs]; linarith) hg0

end ForgeCam
