//! Production unsafety is limited to exec with prebuilt argv/envp tables.
//! Child callers must exec or `_exit` without allocating, locking or dropping owners.
#![allow(unsafe_code)]

use std::ffi::CStr;
use std::io;

use super::{ChildArgv, ChildEnvp};

/// Ends a forked child at once: no atexit handlers, stdio flush or Rust destructors.
#[allow(unsafe_code)]
pub(crate) fn _exit(status: i32) -> ! {
    // SAFETY: `_exit` has no preconditions and is async-signal-safe, so it is sound
    // in any process state, including a child between fork and exec.
    unsafe { nix::libc::_exit(status) }
}

/// Frozen glibc execvp search policy for a failed candidate.
/// Access denial is remembered across later attempts; other terminal errors stop immediately.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SearchErrorAction {
    Continue,
    ContinueAfterAccessDenied,
    Return,
}

/// Classifies a candidate errno without changing it or performing I/O.
/// Only EACCES counts as access denial; glibc's missing/stale/non-directory/device/timeout
/// cases continue, while all other errors end PATH search.
pub(crate) fn classify_execvp_search_error(error: &io::Error) -> SearchErrorAction {
    // PermissionDenied also includes EPERM, which execvp must return immediately.
    if error.raw_os_error() == Some(rustix::io::Errno::ACCESS.raw_os_error()) {
        return SearchErrorAction::ContinueAfterAccessDenied;
    }
    if matches!(
        error.kind(),
        io::ErrorKind::NotFound
            | io::ErrorKind::StaleNetworkFileHandle
            | io::ErrorKind::NotADirectory
            | io::ErrorKind::TimedOut
    ) || error.raw_os_error() == Some(rustix::io::Errno::NODEV.raw_os_error())
    {
        return SearchErrorAction::Continue;
    }
    SearchErrorAction::Return
}

/// Calls the one raw OS primitive after argv and envp are fully prepared.
///
/// The borrowed views retain immutable, NUL-terminated pointer tables and their strings.
/// A post-fork caller must not allocate and must immediately `_exit` when
/// this returns; an in-process replacement may report the returned errno.
pub fn execve_prepared(pathname: &CStr, argv: ChildArgv<'_>, envp: ChildEnvp<'_>) -> i32 {
    // SAFETY: the views borrow frozen, null-terminated tables and their backing strings;
    // pathname is NUL-terminated. execve is async-signal-safe, allocates no Rust storage and only
    // returns on failure; descriptor inheritance remains the caller's contract.
    unsafe {
        nix::libc::execve(
            pathname.as_ptr(),
            argv.entries()
                .as_ptr(),
            envp.pointers()
                .as_ptr(),
        )
    };
    io::Error::last_os_error()
        .raw_os_error()
        .unwrap()
}

#[cfg(test)]
mod tests {
    use crate::kernel::environment::Environment;
    use crate::process::{PreparedArgv, PreparedEnvironment};

    use super::{SearchErrorAction, classify_execvp_search_error, execve_prepared};

    mod given_prepared_tables {
        use super::{Environment, PreparedArgv, PreparedEnvironment, execve_prepared};

        /// Given valid argv/envp views, when exec cannot reach a program, then the raw OS errno is retained.
        #[test]
        fn failed_direct_attempts_preserve_os_errors() {
            // Given
            let argv = PreparedArgv::from_words(&[c"program", c"raw-\xff"]);
            let environment = PreparedEnvironment::prepare(&Environment::default());
            for (pathname, expected) in [
                (c"/dev/null/not-a-program", rustix::io::Errno::NOTDIR),
                (c"", rustix::io::Errno::NOENT),
                (c"/dev/null", rustix::io::Errno::ACCESS),
            ] {
                // When
                let errno = execve_prepared(pathname, argv.child_view(), environment.child_view());
                // Then
                assert_eq!(errno, expected.raw_os_error(), "pathname={pathname:?}");
                assert_eq!(
                    std::io::Error::last_os_error().raw_os_error(),
                    Some(expected.raw_os_error()),
                    "errno changed after the failed attempt"
                );
            }
        }
    }

    mod given_search_errors {
        use super::{SearchErrorAction, classify_execvp_search_error};

        /// Given errors with overlapping Rust kinds, when classified, then only EACCES continues the search.
        #[test]
        fn permission_errors_and_non_search_errors_stay_distinct() {
            // Given
            let cases = [
                (rustix::io::Errno::ACCESS, SearchErrorAction::ContinueAfterAccessDenied),
                (rustix::io::Errno::PERM, SearchErrorAction::Return),
                (rustix::io::Errno::NOEXEC, SearchErrorAction::Return),
                (rustix::io::Errno::INVAL, SearchErrorAction::Return),
                (rustix::io::Errno::LOOP, SearchErrorAction::Return),
            ];
            for (error, expected) in cases {
                // When / Then
                let error = std::io::Error::from(error);
                assert_eq!(classify_execvp_search_error(&error), expected, "error={error}");
            }
        }
    }
}
