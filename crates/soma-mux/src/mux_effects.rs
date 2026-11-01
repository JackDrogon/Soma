use std::thread;

use smallvec::SmallVec;
use soma_kernel::invalidation::Invalidation;
use soma_kernel::model_key::WinLinkKey;

use crate::alerts::AlertKind;

/// A domain fact delivered at the step's original notification point.
pub enum MuxNotice {
    /// One enabled alert for a live link; the use case keeps its window alive through delivery.
    Alert {
        /// Enabled bell, activity or silence condition to deliver.
        kind: AlertKind,
        /// Live session-window link whose alert policy admitted the notice.
        winlink: WinLinkKey,
    },
}

/// Ordered domain effects; invalidations and notices share one sequence and must not be coalesced.
pub enum MuxEffect {
    /// Delivers a domain notification at this position in the effect sequence.
    Notice(MuxNotice),
    /// Marks presentation state stale at this position in the effect sequence.
    Invalidate(Invalidation),
}

/// A use-case-owned buffer, drained only after all model borrows have ended.
/// Four inline slots cover an alert step's maximum two effects (status plus notice), with spare
/// room for nested steps; larger families may spill without changing order or limiting effects.
///
/// # Panics
/// Debug builds reject a nonempty buffer dropped outside unwinding; intentional omission needs `discard`.
#[must_use = "mux effects must be executed or explicitly discarded"]
#[derive(Default)]
pub struct MuxEffects {
    pending: SmallVec<[MuxEffect; 4]>,
}

impl MuxEffects {
    /// Creates an empty buffer for reuse across the use case's domain steps and flush boundaries.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends one effect without inspecting or executing earlier effects.
    pub(crate) fn push(&mut self, effect: MuxEffect) {
        self.pending
            .push(effect);
    }

    /// Removes effects in insertion order for the executor, which must exhaust the iterator.
    pub fn drain(&mut self) -> impl Iterator<Item = MuxEffect> + '_ {
        self.pending
            .drain(..)
    }

    /// Explicitly omits all pending effects; the call site must explain why delivery is unnecessary.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "alert delivery always drains; explicit cancellation is part of the buffer contract"
        )
    )]
    pub(crate) fn discard(&mut self) {
        self.pending
            .clear();
    }
}

impl Drop for MuxEffects {
    fn drop(&mut self) {
        if !thread::panicking() {
            debug_assert!(
                self.pending
                    .is_empty(),
                "mux effects were not executed"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use soma_kernel::model_key::SessionKey;

    use super::*;
    use crate::test_fixtures::issued_keys;

    #[test]
    fn drain_preserves_mixed_order_after_spilling_and_allows_reuse() {
        let [winlink] = issued_keys::<WinLinkKey, 1>();
        let [session] = issued_keys::<SessionKey, 1>();
        let mut effects = MuxEffects::new();
        for _ in 0..3 {
            effects.push(MuxEffect::Invalidate(Invalidation::StatusSession(session)));
            effects.push(MuxEffect::Notice(MuxNotice::Alert {
                kind: AlertKind::Bell,
                winlink,
            }));
        }
        let order: Vec<_> = effects
            .drain()
            .map(|effect| matches!(effect, MuxEffect::Notice(_)))
            .collect();
        assert_eq!(order, [false, true, false, true, false, true]);
        effects.push(MuxEffect::Invalidate(Invalidation::StatusSession(session)));
        // This fixture has no executor or clients; intentional cancellation tests explicit omission.
        effects.discard();
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "mux effects were not executed")]
    fn dropping_pending_effects_is_rejected() {
        let [session] = issued_keys::<SessionKey, 1>();
        let mut effects = MuxEffects::new();
        effects.push(MuxEffect::Invalidate(Invalidation::StatusSession(session)));
    }

    #[test]
    fn unwinding_with_pending_effects_does_not_abort() {
        use std::panic;
        let result = panic::catch_unwind(|| {
            let [session] = issued_keys::<SessionKey, 1>();
            let mut effects = MuxEffects::new();
            effects.push(MuxEffect::Invalidate(Invalidation::StatusSession(session)));
            panic!("producer failed");
        });
        assert!(result.is_err());
    }
}
