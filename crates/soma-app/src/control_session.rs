//! Control-mode stdio tasks: the command input session and the output encoder.
//!
//! Upstream drives both from bufferevent callbacks (`control_read_callback()`, `control_write_callback()`,
//! `control_error_callback()`); here each is one loop in the endpoint phase over the client's streams.

use std::rc::Rc;
use std::sync::{Arc, Weak};

use soma_command::queue::queues::CommandQueues;
use soma_control::control_clients::{ControlClients, ControlCtx};
use soma_control::transport::control_transport::{self, InputLine, ReadGate};
use soma_id::model_key::ClientKey;
use soma_resource::kind::Fd;
use soma_resource::port::{Port, Read};
use soma_turn::condition::{CondRef, Conditions};
use tokio_util::codec::AnyDelimiterCodec;

use crate::core::CoreState;
use crate::phases::ENDPOINT;

/// One control client as its stdio tasks see it.
///
/// Tasks share only IO and conditions across waits: the session holds the role root weakly, so the client's task
/// scope never keeps the root alive.
#[derive(Clone)]
pub(crate) struct ControlSession {
    root: Weak<CoreState>,
    client: ClientKey,
    /// The client's wake condition, notified on readiness, discard and encode requests.
    conditions: Rc<Conditions>,
    cond: CondRef,
}

impl ControlSession {
    /// Starts the I/O loops and tasks of every control client whose stdio has not started yet.
    /// Runs where upstream admitted the bufferevents, after the turn's command queues.
    pub(crate) fn start_all(root: &Arc<CoreState>) {
        let spawner = root.spawner();
        control_transport::start_streams(root.control_borrow(), |client, mut streams| {
            let Some((conditions, cond)) = streams.wake() else {
                return;
            };
            let session = Self {
                root: Arc::downgrade(root),
                client,
                conditions: Rc::clone(conditions),
                cond,
            };
            let input = streams.input();
            let output = streams.output();
            // `-CC` writes through its input stream, which already has an I/O loop.
            let shared = matches!((&input, &output), (Some(input), Some(output)) if input.reference() == output.reference());
            let tasks = streams.tasks();
            if let Some(input) = input {
                spawner.spawn_io_loop(
                    tasks,
                    "control-input-io",
                    ENDPOINT,
                    input
                        .clone()
                        .io_loop(),
                );
                spawner.spawn(
                    tasks,
                    "control-input",
                    ENDPOINT,
                    session
                        .clone()
                        .run_input(input),
                );
            }
            if let Some(output) = output {
                if !shared {
                    spawner.spawn_io_loop(
                        tasks,
                        "control-output-io",
                        ENDPOINT,
                        output
                            .clone()
                            .io_loop(),
                    );
                }
                spawner.spawn(tasks, "control-output", ENDPOINT, session.run_output(output));
            }
        });
    }

    /// Reads command lines and queues them in order (upstream `control_read_callback()`).
    async fn run_input(self, input: Port<Fd>) {
        // Step 1: nothing is read before `control_ready()`.
        self.conditions
            .until(self.cond, || self.read_gate() != ReadGate::Waiting)
            .await;
        let mut lines = AnyDelimiterCodec::new(b"\n".to_vec(), Vec::new());
        // Step 2: discard stops reading for good; upstream never re-enables `EV_READ`.
        while self.read_gate() == ReadGate::Reading {
            let read = tokio::select! {
                biased;
                () = self.conditions.until(self.cond, || self.read_gate() != ReadGate::Reading) => {
                    // Upstream disables `EV_READ`: input not yet read stays in the descriptor, where a wait-exit
                    // client reads its terminating empty line.
                    input.withdraw_read();
                    return;
                }
                read = input.read() => read,
            };
            let open = matches!(read, Ok(Read::Data(_)));
            let reading = self.with(|core, control| {
                if control.read_gate() != ReadGate::Reading {
                    return false;
                }
                self.submit_lines(core, control, &input, &mut lines);
                // Step 4: EOF or failure ends input; dispatch requests exit after pending output encodes.
                if !open {
                    control.input_closed();
                }
                open
            });
            if reading != Some(true) {
                return;
            }
        }
    }

    /// Step 3 of input: every complete line in order; an empty line requests exit and ends this read's batch.
    fn submit_lines(
        &self,
        core: &CoreState,
        control: &ControlCtx<'_>,
        input: &Port<Fd>,
        lines: &mut AnyDelimiterCodec,
    ) {
        while let Some(line) = input
            .decode(lines)
            .expect("an unbounded line codec does not fail")
        {
            let InputLine::Command(text) = control.input_line(&line) else {
                return;
            };
            if !core
                .control_probes()
                .claim(self.client, input.reference(), &text)
            {
                CommandQueues::new(core.command_borrow()).submit_control_line(self.client, &text);
            }
        }
    }

    /// Encodes pending output as the queue drains (upstream `control_write_callback()` with its `EV_WRITE` low
    /// watermark), and reports an output failure (`control_error_callback()`).
    async fn run_output(self, output: Port<Fd>) {
        loop {
            // Step 1: an encode request or write progress; a stream failure ends output.
            let progressed = tokio::select! {
                biased;
                () = self.conditions.until(self.cond, || self.encode_requested()) => false,
                progress = output.written() => {
                    if progress.is_err() {
                        self.with(|_, control| control.output_failed());
                        return;
                    }
                    true
                }
            };
            let Some(requested) = self.with(|_, control| control.take_encode_request()) else {
                return;
            };
            // Step 2: upstream encodes only from its write callback, after the descriptor has taken bytes. A request
            // against a nonempty queue waits for that write, so blocks queued behind a stalled reader age toward
            // `pause-after` instead of being encoded the moment they arrive.
            if !progressed && !(requested && output.pending_write() == 0) {
                continue;
            }
            // Step 3: tops up output only at the low watermark.
            self.with(|_, control| control.encode_at_low_watermark());
        }
    }

    /// Runs `f` on this client's control state; `None` once the role root or the client's control mode is gone.
    /// The strong root lives only for the call, never across a wait.
    fn with<R>(&self, f: impl FnOnce(&CoreState, &ControlCtx<'_>) -> R) -> Option<R> {
        let core = self
            .root
            .upgrade()?;
        let control = core.control_borrow();
        if !control
            .store()
            .contains(self.client)
        {
            return None;
        }
        Some(f(&core, &ControlClients::new(control).context(self.client)))
    }

    /// Where the input task stands; a client without control state is done.
    fn read_gate(&self) -> ReadGate {
        self.with(|_, control| control.read_gate())
            .unwrap_or(ReadGate::Stopped)
    }

    /// Whether an encode request waits; a client without control state also ends the wait.
    fn encode_requested(&self) -> bool {
        self.with(|_, control| control.encode_requested())
            .unwrap_or(true)
    }
}
