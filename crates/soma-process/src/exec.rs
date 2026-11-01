//! Production unsafety is limited to exec with prebuilt argv/envp tables.
//! Child callers must exec or `_exit` without allocating, locking or dropping owners.
#![allow(unsafe_code, reason = "audited OS boundary; every unsafe block carries `// SAFETY:`")]

use std::io;

use nix::libc;
use rustix::io as rustix_io;

use super::child_envp::ChildEnvp;
use super::exec_string::ExecString;
use super::prepared_argv::ChildArgv;

/// Ends a forked child at once: no atexit handlers, stdio flush or Rust destructors.
#[allow(unsafe_code, reason = "audited OS boundary; every unsafe block carries `// SAFETY:`")]
pub(crate) fn _exit(status: i32) -> ! {
    // SAFETY: `_exit` has no preconditions and is async-signal-safe, so it is sound
    // in any process state, including a child between fork and exec.
    unsafe { libc::_exit(status) }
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
    if error.raw_os_error() == Some(rustix_io::Errno::ACCESS.raw_os_error()) {
        return SearchErrorAction::ContinueAfterAccessDenied;
    }
    if matches!(
        error.kind(),
        io::ErrorKind::NotFound
            | io::ErrorKind::StaleNetworkFileHandle
            | io::ErrorKind::NotADirectory
            | io::ErrorKind::TimedOut
    ) || error.raw_os_error() == Some(rustix_io::Errno::NODEV.raw_os_error())
    {
        return SearchErrorAction::Continue;
    }
    SearchErrorAction::Return
}

/// Prepares a pathname and replaces the current process using frozen argv and envp tables.
///
/// The pathname stops at its first NUL. Allocates before exec; post-fork children instead
/// use `PreparedExec`, whose entire image was frozen in the parent.
pub fn execve_prepared(pathname: &[u8], argv: ChildArgv<'_>, envp: ChildEnvp<'_>) -> i32 {
    let pathname = ExecString::new(pathname);
    execve_image(&pathname, argv, envp)
}

/// Calls the raw OS primitive without allocation; a post-fork caller must immediately `_exit` on failure.
pub(super) fn execve_image(pathname: &ExecString, argv: ChildArgv<'_>, envp: ChildEnvp<'_>) -> i32 {
    // SAFETY: the views borrow frozen, null-terminated tables and their backing strings;
    // pathname is NUL-terminated. execve is async-signal-safe, allocates no Rust storage and only
    // returns on failure; descriptor inheritance remains the caller's contract.
    // Casting byte pointers to the ABI's character pointers changes neither layout nor string bytes.
    unsafe {
        libc::execve(
            pathname
                .as_ptr()
                .cast(),
            argv.entries()
                .as_ptr()
                .cast(),
            envp.pointers()
                .as_ptr()
                .cast(),
        )
    };
    io::Error::last_os_error()
        .raw_os_error()
        .expect("a returned execve sets errno")
}

#[cfg(test)]
mod tests {
    use soma_kernel::environment::environment::Environment;

    use super::{ExecString, SearchErrorAction, classify_execvp_search_error, execve_image};
    use crate::prepared_argv::PreparedArgv;
    use crate::prepared_environment::PreparedEnvironment;

    mod given_prepared_tables {
        use super::{Environment, ExecString, PreparedArgv, PreparedEnvironment, execve_image};

        /// Given valid argv/envp views, when exec cannot reach a program, then the raw OS errno is retained.
        #[test]
        fn failed_direct_attempts_preserve_os_errors() {
            use std::io as std_io;

            use rustix::io;
            // Given
            let argv = PreparedArgv::from_words(&[b"program", b"raw-\xff"]);
            let environment = PreparedEnvironment::prepare(&Environment::default());
            for (pathname, expected) in [
                (b"/dev/null/not-a-program".as_slice(), io::Errno::NOTDIR),
                (b"", io::Errno::NOENT),
                (b"/dev/null", io::Errno::ACCESS),
            ] {
                let image = ExecString::new(pathname);
                // When
                let errno = execve_image(&image, argv.child_view(), environment.child_view());
                // Then
                assert_eq!(errno, expected.raw_os_error(), "pathname={pathname:?}");
                assert_eq!(
                    std_io::Error::last_os_error().raw_os_error(),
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
            use std::io as std_io;

            use rustix::io;
            // Given
            let cases = [
                (io::Errno::ACCESS, SearchErrorAction::ContinueAfterAccessDenied),
                (io::Errno::PERM, SearchErrorAction::Return),
                (io::Errno::NOEXEC, SearchErrorAction::Return),
                (io::Errno::INVAL, SearchErrorAction::Return),
                (io::Errno::LOOP, SearchErrorAction::Return),
            ];
            for (error, expected) in cases {
                // When / Then
                let error = std_io::Error::from(error);
                assert_eq!(classify_execvp_search_error(&error), expected, "error={error}");
            }
        }
    }
}
