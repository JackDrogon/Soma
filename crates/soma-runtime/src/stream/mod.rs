/// The single audited reactor-registration boundary shared by stream and listener adapters.
pub(crate) mod async_descriptor;
/// Thread-blocking byte-stream adapter for a regular file or memory device, which the reactor cannot wait on.
pub mod blocking_fd_stream;
/// Tokio byte-stream adapter for a plain descriptor.
pub mod fd_stream;
/// Tokio byte-stream adapter for a socket that passes descriptors.
pub mod peer_socket;
/// Tokio byte-stream adapter for a PTY master.
pub mod pty_stream;
/// Tokio byte-stream adapter for a client's terminal, whose blocking mode its owner controls.
pub mod tty_stream;
