/-
Cutter radius compensation in wear mode (research/cam/gaps-plan.md, area 6; interface/forge-cam-lang
`comp_of`, `Cam::certify_posted`'s grown pass; kernel/forge-cam-geom `Body::grown`).

A tool body is a solid of revolution: at height z, the points within w(z) of its axis (the axis
through the tool's centre c in the plane). Under compensation the control moves the tool sideways
by what its wear register holds, at most d, and the cutter in it may differ from its nominal size
by up to d. The certifier checks every body grown by what that can do to it, over the posted
(nominal) path: so every placement the control can make is inside a solid that was certified.

* `shifted_sub_grown`: the body moved sideways by δ, |δ| ≤ d, lies in it grown by d.
* `resized_shifted_sub_grown`: the body with its radius changed by e (|e| ≤ d') and moved by δ
  (|δ| ≤ d) lies in it grown by d + d': for the cutter, 2w (the register's shift and the
  cutter's size), for the other bodies w.
* `clear_of_grown`: so a point the grown body keeps clear of is kept clear of by every such
  placement: the grown pass's clearance is a clearance of the compensated tool.
-/
import Mathlib

namespace ForgeCam.Comp

variable {E : Type*} [NormedAddCommGroup E]

/-- A body's slice at one height: the points of the plane within `r` of its axis `c`. -/
def slice (c : E) (r : ℝ) : Set E := {p | ‖p - c‖ ≤ r}

/-- **A shifted body is inside the grown one.** -/
theorem shifted_sub_grown (c δ : E) (r d : ℝ) (hδ : ‖δ‖ ≤ d) :
    slice (c + δ) r ⊆ slice c (r + d) := by
  intro p hp
  simp only [slice, Set.mem_ofPred_eq] at *
  calc ‖p - c‖ = ‖(p - (c + δ)) + δ‖ := by congr 1; abel
    _ ≤ ‖p - (c + δ)‖ + ‖δ‖ := norm_add_le _ _
    _ ≤ r + d := add_le_add hp hδ

/-- **A resized and shifted body is inside the body grown by both.** -/
theorem resized_shifted_sub_grown (c δ : E) (r e d d' : ℝ) (hδ : ‖δ‖ ≤ d) (he : e ≤ d') :
    slice (c + δ) (r + e) ⊆ slice c (r + (d + d')) := by
  intro p hp
  have := shifted_sub_grown c δ (r + e) d hδ hp
  simp only [slice, Set.mem_ofPred_eq] at *
  linarith

/-- **The grown pass's clearance is the compensated tool's**: a point the grown body keeps at
least `g` from (every point of the slice at least `g` away) is kept at least `g` from by the
body however the register moves and resizes it within the wear. -/
theorem clear_of_grown (c δ q : E) (r e d d' g : ℝ) (hδ : ‖δ‖ ≤ d) (he : e ≤ d')
    (hclear : ∀ p ∈ slice c (r + (d + d')), g ≤ ‖q - p‖) :
    ∀ p ∈ slice (c + δ) (r + e), g ≤ ‖q - p‖ := fun p hp =>
  hclear p (resized_shifted_sub_grown c δ r e d d' hδ he hp)

end ForgeCam.Comp
