use std::thread;

use bstr::BString;
use smallvec::SmallVec;
use soma_kernel::invalidation::Invalidation;
use soma_kernel::model_key::WindowKey;

use super::input_notifications::InputNotice;

/// An owned parse-time effect, applied in recorded order after the batch's writer has finished.
/// Keys do not pin models; the initiating use case keeps their storage live until execution.
pub enum InputEffect {
    /// Delivers a notice using facts captured at its sequence's sampling point.
    Notice(InputNotice),
    /// Queues the window's bell alert after the preceding bell notice.
    QueueBell(WindowKey),
    /// Applies a legacy window name; an empty name restores automatic-rename inheritance.
    Rename {
        /// Window owning the pane that emitted the legacy rename sequence.
        window: WindowKey,
        /// Accepted raw name bytes captured before the parser resumes.
        name: BString,
    },
    /// Requests presentation damage without reading client state during parsing.
    Invalidate(Invalidation),
}

/// A use-case-owned FIFO shared by all sequences in one parse batch.
/// The executor must drain it without holding store borrows; effects may not be merged or discarded.
/// Four inline slots cover one title (notice plus two invalidations), bell (two), or command pair.
/// Larger batches spill without limiting or changing their sequence.
///
/// # Panics
/// In debug builds, dropping a nonempty buffer panics unless the thread is already unwinding.
#[must_use = "input effects must be executed before their buffer is dropped"]
#[derive(Default)]
pub struct InputEffects {
    pending: SmallVec<[InputEffect; 4]>,
}

impl InputEffects {
    /// Creates an empty buffer; reuse it across the activity and parse phases of the use case.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends one effect at its original sampling point, without executing it.
    pub fn push(&mut self, effect: InputEffect) {
        self.pending
            .push(effect);
    }

    /// Records the border-then-status damage shared by title, path and progress changes.
    pub(crate) fn invalidate_window(&mut self, window: WindowKey) {
        self.push(InputEffect::Invalidate(Invalidation::WindowBorders(window)));
        self.push(InputEffect::Invalidate(Invalidation::StatusWindow(window)));
    }

    /// Removes effects in insertion order for execution; the caller must exhaust the iterator.
    pub fn drain(&mut self) -> impl Iterator<Item = InputEffect> + '_ {
        self.pending
            .drain(..)
    }

    /// Whether every recorded effect has been removed for execution.
    pub(crate) fn is_empty(&self) -> bool {
        self.pending
            .is_empty()
    }
}

impl Drop for InputEffects {
    fn drop(&mut self) {
        if !thread::panicking() {
            debug_assert!(self.is_empty(), "input effects were not executed");
        }
    }
}

#[cfg(test)]
mod tests {
    use soma_kernel::model_key::PaneKey;
    use soma_slots::slot_map::SlotMap;

    use super::*;

    /// Spilling the inline buffer preserves every independently owned title in FIFO order.
    #[test]
    fn drain_preserves_order_after_spilling_and_allows_reuse() {
        let pane = SlotMap::<PaneKey, _>::new().insert(());
        let mut effects = InputEffects::new();
        for index in 0..9 {
            effects.push(InputEffect::Notice(InputNotice::TitleChanged {
                pane,
                title: index
                    .to_string()
                    .into(),
            }));
        }
        let titles: Vec<_> = effects
            .drain()
            .map(|effect| {
                let InputEffect::Notice(InputNotice::TitleChanged {
                    title,
                    ..
                }) = effect
                else {
                    panic!("effect changed kind");
                };
                title
            })
            .collect();
        assert_eq!(
            titles,
            (0..9)
                .map(|index| BString::from(index.to_string()))
                .collect::<Vec<_>>()
        );
        assert!(effects.is_empty());
        effects.push(InputEffect::Notice(InputNotice::Bell(pane)));
        assert_eq!(
            effects
                .drain()
                .count(),
            1
        );
        assert!(effects.is_empty());
    }

    /// An omitted execution boundary fails loudly in debug tests.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "input effects were not executed")]
    fn dropping_pending_effects_is_rejected() {
        let pane = SlotMap::<PaneKey, _>::new().insert(());
        let mut effects = InputEffects::new();
        effects.push(InputEffect::Notice(InputNotice::Bell(pane)));
    }

    /// A producer's panic must not become a double panic while its buffer is unwinding.
    #[test]
    fn unwinding_with_pending_effects_does_not_abort() {
        use std::panic;
        let result = panic::catch_unwind(|| {
            let pane = SlotMap::<PaneKey, _>::new().insert(());
            let mut effects = InputEffects::new();
            effects.push(InputEffect::Notice(InputNotice::Bell(pane)));
            panic!("producer failed");
        });
        assert!(result.is_err());
    }
}
