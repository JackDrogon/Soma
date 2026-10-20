use std::ffi::CString;
use std::io;
use std::os::fd::OwnedFd;

use bstr::BString;

use crate::log_debug;
use crate::platform::bytes::error_text;
use crate::platform::log::LogBytes;

/// Startup-lock decision from tmux `client_get_lock()`: retain the fd, retry after contention,
/// or allow startup without a lock when its path cannot be opened.
pub(super) enum LockOutcome {
    Proceed(ServerLock),
    Retry,
    Unlocked,
}

/// Owns the startup descriptor and unlink path from tmux `client_get_lock()`.
/// The lock remains held until the last fork-inherited descriptor closes; dropping a parent's
/// copy only closes that descriptor, while the server child explicitly releases the path.
pub(crate) struct ServerLock {
    descriptor: OwnedFd,
    path: BString,
}

impl ServerLock {
    /// Borrows the held startup descriptor without transferring lock ownership.
    pub(crate) fn descriptor(&self) -> &OwnedFd {
        &self.descriptor
    }

    /// Port of `client_get_lock()`: open an inheritable 0600 lock file and try exclusive flock.
    /// Contention waits through EINTR, closes the descriptor and asks the caller to reconnect;
    /// open failure permits unlocked startup, while other flock errors retain the descriptor.
    /// No explicit unlock is issued, so closing a parent's copy preserves the child's lock.
    pub(super) fn acquire(path: CString) -> LockOutcome {
        use rustix::fs::{FlockOperation, Mode, OFlags, flock, open};

        log_debug!("lock file is {}", LogBytes::optional(Some(path.as_bytes())));
        let descriptor =
            match open(path.as_c_str(), OFlags::WRONLY | OFlags::CREATE, Mode::from_bits_retain(0o600))
                .map_err(io::Error::from)
            {
                Ok(descriptor) => descriptor,
                Err(error) => {
                    log_debug!("open failed: {}", LogBytes::new(&error_text(&error)));
                    return LockOutcome::Unlocked;
                }
            };
        if let Err(error) = flock(&descriptor, FlockOperation::NonBlockingLockExclusive).map_err(io::Error::from)
        {
            log_debug!("flock failed: {}", LogBytes::new(&error_text(&error)));
            if error.kind() == io::ErrorKind::WouldBlock {
                while flock(&descriptor, FlockOperation::LockExclusive)
                    .map_err(io::Error::from)
                    .is_err_and(|error| error.kind() == io::ErrorKind::Interrupted)
                {}
                return LockOutcome::Retry;
            }
        } else {
            log_debug!("flock succeeded");
        }
        LockOutcome::Proceed(Self {
            descriptor,
            path: BString::from(path.into_bytes()),
        })
    }

    /// Release the child-side startup lock after listener setup has been attempted in `server_start()`.
    /// Unlink failure is ignored as upstream; this descriptor closes only after the unlink attempt.
    pub(crate) fn release(self) {
        let path = self.path;
        let _ = rustix::fs::unlink(path.as_slice());
    }
}
