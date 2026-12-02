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
* `effective_is_max` — the effective role is at least each reaching grant's role;
* `listing_sound` — a listing shows a path only with a reaching grant for it (a folder: for it or
  some path under it), cut or not; `listing_complete_files` — nothing seen is left out uncut;
* `invite_within`, `accept_exact`, `accept_others`, `accepted_within` — an invite grants only at
  scopes its inviter administers, and accepting it gives the new account exactly its grants.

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

/-! ## The listing (research/hosted/HOME.md §3.5, §7; `http.rs`'s `GET /api/files?dir=`)

The server lists a folder's direct children. A file shows only if the caller sees it (a reaching
grant, or a site owner or admin); a folder only if the caller sees it or some path under it. The
server decides with Booleans (`sharing.rs`'s `role(..).is_some()` per path, a walk under each
folder); `listing_sound` says that whatever it shows, the caller has a reaching grant for that
path, or for a path under that folder. The bound (`take n`) keeps that, and every file the
caller sees is shown when nothing is cut (`listing_complete_files`). -/

/-- The caller (account `a`, a site owner or admin if `site`) sees `p`: a grant reaches it. -/
def Sees (R : List (List String)) (gs : List Grant) (a : Nat) (site : Bool) (p : List String) :
    Prop :=
  site = true ∨ ∃ g ∈ gs, g.who = a ∧ Reaches R p g

/-- `Pre`, decided (`sharing.rs`'s `contains`). -/
def preB : List String → List String → Bool
  | [], _ => true
  | _ :: _, [] => false
  | a :: s, b :: p => a == b && preB s p

theorem preB_sound : ∀ s p : List String, preB s p = true → Pre s p
  | [], _, _ => trivial
  | _ :: _, [], h => by simp [preB] at h
  | a :: s, b :: p, h => by
    simp only [preB, Bool.and_eq_true, beq_iff_eq] at h
    exact ⟨h.1, preB_sound s p h.2⟩

theorem preB_complete : ∀ s p : List String, Pre s p → preB s p = true
  | [], _, _ => rfl
  | _ :: _, [], h => h.elim
  | a :: s, b :: p, ⟨h1, h2⟩ => by
    simp only [preB, Bool.and_eq_true, beq_iff_eq]
    exact ⟨h1, preB_complete s p h2⟩

/-- A child of the listed folder: its path, and whether it is a folder. -/
structure Entry where
  path : List String
  dir : Bool

/-- What the server shows, given its per-path decision `sees` and every path `T` in the tree. -/
def shown (sees : List String → Bool) (T : List (List String)) (e : Entry) : Bool :=
  sees e.path || (e.dir && T.any (fun q => preB e.path q && sees q))

/-- The listing of the children `cs`, cut at `n` entries. -/
def listing (sees : List String → Bool) (T : List (List String)) (n : Nat) (cs : List Entry) :
    List Entry :=
  (cs.filter (shown sees T)).take n

/-- A listing never shows a path the caller has no reaching grant for: a file only with one for
it, a folder only with one for it or for some path under it. `hs`: the server's decision is
sound (`role(..).is_some()` only with a reaching grant or a site role). -/
theorem listing_sound (R : List (List String)) (gs : List Grant) (a : Nat) (site : Bool)
    (sees : List String → Bool) (hs : ∀ p, sees p = true → Sees R gs a site p)
    (T : List (List String)) (n : Nat) (cs : List Entry) (e : Entry)
    (he : e ∈ listing sees T n cs) :
    ∃ q, Pre e.path q ∧ Sees R gs a site q ∧ (e.dir = false → q = e.path) := by
  have hf : e ∈ cs.filter (shown sees T) := List.mem_of_mem_take he
  have hsh : shown sees T e = true := (List.mem_filter.mp hf).2
  simp only [shown, Bool.or_eq_true, Bool.and_eq_true, List.any_eq_true] at hsh
  rcases hsh with h | ⟨hd, q, _, hpq, hq⟩
  · exact ⟨e.path, pre_refl _, hs _ h, fun _ => rfl⟩
  · exact ⟨q, preB_sound _ _ hpq, hs _ hq, fun h => by rw [h] at hd; cases hd⟩

/-- Every child the caller sees is listed when the listing is not cut. -/
theorem listing_complete_files (sees : List String → Bool) (T : List (List String)) (n : Nat)
    (cs : List Entry) (hn : cs.length ≤ n) (e : Entry) (hc : e ∈ cs) (h : sees e.path = true) :
    e ∈ listing sees T n cs := by
  have hl : (cs.filter (shown sees T)).length ≤ n :=
    Nat.le_trans (List.length_filter_le _ _) hn
  simp only [listing, List.take_of_length_le hl]
  exact List.mem_filter.mpr ⟨hc, by simp [shown, h]⟩

/-- A folder seen only through a deeper grant is listed, and that grant is inside it. -/
example :
    let R := [["acme", "purchased"]]
    let gs := [(⟨["acme", "purchased"], 4, .viewer⟩ : Grant)]
    Sees R gs 4 false ["acme", "purchased", "bolt.fg"] ∧ Pre ["acme"] ["acme", "purchased", "bolt.fg"] := by
  refine ⟨Or.inr ⟨_, List.mem_singleton.mpr rfl, rfl, ⟨rfl, rfl, trivial⟩, fun f hf => ?_⟩,
    ⟨rfl, trivial⟩⟩
  rw [List.mem_singleton.mp hf.1]
  exact pre_refl _

/-! ## File operations (research/hosted/HOME.md §3.4, §3.6, §7; `files.rs` and `http.rs`'s
`POST /api/files/apply`)

An operation (a new folder, a copy, a remove, a write) touches a list of paths (`Plan::touched`:
everything it reads, writes, moves or removes, a removed folder's path among them). The server
allows it only if its check (`may_change`: an editor's reaching grant, or a site owner or admin)
passes on every one of them, and its store refuses, as the backstop, any step on a path that fails
it. `allowed_iff` says the decision is exactly "on every touched path"; `apply_sound` that what
is allowed is changeable everywhere it touches; `cut_applies` that a restriction's cut holds for
file operations as it does for opening. -/

/-- The caller may change `p`: a site owner or admin, or a reaching grant of editor or above. -/
def MayChange (R : List (List String)) (gs : List Grant) (a : Nat) (site : Bool)
    (p : List String) : Prop :=
  site = true ∨ ∃ g ∈ gs, g.who = a ∧ Reaches R p g ∧ Role.editor.rank ≤ g.role.rank

/-- The server's decision on an operation touching `ts`, given its per-path check `may`. -/
def allowed (may : List String → Bool) (ts : List (List String)) : Bool :=
  ts.all may

/-- An operation is allowed exactly when it is allowed on every path it touches. -/
theorem allowed_iff (may : List String → Bool) (ts : List (List String)) :
    allowed may ts = true ↔ ∀ p ∈ ts, may p = true := by
  simp [allowed, List.all_eq_true]

/-- One touched path the caller may not change refuses the whole operation. -/
theorem one_refuses (may : List String → Bool) (ts : List (List String)) (p : List String)
    (hp : p ∈ ts) (hn : may p = false) : allowed may ts = false := by
  cases h : allowed may ts
  · rfl
  · have := (allowed_iff may ts).mp h p hp
    rw [hn] at this
    exact absurd this (by decide)

/-- What is allowed is changeable on every path it touches, when the per-path check is sound. -/
theorem apply_sound (R : List (List String)) (gs : List Grant) (a : Nat) (site : Bool)
    (may : List String → Bool) (hs : ∀ p, may p = true → MayChange R gs a site p)
    (ts : List (List String)) (h : allowed may ts = true) :
    ∀ p ∈ ts, MayChange R gs a site p :=
  fun p hp => hs p ((allowed_iff may ts).mp h p hp)

/-- A restriction's cut applies to file operations as to opening: a grant above the innermost
restriction over `p` never makes `p` changeable. -/
theorem cut_applies (R : List (List String)) (p f : List String) (g : Grant)
    (hf : Fenced R p f) (hab : Pre g.scope f) (hne : g.scope ≠ f) :
    ¬ (Reaches R p g ∧ Role.editor.rank ≤ g.role.rank) :=
  fun ⟨hr, _⟩ => cut_above R p f g hf hab hne hr

/-- The owner's example: ada's editor grant on `acme` does not let her make a folder inside the
restricted `acme/purchased`, so an operation touching it is refused. -/
example :
    let R := [["acme", "purchased"]]
    let x := ["acme", "purchased", "x"]
    ¬ (Reaches R x ⟨["acme"], 2, .editor⟩ ∧ Role.editor.rank ≤ Role.editor.rank) :=
  cut_applies _ _ ["acme", "purchased"] _
    ⟨List.mem_singleton.mpr rfl, ⟨rfl, rfl, trivial⟩, fun f' h _ => by
      rw [List.mem_singleton.mp h]; exact pre_refl _⟩
    ⟨rfl, trivial⟩ (by simp)

/-! ## Invites (research/hosted/HOME.md §5, §7; `invites.rs`)

An invite carries grants, each a scope and a role, for an account not made yet. The server lets
an inviter include a grant only at a scope they administer (`may_invite`: a site owner or admin
may give any; an admin by a grant gives at least one, each at a scope where that admin grant
reaches), and checks it again, with the inviter as they are then, on acceptance. Accepting adds the
invite's grants for the new account, in one change. `invite_within` says that what is allowed
stays within what the inviter administers; `accept_exact` that the new account then has exactly
the invite's grants; `accept_others` that nobody else's grants change. -/

/-- The caller administers scope `s`: a site owner or admin, or an admin grant that reaches it. -/
def Administers (R : List (List String)) (gs : List Grant) (a : Nat) (site : Bool)
    (s : List String) : Prop :=
  site = true ∨ ∃ g ∈ gs, g.who = a ∧ Reaches R s g ∧ g.role = .admin

/-- An invite's grant: the scope and the role. -/
abbrev InviteGrant := List String × Role

/-- The server's decision on an invite's grants (`may_invite`), given its per-scope check `adm`. -/
def inviteAllowed (site : Bool) (adm : List String → Bool) (inv : List InviteGrant) : Bool :=
  site || (!inv.isEmpty && inv.all (fun x => adm x.1))

/-- An allowed invite grants only at scopes the inviter administers, when the per-scope check is
sound (`role(..) == Some(Admin)` only with a site role or a reaching admin grant). -/
theorem invite_within (R : List (List String)) (gs : List Grant) (a : Nat) (site : Bool)
    (adm : List String → Bool) (hs : ∀ s, adm s = true → Administers R gs a site s)
    (inv : List InviteGrant) (h : inviteAllowed site adm inv = true) :
    ∀ x ∈ inv, Administers R gs a site x.1 := by
  intro x hx
  cases site with
  | true => exact Or.inl rfl
  | false =>
    simp only [inviteAllowed, Bool.false_or, Bool.and_eq_true, List.all_eq_true] at h
    exact hs _ (h.2 x hx)

/-- One grant at a scope the inviter does not administer refuses the invite (for an inviter who
is not a site owner or admin). -/
theorem invite_outside_refused (adm : List String → Bool) (inv : List InviteGrant)
    (x : InviteGrant) (hx : x ∈ inv) (hn : adm x.1 = false) : inviteAllowed false adm inv = false := by
  cases h : inviteAllowed false adm inv
  · rfl
  · simp only [inviteAllowed, Bool.false_or, Bool.and_eq_true, List.all_eq_true] at h
    rw [h.2 x hx] at hn
    exact absurd hn (by decide)

/-- Accepting: the invite's grants made for the new account `n`, beside the grants there were. -/
def accept (gs : List Grant) (inv : List InviteGrant) (n : Nat) : List Grant :=
  inv.map (fun x => ⟨x.1, n, x.2⟩) ++ gs

/-- The new account (no grant named it before) has, after accepting, exactly the invite's grants. -/
theorem accept_exact (gs : List Grant) (inv : List InviteGrant) (n : Nat)
    (fresh : ∀ g ∈ gs, g.who ≠ n) (g : Grant) :
    (g ∈ accept gs inv n ∧ g.who = n) ↔ ∃ x ∈ inv, g = ⟨x.1, n, x.2⟩ := by
  constructor
  · intro ⟨hm, hw⟩
    rcases List.mem_append.mp hm with h | h
    · obtain ⟨x, hx, e⟩ := List.mem_map.mp h
      exact ⟨x, hx, e.symm⟩
    · exact absurd hw (fresh g h)
  · intro ⟨x, hx, e⟩
    subst e
    exact ⟨List.mem_append_left _ (List.mem_map.mpr ⟨x, hx, rfl⟩), rfl⟩

/-- Accepting changes no one else's grants. -/
theorem accept_others (gs : List Grant) (inv : List InviteGrant) (n : Nat) (g : Grant)
    (hw : g.who ≠ n) : g ∈ accept gs inv n ↔ g ∈ gs := by
  constructor
  · intro hm
    rcases List.mem_append.mp hm with h | h
    · obtain ⟨x, _, e⟩ := List.mem_map.mp h
      exact absurd (by rw [← e]) hw
    · exact h
  · exact List.mem_append_right _

/-- So the new account's grants are all at scopes its inviter administers. -/
theorem accepted_within (R : List (List String)) (gs : List Grant) (a : Nat) (site : Bool)
    (adm : List String → Bool) (hs : ∀ s, adm s = true → Administers R gs a site s)
    (inv : List InviteGrant) (h : inviteAllowed site adm inv = true) (n : Nat)
    (fresh : ∀ g ∈ gs, g.who ≠ n) (g : Grant) (hm : g ∈ accept gs inv n) (hw : g.who = n) :
    Administers R gs a site g.scope := by
  obtain ⟨x, hx, e⟩ := (accept_exact gs inv n fresh g).mp ⟨hm, hw⟩
  subst e
  exact invite_within R gs a site adm hs inv h x hx

end Grants
