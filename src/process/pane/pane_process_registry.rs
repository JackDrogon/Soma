//! Process companions attached to pane identities issued by the model registry.

use super::{PaneIo, PaneProcess};
use crate::kernel::CompanionSlots;
use crate::kernel::model_key::PaneKey;

/// Process companions of panes: O(1) storage that never issues pane keys or retains model pins.
pub type PaneProcessRegistry = CompanionSlots<PaneKey, PaneProcessRecord>;

/// Same-slot process ownership, retired only when the corresponding model storage is reclaimed.
#[derive(Default)]
pub struct PaneProcessRecord {
    // Preserve process/editor-before-endpoints destruction from the former pane field order.
    process: PaneProcess,
    io: PaneIo,
}

impl PaneProcessRecord {
    /// Spawn and shell state retained for this companion generation.
    pub fn process(&self) -> &PaneProcess {
        &self.process
    }

    /// Exclusive process state; model flags must be coordinated by the joint-borrow caller.
    pub fn process_mut(&mut self) -> &mut PaneProcess {
        &mut self.process
    }

    /// Streams and consumer positions belonging to the same pane generation.
    pub fn io(&self) -> &PaneIo {
        &self.io
    }

    /// Exclusive stream state without transferring endpoint ownership.
    pub fn io_mut(&mut self) -> &mut PaneIo {
        &mut self.io
    }
}

#[cfg(test)]
mod tests {
    use super::{PaneProcessRecord, PaneProcessRegistry};
    use crate::kernel::model_key::PaneKey;
    use crate::kernel::queue_item::QueueItemId;
    use crate::kernel::test_support::CompanionError;
    use bstr::{BStr, BString};

    /// Defaults and owned bytes survive registration/take; stale generations cannot read or replace a record.
    #[test]
    fn spawn_identity_moves_with_its_companion_generation() {
        let key = PaneKey::from_parts(1, 1).unwrap();
        let next = PaneKey::from_parts(1, 2).unwrap();
        let mut records = PaneProcessRegistry::default();
        let mut record = PaneProcessRecord::default();
        let process = record.process_mut();
        assert!(
            process
                .argv()
                .is_empty()
        );
        assert_eq!(process.shell(), None);
        assert_eq!(process.cwd(), None);
        assert_eq!(process.pid(), 0);
        assert_eq!(process.tty(), BStr::new(b""));
        let argv = vec![BString::from(b"cmd-\xff\0suffix")];
        let storage = argv.as_ptr();
        process.set_argv(argv);
        process.set_shell(BString::from(b"/shell-\xfe"));
        process.set_cwd(BString::from(b"/cwd-\xff"));
        process.set_pid(-1);
        process.set_tty(BString::from(b"/dev/pts/\xfe"));
        let wait = QueueItemId::from_raw(std::num::NonZeroU64::new(7).unwrap());
        let pipe_pid = nix::unistd::Pid::from_raw(43);
        process.record_exit_status(9 << 8);
        process.mark_dead(123);
        process.set_wait_item(Some(wait));
        process.set_pipe_pid(Some(pipe_pid));
        process.mark_prompt(124);
        process.start_command(125);
        process.finish_command(126, 42);
        records
            .register(key, record)
            .unwrap();
        assert!(
            records
                .get(next)
                .is_none()
        );
        assert!(
            records
                .get_mut(next)
                .is_none()
        );
        assert!(
            records
                .take(next)
                .is_none()
        );
        assert_eq!(records.register(next, PaneProcessRecord::default()), Err(CompanionError::StaleOccupant));
        records
            .get_mut(key)
            .unwrap()
            .process_mut()
            .set_pid(42);
        let retired = records
            .take(key)
            .unwrap();
        let process = retired.process();
        assert_eq!(
            process
                .argv()
                .as_ptr(),
            storage
        );
        assert_eq!(process.argv(), [BString::from(b"cmd-\xff\0suffix")]);
        assert_eq!(process.shell(), Some(BStr::new(b"/shell-\xfe")));
        assert_eq!(process.cwd(), Some(BStr::new(b"/cwd-\xff")));
        assert_eq!(process.pid(), 42);
        assert_eq!(process.tty(), BStr::new(b"/dev/pts/\xfe"));
        assert_eq!(process.exit_status(), 9 << 8);
        assert_eq!(process.dead_time(), Some(123));
        assert_eq!(process.wait_item(), Some(wait));
        assert_eq!(process.pipe_pid(), Some(pipe_pid));
        assert_eq!(process.last_prompt_time(), 124);
        assert_eq!(process.command_start_time(), 125);
        assert_eq!(process.command_end_time(), 126);
        assert_eq!(process.command_status(), Some(42));
        records
            .register(next, PaneProcessRecord::default())
            .unwrap();
        assert!(
            records
                .get(key)
                .is_none()
        );
        assert_eq!(
            records
                .get(next)
                .unwrap()
                .process()
                .pid(),
            0
        );
    }
}
