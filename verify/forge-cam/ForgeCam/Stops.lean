/-
Stops the user places before an op (research/cam/gaps-plan.md, area 5; interface/forge-cam-lang
`stop_of`, `Cam::post`; kernel/forge-post `Rec::Stop`, `Rec::OptionalStop`; the setup check
`setup_records`, PR #82's).

A program's records, as far as stops go: motions, program stops (M00) and optional stops
(M01). The certifier takes the motions; a stop moves nothing.

* `motions_insert_stop`: placing a stop of either kind anywhere leaves the motions the certifier
  checks unchanged.
* `optional_never_separates`: the setup check asks for a program stop between two setups; an
  optional stop (which the control may skip) never satisfies it, so inserting only optional
  stops cannot make a program the check refused pass.
* `program_stop_separates`: a program stop between them does.
-/
import Mathlib

namespace ForgeCam.Stops

/-- A record, as far as stops go. -/
inductive R (M : Type)
  | motion (m : M)
  | stop
  | optionalStop
  deriving DecidableEq

variable {M : Type}

/-- The motions the certifier checks. -/
def motions : List (R M) → List M
  | [] => []
  | .motion m :: rs => m :: motions rs
  | .stop :: rs => motions rs
  | .optionalStop :: rs => motions rs

theorem motions_append (a b : List (R M)) : motions (a ++ b) = motions a ++ motions b := by
  induction a with
  | nil => rfl
  | cons r rs ih => cases r <;> simp [motions, ih]

/-- **A stop moves nothing**: the motions with a stop of either kind placed anywhere. -/
theorem motions_insert_stop (a b : List (R M)) (s : R M) (hs : s = .stop ∨ s = .optionalStop) :
    motions (a ++ s :: b) = motions (a ++ b) := by
  rcases hs with rfl | rfl <;> simp [motions_append, motions]

/-- What the setup check asks between two setups' ops: a program stop among the records there. -/
def separates (between : List (R M)) : Prop := R.stop ∈ between

/-- **An optional stop never separates setups**: records with no program stop do not, however
many optional stops are added. -/
theorem optional_never_separates (between : List (R M)) (h : ¬ separates between) (n : ℕ) :
    ¬ separates (between ++ List.replicate n R.optionalStop) := by
  unfold separates at *
  intro hm
  rcases List.mem_append.1 hm with h1 | h2
  · exact h h1
  · have := List.eq_of_mem_replicate h2
    cases this

/-- **A program stop does.** -/
theorem program_stop_separates (a b : List (R M)) : separates (a ++ R.stop :: b) := by
  unfold separates; simp

end ForgeCam.Stops
