import ForgeLang.Builtins
import ForgeLang.FamiliesArgs

/-!
# Extensions taken only where the old evaluator refused

Some extensions of the part language add no name to the part's namespace. They make the
evaluator take a call or a form that it refused before:

* a keyword argument a built-in did not take (`construction:` on every curve and shape of a
  sketch: `Args::bind` refused it, `UnknownArg`);
* a method a value did not have (`S.region(at: ..)` on a sketch: the call fell to evaluating
  `S.region`, an unknown member, or an entity named `region`, which is not callable);
* a value where a name was unbound (`sketch S(on: space)` with no binding `space`: `space` is
  no built-in or constant, so it was `UnknownName`).

Such an extension is conservative. Every document the old evaluator accepted gets the same
result from the new one, because the old run never reached the changed case. This file proves it
once for any evaluation built by binds over a call oracle (`Prog.run_extend`), and then for each
form above:

* `construction_args`: a curve's argument list gains `construction`, so every call it took is
  still taken (`Families.checkArgs_extend`), the lists being the Rust's `Args::bind` lists;
* `method_extend`: a method table extended where the old lookup failed;
* `space_unbound`: `space`, unbound and in no built-in list, resolves to `unknown`, so the old
  `sketch S(on: space)` failed there.

`extend_conservative` brings the three together: an evaluator that agrees with the old one
wherever the old one succeeded leaves every accepted document as it was.

Not modelled: what the new forms compute (the arrangement's faces, a sketch in space's solve).
-/

namespace ForgeLang
namespace Extension

/-- An evaluation that asks an oracle (built-ins, members, names) and goes on with each answer,
or stops with an error: every part of the evaluator is built this way from its calls. -/
inductive Prog (Q A E V : Type) where
  | done : V → Prog Q A E V
  | fail : E → Prog Q A E V
  | ask : Q → (A → Prog Q A E V) → Prog Q A E V

/-- The evaluation run with an oracle: the first failure stops it. -/
def Prog.run {Q A E V : Type} (o : Q → Except E A) : Prog Q A E V → Except E V
  | .done v => .ok v
  | .fail e => .error e
  | .ask q k => match o q with
    | .ok a => (k a).run o
    | .error e => .error e

/-- `n` extends `o` where `o` refused: it answers as `o` wherever `o` answered. -/
def Extends {Q A E : Type} (o n : Q → Except E A) : Prop :=
  ∀ q a, o q = .ok a → n q = .ok a

/-- What evaluated with the old oracle evaluates to the same with the new one. -/
theorem Prog.run_extend {Q A E V : Type} (o n : Q → Except E A) (h : Extends o n) :
    ∀ (p : Prog Q A E V) (v : V), p.run o = .ok v → p.run n = .ok v
  | .done _, _, hv => hv
  | .fail _, _, hv => by simp [Prog.run] at hv
  | .ask q k, v, hv => by
    simp only [Prog.run] at hv ⊢
    cases hq : o q with
    | error e => simp [hq] at hv
    | ok a =>
      rw [hq] at hv
      rw [h q a hq]
      exact Prog.run_extend o n h (k a) v hv

/-- An oracle extended only where the old one failed, its new answers anything. -/
def extendWhere {Q A E : Type} (o : Q → Except E A) (new : Q → Option A) (q : Q) : Except E A :=
  match o q with
  | .ok a => .ok a
  | .error e => match new q with
    | some a => .ok a
    | none => .error e

theorem extendWhere_extends {Q A E : Type} (o : Q → Except E A) (new : Q → Option A) :
    Extends o (extendWhere o new) := by
  intro q a h
  simp [extendWhere, h]

/-- Any such extension leaves every accepted evaluation as it was. -/
theorem extend_conservative {Q A E V : Type} (o : Q → Except E A) (new : Q → Option A)
    (p : Prog Q A E V) (v : V) (h : p.run o = .ok v) : p.run (extendWhere o new) = .ok v :=
  Prog.run_extend o _ (extendWhere_extends o new) p v h

/-! ## `construction:` on every curve and shape

The keyword lists `Args::bind` checks in `builtins.rs` (and the `path` block's in `eval.rs`),
before and after. A list's positionals are its first names. A hull's items are positional (any
number), so `construction` is its one keyword. -/

def lineArgs : List Name := ["a", "b", "construction"]
def arcArgs : List Name := ["center", "from", "to", "cw"]
def circleArgs : List Name := ["center", "r"]
def ellipseArgs : List Name := ["center", "major", "b"]
def earcArgs : List Name := ["center", "major", "b", "from", "to", "cw"]
def rectArgs : List Name := ["center", "size", "corner"]
def slotArgs : List Name := ["a", "b", "r"]
def hullArgs : List Name := []
def polyArgs : List Name := ["points", "closed"]
def splineArgs : List Name :=
  ["points", "closed", "cv", "degree", "knots", "weights", "start_slope", "end_slope"]
def pathArgs : List Name := ["start", "closed"]

/-- The curves and shapes that gained `construction`, with their lists before. -/
def curves : List (Name × List Name) :=
  [("arc", arcArgs), ("circle", circleArgs), ("ellipse", ellipseArgs), ("earc", earcArgs),
   ("rect", rectArgs), ("slot", slotArgs), ("hull", hullArgs), ("poly", polyArgs),
   ("spline", splineArgs), ("path", pathArgs)]

/-- Each takes every call it took (`line` had `construction` already). -/
theorem construction_args (f : Name) (before : List Name) (_h : (f, before) ∈ curves)
    (gs : List Name) (ok : Families.checkArgs f before gs = .ok ()) :
    Families.checkArgs f (before ++ ["construction"]) gs = .ok () :=
  Families.checkArgs_extend f ["construction"] ok

/-- A call that gives `construction` was refused before by every one of them. -/
theorem construction_was_refused (f : Name) (before : List Name) (h : (f, before) ∈ curves)
    (gs : List Name) (hg : "construction" ∈ gs) :
    Families.checkArgs f before gs ≠ .ok () := by
  intro hok
  rw [Families.checkArgs_ok_iff] at hok
  have hm := hok _ hg
  simp only [curves, List.mem_cons, Prod.mk.injEq, List.not_mem_nil, or_false] at h
  rcases h with ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ |
    ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ <;> simp_all [arcArgs, circleArgs, ellipseArgs, earcArgs,
      rectArgs, slotArgs, hullArgs, polyArgs, splineArgs, pathArgs]

/-! ## `S.region(at: ..)`: a method where there was none

A value's methods as a table looked up by name: the old one has no `region` for a sketch (its
calls failed), the new one adds it after. -/

def methodLookup {V : Type} (tab : List (Name × V)) (m : Name) : Except Name V :=
  match tab.lookup m with
  | some f => .ok f
  | none => .error m

/-- A method table extended after its own entries answers every method it had as before. -/
theorem method_extend {V : Type} (tab more : List (Name × V)) :
    Extends (methodLookup tab) (methodLookup (tab ++ more)) := by
  intro m f h
  unfold methodLookup at h ⊢
  cases hl : tab.lookup m with
  | none => simp [hl] at h
  | some g =>
    rw [hl] at h
    simp only [Except.ok.injEq] at h
    subst h
    rw [Families.lookup_append_some tab more m g hl]

/-! ## `sketch S(on: space)`: a word that was unbound

`space` is in no built-in or constant list (the part's lists `B`, a hypothesis checked by
lang_coverage, which reads them). Where a document binds no `space`, reading it was
`unknown`, so `sketch S(on: space)` failed there before, and the new block takes nothing else.
A document that binds `space` keeps its meaning: the binding is read first, and the Rust takes
the block only when the lookup of `space` fails. -/

theorem space_unbound {α : Type} (B : List Name) (ρ : List (Name × α)) (hB : "space" ∉ B)
    (hρ : ρ.lookup "space" = none) : Builtins.resolve B ρ "space" = .unknown := by
  simp [Builtins.resolve, hρ, hB]

theorem space_bound {α : Type} (B : List Name) (ρ : List (Name × α)) (v : α)
    (hρ : ρ.lookup "space" = some v) : Builtins.resolve B ρ "space" = .bound v := by
  simp [Builtins.resolve, hρ]

/-! ## `scale`: a built-in added to the `wired` family

`scale(of:, by:, about:)` joins the part's namespace. `Builtins.extend_conservative` with the
family `["scale"]`: the only documents it can change are those binding `scale` (now
`ShadowsBuiltin`; lang_coverage::shadow_families_bound_nowhere finds none), and it lexes as an
identifier. -/

def scaleFamily : List Name := ["scale"]

theorem scale_conservative {α : Type} (B : List Name) (binds : List Name) (ρ : List (Name × α))
    (h : ∀ x ∈ binds, x ∉ scaleFamily) :
    Builtins.shadows (B ++ scaleFamily) binds = Builtins.shadows B binds ∧
      (∀ x v, ρ.lookup x = some v → Builtins.resolve (B ++ scaleFamily) ρ x = Builtins.resolve B ρ x) ∧
      (∀ x, x ∉ scaleFamily → Builtins.resolve (B ++ scaleFamily) ρ x = Builtins.resolve B ρ x) :=
  Builtins.extend_conservative B scaleFamily binds ρ h

theorem scale_not_keyword : ∀ n ∈ scaleFamily, Builtins.codes n ∉ LL1.Impl.keywords := by
  decide

/-! ## `walls:` on `shell`

A shell's walls of their own thickness on some faces (gaps/part-modelling): `shell`'s keyword list
gains `walls`. Every call taken before is still taken, and one that gives `walls` was refused. -/

def shellArgs : List Name := ["t", "open", "out"]

theorem walls_args (gs : List Name) (ok : Families.checkArgs "shell" shellArgs gs = .ok ()) :
    Families.checkArgs "shell" (shellArgs ++ ["walls"]) gs = .ok () :=
  Families.checkArgs_extend "shell" ["walls"] ok

theorem walls_was_refused (gs : List Name) (hg : "walls" ∈ gs) :
    Families.checkArgs "shell" shellArgs gs ≠ .ok () := by
  intro hok
  rw [Families.checkArgs_ok_iff] at hok
  have hm := hok _ hg
  simp [shellArgs] at hm

/-! ## `flexible:` on `part` and `subassembly`

A subassembly its parent solves (gaps/assemblies 4f): the keyword list `part` and `subassembly`
share gains `flexible`. Every call taken before is still taken, and one giving `flexible` was
refused, so no document accepted before means anything new; with `flexible: false` (or none) a
subassembly is placed rigid as before. -/

def placeArgs : List Name :=
  ["file", "body", "at", "ground", "reference", "suppressed", "with", "version", "config"]

theorem flexible_args (f : Name) (gs : List Name) (ok : Families.checkArgs f placeArgs gs = .ok ()) :
    Families.checkArgs f (placeArgs ++ ["flexible"]) gs = .ok () :=
  Families.checkArgs_extend f ["flexible"] ok

theorem flexible_was_refused (f : Name) (gs : List Name) (hg : "flexible" ∈ gs) :
    Families.checkArgs f placeArgs gs ≠ .ok () := by
  intro hok
  rw [Families.checkArgs_ok_iff] at hok
  have hm := hok _ hg
  simp [placeArgs] at hm

/-! ## `import` in a sketch: a DXF's curves

`import` in a sketch was refused (`WrongPlace`): a sketch's `import` took no call at all, the
empty keyword list. It now takes `file` and `layer` (gaps/file exchange 6d). So every call taken
before is still taken (none), and one giving `file` was refused: no document accepted before
means anything new. Outside a sketch `import` is the solid import, as it was. -/

def sketchImportArgs : List Name := ["file", "layer"]

theorem sketch_import_args (gs : List Name) (ok : Families.checkArgs "import" [] gs = .ok ()) :
    Families.checkArgs "import" ([] ++ sketchImportArgs) gs = .ok () :=
  Families.checkArgs_extend "import" sketchImportArgs ok

theorem sketch_import_was_refused (gs : List Name) (hg : "file" ∈ gs) :
    Families.checkArgs "import" [] gs ≠ .ok () := by
  intro hok
  rw [Families.checkArgs_ok_iff] at hok
  have hm := hok _ hg
  simp at hm

/-! ## `corners:` on `sweep`

How a sweep's walls meet at its path's corners (gaps/part-modelling): `sweep`'s keyword list
gains `corners`. Every call taken before is still taken, one giving `corners` was refused. A path
with a corner was refused by the kernel (`Kink`), so no document accepted before had one: its
sweep is the one it was. -/

def sweepArgs : List Name :=
  ["profile", "along", "extend", "upto", "offset", "cut", "keep", "new", "bodies"]

theorem corners_args (gs : List Name) (ok : Families.checkArgs "sweep" sweepArgs gs = .ok ()) :
    Families.checkArgs "sweep" (sweepArgs ++ ["corners"]) gs = .ok () :=
  Families.checkArgs_extend "sweep" ["corners"] ok

theorem corners_was_refused (gs : List Name) (hg : "corners" ∈ gs) :
    Families.checkArgs "sweep" sweepArgs gs ≠ .ok () := by
  intro hok
  rw [Families.checkArgs_ok_iff] at hok
  have hm := hok _ hg
  simp [sweepArgs] at hm

/-! ## Measured members and methods on selections

`F.area`, `E.length`, `X.radius`, `A.distance(B)`, `A.angle(B)` on a face, edge or vertex
selection: the selection's member table had none of these (`UnknownMember`), so the table is
extended after its own entries (`method_extend`) and every member it answered answers as before. -/

def measureWords : List Name := ["distance", "angle", "radius", "area", "length"]

theorem measured_members {V : Type} (tab : List (Name × V)) (more : List (Name × V)) :
    Extends (methodLookup tab) (methodLookup (tab ++ more)) :=
  method_extend tab more

/-! ## `configs`: a part family's table

A new built-in in the `wired` family, as `scale` is: no binding of the name in any document the
old evaluator accepted is a refusal subject, and the name is no keyword. Choosing a row is a text
edit (`configs::choose` writes its name in `default:`), so what a document means is its text's. -/

def configsFamily : List Name := ["configs"]

theorem configs_conservative {α : Type} (B : List Name) (binds : List Name) (ρ : List (Name × α))
    (h : ∀ x ∈ binds, x ∉ configsFamily) :
    Builtins.shadows (B ++ configsFamily) binds = Builtins.shadows B binds ∧
      (∀ x v, ρ.lookup x = some v → Builtins.resolve (B ++ configsFamily) ρ x = Builtins.resolve B ρ x) ∧
      (∀ x, x ∉ configsFamily → Builtins.resolve (B ++ configsFamily) ρ x = Builtins.resolve B ρ x) :=
  Builtins.extend_conservative B configsFamily binds ρ h

theorem configs_not_keyword : ∀ n ∈ configsFamily, Builtins.codes n ∉ LL1.Impl.keywords := by
  decide

/-! ## `in_context`: a part's plane from its assembly

A new wired name, resolved after every binding as `configs` is (`extend_conservative`): a
document binding the name keeps its binding, and no accepted document called it (it was
`UnknownName`). Its plane is the frame its own call caches; the assembly is never read when the
part runs, so a part's meaning is its text's. -/

def inContextFamily : List Name := ["in_context"]

theorem in_context_conservative {α : Type} (B : List Name) (binds : List Name) (ρ : List (Name × α))
    (h : ∀ x ∈ binds, x ∉ inContextFamily) :
    Builtins.shadows (B ++ inContextFamily) binds = Builtins.shadows B binds ∧
      (∀ x v, ρ.lookup x = some v → Builtins.resolve (B ++ inContextFamily) ρ x = Builtins.resolve B ρ x) ∧
      (∀ x, x ∉ inContextFamily → Builtins.resolve (B ++ inContextFamily) ρ x = Builtins.resolve B ρ x) :=
  Builtins.extend_conservative B inContextFamily binds ρ h

theorem in_context_not_keyword : ∀ n ∈ inContextFamily, Builtins.codes n ∉ LL1.Impl.keywords := by
  decide

/-! ## `tangent:` and faces as profiles on `loft`

`loft`'s keyword list gains `tangent`; a face in its profile list was `WrongType` (`profile_of`
took sketches and their loops only), so taking it is an oracle extended where it failed
(`extend_conservative`): no accepted document gave one. -/

def loftArgs : List Name :=
  ["profiles", "smooth", "start", "end", "align", "seams", "rails", "centre", "cut", "keep", "new",
   "bodies"]

theorem tangent_args (gs : List Name) (ok : Families.checkArgs "loft" loftArgs gs = .ok ()) :
    Families.checkArgs "loft" (loftArgs ++ ["tangent"]) gs = .ok () :=
  Families.checkArgs_extend "loft" ["tangent"] ok

theorem tangent_was_refused (gs : List Name) (hg : "tangent" ∈ gs) :
    Families.checkArgs "loft" loftArgs gs ≠ .ok () := by
  intro hok
  rw [Families.checkArgs_ok_iff] at hok
  have hm := hok _ hg
  simp [loftArgs] at hm

end Extension
end ForgeLang
