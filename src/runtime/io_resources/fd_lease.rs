use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd, RawFd};
use std::rc::Rc;

use super::rooted::Rooted;
use crate::runtime::witness::{Lifetime, Tracked};

/// Non-cloneable pin of a table-owned raw descriptor, used by a task, restore, or fused-core registration.
/// It never duplicates or independently closes the fd; dropping the last root reference closes it.
/// Core-polled borrowers omit task-lease accounting but still block retirement while retained.
pub struct FdLease {
    root: Rc<Rooted<OwnedFd>>,
    /// Witnessed on the borrower for the same reason as a transport lease: the
    /// root can stop being reachable while this is still holding it open.
    /// `None` for a registration the core polls itself, which no task holds.
    #[expect(dead_code, reason = "the witness is the point; it is never read")]
    leased: Option<Lifetime>,
}

impl FdLease {
    /// Pin a root for a task and begin lease accounting; admission uniqueness is checked by the table.
    pub(super) fn borrow(root: &Rc<Rooted<OwnedFd>>) -> Self {
        Self {
            root: Rc::clone(root),
            leased: Some(Lifetime::begin(Tracked::Lease)),
        }
    }

    /// Pin a root for fused-core polling without creating a task-lease witness.
    pub(super) fn borrow_for_core(root: &Rc<Rooted<OwnedFd>>) -> Self {
        Self {
            root: Rc::clone(root),
            leased: None,
        }
    }
}

impl AsRawFd for FdLease {
    fn as_raw_fd(&self) -> RawFd {
        self.root
            .as_raw_fd()
    }
}

impl AsFd for FdLease {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.root
            .as_fd()
    }
}
