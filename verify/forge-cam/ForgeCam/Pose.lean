/-
A side-face setup's pose (research/cam/gaps-plan.md 1a; kernel/forge-cam `pose`,
`InProcess::rotated`; interface/forge-cam-lang `Cam::posed_part`).

A pose is a signed permutation of the axes: setup coordinate i is ± part coordinate σ i. In
floating point it is exact (each coordinate is moved, or negated, never rounded), so it is modelled
here over ℝ exactly.

* `dist_pose`: it keeps every squared distance: a clearance (or a gouge) shown between two bodies
  in the setup's frame is the same in the part's, so the checks G1–G6, made in the setup's frame,
  say the same of the part as modelled.
* `pose_injective`: two points of the part never meet in one.
* Carrying the stock across a side turn: the stock is the box less the regions it cleared;
  keeping only the box is more material, never less (`material_mono`, `box_only_superset`).
  Every check against the in-process stock holds of more material than is there (a rapid kept
  clear of it is clear of the real stock): so a side turn never weakens the certificate, only
  loses what earlier setups cleared.
-/
import Mathlib

namespace ForgeCam.Pose

/-- A pose: a permutation of the three axes and a sign for each. -/
structure Rot where
  σ : Equiv.Perm (Fin 3)
  s : Fin 3 → ℤ
  hs : ∀ i, s i = 1 ∨ s i = -1

/-- A point moved by the pose. -/
def Rot.apply (r : Rot) (p : Fin 3 → ℝ) : Fin 3 → ℝ := fun i => (r.s i : ℝ) * p (r.σ i)

/-- The squared distance. -/
def d2 (p q : Fin 3 → ℝ) : ℝ := ∑ i, (p i - q i) ^ 2

theorem sq_sign (r : Rot) (i : Fin 3) : ((r.s i : ℝ)) ^ 2 = 1 := by
  rcases r.hs i with h | h <;> simp [h]

/-- **A pose keeps every distance.** -/
theorem dist_pose (r : Rot) (p q : Fin 3 → ℝ) : d2 (r.apply p) (r.apply q) = d2 p q := by
  unfold d2 Rot.apply
  have : ∀ i, ((r.s i : ℝ) * p (r.σ i) - (r.s i : ℝ) * q (r.σ i)) ^ 2 = (p (r.σ i) - q (r.σ i)) ^ 2 := by
    intro i
    rw [← mul_sub, mul_pow, sq_sign, one_mul]
  simp_rw [this]
  exact Equiv.sum_comp r.σ (fun j => (p j - q j) ^ 2)

/-- **Two points never meet in one.** -/
theorem pose_injective (r : Rot) : Function.Injective r.apply := by
  intro p q h
  have hd := dist_pose r p q
  rw [h] at hd
  have h0 : d2 p q = 0 := by rw [← hd]; simp [d2]
  funext j
  have hsum : ∀ i ∈ Finset.univ, (p i - q i) ^ 2 = 0 :=
    (Finset.sum_eq_zero_iff_of_nonneg (fun i _ => sq_nonneg _)).1 h0
  have := hsum j (Finset.mem_univ _)
  have : p j - q j = 0 := pow_eq_zero_iff (n := 2) (by norm_num) |>.1 this
  linarith

/-- The in-process stock: the box less what was cleared. -/
def material {P : Type} (box : Set P) (cleared : List (Set P)) : Set P :=
  box \ ⋃ c ∈ cleared, c

/-- **Forgetting a cleared region leaves more material.** -/
theorem material_mono {P : Type} (box : Set P) (a b : List (Set P)) (h : ∀ c ∈ a, c ∈ b) :
    material box b ⊆ material box a := by
  intro x hx
  refine ⟨hx.1, ?_⟩
  intro hxa
  simp only [Set.mem_iUnion] at hxa
  obtain ⟨c, hc, hxc⟩ := hxa
  exact hx.2 (by simp only [Set.mem_iUnion]; exact ⟨c, h c hc, hxc⟩)

/-- **The box alone holds all the material** (a side turn keeps only it). -/
theorem box_only_superset {P : Type} (box : Set P) (cleared : List (Set P)) :
    material box cleared ⊆ material box [] :=
  material_mono box [] cleared (by simp)

/-- So a body clear of the box-only stock is clear of the real one. -/
theorem clear_of_superset {P : Type} (box body : Set P) (cleared : List (Set P))
    (h : Disjoint body (material box [])) : Disjoint body (material box cleared) :=
  h.mono_right (box_only_superset box cleared)

end ForgeCam.Pose
