/-
A contour's chain of the part's own edges (research/cam/gaps-plan.md, area 1 "edge/chain
selection"; interface/forge-cam-lang `chain_loop`, `Cam::model_chain`, `Cam::heights_in`).

A segment runs from `a` to `b`; turned, from `b` to `a`. The edges a user names are joined greedily:
from the first, each next segment is the one (turned as it must be) starting where the loop ends;
the loop must close on its first segment's start. (The code matches ends within 1e-6 and then sets
each segment's start to the one before's end, so its loop closes exactly as modelled here.)

* `join_closed`: a loop the join returns is closed: each segment starts where the one before ends,
  and the last ends where the first starts.
* `join_length`: it holds as many segments as were named, every one used.
* `closed_reverse`: a closed loop walked backwards (each segment turned, in reverse order) is
  closed: so turning the loop counter-clockwise, and turning a part over (a mirror then a
  reversal), keep it closed.
* `closed_map`: so does any map of the points (the mirror `y ↦ -y` of a part turned over).

What the chain selects is only the path's shape: the certifier checks the posted path against the
whole model as before, so a chain never weakens certification.
-/
import Mathlib

namespace ForgeCam.Chains

variable {P : Type} [DecidableEq P]

/-- A segment, from `a` to `b`. -/
structure S (P : Type) where
  a : P
  b : P
  deriving DecidableEq

/-- The segment walked the other way. -/
def S.rev (s : S P) : S P := ⟨s.b, s.a⟩

/-- Each segment starts where the one before ends. -/
def linked (l : List (S P)) : Prop := List.IsChain (fun s t : S P => s.b = t.a) l

/-- A closed loop: some segment, linked, and the last ends where the first starts. -/
def closed (l : List (S P)) : Prop :=
  ∃ h : l ≠ [], linked l ∧ (l.getLast h).b = (l.head h).a

/-- The segment of `segs` continuing from `p` (turned if it must be), and the others. -/
def pick (p : P) : List (S P) → Option (S P × List (S P))
  | [] => none
  | s :: rest =>
    if s.a = p then some (s, rest)
    else if s.b = p then some (s.rev, rest)
    else (pick p rest).map fun (x, r) => (x, s :: r)

theorem pick_start {p : P} {segs : List (S P)} {x : S P} {r : List (S P)}
    (h : pick p segs = some (x, r)) : x.a = p := by
  induction segs generalizing x r with
  | nil => simp [pick] at h
  | cons s rest ih =>
    unfold pick at h
    split_ifs at h with h1 h2
    · cases h; exact h1
    · cases h; exact h2
    · cases hp : pick p rest with
      | none => simp [hp] at h
      | some v =>
        obtain ⟨x', r'⟩ := v
        simp [hp] at h
        obtain ⟨rfl, -⟩ := h
        exact ih hp

theorem pick_length {p : P} {segs : List (S P)} {x : S P} {r : List (S P)}
    (h : pick p segs = some (x, r)) : r.length + 1 = segs.length := by
  induction segs generalizing x r with
  | nil => simp [pick] at h
  | cons s rest ih =>
    unfold pick at h
    split_ifs at h with h1 h2
    · cases h; rfl
    · cases h; rfl
    · cases hp : pick p rest with
      | none => simp [hp] at h
      | some v =>
        obtain ⟨x', r'⟩ := v
        simp [hp] at h
        obtain ⟨-, rfl⟩ := h
        simp [ih hp]

/-- Continue a loop whose last segment is `last` with every one of `segs` (at most `n` steps:
as many as there are segments). -/
def grow : ℕ → S P → List (S P) → Option (List (S P))
  | _, _, [] => some []
  | 0, _, _ :: _ => none
  | n + 1, last, s :: rest =>
    match pick last.b (s :: rest) with
    | none => none
    | some (x, r) => (grow n x r).map (x :: ·)

theorem grow_spec (n : ℕ) (last : S P) (segs : List (S P)) (l : List (S P))
    (h : grow n last segs = some l) : linked (last :: l) ∧ l.length = segs.length := by
  induction n generalizing last segs l with
  | zero =>
    cases segs with
    | nil => simp [grow] at h; subst h; simp [linked, List.IsChain.singleton]
    | cons _ _ => simp [grow] at h
  | succ n ih =>
    cases segs with
    | nil => simp [grow] at h; subst h; simp [linked, List.IsChain.singleton]
    | cons s rest =>
      simp only [grow] at h
      cases hp : pick last.b (s :: rest) with
      | none => simp [hp] at h
      | some v =>
        obtain ⟨x, r⟩ := v
        rw [hp] at h
        cases hg : grow n x r with
        | none => simp [hg] at h
        | some l' =>
          simp [hg] at h
          subst h
          have hlen := pick_length hp
          obtain ⟨hl, hll⟩ := ih x r l' hg
          refine ⟨List.isChain_cons_cons.2 ⟨(pick_start hp).symm, hl⟩, ?_⟩
          simp at hlen ⊢; omega

/-- The join: from the first segment, every other continuing it, closing on its start. -/
def join : List (S P) → Option (List (S P))
  | [] => none
  | f :: rest =>
    (grow rest.length f rest).bind fun l =>
      if ((f :: l).getLast (by simp)).b = f.a then some (f :: l) else none

/-- **A joined loop is closed.** -/
theorem join_closed (segs l : List (S P)) (h : join segs = some l) : closed l := by
  cases segs with
  | nil => simp [join] at h
  | cons f rest =>
    simp only [join] at h
    cases hg : grow rest.length f rest with
    | none => simp [hg] at h
    | some l' =>
      simp only [hg, Option.bind_some] at h
      split_ifs at h with hc
      cases h
      have hl := (grow_spec _ f rest l' hg).1
      exact ⟨by simp, hl, hc⟩

/-- **Every named segment is used.** -/
theorem join_length (segs l : List (S P)) (h : join segs = some l) : l.length = segs.length := by
  cases segs with
  | nil => simp [join] at h
  | cons f rest =>
    simp only [join] at h
    cases hg : grow rest.length f rest with
    | none => simp [hg] at h
    | some l' =>
      simp only [hg, Option.bind_some] at h
      split_ifs at h with hc
      cases h
      simp [(grow_spec _ f rest l' hg).2]

omit [DecidableEq P] in
/-- Linked, walked backwards. -/
theorem linked_reverse (l : List (S P)) (h : linked l) : linked (l.reverse.map S.rev) := by
  unfold linked at *
  rw [List.isChain_map, List.isChain_reverse]
  refine List.IsChain.imp (fun a b hab => ?_) h
  simp [S.rev, hab]

omit [DecidableEq P] in
/-- **A closed loop walked backwards is closed.** -/
theorem closed_reverse (l : List (S P)) (h : closed l) : closed (l.reverse.map S.rev) := by
  obtain ⟨hne, hl, hc⟩ := h
  refine ⟨by simpa using hne, linked_reverse l hl, ?_⟩
  simp [List.getLast_map, List.head_map, List.getLast_reverse, List.head_reverse, S.rev, hc]

/-- A map of the points, segment by segment. -/
def S.map {Q : Type} (m : P → Q) (s : S P) : S Q := ⟨m s.a, m s.b⟩

omit [DecidableEq P] in
theorem linked_map {Q : Type} (m : P → Q) (l : List (S P)) (h : linked l) :
    linked (l.map (S.map m)) := by
  unfold linked at *
  rw [List.isChain_map]
  exact List.IsChain.imp (fun a b hab => by simp [S.map, hab]) h

omit [DecidableEq P] in
/-- **A closed loop mapped is closed** (the mirror of a part turned over). -/
theorem closed_map {Q : Type} (m : P → Q) (l : List (S P)) (h : closed l) :
    closed (l.map (S.map m)) := by
  obtain ⟨hne, hl, hc⟩ := h
  refine ⟨by simpa using hne, linked_map m l hl, ?_⟩
  simp [List.getLast_map, List.head_map, S.map, hc]

end ForgeCam.Chains
