import ForgeLang.Core

/-!
# Presentation statements make no feature

A camera path (`tour = camera_path(..)`, forge-lang `campath.rs`) a document's lights
(`scene = lights(..)`, `lights.rs`) and a look on faces (`red = look(..)`, `look.rs`) are presentation
only. It
evaluates its arguments, which may fail or read params, and binds its name. It adds nothing to
the part's history: the kernel never sees it. In this model that is `Stmt.let_`: an evaluation,
a binding, and no feature. `let_no_feature` is the property the Rust's
`a_path_changes_nothing_of_the_part` checks on the built part: the features (the `Model`) a
document makes are those it makes without the statement.
-/

namespace ForgeLang

/-- A presentation statement, modelled as `let_`, makes no feature. -/
theorem let_no_feature {n D σ ρ x e Δ m l} (h : execOne n D σ ρ (.let_ x e) = .ok (Δ, m, l)) :
    m = [] := by
  match n with
  | 0 => simp [execOne] at h
  | k + 1 =>
    cases hE : evalE k D σ ρ e with
    | error err => simp [execOne, hE, bind, Except.bind] at h
    | ok p =>
      obtain ⟨t, l0⟩ := p
      simp only [execOne, hE, bind, Except.bind] at h
      cases h
      rfl

end ForgeLang
