use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use soma_slots::slot_map::SlotMap;

use crate::child_wait::{ChildEntry, ChildWait};
use crate::entry::Entry;
use crate::handle::{Handle, Ref, ResourceKey};
use crate::kind::ByteStream;
use crate::port::Port;
use crate::stream::Stream;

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
    /// Synchronous callers and I/O loops borrow the same stream ownership, never across an await.
    pub(crate) entries: RefCell<SlotMap<ResourceKey, Entry>>,
    /// Expected children; an entry lives exactly as long as its `ChildWait`.
    pub(crate) children: RefCell<HashMap<u32, ChildEntry>>,
}

impl Io {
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
    use std::io;
    use std::rc::Rc;

    use tokio::io as tokio_io;
    use tokio_test::io::Builder;

    use super::Io;
    use crate::kind::Fd;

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
