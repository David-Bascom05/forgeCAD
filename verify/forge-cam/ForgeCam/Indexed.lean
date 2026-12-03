/-
G5 for an indexed setup (3+2, a 4th axis; research/cam/5axis.md §2.2). The setup's frame is the
machine's own X, Y, Z at the held rotary values (forge-cam-lang checks this from the record's
kinematics), so its linear joints are the tip's coordinates less the computed work offset, as on
a 3-axis machine (Machine.lean's G5), and each rotary joint is held at one value for every move
of the setup. G5 over every joint is then the 3-axis G5 and each held value within its joint's
travel.

The index between setups moves the rotaries alone (the tool parked at Z home): each rotary
linearly from where it stands to its value, within its travel iff both ends are. A modulo axis
indexed by SINUMERIK's DC (PGsl 8.3.4) turns the short way: from c to the position p (mod one
turn T) by d with c + d ≡ p (mod T) and |d| ≤ T/2, as forge-machine's reader plays it (in integer
units of 10^-k degree, T = 360 · 10^k).
-/
import ForgeCam.Machine

namespace ForgeCam

/-- A rotary joint's travel. -/
structure RTravel where
  lo : ℝ
  hi : ℝ

/-- **G5 for an indexed setup**: the linear joints as G5 gives them in the setup's (the
machine's) frame, and every held rotary value within its travel. -/
def G5ix {n : ℕ} (L : Travel) (R : Fin n → RTravel) (o : E3) (θ : Fin n → ℝ) (g : ℝ → E3) : Prop :=
  G5 L o g ∧ ∀ j, (R j).lo ≤ θ j ∧ θ j ≤ (R j).hi

/-- **An indexed setup's line move is within travel iff both its ends are and every held
rotary is.** -/
theorem G5ix_line_iff {n : ℕ} (L : Travel) (R : Fin n → RTravel) (o : E3) (θ : Fin n → ℝ)
    (a b : E3) :
    G5ix L R o θ (line a b) ↔ (within L o a ∧ within L o b) ∧ ∀ j, (R j).lo ≤ θ j ∧ θ j ≤ (R j).hi := by
  rw [G5ix, G5_line_iff]

/-- **The index swing**: a rotary moving linearly from a to b stays within its travel iff both
ends are (the travel is an interval, convex). -/
theorem swing_within_iff (R : RTravel) (a b : ℝ) :
    (∀ s ∈ I01, R.lo ≤ (1 - s) * a + s * b ∧ (1 - s) * a + s * b ≤ R.hi) ↔
      (R.lo ≤ a ∧ a ≤ R.hi) ∧ (R.lo ≤ b ∧ b ≤ R.hi) := by
  constructor
  · intro h
    have h0 := h 0 ⟨le_rfl, zero_le_one⟩
    have h1 := h 1 ⟨zero_le_one, le_rfl⟩
    simp at h0 h1
    exact ⟨h0, h1⟩
  · rintro ⟨⟨a1, a2⟩, ⟨b1, b2⟩⟩ s ⟨hs0, hs1⟩
    have h1s : 0 ≤ 1 - s := by linarith
    constructor <;> nlinarith [mul_le_mul_of_nonneg_left a1 h1s, mul_le_mul_of_nonneg_left a2 h1s,
      mul_le_mul_of_nonneg_left b1 hs0, mul_le_mul_of_nonneg_left b2 hs0]

/-- **DC turns the short way**: from c, with d0 the residue of p − c in [0, T), the move d is
d0, or d0 − T past half a turn. It reaches p's place (c + d ≡ p mod T) and turns at most half a
turn. -/
theorem dc_short (T c p d0 k : ℤ) (h0 : 0 ≤ d0) (h1 : d0 < T) (hk : p - c = d0 + k * T) :
    let d := if T < 2 * d0 then d0 - T else d0
    (∃ m : ℤ, c + d = p + m * T) ∧ -T ≤ 2 * d ∧ 2 * d ≤ T := by
  intro d
  by_cases h : T < 2 * d0
  · have e : d = d0 - T := by simp [d, h]
    refine ⟨⟨-(k + 1), ?_⟩, ?_, ?_⟩ <;> rw [e]
    · linear_combination (-1 : ℤ) * hk
    · linarith
    · linarith
  · have e : d = d0 := by simp [d, h]
    refine ⟨⟨-k, ?_⟩, ?_, ?_⟩ <;> rw [e]
    · linear_combination (-1 : ℤ) * hk
    · linarith
    · linarith

-- The reader's DC (forge-machine siemens.rs), in integer units: (p − c) rem_euclid T, then
-- back a turn past half. A check that it runs, as the test plays it (350 → 10 → 190 → 0).
def dcStep (T c p : ℤ) : ℤ :=
  let d0 := (p - c) % T
  if T < 2 * d0 then c + d0 - T else c + d0

#guard dcStep 360 350 10 = 370
#guard dcStep 360 370 190 = 550
#guard dcStep 360 550 0 = 720

end ForgeCam
