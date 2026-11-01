use std::io;

use soma_runtime::channel;
use soma_runtime::channel::queued::Queued;
use soma_runtime::flow::core_flow_state::IoTaskExit;
use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
use soma_runtime::flow::write_protocol::{ResourceEpoch, TerminalCause};
use soma_runtime::io_resources::io_resources::TransportTaskResource;
use tokio::sync::watch;
use tokio::time::{Duration, sleep};

use super::accepted_connection::AcceptedConnection;

pub(crate) const ACCEPTED_CONNECTION_CAPACITY: usize = 1;

/// Listener-to-role handoff owning a connection and the listener incarnation that accepted it.
/// The source epoch lets the role reject a handoff from a retired listener.
///
/// # Examples
///
/// ```
/// use soma_tmux_transport::accepted_connection::AcceptedConnection;
/// use soma_tmux_transport::accepted_input::{AcceptedInput, accepted_input_channel};
/// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
/// # let _entered = runtime.enter();
/// # let (stream, _other) = std::os::unix::net::UnixStream::pair().unwrap();
/// # stream.set_nonblocking(true).unwrap();
/// # let stream = tokio::net::UnixStream::from_std(stream).unwrap();
/// # let (registered, _peer) = tokio::net::UnixStream::pair().unwrap();
/// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
/// # let resource = resources
/// #     .try_register(soma_runtime::io_resources::io_resources::UnregisteredResource::stream(registered))
/// #     .unwrap();
/// # let source = resources.source(resource).unwrap();
/// let input = AcceptedInput {
///     source,
///     connection: AcceptedConnection::new(stream),
/// };
/// let (sender, mut receiver) = accepted_input_channel();
/// assert!(
///     sender
///         .try_send(input)
///         .is_ok()
/// );
/// assert_eq!(
///     receiver
///         .try_recv()
///         .unwrap()
///         .source,
///     source
/// );
/// ```
pub struct AcceptedInput {
    /// Listener resource and I/O epoch used to reject handoffs from retired listeners.
    pub source: ResourceEpoch,
    /// Accepted socket owner transferred from the listener to the role.
    pub connection: AcceptedConnection,
}

/// An accepted connection is a descriptor, and the descriptor carries its own
/// witness from the moment the listener took it.
impl Queued for AcceptedInput {
    #[cfg(soma_internal_resource_probe)]
    fn queued_payload(&self) -> (usize, usize) {
        (0, 0)
    }
}

/// Sender reserving bounded handoff capacity before transferring an accepted connection to the role.
///
/// # Examples
///
/// ```
/// use soma_tmux_transport::accepted_input::{AcceptedInputSender, accepted_input_channel};
///
/// let (sender, _receiver) = accepted_input_channel();
/// let another: AcceptedInputSender = sender.clone();
/// let permit = sender
///     .try_reserve()
///     .unwrap();
/// assert!(
///     another
///         .try_reserve()
///         .is_err()
/// );
/// drop(permit);
/// assert!(
///     another
///         .try_reserve()
///         .is_ok()
/// );
/// ```
pub type AcceptedInputSender = channel::sender::Sender<AcceptedInput>;
/// Role-owned receiver of accepted connections; queued connections own their socket descriptors.
///
/// # Examples
///
/// ```
/// use soma_tmux_transport::accepted_input::{AcceptedInputReceiver, accepted_input_channel};
/// use tokio::sync::mpsc::error::TryRecvError;
///
/// let (sender, receiver) = accepted_input_channel();
/// let mut receiver: AcceptedInputReceiver = receiver;
/// assert!(matches!(receiver.try_recv(), Err(TryRecvError::Empty)));
/// drop(sender);
/// assert!(matches!(receiver.try_recv(), Err(TryRecvError::Disconnected)));
/// ```
pub type AcceptedInputReceiver = channel::receiver::Receiver<AcceptedInput>;

/// Creates the one-slot listener handoff; a pending accept waits for capacity rather than being dropped.
///
/// # Examples
///
/// ```
/// use soma_tmux_transport::accepted_input::accepted_input_channel;
/// use tokio::sync::mpsc::error::TrySendError;
///
/// let (sender, receiver) = accepted_input_channel();
/// let permit = sender
///     .try_reserve()
///     .unwrap();
/// assert!(matches!(sender.try_reserve(), Err(TrySendError::Full(()))));
/// drop(permit);
/// assert!(
///     sender
///         .try_reserve()
///         .is_ok()
/// );
/// drop(receiver);
/// assert!(matches!(sender.try_reserve(), Err(TrySendError::Closed(()))));
/// ```
pub fn accepted_input_channel() -> (AcceptedInputSender, AcceptedInputReceiver) {
    channel::sender::bounded(ACCEPTED_CONNECTION_CAPACITY)
}

/// Accepts from a leased listener and hands sockets to the role through a bounded channel.
/// Cancellation wins over accept or capacity reservation and drops any unhanded connection.
/// Descriptor exhaustion waits one second; transient accept errors retry, other errors panic.
/// A non-listener lease is invalid. Normal exit reports a drained write fence for `source`.
/// Port of `server_accept()`'s accept/retry policy, with bounded asynchronous handoff instead of inline creation.
///
/// # Panics
/// Panics for a non-listener lease or an accept error outside the retryable classes.
///
/// # Examples
///
/// Accept one connection, then cancel and join the listener task:
///
/// ```
/// use std::os::unix::ffi::OsStrExt;
///
/// use soma_runtime::flow::data_entry_receiver::data_entry;
/// use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
/// use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
/// use soma_tmux_transport::accepted_input::{accepted_input_channel, run_listener};
/// use soma_tmux_transport::listener::{SocketAccess, create_listener};
/// use tokio::time::{Duration, timeout};
///
/// soma_test_harness::local_runtime::run_local(|| async {
///     let path =
///         std::env::temp_dir().join(format!("soma-listener-task-{}.sock", std::process::id()));
///     let listener = create_listener(
///         path.as_os_str()
///             .as_bytes(),
///         SocketAccess::Owner,
///     )
///     .unwrap();
///     let listener = tokio::net::UnixListener::from_std(listener).unwrap();
///     let mut resources = IoResources::default();
///     let resource = resources
///         .try_register(UnregisteredResource::listener(listener))
///         .unwrap();
///     let source = resources
///         .source(resource)
///         .unwrap();
///     let lease = resources
///         .try_lease_transport(resource)
///         .unwrap();
///     let (accepted, mut receiver) = accepted_input_channel();
///     let (cancel, cancellation) = tokio::sync::watch::channel(false);
///     let (data, _data_receiver) = data_entry();
///     let producer = ResourceFlowProducer::new(source, data);
///     let task =
///         tokio::task::spawn_local(run_listener(source, lease, accepted, cancellation, producer));
///
///     let _other = timeout(Duration::from_secs(2), tokio::net::UnixStream::connect(&path))
///         .await
///         .unwrap()
///         .unwrap();
///     let input = timeout(Duration::from_secs(2), receiver.recv())
///         .await
///         .unwrap()
///         .unwrap();
///     assert_eq!(input.source, source);
///     cancel
///         .send(true)
///         .unwrap();
///     let _exit = timeout(Duration::from_secs(2), task)
///         .await
///         .unwrap()
///         .unwrap();
///     assert!(receiver.is_closed());
///     drop(resources);
///     std::fs::remove_file(path).unwrap();
/// })
/// .unwrap();
/// ```
pub async fn run_listener(
    source: ResourceEpoch,
    resource: TransportTaskResource,
    accepted: AcceptedInputSender,
    mut cancel: watch::Receiver<bool>,
    producer: ResourceFlowProducer,
) -> IoTaskExit {
    // Step 1: retain the listener lease until the task exits, so cancellation cannot close it during accept.
    let listener = resource
        .listener()
        .expect("listener task lost listener lease");
    loop {
        // Step 2: cancellation wins before accepting, preserving shutdown's descriptor ownership boundary.
        if *cancel.borrow() {
            break;
        }
        let accept = tokio::select! {
            biased;
            _ = cancel.changed() => break,
            accepted = listener.accept() => accepted,
        };
        match accept {
            Ok((stream, _)) => {
                // Step 3: witness the accepted socket before waiting for bounded role-handoff capacity.
                let connection = AcceptedConnection::new(stream);
                let permit = tokio::select! {
                    biased;
                    _ = cancel.changed() => break,
                    permit = accepted.clone().reserve_owned() => permit,
                };
                let Ok(permit) = permit else {
                    break;
                };
                permit.send(AcceptedInput {
                    source,
                    connection,
                });
            }
            Err(error) if matches!(error.raw_os_error(), Some(24) | Some(23)) => {
                tokio::select! {
                    biased;
                    _ = cancel.changed() => break,
                    _ = sleep(Duration::from_secs(1)) => (),
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted | io::ErrorKind::ConnectionAborted
                ) => {}
            Err(error) => {
                panic!("server listener accept failed: {error}");
            }
        }
    }
    // Step 4: publish the drained fence only after the final pending handoff has been sent or dropped.
    IoTaskExit::new(source, producer.write_fence(TerminalCause::Drained))
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream as StdUnixStream;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use soma_runtime::flow::data_entry_receiver::data_entry;
    use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
    use soma_runtime::runtime_startup::build_current_thread;
    use tokio::sync::mpsc::error::TrySendError;
    use tokio::task::LocalSet;
    use tokio::time::timeout;

    use super::{Duration, ResourceFlowProducer, accepted_input_channel, run_listener, watch};

    static LISTENER_TEST_ID: AtomicUsize = AtomicUsize::new(0);

    #[test]
    fn listener_handoff_holds_one_pending_connection_and_cancels() {
        use std::os::unix::net;
        use std::{fs, process};

        use soma_test_harness::child_test;
        use tokio::{net as tokio_net, task};
        let runtime = build_current_thread().expect("failed to build runtime");
        let local = LocalSet::new();
        runtime.block_on(local.run_until(async {
            let id = LISTENER_TEST_ID.fetch_add(1, Ordering::Relaxed);
            let path = child_test::repo_root()
                .join("_ref/tmp")
                .join(format!("wp4-listener-{}-{id}.sock", process::id()));
            let _ = fs::remove_file(&path);
            let listener = net::UnixListener::bind(&path).unwrap();
            listener
                .set_nonblocking(true)
                .unwrap();
            let listener = tokio_net::UnixListener::from_std(listener).unwrap();
            let mut resources = IoResources::default();
            let resource = resources
                .try_register(UnregisteredResource::listener(listener))
                .unwrap();
            let source = resources
                .source(resource)
                .unwrap();
            let lease = resources
                .try_lease_transport(resource)
                .unwrap();
            let (accepted, mut accepted_receiver) = accepted_input_channel();
            let handoff = accepted.clone();
            let (cancel, cancel_receiver) = watch::channel(false);
            let (data, _data_receiver) = data_entry();
            let task = task::spawn_local(run_listener(
                source,
                lease,
                accepted,
                cancel_receiver,
                ResourceFlowProducer::new(source, data),
            ));

            let first = StdUnixStream::connect(&path).unwrap();
            let second = StdUnixStream::connect(&path).unwrap();
            timeout(Duration::from_secs(2), async {
                while handoff
                    .try_reserve()
                    .is_ok()
                {
                    task::yield_now().await;
                }
            })
            .await
            .expect("listener did not fill its single handoff slot");
            task::yield_now().await;
            assert!(matches!(handoff.try_reserve(), Err(TrySendError::Full(()))));

            let first_accepted = accepted_receiver
                .recv()
                .await
                .unwrap();
            assert_eq!(first_accepted.source, source);
            let second_accepted = timeout(Duration::from_secs(2), accepted_receiver.recv())
                .await
                .expect("pending accepted connection did not advance")
                .unwrap();
            assert_eq!(second_accepted.source, source);
            drop((first, second, first_accepted, second_accepted));

            cancel.send_replace(true);
            timeout(Duration::from_secs(2), task)
                .await
                .expect("listener cancellation timed out")
                .expect("listener task panicked");
            fs::remove_file(path).unwrap();
        }));
    }
}
