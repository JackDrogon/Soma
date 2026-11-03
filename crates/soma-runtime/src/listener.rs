use std::io;
use std::os::fd::OwnedFd;
use std::task::{Context, Poll};

use rustix::net::{self, SocketFlags};
use soma_resource::listener::Accept;
use tokio::io::Interest;

use crate::stream::async_descriptor::AsyncDescriptor;

/// A nonblocking Unix listener whose accepted descriptors have no reactor registration.
///
/// The listener carries its census witness until drop, which closes it and its reactor registration.
pub struct ListenerSocket {
    descriptor: AsyncDescriptor,
}

impl ListenerSocket {
    /// Registers an already nonblocking listener with the current Tokio I/O runtime.
    /// The caller must set nonblocking mode before transferring ownership here; flags are not changed.
    ///
    /// # Errors
    /// Returns the reactor-registration error, closing the listener on failure.
    ///
    /// # Panics
    /// Panics if no Tokio I/O runtime is entered.
    pub fn new(fd: OwnedFd) -> io::Result<Self> {
        Ok(Self {
            descriptor: AsyncDescriptor::register(fd, Interest::READABLE)?,
        })
    }
}

impl Accept for ListenerSocket {
    fn poll_accept(&self, cx: &mut Context<'_>) -> Poll<io::Result<OwnedFd>> {
        self.descriptor
            .poll_call(
                cx,
                Interest::READABLE,
                |fd| net::accept_with(fd, SocketFlags::NONBLOCK | SocketFlags::CLOEXEC).map_err(io::Error::from),
                // One accepted connection says nothing about the remaining backlog.
                |_| false,
            )
    }
}

#[cfg(test)]
mod tests {
    use std::future::{self, Future};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;
    use std::pin::pin;
    use std::task::{Context, Waker};
    use std::time::Duration;
    use std::{fs, process};

    use rustix::fs::{self as rustix_fs, OFlags};
    use rustix::io::{self as rustix_io, FdFlags};
    use soma_test_harness::{child_test, local_runtime};
    use tokio::{task, time};

    use super::*;

    const TEST_TIMEOUT: Duration = Duration::from_secs(2);

    /// Owns each test's listener and socket path, unlinking only the path it created.
    struct ListenerFixture {
        listener: ListenerSocket,
        path: PathBuf,
    }

    impl ListenerFixture {
        fn new(case: &str) -> io::Result<Self> {
            let path = child_test::repo_root()
                .join("_ref/tmp")
                .join(format!("descriptor-listener-{}-{case}.sock", process::id()));
            let listener = UnixListener::bind(&path)?;
            listener.set_nonblocking(/* nonblocking */ true)?;

            Ok(Self {
                listener: ListenerSocket::new(listener.into())?,
                path,
            })
        }
    }

    impl Drop for ListenerFixture {
        fn drop(&mut self) {
            fs::remove_file(&self.path).expect("the test's listener path must be removed");
        }
    }

    #[test]
    fn accepted_descriptors_are_nonblocking_and_close_on_exec() -> io::Result<()> {
        local_runtime::run_local(|| async {
            let fixture = ListenerFixture::new("flags")?;
            let _client = UnixStream::connect(&fixture.path)?;

            let accepted = time::timeout(
                TEST_TIMEOUT,
                future::poll_fn(|cx| {
                    fixture
                        .listener
                        .poll_accept(cx)
                }),
            )
            .await??;

            assert!(rustix_fs::fcntl_getfl(&accepted)?.contains(OFlags::NONBLOCK));
            assert!(rustix_io::fcntl_getfd(&accepted)?.contains(FdFlags::CLOEXEC));
            Ok(())
        })?
    }

    #[test]
    fn accept_waits_until_a_client_connects() -> io::Result<()> {
        local_runtime::run_local(|| async {
            let fixture = ListenerFixture::new("wait")?;
            let mut accepting = pin!(future::poll_fn(|cx| fixture
                .listener
                .poll_accept(cx)));
            let mut context = Context::from_waker(Waker::noop());
            assert!(
                accepting
                    .as_mut()
                    .poll(&mut context)
                    .is_pending()
            );

            task::yield_now().await;

            assert!(
                accepting
                    .as_mut()
                    .poll(&mut context)
                    .is_pending()
            );
            let _client = UnixStream::connect(&fixture.path)?;

            let _accepted = time::timeout(TEST_TIMEOUT, accepting).await??;
            Ok(())
        })?
    }

    #[test]
    fn a_non_readable_listener_yields_pending_first() -> io::Result<()> {
        local_runtime::run_local(|| async {
            let fixture = ListenerFixture::new("pending")?;
            let mut accepting = pin!(future::poll_fn(|cx| fixture
                .listener
                .poll_accept(cx)));
            let mut context = Context::from_waker(Waker::noop());

            assert!(
                accepting
                    .as_mut()
                    .poll(&mut context)
                    .is_pending()
            );
            Ok(())
        })?
    }
}
