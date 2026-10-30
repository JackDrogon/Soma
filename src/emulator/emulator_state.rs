use std::cell::{Cell, RefCell};

use crate::deadline::{DeadlineOwner, DeadlineState, InputDeadlineOwner};
use crate::emulator::emulator_settings::EmulatorSettings;
use crate::emulator::input::{InputContexts, InputParser};
use crate::kernel::input_limit::INPUT_BUF_DEFAULT_SIZE;
use crate::runtime::DeadlineDispatchOrder;

/// Role-owned parsers, their buffer-size policy, stable identities and unwind-safe dispatch leases.
pub struct EmulatorState {
    input_contexts: RefCell<InputContexts>,
    next_input_owner: Cell<u64>,
    input_buffer_size: Cell<usize>,
    settings: Cell<EmulatorSettings>,
}

/// Returns a dispatched parser even when its callback unwinds.
struct InputParserLease<'a> {
    state: &'a EmulatorState,
    owner: InputDeadlineOwner,
    parser: Option<Box<InputParser>>,
}

impl EmulatorState {
    /// The next parser identity, including registrations that have already been released.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn next_input_owner(&self) -> u64 {
        self.next_input_owner
            .get()
    }

    /// Starts an empty role-local parser registry with the default byte limit and owner numbering at one.
    pub fn new(settings: EmulatorSettings) -> Self {
        Self {
            input_contexts: RefCell::new(InputContexts::default()),
            next_input_owner: Cell::new(1),
            input_buffer_size: Cell::new(INPUT_BUF_DEFAULT_SIZE),
            settings: Cell::new(settings),
        }
    }

    /// Copies the maintained global policies without reading configuration or borrowing a registry.
    pub fn settings(&self) -> EmulatorSettings {
        self.settings
            .get()
    }

    /// Replaces global policies after a committed configuration change, before parsing resumes.
    pub fn set_settings(&self, settings: EmulatorSettings) {
        self.settings
            .set(settings);
    }

    /// Maximum logical allocation in bytes permitted by future parser string-buffer growth.
    pub(crate) fn input_buffer_size(&self) -> usize {
        self.input_buffer_size
            .get()
    }

    /// Updates the growth limit in bytes without resizing existing parser allocations.
    pub(crate) fn set_input_buffer_size(&self, buffer_size: usize) {
        self.input_buffer_size
            .set(buffer_size);
    }

    /// Registers one live parser and allocates its stable deadline identity and ranks.
    /// The owner sequence starts at 1 and cannot run out within a process lifetime.
    pub(crate) fn register_input_context(
        &self,
        context: Box<InputParser>,
        deadlines: &DeadlineState,
    ) -> (InputDeadlineOwner, [DeadlineDispatchOrder; 2]) {
        let value = self
            .next_input_owner
            .get();
        let owner = InputDeadlineOwner::new(value).expect("input owners start at 1");
        let orders = [deadlines.new_deadline_order(), deadlines.new_deadline_order()];
        self.input_contexts
            .borrow_mut()
            .register(owner, context);
        self.next_input_owner
            .set(value + 1);
        (owner, orders)
    }

    /// Moves one live parser into dispatch without retaining the input registry borrow.
    /// Returns `None` for an unregistered owner. The lease restores the parser even on unwind;
    /// dispatch must not remove or recursively borrow that same parser.
    pub fn with_input_parser<R>(
        &self,
        owner: InputDeadlineOwner,
        access: impl FnOnce(&mut InputParser) -> R,
    ) -> Option<R> {
        let parser = self
            .input_contexts
            .borrow_mut()
            .take(owner)?;
        let mut lease = InputParserLease {
            state: self,
            owner,
            parser: Some(parser),
        };
        Some(access(
            lease
                .parser
                .as_deref_mut()
                .unwrap(),
        ))
    }

    /// Disarms and transfers a live registration to its lease's explicit release operation.
    /// The registry borrow ends before the caller unlinks client requests or stops synchronized output.
    ///
    /// # Panics
    /// Panics if the registration is missing or being dispatched; dispatch retains and restores its parser.
    pub(crate) fn take_input_context(
        &self,
        owner: InputDeadlineOwner,
        deadlines: &DeadlineState,
    ) -> Box<InputParser> {
        // Step 1: disarm before removing the registration, including when dispatch rejects removal.
        deadlines
            .records()
            .borrow_mut()
            .remove_owner(DeadlineOwner::Input(owner));
        // Step 2: transfer ownership without running cross-store teardown under the registry borrow.
        self.input_contexts
            .borrow_mut()
            .remove(owner)
            .expect("released input parser is registered")
    }
}

impl Drop for InputParserLease<'_> {
    /// Restores the dispatched parser after releasing the callback's mutable parser reference.
    fn drop(&mut self) {
        self.state
            .input_contexts
            .borrow_mut()
            .restore(
                self.owner,
                self.parser
                    .take()
                    .unwrap(),
            );
    }
}
