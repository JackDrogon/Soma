use std::cell::RefCell;

use bstr::BString;
use soma_client::client_view::ClientView;
use soma_deadline::deadline_owner::DeadlineOwner;
use soma_deadline::deadline_state::DeadlineState;
use soma_kernel::model_key::{ClientKey, ClientPin, RunShellKey};
use soma_kernel::pane_id::PaneId;
use soma_kernel::queue_item::QueueItemId;
use soma_mux::session::sessions::Sessions;
use soma_process::job::JobFlags;
use soma_queue::prepared_command::PreparedCommand;
use soma_slots::slot_map::SlotMap;

use crate::args::prepared_command_state::release_prepared;
use crate::command_borrow::CommandBorrow;
use crate::target::find_state::FindState;

/// Role-owned delayed run-shell requests, kept separate from wait and queue state.
pub struct RunShellStore {
    registry: RefCell<SlotMap<RunShellKey, RunShellState>>,
}

impl RunShellStore {
    /// Creates an empty role-local owner registry before delayed requests or job callbacks are admitted.
    pub fn new() -> Self {
        Self {
            registry: RefCell::new(SlotMap::new()),
        }
    }

    /// Runs one short exclusive registry operation; callbacks and removed-owner destruction follow release.
    pub fn with_registry_mut<R>(&self, f: impl FnOnce(&mut SlotMap<RunShellKey, RunShellState>) -> R) -> R {
        f(&mut self
            .registry
            .borrow_mut())
    }
}

impl Default for RunShellStore {
    fn default() -> Self {
        Self::new()
    }
}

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
    /// Retained client released when the delayed request is removed.
    pub client: Option<ClientPin>,
    /// Expanded shell text, absent for `-C` commands or a delay without a command.
    pub command: Option<BString>,
    /// Commands prepared for `run-shell -C`, owned until execution or cancellation.
    pub prepared: Option<Box<PreparedCommand>>,
    /// Working directory captured before the delay begins, preserving raw path bytes.
    pub cwd: BString,
    /// Foreground queue item to resume on completion; background requests have none.
    pub item: Option<QueueItemId>,
    /// Resolved execution target whose session is pinned until request removal.
    pub target: FindState,
    /// Explicit output pane selected with `-t`, if any.
    pub pane: Option<PaneId>,
    /// Job policies captured from the background and stderr options.
    pub flags: JobFlags,
}

impl RunShellState {
    /// Retains a delayed request's command, target and client ownership until removal.
    pub fn new(init: RunShellInit) -> Self {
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
    pub fn command(&self) -> Option<&BString> {
        self.command
            .as_ref()
    }

    /// Takes prepared commands before parsing can re-enter the request store.
    pub fn take_prepared(&mut self) -> Option<Box<PreparedCommand>> {
        self.prepared
            .take()
    }

    /// Borrows the working directory captured when the request was admitted.
    pub fn cwd(&self) -> &BString {
        &self.cwd
    }

    /// Returns the foreground queue item waiting for this request, if any.
    pub fn item(&self) -> Option<QueueItemId> {
        self.item
    }

    /// Copies the target selected before the delayed request starts.
    pub fn target(&self) -> FindState {
        self.target
    }

    /// Returns the explicitly selected output pane, if any.
    pub fn pane(&self) -> Option<PaneId> {
        self.pane
    }

    /// Copies the job policy captured when the request was admitted.
    pub fn flags(&self) -> JobFlags {
        self.flags
    }

    /// Reads the retained client identity without transferring its pin to the caller.
    pub fn client(&self) -> Option<ClientKey> {
        self.client
            .as_ref()
            .map(ClientPin::client)
    }

    /// Removes the registered owner, cancelling its deadline and releasing retained targets before Drop.
    pub fn remove(deadlines: &DeadlineState, command: CommandBorrow<'_>, key: RunShellKey) {
        deadlines
            .records()
            .borrow_mut()
            .remove_owner(DeadlineOwner::RunShell(key));
        let (session, client) = command
            .run_shells()
            .with_registry_mut(|run_shells| {
                let state = run_shells
                    .get_mut(key)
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
            .with_registry_mut(|run_shells| run_shells.remove(key))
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
    use std::time::Duration;

    use soma_deadline::deadline_kind::DeadlineKind;
    use soma_deadline::deadline_owner::InputDeadlineOwner;
    use soma_deadline::deadline_state::DueDeadline;
    use tokio::time::Instant;

    use super::*;

    mod registration {
        use super::*;

        fn delayed_shell() -> RunShellState {
            RunShellState {
                client: None,
                command: Some(BString::from(b"printf '\\377'")),
                prepared: None,
                cwd: BString::from(b"/work/\xff"),
                item: None,
                target: FindState::default(),
                pane: None,
                flags: JobFlags::NOWAIT,
            }
        }

        /// Given a delayed shell owner, when freed before starting, then its registration and timer both disappear.
        #[test]
        fn freeing_a_delayed_shell_removes_its_owner_and_deadline() {
            use tokio::runtime;

            use crate::test_fixtures;
            // Given
            let runtime = runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let core = test_fixtures::test_core();
            let command = core.command_borrow();
            let mux = core.mux_borrow();
            let state = delayed_shell();
            let key = command
                .run_shells()
                .with_registry_mut(|run_shells| run_shells.insert(state));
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
                            .get_mut(key)
                            .is_none()
                    })
            );
        }

        /// Removing one shell cancels its reset deadline without changing other legal owner/kind pairs.
        #[test]
        fn removing_a_shell_preserves_other_owners_deadlines() {
            use tokio::runtime;

            use crate::test_fixtures;
            let runtime = runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let core = test_fixtures::test_core();
            let command = core.command_borrow();
            let mux = core.mux_borrow();
            let [key, other] = [delayed_shell(), delayed_shell()].map(|state| {
                command
                    .run_shells()
                    .with_registry_mut(|run_shells| run_shells.insert(state))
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
