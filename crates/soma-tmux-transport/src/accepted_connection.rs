use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;

use rustix::net::sockopt;
use soma_resource_probe::witness::descriptor::Descriptor;

use crate::peers::AddPeerError;

/// A connection the listener has accepted and the role now owns.
///
/// The socket carries its own census witnesses, so the accepted descriptor is
/// counted from the moment it exists until it is really closed -- including
/// the window before it reaches the resource table.
///
/// # Examples
///
/// ```
/// # use std::rc::Rc;
/// # use soma_resource::io::Io;
/// # use soma_runtime::fd::ReactorOpener;
/// use soma_tmux_transport::accepted_connection::AcceptedConnection;
/// use soma_tmux_transport::peers::Peers;
/// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
/// # let _entered = runtime.enter();
/// # let (stream, _other) = std::os::unix::net::UnixStream::pair().unwrap();
/// # stream.set_nonblocking(true).unwrap();
/// # let scheduler = soma_turn::scheduler::Scheduler::new(1);
/// # let io = Rc::new(Io::new(&ReactorOpener));
/// # let mut peers = Peers::new(io, scheduler.spawner(), soma_turn::scheduler::Phase::new(0));
/// let connection = AcceptedConnection::new(stream);
/// let sender = peers.add_peer(connection)?;
/// assert!(
///     peers
///         .peer(sender.id())
///         .is_some()
/// );
/// # Ok::<(), soma_tmux_transport::peers::AddPeerError>(())
/// ```
#[derive(Debug)]
pub struct AcceptedConnection {
    stream: Descriptor<UnixStream>,
    credentials: PeerCredentials,
}

/// Snapshot of the accepted socket's OS-reported UID/GID, or an unavailable credential lookup.
/// These values describe the peer; they neither authenticate it here nor retain its socket.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PeerCredentials {
    Known {
        uid: u32,
        gid: u32,
    },
    Unavailable,
}

impl PeerCredentials {
    /// Queries credentials once without taking socket ownership; any OS failure becomes `Unavailable`.
    pub(super) fn read(stream: &UnixStream) -> Self {
        match sockopt::socket_peercred(stream) {
            Ok(credentials) => Self::Known {
                uid: credentials
                    .uid
                    .as_raw(),
                gid: credentials
                    .gid
                    .as_raw(),
            },
            Err(_) => Self::Unavailable,
        }
    }
}

impl AcceptedConnection {
    /// Prepares an inherited socket for the transport by setting nonblocking mode without reactor registration.
    ///
    /// # Errors
    /// Closes the socket on failure. The error contains [`AddPeerError`], retaining the failed step and original
    /// OS error for [`AddPeerError::from_inherited`].
    pub fn inherited(fd: OwnedFd) -> io::Result<Self> {
        let stream = UnixStream::from(fd);
        stream
            .set_nonblocking(/* nonblocking */ true)
            .map_err(|error| io::Error::new(error.kind(), AddPeerError::Nonblocking(error)))?;

        Ok(Self::new(stream))
    }

    /// Takes an unregistered, nonblocking stream, reads its credentials and records its descriptor witness.
    /// The caller must supply a nonblocking stream; reactor registration happens when it enters the peer table.
    ///
    /// # Examples
    ///
    /// Dropping an unhanded connection closes its socket:
    ///
    /// ```
    /// use std::io::Read;
    ///
    /// use soma_tmux_transport::accepted_connection::AcceptedConnection;
    /// # let (stream, mut other) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # stream.set_nonblocking(true).unwrap();
    /// # other.set_read_timeout(Some(std::time::Duration::from_secs(2))).unwrap();
    /// let connection = AcceptedConnection::new(stream);
    /// drop(connection);
    /// assert_eq!(
    ///     other
    ///         .read(&mut [0])
    ///         .unwrap(),
    ///     0
    /// );
    /// ```
    pub fn new(stream: UnixStream) -> Self {
        let credentials = PeerCredentials::read(&stream);

        Self {
            stream: Descriptor::owned(stream),
            credentials,
        }
    }

    /// Transfers the witnessed socket and its credential snapshot without closing or re-querying either.
    pub(crate) fn into_parts(self) -> (Descriptor<UnixStream>, PeerCredentials) {
        (self.stream, self.credentials)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::os::fd::AsFd;

    use rustix::fs::{self, OFlags};
    use rustix::process;

    use super::{AcceptedConnection, PeerCredentials, UnixStream};

    #[test]
    fn inherited_connection_is_nonblocking_and_owned_without_a_runtime() {
        let (stream, mut peer) = UnixStream::pair().expect("failed to create socket pair");
        peer.set_nonblocking(/* nonblocking */ true)
            .unwrap();

        let connection = AcceptedConnection::inherited(stream.into()).unwrap();
        let (stream, credentials) = connection.into_parts();

        assert!(
            fs::fcntl_getfl(stream.as_fd())
                .unwrap()
                .contains(OFlags::NONBLOCK)
        );
        assert!(matches!(credentials, PeerCredentials::Known { .. }));

        drop(stream);

        assert_eq!(
            peer.read(&mut [0])
                .unwrap(),
            0
        );
    }

    #[test]
    fn resource_ownership_accepted_connection_keeps_peer_credentials() {
        let (stream, _peer) = UnixStream::pair().expect("failed to create socket pair");
        stream
            .set_nonblocking(/* nonblocking */ true)
            .expect("failed to make socket nonblocking");

        let connection = AcceptedConnection::new(stream);

        let (_, credentials) = connection.into_parts();
        assert_eq!(
            credentials,
            PeerCredentials::Known {
                uid: process::getuid().as_raw(),
                gid: process::getgid().as_raw(),
            }
        );
    }
}
