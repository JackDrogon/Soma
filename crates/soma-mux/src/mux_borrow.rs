use std::rc::Rc;

use soma_config::config_globals::ConfigGlobals;
use soma_emulator::pane_screen_store::PaneScreenStore;
use soma_emulator::pane_screens::PaneScreens;
use soma_id::model_key::PaneKey;
use soma_pane_io::pane_streams::PaneStreamState;
use soma_pane_process::pane_processes::PaneProcessState;
use soma_slots::companion_slots::CompanionSlots;
use soma_text::width::width_table::WidthTable;
use soma_timer::deadlines::DispatchOrders;
use soma_timer::timer_table::Timers;
use soma_timer::turn_time::TurnTime;

use crate::deferred_free::{DeferredFree, DeferredFreeQueue};
use crate::model_registry::ModelRegistry;
use crate::mux_state::MuxState;
use crate::mux_timer::MuxTimers;
use crate::pane_companions::{PaneCompanion, PaneCompanionMut, PaneCompanions, PaneCompanionsMut};

/// Live mux data segments; copying references neither borrows stores nor snapshots policy.
/// Only the composition root assembles this bundle; effects must follow release of every guard.
#[derive(Clone, Copy)]
pub struct MuxBorrow<'a> {
    mux: &'a MuxState,
    process: &'a PaneProcessState,
    streams: &'a PaneStreamState,
    ranks: &'a DispatchOrders,
    turn_time: &'a TurnTime,
    globals: &'a ConfigGlobals,
    screens: &'a PaneScreenStore,
    widths: &'a Rc<WidthTable>,
    deferred_frees: &'a dyn DeferredFreeQueue,
}

/// Composition-root inputs for the live mux bundle.
#[derive(Clone, Copy)]
pub struct MuxBorrowInit<'a> {
    /// Live model storage, marked target and queued alerts shared by mux operations.
    pub mux: &'a MuxState,
    /// Process companions: who runs behind each pane and how it ended.
    pub process: &'a PaneProcessState,
    /// Stream companions: each pane's terminal and pipe endpoints and consumer positions.
    pub streams: &'a PaneStreamState,
    /// The role's one issuer of equal-time timer ranks, shared by every domain's timer table.
    pub ranks: &'a DispatchOrders,
    /// The monotonic instant sampled for the current role turn, which timers are armed from.
    pub turn_time: &'a TurnTime,
    /// Global option stores consulted by live inheritance queries.
    pub globals: &'a ConfigGlobals,
    /// Screen companions indexed by the same generational keys as pane models.
    pub screens: &'a PaneScreenStore,
    /// Shared character-width policy used when constructing and updating pane screens.
    pub widths: &'a Rc<WidthTable>,
    /// Reclamation queue drained after active model borrows and callbacks have ended.
    pub deferred_frees: &'a dyn DeferredFreeQueue,
}

impl<'a> MuxBorrow<'a> {
    /// Assembles live mux inputs without borrowing stores or sampling policy.
    pub fn new(init: MuxBorrowInit<'a>) -> Self {
        Self {
            mux: init.mux,
            process: init.process,
            streams: init.streams,
            ranks: init.ranks,
            turn_time: init.turn_time,
            globals: init.globals,
            screens: init.screens,
            widths: init.widths,
            deferred_frees: init.deferred_frees,
        }
    }

    /// Returns the live model state.
    pub fn mux(self) -> &'a MuxState {
        self.mux
    }

    /// Returns the live process state.
    pub fn process(self) -> &'a PaneProcessState {
        self.process
    }

    /// Returns the live pane stream state.
    pub fn streams(self) -> &'a PaneStreamState {
        self.streams
    }

    /// The role's one issuer of equal-time timer ranks; every domain's timer table draws from it.
    pub fn ranks(self) -> &'a DispatchOrders {
        self.ranks
    }

    /// The monotonic instant sampled for this role turn; every domain arms its timers from it.
    pub fn turn_time(self) -> &'a TurnTime {
        self.turn_time
    }

    /// The model's timer table paired with the role's rank issuer and the turn's time.
    pub fn timers(self) -> MuxTimers<'a> {
        Timers::new(
            self.mux
                .timers(),
            self.ranks,
            self.turn_time
                .now(),
        )
    }

    /// Returns the live global configuration stores.
    pub fn globals(self) -> &'a ConfigGlobals {
        self.globals
    }

    /// Returns the pane screen companion store.
    pub fn screens(self) -> &'a PaneScreenStore {
        self.screens
    }

    /// Returns the shared character width table.
    pub fn widths(self) -> &'a Rc<WidthTable> {
        self.widths
    }

    /// Returns the role's reclamation queue.
    pub fn deferred_frees(self) -> &'a dyn DeferredFreeQueue {
        self.deferred_frees
    }

    /// Queues reclamation at the role's next safe point.
    pub fn defer_free(&self, deferred: DeferredFree) {
        self.deferred_frees
            .defer_free(deferred);
    }

    /// Runs one short shared registry operation.
    /// Must not nest registry access or retain a borrow into a callback; debug builds reject even
    /// nested shared access so a hidden lookup cannot later become a conflicting mutation.
    pub fn with_registry<R>(&self, use_registry: impl FnOnce(&ModelRegistry) -> R) -> R {
        self.mux
            .assert_registry_unborrowed();
        let registry = self
            .mux
            .registry()
            .borrow();
        use_registry(&registry)
    }

    /// Runs one short exclusive registry operation.
    /// The closure must finish before callbacks or removed owners are dropped and re-enter the root.
    pub fn with_registry_mut<R>(&self, use_registry: impl FnOnce(&mut ModelRegistry) -> R) -> R {
        let mut registry = self
            .mux
            .registry()
            .borrow_mut();
        use_registry(&mut registry)
    }

    /// Reads a pane's process and stream records; debug builds reject nested access to either store.
    /// The closure must finish before callbacks, notifications or format expansion.
    pub fn with_pane_process<R>(&self, key: PaneKey, f: impl FnOnce(PaneCompanion<'_>) -> R) -> Option<R> {
        self.with_companions(|companions| Some(f(companions.get(key)?)))
    }

    /// Mutates a pane's process and stream records before callbacks or removed-owner destruction.
    pub fn with_pane_process_mut<R>(
        &self,
        key: PaneKey,
        f: impl FnOnce(&mut PaneCompanionMut<'_>) -> R,
    ) -> Option<R> {
        self.with_companions_mut(|companions| Some(f(&mut companions.get_mut(key)?)))
    }

    /// Borrows models then process and stream companions, releasing companions first; no callbacks or reentry.
    pub fn with_registry_and_pane_process<R>(
        &self,
        f: impl FnOnce(&ModelRegistry, PaneCompanions<'_>) -> R,
    ) -> R {
        self.mux
            .assert_registry_unborrowed();
        let models = self
            .mux
            .registry()
            .borrow();
        let result = self.with_companions(|companions| f(&models, companions));
        drop(models);
        result
    }

    /// Borrows models then companions exclusively; owner destruction must follow every release.
    pub fn with_registry_and_pane_process_mut<R>(
        &self,
        f: impl FnOnce(&mut ModelRegistry, &mut PaneCompanionsMut<'_>) -> R,
    ) -> R {
        self.mux
            .assert_registry_unborrowed();
        let mut models = self
            .mux
            .registry()
            .borrow_mut();
        let result = self.with_companions_mut(|companions| f(&mut models, companions));
        drop(models);
        result
    }

    /// Borrows process then stream companions shared, releasing streams first.
    fn with_companions<R>(&self, f: impl FnOnce(PaneCompanions<'_>) -> R) -> R {
        self.process
            .assert_unborrowed();
        self.streams
            .assert_unborrowed();
        let processes = self
            .process
            .processes()
            .borrow();
        let streams = self
            .streams
            .streams()
            .borrow();
        let result = f(PaneCompanions::new(&processes, &streams));
        drop(streams);
        drop(processes);
        result
    }

    /// Borrows process then stream companions exclusively, releasing streams first.
    fn with_companions_mut<R>(&self, f: impl FnOnce(&mut PaneCompanionsMut<'_>) -> R) -> R {
        self.process
            .assert_unborrowed();
        self.streams
            .assert_unborrowed();
        let mut processes = self
            .process
            .processes()
            .borrow_mut();
        let mut streams = self
            .streams
            .streams()
            .borrow_mut();
        let result = f(&mut PaneCompanionsMut::new(&mut processes, &mut streams));
        drop(streams);
        drop(processes);
        result
    }

    /// Borrows models before screens and releases screens first; no callbacks or owner destruction.
    ///
    /// # Panics
    /// Debug builds reject nested access to either store.
    pub fn with_registry_and_screens<R>(
        &self,
        f: impl FnOnce(&ModelRegistry, &CompanionSlots<PaneKey, PaneScreens>) -> R,
    ) -> R {
        self.mux
            .assert_registry_unborrowed();
        self.screens
            .assert_unborrowed();
        let models = self
            .mux
            .registry()
            .borrow();
        let screens = self
            .screens
            .borrow();
        let result = f(&models, &screens);
        drop(screens);
        drop(models);
        result
    }

    /// Mutates models and screens together; callbacks and removed-owner destruction follow both releases.
    ///
    /// # Panics
    /// Panics on conflicting borrows; debug builds also reject nested shared access.
    pub fn with_registry_and_screens_mut<R>(
        &self,
        f: impl FnOnce(&mut ModelRegistry, &mut CompanionSlots<PaneKey, PaneScreens>) -> R,
    ) -> R {
        self.mux
            .assert_registry_unborrowed();
        self.screens
            .assert_unborrowed();
        let mut models = self
            .mux
            .registry()
            .borrow_mut();
        let mut screens = self
            .screens
            .borrow_mut();
        let result = f(&mut models, &mut screens);
        drop(screens);
        drop(models);
        result
    }

    /// Borrows model, process and screen records in order for same-generation registration or retirement.
    /// Owners returned by the callback must be destroyed only after every guard is released.
    ///
    /// # Panics
    /// Panics on conflicting borrows; debug builds reject nested access to any participating store.
    pub fn with_registry_and_pane_process_and_screens_mut<R>(
        &self,
        f: impl FnOnce(
            &mut ModelRegistry,
            &mut PaneCompanionsMut<'_>,
            &mut CompanionSlots<PaneKey, PaneScreens>,
        ) -> R,
    ) -> R {
        self.screens
            .assert_unborrowed();
        self.with_registry_and_pane_process_mut(|models, processes| {
            let mut screens = self
                .screens
                .borrow_mut();
            f(models, processes, &mut screens)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use soma_config::options::option_def::OptionDef;
    use soma_config::options::option_owner::OptionOwner;
    use soma_slots::slot_map::SlotMap;

    use super::*;
    use crate::options::option_views::OptionViews;
    use crate::test_fixtures::MuxFixture;

    #[test]
    fn copying_inputs_does_not_borrow_or_snapshot_options() {
        let fixture = MuxFixture::bare();
        let input = fixture.mux();
        let copy = input;
        let options = OptionViews::new(copy.mux, copy.globals).at(OptionOwner::Global);
        let definition = OptionDef::find(b"focus-events").unwrap();
        let globals = input.globals;
        globals
            .global_options()
            .borrow_mut()
            .set_default(definition, None);
        assert_eq!(options.number(b"focus-events"), 0);
        globals
            .global_options()
            .borrow_mut()
            .set_number(b"focus-events", 1);
        assert_eq!(options.number(b"focus-events"), 1);
        input.with_registry_and_pane_process_and_screens_mut(|_, _, _| {
            let _copy_while_borrowed = fixture.mux();
        });
    }

    #[test]
    fn root_and_bundle_share_nested_access_rejection() {
        let fixture = MuxFixture::bare();
        let input = fixture.mux();
        let key = SlotMap::<PaneKey, ()>::new().insert(());
        let nested_model = catch_unwind(AssertUnwindSafe(|| {
            input.with_registry(|_| input.with_registry(|_| ()));
        }));
        assert_eq!(nested_model.is_err(), cfg!(debug_assertions));
        let nested_process = catch_unwind(AssertUnwindSafe(|| {
            input.with_registry_and_pane_process(|_, _| input.with_pane_process(key, |_| ()));
        }));
        assert_eq!(nested_process.is_err(), cfg!(debug_assertions));
        let nested_screens = catch_unwind(AssertUnwindSafe(|| {
            input.with_registry_and_screens(|_, _| input.with_registry_and_screens(|_, _| ()));
        }));
        assert_eq!(nested_screens.is_err(), cfg!(debug_assertions));
        input.with_registry_and_pane_process_and_screens_mut(|_, _, _| ());
    }

    #[test]
    fn joint_guards_release_before_followup_and_after_unwind() {
        let fixture = MuxFixture::bare();
        let input = fixture.mux();
        let key = SlotMap::<PaneKey, ()>::new().insert(());
        assert_eq!(input.with_pane_process(key, |_| unreachable!()), None::<()>);
        assert_eq!(input.with_pane_process_mut(key, |_| unreachable!()), None::<()>);
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            input.with_registry_and_pane_process_and_screens_mut(|_, _, _| panic!("unwind joint borrow"));
        }));
        assert!(outcome.is_err());
        input.with_registry_and_screens_mut(|_, _| ());
        input.with_registry_and_pane_process_mut(|_, _| ());
        input.with_registry_and_screens(|_, _| ());
        input.with_registry_and_pane_process(|_, _| ());
        input.with_registry_mut(|_| ());
    }
}
