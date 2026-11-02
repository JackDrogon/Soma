use std::rc::Rc;
use std::sync::{Arc, Weak};

use soma_handlers::pane::pipe::pipe;
use soma_id::model_key::PaneKey;
use soma_mux::window::panes::Panes;
use soma_resource::handle::Ref;
use soma_resource::io::{Io, Read};
use soma_resource::kind::{Fd, Pty};
use soma_resource::pump;
use soma_server::pane_endpoint;
use soma_turn::condition::{CondRef, Conditions};

use crate::core::CoreState;
use crate::phases::ENDPOINT;

/// Starts the pump and sessions of every pane stream that passed its open gate.
pub(crate) fn start_pane_streams(root: &Arc<CoreState>) {
    let mux = root.mux_borrow();
    let panes = mux.with_registry(|registry| {
        registry
            .pane_storage_keys()
            .collect::<Vec<_>>()
    });
    // Tasks share only IO and conditions across waits; their pane scopes must not retain the root.
    let io = root.io();
    let gates = mux
        .streams()
        .gates();
    let spawner = root.spawner();
    for key in panes {
        Panes::new(mux).start_streams(key, |start| {
            if let Some((pty, gate, scope)) = start.pty {
                spawner.spawn(scope, "pane-pty-pump", ENDPOINT, true, pump::pump(Rc::clone(io), pty));
                spawner.spawn(
                    scope,
                    "pane-pty-session",
                    ENDPOINT,
                    false,
                    pty_session(Arc::downgrade(root), Rc::clone(io), Rc::clone(gates), key, pty, gate),
                );
            }
            if let Some((pipe, reads, scope)) = start.pipe {
                spawner.spawn(scope, "pane-pipe-pump", ENDPOINT, true, pump::pump(Rc::clone(io), pipe));
                spawner.spawn(
                    scope,
                    "pane-pipe-watcher",
                    ENDPOINT,
                    false,
                    pipe_write_watcher(Arc::downgrade(root), Rc::clone(io), key, pipe),
                );
                if reads {
                    spawner.spawn(
                        scope,
                        "pane-pipe-reader",
                        ENDPOINT,
                        false,
                        pipe_reader(Arc::downgrade(root), Rc::clone(io), key, pipe),
                    );
                }
            }
        });
    }
}

/// Delivers each PTY read before waiting for client maintenance to reopen its domain read gate.
async fn pty_session(
    root: Weak<CoreState>,
    io: Rc<Io>,
    gates: Rc<Conditions>,
    key: PaneKey,
    pty: Ref<Pty>,
    gate: CondRef,
) {
    loop {
        let read = io
            .read(pty)
            .await;
        {
            let Some(root) = root.upgrade() else { return };
            match read {
                Ok(Read::Data(_)) => pane_endpoint::pane_output(root.server_borrow(), key),
                Ok(Read::Eof) | Err(_) => {
                    pane_endpoint::pane_terminal(root.server_borrow(), key);
                    return;
                }
            }
        }
        // A strong root across this wait would cycle through the pane's owning scope.
        gates
            .until(gate, || {
                let Some(root) = root.upgrade() else { return false };
                root.mux_borrow()
                    .with_pane_process(key, |record| {
                        record
                            .io()
                            .reads_wanted()
                    })
                    .unwrap_or(false)
            })
            .await;
    }
}

/// Forwards pipe-child output only for pipes opened with the input direction enabled.
async fn pipe_reader(root: Weak<CoreState>, io: Rc<Io>, key: PaneKey, pipe: Ref<Fd>) {
    loop {
        let read = io
            .read(pipe)
            .await;
        let Some(root) = root.upgrade() else { return };
        match read {
            Ok(Read::Data(_)) => pipe::pipe_input(root.command_borrow(), key),
            Ok(Read::Eof) | Err(_) => {
                pipe::pipe_terminal(root.command_borrow(), key);
                return;
            }
        }
    }
}

/// Checks pane destruction after actual pipe write progress and reports terminal write failures.
async fn pipe_write_watcher(root: Weak<CoreState>, io: Rc<Io>, key: PaneKey, pipe: Ref<Fd>) {
    loop {
        let written = io
            .written(pipe)
            .await;
        let Some(root) = root.upgrade() else { return };
        match written {
            Ok(_) => pipe::pipe_write_progress(root.command_borrow(), key),
            Err(_) => {
                pipe::pipe_terminal(root.command_borrow(), key);
                return;
            }
        }
    }
}
