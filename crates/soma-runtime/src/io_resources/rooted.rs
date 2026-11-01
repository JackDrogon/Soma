use std::ops::Deref;
use std::rc::Rc;

use crate::witness::descriptor::Descriptor;
use crate::witness::lifetime::{Lifetime, Tracked};

/// A descriptor that is a resource root, carrying the census witness for the
/// root itself.
///
/// The witness lives here, inside the allocation the root shares with its
/// leases, rather than in the table entry that points at it. That is the whole
/// difference between the two questions the gate asks: the entry can be
/// dropped while a borrower still holds the allocation, and a root nobody can
/// reach any more is precisely a root that was never released.
pub(super) struct Rooted<T> {
    descriptor: Descriptor<T>,
    #[expect(dead_code, reason = "the witness is the point; it is never read")]
    root: Lifetime,
}

impl<T> Rooted<T> {
    /// Attach root-lifetime accounting to the owned descriptor before sharing or storing it.
    pub(super) fn new(descriptor: Descriptor<T>) -> Self {
        Self {
            descriptor,
            root: Lifetime::begin(Tracked::Root),
        }
    }

    /// A root in the shared allocation its leases will point at.
    pub(super) fn share(descriptor: Descriptor<T>) -> Rc<Self> {
        Rc::new(Self::new(descriptor))
    }
}

impl<T> Deref for Rooted<T> {
    type Target = Descriptor<T>;

    fn deref(&self) -> &Descriptor<T> {
        &self.descriptor
    }
}
