use std::io;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::pin::Pin;
use std::task::{Context, Poll};

use rustix::io as rustix_io;
use rustix::termios::{self, OptionalActions, QueueSelector, Termios, Winsize};
use soma_resource::stream::{BlockingMode, Stream};
use tokio::io::{AsyncRead, AsyncWrite, Interest, ReadBuf};

use crate::stream::async_descriptor::AsyncDescriptor;
use crate::terminal;

/// A client's terminal, adapted to Tokio's byte-stream traits without taking over its blocking mode.
///
/// The terminal belongs to the client process too, and a descriptor's blocking mode is shared by everyone holding
/// it. tmux switches it to nonblocking only while the terminal is started (`tty_start_tty()`) and back when it stops
/// (`tty_stop_tty()`), so a client that never attaches, or detaches, leaves its terminal as it found it. This stream
/// therefore registers the descriptor as it is; the owner sets nonblocking mode before letting it be read or written.
#[derive(Debug)]
pub struct TtyStream {
    descriptor: AsyncDescriptor,
}

impl TtyStream {
    /// Takes ownership of a terminal descriptor and registers it with Tokio, leaving its blocking mode unchanged.
    ///
    /// # Errors
    ///
    /// Returns the registration error; the descriptor is closed on failure.
    ///
    /// # Panics
    ///
    /// Panics if no Tokio I/O runtime is entered.
    pub fn new(fd: OwnedFd) -> io::Result<Self> {
        Ok(Self {
            descriptor: AsyncDescriptor::register(fd, Interest::READABLE | Interest::WRITABLE)?,
        })
    }
}

impl AsyncRead for TtyStream {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        self.descriptor
            .poll_read(cx, buf, /* eio_is_eof */ false)
    }
}

impl AsyncWrite for TtyStream {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        self.descriptor
            .poll_write(cx, bytes)
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    /// A terminal has no write half-close.
    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

impl Stream for TtyStream {
    fn terminal_size(&self) -> io::Result<Winsize> {
        terminal::terminal_size(
            self.descriptor
                .fd(),
        )
    }

    fn termios(&self) -> io::Result<Termios> {
        termios::tcgetattr(
            self.descriptor
                .fd(),
        )
        .map_err(io::Error::from)
    }

    fn apply_termios(&self, settings: &Termios) -> io::Result<()> {
        terminal::apply_termios(
            self.descriptor
                .fd(),
            OptionalActions::Now,
            settings,
        )
    }

    fn discard_output(&self) -> io::Result<()> {
        termios::tcflush(
            self.descriptor
                .fd(),
            QueueSelector::OFlush,
        )
        .map_err(io::Error::from)
    }

    fn set_blocking_mode(&self, mode: BlockingMode) -> io::Result<()> {
        let is_nonblocking = mode == BlockingMode::Nonblocking;
        terminal::set_nonblocking(
            self.descriptor
                .fd(),
            is_nonblocking,
        )
    }

    fn write_immediate(&self, bytes: &[u8]) -> io::Result<usize> {
        rustix_io::write(
            self.descriptor
                .fd(),
            bytes,
        )
        .map_err(io::Error::from)
    }

    fn fd(&self) -> Option<BorrowedFd<'_>> {
        Some(
            self.descriptor
                .fd(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::os::fd::AsFd;
    use std::time::Duration;

    use rustix::fs::{self, OFlags};
    use rustix::io as rustix_io;
    use soma_test_harness::{child_test, local_runtime};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::time;

    use super::*;
    use crate::test_fixtures;

    #[test]
    fn termios_port_distinguishes_unsupported_from_a_dropped_stream() -> io::Result<()> {
        use std::rc::Rc;

        use rustix::fs::MemfdFlags;
        use soma_resource::io::Io;
        use soma_resource::kind::Tty;

        use crate::stream::blocking_fd_stream::BlockingFdStream;

        const CHILD_ENV: &str = "SOMA_TTY_PORT_TERMIOS_CHILD";
        if env::var_os(CHILD_ENV).is_none() {
            child_test::run_isolated_child(
                CHILD_ENV,
                "stream::tty_stream::tests::termios_port_distinguishes_unsupported_from_a_dropped_stream",
            );
            return Ok(());
        }

        let (_master, slave) = test_fixtures::open_pty()?;
        let settings = termios::tcgetattr(&slave)?;
        let io = Rc::new(Io::default());
        let stream = BlockingFdStream::new(fs::memfd_create("unsupported-termios", MemfdFlags::CLOEXEC)?);
        let handle = io.open::<Tty>(Box::new(stream));
        let port = io.port(handle.reference());

        let error = port
            .apply_termios(&settings)
            .unwrap()
            .unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::Unsupported);

        drop(handle);

        assert!(
            port.apply_termios(&settings)
                .is_none()
        );
        Ok(())
    }

    #[test]
    fn controls_read_apply_discard_toggle_and_write_the_terminal() -> io::Result<()> {
        const CHILD_ENV: &str = "SOMA_TTY_CONTROLS_CHILD";
        if env::var_os(CHILD_ENV).is_none() {
            child_test::run_isolated_child(
                CHILD_ENV,
                "stream::tty_stream::tests::controls_read_apply_discard_toggle_and_write_the_terminal",
            );
            return Ok(());
        }

        local_runtime::run_local(|| async {
            let (master, slave) = test_fixtures::open_pty()?;
            let master_flags = fs::fcntl_getfl(&master)?;
            fs::fcntl_setfl(&master, master_flags | OFlags::NONBLOCK)?;
            let slave_copy = slave.try_clone()?;
            let stream = TtyStream::new(slave)?;
            let flags = fs::fcntl_getfl(&slave_copy)?;

            terminal::set_terminal_size(master.as_fd(), (113, 37), (9, 18))?;
            let size = stream.terminal_size()?;

            assert_eq!((size.ws_col, size.ws_row, size.ws_xpixel, size.ws_ypixel), (113, 37, 1017, 666));
            let mut settings = stream.termios()?;
            settings.make_raw();

            stream.apply_termios(&settings)?;
            let actual = termios::tcgetattr(&slave_copy)?;

            assert_eq!(actual.local_modes, settings.local_modes);
            assert_eq!(actual.input_modes, settings.input_modes);

            stream.set_blocking_mode(BlockingMode::Nonblocking)?;

            assert_eq!(fs::fcntl_getfl(&slave_copy)?, flags | OFlags::NONBLOCK);

            rustix_io::write(&master, b"key")?;
            stream.discard_output()?;
            let written = stream.write_immediate(b"out")?;

            assert_eq!(written, 3);
            assert!(terminal::has_pending_data(master.as_fd()));
            let mut bytes = [0; 3];
            assert_eq!(rustix_io::read(&master, &mut bytes)?, 3);
            assert_eq!(&bytes, b"out");
            assert!(terminal::has_pending_data(slave_copy.as_fd()), "discarding output must retain input");
            assert_eq!(rustix_io::read(&slave_copy, &mut bytes)?, 3);
            assert_eq!(&bytes, b"key");

            let mut blocked = false;
            for _ in 0..1024 {
                match stream.write_immediate(&[b'x'; 4096]) {
                    Ok(_) => {}
                    Err(error) => {
                        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
                        blocked = true;
                        break;
                    }
                }
            }

            assert!(blocked, "immediate writes must surface WouldBlock rather than wait");

            stream.discard_output()?;
            stream.set_blocking_mode(BlockingMode::Blocking)?;

            assert_eq!(fs::fcntl_getfl(&slave_copy)?, flags - OFlags::NONBLOCK);
            Ok(())
        })?
    }

    #[test]
    fn terminal_controls_keep_non_terminal_errors() -> io::Result<()> {
        use std::os::unix::net::UnixStream;

        local_runtime::run_local(|| async {
            let (socket, _peer) = UnixStream::pair()?;
            let stream = TtyStream::new(socket.into())?;

            let errors = [
                stream
                    .terminal_size()
                    .unwrap_err(),
                stream
                    .termios()
                    .unwrap_err(),
                stream
                    .discard_output()
                    .unwrap_err(),
            ];

            for error in errors {
                assert_eq!(error.raw_os_error(), Some(rustix_io::Errno::NOTTY.raw_os_error()));
            }

            Ok(())
        })?
    }

    /// Opening leaves a blocking terminal blocking; once its owner makes it nonblocking, it reads and writes.
    #[test]
    fn the_owner_decides_the_blocking_mode() -> io::Result<()> {
        local_runtime::run_local(|| async {
            // Given
            let (master, slave) = test_fixtures::open_pty()?;
            let flags = fs::fcntl_getfl(&slave)?;
            fs::fcntl_setfl(&slave, flags - OFlags::NONBLOCK)?;

            // When
            let mut stream = TtyStream::new(slave)?;

            // Then
            let fd = stream
                .fd()
                .expect("a terminal stream lends its descriptor");
            assert!(!fs::fcntl_getfl(fd)?.contains(OFlags::NONBLOCK), "opening changed the blocking mode");
            let flags = fs::fcntl_getfl(fd)?;
            fs::fcntl_setfl(fd, flags | OFlags::NONBLOCK)?;
            rustix_io::write(master.as_fd(), b"key\n")?;
            let mut bytes = [0; 4];
            time::timeout(Duration::from_secs(2), stream.read_exact(&mut bytes)).await??;
            assert_eq!(&bytes, b"key\n");
            time::timeout(Duration::from_secs(2), stream.write_all(b"out")).await??;
            Ok(())
        })?
    }
}
