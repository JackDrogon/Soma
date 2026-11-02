use std::cell::RefCell;
use std::rc::Rc;

use soma_slots::slot_map::SlotMap;

use crate::entry::Entry;
use crate::handle::{Handle, Ref, ResourceKey};
use crate::kind::ByteStream;
use crate::port::Port;
use crate::stream::Stream;

/// A role-local resource table, shared by the role root and its pump tasks through `Rc`.
///
/// The stream lives in its entry, not the pump: removing the entry closes its fd in the same
/// turn as the close request, as upstream's synchronous destruction does. Pump ownership would
/// delay that close until its next scheduled turn. This also permits synchronous descriptor
/// controls and detach. Every table borrow ends within the operation or a single future poll.
/// Operations on one stream go through its [`Port`].
#[derive(Default)]
pub struct Io {
    /// Synchronous callers and pumps borrow the same stream ownership, never across an await.
    pub(crate) entries: RefCell<SlotMap<ResourceKey, Entry>>,
}

impl Io {
    /// Stores a stream and returns its single owner; the caller separately spawns its pump.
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
