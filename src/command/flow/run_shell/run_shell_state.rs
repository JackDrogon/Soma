use crate::client::ClientView;
use crate::command::CommandBorrow;
use crate::command::args::release_prepared;
use crate::command::target::FindState;
use crate::kernel::model_key::{ClientKey, ClientPin, RunShellKey};
use crate::kernel::pane_id::PaneId;
use crate::kernel::queue_item::QueueItemId;
use crate::mux::session::Sessions;
use crate::process::job::JobFlags;
use crate::queue::PreparedCommand;
use crate::runtime::DeadlineOwner;
use crate::runtime::deadline_state::DeadlineState;
use bstr::BString;

/// Registry-owned delayed `run-shell` request, corresponding to `cmd_run_shell_data` in `cmd-run-shell.c`.
/// Owns shell text or prepared commands and retains client/session pins until explicit removal cancels
/// its deadline and releases those pins; an optional queue item distinguishes foreground waiting.
pub struct RunShellState {
    client: Option<ClientPin>,
    command: Option<BString>,
    prepared: Option<Box<PreparedCommand>>,
    cwd: BString,
    item: Option<QueueItemId>,
    target: FindState,
    pane: Option<PaneId>,
    flags: JobFlags,
}

/// Caller-supplied values retained by a delayed shell request.
pub struct RunShellInit {
    pub client: Option<ClientPin>,
    pub command: Option<BString>,
    pub prepared: Option<Box<PreparedCommand>>,
    pub cwd: BString,
    pub item: Option<QueueItemId>,
    pub target: FindState,
    pub pane: Option<PaneId>,
    pub flags: JobFlags,
}

impl RunShellState {
    /// Retains a delayed request's command, target and client ownership until removal.
    pub(crate) fn new(init: RunShellInit) -> Self {
        Self {
            client: init.client,
            command: init.command,
            prepared: init.prepared,
            cwd: init.cwd,
            item: init.item,
            target: init.target,
            pane: init.pane,
            flags: init.flags,
        }
    }

    /// Borrows the shell text retained until the request is removed.
    pub(crate) fn command(&self) -> &Option<BString> {
        &self.command
    }

    /// Takes prepared commands before parsing can re-enter the request store.
    pub(crate) fn take_prepared(&mut self) -> Option<Box<PreparedCommand>> {
        self.prepared
            .take()
    }

    /// Borrows the working directory captured when the request was admitted.
    pub(crate) fn cwd(&self) -> &BString {
        &self.cwd
    }

    /// Returns the foreground queue item waiting for this request, if any.
    pub(crate) fn item(&self) -> Option<QueueItemId> {
        self.item
    }

    /// Copies the target selected before the delayed request starts.
    pub(crate) fn target(&self) -> FindState {
        self.target
    }

    /// Returns the explicitly selected output pane, if any.
    pub(crate) fn pane(&self) -> Option<PaneId> {
        self.pane
    }

    /// Copies the job policy captured when the request was admitted.
    pub(crate) fn flags(&self) -> JobFlags {
        self.flags
    }

    /// Reads the retained client identity without transferring its pin to the caller.
    pub(super) fn client(&self) -> Option<ClientKey> {
        self.client
            .as_ref()
            .map(ClientPin::client)
    }

    /// Removes the registered owner, cancelling its deadline and releasing retained targets before Drop.
    pub(crate) fn remove(deadlines: &DeadlineState, command: CommandBorrow<'_>, key: RunShellKey) {
        deadlines
            .records()
            .borrow_mut()
            .remove_owner(DeadlineOwner::RunShell(key));
        let (session, client) = command
            .run_shells()
            .with_registry_mut(|run_shells| {
                let state = run_shells
                    .run_shell_mut(key)
                    .expect("run-shell is registered until removal");
                (
                    state
                        .target
                        .session_key(),
                    state
                        .client
                        .take(),
                )
            });
        // Pins may re-enter the registry; release them outside the state borrow, before removing the owner.
        if let Some(session) = session {
            Sessions::new(command.mux()).unpin(session, b"cmd_run_shell_free");
        }
        if let Some(client) = client {
            ClientView::new(command.clients(), client.client()).release_pin(client);
        }
        let mut owner = command
            .run_shells()
            .with_registry_mut(|run_shells| run_shells.remove_run_shell(key))
            .expect("run-shell registry entry disappeared before removal");
        if let Some(prepared) = owner
            .prepared
            .take()
        {
            release_prepared(command, prepared);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::{DeadlineKind, DueDeadline, InputDeadlineOwner};
    use std::time::Duration;
    use tokio::time::Instant;

    mod registration {
        use super::*;

        fn delayed_shell() -> Box<RunShellState> {
            Box::new(RunShellState {
                client: None,
                command: Some(BString::from(b"printf '\\377'")),
                prepared: None,
                cwd: BString::from(b"/work/\xff"),
                item: None,
                target: FindState::default(),
                pane: None,
                flags: JobFlags::NOWAIT,
            })
        }

        /// Given a delayed shell owner, when freed before starting, then its registration and timer both disappear.
        #[test]
        fn freeing_a_delayed_shell_removes_its_owner_and_deadline() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let core = crate::app::core::test_support::test_core();
            let command = core.command_borrow();
            let mux = core.mux_borrow();
            let state = delayed_shell();
            let key = command
                .run_shells()
                .with_registry_mut(|run_shells| run_shells.insert_run_shell(state));
            let order = mux
                .deadlines()
                .new_deadline_order();
            mux.deadlines()
                .arm(
                    DeadlineOwner::RunShell(key),
                    DeadlineKind::RunShell,
                    order,
                    Instant::now() + Duration::from_secs(1),
                );
            assert!(
                mux.deadlines()
                    .is_armed(DeadlineOwner::RunShell(key), DeadlineKind::RunShell)
            );

            // When
            RunShellState::remove(mux.deadlines(), command, key);

            // Then
            assert!(
                !mux.deadlines()
                    .is_armed(DeadlineOwner::RunShell(key), DeadlineKind::RunShell)
            );
            assert!(
                command
                    .run_shells()
                    .with_registry_mut(|run_shells| {
                        run_shells
                            .run_shell_mut(key)
                            .is_none()
                    })
            );
        }

        /// Removing one shell cancels its reset deadline without changing other legal owner/kind pairs.
        #[test]
        fn removing_a_shell_preserves_other_owners_deadlines() {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let core = crate::app::core::test_support::test_core();
            let command = core.command_borrow();
            let mux = core.mux_borrow();
            let [key, other] = [delayed_shell(), delayed_shell()].map(|state| {
                command
                    .run_shells()
                    .with_registry_mut(|run_shells| run_shells.insert_run_shell(state))
            });
            let owner = DeadlineOwner::RunShell(key);
            let at = Instant::now() + Duration::from_secs(1);
            let order = mux
                .deadlines()
                .new_deadline_order();
            mux.deadlines()
                .arm(owner, DeadlineKind::RunShell, order, at);
            mux.deadlines()
                .arm(owner, DeadlineKind::RunShell, order, at + Duration::from_secs(1));

            let input = DeadlineOwner::Input(InputDeadlineOwner::new(1).unwrap());
            let peers = [
                (DeadlineOwner::RunShell(other), DeadlineKind::RunShell),
                (input, DeadlineKind::InputGround),
                (input, DeadlineKind::InputRequest),
            ];
            let expected = peers.map(|(owner, kind)| DueDeadline {
                owner,
                kind,
                revision: mux
                    .deadlines()
                    .arm(
                        owner,
                        kind,
                        mux.deadlines()
                            .new_deadline_order(),
                        at,
                    ),
            });

            RunShellState::remove(mux.deadlines(), command, key);

            assert!(
                !mux.deadlines()
                    .is_armed(owner, DeadlineKind::RunShell)
            );
            for (owner, kind) in peers {
                assert!(
                    mux.deadlines()
                        .is_armed(owner, kind)
                );
            }
            let cutoff = core.deadline_revision_cutoff();
            assert_eq!(core.pop_due(at - Duration::from_millis(1), cutoff), None);
            for due in expected {
                assert_eq!(core.pop_due(at, cutoff), Some(due));
            }
            assert_eq!(core.pop_due(at + Duration::from_secs(1), cutoff), None);
            RunShellState::remove(mux.deadlines(), command, other);
        }
    }
}
