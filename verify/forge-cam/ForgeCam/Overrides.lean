/-
An op's own cutting data and coolant (research/cam/gaps-plan.md, area 4; interface/forge-cam-lang
`coolant_of`, `Cam::post`; interface/forge-turn-lang `tool_of`, the op closure; kernel/forge-turn
post.rs `QRec::Coolant`).

* **Precedence** (`effective`): a milling path's coolant is the op's own, else the program's,
  else the path's default; `effective_op`, `effective_program`, `effective_default` say which
  wins when.
* **Only a coolant the machine has is posted** (`posted_on_machine`): every coolant `coolant_of`
  passes is off or in the machine's list, so every posted coolant code is one the machine has.
* **A lathe op's own speed is checked as any** (`rpm_override_G5`): the op's fixed rpm is a
  posted S word, and G5's runtime half holds of it exactly when it is in the spindle's range
  (Machine.lean's `G5rt`); a feed override changes only the feed word, which the same check
  takes (`G5rt_of_check`).
-/
import Mathlib
import ForgeCam.Machine

namespace ForgeCam.Overrides

/-- The coolants. -/
inductive Coolant
  | flood | mist | through | off
  deriving DecidableEq, Repr

/-- The coolant posted for a path: the op's own, else the program's, else the path's. -/
def effective (op prog : Option Coolant) (path : Coolant) : Coolant :=
  (op.or prog).getD path

theorem effective_op (c : Coolant) (prog : Option Coolant) (path : Coolant) :
    effective (some c) prog path = c := rfl

theorem effective_program (c : Coolant) (path : Coolant) :
    effective none (some c) path = c := rfl

theorem effective_default (path : Coolant) : effective none none path = path := rfl

/-- `coolant_of`'s check: off, or one of the machine's coolants. -/
def allowed (machine : List Coolant) (c : Coolant) : Bool :=
  c = .off || machine.contains c

/-- **Only a coolant the machine has is posted**: where the op's and the program's coolants
were each passed by the check, and the path's default is one the machine has (or off), the
posted coolant is off or one the machine has. -/
theorem posted_on_machine (machine : List Coolant) (op prog : Option Coolant) (path : Coolant)
    (hop : ∀ c, op = some c → allowed machine c) (hprog : ∀ c, prog = some c → allowed machine c)
    (hpath : allowed machine path) : allowed machine (effective op prog path) := by
  cases op with
  | some c => exact hop c rfl
  | none =>
    cases prog with
    | some c => exact hprog c rfl
    | none => exact hpath

/-- **A lathe op's fixed speed is held to the spindle's range**: G5's runtime half holds of the
posted words with the op's rpm among them exactly when the rest hold and that rpm is in range. -/
theorem rpm_override_G5 (fmax rmin rmax : ℝ) (k : ℕ) (feeds speeds : List ℤ) (n : ℤ) :
    G5rt fmax rmin rmax k feeds (n :: speeds) ↔
      G5rt fmax rmin rmax k feeds speeds ∧ rmin ≤ (n : ℝ) ∧ (n : ℝ) ≤ rmax := by
  unfold G5rt
  constructor
  · rintro ⟨hf, hs⟩
    exact ⟨⟨hf, fun m hm => hs m (List.mem_cons_of_mem _ hm)⟩, hs n List.mem_cons_self⟩
  · rintro ⟨⟨hf, hs⟩, hn⟩
    refine ⟨hf, fun m hm => ?_⟩
    rcases List.mem_cons.1 hm with rfl | hm
    · exact hn
    · exact hs m hm

end ForgeCam.Overrides
