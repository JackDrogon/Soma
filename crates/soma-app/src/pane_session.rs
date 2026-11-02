use std::rc::Rc;
use std::sync::{Arc, Weak};

use soma_handlers::pane::pipe::pipe;
use soma_id::model_key::PaneKey;
use soma_mux::window::panes::Panes;
use soma_resource::kind::{Fd, Pty};
use soma_resource::port::{Port, Read};
use soma_server::pane_endpoint;
use soma_turn::condition::{CondRef, Conditions};

use crate::core::CoreState;
use crate::phases::ENDPOINT;

/// One pane as its stream tasks see it.
///
/// Tasks share only IO and conditions across waits: the session holds the role root weakly, so the pane's task
/// scopes never keep the root alive.
#[derive(Clone)]
pub(crate) struct PaneSession {
    root: Weak<CoreState>,
    key: PaneKey,
}

impl PaneSession {
    /// Starts the pump and sessions of every pane stream that passed its open gate.
    pub(crate) fn start_all(root: &Arc<CoreState>) {
        let mux = root.mux_borrow();
        let panes = mux.with_registry(|registry| {
            registry
                .pane_storage_keys()
                .collect::<Vec<_>>()
        });
        let gates = mux
            .streams()
            .gates();
        let spawner = root.spawner();
        for key in panes {
            let session = Self {
                root: Arc::downgrade(root),
                key,
            };
            Panes::new(mux).start_streams(key, |start| {
                if let Some((pty, gate, scope)) = start.pty {
                    spawner.spawn(
                        scope,
                        "pane-pty-pump",
                        ENDPOINT,
                        true,
                        pty.clone()
                            .pump(),
                    );
                    let pty_session = session
                        .clone()
                        .run_pty(pty, Rc::clone(gates), gate);
                    spawner.spawn(scope, "pane-pty-session", ENDPOINT, false, pty_session);
                }
                if let Some((pipe, reads, scope)) = start.pipe {
                    spawner.spawn(
                        scope,
                        "pane-pipe-pump",
                        ENDPOINT,
                        true,
                        pipe.clone()
                            .pump(),
                    );
                    let watcher = session
                        .clone()
                        .run_pipe_watcher(pipe.clone());
                    spawner.spawn(scope, "pane-pipe-watcher", ENDPOINT, false, watcher);
                    if reads {
                        let reader = session
                            .clone()
                            .run_pipe_reader(pipe);
                        spawner.spawn(scope, "pane-pipe-reader", ENDPOINT, false, reader);
                    }
                }
            });
        }
    }

    /// Delivers each PTY read before waiting for client maintenance to reopen its domain read gate.
    async fn run_pty(self, pty: Port<Pty>, gates: Rc<Conditions>, gate: CondRef) {
        loop {
            let read = pty
                .read()
                .await;
            let Some(root) = self
                .root
                .upgrade()
            else {
                return;
            };
            match read {
                Ok(Read::Data(_)) => pane_endpoint::pane_output(root.server_borrow(), self.key),
                Ok(Read::Eof) | Err(_) => {
                    pane_endpoint::pane_terminal(root.server_borrow(), self.key);
                    return;
                }
            }
            // A strong root across this wait would cycle through the pane's owning scope.
            drop(root);
            gates
                .until(gate, || self.reads_wanted())
                .await;
        }
    }

    /// Forwards pipe-child output only for pipes opened with the input direction enabled.
    async fn run_pipe_reader(self, pipe: Port<Fd>) {
        loop {
            let read = pipe
                .read()
                .await;
            let Some(root) = self
                .root
                .upgrade()
            else {
                return;
            };
            match read {
                Ok(Read::Data(_)) => pipe::pipe_input(root.command_borrow(), self.key),
                Ok(Read::Eof) | Err(_) => {
                    pipe::pipe_terminal(root.command_borrow(), self.key);
                    return;
                }
            }
        }
    }

    /// Checks pane destruction after actual pipe write progress and reports terminal write failures.
    async fn run_pipe_watcher(self, pipe: Port<Fd>) {
        loop {
            let written = pipe
                .written()
                .await;
            let Some(root) = self
                .root
                .upgrade()
            else {
                return;
            };
            match written {
                Ok(_) => pipe::pipe_write_progress(root.command_borrow(), self.key),
                Err(_) => {
                    pipe::pipe_terminal(root.command_borrow(), self.key);
                    return;
                }
            }
        }
    }

    /// Whether client maintenance has reopened the PTY read gate; a gone root keeps it closed.
    fn reads_wanted(&self) -> bool {
        let Some(root) = self
            .root
            .upgrade()
        else {
            return false;
        };
        root.mux_borrow()
            .with_pane_process(self.key, |record| {
                record
                    .io()
                    .reads_wanted()
            })
            .unwrap_or(false)
    }
}
