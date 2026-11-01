use std::cell::{Ref, RefCell, RefMut};

use soma_kernel::cell::Cell;
use soma_kernel::model_key::PaneKey;
use soma_kernel::pane_id::PaneId;
use soma_slots::companion_slots::CompanionSlots;

use super::pane_screens::{PaneScreens, ScreenFlags};
use super::screen::screen::Screen;

/// Emulator-owned screen companions for identities issued by the model registry.
/// Records never retain model pins; registration and retirement accompany model storage.
#[derive(Default)]
pub struct PaneScreenStore {
    records: RefCell<CompanionSlots<PaneKey, PaneScreens>>,
}

impl PaneScreenStore {
    /// Returns inactive then active style caches; unregistered fixtures retain empty-pane defaults.
    pub fn window_styles(&self, key: PaneKey) -> [(Cell, u32); 2] {
        self.with_pane(key, |screens| [screens.cached_window_cell(false), screens.cached_window_cell(true)])
            .unwrap_or([(Cell::ZEROED, 0); 2])
    }

    /// Publishes a base before recursive expansion, retaining the previous dim level.
    pub fn set_window_cell(&self, key: PaneKey, active: bool, cell: Cell) {
        self.with_pane_mut(key, |screens| screens.set_cached_window_cell(active, cell));
    }

    /// Publishes a resolved style without changing screen invalidation.
    pub fn set_window_style(&self, key: PaneKey, active: bool, cell: Cell, dim: u32) {
        self.with_pane_mut(key, |screens| {
            screens.set_cached_window_cell(active, cell);
            screens.set_cached_window_dim(active, dim);
        });
    }

    /// Reads live screen invalidation; unregistered fixture panes have no pending output state.
    pub fn flags(&self, key: PaneKey) -> ScreenFlags {
        self.with_pane(key, PaneScreens::flags)
            .unwrap_or_default()
    }

    /// Commits invalidation immediately, including during the same parser/writer batch.
    pub fn insert_flags(&self, key: PaneKey, flags: ScreenFlags) {
        self.with_pane_mut(key, |screens| screens.insert_flags(flags));
    }

    /// Clears only acknowledged invalidation, leaving other pending state intact.
    pub fn remove_flags(&self, key: PaneKey, flags: ScreenFlags) {
        self.with_pane_mut(key, |screens| screens.remove_flags(flags));
    }

    /// Reports whether incremental output is already covered by redraw or explicitly dropped.
    pub fn drawing_suppressed(&self, key: PaneKey) -> bool {
        self.flags(key)
            .intersects(ScreenFlags::REDRAW | ScreenFlags::DROP)
    }

    /// Marks a full redraw synchronously, without changing drop or style state.
    pub fn mark_redraw(&self, key: PaneKey) {
        self.insert_flags(key, ScreenFlags::REDRAW);
    }

    /// Whether a full redraw already covers synchronized dirty rows.
    pub fn pane_redraw_pending(&self, key: PaneKey) -> bool {
        self.flags(key)
            .contains(ScreenFlags::REDRAW)
    }

    /// Clears only theme invalidation and returns the caller-sampled identity of a surviving screen owner.
    pub(crate) fn take_theme_changed(&self, key: PaneKey, id: PaneId) -> Option<PaneId> {
        self.with_pane_mut(key, |screens| {
            screens.remove_flags(ScreenFlags::THEMECHANGED);
            id
        })
    }

    /// Marks default-colour changes without losing a previously pending background/theme change.
    pub fn mark_style_changed(&self, key: PaneKey, theme_changed: bool) {
        let mut flags = ScreenFlags::STYLECHANGED;
        if theme_changed {
            flags.insert(ScreenFlags::THEMECHANGED);
        }
        self.insert_flags(key, flags);
    }

    /// Queries alternate-screen occupancy, retaining empty-pane defaults for unregistered fixtures.
    /// Models, when needed, must already be borrowed; the base must be restored by its writer.
    pub fn is_alternate(&self, key: PaneKey) -> bool {
        self.with_pane(key, PaneScreens::is_alternate)
            .unwrap_or(false)
    }

    /// Transfers the registered pane's base to its writer, ending the store borrow before output.
    ///
    /// # Panics
    /// Panics if the pane has no screen record or its base is already with a writer.
    pub fn take_base(&self, key: PaneKey) -> Box<Screen> {
        self.with_pane_mut(key, PaneScreens::take_base)
            .expect("writer pane screens are registered")
    }

    /// Returns a writer's base to its exact generation; a retired generation discards the screen.
    pub(crate) fn restore_base(&self, key: PaneKey, screen: Box<Screen>) {
        self.with_pane_mut(key, |screens| screens.restore_base(screen));
    }

    /// Borrows companions for a short query, after models when both stores are needed.
    /// Callbacks, notifications and owner destruction must follow release of this guard.
    ///
    /// # Panics
    /// Debug builds reject nested shared access as well as conflicting mutable access.
    pub fn borrow(&self) -> Ref<'_, CompanionSlots<PaneKey, PaneScreens>> {
        self.assert_unborrowed();
        self.records
            .borrow()
    }

    /// Borrows companions exclusively; removed owners must be dropped after this guard ends.
    ///
    /// # Panics
    /// Panics if the store is already borrowed.
    pub fn borrow_mut(&self) -> RefMut<'_, CompanionSlots<PaneKey, PaneScreens>> {
        self.assert_unborrowed();
        self.records
            .borrow_mut()
    }

    /// Reads a matching generation without allocating a record for an unregistered fixture.
    /// The callback must not re-enter this store or invoke external effects.
    pub fn with_pane<R>(&self, key: PaneKey, read: impl FnOnce(&PaneScreens) -> R) -> Option<R> {
        let records = self.borrow();
        Some(read(records.get(key)?))
    }

    /// Mutates a matching generation before callbacks or removed-owner destruction.
    /// Missing generations remain absent; the callback must not re-enter this store.
    pub fn with_pane_mut<R>(&self, key: PaneKey, update: impl FnOnce(&mut PaneScreens) -> R) -> Option<R> {
        let mut records = self.borrow_mut();
        Some(update(records.get_mut(key)?))
    }

    /// Rejects hidden nested access before a joint borrow acquires either store.
    pub fn assert_unborrowed(&self) {
        debug_assert!(
            self.records
                .try_borrow_mut()
                .is_ok(),
            "nested pane screen access"
        );
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use soma_slots::companion_slots::CompanionError;
    use soma_slots::slot_map::SlotMap;

    use super::*;

    /// Screen allocation and metadata stay with their generation through retirement and slot reuse.
    #[test]
    fn retirement_preserves_the_base_and_rejects_stale_generations() {
        use std::ptr;

        use crate::test_fixtures;
        let mut panes = SlotMap::<PaneKey, _>::new();
        let key = panes.insert(());
        panes
            .remove(key)
            .unwrap();
        let next = panes.insert(());
        let store = PaneScreenStore::default();
        let settings = test_fixtures::fixture::default_settings().window_defaults;
        let mut screens = PaneScreens::new(settings);
        screens
            .base_mut()
            .set_cursor_x(7);
        let address = ptr::from_ref(screens.base());
        store
            .borrow_mut()
            .register(key, screens)
            .unwrap();
        assert_eq!(store.with_pane(next, |_| ()), None);
        assert_eq!(store.with_pane_mut(next, |_| ()), None);
        assert!(
            store
                .borrow_mut()
                .take(next)
                .is_none()
        );
        assert_eq!(
            store
                .borrow_mut()
                .register(next, PaneScreens::new(settings)),
            Err(CompanionError::StaleOccupant)
        );
        let retired = store
            .borrow_mut()
            .take(key)
            .unwrap();
        assert_eq!(ptr::from_ref(retired.base()), address);
        assert_eq!(
            retired
                .base()
                .cursor_x(),
            7
        );
        store
            .borrow_mut()
            .register(next, PaneScreens::new(settings))
            .unwrap();
        assert_eq!(store.with_pane(key, |_| ()), None);
        assert_eq!(store.with_pane(next, |screens| screens.input_parser_owner()), Some(None));
        drop(retired);
    }

    /// Missing fixture reads allocate nothing, and shared access cannot hide same-store reentry.
    #[test]
    fn missing_fixtures_do_not_allocate_and_nested_borrows_are_rejected() {
        use soma_test_harness::allocator;
        let key = SlotMap::<PaneKey, _>::new().insert(());
        let store = PaneScreenStore::default();
        let before = allocator::allocation_count();
        assert!(!store.is_alternate(key));
        assert_eq!(store.with_pane(key, |_| ()), None);
        assert_eq!(allocator::allocation_count(), before);
        let guard = store.borrow();
        assert!(catch_unwind(AssertUnwindSafe(|| store.borrow())).is_err());
        assert!(catch_unwind(AssertUnwindSafe(|| store.borrow_mut())).is_err());
        drop(guard);
        assert!(
            store
                .borrow_mut()
                .take(key)
                .is_none()
        );
    }
}
