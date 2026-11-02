use std::cell::RefCell;

use soma_id::model_key::PaneKey;
use soma_slots::companion_slots::CompanionSlots;

use super::pane_process::PaneProcess;

/// Process companions of panes: O(1) storage that never issues pane keys or retains model pins.
pub type PaneProcesses = CompanionSlots<PaneKey, PaneProcess>;

/// The role's pane process records behind a cell, borrowed only for one short operation at a time.
#[derive(Default)]
pub struct PaneProcessState {
    processes: RefCell<PaneProcesses>,
}

impl PaneProcessState {
    /// Creates an empty record table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Lends the cell without a guard so callers choose shared or exclusive access.
    pub fn processes(&self) -> &RefCell<PaneProcesses> {
        &self.processes
    }

    /// Debug builds reject nested access, so a hidden lookup cannot later become a conflicting mutation.
    pub fn assert_unborrowed(&self) {
        debug_assert!(
            self.processes
                .try_borrow_mut()
                .is_ok(),
            "nested pane process access"
        );
    }
}

#[cfg(test)]
mod tests {
    use bstr::{BStr, BString};
    use soma_id::model_key::PaneKey;
    use soma_slots::companion_slots::CompanionError;
    use soma_slots::slot_map::SlotMap;

    use super::PaneProcesses;
    use crate::pane_process::PaneProcess;

    /// Owned bytes survive registration/take; stale generations cannot read or replace a record.
    #[test]
    fn spawn_identity_moves_with_its_companion_generation() {
        let mut panes = SlotMap::<PaneKey, ()>::new();
        let key = panes.insert(());
        panes.remove(key);
        let next = panes.insert(());
        let mut records = PaneProcesses::default();
        let mut process = PaneProcess::default();
        let argv = vec![BString::from(b"cmd-\xff\0suffix")];
        let storage = argv.as_ptr();
        process.set_argv(argv);
        process.set_tty(BString::from(b"/dev/pts/\xfe"));
        process.record_exit_status(9 << 8);
        records
            .register(key, process)
            .expect("fresh key registers");
        assert!(
            records
                .get(next)
                .is_none()
        );
        assert!(
            records
                .take(next)
                .is_none()
        );
        assert_eq!(records.register(next, PaneProcess::default()), Err(CompanionError::StaleOccupant));
        records
            .get_mut(key)
            .expect("registered key")
            .set_pid(Some(42));
        let retired = records
            .take(key)
            .expect("registered key");
        assert_eq!(
            retired
                .argv()
                .as_ptr(),
            storage
        );
        assert_eq!(retired.pid(), Some(42));
        assert_eq!(retired.tty(), BStr::new(b"/dev/pts/\xfe"));
        assert_eq!(retired.exit_status(), 9 << 8);
        records
            .register(next, PaneProcess::default())
            .expect("slot is free after take");
        assert!(
            records
                .get(key)
                .is_none()
        );
    }
}
