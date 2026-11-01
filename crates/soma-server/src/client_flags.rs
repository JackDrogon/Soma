use soma_client::client_view::ClientView;
use soma_kernel::model_key::ClientKey;
use soma_tmux_ipc::message;

use super::server_borrow::ServerBorrow;

/// Commits named client flags, resets affected control cursors, then publishes MSG_FLAGS.
/// Ports `server_client_set_flags()` without exposing control state to the client context.
pub fn set_flags(server: ServerBorrow<'_>, key: ClientKey, flags: &[u8]) {
    let client = ClientView::new(server.clients(), key);
    let (bits, reset_offsets) = client.commit_flags(flags);
    if reset_offsets {
        let store = server
            .control()
            .store();
        store
            .state_mut(key)
            .expect("control client missing state")
            .reset_offsets();
    }
    let _ = client.send(
        &message::lifecycle::Flags {
            flags: bits,
        }
        .encode(),
    );
}

#[cfg(test)]
mod tests {
    use soma_kernel::client_flags::ClientFlags;

    use crate::test_fixtures as S;

    /// Given a peerless non-control client, when named flags toggle, then read-only remains sticky.
    #[test]
    fn set_flags_keeps_read_only_and_toggles_named_flags() {
        use crate::client_flags;
        // Given
        let fixture = S::ServerFixture::new();
        let key = fixture
            .ui()
            .client(b"flags");

        // When
        client_flags::set_flags(fixture.borrow(), key, b"read-only,ignore-size,bogus");
        // Then
        assert_eq!(
            fixture
                .borrow()
                .clients()
                .with_clients(|clients| clients
                    .client(key)
                    .unwrap()
                    .flags()),
            ClientFlags::READ_ONLY | ClientFlags::IGNORE_SIZE,
            "unknown flags must not affect a non-control client"
        );

        // When
        client_flags::set_flags(fixture.borrow(), key, b"!read-only,!ignore-size,no-detach-on-destroy");
        // Then
        assert_eq!(
            fixture
                .borrow()
                .clients()
                .with_clients(|clients| clients
                    .client(key)
                    .unwrap()
                    .flags()),
            ClientFlags::READ_ONLY | ClientFlags::NO_DETACH_ON_DESTROY,
            "read-only cannot be cleared once set"
        );
    }

    mod exit_requests {
        use std::os::unix::net;
        use std::time::Duration;

        use soma_client::client::Client;
        use soma_client::client_view::ClientView;
        use soma_kernel::client_flags::ClientFlags;
        use soma_tmux_ipc::frame;
        use soma_tmux_ipc::message_type::MessageType;

        use crate::test_fixtures as S;

        /// Reads one completely flushed peer frame without depending on UTF-8 or C-string decoding.
        fn read_exit_frame(peer: &mut net::UnixStream) -> (u32, Vec<u8>) {
            use std::io::Read;

            let mut header = [0; frame::WIRE_HEADER_LEN];
            peer.read_exact(&mut header)
                .unwrap();
            let message_type = u32::from_ne_bytes(
                header[..4]
                    .try_into()
                    .unwrap(),
            );
            let length = u32::from_ne_bytes(
                header[4..8]
                    .try_into()
                    .unwrap(),
            ) as usize;
            assert!(length >= header.len());
            let mut payload = vec![0; length - header.len()];
            peer.read_exact(&mut payload)
                .unwrap();
            (message_type, payload)
        }

        /// Given named flags and retained high bits, when committed, then the peer receives all eight bytes.
        #[test]
        fn flags_frame_contains_the_committed_bits() {
            use std::os::unix::net::UnixStream;

            use soma_test_harness::local_runtime;
            use tokio::time;

            use crate::client_flags;

            local_runtime::run_local(|| async {
                // Given
                let fixture = S::ServerFixture::new();
                let mut io = S::ServerIoFixture::new();
                let (socket, mut peer) = UnixStream::pair().unwrap();
                peer.set_nonblocking(true)
                    .unwrap();
                let key = io.connect(&fixture, socket.into());
                let view = ClientView::new(
                    fixture
                        .borrow()
                        .clients(),
                    key,
                );
                view.update(|client| {
                    client.apply_flags(
                        ClientFlags::from_bits_retain(1 << 63) | ClientFlags::UTF8,
                        ClientFlags::empty(),
                    );
                });
                let peer_id = view
                    .read(Client::peer_id)
                    .unwrap();

                // When
                client_flags::set_flags(fixture.borrow(), key, b"read-only,ignore-size");
                time::timeout(Duration::from_secs(2), io.flush_peer(peer_id))
                    .await
                    .unwrap()
                    .unwrap();

                // Then
                let expected = (1_u64 << 63 | 0x38800)
                    .to_ne_bytes()
                    .to_vec();
                assert_eq!(read_exit_frame(&mut peer), (u32::from(MessageType::MSG_FLAGS), expected));
            })
            .unwrap();
        }
    }
}
