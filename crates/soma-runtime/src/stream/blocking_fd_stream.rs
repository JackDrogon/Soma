use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::pin::Pin;
use std::task::{Context, Poll};

use rustix::io::{self as rustix_io, Errno};
use soma_resource::stream::Stream;
use soma_resource_probe::witness::descriptor::Descriptor;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// A descriptor that is always ready -- a regular file or a memory device -- read and written inline.
///
/// The reactor cannot wait on these descriptors (epoll rejects them). Upstream's `poll(2)` reports them always
/// ready, so its bufferevents read and write them synchronously in the event loop, and a write error reaches the
/// write callback at once. This stream does the same: every poll completes. `tokio::fs::File` would instead finish
/// writes on a blocking thread and report their errors only on a later call.
///
/// # Blocking
///
/// Reads and writes **block the calling thread**: `O_NONBLOCK` has no effect on regular files, so a slow disk or
/// network filesystem stalls whichever thread polls this stream -- today the role's single core thread, as upstream
/// stalls its event loop. The stream is `Send + Sync` (an owned fd and a witness), so nothing stops a multi-threaded
/// core from polling it; that core must instead move it to a blocking pool (`tokio::fs::File`, accepting the later
/// error report), or polling it will stall every task sharing that worker.
///
/// # Examples
///
/// ```
/// use soma_runtime::stream::blocking_fd_stream::BlockingFdStream;
/// use tokio::io::AsyncReadExt;
///
/// let null = std::fs::File::open("/dev/null")?;
/// let mut stream = BlockingFdStream::new(null.into());
/// let mut bytes = Vec::new();
/// let runtime = soma_runtime::runtime_startup::build_current_thread()?;
/// runtime.block_on(stream.read_to_end(&mut bytes))?;
/// assert!(bytes.is_empty());
/// # Ok::<(), std::io::Error>(())
/// ```
#[derive(Debug)]
pub struct BlockingFdStream {
    fd: Descriptor<OwnedFd>,
}

impl BlockingFdStream {
    /// Takes ownership of `fd`; nothing is registered with the reactor.
    #[must_use]
    pub fn new(fd: OwnedFd) -> Self {
        Self {
            fd: Descriptor::owned(fd),
        }
    }

    /// Makes one system call, retrying only interruptions.
    fn call<T>(&self, mut call: impl FnMut(BorrowedFd<'_>) -> Result<T, Errno>) -> io::Result<T> {
        loop {
            match call(
                self.fd
                    .as_fd(),
            ) {
                Err(Errno::INTR) => {}
                result => return result.map_err(io::Error::from),
            }
        }
    }
}

impl AsyncRead for BlockingFdStream {
    fn poll_read(self: Pin<&mut Self>, _cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let read = self.call(|fd| rustix_io::read(fd, buf.initialize_unfilled()))?;
        buf.advance(read);
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for BlockingFdStream {
    fn poll_write(self: Pin<&mut Self>, _cx: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        Poll::Ready(self.call(|fd| rustix_io::write(fd, bytes)))
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

impl Stream for BlockingFdStream {
    fn fd(&self) -> Option<BorrowedFd<'_>> {
        Some(
            self.fd
                .as_fd(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use soma_test_harness::child_run;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;
    use crate::runtime_startup;

    /// The `# Blocking` note relies on this: a multi-threaded core could poll the stream from any worker.
    #[test]
    fn the_stream_may_cross_threads() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<BlockingFdStream>();
    }

    #[test]
    fn writes_then_reads_a_regular_file_and_reports_a_full_device() -> io::Result<()> {
        let root = child_run::new_run_root("immediate-stream");
        let path = root.join("payload");
        runtime_startup::build_current_thread()?.block_on(async {
            let mut writer = BlockingFdStream::new(fs::File::create(&path)?.into());
            writer
                .write_all(b"raw\0\xff")
                .await?;
            let mut reader = BlockingFdStream::new(fs::File::open(&path)?.into());
            let mut bytes = Vec::new();
            reader
                .read_to_end(&mut bytes)
                .await?;
            assert_eq!(bytes, b"raw\0\xff");

            let mut full = BlockingFdStream::new(
                fs::OpenOptions::new()
                    .write(true)
                    .open("/dev/full")?
                    .into(),
            );
            let error = full
                .write(b"x")
                .await
                .unwrap_err();
            assert_eq!(error.raw_os_error(), Some(Errno::NOSPC.raw_os_error()));
            Ok::<(), io::Error>(())
        })?;
        fs::remove_dir_all(root)
    }
}
