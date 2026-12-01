//! Seed levels for geometry-preserving local refinement of a certified volume.

const FIRST_DECADE: i32 = -324;
const LAST_DECADE: i32 = 308;
const PREFERRED: [u32; 3] = [1, 2, 5];

fn level(index: usize) -> f64 {
    let decade = FIRST_DECADE + (index / PREFERRED.len()) as i32;
    let significant = PREFERRED[index % PREFERRED.len()];
    // Parse the nominal decimal directly so a boundary such as 0.2 is the
    // same binary64 value as an authored 0.2 rather than a repeated product.
    format!("{significant}e{decade}")
        .parse()
        .expect("valid decimal size level")
}

/// Nearest strictly coarser 1–2–5 size, in the study's physical units.
/// The level is a seed for refinement, never a substitute for the requested size.
pub(super) fn preferred_coarser_size(target: f64) -> Option<f64> {
    if !target.is_finite() || target <= 0. {
        return None;
    }
    let count = (LAST_DECADE - FIRST_DECADE + 1) as usize * PREFERRED.len();
    let (mut lo, mut hi) = (0, count);
    while lo < hi {
        let middle = lo + (hi - lo) / 2;
        if level(middle) <= target {
            lo = middle + 1;
        } else {
            hi = middle;
        }
    }
    if lo == count {
        return None;
    }
    let next = level(lo);
    next.is_finite().then_some(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferred_level_is_strict_even_at_decimal_boundaries() {
        for (target, next) in [
            (0.2, 0.5),
            (1., 2.),
            (2., 5.),
            (3.5, 5.),
            (4.25, 5.),
            (5., 10.),
            (9.999, 10.),
            (2000., 5000.),
        ] {
            assert_eq!(preferred_coarser_size(target), Some(next));
        }
        assert_eq!(preferred_coarser_size(0.2_f64.next_down()), Some(0.2));
        assert_eq!(preferred_coarser_size(0.2_f64.next_up()), Some(0.5));
    }

    #[test]
    fn extreme_targets_do_not_produce_zero_infinity_or_the_same_level() {
        assert_eq!(preferred_coarser_size(f64::from_bits(1)), Some(f64::from_bits(2)));
        assert_eq!(preferred_coarser_size(1e308_f64.next_down()), Some(1e308));
        for target in [0., -1., f64::MAX, f64::INFINITY, f64::NAN] {
            assert!(preferred_coarser_size(target).is_none());
        }
    }
}
