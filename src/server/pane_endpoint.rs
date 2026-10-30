use crate::kernel::client_flags::ClientFlags;
use crate::kernel::model_key::PaneKey;
use crate::mux::window::PaneFlags;
use crate::runtime::EndpointEvent;
use crate::runtime::flow::ResourceEpoch;
use crate::server::ServerActions;
use crate::server::ServerBorrow;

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
    let destroy = mux.with_registry_and_pane_process_mut(|registry, processes| {
        let pane = registry.pane_mut(key)?;
        let record = processes.get_mut(key)?;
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
                crate::runtime::trace::pane_output_consumed(|| {
                    use crate::kernel::slots::Key;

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
                crate::log_debug!(
                    "%{} error",
                    pane.id()
                        .get()
                );
                pane.insert_flags(PaneFlags::EXITED);
                Some(
                    pane.is_destroy_ready(
                        record.io(),
                        record
                            .process()
                            .wait_item(),
                        record
                            .process()
                            .editor_pending(),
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

/// Delivers control output before parsing, then disables reads only for the still-current endpoint.
/// Parsing may replace or remove the endpoint, so the source check must follow both deliveries.
fn consume_output(server: ServerBorrow<'_>, key: PaneKey, source: ResourceEpoch) {
    write_control_output(server, key);
    crate::server::pane_input::parse_input(server, key);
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
            crate::control::ControlClients::new(server.control())
                .context(client)
                .write_output(pane);
        }
    }
}

#[cfg(test)]
mod tests {
    mod notifications {
        use crate::control::test_support as C;
        use crate::control::{ControlClients, ControlState};
        use crate::events::Events;
        use crate::kernel::client_flags::ClientFlags;
        use crate::mux::test_support::register_session;
        use crate::server::test_support::{ServerFixture, ServerIoFixture, refresh_settings};

        /// OSC 52 eviction in one batch keeps the production control order (C `paste.c:150` fires the deleted
        /// event, `control-notify.c:349` is its only production sink: it is not a hook name in `options-table.c`).
        #[test]
        fn same_batch_clipboard_eviction_preserves_control_output() {
            use crate::runtime::NativeEndpoint;
            use std::io::{Read, Seek};

            crate::runtime::test_support::run_local(|| async {
                let fixture = ServerFixture::new();
                let server = fixture.borrow();
                let mux = server.mux();
                crate::config::test_support::install_non_command_defaults(mux.globals());
                let session = register_session(mux, 7, b"clipboard", 1);
                mux.with_registry_mut(|registry| assert_eq!(registry.index_session(session), None));
                let window = crate::server::window_lifecycle::create_window(server, 20, 5, 0, 0);
                let pane = crate::server::pane_create::add_pane(server, window, None, 0, Default::default());
                crate::server::layout_fix::init(server, window, pane);
                let link = crate::server::session_links::attach(server, session, window, 0).unwrap();
                mux.with_registry_mut(|registry| registry.session_mut(session).unwrap().set_current_key(Some(link)));
                let globals = mux.globals();
                globals.global_options().borrow_mut().set_number(b"set-clipboard", 2);
                globals.global_options().borrow_mut().set_number(b"buffer-limit", 1);
                refresh_settings(server);
                let parser = server.with_input(None, |input| crate::emulator::input::InputParserHandle::new(
                    input, crate::emulator::input::InputOwner::Pane(pane),
                ));
                mux.with_registry_and_screens_mut(|_, screens| {
                    assert!(screens.get_mut(pane).unwrap().install_input_parser(parser).is_none());
                });
                let events = server.events();
                Events::new(events.dispatch()).build_hooks();
                let controls = server.control();
                ControlClients::new(controls).build_events();

                let client = fixture.ui().client_with(
                    b"clipboard-control", ClientFlags::CONTROL, Some(session),
                );
                let path = soma_test_harness::repo_root()
                    .join(format!("_ref/tmp/clipboard-control-{}.log", std::process::id()));
                let mut transcript = std::fs::OpenOptions::new()
                    .create_new(true).read(true).write(true).open(&path).unwrap();
                std::fs::remove_file(path).unwrap();
                let mut control = ControlState::default();
                C::control_state::install_output(&mut control, transcript.try_clone().unwrap().into());
                C::control_store::install(controls.store(), client, control);
                let mut io = ServerIoFixture::new();

                // The endpoint path admits the pane's entire output before parsing that same batch.
                let bytes = b"\x1b]52;c;b2xk\x1b\\\x1b]52;c;bmV3\x1b\\";
                let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
                let mut endpoint = NativeEndpoint::create(socket.into(), false, false);
                endpoint.restore_ingress(bytes.to_vec());
                let source = {
                    let mut io = io.io_context();
                    let (resources, ready) = io.io().resources_and_endpoint_ready();
                    endpoint.open(resources, ready);
                    endpoint.source().unwrap()
                };
                let (pipe, _pipe_peer) = std::os::unix::net::UnixStream::pair().unwrap();
                mux.with_pane_process_mut(pane, |record| {
                    record.io_mut().install_endpoint(endpoint);
                    record.io_mut().start_pipe(NativeEndpoint::create(pipe.into(), false, false));
                }).unwrap();
                let sink = Events::new(events.dispatch()).add_sink(b"pane-activity", crate::server::test_support::probe::sink(move |context| {
let mux = context.server().mux();
                    assert_eq!(mux.with_pane_process(pane, |record| record.io().pipe_queue()), Some(bytes.len()));
                }));
                crate::server::window_pane_endpoint_event(server, pane, source, &crate::runtime::EndpointEvent::Output);
                Events::new(events.dispatch()).remove_sink(sink);
                ControlClients::new(controls).dispatch();

                transcript.rewind().unwrap();
                let mut output = Vec::new();
                transcript.read_to_end(&mut output).unwrap();
                let id = mux.with_registry(|registry| registry.pane(pane).unwrap().id());
                let expected = format!("%output {id} \\033]52;c;b2xk\\033\\134\\033]52;c;bmV3\\033\\134\n\
                    %paste-buffer-changed buffer0\n%paste-buffer-deleted buffer0\n%paste-buffer-changed buffer1\n");
                assert_eq!(output, expected.as_bytes());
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
