use std::cell::RefCell;
use std::rc::Rc;

use soma_config::options::option_owner::OptionOwner;
use soma_deadline::deadline_owner::DeadlineOwner;
use soma_kernel::model_key::{PaneKey, WindowKey};
use soma_kernel::root_id::RootId;

use crate::mode::id::ModeId;
use crate::mode::kind::ModeKind;
use crate::mode::mode_borrow::ModeBorrow;
use crate::mode::modes::ModeFreed;
use crate::mode::state::mode_state::ModeState;
use crate::mode::state::mode_state_screen::ModeStateScreen;
use crate::mode::window_mode_entry::WindowModeEntry;
use crate::ui_borrow::UiBorrow;

/// Callback context for one mode instance, including reentrant dispatch.
///
/// Carries live UI inputs, identifying an entry without a store borrow.
/// State borrows must end before operations that can reenter the mode; after teardown,
/// retained state handles must not be used to access freed mode resources.
pub struct ModeCtx<'a> {
    ui: UiBorrow<'a>,
    input: ModeBorrow<'a>,
    id: ModeId,
}

impl<'a> ModeCtx<'a> {
    /// Binds a callback to an entry whose dispatch or teardown lifetime the caller maintains.
    pub(super) fn new(ui: UiBorrow<'a>, input: ModeBorrow<'a>, id: ModeId) -> Self {
        Self {
            ui,
            input,
            id,
        }
    }

    /// Copies live presentation inputs without extending entry lifetime or borrowing stores.
    pub fn ui(&self) -> UiBorrow<'a> {
        self.ui
    }

    /// Copies live inputs without borrowing their stores or sampling their options.
    pub fn input(&self) -> ModeBorrow<'a> {
        self.input
    }

    /// Exact pane/instance identity retained for this dispatch, even after logical removal.
    pub fn id(&self) -> ModeId {
        self.id
    }

    /// Non-owning registry key of the pane hosting this instance.
    pub fn pane_key(&self) -> PaneKey {
        self.id
            .pane()
    }

    /// Source pane saved at initialization, absent for modes with no separate source.
    pub fn source_pane_key(&self) -> Option<PaneKey> {
        self.with_entry(WindowModeEntry::source_pane)
    }

    /// Key of the window that holds this mode's pane.
    pub fn window_key(&self) -> WindowKey {
        let registry = self
            .input
            .mux()
            .borrow_registry();
        let pane = registry
            .pane(self.pane_key())
            .expect("mode pane is registered");
        pane.window_key()
            .expect("mode pane has a window")
    }

    /// Names the mode pane's window as the start of an option lookup.
    pub fn window_owner(&self) -> OptionOwner {
        OptionOwner::Window(self.window_key())
    }

    /// Pairs a retained root handle with this instance's identity for deferred deadline work.
    pub fn deadline_owner(&self) -> (RootId, DeadlineOwner) {
        (
            self.input
                .root(),
            self.id
                .deadline_owner(),
        )
    }

    /// Numeric command repetition prefix, initially one.
    pub fn prefix(&self) -> u32 {
        self.with_entry(WindowModeEntry::prefix)
    }

    /// Updates the retained entry's repetition prefix without invoking callbacks.
    pub fn set_prefix(&self, prefix: u32) {
        self.with_entry_mut(|entry| entry.set_prefix(prefix));
    }

    /// Reads the installed state's command capability; initialization must already have installed state.
    pub fn supports_command(&self) -> bool {
        self.with_entry(|entry| {
            entry
                .state()
                .supports_command()
        })
    }

    /// Reads the live entry under a UI borrow; `read` must not mutate that store or reenter dispatch.
    fn with_entry<R>(&self, read: impl FnOnce(&WindowModeEntry) -> R) -> R {
        let records = self
            .input
            .panes()
            .records();
        debug_assert!(
            records
                .try_borrow_mut()
                .is_ok(),
            "nested pane ui access"
        );
        let panes = records.borrow();
        let pane = panes
            .get(self.pane_key())
            .expect("mode pane ui disappeared during dispatch");
        read(pane.mode_entry(self.id))
    }

    /// Mutates the live entry under an exclusive UI borrow, without reentrant UI access.
    fn with_entry_mut<R>(&self, write: impl FnOnce(&mut WindowModeEntry) -> R) -> R {
        let mut panes = self
            .input
            .panes()
            .records()
            .borrow_mut();
        let pane = panes
            .get_mut(self.pane_key())
            .expect("mode pane ui disappeared during dispatch");
        let entry = pane
            .mode_entry_mut(self.id)
            .expect("mode entry disappeared during dispatch");
        write(entry)
    }

    /// Clones the installed state handle after releasing the UI borrow.
    ///
    /// `T` must match the initializer's state type. A handle keeps storage alive, not
    /// resources released by teardown; do not hold a state borrow across reentrant work.
    pub fn state<T: 'static>(&self) -> Rc<RefCell<T>> {
        self.with_entry(|entry| {
            entry
                .state()
                .state::<T>()
        })
    }

    /// Installs the initializer's owned state and returns its typed shared handle.
    ///
    /// Install before creating formats or other work that may query this entry; the
    /// stack exposes its screen only once initialization has completed successfully.
    pub fn install_state<T: ModeStateScreen + 'static>(
        &self,
        value: T,
        supports_command: bool,
    ) -> Rc<RefCell<T>> {
        let (mode_state, state) = ModeState::new(value, supports_command);
        self.with_entry_mut(|entry| entry.install_state(mode_state));
        state
    }

    /// Stored mode identity; the dispatch entry must still be retained.
    pub fn kind(&self) -> ModeKind {
        self.with_entry(WindowModeEntry::kind)
    }

    /// Frees this exact removed instance after the caller has released its entry-store borrow.
    /// Returns redraw and zoom requests for the caller to settle before continuing.
    pub(super) fn free(&mut self) -> ModeFreed {
        self.kind()
            .free(self)
    }

    /// Resizes this kind's presentation with pane dimensions in cells; it may redraw or reenter.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.kind()
            .resize(self, (width, height));
    }

    /// Refreshes list presentations without retaining registry or state borrows; other kinds are unchanged.
    pub fn update(&mut self) {
        self.kind()
            .update(self);
    }

    /// Refreshes cached copy/view appearance and redraws; other kinds are unchanged.
    pub fn style_changed(&mut self) {
        self.kind()
            .style_changed(self);
    }

    /// Resolves the live copy/view key table, or returns `None` for kinds that handle keys directly.
    pub fn key_table(&mut self) -> Option<&'static str> {
        self.kind()
            .key_table(self)
    }
}

/// Test hooks other crates' tests use as well: only mode dispatch constructs a context.
#[cfg(test)]
pub mod test_hooks {
    use super::{ModeBorrow, ModeCtx, ModeId, UiBorrow};

    /// A second context for the same mode instance, as a reentrant dispatch builds one.
    pub fn mode_ctx<'a>(ui: UiBorrow<'a>, input: ModeBorrow<'a>, id: ModeId) -> ModeCtx<'a> {
        ModeCtx::new(ui, input, id)
    }
}

#[cfg(test)]
mod tests {
    use soma_deadline::deadline_owner::ModeInstance;

    use super::*;

    mod dispatch {
        use super::*;
        use crate::mode::modes::Modes;
        use crate::test_fixtures::UiFixture;

        /// Given a missing pane, when dispatching its mode, then the callback is not entered.
        #[test]
        fn missing_modes_do_not_invoke_callbacks() {
            // Given
            let fixture = UiFixture::new();
            use soma_slots::slot_map::SlotMap;
            let id = ModeId::new(SlotMap::<PaneKey, ()>::new().insert(()), ModeInstance::new(1).unwrap());
            let mut invoked = false;

            // When
            let result = Modes::new(fixture.borrow()).with_mode(id, |_| invoked = true);

            // Then
            assert_eq!(result, None, "missing mode {id:?}");
            assert!(!invoked, "a missing mode must not dispatch");
        }
    }
}
