//! App-owned assembly of the native resource census.

use crate::app::core::CoreState;
use crate::app::endpoint_owner::EndpointOwner;
#[cfg(soma_internal_resource_probe)]
use crate::client::file::ClientFiles;
#[cfg(soma_internal_resource_probe)]
use crate::control::ControlClients;
#[cfg(soma_internal_resource_probe)]
use crate::process::JobRegistry;
#[cfg(soma_internal_resource_probe)]
use crate::runtime::IoResources;
use crate::runtime::NativeEndpoint;
#[cfg(soma_internal_resource_probe)]
use crate::runtime::census::{NativeResourceSnapshot, OwnerFamily, ResourceCensus, collect_after_owners};
#[cfg(soma_internal_resource_probe)]
use crate::runtime::flow::{DataEntryReceiver, DataEntrySender};
#[cfg(soma_internal_resource_probe)]
use crate::tty::Tty;

/// Descriptors passed over a peer socket as `SCM_RIGHTS`. Each one carries
/// its own witness from the moment the role acquires it -- a raw fd handed
/// to `proc_send`, or a descriptor `recvmsg` produced -- and keeps it
/// across every handover: a dispatch consumer that keeps one parks it in a
/// carrier of its own, so the count follows the descriptor rather than the
/// table that happens to name it.
#[cfg(soma_internal_resource_probe)]
pub(crate) const SCM_RIGHTS: OwnerFamily = OwnerFamily::new("scm-rights");

/// Post-owner census for the shutdown `after` record.
#[cfg(soma_internal_resource_probe)]
pub(crate) fn after_owners() -> NativeResourceSnapshot {
    collect_after_owners(&crate::app::driver::OWNER_FAMILIES)
}

/// Ordinary-build twin of the post-owner census for the shutdown `after` record.
#[cfg(not(soma_internal_resource_probe))]
pub(crate) fn after_owners() {}

/// Walk every owner family once, in the order a reader would follow the data:
/// the shared flow and resource table first, then the owners that hold payload.
///
/// Payload that has left a task rides its own witness from the moment it is
/// enqueued, so the transit family has nothing left to walk and only has to
/// declare that it reported. The bytes a task holds in its own locals are the
/// same story from the other side: no owner can reach into a running future,
/// so each local carrier witnesses itself and the transport-locals family also
/// only declares. A passed `SCM_RIGHTS` descriptor is the same story once
/// more: it rides a witness while it is in flight, and a dispatch consumer
/// that keeps one -- identification parking stdin or stdout on a client --
/// moves it into a carrier of its own rather than storing a plain number, so
/// that family only declares as well. The peer table belongs to the driver,
/// an endpoint, so it reports through `census_peers` at its place in the walk.
#[cfg(soma_internal_resource_probe)]
pub(crate) fn collect(
    core: &CoreState,
    resources: &IoResources,
    jobs: &JobRegistry,
    census_peers: impl FnOnce(&mut ResourceCensus),
    data: (&DataEntrySender, &DataEntryReceiver),
) -> NativeResourceSnapshot {
    let mut census = ResourceCensus::new(&crate::app::driver::OWNER_FAMILIES);

    census_flow(data, &mut census);
    crate::runtime::channel::census(&mut census);
    resources.census(&mut census);
    census_endpoints(core, &mut census);
    ControlClients::new(core.control_borrow()).census(&mut census);
    jobs.census(&mut census);
    ClientFiles::new(core.client_borrow()).census_client_files(&mut census);
    census_peers(&mut census);
    census_ttys(core, &mut census);
    census.cover(OwnerFamily::TRANSIT);
    census.cover(OwnerFamily::TRANSPORT_LOCALS);
    census.cover(SCM_RIGHTS);

    census.finish()
}

/// Control, pane and pipe endpoints, reached through the model owners that
/// hold them. A `-CC` control client shares one endpoint, visited only once.
#[cfg(soma_internal_resource_probe)]
fn census_endpoints(core: &CoreState, census: &mut ResourceCensus) {
    visit_owned_endpoints(core, |_, endpoint| {
        endpoint.census(census);
        false
    });
    census.cover(OwnerFamily::ENDPOINT);
}

/// Visits pane PTY and pipe endpoints before control read/write endpoints; `true` stops the walk.
/// The callback runs inside the owner's borrow and may touch only the endpoint it receives.
pub(crate) fn visit_owned_endpoints(
    core: &CoreState,
    mut visit: impl FnMut(EndpointOwner, &mut NativeEndpoint) -> bool,
) {
    let stopped = core
        .mux_borrow()
        .with_registry_and_pane_process_mut(|registry, processes| {
            for pane in registry.panes_mut() {
                let key = pane.model_key();
                let Some(record) = processes.get_mut(key) else { continue };
                let io = record.io_mut();
                if let Some(endpoint) = io.endpoint_mut()
                    && visit(EndpointOwner::Pane(key), endpoint)
                {
                    return true;
                }
                if let Some(endpoint) = io.pipe_endpoint_mut()
                    && visit(EndpointOwner::Pipe(key), endpoint)
                {
                    return true;
                }
            }
            false
        });
    if stopped {
        return;
    }
    let clients = core
        .client_borrow()
        .with_clients(|clients| clients.client_keys());
    for key in clients {
        let stopped = core
            .client_borrow()
            .with_clients(|clients| {
                let Some(state) = clients
                    .active_client(key)
                    .and_then(|_| {
                        core.control_borrow()
                            .store()
                            .state(key)
                    })
                else {
                    return false;
                };
                state.visit_endpoints(|endpoint| visit(EndpointOwner::Control(key), endpoint))
            });
        if stopped {
            return;
        }
    }
}

/// The receiver distinguishes queued facts from permits still held by a producer.
/// Task witnesses, not the JoinSet's unreaped slots, report live tasks.
#[cfg(soma_internal_resource_probe)]
fn census_flow(data: (&DataEntrySender, &DataEntryReceiver), census: &mut ResourceCensus) {
    let (sender, receiver) = data;
    sender.census(census, receiver.queued());
    census.cover(OwnerFamily::PUBLIC_FLOW);
}

/// Reports every retained client's terminal, including detached clients awaiting cleanup.
#[cfg(soma_internal_resource_probe)]
fn census_ttys(core: &CoreState, census: &mut ResourceCensus) {
    core.client_borrow()
        .with_clients(|clients| {
            for client in clients.clients() {
                client
                    .tty()
                    .census(census);
            }
        });
    census.cover(Tty::CENSUS_FAMILY);
}

#[cfg(test)]
mod tests {
    #[cfg(soma_internal_resource_probe)]
    mod ownership {
        use crate::client::file::FileScope;
        use crate::client::test_support as C;
        use crate::runtime::UnregisteredResource;
        use std::collections::VecDeque;
        use std::os::fd::OwnedFd;

        /// A pollable write hands its chunks to a task over a bounded channel, so what
        /// stays in the file's own backlog is exactly what the channel could not take
        /// yet -- and it is the file's to report. Nothing reported it before.
        ///
        /// `unwritten` is deliberately larger than the backlog here, because that is
        /// what it looks like in practice: it also spans the chunks the channel and
        /// the task are holding, each of which already answers for itself. Adding it
        /// on top would report those chunks a second time.
        #[cfg(soma_internal_resource_probe)]
        #[test]
        fn a_pollable_write_backlog_is_reported_once_and_unwritten_adds_nothing() {
            let runtime =
                crate::runtime::build_current_thread().expect("failed to build the file census runtime");
            let local = tokio::task::LocalSet::new();
            runtime.block_on(local.run_until(async {
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let mut state = crate::app::test_support::io_state(owner);
                let scope = FileScope::Role;
                let key = C::client_file_owners::insert_file(
                    core.client_borrow()
                        .files(),
                    scope,
                    9,
                );
                let start = state
                    .resource_snapshot()
                    .payload_bytes;

                let (endpoint, _peer) =
                    std::os::unix::net::UnixStream::pair().expect("failed to create a socket pair");
                endpoint
                    .set_nonblocking(true)
                    .expect("failed to make the file census endpoint nonblocking");
                let mut context = state.context();
                let io = context.io();
                let resource = io
                    .resources_mut()
                    .try_register(UnregisteredResource::fd(OwnedFd::from(endpoint)))
                    .expect("failed to register the file census endpoint");
                let source = io
                    .resources()
                    .source(resource)
                    .expect("the registered endpoint lost its epoch");
                let mut backlog = VecDeque::new();
                backlog.push_back(vec![b'w'; 48]);
                backlog.push_back(vec![b'w'; 16]);
                let owners = core
                    .client_borrow()
                    .files();
                let _receivers = C::client_file_owners::install_pollable_write(
                    owners,
                    key,
                    resource,
                    source,
                    backlog,
                    // Two more chunks are already with the channel and the task.
                    64 + 100,
                );

                let reported = state.resource_snapshot();
                assert_eq!(
                    reported.payload_bytes - start,
                    64,
                    "only the chunks the file still holds are its own to report"
                );
            }));
        }
    }

    #[cfg(soma_internal_resource_probe)]
    mod resource_census {
        use crate::app::test_support::clients::register_test_client;
        use crate::app::test_support::io_state;
        use crate::runtime::flow::TransportProgress;
        use crate::tty::driver::tty_output_channel;
        use crate::tty::test_support::{tty, tty_native};
        use std::mem;
        use std::rc::Rc;

        /// Given terminal-owned payload, when collected and released, then bytes and storage return to baseline.
        #[test]
        fn input_native_and_output_payload_are_counted_without_retaining_storage() {
            // Given
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let state = io_state(owner);
            let clients = core.client_borrow();
            let key = register_test_client(&core, b"census");
            let progress = Rc::new(TransportProgress::default());
            let (sender, _receiver) = tty_output_channel();
            clients.with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .unwrap();
                tty_native::connect_output(
                    client
                        .tty_mut()
                        .native_mut(),
                    sender,
                    Rc::clone(&progress),
                );
            });
            let baseline = state.resource_snapshot();
            // Without an installed process role, only the peer family is deliberately unreported.
            assert!(
                baseline
                    .fields()
                    .contains("coverage=peer faults=0"),
                "{}",
                baseline.fields()
            );

            // When
            let input = b"input-\xff";
            let output = b"output-\xfe";
            let mut lock = Vec::with_capacity(32);
            lock.extend_from_slice(b"lock-\xfd");
            let lock_bytes = lock.len();
            let lock_storage = lock.capacity();
            let input_storage = clients.with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .unwrap();
                let tty = client.tty_mut();
                tty.feed_input(input);
                tty::input_mut(tty).reserve(32);
                tty.native_mut()
                    .defer_lock(lock);
                assert!(tty::queue_output(tty, output, false));
                tty::input_mut(tty).capacity()
            });
            let sequence = progress
                .submit(13)
                .unwrap();
            let snapshot = state.resource_snapshot();

            // Then
            assert_eq!(
                snapshot.payload_bytes - baseline.payload_bytes,
                input.len() + lock_bytes + output.len() + 13
            );
            assert_eq!(
                snapshot.payload_storage - baseline.payload_storage,
                input_storage + lock_storage + output.len()
            );
            assert!(
                snapshot
                    .fields()
                    .contains("coverage=peer faults=0"),
                "{}",
                snapshot.fields()
            );
            clients.with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .unwrap();
                let tty = client.tty_mut();
                drop(mem::take(tty::input_mut(tty)));
                drop(
                    tty.native_mut()
                        .take_lock_command(),
                );
                assert_eq!(tty::clear_output(tty), output.len());
            });
            progress.retire(sequence);
            assert_eq!(state.resource_snapshot(), baseline);
        }
    }

    #[cfg(soma_internal_resource_probe)]
    mod owner {
        use super::super::*;
        use crate::app::driver::IoState;
        use crate::runtime::flow::IoTaskExit;
        use crate::runtime::{IoTaskKind, NativeEndpoint, TaskMetadata, build_current_thread};
        use rustix::pipe::{PipeFlags, fcntl_setpipe_size, pipe_with};
        use tokio::task::LocalSet;

        fn baseline() -> NativeResourceSnapshot {
            ResourceCensus::new(&crate::app::driver::OWNER_FAMILIES).finish()
        }

        /// A shared flow census follows the receiver's queue, without consuming its facts.
        #[tokio::test(flavor = "current_thread")]
        async fn shared_flow_reports_the_real_receiver_queue() {
            use crate::runtime::flow::{ResourceFlowProducer, TryDataEntry, data_entry};

            let (sender, mut receiver) = data_entry();
            let mut producer =
                ResourceFlowProducer::new(crate::runtime::test_support::source(1, 1), sender.clone());
            producer
                .report_write(7)
                .await
                .unwrap();
            let mut census = ResourceCensus::new(&crate::app::driver::OWNER_FAMILIES);
            census_flow((&sender, &receiver), &mut census);
            let snapshot = census.finish();
            assert_eq!(snapshot.msg_queued, 1);
            assert_eq!(snapshot.msg_reserved, 0);
            assert_eq!(snapshot.faults, 0);
            assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Ready(_)));

            let mut census = ResourceCensus::new(&crate::app::driver::OWNER_FAMILIES);
            census_flow((&sender, &receiver), &mut census);
            let snapshot = census.finish();
            assert_eq!(snapshot.msg_queued, 0);
            assert_eq!(snapshot.msg_reserved, 0);
            assert_eq!(snapshot.faults, 0);
        }

        /// Contributor order is not observable from commutative totals; pin the assembly, not a new hook.
        #[test]
        fn full_census_contributor_order_finishes_with_lifetime_witnesses() {
            let source = include_str!("resource_census.rs");
            let (_, body) = source
                .split_once("pub(crate) fn collect(")
                .unwrap();
            let (body, _) = body
                .split_once("/// Control, pane and pipe endpoints")
                .unwrap();
            let stages = [
                "census_flow(",
                "crate::runtime::channel::census(",
                ".census(&mut census)",
                "census_endpoints(",
                "ControlClients::new(core.control_borrow())",
                "jobs.census(",
                "ClientFiles::new(core.client_borrow())",
                "census_peers(",
                "census_ttys(",
                "OwnerFamily::TRANSIT",
                "OwnerFamily::TRANSPORT_LOCALS",
                "SCM_RIGHTS",
                "census.finish()",
            ];
            let mut rest = body;
            for stage in stages {
                rest = rest
                    .split_once(stage)
                    .unwrap_or_else(|| panic!("missing or reordered {stage}"))
                    .1;
            }
        }

        /// A refused endpoint chunk must be counted once across owner channels and witnesses.
        #[test]
        fn an_endpoint_chunk_is_reported_once_wherever_it_currently_sits() {
            let runtime = build_current_thread().expect("failed to build the census test runtime");
            let local = LocalSet::new();
            runtime.block_on(local.run_until(async {
                let (_reader, writer) = pipe_with(PipeFlags::NONBLOCK).expect("failed to create a pipe");
                fcntl_setpipe_size(&writer, 4096).expect("failed to size the census test pipe");
                while rustix::io::write(&writer, b"x").is_ok() {}

                let start = write_path_report(None);
                let mut state = crate::app::test_support::io_state(crate::app::core::test_support::test_core());
                let mut endpoint = NativeEndpoint::create(writer, false, true);
                let mut context = state.context();
                let (resources, ready) = context
                    .io()
                    .resources_and_endpoint_ready();
                endpoint.open(resources, ready);

                let chunk = vec![b'e'; 1024];
                endpoint.write(&chunk);
                assert_eq!(
                    endpoint.pending_write_bytes(),
                    chunk.len(),
                    "the upstream buffer length must still span the whole chunk"
                );
                let queued = write_path_report(Some((&mut state, &endpoint)));
                assert_eq!(
                    queued.payload_bytes - start.payload_bytes,
                    chunk.len(),
                    "a queued chunk is reported once"
                );
                assert_eq!(queued.registrations, start.registrations + 1);
                assert_eq!(queued.leases, start.leases);
                assert_eq!(queued.faults, 0);

                for _ in 0..256 {
                    let serviced = endpoint.service();
                    assert_eq!(serviced, [None, None], "a full pipe took output");
                    tokio::task::yield_now().await;
                }
                let refused = write_path_report(Some((&mut state, &endpoint)));
                assert_eq!(
                    refused.payload_bytes - start.payload_bytes,
                    chunk.len(),
                    "a refused chunk was counted twice or dropped"
                );
                assert_eq!(refused.faults, 0);

                drop(endpoint);
                drop(state);
                assert_eq!(baseline().payload_bytes, start.payload_bytes);
                assert_eq!(baseline().registrations, start.registrations);
                assert_eq!(baseline().faults, 0);
            }));
        }

        /// Cross-check leases against tracked tasks while counting endpoint output and channel payload.
        fn write_path_report(state: Option<(&mut IoState, &NativeEndpoint)>) -> NativeResourceSnapshot {
            let mut census = ResourceCensus::new(&crate::app::driver::OWNER_FAMILIES);
            if let Some((state, endpoint)) = state {
                endpoint.census(&mut census);
                let mut context = state.context();
                context
                    .io()
                    .resources()
                    .census(&mut census);
            }
            crate::runtime::channel::census(&mut census);
            census.finish()
        }

        #[test]
        fn shutdown_records_real_before_joined_and_after_owner_drop_boundaries() {
            use crate::app::driver::{RoleDriver, run_role};
            use crate::resource_probe::record_shutdown_completed;
            use std::os::unix::net::UnixStream;

            crate::resource_probe::test_support::with_resource_probe_trace("shutdown", |path| {
                run_role(|| async {
                    let mut driver = RoleDriver::start(crate::app::core::test_support::test_core()).unwrap();
                    let (stream, _peer) = UnixStream::pair().unwrap();
                    let mut endpoint = NativeEndpoint::create(stream.into(), false, false);
                    let mut context = driver.io_context();
                    let (resources, ready) = context
                        .io()
                        .resources_and_endpoint_ready();
                    endpoint.open(resources, ready);
                    let source = endpoint
                        .source()
                        .unwrap();
                    let spawned = driver.try_spawn_io_task(
                        TaskMetadata::new(source, IoTaskKind::Pollable),
                        std::future::pending::<IoTaskExit>(),
                    );
                    assert!(spawned.is_ok(), "pollable endpoint task was not admitted");
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                    drop(endpoint);
                    drop(driver);
                    record_shutdown_completed(after_owners);
                })
                .unwrap();
                let text = std::fs::read_to_string(path).unwrap();
                let lines = text
                    .lines()
                    .collect::<Vec<_>>();
                assert_eq!(lines.len(), 3, "{text}");
                assert!(lines[0].contains("phase=before tasks_live=1 join_debt=1"), "{text}");
                assert!(lines[1].contains("phase=joined tasks_live=0 join_debt=0"), "{text}");
                assert!(lines[1].contains("roots=1"), "joined must retain the owner root: {text}");
                assert!(
                    lines[2].contains(
                        "phase=after tasks_live=0 join_debt=0 roots=0 owned_fds=0 registrations=0 leases=0"
                    ),
                    "{text}"
                );
                assert!(!lines[2].contains("coverage=complete"), "{text}");
            });
        }
    }

    /// Given shared or separate control directions, when owners are visited, then each endpoint is visited once.
    #[test]
    fn shared_endpoint_is_visited_once() {
        use crate::app::core::test_support::test_core;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::app::endpoint_owner::EndpointOwner;
        use crate::app::test_support::control::queued_client;
        use crate::app::test_support::receive_input;
        use crate::control::test_support as C;
        use crate::control::test_support::transport::ControlEndpoint;
        use std::os::unix::net::UnixStream;

        run_role(|| async {
            let core = test_core();
            let root = core.shared_state();
            let key = queued_client(&root);
            let mut driver = RoleDriver::start(core).expect("test driver");
            for shared in [true, false] {
                // Given
                let (read_socket, mut read_peer) = UnixStream::pair().expect("control read socket");
                let (write_socket, mut write_peer) = UnixStream::pair().expect("control write socket");
                let read = ControlEndpoint::new(read_socket.into(), true, shared);
                let write = if shared {
                    read.clone()
                } else {
                    ControlEndpoint::new(write_socket.into(), true, true)
                };
                receive_input(&mut driver, |edit| edit(&mut read.borrow_mut()), &mut read_peer, b"read").await;
                if !shared {
                    receive_input(&mut driver, |edit| edit(&mut write.borrow_mut()), &mut write_peer, b"write")
                        .await;
                    write
                        .borrow_mut()
                        .set_read_enabled(false);
                }
                let store = root
                    .control_borrow()
                    .store();
                C::control_state::install_endpoints(
                    &mut store
                        .state_mut(key)
                        .expect("control state"),
                    Some(read),
                    write,
                );
                // When
                let mut visited = Vec::new();
                crate::app::resource_census::visit_owned_endpoints(&root, |owner, endpoint| {
                    assert_eq!(owner, EndpointOwner::Control(key));
                    visited.push(
                        endpoint
                            .ingress()
                            .to_vec(),
                    );
                    false
                });

                // Then
                let expected: Vec<Vec<u8>> = if shared {
                    vec![b"read".to_vec()]
                } else {
                    vec![b"read".to_vec(), b"write".to_vec()]
                };
                assert_eq!(visited, expected, "shared={shared}");
                let mut stopped = 0;
                crate::app::resource_census::visit_owned_endpoints(&root, |_, _| {
                    stopped += 1;
                    true
                });
                assert_eq!(stopped, 1, "visitor ignored its stop result");
            }
            driver
                .shutdown()
                .await
                .expect("test shutdown");
        })
        .expect("test runtime");
    }
}
