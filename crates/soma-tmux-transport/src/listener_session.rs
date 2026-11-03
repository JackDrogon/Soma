use std::cell::RefCell;
use std::rc::Rc;
use std::task::{Poll, Waker};
use std::{future, io};

use rustix::io::Errno;
use soma_runtime::witness::descriptor::Descriptor;
use soma_turn::scheduler::{Phase, Spawner};
use soma_turn::scope::Scope;
use tokio::net::UnixListener;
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
///     let mut scheduler = Scheduler::new(1);
///     let session = ListenerSession::start(
///         tokio::net::UnixListener::from_std(listener).unwrap(),
///         &scheduler.spawner(),
///         Phase::new(0),
///     );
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
    pub fn start(listener: UnixListener, spawner: &Spawner, phase: Phase) -> Self {
        let handoff = Rc::new(Handoff::default());
        let mut tasks = Scope::default();
        spawner.spawn(&mut tasks, "listener", phase, accept_loop(listener, Rc::clone(&handoff)));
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
}

/// Accepts until cancelled or an accept error outside upstream's retry classes stops it.
async fn accept_loop(listener: UnixListener, handoff: Rc<Handoff>) {
    // The census counts the listening socket for as long as the loop owns it.
    let listener = Descriptor::registered(listener);
    let exhausted = [Errno::MFILE.raw_os_error(), Errno::NFILE.raw_os_error()];
    loop {
        match listener
            .accept()
            .await
        {
            Ok((stream, _)) => {
                handoff
                    .give(AcceptedConnection::new(stream))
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
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted | io::ErrorKind::ConnectionAborted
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

#[cfg(test)]
mod tests {
    use std::os::unix::net::{UnixListener as StdUnixListener, UnixStream as StdUnixStream};
    use std::{fs, process};

    use soma_test_harness::{child_test, local_runtime};
    use soma_turn::scheduler::Scheduler;
    use tokio::task;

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
                .set_nonblocking(true)
                .unwrap();
            let mut scheduler = Scheduler::new(1);
            let session =
                ListenerSession::start(UnixListener::from_std(listener).unwrap(), &scheduler.spawner(), PHASE);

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
            drop((first, second, session));
            fs::remove_file(path).unwrap();
        })
        .unwrap();
    }
}
