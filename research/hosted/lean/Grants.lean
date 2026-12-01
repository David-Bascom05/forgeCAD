set_option autoImplicit false

/-!
# Sharing's grant rule (research/hosted/DESIGN.md §17.10, `interface/forge-server/src/sharing.rs`)

A scope is a path (a list of folder names); `[]` is the whole server. A grant at a scope reaches
every path below it, unless a **restricted** folder lies between: the innermost restricted folder
containing a path (`fenced`) cuts every grant made strictly above it. The effective role is the
highest role among the grants that reach.

This file proves the rule's properties the server relies on:

* `inherits` — with no restriction, a grant reaches every path below its scope;
* `cut_above` — a grant made strictly above the innermost restriction never reaches inside it;
* `inside_counts` — a grant made at or below that restriction (and above the path) does reach;
* `prefixes_comparable` — two prefixes of one path are comparable, so "the innermost restriction"
  (the deepest one, `sharing.rs`'s longest) is well defined;
* `effective_mono` — adding a grant never lowers anyone's effective role;
* `effective_is_max` — the effective role is at least each reaching grant's role.

Rust's `contains(scope, path)` is `Pre` on `/`-split paths; `Model::fence` picks the longest
restricted prefix; `Model::reasons` keeps the grants with `Pre g.scope p` and `Pre fence g.scope`.
-/

namespace Grants

/-- `Pre s p`: scope `s` contains path `p` (whole segments). -/
def Pre : List String → List String → Prop
  | [], _ => True
  | _ :: _, [] => False
  | a :: s, b :: p => a = b ∧ Pre s p

theorem pre_refl : ∀ p : List String, Pre p p
  | [] => trivial
  | _ :: p => ⟨rfl, pre_refl p⟩

theorem pre_trans : ∀ a b c : List String, Pre a b → Pre b c → Pre a c
  | [], _, _, _, _ => trivial
  | _ :: _, [], _, h, _ => h.elim
  | _ :: _, _ :: _, [], _, h => h.elim
  | _ :: a, _ :: b, _ :: c, ⟨h1, h2⟩, ⟨h3, h4⟩ => ⟨h1.trans h3, pre_trans a b c h2 h4⟩

theorem pre_antisymm : ∀ a b : List String, Pre a b → Pre b a → a = b
  | [], [], _, _ => rfl
  | [], _ :: _, _, h => h.elim
  | _ :: _, [], h, _ => h.elim
  | x :: a, y :: b, ⟨h1, h2⟩, ⟨_, h4⟩ => by rw [h1, pre_antisymm a b h2 h4]

/-- Two prefixes of one path are comparable. -/
theorem prefixes_comparable : ∀ a b p : List String, Pre a p → Pre b p → Pre a b ∨ Pre b a
  | [], _, _, _, _ => Or.inl trivial
  | _ :: _, [], _, _, _ => Or.inr trivial
  | _ :: _, _ :: _, [], h, _ => h.elim
  | _ :: a, _ :: b, _ :: p, ⟨h1, h2⟩, ⟨h3, h4⟩ =>
    match prefixes_comparable a b p h2 h4 with
    | Or.inl h => Or.inl ⟨h1.trans h3.symm, h⟩
    | Or.inr h => Or.inr ⟨h3.trans h1.symm, h⟩

inductive Role where
  | viewer | commenter | editor | admin
  deriving DecidableEq, Repr

def Role.rank : Role → Nat
  | .viewer => 1
  | .commenter => 2
  | .editor => 3
  | .admin => 4

structure Grant where
  scope : List String
  who : Nat
  role : Role

/-- `f` is the innermost restricted folder containing `p` (of the restrictions `R`). -/
def Fenced (R : List (List String)) (p f : List String) : Prop :=
  f ∈ R ∧ Pre f p ∧ ∀ f' ∈ R, Pre f' p → Pre f' f

/-- A grant reaches `p`: its scope contains `p`, and it is at or below the innermost restriction. -/
def Reaches (R : List (List String)) (p : List String) (g : Grant) : Prop :=
  Pre g.scope p ∧ ∀ f, Fenced R p f → Pre f g.scope

theorem inherits (p q : List String) (g : Grant) (h : Pre g.scope p) (hq : Pre p q) :
    Reaches [] q g :=
  ⟨pre_trans _ _ _ h hq, fun _ hf => absurd hf.1 (List.not_mem_nil)⟩

theorem cut_above (R : List (List String)) (p f : List String) (g : Grant)
    (hf : Fenced R p f) (hab : Pre g.scope f) (hne : g.scope ≠ f) : ¬ Reaches R p g := by
  intro ⟨_, hr⟩
  exact hne (pre_antisymm _ _ hab (hr f hf))

theorem inside_counts (R : List (List String)) (p f : List String) (g : Grant)
    (hf : Fenced R p f) (hin : Pre f g.scope) (hp : Pre g.scope p) : Reaches R p g := by
  refine ⟨hp, fun f' hf' => ?_⟩
  -- two innermost restrictions are equal: each contains the other
  have e : f' = f := pre_antisymm _ _ (hf.2.2 f' hf'.1 hf'.2.1) (hf'.2.2 f hf.1 hf.2.1)
  rw [e]
  exact hin

/-- The effective rank of the grants `gs` for account `a` on path `p` (0: no access), as the
maximum over the grants that reach it, given which grants reach (`r`). -/
def effective (r : Grant → Bool) (a : Nat) : List Grant → Nat
  | [] => 0
  | g :: gs => if r g && g.who == a then max g.role.rank (effective r a gs) else effective r a gs

theorem effective_mono (r : Grant → Bool) (a : Nat) (g : Grant) (gs : List Grant) :
    effective r a gs ≤ effective r a (g :: gs) := by
  simp only [effective]
  split
  · exact Nat.le_max_right _ _
  · exact Nat.le_refl _

theorem effective_is_max (r : Grant → Bool) (a : Nat) :
    ∀ gs : List Grant, ∀ g ∈ gs, r g = true → g.who = a → g.role.rank ≤ effective r a gs
  | [], _, h, _, _ => absurd h List.not_mem_nil
  | x :: xs, g, h, hr, hw => by
    simp only [effective]
    rcases List.mem_cons.mp h with e | e
    · subst e
      rw [if_pos (by simp [hr, hw])]
      exact Nat.le_max_left _ _
    · have ih := effective_is_max r a xs g e hr hw
      split
      · exact Nat.le_trans ih (Nat.le_max_right _ _)
      · exact ih

/-- The owner's example, checked: `acme` grants stop at the restricted `acme/purchased`. -/
example :
    let R := [["acme", "purchased"]]
    let bolt := ["acme", "purchased", "bolt.fg"]
    ¬ Reaches R bolt ⟨["acme"], 2, .editor⟩ ∧ Reaches R bolt ⟨["acme", "purchased"], 4, .editor⟩ := by
  refine ⟨?_, ?_⟩
  · exact cut_above _ _ ["acme", "purchased"] _
      ⟨List.mem_singleton.mpr rfl, ⟨rfl, rfl, trivial⟩, fun f' h _ => by
        rw [List.mem_singleton.mp h]; exact pre_refl _⟩
      ⟨rfl, trivial⟩ (by simp)
  · exact inside_counts _ _ ["acme", "purchased"] _
      ⟨List.mem_singleton.mpr rfl, ⟨rfl, rfl, trivial⟩, fun f' h _ => by
        rw [List.mem_singleton.mp h]; exact pre_refl _⟩
      (pre_refl _) ⟨rfl, rfl, trivial⟩

end Grants
