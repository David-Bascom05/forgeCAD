//! Exact reals: an expression DAG over exact dyadic inputs with + − × ÷ √, whose sign is decided
//! exactly.
//!
//! The rule, the only one: a sign is read from the node's f64 interval when that excludes zero
//! (the filter, made as each node is built). Otherwise the DAG is evaluated in big-float intervals
//! at doubling precision, until the interval excludes zero, or lies inside the BFMSS separation
//! bound (Burnikel, Fleischer, Mehlhorn, Schirra, Algorithmica 27, 2000): a non-zero value of the
//! expression is at least `1 / (u^(D-1) l)` in magnitude, D = 2^(distinct square roots), so an
//! interval inside that bound proves the value is zero. No epsilon, no tie broken by a guess.
//!
//! Division by a value that is zero is a construction error of the caller (every divisor here is
//! decided non-zero first); a divisor whose interval holds zero only widens the result to the
//! whole line until the precision separates it.
use crate::ival::Ival;
use crate::nat::Nat;
use std::cmp::Ordering;

/// An exact dyadic rational: (-1)^neg · mag · 2^exp. Zero has mag = 0, neg = false, exp = 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dy {
    pub neg: bool,
    pub mag: Nat,
    pub exp: i64,
}

impl Dy {
    pub fn zero() -> Dy {
        Dy {
            neg: false,
            mag: Nat::zero(),
            exp: 0,
        }
    }

    fn norm(neg: bool, mag: Nat, exp: i64) -> Dy {
        if mag.is_zero() {
            return Dy::zero();
        }
        // strip trailing zero bits (counted a limb at a time, shifted in place)
        let k = mag.trailing_zeros();
        let mut mag = mag;
        if k > 0 {
            mag.shr_assign(k);
        }
        Dy {
            neg,
            mag,
            exp: exp + k as i64,
        }
    }

    /// The exact value of a finite f64.
    pub fn from_f64(x: f64) -> Dy {
        assert!(x.is_finite(), "non-finite input");
        if x == 0.0 {
            return Dy::zero();
        }
        let b = x.to_bits();
        let neg = b >> 63 == 1;
        let e = ((b >> 52) & 0x7ff) as i64;
        let f = b & ((1u64 << 52) - 1);
        let (m, ex) = if e == 0 {
            (f, -1074)
        } else {
            (f | (1u64 << 52), e - 1075)
        };
        Dy::norm(neg, Nat::from_u64(m), ex)
    }

    pub fn is_zero(&self) -> bool {
        self.mag.is_zero()
    }

    pub fn neg(&self) -> Dy {
        if self.is_zero() {
            return Dy::zero();
        }
        Dy {
            neg: !self.neg,
            mag: self.mag.clone(),
            exp: self.exp,
        }
    }

    /// a + b, with b's sign flipped when `flip` (a − b without negating a copy of b).
    fn add_mag(a: &Dy, b: &Dy, flip: bool) -> Dy {
        let bneg = b.neg != flip;
        let e = if a.exp < b.exp { a.exp } else { b.exp };
        // only the operand with the larger exponent is shifted (the other is used as it is)
        let (sa, sb);
        let am: &Nat = if a.exp == e {
            &a.mag
        } else {
            sa = a.mag.shl((a.exp - e) as u64);
            &sa
        };
        let bm: &Nat = if b.exp == e {
            &b.mag
        } else {
            sb = b.mag.shl((b.exp - e) as u64);
            &sb
        };
        if a.neg == bneg {
            return Dy::norm(a.neg, am.add(bm), e);
        }
        match am.cmp(bm) {
            Ordering::Equal => Dy::zero(),
            Ordering::Greater => Dy::norm(a.neg, am.sub(bm), e),
            Ordering::Less => Dy::norm(bneg, bm.sub(am), e),
        }
    }

    pub fn add(&self, o: &Dy) -> Dy {
        if self.is_zero() {
            return o.clone();
        }
        if o.is_zero() {
            return self.clone();
        }
        Dy::add_mag(self, o, false)
    }

    pub fn sub(&self, o: &Dy) -> Dy {
        if o.is_zero() {
            return self.clone();
        }
        if self.is_zero() {
            return o.neg();
        }
        Dy::add_mag(self, o, true)
    }

    pub fn mul(&self, o: &Dy) -> Dy {
        if self.is_zero() || o.is_zero() {
            return Dy::zero();
        }
        Dy::norm(self.neg != o.neg, self.mag.mul(&o.mag), self.exp + o.exp)
    }

    /// Exact halving.
    pub fn half(&self) -> Dy {
        if self.is_zero() {
            return Dy::zero();
        }
        Dy {
            neg: self.neg,
            mag: self.mag.clone(),
            exp: self.exp - 1,
        }
    }

    pub fn cmp(&self, o: &Dy) -> Ordering {
        // signs first, then magnitudes (by binary order, then the limbs aligned): no difference
        // is formed
        let (sa, sb) = (self.signum(), o.signum());
        if sa != sb {
            return sa.cmp(&sb);
        }
        if sa == 0 {
            return Ordering::Equal;
        }
        let m = self.cmp_mag(o);
        if sa < 0 { m.reverse() } else { m }
    }

    /// -1, 0 or 1.
    #[inline]
    fn signum(&self) -> i32 {
        if self.is_zero() {
            0
        } else if self.neg {
            -1
        } else {
            1
        }
    }

    /// |self| against |o|, both nonzero.
    fn cmp_mag(&self, o: &Dy) -> Ordering {
        let (oa, ob) = (self.order(), o.order());
        if oa != ob {
            return oa.cmp(&ob);
        }
        // the same top bit: line the limbs up at the smaller exponent
        if self.exp >= o.exp {
            self.mag.shl((self.exp - o.exp) as u64).cmp(&o.mag)
        } else {
            self.mag.cmp(&o.mag.shl((o.exp - self.exp) as u64))
        }
    }

    /// floor(log2 |x|) + 1 (the magnitude's binary order); for zero, i64::MIN.
    pub fn order(&self) -> i64 {
        if self.is_zero() {
            return i64::MIN;
        }
        self.mag.bits() as i64 + self.exp
    }

    /// Rounded to `p` significant bits, toward -inf (`up` false) or +inf (`up` true).
    pub fn round(&self, p: u64, up: bool) -> Dy {
        let b = self.mag.bits();
        if b <= p {
            return self.clone();
        }
        let k = b - p;
        let t = self.mag.shr(k);
        let lost = self.mag.low_bits_nonzero(k);
        // away from zero when rounding outward on this side
        let away = lost && (up != self.neg);
        let m = if away { t.add(&Nat::from_u64(1)) } else { t };
        Dy::norm(self.neg, m, self.exp + k as i64)
    }

    /// self / o rounded to about `p` bits, toward -inf or +inf. o != 0.
    pub fn div(&self, o: &Dy, p: u64, up: bool) -> Dy {
        if self.is_zero() {
            return Dy::zero();
        }
        let ab = self.mag.bits() as i64;
        let bb = o.mag.bits() as i64;
        let mut s = p as i64 + bb - ab + 2;
        if s < 0 {
            s = 0;
        }
        let (q, r) = self.mag.shl(s as u64).divrem(&o.mag);
        let neg = self.neg != o.neg;
        let away = !r.is_zero() && (up != neg);
        let m = if away { q.add(&Nat::from_u64(1)) } else { q };
        Dy::norm(neg, m, self.exp - s - o.exp)
    }

    /// `(self.div(o, p, false), self.div(o, p, true))`, from one long division: the two
    /// directions share the quotient and remainder, and differ only in which one steps away.
    pub fn div_both(&self, o: &Dy, p: u64) -> (Dy, Dy) {
        if self.is_zero() {
            return (Dy::zero(), Dy::zero());
        }
        let ab = self.mag.bits() as i64;
        let bb = o.mag.bits() as i64;
        let mut s = p as i64 + bb - ab + 2;
        if s < 0 {
            s = 0;
        }
        let (q, r) = self.mag.shl(s as u64).divrem(&o.mag);
        let neg = self.neg != o.neg;
        let e = self.exp - s - o.exp;
        if r.is_zero() {
            let d = Dy::norm(neg, q, e);
            return (d.clone(), d);
        }
        // toward -inf steps away from zero for a negative quotient, toward +inf for a positive one
        let q1 = q.add(&Nat::from_u64(1));
        if neg {
            (Dy::norm(neg, q1, e), Dy::norm(neg, q, e))
        } else {
            (Dy::norm(neg, q, e), Dy::norm(neg, q1, e))
        }
    }

    /// sqrt(self) for self >= 0, rounded to about `p` bits toward -inf or +inf.
    pub fn sqrt(&self, p: u64, up: bool) -> Dy {
        if self.is_zero() || self.neg {
            return Dy::zero();
        }
        let b = self.mag.bits() as i64;
        let mut s = 2 * p as i64 - b + 2;
        if s < 0 {
            s = 0;
        }
        if (self.exp - s) % 2 != 0 {
            s += 1;
        }
        let m = self.mag.shl(s as u64);
        let q = m.isqrt();
        let exact = q.mul(&q).cmp(&m) == Ordering::Equal;
        let r = if up && !exact { q.add(&Nat::from_u64(1)) } else { q };
        Dy::norm(false, r, (self.exp - s) / 2)
    }

    /// The nearest f64 toward -inf or +inf (saturating to ±inf past the range).
    pub fn to_f64(&self, up: bool) -> f64 {
        if self.is_zero() {
            return 0.0;
        }
        let r = self.round(53, up);
        let (m, e) = r.mag.top53();
        let ex = e + r.exp;
        let mut v = m as f64;
        // scale by 2^ex exactly where in range
        let mut k = ex;
        while k > 0 {
            let step = if k > 1000 { 1000 } else { k };
            v *= pow2(step);
            k -= step;
        }
        while k < 0 {
            let step = if k < -1000 { 1000 } else { -k };
            // division by a power of two is exact until subnormal; then outward by one ulp
            let w = v / pow2(step);
            v = if w * pow2(step) == v {
                w
            } else if up != self.neg {
                w.next_up()
            } else {
                w.next_down()
            };
            k += step;
        }
        if self.neg { -v } else { v }
    }
}

/// The f64 nearest a dyadic (ties to even, by choosing between the two directed roundings).
/// An exact rational n / d, d > 0 (`Ctx::exact_sign`).
#[derive(Clone, Debug)]
struct Q {
    n: Dy,
    d: Dy,
}

impl Q {
    fn zero() -> Q {
        Q::dy(Dy::zero())
    }
    fn one() -> Q {
        Q::dy(Dy::from_f64(1.0))
    }
    fn dy(n: Dy) -> Q {
        Q {
            n,
            d: Dy::from_f64(1.0),
        }
    }
    fn is_zero(&self) -> bool {
        self.n.is_zero()
    }
    fn sign(&self) -> Ordering {
        if self.n.is_zero() {
            Ordering::Equal
        } else if self.n.neg {
            Ordering::Less
        } else {
            Ordering::Greater
        }
    }
    fn neg(&self) -> Q {
        Q {
            n: self.n.neg(),
            d: self.d.clone(),
        }
    }
    fn add(&self, o: &Q) -> Q {
        if self.n.is_zero() {
            return o.clone();
        }
        if o.n.is_zero() {
            return self.clone();
        }
        if self.d == o.d {
            return Q {
                n: self.n.add(&o.n),
                d: self.d.clone(),
            };
        }
        Q {
            n: self.n.mul(&o.d).add(&o.n.mul(&self.d)),
            d: self.d.mul(&o.d),
        }
    }
    fn mul(&self, o: &Q) -> Q {
        if self.n.is_zero() || o.n.is_zero() {
            return Q::zero();
        }
        Q {
            n: self.n.mul(&o.n),
            d: self.d.mul(&o.d),
        }
    }
    /// None for a zero divisor.
    fn div(&self, o: &Q) -> Option<Q> {
        if o.n.is_zero() {
            return None;
        }
        // keep the denominator positive
        let (n, d) = (self.n.mul(&o.d), self.d.mul(&o.n));
        Some(if d.neg {
            Q {
                n: n.neg(),
                d: d.neg(),
            }
        } else {
            Q { n, d }
        })
    }
    fn bits(&self) -> u64 {
        self.n.mag.bits().max(self.d.mag.bits())
    }
}

/// a + b√c, c the one radicand of `Ctx::exact_sign` (b is 0 until its root is met).
#[derive(Clone, Debug)]
struct Quad {
    a: Q,
    b: Q,
}

impl Quad {
    fn rat(a: Q) -> Quad {
        Quad { a, b: Q::zero() }
    }
    fn neg(&self) -> Quad {
        Quad {
            a: self.a.neg(),
            b: self.b.neg(),
        }
    }
    fn add(&self, o: &Quad) -> Quad {
        Quad {
            a: self.a.add(&o.a),
            b: if self.b.is_zero() {
                o.b.clone()
            } else if o.b.is_zero() {
                self.b.clone()
            } else {
                self.b.add(&o.b)
            },
        }
    }
    /// (a1 + b1√c)(a2 + b2√c) = a1 a2 + b1 b2 c + (a1 b2 + a2 b1)√c.
    fn mul(&self, o: &Quad, c: Option<&Q>) -> Quad {
        match c {
            // one factor rational: a1 (a2 + b2√c), or (a1 + b1√c) a2
            Some(_) if self.b.is_zero() && !o.b.is_zero() => Quad {
                a: self.a.mul(&o.a),
                b: self.a.mul(&o.b),
            },
            Some(_) if o.b.is_zero() && !self.b.is_zero() => Quad {
                a: self.a.mul(&o.a),
                b: self.b.mul(&o.a),
            },
            Some(c) if !(self.b.is_zero() && o.b.is_zero()) => Quad {
                a: self.a.mul(&o.a).add(&self.b.mul(&o.b).mul(c)),
                b: self.a.mul(&o.b).add(&o.a.mul(&self.b)),
            },
            _ => Quad::rat(self.a.mul(&o.a)),
        }
    }
    /// x / y = x (a2 − b2√c) / (a2² − b2² c); None where that norm is 0 (y is 0, or √c is
    /// rational and y a multiple of a2 − b2√c's conjugate).
    fn div(&self, o: &Quad, c: Option<&Q>) -> Option<Quad> {
        if o.b.is_zero() {
            return Some(Quad {
                a: self.a.div(&o.a)?,
                b: if self.b.is_zero() {
                    Q::zero()
                } else {
                    self.b.div(&o.a)?
                },
            });
        }
        let c = c?;
        let norm = o.a.mul(&o.a).add(&o.b.mul(&o.b).mul(c).neg());
        let conj = Quad {
            a: o.a.clone(),
            b: o.b.neg(),
        };
        let num = self.mul(&conj, Some(c));
        Some(Quad {
            a: num.a.div(&norm)?,
            b: num.b.div(&norm)?,
        })
    }
    /// The exact sign of a + b√c (√c ≥ 0).
    fn sign(&self, c: Option<&Q>) -> Ordering {
        let (sa, sb) = (self.a.sign(), self.b.sign());
        let sc = c.map_or(Ordering::Equal, |c| c.sign());
        if sb == Ordering::Equal || sc == Ordering::Equal {
            return sa;
        }
        if sa == Ordering::Equal || sa == sb {
            return sb;
        }
        // opposite signs: the term with the larger square wins
        let c = c.expect("a root was met");
        let t = self.a.mul(&self.a).add(&self.b.mul(&self.b).mul(c).neg());
        match t.sign() {
            Ordering::Greater => sa,
            Ordering::Less => sb,
            Ordering::Equal => Ordering::Equal,
        }
    }
    fn bits(&self) -> u64 {
        self.a.bits().max(self.b.bits())
    }
}

/// Exact values with several square roots (`Ctx::tower_sign`): the tower Q ⊂ Q(√c₀) ⊂
/// Q(√c₀, √c₁) ⊂ …, each radicand cᵢ a value over the roots before it. A value over m roots is
/// its 2^m rational coefficients, one per product of distinct roots (bit i of the index: √cᵢ
/// present), so at the top level x = a + b√c_{m−1} with a, b the lower and upper halves.
/// The arithmetic is exact (√cᵢ² = cᵢ). The roots need not be independent: every sign below is
/// of a real value, by `Quad::sign`'s rule applied level by level, and a divisor whose value is 0
/// stops the evaluation (None), so a dependence among the roots costs only the fallback.
struct Tower {
    /// cᵢ, a value over the roots below i (2^i coefficients).
    c: Vec<Vec<Q>>,
    /// The most bits a coefficient may have.
    cap: u64,
    /// Rational operations left: the tower's work is bounded, whatever its depth (a quotient
    /// over several roots squares its coefficients at every level, and they are not reduced).
    left: std::cell::Cell<u64>,
}

impl Tower {
    /// The most roots a value may have: 2^6 coefficients each.
    const MAX: usize = 6;
    /// The most bits a coefficient may have: exact ties among round inputs stay far below it.
    const CAP: u64 = 4096;
    /// The most rational operations one sign may take.
    const WORK: u64 = 50_000;

    fn new() -> Tower {
        Tower {
            c: Vec::new(),
            cap: Tower::CAP,
            left: std::cell::Cell::new(Tower::WORK),
        }
    }
    /// One rational operation's worth of the budget, and its result's size: None past either.
    fn spend(&self, q: Q) -> Option<Q> {
        let l = self.left.get();
        if l == 0 || q.bits() > self.cap {
            return None;
        }
        self.left.set(l - 1);
        Some(q)
    }
    fn pad(x: &[Q], m: usize) -> Vec<Q> {
        let mut v = x.to_vec();
        v.resize(1 << m, Q::zero());
        v
    }
    fn is_zero(x: &[Q]) -> bool {
        x.iter().all(|q| q.is_zero())
    }
    fn add(&self, x: &[Q], y: &[Q]) -> Option<Vec<Q>> {
        x.iter().zip(y).map(|(a, b)| self.spend(a.add(b))).collect()
    }
    fn neg(x: &[Q]) -> Vec<Q> {
        x.iter().map(|a| a.neg()).collect()
    }
    /// x y over m roots: (a1 + b1 s)(a2 + b2 s) = a1 a2 + b1 b2 c + (a1 b2 + a2 b1) s.
    fn mul(&self, x: &[Q], y: &[Q], m: usize) -> Option<Vec<Q>> {
        if m == 0 {
            return Some(vec![self.spend(x[0].mul(&y[0]))?]);
        }
        let h = 1 << (m - 1);
        let (a1, b1, a2, b2) = (&x[..h], &x[h..], &y[..h], &y[h..]);
        let (zb1, zb2) = (Tower::is_zero(b1), Tower::is_zero(b2));
        let mut lo = self.mul(a1, a2, m - 1)?;
        if !zb1 && !zb2 {
            let bb = self.mul(b1, b2, m - 1)?;
            lo = self.add(&lo, &self.mul(&bb, &self.c[m - 1], m - 1)?)?;
        }
        let hi = match (zb1, zb2) {
            (true, true) => vec![Q::zero(); h],
            (true, false) => self.mul(a1, b2, m - 1)?,
            (false, true) => self.mul(a2, b1, m - 1)?,
            (false, false) => self.add(&self.mul(a1, b2, m - 1)?, &self.mul(a2, b1, m - 1)?)?,
        };
        lo.extend(hi);
        Some(lo)
    }
    /// a² − b² c over m roots (the norm of a + b√c, a level down).
    fn norm(&self, a: &[Q], b: &[Q], c: &[Q], m: usize) -> Option<Vec<Q>> {
        let aa = self.mul(a, a, m)?;
        let bbc = self.mul(&self.mul(b, b, m)?, c, m)?;
        self.add(&aa, &Tower::neg(&bbc))
    }
    /// The exact sign of x's value over m roots (each root non-negative): of a + b√c, as
    /// `Quad::sign`. None past the budget.
    fn sign(&self, x: &[Q], m: usize) -> Option<Ordering> {
        if m == 0 {
            return Some(x[0].sign());
        }
        let h = 1 << (m - 1);
        let (a, b) = (&x[..h], &x[h..]);
        let sb = if Tower::is_zero(b) {
            Ordering::Equal
        } else {
            self.sign(b, m - 1)?
        };
        let sa = self.sign(a, m - 1)?;
        let c = &self.c[m - 1];
        if sb == Ordering::Equal || self.sign(c, m - 1)? == Ordering::Equal {
            return Some(sa);
        }
        if sa == Ordering::Equal || sa == sb {
            return Some(sb);
        }
        // opposite signs: the term with the larger square wins
        let t = self.norm(a, b, c, m - 1)?;
        Some(match self.sign(&t, m - 1)? {
            Ordering::Greater => sa,
            Ordering::Less => sb,
            Ordering::Equal => Ordering::Equal,
        })
    }
    /// 1 / x over m roots: (a − b s) / (a² − b² c), the norm inverted a level down. None where a
    /// norm's value is 0, or past the budget.
    fn inv(&self, x: &[Q], m: usize) -> Option<Vec<Q>> {
        if m == 0 {
            return Some(vec![self.spend(Q::one().div(&x[0])?)?]);
        }
        let h = 1 << (m - 1);
        let (a, b) = (&x[..h], &x[h..]);
        if Tower::is_zero(b) {
            let mut v = self.inv(a, m - 1)?;
            v.resize(1 << m, Q::zero());
            return Some(v);
        }
        let norm = self.norm(a, b, &self.c[m - 1], m - 1)?;
        if self.sign(&norm, m - 1)? == Ordering::Equal {
            return None;
        }
        let ni = self.inv(&norm, m - 1)?;
        let mut v = self.mul(a, &ni, m - 1)?;
        v.extend(Tower::neg(&self.mul(b, &ni, m - 1)?));
        Some(v)
    }
}

fn nearest(d: &Dy) -> f64 {
    let (lo, hi) = (d.to_f64(false), d.to_f64(true));
    if lo == hi {
        return lo;
    }
    let mid = Dy::from_f64(lo).add(&Dy::from_f64(hi)).half();
    match d.cmp(&mid) {
        Ordering::Less => lo,
        Ordering::Greater => hi,
        Ordering::Equal => {
            if lo.to_bits() & 1 == 0 {
                lo
            } else {
                hi
            }
        }
    }
}

fn pow2(k: i64) -> f64 {
    let mut v = 1.0f64;
    let mut i = 0;
    while i < k {
        v *= 2.0;
        i += 1;
    }
    v
}

/// A big-float interval; `None` bounds are infinite.
#[derive(Clone, Debug)]
pub struct BigIval {
    pub lo: Option<Dy>,
    pub hi: Option<Dy>,
}

impl BigIval {
    fn whole() -> BigIval {
        BigIval { lo: None, hi: None }
    }
    fn pt(d: &Dy) -> BigIval {
        BigIval {
            lo: Some(d.clone()),
            hi: Some(d.clone()),
        }
    }
    fn contains_zero(&self) -> bool {
        let lo_ok = match &self.lo {
            None => true,
            Some(d) => d.is_zero() || d.neg,
        };
        let hi_ok = match &self.hi {
            None => true,
            Some(d) => d.is_zero() || !d.neg,
        };
        lo_ok && hi_ok
    }
}

fn badd(a: &BigIval, b: &BigIval, p: u64) -> BigIval {
    let lo = match (&a.lo, &b.lo) {
        (Some(x), Some(y)) => Some(x.add(y).round(p, false)),
        _ => None,
    };
    let hi = match (&a.hi, &b.hi) {
        (Some(x), Some(y)) => Some(x.add(y).round(p, true)),
        _ => None,
    };
    BigIval { lo, hi }
}

fn bneg(a: &BigIval) -> BigIval {
    BigIval {
        lo: a.hi.as_ref().map(Dy::neg),
        hi: a.lo.as_ref().map(Dy::neg),
    }
}

fn bmul(a: &BigIval, b: &BigIval, p: u64) -> BigIval {
    match (&a.lo, &a.hi, &b.lo, &b.hi) {
        (Some(al), Some(ah), Some(bl), Some(bh)) => {
            // the extreme corners by the operands' signs (the textbook case split), so only the
            // two products that can be extreme are formed, but where both straddle zero; the same
            // exact minimum and maximum as all four corners compared
            let (al_nn, ah_np) = (!al.neg || al.is_zero(), ah.neg || ah.is_zero());
            let (bl_nn, bh_np) = (!bl.neg || bl.is_zero(), bh.neg || bh.is_zero());
            let (lo, hi) = if al_nn {
                if bl_nn {
                    (al.mul(bl), ah.mul(bh))
                } else if bh_np {
                    (ah.mul(bl), al.mul(bh))
                } else {
                    (ah.mul(bl), ah.mul(bh))
                }
            } else if ah_np {
                if bl_nn {
                    (al.mul(bh), ah.mul(bl))
                } else if bh_np {
                    (ah.mul(bh), al.mul(bl))
                } else {
                    (al.mul(bh), al.mul(bl))
                }
            } else if bl_nn {
                (al.mul(bh), ah.mul(bh))
            } else if bh_np {
                (ah.mul(bl), al.mul(bl))
            } else {
                let (x, y) = (al.mul(bh), ah.mul(bl));
                let (u, v) = (al.mul(bl), ah.mul(bh));
                (
                    if y.cmp(&x) == Ordering::Less { y } else { x },
                    if v.cmp(&u) == Ordering::Greater { v } else { u },
                )
            };
            BigIval {
                lo: Some(lo.round(p, false)),
                hi: Some(hi.round(p, true)),
            }
        }
        _ => BigIval::whole(),
    }
}

fn bdiv(a: &BigIval, b: &BigIval, p: u64) -> BigIval {
    if b.contains_zero() {
        return BigIval::whole();
    }
    match (&a.lo, &a.hi, &b.lo, &b.hi) {
        (Some(al), Some(ah), Some(bl), Some(bh)) => {
            let (c0, c1, c2, c3) = (
                al.div_both(bl, p),
                al.div_both(bh, p),
                ah.div_both(bl, p),
                ah.div_both(bh, p),
            );
            let lo_c = [c0.0, c1.0, c2.0, c3.0];
            let hi_c = [c0.1, c1.1, c2.1, c3.1];
            let mut lo = 0usize;
            let mut hi = 0usize;
            let mut i = 1;
            while i < 4 {
                if lo_c[i].cmp(&lo_c[lo]) == Ordering::Less {
                    lo = i;
                }
                if hi_c[i].cmp(&hi_c[hi]) == Ordering::Greater {
                    hi = i;
                }
                i += 1;
            }
            BigIval {
                lo: Some(lo_c[lo].clone()),
                hi: Some(hi_c[hi].clone()),
            }
        }
        _ => BigIval::whole(),
    }
}

fn bsqrt(a: &BigIval, p: u64) -> BigIval {
    let lo = match &a.lo {
        None => Some(Dy::zero()),
        Some(d) => Some(if d.neg { Dy::zero() } else { d.sqrt(p, false) }),
    };
    let hi = match &a.hi {
        None => None,
        Some(d) => Some(if d.neg { Dy::zero() } else { d.sqrt(p, true) }),
    };
    BigIval { lo, hi }
}

#[derive(Clone, Debug)]
pub enum Op {
    Lit(Dy),
    Add(u32, u32),
    Sub(u32, u32),
    Mul(u32, u32),
    Div(u32, u32),
    Sqrt(u32),
    Neg(u32),
}

#[derive(Clone, Debug)]
pub struct Node {
    pub op: Op,
    /// The filter: an enclosure of the exact value.
    pub iv: Ival,
    /// log2 of BFMSS's u and l, rounded up.
    lu: f64,
    ll: f64,
}

/// A handle to a node of a `Ctx`.
pub type R = u32;

/// A node's identity, for sharing: equal keys are the same exact value, built once.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Key {
    Lit(bool, Vec<u32>, i64),
    Op(u8, u32, u32),
}

/// The arena of exact reals. Nodes are only appended, so children precede parents; `mark` and
/// `release` drop temporaries in a stack discipline.
///
/// Nodes are shared by an index on each node's key (a hash map with a fixed, unseeded hasher:
/// which node a key finds is the same on every target and run; only lookups go through it, never
/// its order): an expression built twice is one node, and constants fold: an
/// operation on two literals that is exact in dyadics is a literal. So `x − x` is the literal 0
/// by construction, and the separation bound counts each distinct radical once.
#[derive(Clone, Debug, Default)]
pub struct Ctx {
    pub nodes: Vec<Node>,
    /// How many exact (big-float) evaluations were needed: for tracing the filter's rate.
    pub exact_evals: u64,
    /// The work of refinement: the sum of the precisions, in bits, of every big-float
    /// evaluation `sign` made. Deterministic (the same nodes give the same bounds and the same
    /// precisions everywhere), so a caller can hold a computation to a budget by it.
    pub refined_bits: u64,
    memo: Memo,
    keys: Vec<Key>,
}

/// The node memo: key to node, lookups only. It must never be iterated (a hash map's order is
/// not a result to depend on), so it offers get, insert and remove and nothing else.
#[derive(Clone, Debug, Default)]
struct Memo(std::collections::HashMap<Key, R, std::hash::BuildHasherDefault<Fx>>);

impl Memo {
    fn get(&self, k: &Key) -> Option<&R> {
        self.0.get(k)
    }
    fn insert(&mut self, k: Key, r: R) {
        self.0.insert(k, r);
    }
    fn remove(&mut self, k: &Key) {
        self.0.remove(k);
    }
}

/// A fixed (unseeded) multiplicative hasher for the memo.
#[derive(Default, Clone, Copy)]
pub struct Fx(u64);
impl std::hash::Hasher for Fx {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0.rotate_left(5) ^ *b as u64).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
        }
    }
    fn write_u32(&mut self, i: u32) {
        self.0 = (self.0.rotate_left(5) ^ i as u64).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
    fn write_u8(&mut self, i: u8) {
        self.write_u64(i as u64)
    }
    fn write_usize(&mut self, i: usize) {
        self.write_u64(i as u64)
    }
    fn write_i64(&mut self, i: i64) {
        self.write_u64(i as u64)
    }
}

fn upadd(a: f64, b: f64) -> f64 {
    (a + b).next_up()
}

impl Ctx {
    pub fn new() -> Ctx {
        Ctx::default()
    }

    /// A context with room for `n` nodes before it grows: a caller that knows about how many it
    /// will make skips the doublings (each a copy of every node so far) and the memo's rehashes.
    pub fn with_capacity(n: usize) -> Ctx {
        let mut memo = Memo::default();
        memo.0.reserve(n);
        Ctx {
            nodes: Vec::with_capacity(n),
            keys: Vec::with_capacity(n),
            memo,
            ..Ctx::default()
        }
    }

    #[inline]
    pub fn mark(&self) -> usize {
        self.nodes.len()
    }
    pub fn release(&mut self, m: usize) {
        while self.keys.len() > m {
            let k = self.keys.pop().unwrap();
            self.memo.remove(&k);
        }
        self.nodes.truncate(m);
    }

    fn push(&mut self, key: Key, op: Op, iv: Ival, lu: f64, ll: f64) -> R {
        self.nodes.push(Node { op, iv, lu, ll });
        let r = (self.nodes.len() - 1) as R;
        self.memo.insert(key.clone(), r);
        self.keys.push(key);
        r
    }

    fn find(&self, k: &Key) -> Option<R> {
        self.memo.get(k).copied()
    }

    #[inline]
    pub fn iv(&self, a: R) -> Ival {
        self.nodes[a as usize].iv
    }

    /// The literal at a, if it is one.
    #[inline]
    pub fn lit_of(&self, a: R) -> Option<&Dy> {
        match &self.nodes[a as usize].op {
            Op::Lit(d) => Some(d),
            _ => None,
        }
    }

    fn is_lit(&self, a: R, v: i64) -> bool {
        match self.lit_of(a) {
            Some(d) => {
                if v == 0 {
                    d.is_zero()
                } else {
                    !d.neg == (v > 0) && d.exp == 0 && d.mag == Nat::from_u64(v.unsigned_abs())
                }
            }
            None => false,
        }
    }

    pub fn dy(&mut self, d: Dy) -> R {
        let d = Dy::norm(d.neg, d.mag, d.exp);
        let key = Key::Lit(d.neg, d.mag.limbs.to_vec(), d.exp);
        if let Some(r) = self.find(&key) {
            return r;
        }
        let (lu, ll) = if d.is_zero() {
            (0.0, 0.0)
        } else {
            let b = d.mag.bits() as f64;
            if d.exp >= 0 {
                (b + d.exp as f64, 0.0)
            } else {
                (b, -(d.exp as f64))
            }
        };
        let iv = Ival {
            lo: d.to_f64(false),
            hi: d.to_f64(true),
        };
        self.push(key, Op::Lit(d), iv, lu, ll)
    }

    pub fn lit(&mut self, x: f64) -> R {
        self.dy(Dy::from_f64(x))
    }

    fn lits(&self, a: R, b: R) -> Option<(Dy, Dy)> {
        match (self.lit_of(a), self.lit_of(b)) {
            (Some(x), Some(y)) => Some((x.clone(), y.clone())),
            _ => None,
        }
    }

    pub fn add(&mut self, a: R, b: R) -> R {
        if self.is_lit(a, 0) {
            return b;
        }
        if self.is_lit(b, 0) {
            return a;
        }
        if let Some((x, y)) = self.lits(a, b) {
            return self.dy(x.add(&y));
        }
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        let key = Key::Op(1, a, b);
        if let Some(r) = self.find(&key) {
            return r;
        }
        let (na, nb) = (&self.nodes[a as usize], &self.nodes[b as usize]);
        let lu = upadd(
            if upadd(na.lu, nb.ll) > upadd(nb.lu, na.ll) {
                upadd(na.lu, nb.ll)
            } else {
                upadd(nb.lu, na.ll)
            },
            1.0,
        );
        let ll = upadd(na.ll, nb.ll);
        let iv = na.iv.add(nb.iv);
        self.push(key, Op::Add(a, b), iv, lu, ll)
    }
    pub fn sub(&mut self, a: R, b: R) -> R {
        if a == b {
            return self.dy(Dy::zero());
        }
        if self.is_lit(b, 0) {
            return a;
        }
        if let Some((x, y)) = self.lits(a, b) {
            return self.dy(x.sub(&y));
        }
        let key = Key::Op(2, a, b);
        if let Some(r) = self.find(&key) {
            return r;
        }
        let (na, nb) = (&self.nodes[a as usize], &self.nodes[b as usize]);
        let lu = upadd(
            if upadd(na.lu, nb.ll) > upadd(nb.lu, na.ll) {
                upadd(na.lu, nb.ll)
            } else {
                upadd(nb.lu, na.ll)
            },
            1.0,
        );
        let ll = upadd(na.ll, nb.ll);
        let iv = na.iv.sub(nb.iv);
        self.push(key, Op::Sub(a, b), iv, lu, ll)
    }
    pub fn mul(&mut self, a: R, b: R) -> R {
        if self.is_lit(a, 0) || self.is_lit(b, 0) {
            return self.dy(Dy::zero());
        }
        if self.is_lit(a, 1) {
            return b;
        }
        if self.is_lit(b, 1) {
            return a;
        }
        if let Some((x, y)) = self.lits(a, b) {
            return self.dy(x.mul(&y));
        }
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        let key = Key::Op(3, a, b);
        if let Some(r) = self.find(&key) {
            return r;
        }
        let (na, nb) = (&self.nodes[a as usize], &self.nodes[b as usize]);
        let (lu, ll) = (upadd(na.lu, nb.lu), upadd(na.ll, nb.ll));
        let iv = if a == b { na.iv.sqr() } else { na.iv.mul(nb.iv) };
        self.push(key, Op::Mul(a, b), iv, lu, ll)
    }
    pub fn div(&mut self, a: R, b: R) -> R {
        if self.is_lit(a, 0) {
            return self.dy(Dy::zero());
        }
        if self.is_lit(b, 1) || a == b && self.nodes[a as usize].iv.sign() != 0 {
            if a == b {
                return self.dy(Dy::from_f64(1.0));
            }
            return a;
        }
        if let Some((x, y)) = self.lits(a, b)
            && y.mag == Nat::from_u64(1)
        {
            // a power of two: exact
            let inv = Dy {
                neg: y.neg,
                mag: Nat::from_u64(1),
                exp: -y.exp,
            };
            return self.dy(x.mul(&inv));
        }
        let key = Key::Op(4, a, b);
        if let Some(r) = self.find(&key) {
            return r;
        }
        let (na, nb) = (&self.nodes[a as usize], &self.nodes[b as usize]);
        let (lu, ll) = (upadd(na.lu, nb.ll), upadd(na.ll, nb.lu));
        let iv = na.iv.div(nb.iv);
        self.push(key, Op::Div(a, b), iv, lu, ll)
    }
    /// The square root of a value the caller knows is non-negative.
    pub fn sqrt(&mut self, a: R) -> R {
        if let Some(d) = self.lit_of(a) {
            // a perfect square of a dyadic: exact
            if d.is_zero() {
                return a;
            }
            if !d.neg {
                let (m, e) = if d.exp % 2 == 0 {
                    (d.mag.clone(), d.exp)
                } else {
                    (d.mag.shl(1), d.exp - 1)
                };
                let q = m.isqrt();
                if q.mul(&q) == m {
                    return self.dy(Dy {
                        neg: false,
                        mag: q,
                        exp: e / 2,
                    });
                }
            }
        }
        let key = Key::Op(5, a, 0);
        if let Some(r) = self.find(&key) {
            return r;
        }
        let na = &self.nodes[a as usize];
        let lu = if na.lu > 0.0 { (0.5 * na.lu).next_up() } else { 0.0 };
        let ll = if na.ll > 0.0 { (0.5 * na.ll).next_up() } else { 0.0 };
        let iv = na.iv.sqrt();
        self.push(key, Op::Sqrt(a), iv, lu, ll)
    }
    pub fn neg(&mut self, a: R) -> R {
        if let Some(d) = self.lit_of(a) {
            let n = d.neg();
            return self.dy(n);
        }
        if let Op::Neg(x) = self.nodes[a as usize].op {
            return x;
        }
        let key = Key::Op(6, a, 0);
        if let Some(r) = self.find(&key) {
            return r;
        }
        let na = &self.nodes[a as usize];
        let (lu, ll, iv) = (na.lu, na.ll, na.iv.neg());
        self.push(key, Op::Neg(a), iv, lu, ll)
    }
    pub fn sqr(&mut self, a: R) -> R {
        self.mul(a, a)
    }
    pub fn half(&mut self, a: R) -> R {
        let h = self.lit(0.5);
        self.mul(a, h)
    }

    /// The nodes `a` depends on, in increasing order (children first).
    fn closure(&self, a: R) -> Vec<u32> {
        let n = a as usize + 1;
        let mut need = vec![false; n];
        need[a as usize] = true;
        let mut i = n;
        while i > 0 {
            i -= 1;
            if !need[i] {
                continue;
            }
            match &self.nodes[i].op {
                Op::Lit(_) => {}
                Op::Add(x, y) | Op::Sub(x, y) | Op::Mul(x, y) | Op::Div(x, y) => {
                    need[*x as usize] = true;
                    need[*y as usize] = true;
                }
                Op::Sqrt(x) | Op::Neg(x) => need[*x as usize] = true,
            }
        }
        let mut out = Vec::new();
        let mut j = 0;
        while j < n {
            if need[j] {
                out.push(j as u32);
            }
            j += 1;
        }
        out
    }

    /// The node evaluated in big-float intervals at `p` bits.
    pub fn eval(&self, a: R, p: u64) -> BigIval {
        let order = self.closure(a);
        self.eval_in(&order, p)
    }

    /// The last node of `order` (a closure, increasing) evaluated at `p` bits. Each value is
    /// kept at its place in `order` (an operand found by binary search there: it is in the
    /// closure), not at its node number, so the work is the subgraph's, not every node's below.
    fn eval_in(&self, order: &[u32], p: u64) -> BigIval {
        let mut slot: Vec<Option<BigIval>> = vec![None; order.len()];
        let at = |x: &u32| order.binary_search(x).expect("an operand is in the closure");
        let mut k = 0;
        while k < order.len() {
            let i = order[k] as usize;
            let v = match &self.nodes[i].op {
                Op::Lit(d) => BigIval::pt(d),
                Op::Add(x, y) => badd(slot[at(x)].as_ref().unwrap(), slot[at(y)].as_ref().unwrap(), p),
                Op::Sub(x, y) => {
                    let ny = bneg(slot[at(y)].as_ref().unwrap());
                    badd(slot[at(x)].as_ref().unwrap(), &ny, p)
                }
                Op::Mul(x, y) => {
                    if x == y {
                        let s = slot[at(x)].as_ref().unwrap();
                        let m = bmul(s, s, p);
                        // a square is never negative
                        let lo = match (&m.lo, s.contains_zero()) {
                            (_, true) => Some(Dy::zero()),
                            (Some(l), false) => Some(if l.neg { Dy::zero() } else { l.clone() }),
                            (None, false) => Some(Dy::zero()),
                        };
                        BigIval { lo, hi: m.hi }
                    } else {
                        bmul(slot[at(x)].as_ref().unwrap(), slot[at(y)].as_ref().unwrap(), p)
                    }
                }
                Op::Div(x, y) => bdiv(slot[at(x)].as_ref().unwrap(), slot[at(y)].as_ref().unwrap(), p),
                Op::Sqrt(x) => bsqrt(slot[at(x)].as_ref().unwrap(), p),
                Op::Neg(x) => bneg(slot[at(x)].as_ref().unwrap()),
            };
            slot[k] = Some(v);
            k += 1;
        }
        slot[order.len() - 1].take().unwrap()
    }

    /// The number of distinct square-root nodes in a closure.
    fn radicals(&self, order: &[u32]) -> u32 {
        let mut k = 0;
        let mut c = 0u32;
        while k < order.len() {
            if let Op::Sqrt(_) = self.nodes[order[k] as usize].op {
                c += 1;
            }
            k += 1;
        }
        c
    }

    /// The exact sign of `a`.
    pub fn sign(&mut self, a: R) -> Ordering {
        let s = self.nodes[a as usize].iv.sign();
        if s > 0 {
            return Ordering::Greater;
        }
        if s < 0 {
            return Ordering::Less;
        }
        if let Op::Lit(d) = &self.nodes[a as usize].op {
            return if d.is_zero() {
                Ordering::Equal
            } else if d.neg {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
        self.exact_evals += 1;
        // the separation bound, in bits: (D-1) lu + ll
        // the closure once, for the bound and every precision tried
        let order = self.closure(a);
        let k = self.radicals(&order);
        // no square root: the value is a quotient of dyadics, computed exactly in one pass (a
        // zero, which refinement proves only at the separation bound, is then immediate)
        if k == 0
            && let Some(s) = self.rational_sign(&order)
        {
            return s;
        }
        // one square root: decided exactly in its field Q(√c) first (most of these reach here as
        // zeros, which the first big-float precision cannot separate anyway)
        if k == 1 {
            let node = &self.nodes[a as usize];
            let need = (node.lu + node.ll).next_up().ceil() + 1.0;
            if let Some(o) = self.exact_sign(&order, (2.0 * need).max(4096.0) as u64) {
                return o;
            }
        }
        self.sign_refined(a, &order, k, true)
    }

    /// The sign by refinement alone (big-float enclosures up to the separation bound), as
    /// `sign` decides any value with a square root: for tests against `rational_sign`.
    #[doc(hidden)]
    pub fn sign_by_refinement(&mut self, a: R) -> Ordering {
        let s = self.nodes[a as usize].iv.sign();
        if s != 0 {
            return if s > 0 { Ordering::Greater } else { Ordering::Less };
        }
        let order = self.closure(a);
        let k = self.radicals(&order);
        self.sign_refined(a, &order, k, false)
    }

    /// The exact value of a closure with no square root, as a numerator and denominator of
    /// dyadics (the dyadics' sum, difference and product are exact; a quotient keeps both
    /// parts), and its sign. None where a denominator is zero (the caller's refinement then
    /// decides as before) or the numbers grow past RATIONAL_BITS.
    fn rational_sign(&self, order: &[u32]) -> Option<Ordering> {
        const RATIONAL_BITS: u64 = 1 << 16;
        let mut slot: Vec<(Dy, Dy)> = Vec::with_capacity(order.len());
        let at = |x: &u32| order.binary_search(x).expect("an operand is in the closure");
        let one = Dy::from_f64(1.0);
        let mut k = 0;
        while k < order.len() {
            let i = order[k] as usize;
            let v = match &self.nodes[i].op {
                Op::Lit(d) => (d.clone(), one.clone()),
                Op::Add(x, y) | Op::Sub(x, y) => {
                    let (a, b) = (&slot[at(x)], &slot[at(y)]);
                    let (l, r) = (a.0.mul(&b.1), b.0.mul(&a.1));
                    let n = if matches!(self.nodes[i].op, Op::Add(..)) {
                        l.add(&r)
                    } else {
                        l.sub(&r)
                    };
                    (n, a.1.mul(&b.1))
                }
                Op::Mul(x, y) => {
                    let (a, b) = (&slot[at(x)], &slot[at(y)]);
                    (a.0.mul(&b.0), a.1.mul(&b.1))
                }
                Op::Div(x, y) => {
                    let (a, b) = (&slot[at(x)], &slot[at(y)]);
                    if b.0.is_zero() {
                        return None;
                    }
                    (a.0.mul(&b.1), a.1.mul(&b.0))
                }
                Op::Neg(x) => {
                    let a = &slot[at(x)];
                    (a.0.neg(), a.1.clone())
                }
                Op::Sqrt(_) => return None,
            };
            if v.0.mag.bits() > RATIONAL_BITS || v.1.mag.bits() > RATIONAL_BITS {
                return None;
            }
            slot.push(v);
            k += 1;
        }
        let (n, d) = slot.pop()?;
        if n.is_zero() {
            return Some(Ordering::Equal);
        }
        Some(if n.neg == d.neg {
            Ordering::Greater
        } else {
            Ordering::Less
        })
    }

    /// With `exact`, an expression with one root is decided in its field past the first precision
    /// (`exact_sign`); without, by refinement alone (`sign_by_refinement`, for the tests).
    fn sign_refined(&mut self, a: R, order: &[u32], k: u32, exact: bool) -> Ordering {
        let order = order.to_vec();
        let node = &self.nodes[a as usize];
        let d = if k >= 60 {
            f64::INFINITY
        } else {
            (1u64 << k) as f64
        };
        let bits = ((d - 1.0) * node.lu + node.ll).next_up().ceil() + 1.0;
        assert!(
            bits.is_finite() && bits < 1e9,
            "separation bound out of reach ({k} radicals)"
        );
        let need = bits as i64;
        let mut p = 128u64;
        // (read once: this runs for every value the filter cannot sign)
        static DBG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let dbg = *DBG.get_or_init(|| std::env::var("FORGE_CAM_DEBUG").is_ok());
        loop {
            if dbg {
                eprintln!("sign: node {a} radicals {k} bound {need} bits, p {p}");
            }
            self.refined_bits += p;
            let v = self.eval_in(&order, p);
            if let Some(lo) = &v.lo
                && !lo.is_zero()
                && !lo.neg
            {
                return Ordering::Greater;
            }
            if let Some(hi) = &v.hi
                && !hi.is_zero()
                && hi.neg
            {
                return Ordering::Less;
            }
            if let (Some(lo), Some(hi)) = (&v.lo, &v.hi) {
                let small = |x: &Dy| x.is_zero() || x.order() <= -need;
                if small(lo) && small(hi) {
                    if dbg && need > 5000 {
                        eprintln!("ZERO {}", std::backtrace::Backtrace::force_capture());
                    }
                    return Ordering::Equal;
                }
            }
            // past the first precision, an expression with no square root that `rational_sign` could
            // not take is decided exactly by `exact_sign` (one root was tried before refinement, in
            // `sign`): the same sign the doubling below would reach, which proves a zero only at
            // the separation bound (thousands of bits, each precision evaluated in turn)
            if exact
                && p == 128
                && k == 0
                && let Some(o) = self.exact_sign(&order, (2 * need).max(4096) as u64)
            {
                return o;
            }
            // two roots or more, past the first precision: decided exactly in their tower, where
            // a tie (an exact zero, from round-numbered input) costs a few exact products, not
            // refinement to the separation bound
            if exact
                && p == 128
                && k >= 2
                && let Some(o) = self.tower_sign(&order)
            {
                return o;
            }
            p *= 2;
            assert!(p < (1u64 << 26), "precision out of reach");
        }
    }

    /// The exact sign of the last node of `order` (a closure, increasing), when its closure has
    /// at most one distinct square root: every value is then a + b√c with a, b, c rational and
    /// √c that one root's value (c ≥ 0: its operand, rational, the only radical below it), and
    /// +, −, ×, ÷ stay in that field exactly. The sign of a + b√c: of a where b or c is 0, of b
    /// where a is 0, their common sign where they agree, else of a's or b's term, whichever has
    /// the larger square (a² against b²c, exactly). None (the caller goes on as before) where a
    /// number grows past `cap` bits, a divisor's norm is 0, or the radicand is negative: never a
    /// wrong sign, only no answer.
    fn exact_sign(&self, order: &[u32], cap: u64) -> Option<Ordering> {
        let mut val: Vec<Quad> = Vec::with_capacity(order.len());
        let at = |x: &u32| order.binary_search(x).expect("an operand is in the closure");
        // the radicand c, once its root is met
        let mut c: Option<Q> = None;
        for &i in order {
            let v = match &self.nodes[i as usize].op {
                Op::Lit(d) => Quad::rat(Q::dy(d.clone())),
                Op::Add(x, y) => val[at(x)].add(&val[at(y)]),
                Op::Sub(x, y) => val[at(x)].add(&val[at(y)].neg()),
                Op::Neg(x) => val[at(x)].neg(),
                Op::Mul(x, y) => val[at(x)].mul(&val[at(y)], c.as_ref()),
                Op::Div(x, y) => val[at(x)].div(&val[at(y)], c.as_ref())?,
                Op::Sqrt(x) => {
                    let r = &val[at(x)];
                    // the one radical: its operand has no root in it, so it is rational
                    if !r.b.is_zero() || c.is_some() || r.a.sign() == Ordering::Less {
                        return None;
                    }
                    c = Some(r.a.clone());
                    Quad {
                        a: Q::zero(),
                        b: Q::one(),
                    }
                }
            };
            if v.bits() > cap {
                return None;
            }
            val.push(v);
        }
        let v = val.pop()?;
        Some(v.sign(c.as_ref()))
    }

    /// The exact sign of the last node of `order` with any number of distinct square roots (up to
    /// `Tower::MAX`), computed in their tower (`Tower`): a square root of a radicand equal to an
    /// earlier one is that root. None (the caller refines as before) where a coefficient grows
    /// past `Tower::CAP` bits, the work passes `Tower::WORK` rational operations, a divisor's
    /// value is 0, a radicand is negative, or there are too many roots: never a wrong sign, only
    /// no answer, and never more than a bounded cost before it. An exact tie among radicals, which refinement proves
    /// only at the separation bound (some hundred thousand bits for three roots), is a zero here.
    fn tower_sign(&self, order: &[u32]) -> Option<Ordering> {
        let mut t = Tower::new();
        let mut m = 0usize;
        let mut val: Vec<Vec<Q>> = Vec::with_capacity(order.len());
        let at = |x: &u32| order.binary_search(x).expect("an operand is in the closure");
        for &i in order {
            let v = match &self.nodes[i as usize].op {
                Op::Lit(d) => vec![Q::dy(d.clone())],
                Op::Add(x, y) => t.add(&Tower::pad(&val[at(x)], m), &Tower::pad(&val[at(y)], m))?,
                Op::Sub(x, y) => t.add(
                    &Tower::pad(&val[at(x)], m),
                    &Tower::neg(&Tower::pad(&val[at(y)], m)),
                )?,
                Op::Neg(x) => Tower::neg(&val[at(x)]),
                Op::Mul(x, y) => t.mul(&Tower::pad(&val[at(x)], m), &Tower::pad(&val[at(y)], m), m)?,
                Op::Div(x, y) => {
                    let inv = t.inv(&Tower::pad(&val[at(y)], m), m)?;
                    t.mul(&Tower::pad(&val[at(x)], m), &inv, m)?
                }
                Op::Sqrt(x) => {
                    let r = Tower::pad(&val[at(x)], m);
                    match t.sign(&r, m)? {
                        Ordering::Less => return None,
                        Ordering::Equal => vec![Q::zero()],
                        Ordering::Greater => {
                            // the same radicand: the same root
                            let mut same = None;
                            for j in 0..m {
                                let d = t.add(&Tower::pad(&t.c[j], m), &Tower::neg(&r))?;
                                if Tower::is_zero(&d) {
                                    same = Some(j);
                                    break;
                                }
                            }
                            let j = match same {
                                Some(j) => j,
                                None => {
                                    if m == Tower::MAX {
                                        return None;
                                    }
                                    t.c.push(r);
                                    m += 1;
                                    m - 1
                                }
                            };
                            let mut v = vec![Q::zero(); 1 << m];
                            v[1 << j] = Q::one();
                            v
                        }
                    }
                }
            };
            val.push(v);
        }
        let v = val.pop()?;
        let v = Tower::pad(&v, m);
        t.sign(&v, m)
    }

    /// sign(a - b), without keeping the difference.
    pub fn cmp(&mut self, a: R, b: R) -> Ordering {
        let (ia, ib) = (self.iv(a), self.iv(b));
        if ia.hi < ib.lo {
            return Ordering::Less;
        }
        if ia.lo > ib.hi {
            return Ordering::Greater;
        }
        let m = self.mark();
        let d = self.sub(a, b);
        let s = self.sign(d);
        self.release(m);
        s
    }

    /// A dyadic strictly between a and b, given a < b (decided exactly by the caller).
    pub fn between(&mut self, a: R, b: R) -> Dy {
        let (ia, ib) = (self.iv(a), self.iv(b));
        if ia.hi < ib.lo {
            let m = Dy::from_f64(ia.hi).add(&Dy::from_f64(ib.lo)).half();
            return m;
        }
        let (oa, ob) = (self.closure(a), self.closure(b));
        let mut p = 128u64;
        loop {
            let (va, vb) = (self.eval_in(&oa, p), self.eval_in(&ob, p));
            if let (Some(ah), Some(bl)) = (&va.hi, &vb.lo)
                && ah.cmp(bl) == Ordering::Less
            {
                return ah.add(bl).half();
            }
            p *= 2;
            assert!(p < (1u64 << 26), "between: a < b does not hold");
        }
    }

    /// A close f64 to the exact value (nearest at 2^-60 relative, enough for output).
    pub fn approx(&self, a: R) -> f64 {
        let iv = self.iv(a);
        if iv.lo == iv.hi {
            return iv.lo;
        }
        let order = self.closure(a);
        let mut p = 96u64;
        loop {
            let v = self.eval_in(&order, p);
            if let (Some(l), Some(h)) = (&v.lo, &v.hi) {
                // both ends round to the same nearest f64: that is the answer
                let (a1, b1) = (nearest(l), nearest(h));
                if a1 == b1 || p >= 1024 {
                    return a1;
                }
            }
            if p >= 1024 {
                return iv.mid();
            }
            p *= 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `bmul` as it was (all four corners compared): the reference for the case split.
    fn bmul_corners(a: &BigIval, b: &BigIval, p: u64) -> BigIval {
        match (&a.lo, &a.hi, &b.lo, &b.hi) {
            (Some(al), Some(ah), Some(bl), Some(bh)) => {
                let c = [al.mul(bl), al.mul(bh), ah.mul(bl), ah.mul(bh)];
                let mut lo = 0usize;
                let mut hi = 0usize;
                let mut i = 1;
                while i < 4 {
                    if c[i].cmp(&c[lo]) == Ordering::Less {
                        lo = i;
                    }
                    if c[i].cmp(&c[hi]) == Ordering::Greater {
                        hi = i;
                    }
                    i += 1;
                }
                BigIval {
                    lo: Some(c[lo].round(p, false)),
                    hi: Some(c[hi].round(p, true)),
                }
            }
            _ => BigIval::whole(),
        }
    }

    /// The order of dyadics, and the interval product by its sign cases, are what comparing
    /// differences and all four corners give: on random intervals with zero, negative,
    /// positive and straddling ends, at several precisions.
    #[test]
    fn compare_and_product_cases() {
        let mut s = 0x0123_4567_89ab_cdefu64;
        let mut next = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s
        };
        let mut pick = || {
            let r = next();
            let x = match r % 6 {
                0 => 0.0,
                1 => ((r >> 8) % 7) as f64 - 3.0,
                _ => {
                    let m = (r >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0;
                    // a power of two: exact folded or not (forge-num is below forge-math's ipow)
                    #[allow(clippy::disallowed_methods)]
                    let p = 2f64.powi((r % 200) as i32 - 100);
                    m * p
                }
            };
            Dy::from_f64(x)
        };
        for _ in 0..20_000 {
            let (x, y) = (pick(), pick());
            let d = x.sub(&y);
            let want = if d.is_zero() {
                Ordering::Equal
            } else if d.neg {
                Ordering::Less
            } else {
                Ordering::Greater
            };
            assert_eq!(x.cmp(&y), want, "{x:?} {y:?}");
            let iv = |u: Dy, v: Dy| {
                let (lo, hi) = if u.cmp(&v) == Ordering::Greater {
                    (v, u)
                } else {
                    (u, v)
                };
                BigIval {
                    lo: Some(lo),
                    hi: Some(hi),
                }
            };
            let (a, b) = (iv(x, y), iv(pick(), pick()));
            for p in [64, 128, 256] {
                let (m, c) = (bmul(&a, &b, p), bmul_corners(&a, &b, p));
                assert_eq!((&m.lo, &m.hi), (&c.lo, &c.hi));
                let (n, d) = (a.lo.as_ref().unwrap(), b.hi.as_ref().unwrap());
                if !d.is_zero() {
                    assert_eq!(n.div_both(d, p), (n.div(d, p, false), n.div(d, p, true)));
                }
            }
        }
    }

    #[test]
    fn dyadic_exact() {
        for &x in &[0.0, 1.0, -0.1, 3.5, 1e-300, -2.5e300, f64::MIN_POSITIVE / 8.0] {
            let d = Dy::from_f64(x);
            assert_eq!(d.to_f64(false), x);
            assert_eq!(d.to_f64(true), x);
        }
        let s = Dy::from_f64(0.1).add(&Dy::from_f64(0.2));
        assert!(s.to_f64(false) <= 0.30000000000000004 && s.to_f64(true) >= 0.30000000000000004);
    }

    struct Rng(u64);
    impl Rng {
        fn u(&mut self, n: u64) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 33) % n
        }
    }

    /// The hand model of the field route (verify/forge-cam/ForgeCam/Quad.lean), on values where
    /// each rule decides: the product keeps b1·b2·c (`quad_mul`: (1 + √2)² = 3 + 2√2), the
    /// quotient is by the conjugate over the norm (`quad_div`: 1 / (1 + √2) = −1 + √2), and the
    /// sign of a + b√c with a, b of opposite signs is a's where a² > b²c, b's where a² < b²c, and
    /// 0 where they are equal (`quad_sign_opp`, `quad_sign_opp'`). Mutation (REMOVED-CHECKS
    /// cam-real-quad): dropping the b1·b2·c term, or swapping the opposite-sign rule, fails it.
    #[test]
    fn the_field_route_follows_its_hand_model() {
        let q = |x: f64| Q::dy(Dy::from_f64(x));
        let quad = |a: f64, b: f64| Quad { a: q(a), b: q(b) };
        let two = q(2.0);
        let c = Some(&two);
        // the exact value of a pair as (a, b), compared by the sign of the difference
        let same = |x: &Quad, a: f64, b: f64| {
            let d = x.add(&quad(a, b).neg());
            d.a.sign() == Ordering::Equal && d.b.sign() == Ordering::Equal
        };
        let p = quad(1.0, 1.0).mul(&quad(1.0, 1.0), c);
        assert!(same(&p, 3.0, 2.0), "(1 + √2)² is 3 + 2√2: {p:?}");
        let p = quad(3.0, -2.0).mul(&quad(5.0, 7.0), c);
        assert!(same(&p, 15.0 - 28.0, 21.0 - 10.0), "(3 − 2√2)(5 + 7√2): {p:?}");
        let r = quad(1.0, 0.0).div(&quad(1.0, 1.0), c).expect("the norm is −1");
        assert!(same(&r, -1.0, 1.0), "1 / (1 + √2) is −1 + √2: {r:?}");
        // the signs: no root part; a = 0; the same signs; opposite signs either way, and equal
        let cases: [(f64, f64, f64, Ordering); 9] = [
            (-3.0, 0.0, 2.0, Ordering::Less),
            (0.0, -1.0, 2.0, Ordering::Less),
            (1.0, 1.0, 2.0, Ordering::Greater),
            (3.0, -2.0, 2.0, Ordering::Greater), // 9 > 8
            (1.0, -1.0, 2.0, Ordering::Less),    // 1 < 2
            (-3.0, 2.0, 2.0, Ordering::Less),    // 9 > 8
            (-1.0, 1.0, 2.0, Ordering::Greater), // 1 < 2
            (2.0, -1.0, 4.0, Ordering::Equal),   // 4 = 4
            (-2.0, 1.0, 4.0, Ordering::Equal),
        ];
        for (a, b, cv, want) in cases {
            let cq = q(cv);
            assert_eq!(quad(a, b).sign(Some(&cq)), want, "{a} + {b}√{cv}");
        }
    }

    /// The field route (`exact_sign`, at most one distinct root) gives the sign the doubling gives,
    /// on random expressions over small literals and one root, and on zeros built so the filter
    /// cannot see them: (x + y)(x − y) − (x² − y²), (x / y)·y − x, x·√c·√c − x·c, and the norm
    /// (a + b√c)(a − b√c) − (a² − b²c).
    #[test]
    fn the_field_route_agrees_with_the_doubling() {
        let mut g = Rng(3);
        let (mut zeros, mut nonzeros, mut routed) = (0, 0, 0);
        for case in 0..400 {
            let mut c = Ctx::new();
            let lit = |c: &mut Ctx, g: &mut Rng| {
                let v = (g.u(2001) as f64 - 1000.0) / 64.0 + if g.u(2) == 0 { 0.1 } else { 0.0 };
                c.lit(v)
            };
            // the radicand and its root (a square's root folds to a literal: then no radical)
            let cv = {
                let v = (g.u(50) + 1) as f64 / 8.0;
                c.lit(v)
            };
            let rad = c.sqrt(cv);
            let mut pool: Vec<R> = (0..4).map(|_| lit(&mut c, &mut g)).collect();
            if case % 2 == 0 {
                pool.push(rad);
            }
            for _ in 0..8 {
                let (x, y) = (
                    pool[g.u(pool.len() as u64) as usize],
                    pool[g.u(pool.len() as u64) as usize],
                );
                let v = match g.u(4) {
                    0 => c.add(x, y),
                    1 => c.sub(x, y),
                    2 => c.mul(x, y),
                    _ => {
                        if c.sign_by_refinement(y) == Ordering::Equal {
                            continue;
                        }
                        c.div(x, y)
                    }
                };
                pool.push(v);
            }
            let (x, y) = (pool[pool.len() - 1], pool[pool.len() - 2]);
            // the zeros
            let xpy = c.add(x, y);
            let xmy = c.sub(x, y);
            let pr = c.mul(xpy, xmy);
            let (x2, y2) = (c.sqr(x), c.sqr(y));
            let d2 = c.sub(x2, y2);
            let z1 = c.sub(pr, d2);
            let mut tests = vec![x, y, xpy, z1];
            if c.sign_by_refinement(y) != Ordering::Equal {
                let q = c.div(x, y);
                let qy = c.mul(q, y);
                tests.push(c.sub(qy, x));
            }
            let xr = c.mul(x, rad);
            let xrr = c.mul(xr, rad);
            let xc = c.mul(x, cv);
            tests.push(c.sub(xrr, xc));
            let br = c.mul(y, rad);
            let (p1, p2) = (c.add(x, br), c.sub(x, br));
            let nm = c.mul(p1, p2);
            let yc = c.mul(y2, cv);
            let n2 = c.sub(x2, yc);
            tests.push(c.sub(nm, n2));
            for t in tests {
                let want = c.sign_by_refinement(t);
                let order = c.closure(t);
                if c.radicals(&order) <= 1
                    && let Some(got) = c.exact_sign(&order, 1 << 20)
                {
                    routed += 1;
                    assert_eq!(got, want, "case {case}");
                }
                assert_eq!(c.sign(t), want, "case {case}");
                if want == Ordering::Equal {
                    zeros += 1;
                } else {
                    nonzeros += 1;
                }
            }
        }
        assert!(
            zeros > 800 && nonzeros > 800 && routed > 2000,
            "{zeros} {nonzeros} {routed}"
        );
    }

    /// The tower route (two roots or more) against refinement alone: random expressions over
    /// two or three roots (one nested: a root of an expression with a root), ties built several
    /// ways (identities, and dependent roots: √a √b against √(ab)), each sign the same.
    #[test]
    fn the_tower_route_agrees_with_the_doubling() {
        let mut g = Rng(11);
        let (mut zeros, mut nonzeros, mut routed) = (0, 0, 0);
        for case in 0..120 {
            let mut c = Ctx::new();
            let small = |c: &mut Ctx, g: &mut Rng| {
                let v = (g.u(41) as f64 - 20.0) / 4.0 + if g.u(2) == 0 { 0.5 } else { 0.0 };
                c.lit(v)
            };
            let pos = |c: &mut Ctx, g: &mut Rng| {
                let v = (g.u(30) + 2) as f64 / 4.0;
                c.lit(v)
            };
            let (ca, cb) = (pos(&mut c, &mut g), pos(&mut c, &mut g));
            let (ra, rb) = (c.sqrt(ca), c.sqrt(cb));
            // a nested root: √(ca + rb), its radicand irrational
            let nest_in = c.add(ca, rb);
            let rn = c.sqrt(nest_in);
            let mut pool: Vec<R> = (0..3).map(|_| small(&mut c, &mut g)).collect();
            pool.push(ra);
            pool.push(rb);
            if case % 3 == 0 {
                pool.push(rn);
            }
            for _ in 0..6 {
                let (x, y) = (
                    pool[g.u(pool.len() as u64) as usize],
                    pool[g.u(pool.len() as u64) as usize],
                );
                let v = match g.u(4) {
                    0 => c.add(x, y),
                    1 => c.sub(x, y),
                    2 => c.mul(x, y),
                    _ => {
                        if c.sign_by_refinement(y) == Ordering::Equal {
                            continue;
                        }
                        c.div(x, y)
                    }
                };
                pool.push(v);
            }
            let (x, y) = (pool[pool.len() - 1], pool[pool.len() - 2]);
            let mut tests = vec![x, y, c.add(x, y), c.sub(x, y)];
            // (x + y)(x − y) − (x² − y²) = 0
            let (xpy, xmy) = (c.add(x, y), c.sub(x, y));
            let pr = c.mul(xpy, xmy);
            let (x2, y2) = (c.sqr(x), c.sqr(y));
            let d2 = c.sub(x2, y2);
            tests.push(c.sub(pr, d2));
            // √a √b − √(ab) = 0, the roots dependent
            let ab = c.mul(ca, cb);
            let rab = c.sqrt(ab);
            let rarb = c.mul(ra, rb);
            tests.push(c.sub(rarb, rab));
            // x (√a + √b) − (x √a + x √b) = 0, and a near miss
            let s = c.add(ra, rb);
            let xs = c.mul(x, s);
            let (xa, xb) = (c.mul(x, ra), c.mul(x, rb));
            let xab = c.add(xa, xb);
            tests.push(c.sub(xs, xab));
            let tiny = c.lit(1.0 / 1024.0);
            let xab_t = c.add(xab, tiny);
            tests.push(c.sub(xs, xab_t));
            // √(ca + √cb)² − ca − √cb = 0
            let rn2 = c.sqr(rn);
            let back = c.sub(rn2, nest_in);
            tests.push(back);
            for t in tests {
                let want = c.sign_by_refinement(t);
                let order = c.closure(t);
                if c.radicals(&order) >= 2
                    && let Some(got) = c.tower_sign(&order)
                {
                    routed += 1;
                    assert_eq!(got, want, "case {case}");
                }
                assert_eq!(c.sign(t), want, "case {case}");
                if want == Ordering::Equal {
                    zeros += 1;
                } else {
                    nonzeros += 1;
                }
            }
        }
        assert!(
            zeros > 200 && nonzeros > 400 && routed > 300,
            "{zeros} {nonzeros} {routed}"
        );
    }

    /// The tower route over five roots of full-mantissa radicands (as coordinates have), against
    /// refinement alone: random shallow expressions and zeros built from them, each sign the
    /// same; where the tower answers it agrees, and where it gives up (past its budget) `sign`
    /// still agrees.
    #[test]
    fn the_tower_route_agrees_over_five_full_mantissa_roots() {
        let mut g = Rng(29);
        let (mut zeros, mut nonzeros, mut routed, mut gave_up) = (0, 0, 0, 0);
        for case in 0..40 {
            let mut c = Ctx::new();
            // radicands with full 53-bit mantissas
            let rad = |c: &mut Ctx, g: &mut Rng| {
                let v = 1.0 + (g.u(1 << 30) as f64) / (1u64 << 30) as f64 * 9.0 + 1e-9 * g.u(997) as f64;
                c.lit(v)
            };
            let cs: Vec<R> = (0..5).map(|_| rad(&mut c, &mut g)).collect();
            let rs: Vec<R> = cs.iter().map(|&x| c.sqrt(x)).collect();
            let small = |c: &mut Ctx, g: &mut Rng| {
                let v = (g.u(41) as f64 - 20.0) / 8.0 + 0.125;
                c.lit(v)
            };
            let mut pool: Vec<R> = rs.clone();
            pool.push(small(&mut c, &mut g));
            pool.push(small(&mut c, &mut g));
            for _ in 0..5 {
                let (x, y) = (
                    pool[g.u(pool.len() as u64) as usize],
                    pool[g.u(pool.len() as u64) as usize],
                );
                let v = match g.u(4) {
                    0 => c.add(x, y),
                    1 => c.sub(x, y),
                    2 => c.mul(x, y),
                    _ => {
                        if c.sign_by_refinement(y) == Ordering::Equal {
                            continue;
                        }
                        c.div(x, y)
                    }
                };
                pool.push(v);
            }
            let (x, y) = (pool[pool.len() - 1], pool[pool.len() - 2]);
            // a sum over all five roots, and zeros built from it
            let mut sum = rs[0];
            for &r in &rs[1..] {
                sum = c.add(sum, r);
            }
            let mut tests = vec![x, y, c.sub(x, y), sum];
            // x (Σ√cᵢ) − Σ x√cᵢ = 0
            let xs = c.mul(x, sum);
            let mut parts = c.mul(x, rs[0]);
            for &r in &rs[1..] {
                let xr = c.mul(x, r);
                parts = c.add(parts, xr);
            }
            tests.push(c.sub(xs, parts));
            // (√c₀ + √c₁)² − (c₀ + c₁ + 2√c₀√c₁) = 0
            let s01 = c.add(rs[0], rs[1]);
            let sq = c.sqr(s01);
            let c01 = c.add(cs[0], cs[1]);
            let r01 = c.mul(rs[0], rs[1]);
            let two = c.lit(2.0);
            let tr = c.mul(two, r01);
            let rhs = c.add(c01, tr);
            tests.push(c.sub(sq, rhs));
            // √c₂ √c₃ √c₄ (√c₂)⁻¹ − √c₃ √c₄ = 0
            let r34 = c.mul(rs[3], rs[4]);
            let r234 = c.mul(rs[2], r34);
            let q = c.div(r234, rs[2]);
            tests.push(c.sub(q, r34));
            for t in tests {
                let want = c.sign_by_refinement(t);
                let order = c.closure(t);
                if c.radicals(&order) >= 2 {
                    match c.tower_sign(&order) {
                        Some(got) => {
                            routed += 1;
                            assert_eq!(got, want, "case {case}");
                        }
                        None => gave_up += 1,
                    }
                }
                assert_eq!(c.sign(t), want, "case {case}");
                if want == Ordering::Equal {
                    zeros += 1;
                } else {
                    nonzeros += 1;
                }
            }
        }
        assert!(
            zeros >= 100 && nonzeros >= 100 && routed >= 100,
            "{zeros} {nonzeros} {routed} {gave_up}"
        );
    }

    /// Quotients nested over five and six roots square their coefficients at every level of the
    /// tower (never reduced): unbounded, one such sign took minutes (a CAM pocket's offset, before
    /// the tower's work was bounded). The tower gives up within its budget and the sign is still
    /// exact (refinement's).
    #[test]
    fn deep_quotients_over_many_roots_stay_bounded() {
        let mut c = Ctx::new();
        // radicands with full 53-bit mantissas, as coordinates have
        let roots: Vec<R> = [
            2.123456789123457,
            3.987654321987654,
            5.555555555111111,
            7.314159265358979,
            11.2718281828459,
            13.61803398874989,
        ]
        .iter()
        .map(|&v| {
            let l = c.lit(v);
            c.sqrt(l)
        })
        .collect();
        let mut x = c.lit(1.0);
        for k in 0..16 {
            let (a, b) = (roots[k % 6], roots[(k + 1) % 6]);
            let num = c.add(x, a);
            let den = c.add(b, roots[(k + 3) % 6]);
            x = c.div(num, den);
        }
        let order = c.closure(x);
        assert!(c.radicals(&order) >= 5);
        // past the tower's coefficient cap within a few levels: it gives up, and refinement signs
        assert_eq!(c.tower_sign(&order), None);
        let near = c.lit(0.5);
        let d = c.sub(x, near);
        let want = c.sign_by_refinement(d);
        assert_eq!(c.sign(d), want);
    }

    #[test]
    fn decides_ties_exactly() {
        let mut c = Ctx::new();
        // sqrt(2) * sqrt(2) - 2 == 0
        let two = c.lit(2.0);
        let r = c.sqrt(two);
        let rr = c.mul(r, r);
        let z = c.sub(rr, two);
        assert_eq!(c.sign(z), Ordering::Equal);
        // (sqrt(3) + sqrt(2))^2 - (5 + 2 sqrt 6) == 0, with three radicals
        let three = c.lit(3.0);
        let six = c.lit(6.0);
        let five = c.lit(5.0);
        let (r3, r6) = (c.sqrt(three), c.sqrt(six));
        let s = c.add(r3, r);
        let s2 = c.sqr(s);
        let t = c.mul(two, r6);
        let rhs = c.add(five, t);
        let z2 = c.sub(s2, rhs);
        assert_eq!(c.sign(z2), Ordering::Equal);
        // a near-tie that is not one: sqrt(1e30 + 1) - 1e15 > 0
        let big = c.lit(1e30);
        let one = c.lit(1.0);
        let b1 = c.add(big, one);
        let sb = c.sqrt(b1);
        let e15 = c.lit(1e15);
        let d = c.sub(sb, e15);
        assert_eq!(c.sign(d), Ordering::Greater);
        // 0.1 + 0.2 != 0.3 exactly (as the doubles they are)
        let (a, b, cc) = (c.lit(0.1), c.lit(0.2), c.lit(0.3));
        let ab = c.add(a, b);
        assert_eq!(c.cmp(ab, cc), Ordering::Greater);
        // division
        let third = c.div(one, three);
        let back = c.mul(third, three);
        assert_eq!(c.cmp(back, one), Ordering::Equal);
    }

    #[test]
    fn between_is_strict() {
        let mut c = Ctx::new();
        let two = c.lit(2.0);
        let r = c.sqrt(two);
        let one = c.lit(1.0);
        let e = c.lit(f64::EPSILON);
        let r2 = c.add(r, e);
        let m = c.between(r, r2);
        let mn = c.dy(m);
        assert_eq!(c.cmp(r, mn), Ordering::Less);
        assert_eq!(c.cmp(mn, r2), Ordering::Less);
        let _ = one;
    }
}
