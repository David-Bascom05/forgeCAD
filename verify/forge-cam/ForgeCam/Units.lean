/-
Inch output (research/cam/gaps-plan.md, area 1; kernel/forge-post `quant_ratio`, `mm_per_unit`;
kernel/forge-turn `Dialect::inch`; interface/forge-cam-lang `feed_over`).

A program's integer word q at k decimals means q · u mm, the unit u = 10^-k mm, or in inches
u = 25.4 · 10^-k = 254 / (10 · 10^k) mm. The posts quantise a length x to the nearest integer of
x / u (ties to even), and the certifier reads each word back as q · u: what the text means, so
certifying it certifies the program the control runs, in either system.

Proven here:
* `toMm_mm`: for mm the meaning is q / 10^k, the division the read-back always did.
* `half_step`, `inch_within`, `mm_within`: a word within half an integer of x / u posts x to
  within half a unit (0.00127 mm at 4 inch decimals): the most a length moves in inches.
* `inch_feed_ok_iff`: the exact integer feed test, q · 254 ≤ fmax · 10^(k+1), is the feed limit
  in mm/min; `inch_feed_ok_of_enclosure`: the interval fallback (an upper end of q · 254 at most
  a lower end of fmax · 10^(k+1)) passes only feeds within it.
* `css_within`: a lathe's surface speed vc m/min posted as the nearest whole ft/min
  (vc · 1250 / 381) is within 381/2500 m/min of vc.
-/
import Mathlib

namespace ForgeCam.Units

/-- One unit of the text in mm: 10^-k mm, or 254 / (10 · 10^k) mm in inches. -/
def unit (inch : Bool) (k : ℕ) : ℚ := if inch then 254 / (10 * 10 ^ k) else 1 / 10 ^ k

theorem unit_pos (inch : Bool) (k : ℕ) : 0 < unit inch k := by
  unfold unit; split <;> positivity

/-- What a word q means, in mm. -/
def toMm (inch : Bool) (k : ℕ) (q : ℤ) : ℚ := q * unit inch k

/-- For mm the meaning is q / 10^k (the read-back's division, bit for bit). -/
theorem toMm_mm (k : ℕ) (q : ℤ) : toMm false k q = q / 10 ^ k := by
  simp [toMm, unit, div_eq_mul_inv]

/-- In inches the meaning is q · 254 / 10^(k+1). -/
theorem toMm_inch (k : ℕ) (q : ℤ) : toMm true k q = q * 254 / 10 ^ (k + 1) := by
  simp [toMm, unit, pow_succ]; ring

/-- A word within half an integer of x / u is within half a unit of x. -/
theorem half_step {u x : ℚ} (hu : 0 < u) {q : ℤ} (h : |(q : ℚ) - x / u| ≤ 1 / 2) :
    |q * u - x| ≤ u / 2 := by
  have e : (q : ℚ) * u - x = ((q : ℚ) - x / u) * u := by field_simp
  rw [e, abs_mul, abs_of_pos hu]
  nlinarith [abs_nonneg ((q : ℚ) - x / u)]

/-- The post's nearest integer (Mathlib's `round`; the post's ties-to-even is as near). -/
theorem round_near (y : ℚ) : |((round y : ℤ) : ℚ) - y| ≤ 1 / 2 := by
  rw [abs_sub_comm]; exact abs_sub_round y

/-- A length posted in inches is within half an inch unit of the length (0.00127 mm at k = 4). -/
theorem inch_within (k : ℕ) (x : ℚ) :
    |toMm true k (round (x / unit true k)) - x| ≤ unit true k / 2 :=
  half_step (unit_pos true k) (round_near _)

/-- The same for mm. -/
theorem mm_within (k : ℕ) (x : ℚ) :
    |toMm false k (round (x / unit false k)) - x| ≤ unit false k / 2 :=
  half_step (unit_pos false k) (round_near _)

/-- At four inch decimals the unit is 0.00254 mm and half of it 0.00127 mm. -/
theorem inch4 : unit true 4 = 254 / 100000 ∧ unit true 4 / 2 = 127 / 100000 := by
  constructor <;> norm_num [unit]

/-- **The exact inch feed test**: for a whole-number limit fmax (mm/min), q · 254 ≤ fmax ·
10^(k+1) in integers is the posted feed at most the limit. (`feed_over`'s `q > 0` guard only
skips words this already passes: q ≤ 0 means q · 254 ≤ 0 ≤ fmax · 10^(k+1).) -/
theorem inch_feed_ok_iff (k fmax : ℕ) (q : ℤ) :
    q * 254 ≤ (fmax : ℤ) * 10 ^ (k + 1) ↔ toMm true k q ≤ fmax := by
  rw [toMm_inch, div_le_iff₀ (by positivity)]
  exact_mod_cast Iff.rfl

theorem inch_feed_nonpos_ok (k fmax : ℕ) {q : ℤ} (hq : q ≤ 0) : toMm true k q ≤ fmax := by
  rw [← inch_feed_ok_iff]
  have h2 : (0 : ℤ) ≤ (fmax : ℤ) * 10 ^ (k + 1) := by positivity
  omega

/-- **The interval fallback is sound**: an upper end hi of q · 254, a lower end lo of fmax ·
10^(k+1), and hi ≤ lo (the check passes) give the posted feed at most the limit. -/
theorem inch_feed_ok_of_enclosure {k : ℕ} {q : ℤ} {fmax hi lo : ℝ}
    (hhi : (q : ℝ) * 254 ≤ hi) (hlo : lo ≤ fmax * 10 ^ (k + 1)) (h : hi ≤ lo) :
    ((toMm true k q : ℚ) : ℝ) ≤ fmax := by
  rw [toMm_inch]
  push_cast
  rw [div_le_iff₀ (by positivity)]
  linarith

/-- **A lathe's surface speed in ft/min**: vc m/min posted as the nearest whole ft/min
(vc / 0.3048 = vc · 1250 / 381) means within 381/2500 m/min (0.15 m/min) of vc. -/
theorem css_within (vc : ℚ) :
    |((round (vc * 1250 / 381) : ℤ) : ℚ) * (381 / 1250) - vc| ≤ (381 / 1250) / 2 := by
  apply half_step (by norm_num)
  have : vc * 1250 / 381 = vc / (381 / 1250) := by field_simp
  rw [← this]; exact round_near _

end ForgeCam.Units
