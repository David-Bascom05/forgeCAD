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

/// `f` under a budget of its own: at most `limit` evaluations, charged to nothing else, with
/// this thread's own budget put back after (unwinding too). Gives what `f` spent, and its answer.
/// For a caller that must know one piece's cost on its own, or hold one piece to a share of the
/// whole: a piece that runs its own out sees `over()`, while the caller's budget is untouched
/// until the caller charges the spend itself (`spend_many`).
pub fn isolated<T>(limit: u64, f: impl FnOnce() -> T) -> (u64, T) {
    struct Put(u64, bool);
    impl Drop for Put {
        fn drop(&mut self) {
            LEFT.set(self.0);
            LIMITED.set(self.1);
        }
    }
    let _put = Put(LEFT.get(), LIMITED.get());
    LEFT.set(limit);
    LIMITED.set(true);
    let t = f();
    (limit - LEFT.get(), t)
}

/// `f` of each of `0..n`, as one after another on this thread under its budget would give them,
/// worked out on all cores (`forge_math::par::map`) as far as that is the same.
///
/// Each item runs under a budget of its own: what was left, less what the items done so far
/// spent. An item that ran its own out is not taken. Then, in item order, the answers are taken
/// while the items' spends summed in order stay below what was left: such an item, one by one,
/// would have started with more than it spent, as it had here, so no `over` was true in either
/// run (and nothing else of a budget changes what an item computes): the same answer. The items
/// from the first not taken on are run one by one on this thread, as before, and this thread is
/// charged what the taken ones spent. With no budget set, the items just run on all cores.
pub fn map<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    map_until(n, f, |_| false)
}

/// [`map`] for a caller that, one by one, stops after the first answer `stop` holds of: the
/// answers up to and including it (the others are not wanted), and the budget charged what the
/// items up to it spent, as one by one. (With no budget set, every item runs.)
pub fn map_until<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync, stop: impl Fn(&T) -> bool) -> Vec<T> {
    use std::sync::atomic::{AtomicU64, Ordering};
    if !limited() {
        let mut all = forge_math::par::map(n, f);
        if let Some(k) = all.iter().position(&stop) {
            all.truncate(k + 1);
        }
        return all;
    }
    let left = left();
    let done = AtomicU64::new(0);
    let got = forge_math::par::map(n, |k| {
        let own = left.saturating_sub(done.load(Ordering::Relaxed));
        if own == 0 {
            return None;
        }
        // this thread's own budget put back after, unwinding too (the caller's thread runs items)
        struct Put(u64, bool);
        impl Drop for Put {
            fn drop(&mut self) {
                LEFT.set(self.0);
                LIMITED.set(self.1);
            }
        }
        let _put = Put(LEFT.get(), LIMITED.get());
        LEFT.set(own);
        LIMITED.set(true);
        let t = f(k);
        let rest = LEFT.get();
        let spent = own - rest;
        done.fetch_add(spent, Ordering::Relaxed);
        (rest > 0).then_some((t, spent))
    });
    let mut out = Vec::with_capacity(n);
    let mut spent = 0u64;
    for g in got {
        match g {
            Some((t, s)) if spent + s < left => {
                spent += s;
                let last = stop(&t);
                out.push(t);
                if last {
                    spend_many(spent);
                    return out;
                }
            }
            _ => break,
        }
    }
    spend_many(spent);
    for k in out.len()..n {
        let t = f(k);
        let last = stop(&t);
        out.push(t);
        if last {
            break;
        }
    }
    out
}

/// `f` of each of `0..n` on all cores, for items whose answers no budget changes (they test none):
/// the answers, and this thread charged what they spent together (to none left at most). That
/// sum is one by one's whatever the order, though not each item's share: an evaluation that
/// fills a cache is paid by whichever item fills it first, once. With no budget set, the items
/// just run on all cores.
pub fn map_counted<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    if !limited() {
        return forge_math::par::map(n, f);
    }
    let got = forge_math::par::map(n, |k| {
        struct Put(u64, bool);
        impl Drop for Put {
            fn drop(&mut self) {
                LEFT.set(self.0);
                LIMITED.set(self.1);
            }
        }
        let _put = Put(LEFT.get(), LIMITED.get());
        // a budget no item runs out: what it spends, counted
        LEFT.set(u64::MAX);
        LIMITED.set(true);
        let t = f(k);
        (t, u64::MAX - LEFT.get())
    });
    let mut spent = 0u64;
    let out = got
        .into_iter()
        .map(|(t, s)| {
            spent = spent.saturating_add(s);
            t
        })
        .collect();
    spend_many(spent);
    out
}

/// `f` of each of `0..n` on all cores, where together they spend less than this thread's budget
/// has left (then no item, nor any order of them one by one, ran it out: the answers are those of
/// any such order), and `accept` (the caller's own test of the answers together) holds, this
/// thread charged what they spent; else `None`, nothing charged. With no budget set, the items
/// just run on all cores.
pub fn map_all<T: Send>(
    n: usize,
    f: impl Fn(usize) -> T + Sync,
    accept: impl FnOnce(&[T]) -> bool,
) -> Option<Vec<T>> {
    let (got, limit, left) = each_within(n, f);
    let mut out = Vec::with_capacity(n);
    let mut spent = 0u64;
    for g in got {
        let (t, s) = g?;
        spent = spent.saturating_add(s);
        out.push(t);
    }
    if (limit && spent >= left) || !accept(&out) {
        return None;
    }
    if limit {
        spend_many(spent);
    }
    Some(out)
}

/// The longest start of `f(0..n)` that one by one on this thread under its budget would give
/// alike, worked out on all cores, where `take` (asked in item order, of the answers so far
/// taken) also accepts each: the caller's own test that an item's answer holds after the ones
/// before it. The budget is charged what the taken items spent; the caller works the rest out
/// one by one. Each item runs under what was left less what finished items spent, and is taken
/// only while the spends summed in item order stay below what was left (as [`map`]).
pub fn map_prefix<T: Send>(
    n: usize,
    f: impl Fn(usize) -> T + Sync,
    mut take: impl FnMut(&T) -> bool,
) -> Vec<T> {
    let (got, limit, left) = each_within(n, f);
    let mut out = Vec::with_capacity(n);
    let mut spent = 0u64;
    for g in got {
        match g {
            Some((t, s)) if (!limit || spent + s < left) && take(&t) => {
                spent += s;
                out.push(t);
            }
            _ => break,
        }
    }
    if limit {
        spend_many(spent);
    }
    out
}

/// Each item on all cores under a budget of what this thread has left less what finished items
/// spent, with what it spent; None where it ran that out. Whether a budget lives, and what it left.
#[allow(clippy::type_complexity)]
fn each_within<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync) -> (Vec<Option<(T, u64)>>, bool, u64) {
    use std::sync::atomic::{AtomicU64, Ordering};
    let limit = limited();
    let left = if limit { left() } else { u64::MAX };
    let done = AtomicU64::new(0);
    let got = forge_math::par::map(n, |k| {
        if !limit {
            return Some((f(k), 0));
        }
        let own = left.saturating_sub(done.load(Ordering::Relaxed));
        if own == 0 {
            return None;
        }
        // this thread's own budget put back after, unwinding too (the caller's thread runs items)
        struct Put(u64, bool);
        impl Drop for Put {
            fn drop(&mut self) {
                LEFT.set(self.0);
                LIMITED.set(self.1);
            }
        }
        let _put = Put(LEFT.get(), LIMITED.get());
        LEFT.set(own);
        LIMITED.set(true);
        let t = f(k);
        let rest = LEFT.get();
        let spent = own - rest;
        done.fetch_add(spent, Ordering::Relaxed);
        (rest > 0).then_some((t, spent))
    });
    (got, limit, left)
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

    /// An isolated piece spends its own budget, not the caller's, and the caller is told what it
    /// spent; one that runs its own out sees it, and the caller's is still whole.
    #[test]
    fn isolated_spends_its_own_budget() {
        let b = super::scoped(100);
        let (spent, x) = super::isolated(10, || {
            super::spend_many(4);
            super::over()
        });
        assert_eq!((spent, x), (4, false));
        assert_eq!(super::left(), 100);
        let (spent, out) = super::isolated(10, || {
            super::spend_many(25);
            super::over()
        });
        assert_eq!((spent, out), (10, true));
        assert_eq!((super::left(), super::limited()), (100, true));
        super::spend_many(spent);
        assert_eq!(super::left(), 90);
        drop(b);
        // with no budget of the caller's own, an isolated piece still has one, and leaves none
        let (spent, out) = super::isolated(3, || {
            super::spend_many(5);
            super::over()
        });
        assert_eq!((spent, out), (3, true));
        assert!(!super::limited() && super::left() == u64::MAX);
    }

    /// Items that spend less than is left together: their answers, the budget charged their sum,
    /// as one after another; more: the answers one by one would give, the budget run out where
    /// one by one runs it out.
    #[test]
    fn map_answers_as_one_by_one() {
        let one = |k: usize| {
            super::spend_many(k as u64);
            (k, super::over())
        };
        let b = super::scoped(100);
        let got = super::map(10, one);
        assert_eq!(got, (0..10).map(|k| (k, false)).collect::<Vec<_>>());
        assert_eq!(super::left(), 55);
        // 0 + 1 + .. + 9 = 45 < 55; item 10 runs it out
        let got = super::map(12, one);
        let want: Vec<_> = (0..12).map(|k| (k, k >= 10)).collect();
        assert_eq!(got, want);
        assert_eq!(super::left(), 0);
        assert!(super::limited());
        drop(b);
        // stopped at the first answer asked for: charged up to it, as one by one
        let b = super::scoped(100);
        let got = super::map_until(10, one, |&(k, _)| k == 4);
        assert_eq!(got, (0..5).map(|k| (k, false)).collect::<Vec<_>>());
        assert_eq!(super::left(), 90);
        let got = super::map_until(30, one, |&(k, _)| k == 20);
        // 0..=12 spend 78 of the 90; 13 runs it out, and every one after finds it out
        assert_eq!(got, (0..21).map(|k| (k, k >= 13)).collect::<Vec<_>>());
        drop(b);
        assert!(!super::limited());
    }

    /// The start taken is the one one by one gives, stopped where the caller's test or the budget
    /// stops it, and only it is charged.
    #[test]
    fn map_prefix_takes_the_start_one_by_one_gives() {
        let one = |k: usize| {
            super::spend_many(k as u64);
            (k, super::over())
        };
        let b = super::scoped(100);
        // the caller's test stops it at 5: 0..5 taken, 10 spent
        let mut seen = 0;
        let got = super::map_prefix(10, one, |&(k, _)| {
            seen += 1;
            k < 5
        });
        assert_eq!(got, (0..5).map(|k| (k, false)).collect::<Vec<_>>());
        assert_eq!(super::left(), 90);
        // the budget stops it: 0..=12 spend 78 < 90, 13 would run it out
        let got = super::map_prefix(30, one, |_| true);
        assert_eq!(got, (0..13).map(|k| (k, false)).collect::<Vec<_>>());
        assert_eq!(super::left(), 12);
        // all or none: 0..10 spend 45 of the 12 left, so none, nothing charged; 0..4 spend 6
        assert!(super::map_all(10, one, |_| true).is_none());
        assert_eq!(super::left(), 12);
        assert!(super::map_all(4, one, |_| false).is_none());
        assert_eq!(super::left(), 12);
        assert_eq!(
            super::map_all(4, one, |_| true),
            Some((0..4).map(|k| (k, false)).collect())
        );
        assert_eq!(super::left(), 6);
        drop(b);
        let _ = seen;
    }

    /// Items that test no budget: their answers whatever is left, the sum charged, to none left.
    #[test]
    fn map_counted_charges_the_sum() {
        let one = |k: usize| {
            super::spend_many(k as u64);
            k
        };
        let b = super::scoped(100);
        assert_eq!(super::map_counted(10, one), (0..10).collect::<Vec<_>>());
        assert_eq!(super::left(), 55);
        assert_eq!(super::map_counted(20, one), (0..20).collect::<Vec<_>>());
        assert_eq!(super::left(), 0);
        assert!(super::over());
        drop(b);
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
