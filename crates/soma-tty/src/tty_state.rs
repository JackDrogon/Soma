use std::cell::{Cell, RefCell};
use std::fs::File;
use std::rc::{Rc, Weak};

use soma_terminfo::tparm::Variables;

use crate::term::TermRegistration;
use crate::term_id::TermId;
use crate::tty_timer::TtyTimerTable;

/// Role-owned terminal diagnostics, debug log and shared parameter variables.
/// Terminal IDs name list entries; they do not own terminal descriptors.
pub struct TtyState {
    terms: RefCell<Vec<TermId>>,
    next_term: Cell<u64>,
    // Keep the diagnostic list before the log, and both before parameter variables on drop.
    tty_log: RefCell<Option<File>>,
    tparm_variables: Rc<Variables>,
    timers: TtyTimerTable,
}

impl TtyState {
    /// Creates an empty role-local terminal list, disabled log and independent tparm variable store.
    pub fn new() -> Self {
        Self {
            terms: RefCell::new(Vec::new()),
            next_term: Cell::new(0),
            tty_log: RefCell::new(None),
            tparm_variables: Rc::new(Variables::default()),
            timers: TtyTimerTable::default(),
        }
    }

    /// The role's terminal timer records.
    pub fn timers(&self) -> &TtyTimerTable {
        &self.timers
    }

    /// Appends a diagnostic ID and transfers its unique release credential to the terminal owner.
    pub(crate) fn register_term(&self) -> TermRegistration {
        let next = &self.next_term;
        let term = TermId::from_raw(next.get());
        next.set(term.get() + 1);
        self.terms
            .borrow_mut()
            .push(term);
        TermRegistration::new(term)
    }

    /// Consumes the registration and removes only its entry, preserving surviving registrations' order.
    pub(crate) fn release_term(&self, registration: TermRegistration) {
        let term = registration.into_inner();
        self.terms
            .borrow_mut()
            .retain(|registered| *registered != term);
    }

    /// Snapshots diagnostic entries in the order used by `show-messages -T`.
    pub fn terms_newest_first(&self) -> Vec<TermId> {
        self.terms
            .borrow()
            .iter()
            .rev()
            .copied()
            .collect()
    }

    /// Replaces the owned log file at the caller's existing transfer point.
    pub(crate) fn set_tty_log(&self, log: Option<File>) {
        *self
            .tty_log
            .borrow_mut() = log;
    }

    /// Lends the cell without borrowing it: blocked output must not touch the log.
    pub(crate) fn tty_log(&self) -> &RefCell<Option<File>> {
        &self.tty_log
    }

    /// Borrows this role's shared capability variables, also retained by terminal restore plans.
    pub fn tparm_variables(&self) -> &Variables {
        &self.tparm_variables
    }

    /// Lends live restore data without extending the role-owned variable store's lifetime.
    pub(crate) fn weak_tparm_variables(&self) -> Weak<Variables> {
        Rc::downgrade(&self.tparm_variables)
    }
}

impl Default for TtyState {
    fn default() -> Self {
        Self::new()
    }
}

/// Test hooks other crates' tests use; nothing here is widened for them.
#[cfg(test)]
pub mod test_hooks {
    use std::cell::RefCell;
    use std::fs::File;

    use super::TtyState;

    /// `TtyState::set_tty_log`: replaces the owned debug log.
    pub fn set_tty_log(state: &TtyState, log: Option<File>) {
        state.set_tty_log(log);
    }

    /// `TtyState::tty_log`: the debug log cell, lent without borrowing it.
    pub fn tty_log(state: &TtyState) -> &RefCell<Option<File>> {
        state.tty_log()
    }
}
