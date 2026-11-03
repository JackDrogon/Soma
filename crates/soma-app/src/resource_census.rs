//! App-owned assembly of the native resource census.

#[cfg(soma_internal_resource_probe)]
use soma_client::file::client_files::ClientFiles;
#[cfg(soma_internal_resource_probe)]
use soma_control::control_clients::ControlClients;
#[cfg(soma_internal_resource_probe)]
use soma_job::job_registry::JobRegistry;
#[cfg(soma_internal_resource_probe)]
use soma_resource_probe::census::native_resource_snapshot::NativeResourceSnapshot;
#[cfg(soma_internal_resource_probe)]
use soma_resource_probe::census::resource_census::{OwnerFamily, ResourceCensus};
#[cfg(soma_internal_resource_probe)]
use soma_tmux_transport::peers::Peers;
#[cfg(soma_internal_resource_probe)]
use soma_tty::client_tty::tty::Tty;
#[cfg(soma_internal_resource_probe)]
use soma_turn::task_census;

#[cfg(soma_internal_resource_probe)]
use crate::core::CoreState;

/// Completeness contract for every role census, in stable coverage-bit and report order.
#[cfg(soma_internal_resource_probe)]
pub(crate) const OWNER_FAMILIES: [OwnerFamily; 8] = [
    STREAMS,
    TASKS,
    CONTROL,
    JobRegistry::CENSUS_FAMILY,
    ClientFiles::CENSUS_FAMILY,
    Peers::CENSUS_FAMILY,
    Tty::CENSUS_FAMILY,
    SCM_RIGHTS,
];

/// Streams and their retained buffers in the role's shared resource table.
#[cfg(soma_internal_resource_probe)]
const STREAMS: OwnerFamily = OwnerFamily::new("streams");

/// Task futures still alive on the role thread, as counted by the scheduler.
#[cfg(soma_internal_resource_probe)]
const TASKS: OwnerFamily = OwnerFamily::new("tasks");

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
    let mut census = ResourceCensus::new(&OWNER_FAMILIES);
    census_tasks(&mut census);
    census.finish()
}

/// Ordinary-build twin of the post-owner census for the shutdown `after` record.
#[cfg(not(soma_internal_resource_probe))]
pub(crate) fn after_owners() {}

/// Walk every owner family once: streams and tasks, then the owners holding domain payload.
/// Passed descriptors carry their own witnesses across handoffs, so `SCM_RIGHTS` only declares coverage.
/// The driver lends its peer table through `census_peers` at that family's place in the walk.
#[cfg(soma_internal_resource_probe)]
pub(crate) fn collect(
    core: &CoreState,
    jobs: &JobRegistry,
    census_peers: impl FnOnce(&mut ResourceCensus),
) -> NativeResourceSnapshot {
    let mut census = ResourceCensus::new(&OWNER_FAMILIES);

    census_streams(core, &mut census);
    census_tasks(&mut census);
    census_control(core, &mut census);
    jobs.census(&mut census);
    ClientFiles::new(core.client_borrow()).census_client_files(&mut census);
    census_peers(&mut census);
    census_ttys(core, &mut census);
    census.cover(SCM_RIGHTS);

    census.finish()
}

/// Every stream shares the role's resource table, which reports entries and retained payload together.
#[cfg(soma_internal_resource_probe)]
fn census_streams(core: &CoreState, census: &mut ResourceCensus) {
    let mux = core.mux_borrow();
    let io = mux
        .streams()
        .io();
    let (bytes, capacity) = io.payload();
    census.add_streams(io.stream_count());
    census.add_payload(bytes, capacity);
    census.cover(STREAMS);
}

/// Counts futures rather than scope handles, including tasks whose cancellation is still pending.
#[cfg(soma_internal_resource_probe)]
fn census_tasks(census: &mut ResourceCensus) {
    census.add_live_tasks(task_census::live_tasks());
    census.cover(TASKS);
}

/// Control clients: reply lines queued in blocks and notifications held back behind an open guard block.
/// Neither has reached an output stream yet, so neither is part of the streams family's backlog.
#[cfg(soma_internal_resource_probe)]
pub(crate) const CONTROL: OwnerFamily = OwnerFamily::new("control");

/// Counts control payload not yet handed to an output.
#[cfg(soma_internal_resource_probe)]
fn census_control(core: &CoreState, census: &mut ResourceCensus) {
    let (bytes, storage) = ControlClients::new(core.control_borrow()).owned_payload();
    census.add_payload(bytes, storage);
    census.cover(CONTROL);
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
        /// A file write's chunks go straight into the role's resource table, where the streams family
        /// reports them; the file itself holds none of them, so each chunk is reported exactly once.
        #[cfg(soma_internal_resource_probe)]
        #[test]
        fn file_write_chunks_are_reported_once_by_the_resource_table() {
            use std::os::fd::AsRawFd;
            use std::os::unix::net::UnixStream;

            use rustix::pipe::{PipeFlags, pipe_with};
            use soma_client::file::client_file_registry::FileScope;
            use soma_client::file::client_files::ClientFiles;
            use soma_client::file::local_files::LocalFiles;
            use soma_runtime::runtime_startup;
            use soma_tmux_ipc::frame::FrameHeader;
            use soma_tmux_ipc::message::file::{WriteData, WriteOpen};
            use soma_tmux_ipc::message_type::PROTOCOL_VERSION;
            use soma_tmux_ipc::outgoing::Outgoing;
            use soma_tmux_transport::peer_message::PeerMessage;
            use tokio::task::LocalSet;

            use crate::core::test_support;
            use crate::driver::RoleDriver;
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
                let mut driver = RoleDriver::start(owner).unwrap();
                let (_reader, writer) = pipe_with(PipeFlags::NONBLOCK).unwrap();
                let path = format!("/proc/self/fd/{}", writer.as_raw_fd());
                let (socket, _peer) = UnixStream::pair().unwrap();
                let sender = driver
                    .peers_mut()
                    .add_peer_fd(socket.into())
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
                LocalFiles::new(core.client_borrow()).write_open(&sender, &open, false, false);
                assert_eq!(
                    ClientFiles::new(core.client_borrow())
                        .keys(FileScope::Role)
                        .len(),
                    1
                );
                let start = driver
                    .io_state()
                    .resource_snapshot()
                    .payload_bytes;

                // When: no I/O loop runs, so every chunk stays queued in the table.
                for chunk in [vec![b'w'; 48], vec![b'w'; 16]] {
                    let message = received(
                        WriteData {
                            stream: 9,
                            data: &chunk,
                        }
                        .encode(),
                    );
                    LocalFiles::new(core.client_borrow()).write_data(&message);
                }

                // Then
                let reported = driver
                    .io_state()
                    .resource_snapshot();
                assert_eq!(reported.payload_bytes - start, 64, "each queued chunk is reported exactly once");
            }));
        }
    }

    #[cfg(soma_internal_resource_probe)]
    mod resource_census {
        /// Pane streams keep their queued bytes and capacity in the streams family.
        #[test]
        fn resource_table_payload_is_counted_until_its_handle_drops() {
            use std::os::unix::net::UnixStream;

            use soma_resource::kind::Fd;
            use soma_resource_probe::census::resource_census::ResourceCensus;
            use soma_runtime::runtime_startup;
            use soma_runtime::stream::fd_stream::FdStream;

            use crate::core::test_support;
            use crate::resource_census;
            use crate::resource_census::OWNER_FAMILIES;

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let root = test_support::test_core();
            let (socket, _peer) = UnixStream::pair().unwrap();
            let mux = root.mux_borrow();
            let io = mux
                .streams()
                .io();
            let baseline = io.stream_count();
            let handle = io.open::<Fd>(Box::new(FdStream::new(socket.into()).unwrap()));
            io.port(handle.reference())
                .write(b"queued pane payload");
            let payload = io.payload();
            let mut census = ResourceCensus::new(&OWNER_FAMILIES);
            resource_census::census_streams(&root, &mut census);
            let snapshot = census.finish();
            assert_eq!((snapshot.payload_bytes, snapshot.payload_storage), payload);
            assert_eq!(snapshot.payload_bytes, b"queued pane payload".len());
            assert_eq!(snapshot.streams, baseline + 1);

            drop(handle);
            let mut census = ResourceCensus::new(&OWNER_FAMILIES);
            resource_census::census_streams(&root, &mut census);
            let snapshot = census.finish();
            assert_eq!((snapshot.payload_bytes, snapshot.payload_storage), (0, 0));
            assert_eq!(snapshot.streams, baseline);
        }

        /// Given terminal-owned payload, when collected and released, then bytes and storage return to baseline.
        #[test]
        fn input_native_and_output_payload_are_counted_without_retaining_storage() {
            use std::mem;
            use std::os::unix::net::UnixStream;

            use soma_cell::geometry::Size;
            use soma_resource::kind::Tty;
            use soma_runtime::runtime_startup;
            use soma_tty::client_tty::tty_command_context::TtyOutputCommand;

            use crate::core::test_support;
            use crate::test_fixtures::clients::register_test_client;
            use crate::test_fixtures::{io_state, open_stream};

            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = test_support::test_core();
            let core = owner.shared_state();
            let state = io_state(owner);
            let clients = core.client_borrow();
            let key = register_test_client(&core, b"census");
            let (socket, _peer) = UnixStream::pair().unwrap();
            let stream = open_stream::<Tty>(&core, socket.into());
            clients.with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .unwrap();
                client
                    .tty_mut()
                    .native_mut()
                    .register(stream);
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
            let snapshot = state.resource_snapshot();

            // Then
            assert_eq!(snapshot.payload_bytes - baseline.payload_bytes, input.len() + lock_bytes + output.len());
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
            assert_eq!(state.resource_snapshot(), baseline);
        }
    }

    #[cfg(soma_internal_resource_probe)]
    mod owner {
        /// Contributor order is not observable from commutative totals; pin the assembly, not a new hook.
        #[test]
        fn full_census_contributor_order_finishes_with_lifetime_witnesses() {
            let source = include_str!("resource_census.rs");
            let (_, body) = source
                .split_once("pub(crate) fn collect(")
                .unwrap();
            let (body, _) = body
                .split_once("/// Every stream shares the role's resource table")
                .unwrap();
            let stages = [
                "census_streams(",
                "census_tasks(",
                "census_control(",
                "jobs.census(",
                "ClientFiles::new(core.client_borrow())",
                "census_peers(",
                "census_ttys(",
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

        #[test]
        fn shutdown_records_real_before_and_after_owner_drop_boundaries() {
            use std::os::unix::net::UnixStream;
            use std::{env, fs, process};

            use soma_resource::kind::Fd;
            use soma_resource_probe::recorder::imp;
            use soma_test_harness::child_test::{self, ChildTest};
            use soma_turn::scope::Scope;

            use crate::core::test_support;
            use crate::driver::{RoleDriver, run_role};
            use crate::phases::ENDPOINT;
            use crate::resource_census::after_owners;
            use crate::test_fixtures;

            const CHILD: &str = "SOMA_SHUTDOWN_TRACE_CHILD";
            if env::var_os(CHILD).is_none() {
                let directory = child_test::repo_root().join("_ref/tmp");
                let path = directory.join(format!("shutdown-trace-{}.log", process::id()));
                ChildTest::new("resource_census::tests::owner::shutdown_records_real_before_and_after_owner_drop_boundaries")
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
                let owner = test_support::test_core();
                let core = owner.shared_state();
                let mut driver = RoleDriver::start(owner).unwrap();
                let baseline = driver
                    .io_state()
                    .resource_snapshot();
                let (stream, _peer) = UnixStream::pair().unwrap();
                let handle = test_fixtures::open_stream::<Fd>(&core, stream.into());
                let mut scope = Scope::default();
                core.spawner()
                    .spawn_io_loop(
                        &mut scope,
                        "census-stream",
                        ENDPOINT,
                        handle
                            .port()
                            .unwrap()
                            .io_loop(),
                    );
                let before = driver
                    .io_state()
                    .resource_snapshot();
                assert_eq!(before.tasks_live, baseline.tasks_live + 1);
                assert_eq!(before.streams, baseline.streams + 1);
                drop(core);
                driver.shutdown();
                drop(driver);
                drop(scope);
                drop(handle);
                imp::record_shutdown_completed(after_owners);
            })
            .unwrap();
            let path = env::var_os("SOMA_INTERNAL_RESOURCE_PROBE_FILE").unwrap();
            let text = fs::read_to_string(path).unwrap();
            let lines = text
                .lines()
                .filter(|line| line.contains("kind=shutdown"))
                .collect::<Vec<_>>();
            assert_eq!(lines.len(), 2, "{text}");
            assert!(lines[0].contains("phase=before tasks_live=1 streams=1"), "{text}");
            assert!(
                lines[1].contains("phase=after tasks_live=0 streams=0 owned_fds=0 registrations=0"),
                "{text}"
            );
            assert!(
                lines[1].contains("coverage=streams,control,job,file,peer,tty,scm-rights faults=0"),
                "{text}"
            );
        }
    }
}
