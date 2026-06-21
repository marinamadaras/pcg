use std::cmp::Ordering;

use crate::pcg::CapabilityKind;

#[must_use]
pub fn resume_gained_capability(
    yield_cap: CapabilityKind,
    resume_cap: Option<CapabilityKind>,
) -> bool {
    match resume_cap {
        None => false,
        Some(resume_cap) => !matches!(
            resume_cap.partial_cmp(&yield_cap),
            Some(Ordering::Less | Ordering::Equal)
        ),
    }
}

#[must_use]
pub fn live_but_no_capability(resume_cap: Option<CapabilityKind>) -> bool {
    !matches!(resume_cap, Some(CapabilityKind::Exclusive | CapabilityKind::Read))
}

#[must_use]
pub fn moved_out_kept_exclusive(resume_cap: Option<CapabilityKind>) -> bool {
    resume_cap == Some(CapabilityKind::Exclusive)
}

#[cfg(test)]
mod tests {
    use super::*;
    use CapabilityKind::{Exclusive, Read, Write};

    // no-gain

    #[test]
    fn equal_capability_is_not_a_gain() {
        assert!(!resume_gained_capability(Exclusive, Some(Exclusive)));
        assert!(!resume_gained_capability(Write, Some(Write)));
    }

    #[test]
    fn losing_capability_is_not_a_gain() {
        assert!(!resume_gained_capability(Exclusive, Some(Write))); // E -> W
        assert!(!resume_gained_capability(Exclusive, Some(Read))); // E -> R
    }

    #[test]
    fn no_capability_at_resume_is_not_a_gain() {
        assert!(!resume_gained_capability(Exclusive, None));
        assert!(!resume_gained_capability(Write, None));
    }

    #[test]
    fn gaining_capability_is_flagged() {
        assert!(resume_gained_capability(Write, Some(Exclusive))); // W -> E
        assert!(resume_gained_capability(Read, Some(Exclusive))); // R -> E
    }

    #[test]
    fn incomparable_capability_is_flagged() {
        assert!(resume_gained_capability(Read, Some(Write)));
        assert!(resume_gained_capability(Write, Some(Read)));
    }

    // liveness

    #[test]
    fn live_local_with_e_or_r_is_not_flagged() {
        assert!(!live_but_no_capability(Some(Exclusive)));
        assert!(!live_but_no_capability(Some(Read)));
    }

    #[test]
    fn live_local_with_w_is_flagged() {
        assert!(live_but_no_capability(Some(Write)));
    }

    #[test]
    fn live_local_with_no_capability_is_flagged() {
        assert!(live_but_no_capability(None));
    }

    // moved-retained

    #[test]
    fn moved_out_with_e_at_resume_is_flagged() {
        assert!(moved_out_kept_exclusive(Some(Exclusive)));
    }

    #[test]
    fn moved_out_with_w_at_resume_is_not_flagged() {
        assert!(!moved_out_kept_exclusive(Some(Write)));
    }

    #[test]
    fn moved_out_absent_at_resume_is_not_flagged() {
        assert!(!moved_out_kept_exclusive(None));
    }

}
