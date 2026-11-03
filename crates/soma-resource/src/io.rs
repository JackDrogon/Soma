use std::cell::RefCell;
use std::collections::HashMap;
use std::io;
use std::os::fd::OwnedFd;
use std::rc::Rc;

use soma_slots::slot_map::SlotMap;

use crate::child_wait::{ChildEntry, ChildWait};
use crate::entry::Entry;
use crate::handle::{Handle, Ref, ResourceKey};
use crate::kind::ByteStream;
use crate::listener::{Accept, Listener};
use crate::port::Port;
use crate::stream::Stream;

/// The descriptor semantics the owner needs from the role's stream adapter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DescriptorClass {
    /// A PTY master whose slave-close EIO is read as EOF.
    Pty,
    /// A pollable pipe or socket-like descriptor with ordinary byte I/O.
    Pipe,
    /// An attached terminal whose inherited blocking mode is preserved when opened.
    Terminal,
    /// A Unix socket whose reads and writes can carry descriptors; the caller supplies it nonblocking.
    Socket,
    /// Classify the descriptor itself: regular files and memory devices block, others poll.
    File,
}

/// Opens descriptors with the adapters installed once by the role.
///
/// A new resource kind adds a method here, not another parameter to the role's resource table. Each method takes
/// descriptor ownership: failure closes it and preserves the I/O error.
pub trait DescriptorOpener {
    /// Opens a byte stream with the semantics its owner requests.
    fn open_stream(&self, class: DescriptorClass, fd: OwnedFd) -> io::Result<Box<dyn Stream>>;

    /// Opens an already nonblocking listener, whose accepted descriptors remain unregistered.
    fn open_listener(&self, fd: OwnedFd) -> io::Result<Box<dyn Accept>>;
}

/// A role-local resource table, shared by the role root and its I/O loop tasks through `Rc`.
///
/// The stream lives in its entry, not the I/O loop: removing the entry closes its fd in the same
/// turn as the close request, as upstream's synchronous destruction does. I/O loop ownership would
/// delay that close until its next scheduled turn. This also permits synchronous descriptor
/// controls and detach. Every table borrow ends within the operation or a single future poll.
/// Operations on one stream go through its [`Port`]. The table also holds the children the role expects to reap
/// ([`ChildWait`]), keyed by process ID.
#[derive(Default)]
pub struct Io {
    opener: Option<&'static dyn DescriptorOpener>,
    /// Synchronous callers and I/O loops borrow the same stream ownership, never across an await.
    pub(crate) entries: RefCell<SlotMap<ResourceKey, Entry>>,
    /// Expected children; an entry lives exactly as long as its `ChildWait`.
    pub(crate) children: RefCell<HashMap<u32, ChildEntry>>,
}

impl Io {
    /// Creates a table using the role's adapter to open descriptors.
    /// [`Self::default`] instead accepts only streams already constructed by the caller.
    #[must_use]
    pub fn new(opener: &'static dyn DescriptorOpener) -> Self {
        Self {
            opener: Some(opener),
            ..Self::default()
        }
    }

    /// Opens and stores a descriptor with the installed adapter; the caller separately spawns its I/O loop.
    ///
    /// # Errors
    /// Returns `Unsupported` if no opener is installed, otherwise the adapter's error. Both close the descriptor
    /// without adding an entry.
    pub fn open_descriptor<K: ByteStream>(
        self: &Rc<Self>,
        fd: OwnedFd,
        class: DescriptorClass,
    ) -> io::Result<Handle<K>> {
        let stream = self
            .opener()?
            .open_stream(class, fd)?;

        Ok(self.open(stream))
    }

    /// Opens a listener without adding a byte-stream entry; its owner separately runs the accept loop.
    ///
    /// # Errors
    /// Returns `Unsupported` if no opener is installed, otherwise the adapter's error. Both close the descriptor.
    pub fn open_listener(&self, fd: OwnedFd) -> io::Result<Listener> {
        let adapter = self
            .opener()?
            .open_listener(fd)?;
        Ok(Listener::new(adapter))
    }

    /// Requires the role's installed adapter before transferring any descriptor ownership.
    fn opener(&self) -> io::Result<&'static dyn DescriptorOpener> {
        self.opener
            .ok_or_else(|| io::ErrorKind::Unsupported.into())
    }

    /// Registers a child the role has just started, before the signal phase can reap it.
    ///
    /// # Panics
    ///
    /// Panics if `pid` is already registered: a live process ID names one child.
    #[must_use]
    pub fn expect_child(self: &Rc<Self>, pid: u32) -> ChildWait {
        let previous = self
            .children
            .borrow_mut()
            .insert(pid, ChildEntry::default());
        assert!(previous.is_none(), "child {pid} is already expected");
        ChildWait::new(Rc::clone(self), pid)
    }

    /// Hands a reaped child's raw wait status to its [`ChildWait`], waking the waiter; the role's signal phase calls
    /// this for every exited child. Returns whether the child was expected.
    pub fn complete_wait(&self, pid: u32, status: i32) -> bool {
        let waker = {
            let mut children = self
                .children
                .borrow_mut();
            let Some(entry) = children.get_mut(&pid) else {
                return false;
            };
            entry.complete(status)
        };
        // Waking only queues the task, but it must not run inside the table borrow.
        if let Some(waker) = waker {
            waker.wake();
        }
        true
    }

    /// Stores a stream and returns its single owner; the caller separately spawns its I/O loop.
    #[must_use]
    pub fn open<K: ByteStream>(self: &Rc<Self>, stream: Box<dyn Stream>) -> Handle<K> {
        let key = self
            .entries
            .borrow_mut()
            .insert(Entry::new(stream));
        Handle::new(key, Rc::downgrade(self))
    }

    /// Returns the operations on the stream `r` names; a stale name gives a port whose stream is gone.
    #[must_use]
    pub fn port<K>(self: &Rc<Self>, r: Ref<K>) -> Port<K> {
        Port::new(Rc::clone(self), r)
    }

    /// Counts entries for the role's resource census; a stale-but-unclosed handle keeps its entry.
    #[must_use]
    pub fn stream_count(&self) -> usize {
        self.entries
            .borrow()
            .len()
    }

    /// Returns retained input plus queued output bytes and their buffer capacities across all entries.
    ///
    /// The role's resource census counts this table's payload, including failed streams retained
    /// by their owners. Input temporarily moved out with [`Port::take_unread`] is not in the table.
    #[must_use]
    pub fn payload(&self) -> (usize, usize) {
        let entries = self
            .entries
            .borrow();
        let mut bytes = 0;
        let mut capacity = 0;
        for entry in entries.values() {
            bytes += entry
                .log
                .len()
                + entry
                    .outbox
                    .len();
            capacity += entry
                .log
                .capacity()
                + entry
                    .outbox
                    .capacity();
        }
        (bytes, capacity)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::io;
    use std::os::fd::{AsRawFd, OwnedFd};
    use std::os::unix::net::UnixStream;
    use std::rc::Rc;
    use std::task::{Context, Poll};

    use tokio::io as tokio_io;
    use tokio_test::io::{Builder, Mock};

    use super::{DescriptorClass, DescriptorOpener, Io};
    use crate::kind::Fd;
    use crate::listener::Accept;
    use crate::stream::Stream;

    /// Distinguishes opener routing from the table's own ownership and error rules.
    struct FakeOpener {
        error: Option<i32>,
    }

    impl DescriptorOpener for FakeOpener {
        fn open_stream(&self, class: DescriptorClass, descriptor: OwnedFd) -> io::Result<Box<dyn Stream>> {
            if let Some(code) = self.error {
                return Err(io::Error::from_raw_os_error(code));
            }

            assert_eq!(class, DescriptorClass::Pipe);
            drop(descriptor);

            Ok(Box::new(
                Builder::new()
                    .read(b"opened")
                    .build(),
            ))
        }

        fn open_listener(&self, descriptor: OwnedFd) -> io::Result<Box<dyn Accept>> {
            if let Some(code) = self.error {
                return Err(io::Error::from_raw_os_error(code));
            }

            Ok(Box::new(FakeListener {
                descriptor: Cell::new(Some(descriptor)),
            }))
        }
    }

    /// Keeps the opener's descriptor until the fake accepts it or is dropped.
    struct FakeListener {
        descriptor: Cell<Option<OwnedFd>>,
    }

    impl Accept for FakeListener {
        fn poll_accept(&self, _cx: &mut Context<'_>) -> Poll<io::Result<OwnedFd>> {
            Poll::Ready(Ok(self
                .descriptor
                .take()
                .expect("the fake accepts once")))
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn installed_opener_selects_and_stores_an_in_memory_stream() {
        use tokio::io::AsyncReadExt;

        let io = Rc::new(Io::new(&FakeOpener {
            error: None,
        }));
        let (descriptor, _peer) = UnixStream::pair().unwrap();

        let handle = io
            .open_descriptor::<Fd>(descriptor.into(), DescriptorClass::Pipe)
            .unwrap();
        assert_eq!(io.stream_count(), 1);
        let mut stream = handle
            .detach::<Mock>()
            .unwrap();
        assert_eq!(io.stream_count(), 0);

        let mut bytes = Vec::new();
        stream
            .read_to_end(&mut bytes)
            .await
            .unwrap();

        assert_eq!(bytes, b"opened");
    }

    #[test]
    fn missing_opener_rejects_and_closes_the_descriptor() {
        use std::io::Read;

        let io = Rc::new(Io::default());
        let (descriptor, mut peer) = UnixStream::pair().unwrap();
        peer.set_nonblocking(/* nonblocking */ true)
            .unwrap();

        let error = io
            .open_descriptor::<Fd>(descriptor.into(), DescriptorClass::File)
            .err()
            .unwrap();

        assert_eq!(error.kind(), io::ErrorKind::Unsupported);
        assert_eq!(io.stream_count(), 0);
        assert_eq!(
            peer.read(&mut [0])
                .unwrap(),
            0
        );
    }

    #[test]
    fn opener_failure_preserves_the_error_without_storing_an_entry() {
        use std::io::Read;

        let io = Rc::new(Io::new(&FakeOpener {
            error: Some(13),
        }));
        let (descriptor, mut peer) = UnixStream::pair().unwrap();
        peer.set_nonblocking(/* nonblocking */ true)
            .unwrap();

        let error = io
            .open_descriptor::<Fd>(descriptor.into(), DescriptorClass::Pipe)
            .err()
            .unwrap();

        assert_eq!(error.raw_os_error(), Some(13));
        assert_eq!(io.stream_count(), 0);
        assert_eq!(
            peer.read(&mut [0])
                .unwrap(),
            0
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn installed_opener_opens_a_listener_outside_the_stream_table() {
        use std::io::Read;

        let io = Io::new(&FakeOpener {
            error: None,
        });
        let (descriptor, mut peer) = UnixStream::pair().unwrap();
        descriptor
            .set_nonblocking(/* nonblocking */ true)
            .unwrap();
        peer.set_nonblocking(/* nonblocking */ true)
            .unwrap();
        let expected = descriptor.as_raw_fd();

        let listener = io
            .open_listener(descriptor.into())
            .unwrap();

        let accepted = listener
            .accept()
            .await
            .unwrap();

        assert_eq!(accepted.as_raw_fd(), expected);
        assert_eq!(io.stream_count(), 0);

        drop((accepted, listener));

        assert_eq!(
            peer.read(&mut [0])
                .unwrap(),
            0
        );
    }

    #[test]
    fn missing_opener_rejects_and_closes_the_listener() {
        use std::io::Read;

        let io = Io::default();
        let (descriptor, mut peer) = UnixStream::pair().unwrap();
        peer.set_nonblocking(/* nonblocking */ true)
            .unwrap();

        let error = io
            .open_listener(descriptor.into())
            .err()
            .unwrap();

        assert_eq!(error.kind(), io::ErrorKind::Unsupported);
        assert_eq!(io.stream_count(), 0);
        assert_eq!(
            peer.read(&mut [0])
                .unwrap(),
            0
        );
    }

    #[test]
    fn listener_opener_failure_preserves_the_error_and_closes_the_descriptor() {
        use std::io::Read;

        let io = Io::new(&FakeOpener {
            error: Some(13),
        });
        let (descriptor, mut peer) = UnixStream::pair().unwrap();
        peer.set_nonblocking(/* nonblocking */ true)
            .unwrap();

        let error = io
            .open_listener(descriptor.into())
            .err()
            .unwrap();

        assert_eq!(error.raw_os_error(), Some(13));
        assert_eq!(io.stream_count(), 0);
        assert_eq!(
            peer.read(&mut [0])
                .unwrap(),
            0
        );
    }

    #[test]
    fn dropping_the_listener_closes_the_adapters_descriptor() {
        use std::io::Read;

        let io = Io::new(&FakeOpener {
            error: None,
        });
        let (descriptor, mut peer) = UnixStream::pair().unwrap();
        descriptor
            .set_nonblocking(/* nonblocking */ true)
            .unwrap();
        peer.set_nonblocking(/* nonblocking */ true)
            .unwrap();
        let listener = io
            .open_listener(descriptor.into())
            .unwrap();

        drop(listener);

        assert_eq!(
            peer.read(&mut [0])
                .unwrap(),
            0
        );
    }

    #[test]
    fn stream_count_follows_entries_not_stale_references() {
        let io = Rc::new(Io::default());
        assert_eq!(io.stream_count(), 0);
        let (first, _peer) = tokio_io::duplex(64);
        let (second, _other_peer) = tokio_io::duplex(64);
        let first = io.open::<Fd>(Box::new(first));
        let second = io.open::<Fd>(Box::new(second));
        let stale = io.port(first.reference());
        assert_eq!(io.stream_count(), 2);
        drop(first);
        assert!(!stale.is_open());
        assert_eq!(io.stream_count(), 1);
        drop(second);
        assert_eq!(io.stream_count(), 0);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn failed_stream_stays_counted_until_its_handle_drops() {
        let io = Rc::new(Io::default());
        let stream = Builder::new()
            .write_error(io::Error::other("census failure"))
            .build();
        let handle = io.open::<Fd>(Box::new(stream));
        let port = handle
            .port()
            .unwrap();
        port.write(b"failed");
        port.io_loop()
            .await;
        assert_eq!(io.stream_count(), 1);
        drop(handle);
        assert_eq!(io.stream_count(), 0);
    }
}
