use std::cell::RefCell;
use std::collections::HashMap;

use rustix::process::Signal;
use soma_child::wait_status::WaitStatus;
use soma_id::model_key::PaneKey;
use soma_id::queue_item::QueueItemId;
use soma_mux::window::flags::PaneFlags;

use super::server_borrow::ServerBorrow;

/// The command queue item waiting for each pane's program to exit (`split-window -E`, `display-popup -E`).
#[derive(Default)]
pub struct PaneWaits {
    items: RefCell<HashMap<PaneKey, QueueItemId>>,
}

impl PaneWaits {
    /// Whether a queue item is waiting for `pane`'s exit.
    pub fn is_waiting(&self, pane: PaneKey) -> bool {
        self.items
            .borrow()
            .contains_key(&pane)
    }

    /// Makes `item` the one waiting for `pane`'s exit, or clears the wait; resuming it stays with the caller.
    pub fn set(&self, pane: PaneKey, item: Option<QueueItemId>) {
        let mut items = self
            .items
            .borrow_mut();
        match item {
            Some(item) => items.insert(pane, item),
            None => items.remove(&pane),
        };
    }

    /// Detaches the waiting item so the caller resumes it exactly once.
    pub fn take(&self, pane: PaneKey) -> Option<QueueItemId> {
        self.items
            .borrow_mut()
            .remove(&pane)
    }
}

/// Port of `window_pane_wait_finish()`: completes the current waiting command with the pane's exit status.
/// Detaches the wait item before queue/client access; only unattached clients receive the result.
pub fn finish_wait(server: ServerBorrow<'_>, pane: PaneKey) {
    let clients = server.clients();
    // Step 1: take the wait item, then compute the shell-compatible status from the pane's exit facts.
    let Some(item) = server
        .state()
        .pane_waits()
        .take(pane)
    else {
        return;
    };
    let retval = exit_status_value(server, pane);
    let queues = clients.queue();
    if !queues.is_current(item, |client| {
        clients.with_clients(|clients| {
            clients
                .active_client(client)
                .is_some()
        })
    }) {
        return;
    }
    // Step 2: publish an unattached client's result before releasing the item's wait.
    let client = queues.with_item(item, |item| item.client());
    if let Some(client) = client {
        clients.with_registry_and_clients_mut(|models, clients| {
            let session = clients
                .client(client)
                .expect("waiting client disappeared")
                .session_key();
            if session.is_none_or(|key| {
                models
                    .session(key)
                    .is_none()
            }) {
                clients
                    .client_mut(client)
                    .expect("waiting client disappeared")
                    .set_exit_status(retval);
            }
        });
    }
    queues.continue_item(item);
}

/// The shell-compatible status of a pane's exited program, as `window_pane_wait_finish()` and
/// `spawn_editor_finish()` report it: the exit code, 128 plus a terminating signal, or 128 plus SIGHUP
/// when no status arrived.
pub(crate) fn exit_status_value(server: ServerBorrow<'_>, pane: PaneKey) -> i32 {
    let killed = 128 + Signal::HUP.as_raw();
    let status = server
        .mux()
        .with_registry_and_pane_process(|registry, processes| {
            let ready = registry
                .pane(pane)
                .expect("exited pane disappeared")
                .flags()
                .contains(PaneFlags::STATUSREADY);
            let status = processes
                .get(pane)
                .map(|record| {
                    record
                        .process()
                        .exit_status()
                });
            status.filter(|_| ready)
        });
    let Some(status) = status.map(WaitStatus::from_raw) else {
        return killed;
    };
    match (status.exit_code(), status.term_signal()) {
        (Some(code), _) => code,
        (None, Some(signal)) => signal + 128,
        (None, None) => killed,
    }
}

/// Whether a waiting command or an open editor still needs `pane`'s exit status before it is destroyed.
pub fn awaits_exit_status(server: ServerBorrow<'_>, pane: PaneKey) -> bool {
    let state = server.state();
    state
        .pane_waits()
        .is_waiting(pane)
        || state
            .pane_editors()
            .is_pending(pane)
}
