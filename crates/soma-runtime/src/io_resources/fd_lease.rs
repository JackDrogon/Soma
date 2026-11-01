use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd, RawFd};
use std::rc::Rc;

use super::rooted::Rooted;
use crate::witness::lifetime::{Lifetime, Tracked};

/// Non-cloneable pin of a table-owned raw descriptor, used by a task, restore, or fused-core registration.
/// It never duplicates or independently closes the fd; dropping the last root reference closes it.
/// Core-polled borrowers omit task-lease accounting but still block retirement while retained.
///
/// # Examples
///
/// A pollable registration owns the lease; dropping the registration releases it before close:
///
/// ```
/// use soma_runtime::io_resources::fd_lease::FdLease;
/// use soma_runtime::io_resources::io_resources::IoResources;
/// use soma_runtime::io_resources::lifecycle::QuiesceIntent;
/// use soma_runtime::io_resources::lifecycle::QuiesceOutcome;
/// use soma_runtime::io_resources::io_resources::ResourceOperationError;
/// use soma_runtime::io_resources::io_resources::UnregisteredResource;
/// use std::os::fd::AsRawFd;
///
/// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
/// # let _context = runtime.enter();
/// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
/// # socket.set_nonblocking(true).unwrap();
/// # let mut resources = IoResources::default();
/// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
/// let original = resources.descriptor(resource).unwrap().as_raw_fd();
/// let pollable = resources.try_lease_pollable(resource).unwrap();
/// let lease: &FdLease = pollable.registration().get_ref();
/// assert_eq!(lease.as_raw_fd(), original);
/// assert!(matches!(resources.try_lease_pollable(resource), Err(ResourceOperationError::ResourceBusy)));
/// drop(pollable);
/// assert_eq!(resources.descriptor(resource).unwrap().as_raw_fd(), original);
/// resources.begin_quiesce(resource, QuiesceIntent::Close).unwrap();
/// assert!(matches!(resources.finish_quiesce(resource), Ok(QuiesceOutcome::Closed)));
/// ```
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
