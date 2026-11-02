use soma_client::client_flags::ClientFlags;
use soma_emulator::reply_output::ReplyOutput;
use soma_id::model_key::PaneKey;
use soma_mux::mux_borrow::MuxBorrow;
use soma_mux::window::flags::PaneFlags;
use soma_mux::window::pane_stream_facts::PaneStreamFacts;
use soma_runtime::flow::write_protocol::ResourceEpoch;
use soma_runtime::native_endpoint::native_endpoint::EndpointEvent;
#[cfg(feature = "usdt-probes")]
use soma_runtime::trace;

use crate::server_actions::ServerActions;
use crate::server_borrow::ServerBorrow;
use crate::{pane_input, pane_wait};

/// Route an endpoint event to the pane owning `source`.
/// Ports `window_pane_read_callback()`/`window_pane_error_callback()`; stale keys/epochs are ignored.
/// Output reaches pipe, control clients and parser in that order before PTY reads are disabled.
/// Terminal events mark exit and request destruction only when buffered data/status allow it;
/// parsing, control output and server teardown run after releasing the registry borrow.
///
/// # Panics
/// Panics if a store borrow is already held or live parser/teardown state violates its invariants.
pub fn window_pane_endpoint_event(
    server: ServerBorrow<'_>,
    key: PaneKey,
    source: ResourceEpoch,
    event: &EndpointEvent,
) {
    // Step 1: validate the endpoint epoch and commit pipe/exit state under the joint borrow.
    let mux = server.mux();
    let awaits_status = pane_wait::awaits_exit_status(server, key);
    let destroy = mux.with_registry_and_pane_process_mut(|registry, processes| {
        let pane = registry.pane_mut(key)?;
        let mut record = processes.get_mut(key)?;
        if !record
            .io()
            .endpoint()
            .is_some_and(|endpoint| endpoint.is_source(source))
        {
            return None;
        }
        match event {
            EndpointEvent::Output => {
                #[cfg(feature = "usdt-probes")]
                trace::pane_output_consumed(|| {
                    use soma_slots::key::Key;

                    let resource = source.resource();
                    (
                        resource
                            .data()
                            .slot(),
                        resource
                            .data()
                            .generation(),
                        source
                            .epoch()
                            .get(),
                    )
                });
                record
                    .io_mut()
                    .forward_output_to_pipe(
                        pane.id()
                            .get(),
                    );
                Some(false)
            }
            EndpointEvent::WriteProgress {
                ..
            } => Some(false),
            EndpointEvent::Terminal {
                ..
            } => {
                soma_log::log_debug!(
                    "%{} error",
                    pane.id()
                        .get()
                );
                pane.insert_flags(PaneFlags::EXITED);
                Some(
                    pane.is_destroy_ready(
                        PaneStreamFacts::for_destroy_check(
                            pane.id()
                                .get(),
                            record.io(),
                        ),
                        awaits_status,
                    ),
                )
            }
        }
    });
    let Some(destroy) = destroy else { return };

    // Step 2: control output and parsing may re-enter or remove the pane; no store borrow survives here.
    if matches!(event, EndpointEvent::Output) {
        consume_output(server, key, source);
    }
    // Step 3: destruction runs only after output handling and its endpoint recheck have finished.
    if destroy {
        ServerActions::new(server).destroy_pane(key, true);
    }
}

/// Sends parser replies to the pane's endpoint.
pub(crate) struct PaneReplies<'a> {
    mux: MuxBorrow<'a>,
}

impl<'a> PaneReplies<'a> {
    /// Assembles the adapter without borrowing the process store.
    pub(crate) fn new(mux: MuxBorrow<'a>) -> Self {
        Self {
            mux,
        }
    }
}

impl ReplyOutput for PaneReplies<'_> {
    /// Endpoint writes only enqueue bytes, so no registry borrow is held when the parser continues.
    fn write_reply(&self, pane: PaneKey, bytes: &[u8]) {
        self.mux
            .with_pane_process_mut(pane, |record| {
                record
                    .io_mut()
                    .write(bytes)
            });
    }
}

/// Delivers control output before parsing, then disables reads only for the still-current endpoint.
/// Parsing may replace or remove the endpoint, so the source check must follow both deliveries.
fn consume_output(server: ServerBorrow<'_>, key: PaneKey, source: ResourceEpoch) {
    write_control_output(server, key);
    pane_input::parse_input(server, key);
    server
        .mux()
        .with_pane_process_mut(key, |record| {
            if let Some(endpoint) = record
                .io_mut()
                .endpoint_mut()
                && endpoint.is_source(source)
            {
                endpoint.set_read_enabled(false);
            }
        });
}

/// Port of `window_pane_read_callback()`: forwards output in accept order before parsing the same batch.
/// Releases model/client borrows before each `control_write_output()` and checks each client live.
fn write_control_output(server: ServerBorrow<'_>, pane: PaneKey) {
    let inputs = server.clients();
    let clients = inputs.with_clients(|clients| clients.client_keys());
    for client in clients {
        let receives_control_output = inputs.with_registry_and_clients(|models, clients| {
            let Some(owner) = clients.active_client(client) else {
                return false;
            };
            clients
                .client_session(models, client)
                .is_some()
                && owner
                    .flags()
                    .intersects(ClientFlags::CONTROL)
        });
        if receives_control_output {
            soma_control::control_clients::ControlClients::new(server.control())
                .context(client)
                .write_output(pane);
        }
    }
}

#[cfg(test)]
mod tests {
    mod notifications {
        use soma_client::client_flags::ClientFlags;
        use soma_control::control_clients::ControlClients;
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;

        use crate::event_dispatch;
        use crate::event_dispatch::SinkExecutor;
        use crate::server_borrow::ServerBorrow;
        use crate::test_fixtures::{self as S, ServerFixture, ServerIoFixture, refresh_settings};

        fn observe_pipe(server: ServerBorrow<'_>, notification: &Notification) {
            if notification.name() != b"pane-activity" {
                event_dispatch::control(server, notification);
                return;
            }
            let pane = notification
                .data()
                .pane_key(b"pane")
                .unwrap();
            assert_eq!(
                server
                    .mux()
                    .with_pane_process(pane, |record| record
                        .io()
                        .pipe_queue()),
                Some(b"\x1b]52;c;b2xk\x1b\\\x1b]52;c;bmV3\x1b\\".len())
            );
            S::record_tag(server, b"activity");
        }

        /// OSC 52 eviction in one batch keeps the production control order (C `paste.c:150` fires the deleted
        /// event, `control-notify.c:349` is its only production sink: it is not a hook name in `options-table.c`).
        #[test]
        fn same_batch_clipboard_eviction_preserves_control_output() {
            use std::os::unix::net;

            use soma_emulator::input::parser::input_parser::InputOwner;
            use soma_emulator::input::parser::input_parser_handle::InputParserHandle;
            use soma_runtime::native_endpoint::native_endpoint::{EndpointEvent, NativeEndpoint};
            use soma_test_harness::local_runtime::run_local;

            use crate::{layout_fix, pane_create, pane_endpoint, session_links, window_lifecycle};

            run_local(|| async {
                static SINKS: SinkExecutor = SinkExecutor::new(observe_pipe, event_dispatch::hook_event,
                    event_dispatch::hook_monitor, event_dispatch::wait_for);
                let fixture = ServerFixture::with_sinks(&SINKS);
                let server = fixture.borrow();
                let mux = server.mux();
                S::install_non_command_defaults(mux.globals());
                let session = S::session(server, b"clipboard");
                let window = window_lifecycle::create_window(server, 20, 5, 0, 0);
                let pane = pane_create::add_pane(server, window, None, 0, Default::default());
                layout_fix::init(server, window, pane);
                let link = session_links::attach(server, session, window, 0).unwrap();
                mux.with_registry_mut(|registry| registry.session_mut(session).unwrap().set_current_key(Some(link)));
                let globals = mux.globals();
                globals.global_options().borrow_mut().set_number(b"set-clipboard", 2);
                globals.global_options().borrow_mut().set_number(b"buffer-limit", 1);
                refresh_settings(server);
                let parser = server.with_input(None, |input| InputParserHandle::new(
                    input, InputOwner::Pane(pane),
                ));
                mux.with_registry_and_screens_mut(|_, screens| {
                    assert!(screens.get_mut(pane).unwrap().install_input_parser(parser).is_none());
                });
                let events = server.events();
                Events::new(events.dispatch()).build_hooks();
                let controls = server.control();
                ControlClients::new(controls).build_events();

                let client = fixture.control_client(
                    b"clipboard-control", ClientFlags::CONTROL, Some(session),
                );
                let mut io = ServerIoFixture::new();

                // The endpoint path admits the pane's entire output before parsing that same batch.
                let bytes = b"\x1b]52;c;b2xk\x1b\\\x1b]52;c;bmV3\x1b\\";
                let (socket, _peer) = net::UnixStream::pair().unwrap();
                let mut endpoint = NativeEndpoint::create(socket.into(), false, false);
                endpoint.restore_ingress(bytes.to_vec());
                let source = {
                    let mut io = io.io_context();
                    let (resources, ready) = io.io().resources_and_endpoint_ready();
                    endpoint.open(resources, ready);
                    endpoint.source().unwrap()
                };
                let (pipe, _pipe_peer) = net::UnixStream::pair().unwrap();
                mux.with_pane_process_mut(pane, |record| {
                    record.io_mut().install_endpoint(endpoint);
                    record.io_mut().start_pipe(NativeEndpoint::create(pipe.into(), false, false));
                }).unwrap();
                let sink = Events::new(events.dispatch()).add_sink(b"pane-activity", SinkKind::Control);
                pane_endpoint::window_pane_endpoint_event(server, pane, source, &EndpointEvent::Output);
                assert_eq!(S::tags(server), [b"activity".to_vec()]);
                Events::new(events.dispatch()).remove_sink(sink);
                ControlClients::new(controls).dispatch();

                let id = mux.with_registry(|registry| registry.pane(pane).unwrap().id());
                let expected = format!("%output {id} \\033]52;c;b2xk\\033\\134\\033]52;c;bmV3\\033\\134\n\
                    %paste-buffer-changed buffer0\n%paste-buffer-deleted buffer0\n%paste-buffer-changed buffer1\n");
                let lines: Vec<_> = expected.as_bytes().strip_suffix(b"\n").unwrap().split(|byte| *byte == b'\n').map(<[u8]>::to_vec).collect();
                assert_eq!(fixture.control_replies(client), lines);
                assert_eq!(mux.with_pane_process(pane, |record| record.io().pipe_queue()), Some(bytes.len()));
                let remaining = server.formats().buffers().buffers();
                assert_eq!(remaining.len(), 1);
                assert_eq!(remaining[0].name(), b"buffer1");
                assert_eq!(remaining[0].data(), b"new");
                let parser = mux.with_registry_and_screens_mut(|_, screens| {
                    screens.get_mut(pane).unwrap().take_input_parser().unwrap()
                });
                server.with_input(None, |input| parser.release(input));
            }).unwrap();
        }
    }
}
