/-
A part moved by a rotation that is not a quarter turn (a lathe's C angle, a 3+2 tilt):
kernel/forge-cam `pose::Turn`, `pose::grow`.

Its rows are computed in floating point, so the moved part is not the true one: each of its
points is within ε of a point of the true part and back (`Turn::eps`, an interval bound on the
rounding; the floating-point arithmetic itself is not modelled here, as nowhere in this tree).
The checker's faces already stand for the part only to within their mu (the part's own LINEAR,
lower.rs): `grow` adds ε to every mu.

* `near_trans`: within ε of within μ is within μ + ε: the faces grown by ε stand for the true
  part as the faces stood for the computed one.
* `clear_of_true`: a body kept k + ε clear of the computed part is kept k clear of the true one.
  With `near_trans`, every clearance the checker proves by mu more against the grown faces holds
  of the part as truly turned: the certificate is never weaker for the rounding, only ε more
  conservative.
-/
import Mathlib

namespace ForgeCam.Rotated

variable {E : Type*} [PseudoMetricSpace E]

/-- Every point of `A` is within `e` of a point of `B`. -/
def Near (A B : Set E) (e : ℝ) : Prop := ∀ a ∈ A, ∃ b ∈ B, dist a b ≤ e

/-- **Within ε of within μ is within μ + ε.** -/
theorem near_trans {A B C : Set E} {e m : ℝ} (h1 : Near A B e) (h2 : Near B C m) :
    Near A C (m + e) := by
  intro a ha
  obtain ⟨b, hb, hab⟩ := h1 a ha
  obtain ⟨c, hc, hbc⟩ := h2 b hb
  refine ⟨c, hc, ?_⟩
  calc dist a c ≤ dist a b + dist b c := dist_triangle a b c
    _ ≤ e + m := add_le_add hab hbc
    _ = m + e := add_comm e m

/-- **Clear of the computed part by k + ε is clear of the true part by k.** -/
theorem clear_of_true {T C X : Set E} {e k : ℝ} (hn : Near T C e)
    (hc : ∀ x ∈ X, ∀ c ∈ C, k + e ≤ dist x c) : ∀ x ∈ X, ∀ t ∈ T, k ≤ dist x t := by
  intro x hx t ht
  obtain ⟨c, hcC, htc⟩ := hn t ht
  have h1 := hc x hx c hcC
  have h2 : dist x c ≤ dist x t + dist t c := dist_triangle x t c
  linarith

/-- A turn by a whole number of quarter turns is computed exactly (`Turn::about_z`, `Turn::of`):
ε = 0 loses nothing. -/
theorem near_refl (A : Set E) : Near A A 0 := fun a ha => ⟨a, ha, by simp⟩

end ForgeCam.Rotated
