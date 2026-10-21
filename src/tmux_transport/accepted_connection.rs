use tokio::net::UnixStream;

use crate::runtime::witness::Descriptor;

/// A connection the listener has accepted and the role now owns.
///
/// The socket carries its own census witnesses, so the accepted descriptor is
/// counted from the moment it exists until it is really closed -- including
/// the window before it reaches the resource table.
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
        match stream.peer_cred() {
            Ok(credentials) => Self::Known {
                uid: credentials.uid(),
                gid: credentials.gid(),
            },
            Err(_) => Self::Unavailable,
        }
    }
}

impl AcceptedConnection {
    /// Takes the accepted stream, reads its credentials and registers its descriptor witness.
    pub fn new(stream: UnixStream) -> Self {
        let credentials = PeerCredentials::read(&stream);
        Self {
            stream: Descriptor::registered(stream),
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
    use std::os::unix::net::UnixStream as StdUnixStream;

    use super::{AcceptedConnection, PeerCredentials, UnixStream};
    use crate::runtime::build_current_thread;

    #[test]
    fn resource_ownership_accepted_connection_keeps_peer_credentials() {
        let runtime = build_current_thread().expect("failed to build test runtime");
        let _entered = runtime.enter();
        let (stream, _peer) = StdUnixStream::pair().expect("failed to create socket pair");
        stream
            .set_nonblocking(true)
            .expect("failed to make socket nonblocking");
        let connection =
            AcceptedConnection::new(UnixStream::from_std(stream).expect("failed to create Tokio stream"));

        let (_, credentials) = connection.into_parts();
        assert!(matches!(credentials, PeerCredentials::Known { .. }));
    }
}
