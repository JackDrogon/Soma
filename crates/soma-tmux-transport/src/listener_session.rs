use std::cell::RefCell;
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::task::{Poll, Waker};
use std::{future, io};

use rustix::io::Errno;
use soma_resource::listener::Listener;
use soma_turn::scheduler::{Phase, Spawner};
use soma_turn::scope::Scope;
use tokio::time::{Duration, sleep};

use crate::accepted_connection::AcceptedConnection;

/// The server's accept loop (upstream `server_accept()`), handing connections to the role one at a time.
///
/// The session task owns the listening socket. Dropping the session cancels the task, which closes the socket and
/// any connection the role has not taken yet; a replaced or stopped listener therefore needs no separate retirement.
///
/// # Examples
///
/// ```
/// use std::os::unix::ffi::OsStrExt;
///
/// use soma_resource::io::Io;
/// use soma_runtime::fd::ReactorOpener;
/// use soma_tmux_transport::listener::{SocketAccess, create_listener};
/// use soma_tmux_transport::listener_session::ListenerSession;
/// use soma_turn::scheduler::{Phase, Scheduler};
///
/// soma_test_harness::local_runtime::run_local(|| async {
///     let path =
///         std::env::temp_dir().join(format!("soma-listener-session-{}.sock", std::process::id()));
///     let listener = create_listener(
///         path.as_os_str()
///             .as_bytes(),
///         SocketAccess::Owner,
///     )
///     .unwrap();
///     listener
///         .set_nonblocking(/* nonblocking */ true)
///         .unwrap();
///     let io = Io::new(&ReactorOpener);
///     let listener = io
///         .open_listener(listener.into())
///         .unwrap();
///     let mut scheduler = Scheduler::new(1);
///     let session = ListenerSession::start(listener, &scheduler.spawner(), Phase::new(0));
///     let _client = std::os::unix::net::UnixStream::connect(&path).unwrap();
///     let connection = loop {
///         tokio::task::yield_now().await;
///         scheduler.begin_turn();
///         scheduler.drain(Phase::new(0), 8);
///         if let Some(connection) = session.take() {
///             break connection;
///         }
///     };
///     drop((connection, session));
///     std::fs::remove_file(path).unwrap();
/// })
/// .unwrap();
/// ```
pub struct ListenerSession {
    // Held only for cancellation: dropping it ends the accept loop.
    _tasks: Scope,
    handoff: Rc<Handoff>,
}

/// The single connection slot between the accept loop and the role, as upstream creates one client per accept.
#[derive(Default)]
struct Handoff {
    connection: RefCell<Option<AcceptedConnection>>,
    failure: RefCell<Option<io::Error>>,
    // The accept loop waits here until the role takes the connection.
    taken: RefCell<Option<Waker>>,
}

impl Handoff {
    /// Offers `connection` and waits until the role takes it.
    async fn give(&self, connection: AcceptedConnection) {
        self.connection
            .replace(Some(connection));

        future::poll_fn(|cx| {
            if self
                .connection
                .borrow()
                .is_none()
            {
                return Poll::Ready(());
            }

            self.taken
                .replace(Some(
                    cx.waker()
                        .clone(),
                ));

            Poll::Pending
        })
        .await;
    }
}

impl ListenerSession {
    /// Starts accepting on `listener` in `phase`; the session owns the socket from here on.
    /// The caller opens the listener through its role's `Io`; accepted sockets stay unregistered until peer admission.
    pub fn start(listener: Listener, spawner: &Spawner, phase: Phase) -> Self {
        let handoff = Rc::new(Handoff::default());
        let mut tasks = Scope::default();

        spawner.spawn(&mut tasks, "listener", phase, Self::accept_loop(listener, Rc::clone(&handoff)));

        Self {
            _tasks: tasks,
            handoff,
        }
    }

    /// Takes the accepted connection, if any, letting the loop accept the next one.
    pub fn take(&self) -> Option<AcceptedConnection> {
        let connection = self
            .handoff
            .connection
            .take()?;

        if let Some(waker) = self
            .handoff
            .taken
            .take()
        {
            waker.wake();
        }

        Some(connection)
    }

    /// The accept error that stopped the loop; upstream treats it as fatal.
    pub fn failure(&self) -> Option<io::Error> {
        self.handoff
            .failure
            .take()
    }

    /// Accepts until cancelled or an accept error outside upstream's retry classes stops it.
    async fn accept_loop(listener: Listener, handoff: Rc<Handoff>) {
        let exhausted = [Errno::MFILE.raw_os_error(), Errno::NFILE.raw_os_error()];

        loop {
            match listener
                .accept()
                .await
            {
                Ok(fd) => {
                    handoff
                        .give(AcceptedConnection::new(UnixStream::from(fd)))
                        .await;
                }
                // Out of descriptors: upstream stops accepting for a second, then tries again.
                Err(error)
                    if error
                        .raw_os_error()
                        .is_some_and(|code| exhausted.contains(&code)) =>
                {
                    sleep(Duration::from_secs(1)).await;
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock
                            | io::ErrorKind::Interrupted
                            | io::ErrorKind::ConnectionAborted
                    ) => {}
                Err(error) => {
                    handoff
                        .failure
                        .replace(Some(error));

                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::fd::OwnedFd;
    use std::os::unix::net::{UnixListener as StdUnixListener, UnixStream as StdUnixStream};
    use std::{fs, process};

    use rustix::fs::{self as rustix_fs, OFlags};
    use rustix::io::{self as rustix_io, FdFlags};
    use soma_resource::io::Io;
    use soma_runtime::fd::ReactorOpener;
    use soma_test_harness::{child_test, local_runtime};
    use soma_turn::scheduler::Scheduler;
    use tokio::{task, time};

    use super::*;

    const PHASE: Phase = Phase::new(0);

    /// Runs one scheduler turn after letting the reactor deliver readiness.
    async fn turn(scheduler: &mut Scheduler) {
        task::yield_now().await;

        scheduler.begin_turn();
        scheduler.drain(PHASE, 8);
    }

    #[test]
    fn the_loop_holds_one_connection_until_the_role_takes_it() {
        local_runtime::run_local(|| async {
            let path = child_test::repo_root()
                .join("_ref/tmp")
                .join(format!("listener-session-{}.sock", process::id()));
            let _ = fs::remove_file(&path);
            let listener = StdUnixListener::bind(&path).unwrap();
            listener
                .set_nonblocking(/* nonblocking */ true)
                .unwrap();
            let io = Io::new(&ReactorOpener);
            let listener = io
                .open_listener(listener.into())
                .unwrap();
            let mut scheduler = Scheduler::new(1);
            let session = ListenerSession::start(listener, &scheduler.spawner(), PHASE);

            let _first = StdUnixStream::connect(&path).unwrap();
            let _second = StdUnixStream::connect(&path).unwrap();

            for _ in 0..4 {
                turn(&mut scheduler).await;
            }

            let first = session
                .take()
                .expect("the first connection is offered");

            // The second stays in the kernel backlog until the slot is free.
            assert!(
                session
                    .take()
                    .is_none()
            );

            for _ in 0..4 {
                turn(&mut scheduler).await;
            }

            let second = session
                .take()
                .expect("taking the first lets the loop accept the second");
            assert!(
                session
                    .failure()
                    .is_none()
            );

            let (stream, _) = first.into_parts();
            assert!(
                rustix_fs::fcntl_getfl(&stream)
                    .unwrap()
                    .contains(OFlags::NONBLOCK)
            );
            assert!(
                rustix_io::fcntl_getfd(&stream)
                    .unwrap()
                    .contains(FdFlags::CLOEXEC)
            );

            drop((stream, second, session));
            fs::remove_file(path).unwrap();
        })
        .unwrap();
    }

    #[test]
    fn a_fatal_accept_error_is_reported_once() {
        local_runtime::run_local(|| async {
            use std::io::Write;

            // A readable connected socket is pollable, but accept must reject it as a non-listener.
            let (socket, mut peer) = StdUnixStream::pair().unwrap();
            socket
                .set_nonblocking(/* nonblocking */ true)
                .unwrap();
            let io = Io::new(&ReactorOpener);
            let listener = io
                .open_listener(OwnedFd::from(socket))
                .unwrap();
            let mut scheduler = Scheduler::new(1);
            let session = ListenerSession::start(listener, &scheduler.spawner(), PHASE);
            peer.write_all(b"ready")
                .unwrap();

            let error = time::timeout(Duration::from_secs(2), async {
                loop {
                    turn(&mut scheduler).await;

                    if let Some(error) = session.failure() {
                        break error;
                    }
                }
            })
            .await
            .expect("the listener must report its fatal accept error");

            assert_eq!(error.raw_os_error(), Some(Errno::INVAL.raw_os_error()));
            assert!(
                session
                    .take()
                    .is_none()
            );
            assert!(
                session
                    .failure()
                    .is_none()
            );
        })
        .unwrap();
    }
}
