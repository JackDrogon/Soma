use std::rc::Rc;

use crate::config::config_globals::ConfigGlobals;
use crate::emulator::{PaneScreenStore, PaneScreens};
use crate::kernel::CompanionSlots;
use crate::kernel::DeferredFree;
use crate::kernel::model_key::PaneKey;
use crate::mux::ModelRegistry;
use crate::mux::mux_state::MuxState;
use crate::process::process_state::ProcessState;
use crate::process::{PaneProcessRecord, PaneProcessRegistry};
use crate::runtime::deadline_state::DeadlineState;
use crate::runtime::deferred_frees::DeferredFrees;
use crate::runtime::pending_work::PendingWork;
use crate::text::width::WidthTable;

/// Live mux data segments; copying references neither borrows stores nor snapshots policy.
/// Only the composition root assembles this bundle; effects must follow release of every guard.
#[derive(Clone, Copy)]
pub struct MuxBorrow<'a> {
    mux: &'a MuxState,
    process: &'a ProcessState,
    deadlines: &'a DeadlineState,
    globals: &'a ConfigGlobals,
    screens: &'a PaneScreenStore,
    widths: &'a Rc<WidthTable>,
    deferred_frees: &'a DeferredFrees,
    pending_work: &'a PendingWork,
}

/// Composition-root inputs for the live mux bundle.
#[derive(Clone, Copy)]
pub struct MuxBorrowInit<'a> {
    pub mux: &'a MuxState,
    pub process: &'a ProcessState,
    pub deadlines: &'a DeadlineState,
    pub globals: &'a ConfigGlobals,
    pub screens: &'a PaneScreenStore,
    pub widths: &'a Rc<WidthTable>,
    pub deferred_frees: &'a DeferredFrees,
    pub pending_work: &'a PendingWork,
}

impl<'a> MuxBorrow<'a> {
    /// Assembles live mux inputs without borrowing stores or sampling policy.
    pub fn new(init: MuxBorrowInit<'a>) -> Self {
        Self {
            mux: init.mux,
            process: init.process,
            deadlines: init.deadlines,
            globals: init.globals,
            screens: init.screens,
            widths: init.widths,
            deferred_frees: init.deferred_frees,
            pending_work: init.pending_work,
        }
    }

    /// Returns the live model state.
    pub fn mux(self) -> &'a MuxState {
        self.mux
    }

    /// Returns the live process state.
    pub fn process(self) -> &'a ProcessState {
        self.process
    }

    /// Returns the shared deadline state.
    pub fn deadlines(self) -> &'a DeadlineState {
        self.deadlines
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

    /// Returns the deferred reclamation queue.
    pub fn deferred_frees(self) -> &'a DeferredFrees {
        self.deferred_frees
    }

    /// Returns the shared work notification and shutdown state.
    pub fn pending_work(self) -> &'a PendingWork {
        self.pending_work
    }

    /// Queues reclamation at the next safe point and wakes the role through the shared runtime segment.
    pub fn defer_free(&self, deferred: DeferredFree) {
        self.deferred_frees
            .push(deferred, self.pending_work);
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

    /// Reads a matching process companion; debug builds reject nested access to this store.
    /// The closure must finish before callbacks, notifications or format expansion.
    pub fn with_pane_process<R>(&self, key: PaneKey, f: impl FnOnce(&PaneProcessRecord) -> R) -> Option<R> {
        self.process
            .assert_pane_process_unborrowed();
        let processes = self
            .process
            .pane_process()
            .borrow();
        Some(f(processes.get(key)?))
    }

    /// Mutates a matching process companion before callbacks or removed-owner destruction.
    pub fn with_pane_process_mut<R>(
        &self,
        key: PaneKey,
        f: impl FnOnce(&mut PaneProcessRecord) -> R,
    ) -> Option<R> {
        self.process
            .assert_pane_process_unborrowed();
        let mut processes = self
            .process
            .pane_process()
            .borrow_mut();
        Some(f(processes.get_mut(key)?))
    }

    /// Borrows models then process companions, releasing companions first; no callbacks or same-store reentry.
    pub fn with_registry_and_pane_process<R>(
        &self,
        f: impl FnOnce(&ModelRegistry, &PaneProcessRegistry) -> R,
    ) -> R {
        self.mux
            .assert_registry_unborrowed();
        self.process
            .assert_pane_process_unborrowed();
        let models = self
            .mux
            .registry()
            .borrow();
        let processes = self
            .process
            .pane_process()
            .borrow();
        let result = f(&models, &processes);
        drop(processes);
        drop(models);
        result
    }

    /// Borrows models then process companions exclusively; owner destruction must follow both releases.
    pub fn with_registry_and_pane_process_mut<R>(
        &self,
        f: impl FnOnce(&mut ModelRegistry, &mut PaneProcessRegistry) -> R,
    ) -> R {
        self.mux
            .assert_registry_unborrowed();
        self.process
            .assert_pane_process_unborrowed();
        let mut models = self
            .mux
            .registry()
            .borrow_mut();
        let mut processes = self
            .process
            .pane_process()
            .borrow_mut();
        let result = f(&mut models, &mut processes);
        drop(processes);
        drop(models);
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
        f: impl FnOnce(&mut ModelRegistry, &mut PaneProcessRegistry, &mut CompanionSlots<PaneKey, PaneScreens>) -> R,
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
    use super::*;
    use crate::app::core::test_support::test_core;
    use crate::config::options::{OptionDef, OptionOwner};
    use crate::kernel::slots::GenerationalKey;
    use crate::mux::options::OptionViews;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    #[test]
    fn copying_inputs_does_not_borrow_or_snapshot_options() {
        let core = test_core();
        let input = core.mux_borrow();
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
            let _copy_while_borrowed = core.mux_borrow();
        });
    }

    #[test]
    fn root_and_bundle_share_nested_access_rejection() {
        let core = test_core();
        let input = core.mux_borrow();
        let key = PaneKey::from_parts(1, 1).unwrap();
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
        let core = test_core();
        let input = core.mux_borrow();
        let key = PaneKey::from_parts(1, 1).unwrap();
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
