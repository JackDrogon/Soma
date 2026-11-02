//! App-owned assembly of the native resource census.

#[cfg(soma_internal_resource_probe)]
use soma_client::file::client_files::ClientFiles;
#[cfg(soma_internal_resource_probe)]
use soma_control::control_clients::ControlClients;
#[cfg(soma_internal_resource_probe)]
use soma_job::job_registry::JobRegistry;
#[cfg(soma_internal_resource_probe)]
use soma_runtime::census::native_resource_snapshot::NativeResourceSnapshot;
#[cfg(soma_internal_resource_probe)]
use soma_runtime::census::resource_census::OwnerFamily;
#[cfg(soma_internal_resource_probe)]
use soma_runtime::census::resource_census::ResourceCensus;
#[cfg(soma_internal_resource_probe)]
use soma_runtime::census::resource_census::collect_after_owners;
#[cfg(soma_internal_resource_probe)]
use soma_runtime::flow::data_entry_receiver::DataEntryReceiver;
#[cfg(soma_internal_resource_probe)]
use soma_runtime::flow::data_entry_sender::DataEntrySender;
#[cfg(soma_internal_resource_probe)]
use soma_runtime::io_resources::io_resources::IoResources;
use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
#[cfg(soma_internal_resource_probe)]
use soma_tty::client_tty::tty::Tty;

use crate::core::CoreState;
use crate::endpoint_owner::EndpointOwner;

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
    collect_after_owners(&crate::driver::OWNER_FAMILIES)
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
    let mut census = ResourceCensus::new(&crate::driver::OWNER_FAMILIES);

    census_flow(data, &mut census);
    soma_runtime::channel::ledger::census(&mut census);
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

/// Control endpoints and pane stream payload share the endpoint family.
/// A `-CC` control client shares one endpoint, visited only once.
#[cfg(soma_internal_resource_probe)]
fn census_endpoints(core: &CoreState, census: &mut ResourceCensus) {
    visit_owned_endpoints(core, |_, endpoint| {
        endpoint.census(census);
        false
    });
    let (bytes, capacity) = core
        .io()
        .payload();
    census.add_payload(bytes, capacity);
    census.cover(OwnerFamily::ENDPOINT);
}

/// Visits control read/write endpoints once each; `true` stops the walk.
/// The callback runs inside the owner's borrow and may touch only the endpoint it receives.
pub(crate) fn visit_owned_endpoints(
    core: &CoreState,
    mut visit: impl FnMut(EndpointOwner, &mut NativeEndpoint) -> bool,
) {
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
            use std::os::fd::AsRawFd;
            use std::os::unix::net::UnixStream;

            use rustix::pipe::{PipeFlags, pipe_with};
            use soma_client::file::client_file_registry::FileScope;
            use soma_client::file::client_files::ClientFiles;
            use soma_client::file::file_operations;
            use soma_runtime::runtime_startup;
            use soma_tmux_ipc::frame::FrameHeader;
            use soma_tmux_ipc::message::file::{WriteData, WriteOpen};
            use soma_tmux_ipc::message_type::PROTOCOL_VERSION;
            use soma_tmux_ipc::outgoing::Outgoing;
            use soma_tmux_transport::peer_message::PeerMessage;
            use tokio::task::LocalSet;

            use crate::core::test_support;
            use crate::test_fixtures;

            fn received(message: Outgoing) -> PeerMessage {
                test_fixtures::received_message(
                    FrameHeader {
                        message_type: u32::from(message.message_type()),
                        encoded_len: 0,
                        peer_id: PROTOCOL_VERSION,
                        process_id: 0,
                    },
                    message.payload(),
                    None,
                )
            }

            let runtime =
                runtime_startup::build_current_thread().expect("failed to build the file census runtime");
            let local = LocalSet::new();
            runtime.block_on(local.run_until(async {
                let owner = test_support::test_core();
                let core = owner.shared_state();
                let mut state = test_fixtures::io_state(owner);
                let (_reader, writer) = pipe_with(PipeFlags::NONBLOCK).unwrap();
                let path = format!("/proc/self/fd/{}", writer.as_raw_fd());
                let (socket, _peer) = UnixStream::pair().unwrap();
                let (mut context, peers) = state.context_and_peers();
                let peer = peers
                    .add_peer_fd(
                        socket.into(),
                        context
                            .io()
                            .resources_mut(),
                    )
                    .unwrap();
                let open = received(
                    WriteOpen {
                        stream: 9,
                        fd: -1,
                        flags: 0,
                        path: Some(path.as_bytes()),
                    }
                    .encode(),
                );
                let events = context.file_events();
                file_operations::file_write_open(
                    core.client_borrow(),
                    context.io(),
                    events,
                    &peer,
                    &open,
                    false,
                    false,
                    false,
                    file_operations::spawn_file_task,
                );
                assert_eq!(
                    ClientFiles::new(core.client_borrow())
                        .keys(FileScope::Role)
                        .len(),
                    1
                );

                // Fill the real bounded channel without polling its task; subsequent chunks remain file-owned.
                let queued = received(
                    WriteData {
                        stream: 9,
                        data: &[b'q'; 100],
                    }
                    .encode(),
                );
                file_operations::file_write_data(core.client_borrow(), context.io(), &queued);
                for _ in 1..32 {
                    let empty = received(
                        WriteData {
                            stream: 9,
                            data: &[],
                        }
                        .encode(),
                    );
                    file_operations::file_write_data(core.client_borrow(), context.io(), &empty);
                }
                let start = state
                    .resource_snapshot()
                    .payload_bytes;
                let mut context = state.context();
                for chunk in [vec![b'w'; 48], vec![b'w'; 16]] {
                    let message = received(
                        WriteData {
                            stream: 9,
                            data: &chunk,
                        }
                        .encode(),
                    );
                    file_operations::file_write_data(core.client_borrow(), context.io(), &message);
                }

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
        /// Pane streams keep their queued bytes and capacity in the endpoint family after migration.
        #[test]
        fn resource_table_payload_is_counted_until_its_handle_drops() {
            use std::os::unix::net::UnixStream;

            use soma_resource::kind::Fd;
            use soma_runtime::census::resource_census::ResourceCensus;
            use soma_runtime::runtime_startup;
            use soma_runtime::stream::fd_stream::FdStream;

            use crate::core::test_support;
            use crate::driver::OWNER_FAMILIES;
            use crate::resource_census;

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let root = test_support::test_core();
            let (socket, _peer) = UnixStream::pair().unwrap();
            let io = root.io();
            let handle = io.open::<Fd>(Box::new(FdStream::new(socket.into()).unwrap()));
            io.port(handle.reference())
                .write(b"queued pane payload");
            let payload = io.payload();
            let mut census = ResourceCensus::new(&OWNER_FAMILIES);
            resource_census::census_endpoints(&root, &mut census);
            let snapshot = census.finish();
            assert_eq!((snapshot.payload_bytes, snapshot.payload_storage), payload);
            assert_eq!(snapshot.payload_bytes, b"queued pane payload".len());

            drop(handle);
            let mut census = ResourceCensus::new(&OWNER_FAMILIES);
            resource_census::census_endpoints(&root, &mut census);
            let snapshot = census.finish();
            assert_eq!((snapshot.payload_bytes, snapshot.payload_storage), (0, 0));
        }

        /// Given terminal-owned payload, when collected and released, then bytes and storage return to baseline.
        #[test]
        fn input_native_and_output_payload_are_counted_without_retaining_storage() {
            use std::mem;
            use std::os::unix::net::UnixStream;

            use soma_cell::geometry::Size;
            use soma_runtime::io_resources::io_resources::UnregisteredResource;
            use soma_runtime::runtime_startup;
            use soma_tty::client_tty::tty_command_context::TtyOutputCommand;

            use crate::core::test_support;
            use crate::test_fixtures::clients::register_test_client;
            use crate::test_fixtures::io_state;

            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = test_support::test_core();
            let core = owner.shared_state();
            let mut state = io_state(owner);
            let clients = core.client_borrow();
            let key = register_test_client(&core, b"census");
            let (socket, _peer) = UnixStream::pair().unwrap();
            let mut context = state.context();
            let resources = context
                .io()
                .resources_mut();
            let resource = resources
                .try_register(UnregisteredResource::fd(socket.into()))
                .unwrap();
            let source = resources
                .source(resource)
                .unwrap();
            let progress = resources
                .transport_progress(resource)
                .unwrap();
            clients.with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .unwrap();
                client
                    .tty_mut()
                    .native_mut()
                    .register(source, progress.clone());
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
                tty.key_decoder_parts()
                    .3
                    .reserve(32);
                tty.native_mut()
                    .defer_lock(lock);
                tty.key_decoder_parts()
                    .3
                    .capacity()
            });
            clients
                .output()
                .send(key, TtyOutputCommand::Bytes(output));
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
                drop(mem::take(
                    tty.key_decoder_parts()
                        .3,
                ));
                drop(
                    tty.native_mut()
                        .take_lock_command(),
                );
                // The public backpressure path releases the real output backlog.
                tty.set_size(Size::default(), tty.cell_pixels());
            });
            assert_eq!(
                clients
                    .output()
                    .send(key, TtyOutputCommand::Block),
                1
            );
            progress.retire(sequence);
            assert_eq!(state.resource_snapshot(), baseline);
        }
    }

    #[cfg(soma_internal_resource_probe)]
    mod owner {
        use rustix::pipe::{PipeFlags, fcntl_setpipe_size, pipe_with};
        use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
        use soma_runtime::runtime_startup::build_current_thread;
        use tokio::task::LocalSet;

        use super::super::*;
        use crate::driver::IoState;

        fn baseline() -> NativeResourceSnapshot {
            ResourceCensus::new(&crate::driver::OWNER_FAMILIES).finish()
        }

        /// A shared flow census follows the receiver's queue, without consuming its facts.
        #[tokio::test(flavor = "current_thread")]
        async fn shared_flow_reports_the_real_receiver_queue() {
            use std::os::fd::OwnedFd;

            use soma_runtime::flow::data_entry_receiver::{TryDataEntry, data_entry};
            use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
            use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};

            // A real registered resource supplies the producer's identity and epoch.
            let (socket, _peer) =
                std::os::unix::net::UnixStream::pair().expect("failed to create a socket pair");
            let mut resources = IoResources::default();
            let resource = resources
                .try_register(UnregisteredResource::fd(OwnedFd::from(socket)))
                .expect("failed to register the flow resource");
            let source = resources
                .source(resource)
                .expect("the registered resource lost its epoch");
            let (sender, mut receiver) = data_entry();
            let mut producer = ResourceFlowProducer::new(source, sender.clone());
            producer
                .report_write(7)
                .await
                .unwrap();
            let mut census = ResourceCensus::new(&crate::driver::OWNER_FAMILIES);
            census_flow((&sender, &receiver), &mut census);
            let snapshot = census.finish();
            assert_eq!(snapshot.msg_queued, 1);
            assert_eq!(snapshot.msg_reserved, 0);
            assert_eq!(snapshot.faults, 0);
            assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Ready(_)));

            let mut census = ResourceCensus::new(&crate::driver::OWNER_FAMILIES);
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
                .split_once("/// Control endpoints and pane stream payload")
                .unwrap();
            let stages = [
                "census_flow(",
                "soma_runtime::channel::ledger::census(",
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
                let mut state = crate::test_fixtures::io_state(crate::core::test_support::test_core());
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
            let mut census = ResourceCensus::new(&crate::driver::OWNER_FAMILIES);
            if let Some((state, endpoint)) = state {
                endpoint.census(&mut census);
                let mut context = state.context();
                context
                    .io()
                    .resources()
                    .census(&mut census);
            }
            soma_runtime::channel::ledger::census(&mut census);
            census.finish()
        }

        #[test]
        fn shutdown_records_real_before_joined_and_after_owner_drop_boundaries() {
            use std::os::unix::net::UnixStream;
            use std::{env, fs, process};

            use soma_resource_probe::recorder::imp;
            use soma_runtime::flow::core_flow_state::IoTaskExit;
            use soma_runtime::io_resources::io_resources::{IoTaskKind, TaskMetadata};
            use soma_test_harness::child_test::{self, ChildTest};

            use crate::core::test_support;
            use crate::driver::{RoleDriver, run_role};

            const CHILD: &str = "SOMA_SHUTDOWN_TRACE_CHILD";
            if env::var_os(CHILD).is_none() {
                let directory = child_test::repo_root().join("_ref/tmp");
                let path = directory.join(format!("shutdown-trace-{}.log", process::id()));
                ChildTest::new("resource_census::tests::owner::shutdown_records_real_before_joined_and_after_owner_drop_boundaries")
                    .env(CHILD, "1")
                    .env("SOMA_INTERNAL_RESOURCE_PROBE_FILE", &path)
                    .current_dir(directory)
                    .run();
                fs::remove_file(path).unwrap();
                return;
            }
            assert_eq!(
                imp::answer_request(b"__soma-resource-probe-v1 reset lifecycle", || {}, after_owners),
                Some("%soma-resource-probe-v1 kind=reset schema=1 scenario=lifecycle".to_owned())
            );
            run_role(|| async {
                let mut driver = RoleDriver::start(test_support::test_core()).unwrap();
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
                imp::record_shutdown_completed(after_owners);
            })
            .unwrap();
            let path = env::var_os("SOMA_INTERNAL_RESOURCE_PROBE_FILE").unwrap();
            let text = fs::read_to_string(path).unwrap();
            let lines = text
                .lines()
                .filter(|line| line.contains("kind=shutdown"))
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
        }
    }

    /// Given shared or separate control directions, when owners are visited, then each endpoint is visited once.
    #[test]
    fn shared_endpoint_is_visited_once() {
        use std::os::unix::net::UnixStream;

        use soma_client::client_flags::ClientFlags;
        use soma_client::client_messages::ClientIdentify;
        use soma_control::control_clients::ControlClients;
        use soma_runtime::witness::descriptor::Descriptor;

        use crate::core::test_support::test_core;
        use crate::driver::run_role;
        use crate::endpoint_owner::EndpointOwner;
        use crate::resource_census;
        use crate::test_fixtures::clients::register_test_client_with_flags;

        run_role(|| async {
            for shared in [true, false] {
                let root = test_core();
                let flags = if shared {
                    ClientFlags::CONTROL | ClientFlags::CONTROL_CONTROL
                } else {
                    ClientFlags::CONTROL
                };
                let key = register_test_client_with_flags(&root, b"census", flags);
                // Given
                let (read_socket, _read_peer) = UnixStream::pair().expect("control read socket");
                let (write_socket, _write_peer) = UnixStream::pair().expect("control write socket");
                let identify = ClientIdentify::new(root.client_borrow(), key);
                identify.stdin(Some(Descriptor::owned(read_socket.into())));
                identify.stdout(Some(Descriptor::owned(write_socket.into())));
                ControlClients::new(root.control_borrow())
                    .context(key)
                    .start();
                // When
                let mut visited = 0;
                resource_census::visit_owned_endpoints(&root, |owner, _| {
                    assert_eq!(owner, EndpointOwner::Control(key));
                    visited += 1;
                    false
                });

                // Then
                assert_eq!(visited, if shared { 1 } else { 2 }, "shared={shared}");
                let mut stopped = 0;
                resource_census::visit_owned_endpoints(&root, |_, _| {
                    stopped += 1;
                    true
                });
                assert_eq!(stopped, 1, "visitor ignored its stop result");
            }
        })
        .expect("test runtime");
    }
}
