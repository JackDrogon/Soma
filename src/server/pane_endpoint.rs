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
