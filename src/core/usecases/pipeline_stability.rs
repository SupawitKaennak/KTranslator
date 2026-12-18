//! Decide whether a captured frame is ready for OCR.

pub(super) struct FrameStability {
    pub hash: u64,
    pub previous_hash: u64,
    pub stable_hash: u64,
    pub stable_since_ms: u64,
    pub first_unstable_at: u64,
    pub now_ms: u64,
    pub debounce_ms: u64,
    pub max_unstable_ms: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum StabilityDecision {
    Unchanged,
    HashChanged,
    WaitingDebounce,
    Ready,
}

impl FrameStability {
    pub fn decide(&self) -> StabilityDecision {
        let unstable_since_start = if self.first_unstable_at == 0 {
            0
        } else {
            self.now_ms.saturating_sub(self.first_unstable_at)
        };
        if self.max_unstable_ms > 0 && unstable_since_start >= self.max_unstable_ms {
            return StabilityDecision::Ready;
        }
        if self.hash == self.previous_hash && self.previous_hash != 0 {
            return StabilityDecision::Unchanged;
        }
        if (self.hash != self.stable_hash || self.stable_since_ms == 0) && self.debounce_ms != 0 {
            return StabilityDecision::HashChanged;
        }
        let unstable_duration = if self.stable_since_ms == 0 {
            0
        } else {
            self.now_ms.saturating_sub(self.stable_since_ms)
        };
        if unstable_duration < self.debounce_ms {
            return StabilityDecision::WaitingDebounce;
        }
        StabilityDecision::Ready
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> FrameStability {
        FrameStability {
            hash: 2,
            previous_hash: 1,
            stable_hash: 2,
            stable_since_ms: 100,
            first_unstable_at: 100,
            now_ms: 150,
            debounce_ms: 100,
            max_unstable_ms: 800,
        }
    }

    #[test]
    fn observes_unchanged_hash_changes_and_debounce() {
        let mut state = frame();
        assert_eq!(state.decide(), StabilityDecision::WaitingDebounce);
        state.previous_hash = 2;
        assert_eq!(state.decide(), StabilityDecision::Unchanged);
        state.previous_hash = 1;
        state.stable_hash = 3;
        assert_eq!(state.decide(), StabilityDecision::HashChanged);
        state.stable_hash = 2;
        state.now_ms = 200;
        assert_eq!(state.decide(), StabilityDecision::Ready);
    }

    #[test]
    fn force_proceed_and_disabled_debounce_preserve_behavior() {
        let mut state = frame();
        state.previous_hash = state.hash;
        state.now_ms = 899;
        assert_eq!(state.decide(), StabilityDecision::Unchanged);
        state.now_ms = 900;
        assert_eq!(state.decide(), StabilityDecision::Ready);
        state.debounce_ms = 0;
        state.previous_hash = 1;
        state.stable_hash = 3;
        state.first_unstable_at = 0;
        assert_eq!(state.decide(), StabilityDecision::Ready);
    }

    #[test]
    fn zero_maximum_disables_forced_proceed_and_zero_debounce_is_immediate() {
        let mut state = frame();
        state.max_unstable_ms = 0;
        state.stable_hash = 99;
        state.now_ms = 100_000;
        assert_eq!(state.decide(), StabilityDecision::HashChanged);
        state.debounce_ms = 0;
        assert_eq!(state.decide(), StabilityDecision::Ready);
    }
}
