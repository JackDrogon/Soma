use std::os::fd::OwnedFd;
use std::task::{Context, Poll};
use std::{future, io};

/// An adapter that accepts connections without registering them with a reactor.
///
/// Each successful poll transfers one nonblocking, close-on-exec descriptor to the caller. The descriptor must
/// have no reactor registration: its next owner chooses how to open it. A pending poll must arrange a wake when
/// another accept attempt can make progress. Dropping the adapter closes its listening socket.
pub trait Accept {
    /// Waits for one connection, preserving accept errors so the caller can apply its retry policy.
    fn poll_accept(&self, cx: &mut Context<'_>) -> Poll<io::Result<OwnedFd>>;
}

/// A listening resource whose single owner accepts connections and closes the socket on drop.
///
/// It is not a stream-table entry: a listener is not a byte stream and has only one user, so it needs neither
/// shared stream references nor a read/write loop.
pub struct Listener {
    adapter: Box<dyn Accept>,
}

impl Listener {
    /// Keeps the role's accepting adapter outside the byte-stream table.
    pub(crate) fn new(adapter: Box<dyn Accept>) -> Self {
        Self {
            adapter,
        }
    }

    /// Waits for an unregistered, nonblocking, close-on-exec connection descriptor.
    ///
    /// # Errors
    /// Returns the adapter's error unchanged; retry and fatal-error policy belongs to the caller.
    pub async fn accept(&self) -> io::Result<OwnedFd> {
        future::poll_fn(|cx| {
            self.adapter
                .poll_accept(cx)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs::File;
    use std::future::Future;
    use std::os::fd::AsRawFd;
    use std::pin::pin;
    use std::task::Waker;

    use super::*;

    /// Supplies a scripted result after an optional pending poll, without sockets or a runtime.
    struct FakeAccept {
        result: Cell<Option<io::Result<OwnedFd>>>,
        is_pending: Cell<bool>,
    }

    impl Accept for FakeAccept {
        fn poll_accept(&self, cx: &mut Context<'_>) -> Poll<io::Result<OwnedFd>> {
            if self
                .is_pending
                .replace(/* pending */ false)
            {
                cx.waker()
                    .wake_by_ref();
                return Poll::Pending;
            }

            Poll::Ready(
                self.result
                    .take()
                    .expect("the fake accepts once"),
            )
        }
    }

    #[test]
    fn accept_yields_the_adapters_descriptor() {
        let descriptor: OwnedFd = File::open("/dev/null")
            .unwrap()
            .into();
        let expected = descriptor.as_raw_fd();
        let listener = Listener::new(Box::new(FakeAccept {
            result: Cell::new(Some(Ok(descriptor))),
            is_pending: Cell::new(/* pending */ false),
        }));
        let mut accepting = pin!(listener.accept());
        let mut cx = Context::from_waker(Waker::noop());

        let Poll::Ready(Ok(accepted)) = accepting
            .as_mut()
            .poll(&mut cx)
        else {
            panic!("the adapter's ready descriptor must complete accept");
        };

        assert_eq!(accepted.as_raw_fd(), expected);
    }

    #[test]
    fn accept_waits_while_the_adapter_is_pending() {
        let descriptor: OwnedFd = File::open("/dev/null")
            .unwrap()
            .into();
        let expected = descriptor.as_raw_fd();
        let listener = Listener::new(Box::new(FakeAccept {
            result: Cell::new(Some(Ok(descriptor))),
            is_pending: Cell::new(/* pending */ true),
        }));
        let mut accepting = pin!(listener.accept());
        let mut cx = Context::from_waker(Waker::noop());

        assert!(
            accepting
                .as_mut()
                .poll(&mut cx)
                .is_pending()
        );

        let Poll::Ready(Ok(accepted)) = accepting
            .as_mut()
            .poll(&mut cx)
        else {
            panic!("accept must resume when the adapter becomes ready");
        };

        assert_eq!(accepted.as_raw_fd(), expected);
    }

    #[test]
    fn accept_preserves_the_adapters_error() {
        let listener = Listener::new(Box::new(FakeAccept {
            result: Cell::new(Some(Err(io::Error::from_raw_os_error(24)))),
            is_pending: Cell::new(/* pending */ false),
        }));
        let mut accepting = pin!(listener.accept());
        let mut cx = Context::from_waker(Waker::noop());

        let Poll::Ready(Err(error)) = accepting
            .as_mut()
            .poll(&mut cx)
        else {
            panic!("accept must return the adapter's error");
        };

        assert_eq!(error.raw_os_error(), Some(24));
    }
}
