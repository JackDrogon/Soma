use std::cell::RefCell;

use bstr::BString;
use soma_client::client_view::ClientView;
use soma_id::model_key::{ClientKey, ClientPin, RunShellKey};
use soma_id::pane_id::PaneId;
use soma_id::queue_item::QueueItemId;
use soma_job::job::JobFlags;
use soma_mux::session::sessions::Sessions;
use soma_queue::prepared_command::PreparedCommand;
use soma_slots::slot_map::SlotMap;

use super::run_shell_timer::RunShellTimerTable;
use crate::args::prepared_command_state::release_prepared;
use crate::command_borrow::CommandBorrow;
use crate::target::find_state::FindState;

/// Role-owned delayed run-shell requests and their start timers, kept separate from wait and queue state.
pub struct RunShellStore {
    registry: RefCell<SlotMap<RunShellKey, RunShellState>>,
    timers: RunShellTimerTable,
}

impl RunShellStore {
    /// Creates an empty role-local owner registry before delayed requests or job callbacks are admitted.
    pub fn new() -> Self {
        Self {
            registry: RefCell::new(SlotMap::new()),
            timers: RunShellTimerTable::default(),
        }
    }

    /// The start timers of every registered request.
    pub fn timers(&self) -> &RunShellTimerTable {
        &self.timers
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
    pub fn remove(command: CommandBorrow<'_>, key: RunShellKey) {
        command
            .run_shell_timers()
            .remove_owner(key);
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

    use super::*;
    use crate::pending::run_shell_timer::{RunShellDue, RunShellTimer};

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
            let timers = command.run_shell_timers();
            let state = delayed_shell();
            let key = command
                .run_shells()
                .with_registry_mut(|run_shells| run_shells.insert(state));
            timers.arm(key, RunShellTimer::Start, timers.new_order(), timers.now() + Duration::from_secs(1));
            assert!(timers.is_armed(key, RunShellTimer::Start));

            // When
            RunShellState::remove(command, key);

            // Then
            assert!(!timers.is_armed(key, RunShellTimer::Start));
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

        /// Removing one shell cancels its rearmed start timer without touching another shell's.
        #[test]
        fn removing_a_shell_preserves_other_shells_timers() {
            use tokio::runtime;

            use crate::test_fixtures;
            let runtime = runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let core = test_fixtures::test_core();
            let command = core.command_borrow();
            let timers = command.run_shell_timers();
            let [key, other] = [delayed_shell(), delayed_shell()].map(|state| {
                command
                    .run_shells()
                    .with_registry_mut(|run_shells| run_shells.insert(state))
            });
            let at = timers.now() + Duration::from_secs(1);
            let order = timers.new_order();
            timers.arm(key, RunShellTimer::Start, order, at);
            timers.arm(key, RunShellTimer::Start, order, at + Duration::from_secs(1));
            let expected = RunShellDue {
                owner: other,
                kind: RunShellTimer::Start,
                revision: timers.arm(other, RunShellTimer::Start, timers.new_order(), at),
            };

            RunShellState::remove(command, key);

            assert!(!timers.is_armed(key, RunShellTimer::Start));
            assert!(timers.is_armed(other, RunShellTimer::Start));
            let records = timers.records();
            let cutoff = records
                .borrow()
                .revision_cutoff();
            assert_eq!(
                records
                    .borrow_mut()
                    .pop_due(at - Duration::from_millis(1), cutoff),
                None
            );
            assert_eq!(
                records
                    .borrow_mut()
                    .pop_due(at + Duration::from_secs(1), cutoff),
                Some(expected)
            );
            assert_eq!(
                records
                    .borrow_mut()
                    .pop_due(at + Duration::from_secs(1), cutoff),
                None
            );
            RunShellState::remove(command, other);
        }
    }
}
