use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;

use nix::unistd;
use rustix::fs::OFlags;
use rustix::io as rustix_io;
use soma_id::model_key::ClientFileKey;
use soma_log::log_bytes::LogBytes;
use soma_resource::io::DescriptorClass;
use soma_resource::kind::Fd;
use soma_resource::port::{Port, Read};
use soma_tmux_ipc::message;
use soma_tmux_transport::peer_message::PeerMessage;
use soma_tmux_transport::peer_sender::PeerSender;
use soma_turn::scope::Scope;

use super::client_file::FileTerminalCallback;
use super::client_file_io::{ClientFileIo, FileDirection};
use super::client_file_registry::FileScope;
use super::client_files::ClientFiles;
use super::file_protocol::{STDERR_FD, STDIN_FD, STDOUT_FD};
use super::file_stream::FileStream;
use crate::client_borrow::ClientBorrow;

/// The client process's side of the file protocol: the local descriptors it opens, reads and writes for the peer
/// (upstream `client_files` with `file_read_open()`, `file_write_open()` and their bufferevent callbacks).
///
/// A stream's descriptor lives in the role's resource table. The role starts an I/O loop and a session per stream; the
/// session reports each read or write progress to [`Self::stream_read`] or [`Self::stream_written`], which apply
/// upstream's callback rules. Peer messages arrive through the `MSG_*` methods.
#[derive(Clone, Copy)]
pub struct LocalFiles<'a> {
    borrow: ClientBorrow<'a>,
    files: ClientFiles<'a>,
}

/// Open messages select a path with -1; other wire values name inherited standard streams.
enum FileOpenTarget {
    Path,
    StandardStream(i32),
}

impl From<i32> for FileOpenTarget {
    /// Maps wire -1 to a pathname and every other integer to a standard-stream
    /// request, whose allowed descriptor/direction is checked when opened.
    fn from(descriptor: i32) -> Self {
        match descriptor {
            -1 => Self::Path,
            descriptor => Self::StandardStream(descriptor),
        }
    }
}

impl FileOpenTarget {
    /// Opens a raw path nonblocking, or duplicates allowed stdin/stdout/stderr
    /// for the matching direction. Invalid/disallowed streams return BADF.
    /// `close_received` closes the inherited descriptor only after duplication;
    /// the returned descriptor is independently owned by the file resource.
    fn open(
        self,
        path: &[u8],
        flags: OFlags,
        direction: FileDirection,
        allow_streams: bool,
        close_received: bool,
    ) -> io::Result<OwnedFd> {
        let Self::StandardStream(descriptor) = self else {
            let mut options = OpenOptions::new();
            let flags = match direction {
                FileDirection::Read => {
                    options.read(true);
                    OFlags::NONBLOCK
                }
                FileDirection::Write => {
                    options
                        .write(true)
                        .create(true)
                        .mode(0o644);
                    flags | OFlags::NONBLOCK
                }
            };
            // Keep raw wire flags, including APPEND | TRUNC, which std's builder rejects together.
            // std has no constants for these flags or O_NONBLOCK.
            options.custom_flags(flags.bits() as i32);
            return Ok(options
                .open(OsStr::from_bytes(path))?
                .into());
        };
        if !allow_streams {
            return Err(io::Error::from(rustix_io::Errno::BADF));
        }
        let duplicate = match (direction, descriptor) {
            (FileDirection::Read, STDIN_FD) => io::stdin()
                .as_fd()
                .try_clone_to_owned(),
            (FileDirection::Write, STDOUT_FD) => io::stdout()
                .as_fd()
                .try_clone_to_owned(),
            (FileDirection::Write, STDERR_FD) => io::stderr()
                .as_fd()
                .try_clone_to_owned(),
            _ => return Err(io::Error::from(rustix_io::Errno::BADF)),
        }?;
        if close_received {
            // Ownership of the inherited stream transfers only after duplication succeeds.
            let _ = unistd::close(descriptor);
        }
        Ok(duplicate)
    }
}

/// How a peer asked for a stream: the shared header of `MSG_READ_OPEN` and `MSG_WRITE_OPEN`.
struct OpenRequest<'m> {
    stream: FileStream,
    target: FileOpenTarget,
    path: &'m [u8],
    flags: OFlags,
    direction: FileDirection,
}

impl<'a> LocalFiles<'a> {
    /// The local streams of the role whose client stores `borrow` lends.
    pub fn new(borrow: ClientBorrow<'a>) -> Self {
        Self {
            borrow,
            files: ClientFiles::new(borrow),
        }
    }

    /// Port of `file_write_open()`: admits a write stream and opens its descriptor, then replies MSG_WRITE_READY
    /// with the errno. Duplicate streams yield BADF; malformed headers are fatal private-protocol violations.
    pub fn write_open(
        &self,
        peer: &PeerSender,
        message: &PeerMessage,
        allow_streams: bool,
        close_received: bool,
    ) {
        let Ok(open) = message::file::WriteOpen::decode(message.payload()) else {
            soma_log::fatalx!("bad MSG_WRITE_OPEN size");
        };
        let request = OpenRequest {
            stream: FileStream::new(open.stream),
            target: FileOpenTarget::from(open.fd),
            path: open.path(),
            flags: OFlags::from_bits_retain(open.flags as u32),
            direction: FileDirection::Write,
        };
        let stream = request.stream;
        let error = self
            .open(peer, request, allow_streams, close_received)
            .err()
            .map(|(_, error)| error);
        let reply = message::file::WriteReady {
            stream: stream.into_inner(),
            error: FileStream::error_number(error.as_ref()),
        }
        .encode();
        let _ = peer.send(&reply, None);
    }

    /// Port of `file_read_open()`: admits a read stream and opens its descriptor; its session then sends MSG_READ
    /// data and MSG_READ_DONE. A failed open replies MSG_READ_DONE with the errno at once.
    pub fn read_open(
        &self,
        peer: &PeerSender,
        message: &PeerMessage,
        allow_streams: bool,
        close_received: bool,
    ) {
        let Ok(open) = message::file::ReadOpen::decode(message.payload()) else {
            soma_log::fatalx!("bad MSG_READ_OPEN size");
        };
        let request = OpenRequest {
            stream: FileStream::new(open.stream),
            target: FileOpenTarget::from(open.fd),
            path: open.path(),
            flags: OFlags::empty(),
            direction: FileDirection::Read,
        };
        let stream = request.stream;
        let Err((key, error)) = self.open(peer, request, allow_streams, close_received) else {
            return;
        };
        let reply = message::file::ReadDone {
            stream: stream.into_inner(),
            error: FileStream::error_number(Some(&error)),
        }
        .encode();
        let _ = peer.send(&reply, None);
        if let Some(key) = key {
            self.files
                .request_completion(key, Err(error), FileTerminalCallback::Silent);
        }
    }

    /// Port of `file_write_data()`: queues MSG_WRITE bytes on the stream's descriptor; a stream whose descriptor is
    /// gone drops them. Invalid headers and unknown streams are fatal.
    pub fn write_data(&self, message: &PeerMessage) {
        let Ok(data) = message::file::WriteData::decode(message.payload()) else {
            soma_log::fatalx!("bad MSG_WRITE size");
        };
        let stream = FileStream::new(data.stream);
        let key = self.indexed(stream);
        soma_log::log_debug!(
            "write {} to file {stream}",
            data.data
                .len()
        );
        if let Some(port) = self.port(key) {
            port.write(data.data);
        }
    }

    /// Port of `file_write_close()`: marks the stream closed and finishes it now if nothing remains to write;
    /// otherwise its session finishes it once the queue drains. Invalid payloads or unknown streams are fatal.
    pub fn write_close(&self, message: &PeerMessage) {
        let Ok(close) = message::file::WriteClose::decode(message.payload()) else {
            soma_log::fatalx!("bad MSG_WRITE_CLOSE size");
        };
        let stream = FileStream::new(close.stream);
        let key = self.indexed(stream);
        soma_log::log_debug!("close file {stream}");
        self.borrow
            .files()
            .with_client_file(key, |file| {
                file.state_mut()
                    .set_closed(true)
            });
        if self.unwritten(key) == 0 {
            self.finish_write(key);
        }
    }

    /// Port of `file_read_cancel()`: closes the stream and sends a successful MSG_READ_DONE now, as upstream calls
    /// its error callback directly. Invalid payloads and unknown streams are fatal; release remains deferred.
    pub fn read_cancel(&self, message: &PeerMessage) {
        let Ok(cancel) = message::file::ReadCancel::decode(message.payload()) else {
            soma_log::fatalx!("bad MSG_READ_CANCEL size");
        };
        let stream = FileStream::new(cancel.stream);
        let key = self.indexed(stream);
        soma_log::log_debug!("cancel file {stream}");
        self.close(key);
        let done = message::file::ReadDone {
            stream: stream.into_inner(),
            error: FileStream::error_number(None),
        }
        .encode();
        let _ = self
            .files
            .send(key, &done);
        self.files
            .request_completion(key, Ok(()), FileTerminalCallback::Silent);
    }

    /// Hands each stream not yet started to `start` once, with the scope its I/O loop and session belong to. Runs where
    /// upstream's event loop first services a new bufferevent.
    pub fn start_streams(&self, mut start: impl FnMut(ClientFileKey, FileDirection, Port<Fd>, &mut Scope)) {
        let owners = self
            .borrow
            .files();
        let keys = owners.with_registry(|registry| {
            registry
                .client_file_keys_all()
                .collect::<Vec<_>>()
        });
        for key in keys {
            owners.with_client_file(key, |file| {
                let (direction, port, tasks) = file
                    .state_mut()
                    .io_mut()
                    .as_mut()?
                    .start()?;
                start(key, direction, port, tasks);
                Some(())
            });
        }
    }

    /// One completed read, as `file_read_callback()` and `file_read_error_callback()` handle it: data goes to the
    /// peer as MSG_READ frames; EOF or a failure sends MSG_READ_DONE and closes the stream.
    ///
    /// Returns whether the stream's session should read again.
    pub fn stream_read(&self, key: ClientFileKey, read: io::Result<Read>) -> bool {
        let owners = self
            .borrow
            .files();
        match read {
            Ok(Read::Data(_)) => {
                let (Some(stream), Some(port)) =
                    (owners.with_client_file(key, |file| file.stream()), self.port(key))
                else {
                    return false;
                };
                let bytes = port.with_unread(port.start(), <[u8]>::to_vec);
                port.consume(port.end());
                owners.with_peer(key, |peer| stream.send_read(peer, &bytes));
                true
            }
            Ok(Read::Eof) => {
                self.finish_read(key);
                false
            }
            Err(error) => {
                owners.with_client_file(key, |file| file.record_error(error));
                self.finish_read(key);
                false
            }
        }
    }

    /// One write progress, as `file_write_callback()` and `file_write_error_callback()` handle it: a closed stream
    /// finishes once its queue drains. A failure closes the descriptor; a stream the peer already closed finishes at
    /// once, otherwise the peer's later MSG_WRITE_CLOSE finishes it.
    ///
    /// Returns whether the stream's session should wait for more progress.
    pub fn stream_written(&self, key: ClientFileKey, progress: io::Result<usize>) -> bool {
        let owners = self
            .borrow
            .files();
        let Some(closed) = owners.with_client_file(key, |file| {
            file.state()
                .closed()
        }) else {
            return false;
        };
        if let Err(error) = progress {
            owners.with_client_file(key, |file| file.record_error(error));
            self.close(key);
            if closed {
                self.finish_write(key);
            }
            return false;
        }
        if closed && self.unwritten(key) == 0 {
            self.finish_write(key);
            return false;
        }
        true
    }

    /// Ends a stream for role shutdown: a read closes with INTR; a write finishes once what the peer already sent
    /// has drained, now if nothing is left.
    pub(super) fn shut_down(&self, key: ClientFileKey, direction: FileDirection) {
        match direction {
            FileDirection::Read => {
                self.close(key);
                self.files
                    .request_completion(
                        key,
                        Err(io::Error::from(rustix_io::Errno::INTR)),
                        FileTerminalCallback::Done,
                    );
            }
            FileDirection::Write if self.unwritten(key) == 0 => self.finish_write(key),
            FileDirection::Write => {}
        }
    }

    /// Admits the requested stream and opens its descriptor in the role's resource table (upstream
    /// `bufferevent_new()`); the role's next file pass starts its tasks, as upstream's event loop services the
    /// bufferevent only after the open returns.
    ///
    /// # Errors
    ///
    /// A duplicate or closed stream is BADF; opening, classifying or registering the descriptor keeps its errno.
    /// The error names the stream it created, if any.
    fn open(
        &self,
        peer: &PeerSender,
        request: OpenRequest<'_>,
        allow_streams: bool,
        close_received: bool,
    ) -> Result<ClientFileKey, (Option<ClientFileKey>, io::Error)> {
        let badf = || io::Error::from(rustix_io::Errno::BADF);
        let direction = match request.direction {
            FileDirection::Read => "read",
            FileDirection::Write => "write",
        };
        soma_log::log_debug!("open {direction} file {} {}", request.stream, LogBytes::new(request.path));
        if self
            .files
            .key_for_stream(FileScope::Role, request.stream)
            .is_some()
        {
            return Err((None, badf()));
        }
        // The client process's streams serve the peer; no command continuation waits on them.
        let key = self
            .files
            .create_with_peer(Some(peer.clone()), request.stream, false);
        let closed = self
            .borrow
            .files()
            .with_client_file(key, |file| {
                file.state()
                    .closed()
            })
            .expect("created client file disappeared");
        if closed {
            return Err((Some(key), badf()));
        }
        let descriptor = request
            .target
            .open(request.path, request.flags, request.direction, allow_streams, close_received)
            .map_err(|error| (Some(key), error))?;
        let io = self
            .borrow
            .mux()
            .streams()
            .io();
        let handle = io
            .open_descriptor::<Fd>(descriptor, DescriptorClass::File)
            .map_err(|error| (Some(key), error))?;

        self.borrow
            .files()
            .with_client_file(key, |file| {
                file.state_mut()
                    .set_io(Some(ClientFileIo::new(handle, request.direction)))
            });

        Ok(key)
    }

    /// Port of `file_write_finished()`: closes the descriptor, sends MSG_WRITE_DONE with the first errno, then
    /// queues a write-check completion. Peer send rejection does not replace the file result.
    fn finish_write(&self, key: ClientFileKey) {
        let Some(stream) = self.stream(key) else {
            return;
        };
        let message = message::file::WriteDone {
            stream: stream.into_inner(),
            error: self.error_number(key),
        }
        .encode();
        self.close(key);
        let _ = self
            .files
            .send(key, &message);
        self.files
            .request_completion(key, Ok(()), FileTerminalCallback::Check);
    }

    /// The end of `file_read_error_callback()`: sends MSG_READ_DONE with the first errno before closing the
    /// descriptor, then queues silent stream release.
    fn finish_read(&self, key: ClientFileKey) {
        let Some(stream) = self.stream(key) else {
            return;
        };
        let done = message::file::ReadDone {
            stream: stream.into_inner(),
            error: self.error_number(key),
        }
        .encode();
        let _ = self
            .files
            .send(key, &done);
        self.close(key);
        self.files
            .request_completion(key, Ok(()), FileTerminalCallback::Silent);
    }

    /// Drops the descriptor and its tasks (upstream `bufferevent_free()` and `close()`), outside the registry borrow.
    fn close(&self, key: ClientFileKey) {
        let io = self
            .borrow
            .files()
            .with_client_file(key, |file| {
                file.state_mut()
                    .take_io()
            });
        drop(io);
    }

    /// The role stream a peer message names; an unknown stream is a fatal protocol violation.
    fn indexed(&self, stream: FileStream) -> ClientFileKey {
        let Some(key) = self
            .files
            .key_for_stream(FileScope::Role, stream)
        else {
            soma_log::fatalx!("unknown stream number");
        };
        key
    }

    fn stream(&self, key: ClientFileKey) -> Option<FileStream> {
        self.borrow
            .files()
            .with_client_file(key, |file| file.stream())
    }

    /// The wire errno of the stream's first recorded error, zero without one.
    fn error_number(&self, key: ClientFileKey) -> i32 {
        self.borrow
            .files()
            .with_client_file(key, |file| {
                FileStream::error_number(
                    file.state()
                        .error(),
                )
            })
            .unwrap_or(0)
    }

    /// The stream's operations, while it has a descriptor.
    fn port(&self, key: ClientFileKey) -> Option<Port<Fd>> {
        self.borrow
            .files()
            .with_client_file(key, |file| {
                file.state()
                    .io()?
                    .port()
            })
            .flatten()
    }

    /// Bytes the peer sent that the descriptor has not taken yet; zero without a write stream.
    fn unwritten(&self, key: ClientFileKey) -> usize {
        self.borrow
            .files()
            .with_client_file(key, |file| {
                file.state()
                    .io()
                    .map_or(0, ClientFileIo::unwritten)
            })
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    mod errors {
        use bstr::BString;
        use rustix::io::Errno;
        use soma_error::error::{ClientError, Error, Message};

        /// Given file failures and raw paths, when formatted, then libc wording and path bytes survive.
        #[test]
        fn raw_paths_preserved() {
            // Given
            let cases: &[(Errno, &[u8])] = &[
                (Errno::NOENT, b"No such file or directory"),
                (Errno::ACCESS, b"Permission denied"),
                (Errno::INTR, b"Interrupted system call"),
                (Errno::NOTDIR, b"Not a directory"),
                (Errno::ISDIR, b"Is a directory"),
                (Errno::IO, b"Input/output error"),
                (Errno::LOOP, b"Too many levels of symbolic links"),
            ];
            for &(error, reason) in cases {
                // When
                let failure = Error::from(ClientError::FileIo {
                    path: BString::from(b"/path-\xff"),
                    source: error.into(),
                });
                let actual = failure.message();
                // Then
                let mut expected = reason.to_vec();
                expected.extend_from_slice(b": /path-\xff");
                assert_eq!(actual.as_slice(), expected, "error {error:?}");
            }
        }
    }

    mod open_targets {
        use std::io::Read;
        use std::os::unix::net::UnixStream;
        use std::time::Duration;

        use soma_test_harness::local_runtime::run_local;
        use soma_test_harness::{local_runtime as task, local_runtime as time};
        use soma_tmux_ipc::frame::{FrameHeader, WIRE_HEADER_LEN};
        use soma_tmux_ipc::message_type::MessageType;

        use super::super::*;
        use crate::client::Client;
        use crate::client_view::ClientView;
        use crate::file::file_protocol::{STDIN_FD, STDOUT_FD};
        use crate::test_fixtures::{ClientFixture, ClientIoFixture, closed_sender, received_message};

        /// Path opens keep raw names, nonblocking I/O, create modes and all wire flag combinations.
        #[test]
        fn path_open_preserves_flags_modes_and_raw_bytes() {
            use std::env;
            use std::fs::{self, File};
            use std::io::Write;
            use std::os::unix::fs::PermissionsExt;

            use rustix::fs::{self as rustix_fs, Mode};
            use rustix::process;
            use soma_test_harness::child_run;
            use soma_test_harness::child_test::ChildTest;

            const CHILD: &str = "SOMA_FILE_OPEN_FLAGS_CHILD";
            if env::var_os(CHILD).is_none() {
                ChildTest::new(
                    "file::local_files::tests::open_targets::path_open_preserves_flags_modes_and_raw_bytes",
                )
                .env(CHILD, "1")
                .run();
                return;
            }
            process::umask(Mode::empty());
            let root = child_run::new_run_root("file-open-flags");
            let path = root.join(OsStr::from_bytes(b"payload-\xff"));
            let raw_path = path
                .as_os_str()
                .as_bytes();
            for (flags, expected) in [
                (OFlags::empty(), b"newsting".as_slice()),
                (OFlags::APPEND, b"existingnew"),
                (OFlags::TRUNC, b"new"),
                (OFlags::APPEND | OFlags::TRUNC, b"new"),
            ] {
                fs::write(&path, b"existing").unwrap();
                let descriptor = FileOpenTarget::Path
                    .open(raw_path, flags, FileDirection::Write, false, false)
                    .unwrap();
                let actual = rustix_fs::fcntl_getfl(&descriptor).unwrap();
                assert!(actual.contains(OFlags::NONBLOCK | OFlags::WRONLY));
                assert_eq!(actual.contains(OFlags::APPEND), flags.contains(OFlags::APPEND));
                assert!(
                    rustix_io::fcntl_getfd(&descriptor)
                        .unwrap()
                        .contains(rustix_io::FdFlags::CLOEXEC)
                );
                File::from(descriptor)
                    .write_all(b"new")
                    .unwrap();
                assert_eq!(fs::read(&path).unwrap(), expected);
                fs::remove_file(&path).unwrap();
            }
            let descriptor = FileOpenTarget::Path
                .open(raw_path, OFlags::TRUNC, FileDirection::Write, false, false)
                .unwrap();
            let file = File::from(descriptor);
            let permissions = file
                .metadata()
                .unwrap()
                .permissions();
            assert_eq!(permissions.mode() & 0o777, 0o644);
            drop(file);
            let descriptor = FileOpenTarget::Path
                .open(raw_path, OFlags::empty(), FileDirection::Read, false, false)
                .unwrap();
            assert!(
                rustix_fs::fcntl_getfl(&descriptor)
                    .unwrap()
                    .contains(OFlags::NONBLOCK)
            );
            assert!(
                rustix_io::fcntl_getfd(&descriptor)
                    .unwrap()
                    .contains(rustix_io::FdFlags::CLOEXEC)
            );
            drop(descriptor);
            fs::remove_file(&path).unwrap();
            let error = FileOpenTarget::Path
                .open(raw_path, OFlags::empty(), FileDirection::Read, false, false)
                .unwrap_err();
            assert_eq!(error.raw_os_error(), Some(rustix_io::Errno::NOENT.raw_os_error()));
            fs::remove_dir_all(root).unwrap();
        }

        /// Standard streams are cloned above fd 2 with CLOEXEC without closing the inherited stream.
        #[test]
        fn standard_stream_clones_are_independently_owned() {
            use std::os::fd::AsRawFd;

            for (direction, descriptor) in [
                (FileDirection::Read, STDIN_FD),
                (FileDirection::Write, STDOUT_FD),
                (FileDirection::Write, STDERR_FD),
            ] {
                let duplicate = FileOpenTarget::StandardStream(descriptor)
                    .open(b"-", OFlags::empty(), direction, true, false)
                    .unwrap();
                assert!(duplicate.as_raw_fd() >= 3);
                assert!(
                    rustix_io::fcntl_getfd(&duplicate)
                        .unwrap()
                        .contains(rustix_io::FdFlags::CLOEXEC)
                );
                drop(duplicate);
            }
            assert!(rustix_io::fcntl_getfd(io::stdin()).is_ok());
            assert!(rustix_io::fcntl_getfd(io::stdout()).is_ok());
            assert!(rustix_io::fcntl_getfd(io::stderr()).is_ok());
        }

        /// A file payload delivered by the peer dispatcher; open functions inspect only its payload.
        fn message(payload: &[u8]) -> PeerMessage {
            received_message(
                FrameHeader {
                    message_type: 0,
                    encoded_len: 0,
                    peer_id: 8,
                    process_id: 0,
                },
                payload,
                None,
            )
        }

        /// Uses the existing client connection fixture to observe replies on a real peer.
        fn connect_file_peer(
            clients: ClientBorrow<'_>,
            transport: &mut ClientIoFixture,
        ) -> (PeerSender, UnixStream) {
            let (socket, peer) = UnixStream::pair().unwrap();
            peer.set_nonblocking(true)
                .unwrap();
            let client = transport.connect(clients, socket.into());
            let sender = ClientView::new(clients, client)
                .read(Client::peer_sender)
                .unwrap();
            (sender, peer)
        }

        /// Reads the complete payload independently of the message codecs.
        fn read_file_frame(peer: &mut UnixStream) -> (u32, Vec<u8>) {
            let mut header = [0; WIRE_HEADER_LEN];
            peer.read_exact(&mut header)
                .unwrap();
            let kind = u32::from_ne_bytes(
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
            (kind, payload)
        }

        /// Frames are queued synchronously; completion delivery is outside these wire assertions.
        async fn flush_file_replies(transport: &mut ClientIoFixture, sender: &PeerSender) {
            time::timeout(Duration::from_secs(2), transport.flush_outbound(sender.id()))
                .await
                .unwrap()
                .unwrap();
        }

        /// Starts the I/O loop of every stream not yet started, as the role's file pass does, and returns their ports.
        fn start_io_loops(local: LocalFiles<'_>) -> Vec<Port<Fd>> {
            let mut ports = Vec::new();
            local.start_streams(|_, _, port, _| {
                task::spawn_local(
                    port.clone()
                        .io_loop(),
                );
                ports.push(port);
            });
            ports
        }

        /// The role stream a test opened.
        fn key(clients: ClientBorrow<'_>, stream: i32) -> ClientFileKey {
            ClientFiles::new(clients)
                .key_for_stream(FileScope::Role, FileStream::new(stream))
                .unwrap()
        }

        /// Successful and rejected write opens send the requested stream and their exact errno.
        #[test]
        fn write_ready_frames_preserve_stream_and_open_result() {
            run_local(|| async {
                // Given
                let mut fixture = ClientFixture::new();
                let (clients, transport) = fixture.split();
                let (sender, mut peer) = connect_file_peer(clients, transport);
                let cases: &[(i32, i32, &[u8], i32)] = &[(23, -1, b"/dev/null\0", 0), (24, 99, b"-\0", 9)];
                for &(stream, descriptor, path, error) in cases {
                    let mut payload =
                        [stream.to_ne_bytes(), descriptor.to_ne_bytes(), 0_i32.to_ne_bytes()].concat();
                    payload.extend_from_slice(path);

                    // When
                    LocalFiles::new(clients).write_open(&sender, &message(&payload), true, false);
                    flush_file_replies(transport, &sender).await;

                    // Then
                    let expected = [stream.to_ne_bytes(), error.to_ne_bytes()].concat();
                    assert_eq!(read_file_frame(&mut peer), (u32::from(MessageType::MSG_WRITE_READY), expected));
                }
            })
            .unwrap();
        }

        /// Write completion sends success or the first recorded error, not a later failure.
        #[test]
        fn write_done_frames_preserve_the_first_error() {
            run_local(|| async {
                // Given
                let mut fixture = ClientFixture::new();
                let (clients, transport) = fixture.split();
                let (sender, mut peer) = connect_file_peer(clients, transport);
                let files = ClientFiles::new(clients);
                for (stream, error) in [(23_i32, 0_i32), (24, 28)] {
                    let key = files.create_with_peer(Some(sender.clone()), FileStream::new(stream), false);
                    if error != 0 {
                        clients
                            .files()
                            .with_client_file(key, |file| {
                                file.record_error(io::Error::from_raw_os_error(error));
                                file.record_error(io::Error::from(rustix_io::Errno::IO));
                            });
                    }

                    // When
                    LocalFiles::new(clients).write_close(&message(&stream.to_ne_bytes()));
                    flush_file_replies(transport, &sender).await;

                    // Then
                    let expected = [stream.to_ne_bytes(), error.to_ne_bytes()].concat();
                    assert_eq!(read_file_frame(&mut peer), (u32::from(MessageType::MSG_WRITE_DONE), expected));
                }
            })
            .unwrap();
        }

        /// A rejected read descriptor replies with EBADF and the original stream.
        #[test]
        fn failed_read_open_frame_preserves_errno() {
            run_local(|| async {
                // Given
                let mut fixture = ClientFixture::new();
                let (clients, transport) = fixture.split();
                let (sender, mut peer) = connect_file_peer(clients, transport);
                let mut payload = [23_i32.to_ne_bytes(), 99_i32.to_ne_bytes()].concat();
                payload.extend_from_slice(b"-\0");

                // When
                LocalFiles::new(clients).read_open(&sender, &message(&payload), true, false);
                flush_file_replies(transport, &sender).await;

                // Then
                let expected = [23_i32.to_ne_bytes(), 9_i32.to_ne_bytes()].concat();
                assert_eq!(read_file_frame(&mut peer), (u32::from(MessageType::MSG_READ_DONE), expected));
            })
            .unwrap();
        }

        /// A read stream sends its bytes as MSG_READ, then MSG_READ_DONE at EOF, and closes its descriptor.
        #[test]
        fn a_read_stream_sends_its_data_then_done_at_eof() {
            use std::fs;

            use soma_test_harness::child_run;
            let root = child_run::new_run_root("file-read-stream");
            let path = root.join("payload");
            fs::write(&path, b"raw\0\xff").unwrap();
            run_local(|| async {
                // Given
                let mut fixture = ClientFixture::new();
                let (clients, transport) = fixture.split();
                let (sender, mut peer) = connect_file_peer(clients, transport);
                let local = LocalFiles::new(clients);
                let open = message::file::ReadOpen {
                    stream: 23,
                    fd: -1,
                    path: Some(
                        path.as_os_str()
                            .as_bytes(),
                    ),
                }
                .encode();
                local.read_open(&sender, &message(open.payload()), false, false);
                let key = key(clients, 23);
                let [port] = start_io_loops(local)
                    .try_into()
                    .unwrap();

                // When: the session's reads, as the role runs them
                let mut reads = 0;
                while local.stream_read(
                    key,
                    port.read()
                        .await,
                ) {
                    reads += 1;
                }
                flush_file_replies(transport, &sender).await;

                // Then
                assert_eq!(reads, 1);
                let data = [
                    23_i32
                        .to_ne_bytes()
                        .as_slice(),
                    b"raw\0\xff",
                ]
                .concat();
                assert_eq!(read_file_frame(&mut peer), (u32::from(MessageType::MSG_READ), data));
                let done = [23_i32.to_ne_bytes(), 0_i32.to_ne_bytes()].concat();
                assert_eq!(read_file_frame(&mut peer), (u32::from(MessageType::MSG_READ_DONE), done));
                assert!(!port.is_open(), "EOF closes the descriptor");
            })
            .unwrap();
            fs::remove_dir_all(root).unwrap();
        }

        /// Cancel replies with a successful ReadDone, not the stored error, and closes the stream at once.
        #[test]
        fn a_cancelled_read_reports_success_and_closes() {
            run_local(|| async {
                // Given
                let mut fixture = ClientFixture::new();
                let (clients, transport) = fixture.split();
                let (sender, mut peer) = connect_file_peer(clients, transport);
                let local = LocalFiles::new(clients);
                let open = message::file::ReadOpen {
                    stream: 23,
                    fd: -1,
                    path: Some(b"/dev/zero"),
                }
                .encode();
                local.read_open(&sender, &message(open.payload()), false, false);
                clients
                    .files()
                    .with_client_file(key(clients, 23), |file| {
                        file.record_error(io::Error::from(rustix_io::Errno::IO))
                    });
                let [port] = start_io_loops(local)
                    .try_into()
                    .unwrap();

                // When
                local.read_cancel(&message(&23_i32.to_ne_bytes()));
                flush_file_replies(transport, &sender).await;

                // Then
                let expected = [23_i32.to_ne_bytes(), 0_i32.to_ne_bytes()].concat();
                assert_eq!(read_file_frame(&mut peer), (u32::from(MessageType::MSG_READ_DONE), expected));
                assert!(!port.is_open());
            })
            .unwrap();
        }

        /// A closed write stream finishes only once its queued bytes reach the file, then reports success.
        #[test]
        fn a_closed_write_finishes_after_its_queue_drains() {
            use std::fs;

            use soma_test_harness::child_run;
            // Given
            let root = child_run::new_run_root("file-open-target");
            let path = root.join("payload");
            run_local(|| async {
                let mut fixture = ClientFixture::new();
                let (clients, transport) = fixture.split();
                let (sender, mut peer) = connect_file_peer(clients, transport);
                let local = LocalFiles::new(clients);
                let open = message::file::WriteOpen {
                    stream: 7,
                    fd: -1,
                    flags: OFlags::TRUNC.bits() as i32,
                    path: Some(
                        path.as_os_str()
                            .as_encoded_bytes(),
                    ),
                }
                .encode();
                local.write_open(&sender, &message(open.payload()), false, false);
                let data = message::file::WriteData {
                    stream: 7,
                    data: b"raw\0\xff",
                }
                .encode();
                local.write_data(&message(data.payload()));
                local.write_close(&message(&7_i32.to_ne_bytes()));
                let key = key(clients, 7);
                assert!(local.unwritten(key) != 0, "close waits for the queued bytes");
                let [port] = start_io_loops(local)
                    .try_into()
                    .unwrap();

                // When: the session's progress, as the role runs it
                while local.stream_written(
                    key,
                    port.written()
                        .await,
                ) {}
                flush_file_replies(transport, &sender).await;

                // Then
                assert_eq!(fs::read(&path).unwrap(), b"raw\0\xff", "path target changed output bytes");
                let ready = [7_i32.to_ne_bytes(), 0_i32.to_ne_bytes()].concat();
                assert_eq!(read_file_frame(&mut peer), (u32::from(MessageType::MSG_WRITE_READY), ready.clone()));
                assert_eq!(read_file_frame(&mut peer), (u32::from(MessageType::MSG_WRITE_DONE), ready));
            })
            .unwrap();
            fs::remove_dir_all(root).unwrap();
        }

        /// A write failure before close closes the descriptor; the peer's close then reports the failure's errno.
        #[test]
        fn a_write_failure_reports_its_errno_when_the_peer_closes() {
            run_local(|| async {
                // Given
                let mut fixture = ClientFixture::new();
                let (clients, transport) = fixture.split();
                let (sender, mut peer) = connect_file_peer(clients, transport);
                let local = LocalFiles::new(clients);
                let open = message::file::WriteOpen {
                    stream: 7,
                    fd: -1,
                    flags: 0,
                    path: Some(b"/dev/full"),
                }
                .encode();
                local.write_open(&sender, &message(open.payload()), false, false);
                let data = message::file::WriteData {
                    stream: 7,
                    data: b"x",
                }
                .encode();
                local.write_data(&message(data.payload()));
                let key = key(clients, 7);
                let [port] = start_io_loops(local)
                    .try_into()
                    .unwrap();

                // When
                assert!(
                    !local.stream_written(
                        key,
                        port.written()
                            .await
                    )
                );
                assert!(!port.is_open(), "a failed write closes the descriptor");
                local.write_close(&message(&7_i32.to_ne_bytes()));
                flush_file_replies(transport, &sender).await;

                // Then
                let ready = [7_i32.to_ne_bytes(), 0_i32.to_ne_bytes()].concat();
                assert_eq!(read_file_frame(&mut peer), (u32::from(MessageType::MSG_WRITE_READY), ready));
                let done = [
                    7_i32.to_ne_bytes(),
                    rustix_io::Errno::NOSPC
                        .raw_os_error()
                        .to_ne_bytes(),
                ]
                .concat();
                assert_eq!(read_file_frame(&mut peer), (u32::from(MessageType::MSG_WRITE_DONE), done));
            })
            .unwrap();
        }

        /// Given wrong-direction or unknown wire descriptors, when opened, then no descriptor is installed.
        #[test]
        fn wrong_direction_and_unknown_streams_are_rejected() {
            run_local(|| async {
                // Given
                let mut fixture = ClientFixture::new();
                let (clients, transport) = fixture.split();
                let peer = closed_sender(transport.peers_mut());
                let local = LocalFiles::new(clients);
                let mut stream = 10;
                for write in [false, true] {
                    for descriptor in [if write { STDIN_FD } else { STDOUT_FD }, -2, 99] {
                        let payload = if write {
                            message::file::WriteOpen {
                                stream,
                                fd: descriptor,
                                flags: 0,
                                path: Some(b""),
                            }
                            .encode()
                            .payload()
                            .to_vec()
                        } else {
                            message::file::ReadOpen {
                                stream,
                                fd: descriptor,
                                path: Some(b""),
                            }
                            .encode()
                            .payload()
                            .to_vec()
                        };
                        let message = message(&payload);
                        // When
                        if write {
                            local.write_open(&peer, &message, true, false);
                        } else {
                            local.read_open(&peer, &message, true, false);
                        }
                        // Then
                        assert!(
                            clients
                                .files()
                                .with_client_file(key(clients, stream), |file| file
                                    .state()
                                    .io()
                                    .is_none())
                                .unwrap(),
                            "installed target {descriptor} for write={write}"
                        );
                        stream += 1;
                    }
                }
            })
            .unwrap();
        }
    }
}
