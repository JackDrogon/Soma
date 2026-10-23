/*****************************************************************************
 * Copyright (c) 2007 Nicholas Marriott <nicm@users.sourceforge.net>
 *
 * Permission to use, copy, modify, and distribute this software for any
 * purpose with or without fee is hereby granted, provided that the above
 * copyright notice and this permission notice appear in all copies.
 *
 * THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
 * WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
 * MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
 * ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
 * WHATSOEVER RESULTING FROM LOSS OF MIND, USE, DATA OR PROFITS, WHETHER IN
 * AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
 * OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
 ****************************************************************************/

use std::io;
use std::os::fd::BorrowedFd;
use std::rc::Weak;

use rustix::io::write;
use rustix::termios::{OptionalActions, Termios, Winsize};
use tokio::time::{Duration, sleep};

use super::terminal_modes::{set_nonblocking, terminal_size};
use crate::platform::apply_termios;
use crate::runtime::QuiescingLease;
use crate::runtime::flow::{IoTaskExit, ResourceEpoch, ResourceFlowProducer, TerminalCause};
use crate::tty::terminfo::tparm::{Param, Variables, expand};
use crate::tty::tty_state::TtyState;

const TTY_RAW_ATTEMPTS: usize = 5;
const TTY_RAW_RETRY_DELAY: Duration = Duration::from_micros(100);

/// Owned saved termios, optional scroll-region format and ordered terminal-reset control bytes.
/// Prepared before quiescence so restoration does not need the client that requested suspend/close.
pub struct RestorePlan {
    saved_termios: Termios,
    csr_format: Option<Vec<u8>>,
    controls: Vec<Vec<u8>>,
}

impl RestorePlan {
    /// Owns the saved terminal modes and the ordered control sequences needed during restoration.
    pub(crate) fn new(saved_termios: Termios, csr_format: Option<Vec<u8>>, controls: Vec<Vec<u8>>) -> Self {
        Self {
            saved_termios,
            csr_format,
            controls,
        }
    }

    /// The optional scrolling-region format expanded against the terminal's current size.
    pub(crate) fn csr_format(&self) -> Option<&[u8]> {
        self.csr_format
            .as_deref()
    }

    /// The restore sequences in the fixed tmux order.
    pub(crate) fn controls(&self) -> &[Vec<u8>] {
        &self.controls
    }
}

/// Terminal restoration task owning a quiescing-resource lease and its saved restore plan.
/// Holds only weak variable data and fallback parameter variables, allowing restoration after
/// role teardown; it starts after the active transport retires and precedes the final resource barrier.
pub struct TtyRestore {
    live_variables: Weak<Variables>,
    variables: Variables,
    source: ResourceEpoch,
    resource: QuiescingLease,
    plan: RestorePlan,
    producer: ResourceFlowProducer,
}

impl TtyRestore {
    /// Takes the restore lease/plan and snapshots parameter variables without keeping the role alive.
    /// The epoch and producer must belong to the quiescing resource being restored.
    pub fn new(
        tty: &TtyState,
        source: ResourceEpoch,
        resource: QuiescingLease,
        plan: RestorePlan,
        producer: ResourceFlowProducer,
    ) -> Self {
        Self {
            live_variables: tty.weak_tparm_variables(),
            // Restoration can outlive the role. After shutdown no other tty can read its writes.
            variables: Variables::new(
                tty.tparm_variables()
                    .get(),
            ),
            source,
            resource,
            plan,
            producer,
        }
    }

    /// Attempts best-effort terminal restoration, then returns a drained fence for task retirement.
    /// Restoration failures follow tmux's silent early-return policy, not an error-valued task exit.
    pub async fn run(self) -> IoTaskExit {
        self.restore(terminal_size, |fd, termios| apply_termios(fd, OptionalActions::Now, termios))
            .await;
        let fence = self
            .producer
            .write_fence(TerminalCause::Drained);
        IoTaskExit::new(self.source, fence)
    }

    /// Reads live size and restores termios before expanding CSR and writing ordered reset controls.
    /// Derived from `tty_stop()`; size/termios failure stops restoration immediately. Control writes
    /// are bounded best-effort, then nonblocking mode is disabled. Uses live role variables when
    /// available, otherwise the task's snapshot; the lease remains owned throughout.
    async fn restore(
        &self,
        get_size: impl FnOnce(BorrowedFd<'_>) -> Option<Winsize>,
        set_termios: impl FnOnce(BorrowedFd<'_>, &Termios) -> io::Result<()>,
    ) {
        let fd = self
            .resource
            .as_fd();
        // These two early returns deliberately preserve the fixed tmux order.
        let Some(winsize) = get_size(fd) else {
            return;
        };
        if set_termios(
            fd,
            &self
                .plan
                .saved_termios,
        )
        .is_err()
        {
            return;
        }

        let expanded = self
            .plan
            .csr_format()
            .and_then(|format| {
                let live = self
                    .live_variables
                    .upgrade();
                let variables = live
                    .as_deref()
                    .unwrap_or(&self.variables);
                expand(variables, format, &[Param::Number(0), Param::Number(i32::from(winsize.ws_row) - 1)])
            });
        if let Some(expanded) = expanded {
            write_restore(fd, &expanded).await;
        }
        for control in self
            .plan
            .controls()
        {
            write_restore(fd, control).await;
        }
        let _ = set_nonblocking(fd, false);
    }
}

/// Writes a restore sequence with at most five partial-write attempts and 100 us waits on WouldBlock.
/// Derived from `tty_raw()`; zero progress, other errors or attempt exhaustion silently abandon the tail.
async fn write_restore(fd: BorrowedFd<'_>, mut bytes: &[u8]) {
    for _ in 0..TTY_RAW_ATTEMPTS {
        if bytes.is_empty() {
            break;
        }
        match write(fd, bytes).map_err(io::Error::from) {
            Ok(0) => break,
            Ok(written) => bytes = &bytes[written..],
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => sleep(TTY_RAW_RETRY_DELAY).await,
            Err(_) => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::fd::{AsFd, AsRawFd, OwnedFd};

    use crate::platform::pty::open_pty;
    use rustix::fs::{OFlags, fcntl_getfl};
    use rustix::io::{Errno, read};
    use rustix::termios::{LocalModes, SpecialCodeIndex, tcgetattr, tcsetattr};

    use tokio::task::{JoinSet, LocalSet};
    use tokio::time::timeout;

    use super::{OptionalActions, RestorePlan, TtyRestore, apply_termios, io, set_nonblocking, terminal_size};
    use crate::app::core::CoreState;
    use crate::runtime::flow::{ResourceFlowProducer, data_entry};
    use crate::runtime::test_support;
    use crate::runtime::{
        IoResources, IoTaskKind, ObservedTaskExit, QuiesceIntent, QuiesceOutcome, ResourceLifecycle,
        TaskFailure, TaskMetadata, UnregisteredResource, build_current_thread,
    };

    #[test]
    fn active_tty_panic_retains_root_for_tracked_restore() {
        let runtime = build_current_thread().expect("failed to build test runtime");
        let local = LocalSet::new();
        runtime.block_on(local.run_until(async {
            let (master, slave) = open_pty(None, None)
                .expect("failed to create TTY panic PTY")
                .into_parts();
            set_nonblocking(slave.as_fd(), true).expect("failed to make TTY panic PTY nonblocking");
            let saved_termios = tcgetattr(slave.as_fd()).expect("failed to read TTY panic termios");
            let mut resources = IoResources::default();
            let resource = resources
                .try_register(UnregisteredResource::fd(slave))
                .expect("failed to register TTY descriptor");
            let source = resources
                .source(resource)
                .unwrap();

            let mut tasks = JoinSet::new();
            let metadata = TaskMetadata::new(source, IoTaskKind::ChunkedWriter);
            test_support::reserve_task(&mut resources, metadata)
                .unwrap_or_else(|_| panic!("failed to reserve active TTY task"));
            let handle = tasks.spawn_local(async move {
                panic!("injected active TTY panic");
            });
            let task = handle.id();
            test_support::track_reserved_task(&mut resources, task, metadata);
            let join_error = match tasks
                .join_next_with_id()
                .await
                .expect("active TTY task vanished")
            {
                Ok(_) => panic!("active TTY panic unexpectedly succeeded"),
                Err(error) => error,
            };
            assert!(join_error.is_panic());
            resources
                .observe_task_failure(task, TaskFailure::Panicked)
                .expect("active TTY panic was not observed");

            assert_eq!(
                resources
                    .lifecycle(resource)
                    .unwrap(),
                ResourceLifecycle::Quiescing(QuiesceIntent::Close),
            );
            let restore_lease = resources
                .try_lease_quiescing(resource)
                .expect("panicked active TTY lost its retained root");
            assert!(
                restore_lease
                    .as_fd()
                    .as_raw_fd()
                    >= 0
            );
            let (data, _receiver) = data_entry();
            let core = crate::app::core::test_support::test_core();
            let restore = TtyRestore::new(
                core.client_borrow()
                    .tty(),
                source,
                restore_lease,
                RestorePlan::new(saved_termios, None, Vec::new()),
                ResourceFlowProducer::new(source, data),
            );
            let metadata = TaskMetadata::new(source, IoTaskKind::QuiesceTask);
            test_support::reserve_task(&mut resources, metadata)
                .unwrap_or_else(|_| panic!("failed to reserve restoration after active panic"));
            let restore_handle = tasks.spawn_local(restore.run());
            let restore_task = restore_handle.id();
            test_support::track_reserved_task(&mut resources, restore_task, metadata);
            let (_, exit) = tasks
                .join_next_with_id()
                .await
                .expect("restore task vanished")
                .expect("restore task failed after active panic");
            assert!(matches!(resources.observe_task_exit(restore_task, exit), Ok(ObservedTaskExit::Current)));
            assert!(matches!(resources.finish_quiesce(resource), Ok(QuiesceOutcome::Closed)));
            drop(master);
        }));
    }

    fn restore_fixture(core: &CoreState) -> (TtyRestore, OwnedFd) {
        let (master, slave) = open_pty(None, None)
            .expect("failed to open restore PTY")
            .into_parts();
        set_nonblocking(master.as_fd(), true).expect("failed to make PTY master nonblocking");
        set_nonblocking(slave.as_fd(), true).expect("failed to make PTY slave nonblocking");
        let saved_termios = tcgetattr(slave.as_fd()).expect("failed to read PTY termios");

        let mut resources = IoResources::default();
        let resource = resources
            .try_register(UnregisteredResource::fd(slave))
            .expect("failed to register restore PTY");
        let source = resources
            .source(resource)
            .expect("restore PTY has no epoch");
        resources
            .begin_quiesce(resource, QuiesceIntent::Suspend)
            .expect("failed to quiesce restore PTY");
        let lease = resources
            .try_lease_quiescing(resource)
            .expect("failed to lease restore PTY");
        let (data, _receiver) = data_entry();
        let restore = TtyRestore::new(
            core.client_borrow()
                .tty(),
            source,
            lease,
            RestorePlan::new(saved_termios, None, vec![b"restore-control".to_vec()]),
            ResourceFlowProducer::new(source, data),
        );
        (restore, master)
    }

    fn assert_early_return_left_output_and_blocking_untouched(restore: &TtyRestore, master: &OwnedFd) {
        let flags = fcntl_getfl(
            restore
                .resource
                .as_fd(),
        )
        .expect("failed to inspect restored descriptor flags");
        assert!(flags.contains(OFlags::NONBLOCK), "early return reached blocking restore");
        let mut bytes = [0; 32];
        assert_eq!(read(master.as_fd(), &mut bytes), Err(Errno::AGAIN), "early return wrote restore controls",);
    }

    mod restore_variables {
        use super::*;
        use crate::app::core::test_support::test_core;
        use crate::tty::TtyCode;
        use crate::tty::term::TermCaps;

        /// A restore plan whose CSR reads and writes uppercase variables through real capability expansion.
        fn variable_restore(core: &CoreState) -> (TtyRestore, OwnedFd) {
            let (mut restore, master) = restore_fixture(core);
            restore.plan = RestorePlan::new(
                restore
                    .plan
                    .saved_termios
                    .clone(),
                Some(b"%gA%d,%p1%d,%p2%d%{123}%PA".to_vec()),
                Vec::new(),
            );
            (restore, master)
        }

        /// Collects the short CSR write from a nonblocking PTY without assuming a single read.
        async fn assert_restored_bytes(restore: &TtyRestore, master: &OwnedFd, expected: &[u8]) {
            restore
                .restore(terminal_size, |fd, termios| apply_termios(fd, OptionalActions::Now, termios))
                .await;
            let output = timeout(std::time::Duration::from_secs(2), async {
                let mut output = Vec::new();
                while output.len() < expected.len() {
                    let mut bytes = [0; 64];
                    match read(master.as_fd(), &mut bytes) {
                        Ok(length) => output.extend_from_slice(&bytes[..length]),
                        Err(Errno::AGAIN) => tokio::task::yield_now().await,
                        Err(error) => panic!("restore output: {error}"),
                    }
                }
                output
            })
            .await
            .expect("restore output deadline");
            assert_eq!(output, expected, "restore variable expansion changed");
        }

        /// Given a pending restore, when another tty updates a variable, then CSR sees it and shares its writes.
        #[tokio::test(flavor = "current_thread")]
        async fn restore_shares_live_role_variables() {
            // Given
            let core = test_core();
            let (restore, master) = variable_restore(&core);
            let mut term = TermCaps::new(b"live", None);
            term.apply(b"setaf=%p1%PA:setab=%p1%Pa%gA%d", true);
            // When
            assert!(
                term.string_i(
                    core.client_borrow()
                        .tty()
                        .tparm_variables(),
                    TtyCode::TTYC_SETAF,
                    91
                )
                .is_empty()
            );
            assert_restored_bytes(&restore, &master, b"91,0,-1").await;
            // Then
            assert_eq!(
                term.string_i(
                    core.client_borrow()
                        .tty()
                        .tparm_variables(),
                    TtyCode::TTYC_SETAB,
                    0
                ),
                b"123",
                "CSR did not commit its uppercase write"
            );
        }

        /// Given a restore created before shutdown, when the role disappears, then CSR retains its saved variables.
        #[tokio::test(flavor = "current_thread")]
        async fn restore_keeps_variables_after_role_shutdown() {
            // Given
            let core = test_core();
            let mut term = TermCaps::new(b"shutdown", None);
            term.apply(b"setaf=%p1%PA", true);
            assert!(
                term.string_i(
                    core.client_borrow()
                        .tty()
                        .tparm_variables(),
                    TtyCode::TTYC_SETAF,
                    41
                )
                .is_empty()
            );
            let (restore, master) = variable_restore(&core);
            // When
            drop(core);
            // Then
            assert_restored_bytes(&restore, &master, b"41,0,-1").await;
        }
    }

    /// Given a restore plan, when applied to a PTY, then CSR precedes byte-exact controls and blocking is restored.
    #[tokio::test(flavor = "current_thread")]
    async fn successful_restore_keeps_control_order_bytes_and_saved_termios() {
        // Given
        let core = crate::app::core::test_support::test_core();
        let (mut restore, master) = restore_fixture(&core);
        let saved_termios = restore
            .plan
            .saved_termios
            .clone();
        restore
            .plan
            .csr_format = Some(b"csr(%p1%d,%p2%d)".to_vec());
        restore
            .plan
            .controls = vec![b"first\0".to_vec(), b"second\xff".to_vec()];
        // When
        restore
            .restore(terminal_size, |fd, termios| apply_termios(fd, OptionalActions::Now, termios))
            .await;
        // Then
        // Each control is its own write to the slave, and the PTY may hand them to the
        // nonblocking master in pieces; collect until the expected bytes or a deadline.
        let expected = b"csr(0,-1)first\0second\xff";
        let mut output = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while output.len() < expected.len() && std::time::Instant::now() < deadline {
            let mut bytes = [0; 64];
            match read(master.as_fd(), &mut bytes) {
                Ok(length) => output.extend_from_slice(&bytes[..length]),
                Err(Errno::AGAIN) => std::thread::sleep(std::time::Duration::from_millis(1)),
                Err(error) => panic!("restore output: {error}"),
            }
        }
        assert_eq!(output, expected);
        assert_eq!(
            format!(
                "{:?}",
                tcgetattr(
                    restore
                        .resource
                        .as_fd()
                )
                .expect("restored termios")
            ),
            format!("{saved_termios:?}")
        );
        let flags = fcntl_getfl(
            restore
                .resource
                .as_fd(),
        )
        .expect("restored flags");
        assert!(!flags.contains(OFlags::NONBLOCK));
    }

    /// Given saved settings and a changed live terminal, when restored, then modes and control codes revert exactly.
    #[tokio::test(flavor = "current_thread")]
    async fn saved_settings_replace_changed_modes_and_control_codes() {
        // Given
        let core = crate::app::core::test_support::test_core();
        let (restore, _master) = restore_fixture(&core);
        let saved = restore
            .plan
            .saved_termios
            .clone();
        let mut changed = saved.clone();
        changed
            .local_modes
            .toggle(LocalModes::ECHO);
        changed.special_codes[SpecialCodeIndex::VERASE] = 0x08;
        tcsetattr(
            restore
                .resource
                .as_fd(),
            OptionalActions::Now,
            &changed,
        )
        .unwrap();
        let altered = tcgetattr(
            restore
                .resource
                .as_fd(),
        )
        .unwrap();
        assert_ne!(format!("{altered:?}"), format!("{saved:?}"), "fixture did not change terminal settings");
        // When
        restore
            .restore(terminal_size, |fd, settings| apply_termios(fd, OptionalActions::Now, settings))
            .await;
        // Then
        let restored = tcgetattr(
            restore
                .resource
                .as_fd(),
        )
        .unwrap();
        assert_eq!(format!("{restored:?}"), format!("{saved:?}"), "saved termios was not restored");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn winsize_failure_returns_before_termios_controls_and_blocking() {
        let core = crate::app::core::test_support::test_core();
        let (restore, master) = restore_fixture(&core);
        restore
            .restore(|_| None, |_, _| panic!("winsize failure must skip tcsetattr"))
            .await;
        assert_early_return_left_output_and_blocking_untouched(&restore, &master);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn tcsetattr_failure_returns_before_controls_and_blocking() {
        let core = crate::app::core::test_support::test_core();
        let (restore, master) = restore_fixture(&core);
        restore
            .restore(terminal_size, |_, _| Err(io::ErrorKind::InvalidInput.into()))
            .await;
        assert_early_return_left_output_and_blocking_untouched(&restore, &master);
    }
}
