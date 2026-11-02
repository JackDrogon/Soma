//! Control-client stdio lifecycle and the events its tasks report.
//!
//! Ports `control_start()`, `control_ready()`, `control_stop()` and the bufferevent callbacks of upstream
//! `control.c`. The role opens the descriptors and runs the tasks; this module decides what each event means.

use soma_client::client_flags::ClientFlags;
use soma_client::client_state::ClientState;
use soma_error::error::{Error, Message};
use soma_events::monitor::monitor_ref::MonitorRef;
use soma_events::monitor::monitor_set::monitor_create_client;
use soma_id::model_key::ClientKey;
use soma_log::log_bytes::LogBytes;
use soma_text::c_string::c_string_bytes;

use super::super::control_borrow::ControlBorrow;
use super::super::control_output_queue::{ControlOutputQueue, borrow_clients};
use super::super::control_replies::ControlReplies;
use super::super::control_state::ControlState;
use super::super::control_store::ControlStore;
use super::control_stdio::{ControlInput, ControlOutput, ControlStreams};

/// Hands each control client's opened streams to `start` once, after reporting descriptors that failed to open.
/// Runs on the server turn where upstream admission ran, so an initial command completes before a failure exits.
/// `start` runs inside the store borrow and may only spawn tasks.
///
/// # Panics
/// Panics on conflicting client or store borrows; callers must not hold them across the pass.
pub fn start_streams(core: ControlBorrow<'_>, mut start: impl FnMut(ClientKey, ControlStreams<'_>)) {
    let clients: Vec<_> = {
        let clients = borrow_clients(
            core.clients()
                .clients(),
        );
        clients
            .client_storage_keys()
            .collect()
    };
    for key in clients {
        // Step 1: report a descriptor that failed to open, outside the store borrow.
        let failed = core
            .store()
            .state_mut(key)
            .is_some_and(|mut state| {
                state
                    .stdio_mut()
                    .take_open_failure()
            });
        if failed {
            ControlTransport::new(core, key).report_open_failure();
        }
        // Step 2: hand out the streams exactly once.
        let Some(mut state) = core
            .store()
            .state_mut(key)
        else {
            continue;
        };
        if let Some(streams) = state
            .stdio_mut()
            .start()
        {
            start(key, streams);
        }
    }
}

/// What the input task does next (`control_ready()` and `control_discard()` gate upstream's `EV_READ`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadGate {
    /// The initial command has not completed yet.
    Waiting,
    /// Reads are enabled.
    Reading,
    /// Reading has stopped for good, or the client left control mode.
    Stopped,
}

/// One decoded command line (upstream `control_read_callback()`).
#[derive(Debug, PartialEq, Eq)]
pub enum InputLine {
    /// Command text to parse and queue, CR-stripped and truncated at NUL.
    Command(Vec<u8>),
    /// An empty line requested exit; the rest of this read is not processed.
    Exit,
}

/// Stdio lifecycle for one registered control client.
#[derive(Clone, Copy)]
pub(crate) struct ControlTransport<'a> {
    core: ControlBorrow<'a>,
    client: ClientKey,
}

impl<'a> ControlTransport<'a> {
    /// Borrows transport orchestration without retaining descriptors or the client.
    pub(crate) fn new(core: ControlBorrow<'a>, client: ClientKey) -> Self {
        Self {
            core,
            client,
        }
    }

    /// Installs control state over the opened stdio. Port of `control_start()`; the client must still be
    /// registered. `-CC` queues the DCS prefix on its input stream, which also carries output.
    pub(crate) fn start(&self, input: ControlInput, output: ControlOutput) {
        let control_control = {
            let clients = borrow_clients(
                self.core
                    .clients()
                    .clients(),
            );
            clients
                .client(self.client)
                .expect("control context client is not registered")
                .flags()
                .intersects(ClientFlags::CONTROL_CONTROL)
        };
        let subscription = monitor_create_client(
            self.core
                .monitors()
                .monitors(),
            self.core
                .mux()
                .ranks(),
            self.client,
        );

        let mut state = ControlState::new();
        state.install_monitor(subscription);
        state.install_stdio(input, output);
        if control_control {
            state.queue_bytes(b"\x1BP1000p");
        }
        self.core
            .store()
            .install(self.client, state);
    }

    /// Enables reads after the initial control command has completed.
    /// Port of `control_ready()`; the registered client must already have control state.
    pub(crate) fn ready(&self) {
        self.core
            .store()
            .state_mut(self.client)
            .expect("control client missing state")
            .stdio_mut()
            .set_read_ready();
    }

    /// Port of `control_stop()`: removes the subscription monitor, cancels the stdio tasks, closes output then
    /// input with unwritten bytes discarded, and releases the remaining protocol state. Missing state is ignored.
    pub(crate) fn stop(&self) {
        let Some(mut state) = self
            .core
            .store()
            .take(self.client)
        else {
            return;
        };
        if let Some(subscription) = state.take_monitor() {
            MonitorRef::new(
                self.core
                    .monitors(),
                subscription,
            )
            .remove();
        }
        state
            .stdio_mut()
            .close();
        state.reset_offsets();
    }

    /// Commits pending work for outputs without a stream before reporting EOF.
    /// Missing client/state is ignored. Immediate write failure requests exit before encoding;
    /// pending EOF requests exit afterwards, matching the deferred `control_error_callback()` path.
    /// Returns whether this dispatch requested the client's exit, which only a later client loop can complete.
    pub(crate) fn dispatch(&self) -> bool {
        let (was_exiting, encode_requested, read_eof_pending) = {
            let clients = self
                .core
                .clients()
                .clients();
            let mut clients = clients
                .registry()
                .borrow_mut();
            let Some(client) = clients.client_mut(self.client) else {
                return false;
            };
            let Some(mut state) = self
                .core
                .store()
                .state_mut(self.client)
            else {
                return false;
            };
            let was_exiting = client
                .flags()
                .contains(ClientFlags::EXIT);
            let stdio = state.stdio_mut();
            if stdio.immediate_failed() {
                client.request_exit();
            }
            (was_exiting, stdio.take_dispatch_encode(), stdio.take_read_eof_pending())
        };
        if encode_requested {
            self.output_queue()
                .encode_at_low_watermark();
        }
        // Encoding may also request exit (output too far behind), so the new request is judged after it.
        let clients = self
            .core
            .clients()
            .clients();
        let mut clients = clients
            .registry()
            .borrow_mut();
        let Some(client) = clients.client_mut(self.client) else {
            return false;
        };
        if read_eof_pending {
            client.request_exit();
        }
        !was_exiting
            && client
                .flags()
                .contains(ClientFlags::EXIT)
    }

    /// Whether the input task may read, must wait for `control_ready()`, or is done.
    pub(crate) fn read_gate(&self) -> ReadGate {
        let Some(state) = self
            .core
            .store()
            .state(self.client)
        else {
            return ReadGate::Stopped;
        };
        let stdio = state.stdio();
        if stdio.reading_stopped() {
            ReadGate::Stopped
        } else if stdio.read_ready() {
            ReadGate::Reading
        } else {
            ReadGate::Waiting
        }
    }

    /// Interprets one LF-delimited input line (upstream `evbuffer_readln(EVBUFFER_EOL_LF)` in
    /// `control_read_callback()`): an optional CR is removed and the text ends at NUL. An empty line requests
    /// exit. A client that has left the registry yields `Exit`, ending the batch.
    pub(crate) fn input_line(&self, line: &[u8]) -> InputLine {
        let mut text = line.to_vec();
        if text.ends_with(b"\r") {
            text.truncate(text.len() - 1);
        }
        text.truncate(c_string_bytes(&text).len());
        let client_name = {
            let mut clients = self
                .core
                .clients()
                .clients()
                .registry()
                .borrow_mut();
            let Some(client) = clients.client_mut(self.client) else {
                return InputLine::Exit;
            };
            if text.is_empty() {
                client.request_exit();
            }
            Vec::from(client.name())
        };
        soma_log::log_debug!("control_read_callback: {}: {}", LogBytes::new(&client_name), LogBytes::new(&text));
        if text.is_empty() {
            return InputLine::Exit;
        }
        InputLine::Command(text)
    }

    /// Input ended or failed (upstream `control_error_callback()` for the read event): exit is requested on the
    /// next dispatch, after pending output encodes. Dead clients are not changed.
    pub(crate) fn input_closed(&self) {
        let clients = self
            .core
            .clients()
            .clients();
        let clients = clients
            .registry()
            .borrow();
        let Some(client) = clients.client(self.client) else {
            return;
        };
        if client
            .flags()
            .contains(ClientFlags::DEAD)
        {
            return;
        }
        if let Some(mut state) = self
            .core
            .store()
            .state_mut(self.client)
        {
            state
                .stdio_mut()
                .set_read_eof_pending();
        }
    }

    /// Output failed (upstream `control_error_callback()` for the write event). A separate stdout requests exit
    /// at once; `-CC` output is the input stream, so its failure ends input as EOF does. Dead clients are not
    /// changed.
    pub(crate) fn output_failed(&self) {
        let shares_input = self
            .core
            .store()
            .state(self.client)
            .is_some_and(|state| {
                state
                    .stdio()
                    .output_is_input()
            });
        if shares_input {
            self.input_closed();
            return;
        }
        let clients = self
            .core
            .clients()
            .clients();
        let mut clients = clients
            .registry()
            .borrow_mut();
        let Some(client) = clients.client_mut(self.client) else {
            return;
        };
        if !client
            .flags()
            .contains(ClientFlags::DEAD)
        {
            client.request_exit();
        }
    }

    /// Whether an encode request waits for the output task; a client without control state has none.
    pub(crate) fn encode_requested(&self) -> bool {
        self.core
            .store()
            .state(self.client)
            .is_some_and(|state| {
                state
                    .stdio()
                    .encode_requested()
            })
    }

    /// Consumes the output task's encode request.
    pub(crate) fn take_encode_request(&self) -> bool {
        self.core
            .store()
            .state_mut(self.client)
            .is_some_and(|mut state| {
                state
                    .stdio_mut()
                    .take_stream_encode()
            })
    }

    /// Upstream `control_write_callback()`: tops up output only at the low watermark.
    pub(crate) fn encode_at_low_watermark(&self) {
        self.output_queue()
            .encode_at_low_watermark();
    }

    /// Reports a stdio descriptor that failed to join the reactor and requests exit if the client is still
    /// registered. Counterpart of `control_error_callback()` at the admission boundary.
    fn report_open_failure(&self) {
        eprintln!("control endpoint open failed");
        let clients = self
            .core
            .clients()
            .clients();
        let mut clients = clients
            .registry()
            .borrow_mut();
        if let Some(client) = clients.client_mut(self.client) {
            client.request_exit();
        }
    }

    fn output_queue(&self) -> ControlOutputQueue<'a> {
        ControlOutputQueue::new(
            self.core
                .clients()
                .clients(),
            self.core
                .store(),
            self.core
                .mux()
                .mux(),
            self.core
                .mux()
                .streams(),
            self.client,
        )
    }
}

/// Writes the parse diagnostic inside the queue owner's matching control guards.
pub fn write_control_parse_error(
    clients: &ClientState,
    store: &ControlStore,
    client_key: ClientKey,
    error: &Error,
) {
    ControlReplies::new(clients, store, client_key).write_fmt(|line| {
        line.bytes(b"parse error: ");
        line.bytes(&error.message());
    });
}

#[cfg(test)]
mod tests {
    mod immediate_output {
        use std::fs::OpenOptions;

        use super::super::{ClientFlags, ControlInput, ControlOutput};
        use crate::control_clients::ControlClients;
        use crate::control_state::ControlState;
        use crate::test_fixtures::ControlFixture;
        use crate::transport::control_stdio::ImmediateOutput;

        /// Given an immediate sink that rejects writes, when dispatch runs, then the client exits.
        #[test]
        fn failed_immediate_writes_request_exit_on_dispatch() {
            // Given
            let fixture = ControlFixture::new();
            let client = fixture.queued_client();
            let sink = OpenOptions::new()
                .write(true)
                .open("/dev/full")
                .expect("full sink");
            let mut state = ControlState::new();
            state.install_stdio(
                ControlInput::Missing,
                ControlOutput::Immediate(ImmediateOutput::new(Box::new(sink))),
            );
            state.queue_bytes(b"rejected\xff\n");
            assert_eq!(state.write_queue_bytes(), 0, "immediate output keeps no queue");
            fixture
                .borrow()
                .store()
                .install(client, state);

            // When
            ControlClients::new(fixture.borrow()).dispatch();

            // Then
            fixture
                .borrow()
                .clients()
                .with_clients(|clients| {
                    assert!(
                        clients
                            .client(client)
                            .unwrap()
                            .flags()
                            .contains(ClientFlags::EXIT)
                    );
                });
        }

        /// Given pending encoding and EOF beside a client without control state, when dispatched, then requests are
        /// consumed and only the EOF client exits.
        #[test]
        fn dispatch_consumes_pending_requests_and_skips_clients_without_state() {
            // Given
            let fixture = ControlFixture::new();
            let client = fixture.queued_client();
            let ordinary = fixture.client(b"ordinary");
            let controls = fixture.borrow();
            let store = controls.store();
            {
                let mut state = store
                    .state_mut(client)
                    .unwrap();
                state.request_encode();
                state
                    .stdio_mut()
                    .set_read_eof_pending();
            }

            // When
            ControlClients::new(controls).dispatch();
            ControlClients::new(controls).dispatch();

            // Then
            fixture
                .borrow()
                .clients()
                .with_clients_mut(|clients| {
                    let control = clients
                        .client_mut(client)
                        .unwrap();
                    assert!(
                        control
                            .flags()
                            .contains(ClientFlags::EXIT)
                    );
                    let mut state = store
                        .state_mut(client)
                        .unwrap();
                    assert!(
                        !state
                            .stdio_mut()
                            .take_dispatch_encode()
                    );
                    assert!(
                        !state
                            .stdio_mut()
                            .take_read_eof_pending()
                    );
                    assert!(
                        !clients
                            .client(ordinary)
                            .unwrap()
                            .flags()
                            .contains(ClientFlags::EXIT)
                    );
                });
        }
    }

    mod input_lines {
        use soma_client::client_flags::ClientFlags;

        use super::super::{ControlTransport, InputLine};
        use crate::test_fixtures::ControlFixture;

        /// Given CR-terminated and NUL-carrying lines, when interpreted, then CR is removed and text ends at NUL.
        #[test]
        fn lines_drop_a_trailing_cr_and_end_at_nul() {
            let fixture = ControlFixture::new();
            let key = fixture.queued_client();
            let transport = ControlTransport::new(fixture.borrow(), key);

            assert_eq!(transport.input_line(b"list-panes\r"), InputLine::Command(b"list-panes".to_vec()));
            assert_eq!(transport.input_line(b"show\0ignored\xff"), InputLine::Command(b"show".to_vec()));
            assert_eq!(transport.input_line(b"raw\xff"), InputLine::Command(b"raw\xff".to_vec()));
        }

        /// Given an empty line, or one that is empty once CR is removed, when interpreted, then exit is requested.
        #[test]
        fn an_empty_line_requests_exit() {
            for line in [b"".as_slice(), b"\r", b"\0text"] {
                let fixture = ControlFixture::new();
                let key = fixture.queued_client();

                assert_eq!(ControlTransport::new(fixture.borrow(), key).input_line(line), InputLine::Exit);

                fixture
                    .borrow()
                    .clients()
                    .with_clients(|clients| {
                        assert!(
                            clients
                                .client(key)
                                .unwrap()
                                .flags()
                                .contains(ClientFlags::EXIT),
                            "empty line {line:?} did not request exit"
                        );
                    });
            }
        }
    }

    mod lifecycle {
        use std::io::Read;
        use std::os::unix::net::UnixStream;
        use std::rc::Rc;

        use soma_client::client_flags::ClientFlags;
        use soma_resource::io::Io;
        use soma_resource::kind::Fd;
        use soma_runtime::runtime_startup;
        use soma_runtime::stream::fd_stream::FdStream;

        use super::super::{ControlInput, ControlOutput, ControlTransport, ReadGate, start_streams};
        use crate::test_fixtures::ControlFixture;

        /// Given a `-CC` client over one socket, when control mode starts and stops, then the DCS prefix waits on
        /// the input stream, the streams are handed out once, and stop closes the socket and drops the state.
        #[test]
        fn control_control_writes_through_its_input_and_stop_closes_it() {
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = ControlFixture::new();
            let key = fixture.client_with(b"cc", ClientFlags::CONTROL | ClientFlags::CONTROL_CONTROL, None);
            let io = Rc::new(Io::default());
            let (socket, mut peer) = UnixStream::pair().unwrap();
            let input = io.open::<Fd>(Box::new(FdStream::new(socket.into()).unwrap()));
            let port = io.port(input.reference());
            let r = port.reference();
            let control = fixture.borrow();
            let transport = ControlTransport::new(control, key);

            // Step 1: start queues the prefix on the shared stream; reads wait for the initial command.
            transport.start(ControlInput::Stream(input), ControlOutput::Input);
            assert_eq!(port.pending_write(), 7);
            assert_eq!(transport.read_gate(), ReadGate::Waiting);

            // Step 2: the start pass hands out input and output as the same stream, once.
            let mut handed = Vec::new();
            start_streams(control, |client, streams| {
                handed.push((
                    client,
                    streams
                        .input()
                        .map(|input| input.reference()),
                    streams
                        .output()
                        .map(|output| output.reference()),
                    streams
                        .wake()
                        .is_some(),
                ));
            });
            assert_eq!(handed, [(key, Some(r), Some(r), true)]);
            start_streams(control, |_, _| panic!("streams were handed out twice"));
            transport.ready();
            assert_eq!(transport.read_gate(), ReadGate::Reading);

            // Step 3: stop closes the descriptor synchronously and leaves no state.
            transport.stop();
            assert!(!port.is_open());
            assert!(
                !control
                    .store()
                    .contains(key)
            );
            assert_eq!(transport.read_gate(), ReadGate::Stopped);
            let mut byte = [0; 1];
            assert_eq!(
                peer.read(&mut byte)
                    .unwrap(),
                0,
                "stop must close the control socket"
            );
        }

        /// Given stdio that failed to open, when the start pass runs, then stdout fails at once and stdin only
        /// once reads are enabled, each reported once.
        #[test]
        fn open_failures_are_reported_when_upstream_would_have_opened_the_event() {
            let fixture = ControlFixture::new();
            let key = fixture.client_with(b"failed", ClientFlags::CONTROL, None);
            let control = fixture.borrow();
            let transport = ControlTransport::new(control, key);
            let exiting = || {
                control
                    .clients()
                    .with_clients(|clients| {
                        clients
                            .client(key)
                            .unwrap()
                            .flags()
                            .contains(ClientFlags::EXIT)
                    })
            };

            transport.start(ControlInput::Failed, ControlOutput::Unavailable);
            start_streams(control, |_, _| {});
            assert!(!exiting(), "stdin failed before reads were enabled");
            transport.ready();
            start_streams(control, |_, _| panic!("streams were handed out twice"));
            assert!(exiting());

            let output_failed = fixture.client_with(b"stdout", ClientFlags::CONTROL, None);
            ControlTransport::new(control, output_failed).start(ControlInput::Missing, ControlOutput::Failed);
            start_streams(control, |_, _| {});
            assert!(
                control
                    .clients()
                    .with_clients(|clients| {
                        clients
                            .client(output_failed)
                            .unwrap()
                            .flags()
                            .contains(ClientFlags::EXIT)
                    })
            );
        }

        /// Given input EOF or output failure, when reported, then a separate stdout exits at once while EOF and
        /// `-CC` output failure wait for dispatch.
        #[test]
        fn stdio_failures_follow_the_upstream_error_callback() {
            let fixture = ControlFixture::new();
            let control = fixture.borrow();
            let flags = |key| {
                control
                    .clients()
                    .with_clients(|clients| {
                        clients
                            .client(key)
                            .unwrap()
                            .flags()
                    })
            };

            let separate = fixture.client_with(b"separate", ClientFlags::CONTROL, None);
            let transport = ControlTransport::new(control, separate);
            transport.start(ControlInput::Missing, ControlOutput::Unavailable);
            transport.output_failed();
            assert!(flags(separate).contains(ClientFlags::EXIT));

            let shared = fixture.client_with(b"shared", ClientFlags::CONTROL, None);
            let transport = ControlTransport::new(control, shared);
            transport.start(ControlInput::Missing, ControlOutput::Input);
            transport.output_failed();
            assert!(!flags(shared).contains(ClientFlags::EXIT));
            assert!(transport.dispatch());
            assert!(flags(shared).contains(ClientFlags::EXIT));

            let closed = fixture.client_with(b"closed", ClientFlags::CONTROL, None);
            let transport = ControlTransport::new(control, closed);
            transport.start(ControlInput::Missing, ControlOutput::Unavailable);
            transport.input_closed();
            assert!(!flags(closed).contains(ClientFlags::EXIT));
            assert!(transport.dispatch());
        }
    }
}
