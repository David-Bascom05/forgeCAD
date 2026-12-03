/-
A patch (research/cam/gaps-plan.md 1c; kernel/forge-cam-geom `check::Patch`,
`contact::patch_lower`; kernel/forge-cam `patch::ProcPatch`): a procedural face the checker knows
by the kernel's guarantees only.

* Its boxes: every point of it over a parameter box lies in `enclose`'s box. The branch and bound
  takes a cell's image as that box, so whatever it proves over the box holds of the face's points
  in it (the boxes' guarantee is the kernel's, named, not modelled here).
* Its distance bound: the kernel's implicit is zero on the surface and 1-Lipschitz. Then
  |implicit x| is at most the distance from x to any point of the surface (`implicit_le_dist`),
  and over a cell of points within h of its centre c, the distance from any of them to the
  surface is at least |implicit c| − h (`cell_lower`). `patch_lower` proves a capsule's core
  (the swept parallelogram) at least rho + target from the surface by such cells, so the
  capsule is at least target from it (`capsule_clear`).
-/
import Mathlib

namespace ForgeCam.Patch

variable {E : Type*} [PseudoMetricSpace E]

/-- **A 1-Lipschitz function zero on S is at most the distance to S.** -/
theorem implicit_le_dist {f : E → ℝ} (hf : LipschitzWith 1 f) {S : Set E}
    (h0 : ∀ s ∈ S, f s = 0) (x : E) : ∀ s ∈ S, |f x| ≤ dist x s := by
  intro s hs
  have h := hf.dist_le_mul x s
  simp only [NNReal.coe_one, one_mul] at h
  rw [Real.dist_eq, h0 s hs, sub_zero] at h
  exact h

/-- **Over a cell, the distance is at least the centre's bound less the cell's half-diagonal.** -/
theorem cell_lower {f : E → ℝ} (hf : LipschitzWith 1 f) {S : Set E}
    (h0 : ∀ s ∈ S, f s = 0) {c y : E} {h : ℝ} (hy : dist y c ≤ h) :
    ∀ s ∈ S, |f c| - h ≤ dist y s := by
  intro s hs
  have h1 := implicit_le_dist hf h0 c s hs
  have h2 : dist c s ≤ dist c y + dist y s := dist_triangle c y s
  rw [dist_comm c y] at h2
  linarith

/-- **A core proven rho + t from the surface keeps a capsule of radius rho t from it**: every
point of the capsule is within rho of a core point. -/
theorem capsule_clear {S K : Set E} {rho t : ℝ}
    (hk : ∀ k ∈ K, ∀ s ∈ S, rho + t ≤ dist k s) {x : E} {k : E} (hkK : k ∈ K)
    (hx : dist x k ≤ rho) : ∀ s ∈ S, t ≤ dist x s := by
  intro s hs
  have h1 := hk k hkK s hs
  have h2 : dist k s ≤ dist k x + dist x s := dist_triangle k x s
  rw [dist_comm k x] at h2
  linarith

end ForgeCam.Patch
