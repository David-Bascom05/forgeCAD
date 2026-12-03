set_option autoImplicit false

/-!
# Offline editing and the refusal list (research/hosted/DESIGN.md §17.10, Q7;
`interface/forge-sync/src/client.rs`)

A client opened cold and offline (`Client::offline`) takes edits at once; each waits in
`pending` with its id. When the server answers, an edit is committed (an `Ack`, or a refusal
saying it was `AlreadyCommitted`), or refused for a reason, and then it is moved to the refusal
list the user sees (`RefusedEdit`, `take_refused`). Presence and release notices carry no
document change.

This file proves the accounting the user relies on: no edit made offline is lost or doubled.

* `step_perm`: one server message keeps every edit in exactly one of pending, committed,
  refused (the three lists together are a permutation of what they were);
* `run_perm`: so does any sequence of messages;
* `accounted_nodup`: ids made distinct stay distinct (an edit is never in two places);
* `notice_keeps_view`: a presence or release notice leaves the text alone.

The Rust refusal list stops growing at 1024 entries (a bound on memory); this model has no cap.
-/

namespace Offline

inductive Msg where
  | ack (id : Nat)
  | refused (id : Nat)
  | alreadyCommitted (id : Nat)
  | presence
  | released
  deriving DecidableEq

structure St where
  view : String
  pending : List Nat
  committed : List Nat
  refused : List Nat

/-- Everything the client accounts for. -/
def St.all (s : St) : List Nat := s.pending ++ s.committed ++ s.refused

/-- Making an edit offline: it waits, with its id. -/
def make (s : St) (id : Nat) : St := { s with pending := s.pending ++ [id] }

def step (s : St) : Msg → St
  | .ack id | .alreadyCommitted id =>
    if id ∈ s.pending then
      { s with pending := s.pending.erase id, committed := id :: s.committed }
    else s
  | .refused id =>
    if id ∈ s.pending then
      { s with pending := s.pending.erase id, refused := id :: s.refused }
    else s
  | .presence | .released => s

def run (s : St) (ms : List Msg) : St := ms.foldl step s

theorem make_all (s : St) (id : Nat) : (make s id).all.Perm (id :: s.all) := by
  simp only [make, St.all, List.append_assoc]
  exact List.perm_middle

theorem to_committed (s : St) (id : Nat) (h : id ∈ s.pending) :
    (s.pending.erase id ++ id :: s.committed ++ s.refused).Perm s.all := by
  simp only [St.all, List.append_assoc, List.cons_append]
  exact List.perm_middle.trans ((List.perm_cons_erase h).symm.append_right _)

theorem to_refused (s : St) (id : Nat) (h : id ∈ s.pending) :
    (s.pending.erase id ++ s.committed ++ id :: s.refused).Perm s.all := by
  simp only [St.all, List.append_assoc]
  exact (List.Perm.append_left _ List.perm_middle).trans
    (List.perm_middle.trans ((List.perm_cons_erase h).symm.append_right _))

theorem step_perm (s : St) (m : Msg) : (step s m).all.Perm s.all := by
  cases m with
  | ack id | alreadyCommitted id =>
    simp only [step]
    split
    · exact to_committed s id (by assumption)
    · exact List.Perm.refl _
  | refused id =>
    simp only [step]
    split
    · exact to_refused s id (by assumption)
    · exact List.Perm.refl _
  | presence | released => exact List.Perm.refl _

theorem run_perm : ∀ (s : St) (ms : List Msg), (run s ms).all.Perm s.all
  | _, [] => List.Perm.refl _
  | s, m :: ms => (run_perm (step s m) ms).trans (step_perm s m)

theorem accounted_nodup (s : St) (ms : List Msg) (h : s.all.Nodup) : (run s ms).all.Nodup :=
  (run_perm s ms).nodup_iff.mpr h

/-- An edit made offline is, after any answers, pending, committed or listed refused. -/
theorem never_lost (s : St) (id : Nat) (ms : List Msg) : id ∈ (run (make s id) ms).all :=
  ((run_perm _ ms).trans (make_all s id)).mem_iff.mpr (List.mem_cons_self ..)

theorem notice_keeps_view (s : St) : (step s .presence).view = s.view ∧ (step s .released).view = s.view :=
  ⟨rfl, rfl⟩

end Offline
