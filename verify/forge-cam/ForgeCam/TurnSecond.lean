/-
A lathe's second operation (research/cam/gaps-plan.md 2a; kernel/forge-turn `Setup::start`,
`check_grip`, `profile::flip_z`; interface/forge-turn-lang `Turn::second_op`).

The half-plane is (ρ, z). The piece is turned end for end, z ↦ zf − z, and its stock is the first
operation's exact stock grown by d, more than the posted text's rounding moves any cut (e).

* `flip_involutive`, `flip_dist`: turning end for end twice is the identity, and it keeps every
  distance, so clearances checked in the second frame are the first's.
* `grown_holds`: a stock every point of which lies within e ≤ d of the computed one lies in the
  computed one grown by d: the carried stock holds the real one, so G3 against it is sound
  (a body clear of a superset is clear of the subset).
* `grip_within`: when what the jaws hold lies in the part grown by tol, every gripped point is
  within tol of the part: the jaws close on a turned diameter, not on stock left proud.
-/
import Mathlib

namespace ForgeCam.TurnSecond

/-- Turned end for end about zf. -/
def flip (zf : ℝ) (p : ℝ × ℝ) : ℝ × ℝ := (p.1, zf - p.2)

theorem flip_involutive (zf : ℝ) (p : ℝ × ℝ) : flip zf (flip zf p) = p := by
  simp [flip]

/-- The squared distance in the half-plane. -/
def d2 (p q : ℝ × ℝ) : ℝ := (p.1 - q.1) ^ 2 + (p.2 - q.2) ^ 2

theorem flip_dist (zf : ℝ) (p q : ℝ × ℝ) : d2 (flip zf p) (flip zf q) = d2 p q := by
  simp only [d2, flip]; ring

/-- A set grown by d: the points within d of it. -/
def grown (S : Set (ℝ × ℝ)) (d : ℝ) : Set (ℝ × ℝ) := {p | ∃ q ∈ S, d2 p q ≤ d ^ 2}

/-- **The carried stock holds the real one.** -/
theorem grown_holds (S R : Set (ℝ × ℝ)) (e d : ℝ) (he : 0 ≤ e) (hed : e ≤ d)
    (h : ∀ p ∈ R, ∃ q ∈ S, d2 p q ≤ e ^ 2) : R ⊆ grown S d := by
  intro p hp
  obtain ⟨q, hq, hpq⟩ := h p hp
  exact ⟨q, hq, le_trans hpq (pow_le_pow_left₀ he hed 2)⟩

/-- And a body clear of it is clear of the real stock. -/
theorem clear_of_carried (S R B : Set (ℝ × ℝ)) (d : ℝ) (hR : R ⊆ grown S d)
    (h : Disjoint B (grown S d)) : Disjoint B R :=
  h.mono_right hR

/-- **The jaws grip a turned diameter.** -/
theorem grip_within (held part : Set (ℝ × ℝ)) (tol : ℝ) (h : held ⊆ grown part tol) :
    ∀ p ∈ held, ∃ q ∈ part, d2 p q ≤ tol ^ 2 :=
  fun _ hp => h hp

end ForgeCam.TurnSecond
