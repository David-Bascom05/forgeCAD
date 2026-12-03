//! How much work the reading of one thing from a file may take: a count of evaluations of a file's
//! spline surfaces and of steps round a mesh's largest fans, the costs nothing else bounds. The same on every machine, so a file is
//! refused or not alike everywhere. Off unless a `scoped` budget lives, and nothing made here counts.

use std::cell::Cell;

thread_local! {
    static LEFT: Cell<u64> = const { Cell::new(u64::MAX) };
    static LIMITED: Cell<bool> = const { Cell::new(false) };
    /// What this thread has spent, all told (wrapping), less what was spent inside `uncounted`:
    /// only differences mean anything. Unlike `LEFT`, no `scoped` resets it.
    static SPENT: Cell<u64> = const { Cell::new(0) };
    /// The op in flight on this thread (`op`), if any.
    static METER: Cell<Option<Meter>> = const { Cell::new(None) };
}

/// What the reading of one solid from a file may spend, where its caller sets no other (the import's
/// `Limits::max_evals`, measured in research/step/README.md).
pub const FILE: u64 = 1 << 25;

/// From now on, `most` evaluations: only through `scoped`, whose drop ends it.
fn begin(most: u64) {
    LEFT.set(most);
    LIMITED.set(true);
}

/// No limit again.
fn end() {
    LEFT.set(u64::MAX);
    LIMITED.set(false);
}

/// Whether a `scoped` budget lives on this thread. (Not `left() == u64::MAX`: what is spent with
/// no limit set still counts down from there.)
pub fn limited() -> bool {
    LIMITED.get()
}

/// `most` evaluations while this lives, no limit again when it goes, unwinding too: a read that
/// panics leaves no limit behind for what runs next on its thread.
pub struct Budget(());

#[must_use = "the budget ends when this is dropped"]
pub fn scoped(most: u64) -> Budget {
    begin(most);
    Budget(())
}

impl Drop for Budget {
    fn drop(&mut self) {
        end();
    }
}

#[inline]
pub fn spend() {
    LEFT.set(LEFT.get().saturating_sub(1));
    SPENT.set(SPENT.get().wrapping_add(1));
}

pub fn spend_many(n: u64) {
    LEFT.set(LEFT.get().saturating_sub(n));
    SPENT.set(SPENT.get().wrapping_add(n));
}

/// What this thread has spent so far, cache fills (`uncounted`) left out: only differences mean
/// anything (what a stretch of work cost).
pub fn spent() -> u64 {
    SPENT.get()
}

/// `f`, a cache's fill, not counted in `spent`: a value kept for later is made by whichever op
/// asks first, so what each op spends would hang on what ran before it, or on another thread.
/// Nor is it under its op's meter (`op`): a fill is never cut short by a cap (a value kept half
/// made would be wrong for every op after), and makes the same value inside an op or out. (A
/// read's limit, `LEFT`, still counts it, as it did.)
#[inline]
pub fn uncounted<T>(f: impl FnOnce() -> T) -> T {
    let _back = Uncounted(SPENT.get(), METER.take());
    f()
}

/// `uncounted`'s count and meter put back when it goes, unwinding too.
struct Uncounted(u64, Option<Meter>);

impl Drop for Uncounted {
    #[inline]
    fn drop(&mut self) {
        SPENT.set(self.0);
        METER.set(self.1.take());
    }
}

/// One op's meter (`op`): `spent` at its start, whether a carry onto a spline rim is allowed in
/// it, the cap on its whole spend, if one was asked and taken (`cap_op`), and what was asked.
#[derive(Clone, Copy, Debug)]
struct Meter {
    start: u64,
    carry: bool,
    cap: Option<u64>,
    /// how many caps were asked (`caps_asked`), taken or not
    asked: u64,
    /// the least cap asked, taken or not
    wanted: Option<u64>,
}

/// How an op (`op`) went.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ran {
    /// it went past a cap it took: its caller refuses, whatever came back (work past the cap is
    /// cut short: `op_over`)
    pub over: bool,
    /// something in it asked for a cap (a carry onto a spline rim) that it did not allow
    pub wanted: bool,
}

/// `f` run as one op: its spend metered from here, so that a cap asked inside it (`cap_op`) is a
/// cap on all it spends, from its start. `carry`: whether what needs such a cap may be done in it
/// (else `cap_op` only notes it was asked: `Ran::wanted`). One op runs on one thread, so the
/// verdict is its whole spend's, the same on any machine and any number of threads; with cache
/// fills `uncounted` and remembered answers `charge`d their cost, the same in any order. An op
/// inside another: its own meter, and its spend and charges counted in the outer's too.
pub fn op<T>(carry: bool, f: impl FnOnce() -> T) -> (T, Ran) {
    let m = metered(carry);
    let r = f();
    (r, m.ran())
}

/// `op` as a guard, for a caller whose op is not a closure (its value then stays where it is
/// made): the op's meter from here while this lives, the one before it again when it goes,
/// unwinding too; `Metered::ran` says how it went so far.
#[must_use = "the op's meter ends when this is dropped"]
#[inline]
pub fn metered(carry: bool) -> Metered {
    Metered(METER.replace(Some(Meter {
        start: SPENT.get(),
        carry,
        cap: None,
        asked: 0,
        wanted: None,
    })))
}

/// An op's meter while it lives (`metered`): the outer one it set aside.
pub struct Metered(Option<Meter>);

impl Metered {
    /// Whether something in the op asked for a cap it did not allow (`Ran::wanted`), alone.
    #[inline]
    pub fn wanted(&self) -> bool {
        METER.get().is_some_and(|m| m.asked > 0 && m.cap.is_none())
    }

    /// How the op went so far.
    pub fn ran(&self) -> Ran {
        Ran {
            over: op_over(),
            wanted: METER.get().is_some_and(|m| m.asked > 0 && m.cap.is_none()),
        }
    }
}

impl Drop for Metered {
    #[inline]
    fn drop(&mut self) {
        METER.set(self.0.take());
    }
}

/// Whether an op that allows a carry (`op(true, ..)`) is in flight on this thread: what is found
/// in one may differ from what is found outside.
pub fn carries() -> bool {
    METER.get().is_some_and(|m| m.carry)
}

/// Where this thread is: 0 outside an op, 1 in one that allows no carry, 2 in one that does
/// (`metered`). What is found may differ between them.
#[inline]
pub fn context() -> u8 {
    match METER.get() {
        None => 0,
        Some(m) => 1 + m.carry as u8,
    }
}

/// The op in flight may spend `most` in all, from its start (a lower cap asked before stays), if
/// it allows a carry: then true. Else false (outside an op, nothing noted; inside one, noted as
/// wanted): the caller does not do what needs the cap.
pub fn cap_op(most: u64) -> bool {
    match METER.get() {
        Some(mut m) => {
            m.asked += 1;
            m.wanted = Some(m.wanted.map_or(most, |c| c.min(most)));
            if m.carry {
                m.cap = Some(m.cap.map_or(most, |c| c.min(most)));
            }
            METER.set(Some(m));
            m.carry
        }
        None => false,
    }
}

/// How many caps the op in flight was asked, and the least of them (for a remembered answer to
/// ask its cap again: `ssi::searched`).
pub fn caps_asked() -> (u64, Option<u64>) {
    METER.get().map_or((0, None), |m| (m.asked, m.wanted))
}

/// What a remembered answer cost when it was found, spent again: an op spends the same whether
/// its answers are fresh or remembered (`spent` only: a read's limit is as it was).
pub fn charge(n: u64) {
    SPENT.set(SPENT.get().wrapping_add(n));
}

/// Whether the op in flight is past the cap it took: its answer is refused whatever comes back,
/// so its work may stop here.
#[inline]
pub fn op_over() -> bool {
    match METER.get() {
        Some(Meter {
            start, cap: Some(c), ..
        }) => SPENT.get().wrapping_sub(start) > c,
        _ => false,
    }
}

/// Whether what `scoped` allowed is gone: the caller stops and says so.
pub fn over() -> bool {
    LEFT.get() == 0
}

/// How many are left (`u64::MAX` less what was spent, with no limit set).
pub fn left() -> u64 {
    LEFT.get()
}

#[cfg(test)]
mod tests {
    // catches the panic it causes: under WASI a panic aborts (no unwinding), so native only
    #[cfg(not(target_os = "wasi"))]
    #[test]
    fn a_read_that_panics_leaves_no_limit_behind() {
        let r = std::panic::catch_unwind(|| {
            let _b = super::scoped(3);
            super::spend_many(5);
            panic!("a read went wrong");
        });
        assert!(r.is_err());
        assert_eq!(super::left(), u64::MAX);
        assert!(!super::limited());
    }

    #[test]
    fn an_ops_verdict_is_its_whole_spend_in_any_order() {
        use super::*;
        // the same work, its cache fill made before the op or inside it: the same spend, verdict
        let fill = || uncounted(|| spend_many(50));
        let work = |filled_first: bool| {
            if filled_first {
                fill();
            }
            op(true, || {
                assert!(cap_op(100));
                if !filled_first {
                    fill();
                }
                spend_many(60);
                let mid = op_over();
                spend_many(60);
                (mid, op_over())
            })
        };
        assert_eq!(work(true), work(false));
        assert_eq!(work(true).0, (false, true));
        assert_eq!(
            work(true).1,
            Ran {
                over: true,
                wanted: false
            }
        );
        // a remembered answer charged its cost counts as the fresh one did
        let (_, ran) = op(true, || {
            cap_op(100);
            charge(101);
        });
        assert!(ran.over);
        // no cap asked: never over; and none outside an op
        assert_eq!(op(true, || spend_many(1 << 40)).1, Ran::default());
        assert!(!cap_op(1));
        assert!(!carries() && !op_over());
        // an op that allows no carry: the cap is not taken, only noted as wanted
        let (taken, ran) = op(false, || {
            let t = cap_op(10);
            spend_many(100);
            (t, op_over())
        });
        assert_eq!(
            (taken, ran),
            (
                (false, false),
                Ran {
                    over: false,
                    wanted: true
                }
            )
        );
        // an op inside another: its own cap; its spend the outer's too
        let ((inner, mid), outer) = op(true, || {
            cap_op(100);
            let inner = op(true, || spend_many(80)).1;
            (inner, op_over())
        });
        assert!(!inner.over && !mid && !outer.over);
        let (_, outer) = op(true, || {
            cap_op(100);
            op(true, || spend_many(120))
        });
        assert!(outer.over);
    }

    #[test]
    fn a_fill_is_never_counted_or_cut_short() {
        use super::*;
        let ((), ran) = op(true, || {
            cap_op(10);
            uncounted(|| {
                // past the cap inside: not seen there, no cap may be taken there
                spend_many(100);
                assert!(!op_over() && !carries() && !cap_op(1));
            });
            assert!(carries() && !op_over());
        });
        assert!(!ran.over);
        // a read's limit still counts a fill
        let _b = scoped(10);
        uncounted(|| spend_many(20));
        assert!(over());
    }

    #[test]
    fn what_is_spent_with_no_limit_leaves_none_set() {
        super::spend_many(7);
        assert!(!super::limited());
        let b = super::scoped(10);
        assert!(super::limited());
        drop(b);
        assert!(!super::limited());
    }
}
