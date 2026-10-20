use super::AcceptedConnection;
use crate::runtime::TransportTaskResource;
use crate::runtime::channel::{self, Queued};
use crate::runtime::flow::{IoTaskExit, ResourceEpoch, ResourceFlowProducer, TerminalCause};
use std::io;
use tokio::sync::watch;
use tokio::time::{Duration, sleep};

pub(crate) const ACCEPTED_CONNECTION_CAPACITY: usize = 1;

/// Listener-to-role handoff owning a connection and the listener incarnation that accepted it.
/// The source epoch lets the role reject a handoff from a retired listener.
pub struct AcceptedInput {
    pub source: ResourceEpoch,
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
pub type AcceptedInputSender = channel::Sender<AcceptedInput>;
/// Role-owned receiver of accepted connections; queued connections own their socket descriptors.
pub type AcceptedInputReceiver = channel::Receiver<AcceptedInput>;

/// Creates the one-slot listener handoff; a pending accept waits for capacity rather than being dropped.
pub fn accepted_input_channel() -> (AcceptedInputSender, AcceptedInputReceiver) {
    channel::bounded(ACCEPTED_CONNECTION_CAPACITY)
}

/// Accepts from a leased listener and hands sockets to the role through a bounded channel.
/// Cancellation wins over accept or capacity reservation and drops any unhanded connection.
/// Descriptor exhaustion waits one second; transient accept errors retry, other errors panic.
/// A non-listener lease is invalid. Normal exit reports a drained write fence for `source`.
/// Port of `server_accept()`'s accept/retry policy, with bounded asynchronous handoff instead of inline creation.
///
/// # Panics
/// Panics for a non-listener lease or an accept error outside the retryable classes.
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
    use super::{Duration, ResourceFlowProducer, accepted_input_channel, run_listener, watch};
    use crate::runtime::build_current_thread;
    use crate::runtime::flow::data_entry;
    use crate::runtime::{IoResources, ModelLink, UnregisteredResource};
    use std::os::unix::net::UnixStream as StdUnixStream;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::mpsc::error::TrySendError;
    use tokio::task::LocalSet;
    use tokio::time::timeout;

    static LISTENER_TEST_ID: AtomicUsize = AtomicUsize::new(0);

    #[test]
    fn listener_handoff_holds_one_pending_connection_and_cancels() {
        let runtime = build_current_thread().expect("failed to build runtime");
        let local = LocalSet::new();
        runtime.block_on(local.run_until(async {
            let id = LISTENER_TEST_ID.fetch_add(1, Ordering::Relaxed);
            let path = PathBuf::from(env!("SOMA_REPO_ROOT"))
                .join("_ref/tmp")
                .join(format!("wp4-listener-{}-{id}.sock", std::process::id()));
            let _ = std::fs::remove_file(&path);
            let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
            listener
                .set_nonblocking(true)
                .unwrap();
            let listener = tokio::net::UnixListener::from_std(listener).unwrap();
            let mut resources = IoResources::default();
            let resource = resources
                .try_register(UnregisteredResource::listener(listener), ModelLink::Role)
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
            let task = tokio::task::spawn_local(run_listener(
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
                    tokio::task::yield_now().await;
                }
            })
            .await
            .expect("listener did not fill its single handoff slot");
            tokio::task::yield_now().await;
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
            std::fs::remove_file(path).unwrap();
        }));
    }
}
