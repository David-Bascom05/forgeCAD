/-
A project's own post (research/cam/gaps-plan.md, area 3; kernel/forge-post `Dialect::user`,
`check_user`; interface/forge-cam-lang `Cam::post`).

A post is data: a table of templates, each a run of literal text and holes `{name}` that the
printer fills from the record it writes. No code runs. Two facts make a user's table safe to
post with:

* **Its text is released only when it reads back** (`released_reads_back`): forge-cam-lang
  certifies the motions its reader takes from the printed text, and releases the text only when
  those are the program's motions (the runtime G6 check, as for every post). Whatever a user's
  templates say, a released program's text means, to the reader, the path that was certified;
  a text that means anything else is refused (`refused_unless_reads_back`).
* **Only holes the printer fills are allowed** (`fill_known`, `fill_unknown_verbatim`): filling
  a template whose holes all have values leaves no hole in the text; a hole with no value is
  printed as it stands (`{name}` in the program), which is why `Dialect::user` refuses any
  placeholder no built-in post fills, and any key no post reads.
-/
import Mathlib

namespace ForgeCam.UserPost

/-! ### The release gate, for any post -/

/-- A post: a printer from a quantised program to text, and the reader of that text. -/
structure Post (P M : Type) where
  print : P → String
  read : String → Option (List M)

-- `motions`: the motions a program means (forge-post's `motions`)
variable {P M : Type} [DecidableEq M] (motions : P → List M)

/-- What the gate releases: the printed text, when it reads back as the program's motions. -/
def release (post : Post P M) (p : P) : Option String :=
  if post.read (post.print p) = some (motions p) then some (post.print p) else none

/-- **A released text reads back as the program**, for every post, a user's included. -/
theorem released_reads_back (post : Post P M) (p : P) (t : String)
    (h : release motions post p = some t) : post.read t = some (motions p) := by
  unfold release at h
  split at h
  · cases h; assumption
  · cases h

/-- **Nothing else is released**: a text that reads back otherwise (or not at all) is refused. -/
theorem refused_unless_reads_back (post : Post P M) (p : P)
    (h : post.read (post.print p) ≠ some (motions p)) : release motions post p = none := by
  simp [release, h]

/-- The certified path is the one the released text means: a property of the motions (the
certifier's verdict) holds of what the reader takes from the text. -/
theorem certified_is_read (post : Post P M) (p : P) (t : String) (C : List M → Prop)
    (hc : C (motions p)) (h : release motions post p = some t) :
    ∃ ms, post.read t = some ms ∧ C ms :=
  ⟨motions p, released_reads_back motions post p t h, hc⟩

/-! ### Templates: literal text and holes -/

/-- A piece of a template. -/
inductive Piece
  | lit (s : String)
  | hole (k : String)
  deriving DecidableEq, Repr

/-- A filled piece: a hole with a value is replaced, one without is printed as written. -/
def Piece.fill (env : String → Option String) : Piece → String
  | .lit s => s
  | .hole k => (env k).getD ("{" ++ k ++ "}")

/-- What is left unfilled: the holes with no value. -/
def unfilled (env : String → Option String) (t : List Piece) : List String :=
  t.filterMap fun
    | .lit _ => none
    | .hole k => if (env k).isSome then none else some k

/-- **Every hole known, none left**: a template whose holes all have values is filled whole. -/
theorem fill_known (env : String → Option String) (t : List Piece)
    (h : ∀ k, Piece.hole k ∈ t → (env k).isSome) : unfilled env t = [] := by
  unfold unfilled
  rw [List.filterMap_eq_nil_iff]
  intro x hx
  cases x with
  | lit s => rfl
  | hole k => simp [h k hx]

/-- **An unknown hole is printed verbatim**: a hole with no value comes out as `{k}`, in the
program, which is why a user's post may use only the holes the printer fills. -/
theorem fill_unknown_verbatim (env : String → Option String) (k : String) (h : env k = none) :
    (Piece.hole k).fill env = "{" ++ k ++ "}" := by
  simp [Piece.fill, h]

theorem unfilled_of_unknown (env : String → Option String) (t : List Piece) (k : String)
    (hk : Piece.hole k ∈ t) (h : env k = none) : k ∈ unfilled env t := by
  unfold unfilled
  rw [List.mem_filterMap]
  exact ⟨.hole k, hk, by simp [h]⟩

end ForgeCam.UserPost
