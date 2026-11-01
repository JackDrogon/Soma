use std::ffi::OsStr;
use std::fs::{self, File, TryLockError};
use std::io;
use std::os::unix::ffi::OsStrExt;

use bstr::BString;
use rustix::io::Errno;
use soma_platform::bytes::error_text;
use soma_platform::log::log_bytes::LogBytes;
use soma_platform::log_debug;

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
    descriptor: File,
    path: BString,
}

impl ServerLock {
    /// Borrows the held startup descriptor without transferring lock ownership.
    pub(crate) fn descriptor(&self) -> &File {
        &self.descriptor
    }

    /// Port of `client_get_lock()`: open an inheritable 0600 lock file and try exclusive flock.
    /// Contention waits through EINTR, closes the descriptor and asks the caller to reconnect;
    /// open failure permits unlocked startup, while other flock errors retain the descriptor.
    /// No explicit unlock is issued, so closing a parent's copy preserves the child's lock.
    pub(super) fn acquire(path: BString) -> LockOutcome {
        use rustix::fs::{Mode, OFlags, open};

        log_debug!("lock file is {}", LogBytes::optional(Some(&path)));
        // OpenOptions always adds CLOEXEC, but the server must inherit this lock descriptor.
        let descriptor =
            match open(path.as_slice(), OFlags::WRONLY | OFlags::CREATE, Mode::from_bits_retain(0o600))
                .map_err(io::Error::from)
            {
                Ok(descriptor) => File::from(descriptor),
                Err(error) => {
                    log_debug!("open failed: {}", LogBytes::new(&error_text(&error)));
                    return LockOutcome::Unlocked;
                }
            };
        let locked = descriptor
            .try_lock()
            .map_err(|error| match error {
                // Preserve the raw errno for the upstream diagnostic, not a synthetic ErrorKind.
                TryLockError::WouldBlock => io::Error::from(Errno::WOULDBLOCK),
                TryLockError::Error(error) => error,
            });
        if let Err(error) = locked {
            log_debug!("flock failed: {}", LogBytes::new(&error_text(&error)));
            if error.kind() == io::ErrorKind::WouldBlock {
                while descriptor
                    .lock()
                    .is_err_and(|error| error.kind() == io::ErrorKind::Interrupted)
                {}
                return LockOutcome::Retry;
            }
        } else {
            log_debug!("flock succeeded");
        }
        LockOutcome::Proceed(Self {
            descriptor,
            path,
        })
    }

    /// Release the child-side startup lock after listener setup has been attempted in `server_start()`.
    /// Unlink failure is ignored as upstream; this descriptor closes only after the unlink attempt.
    pub(crate) fn release(self) {
        let path = self.path;
        let _ = fs::remove_file(OsStr::from_bytes(&path));
    }
}
