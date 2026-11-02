use std::cell::{Cell, Ref, RefCell};

use soma_id::model_key::{PaneKey, SessionKey, WinLinkKey};
use soma_id::resolved_target::ResolvedTarget;

use crate::alerts::AlertState;
use crate::marked_target::MarkedTarget;
use crate::model_registry::ModelRegistry;
use crate::mux_timer::MuxTimerTable;

/// Role-owned mux models, non-retaining marked target, alert scheduling and the model's timers, with independent
/// borrow scopes.
pub struct MuxState {
    registry: RefCell<ModelRegistry>,
    marked: Cell<MarkedTarget>,
    alerts: AlertState,
    timers: MuxTimerTable,
}

impl MuxState {
    /// Creates role-local empty models, the zero-initialized mark, alert scheduling and an empty timer table.
    pub fn new() -> Self {
        Self {
            registry: RefCell::new(ModelRegistry::new()),
            marked: Cell::new(MarkedTarget::EMPTY),
            alerts: AlertState::default(),
            timers: MuxTimerTable::default(),
        }
    }

    /// The timers of sessions, windows, panes and the alert queue.
    pub fn timers(&self) -> &MuxTimerTable {
        &self.timers
    }

    /// Lends the model cell so joint operations can acquire and release stores in order.
    pub fn registry(&self) -> &RefCell<ModelRegistry> {
        &self.registry
    }

    /// Borrows models for a short query, rejecting nested reads just like the root helper.
    /// The guard must be released before callbacks, effects or removed-owner destruction.
    ///
    /// # Panics
    /// Panics on an exclusive borrow conflict, or on any nested borrow in debug builds.
    pub fn borrow_registry(&self) -> Ref<'_, ModelRegistry> {
        self.assert_registry_unborrowed();
        self.registry
            .borrow()
    }

    /// Rejects even nested reads: a hidden lookup can later become a conflicting write.
    /// Joint operations check every store before acquiring either guard.
    ///
    /// # Panics
    /// Panics in debug builds if any model borrow is active.
    pub fn assert_registry_unborrowed(&self) {
        debug_assert!(
            self.registry
                .try_borrow_mut()
                .is_ok(),
            "nested registry access"
        );
    }

    /// Copies the non-retaining mark; partial or stale keys remain until an explicit update clears them.
    /// Callers must validate liveness before using the referenced model objects.
    pub fn marked(&self) -> MarkedTarget {
        self.marked
            .get()
    }

    /// Updates a local snapshot and commits it after the callback, without holding any cell borrow.
    /// Does not validate liveness or retain owners; callers may repair only part of the stored target.
    pub fn update_marked(&self, update: impl FnOnce(&mut MarkedTarget)) {
        let mut marked = self
            .marked
            .get();
        update(&mut marked);
        self.marked
            .set(marked);
    }

    /// Clears all marked keys and the index without querying models, unlike the initial zero index.
    /// Port of `server_clear_marked()`.
    pub fn clear_marked(&self) {
        self.update_marked(MarkedTarget::clear);
    }

    /// Checks the stored target's live model relationships without changing or retaining the mark.
    /// Port of `server_check_marked()`; partial or stale targets are invalid, regardless of stored index.
    ///
    /// # Panics
    /// Panics on an exclusive registry borrow conflict, or on any nested model borrow in debug builds.
    pub fn has_valid_mark(&self) -> bool {
        let marked = self.marked();
        let registry = self.borrow_registry();
        registry.target_is_live(&marked.snapshot())
    }

    /// Matches all supplied identities against the live mux mark without retaining model owners.
    /// Port of `server_is_marked()`; incomplete or mismatching identities return false without model access.
    ///
    /// # Panics
    /// For matching identities, panics on an exclusive registry borrow conflict or any debug nested borrow.
    pub fn is_marked(
        &self,
        session: Option<SessionKey>,
        winlink: Option<WinLinkKey>,
        pane: Option<PaneKey>,
    ) -> bool {
        if session.is_none() || winlink.is_none() || pane.is_none() {
            return false;
        }
        let marked = self.marked();
        if marked.session_key() != session || marked.winlink_key() != winlink || marked.pane_key() != pane {
            return false;
        }
        self.has_valid_mark()
    }

    /// Snapshots the supplied nullable identities that still resolve, including partial relationships.
    /// Port of `server_set_marked()`; derives the window from the link, clears the index and releases
    /// the registry borrow before replacing the mark. No model owner is retained.
    ///
    /// # Panics
    /// Panics on an exclusive registry borrow conflict, or on any nested model borrow in debug builds.
    pub fn set_marked(&self, session: Option<SessionKey>, winlink: Option<WinLinkKey>, pane: Option<PaneKey>) {
        let marked = {
            let registry = self.borrow_registry();
            let session = session.and_then(|key| registry.session(key));
            let winlink = winlink.and_then(|key| registry.winlink(key));
            let window = winlink
                .and_then(|winlink| winlink.window_key())
                .and_then(|key| registry.window_storage(key));
            let pane = pane.and_then(|key| registry.pane(key));
            MarkedTarget::new(ResolvedTarget {
                session: session.and_then(|session| session.key()),
                winlink: winlink.and_then(|winlink| winlink.key()),
                window: window.and_then(|window| window.key()),
                pane: pane.and_then(|pane| pane.key()),
                index: None,
            })
        };
        self.update_marked(|target| *target = marked);
    }

    /// Role-local alert queue and scheduling state, borrowed independently of model storage.
    pub fn alerts(&self) -> &AlertState {
        &self.alerts
    }
}

impl Default for MuxState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use super::*;
    use crate::test_fixtures::MuxFixture;

    /// Incomplete marks skip model access, while validation and setting reject nested shared borrows.
    #[test]
    fn marked_targets_reject_nested_shared_access() {
        let mux = MuxState::new();
        let _registry = mux.borrow_registry();
        assert!(!mux.is_marked(None, None, None), "incomplete marks must skip model access");
        let results = [
            catch_unwind(AssertUnwindSafe(|| mux.has_valid_mark())).is_err(),
            catch_unwind(AssertUnwindSafe(|| mux.set_marked(None, None, None))).is_err(),
        ];
        assert_eq!(results, [cfg!(debug_assertions); 2]);
    }

    /// Given an empty mark, when queried and cleared, then it stays invalid and unresolved.
    #[test]
    fn empty_mark_stays_invalid_after_clear() {
        let mux = MuxState::new();
        mux.clear_marked();
        assert!(!mux.has_valid_mark(), "empty mark became valid");
        assert_eq!(
            mux.marked()
                .pane_key(),
            None,
            "clear retained a pane"
        );
    }

    /// Given no resolved objects, when setting the mark, then every target remains absent.
    #[test]
    fn unresolved_targets_clear_the_mark_without_selecting_a_window() {
        let mux = MuxState::new();
        mux.set_marked(None, None, None);
        let marked = mux.marked();
        assert_eq!(marked.session_key(), None, "unresolved session");
        assert_eq!(marked.winlink_key(), None, "unresolved link");
        assert_eq!(
            marked
                .snapshot()
                .window,
            None,
            "unresolved window"
        );
        assert_eq!(marked.pane_key(), None, "unresolved pane");
        assert_eq!(
            marked
                .snapshot()
                .index,
            None,
            "cleared mark has no index"
        );
    }

    #[test]
    fn shared_borrow_rejects_nested_reads_with_root_assertion_parity() {
        let fixture = MuxFixture::bare();
        let mux = fixture
            .mux()
            .mux();
        let registry = mux.borrow_registry();
        let root_read = catch_unwind(AssertUnwindSafe(|| {
            fixture
                .mux()
                .with_registry(|_| ())
        }));
        let state_read = catch_unwind(AssertUnwindSafe(|| mux.borrow_registry()));
        assert_eq!(root_read.is_err(), cfg!(debug_assertions));
        assert_eq!(state_read.is_err(), root_read.is_err());
        drop(state_read);
        drop(registry);
        assert!(
            mux.registry()
                .try_borrow_mut()
                .is_ok()
        );
    }

    #[test]
    fn shared_borrow_rejects_exclusive_conflicts_and_releases_after_unwind() {
        let fixture = MuxFixture::bare();
        let input = fixture.mux();
        let mux = input.mux();
        let registry = mux
            .registry()
            .borrow_mut();
        let root_read = catch_unwind(AssertUnwindSafe(|| input.with_registry(|_| ())));
        let state_read = catch_unwind(AssertUnwindSafe(|| mux.borrow_registry()));
        assert!(root_read.is_err());
        assert_eq!(state_read.is_err(), root_read.is_err());
        drop(state_read);
        drop(registry);
        let registry = mux.borrow_registry();
        assert_eq!(
            registry
                .window_keys()
                .count(),
            0
        );
        drop(registry);
        input.with_registry_mut(|_| ());
    }
}
