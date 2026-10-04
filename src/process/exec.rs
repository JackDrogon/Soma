//! Production unsafety is limited to exec with prebuilt argv/envp tables.
//! Child callers must exec or `_exit` without allocating, locking or dropping owners.
#![allow(unsafe_code)]

use core::ffi::c_char;
use std::ffi::{CStr, CString};
use std::io;
use std::ptr;

use super::{ChildArgv, ChildEnvp};

const DEFAULT_PATH: &[u8] = b"/bin:/usr/bin";
const GNU_NAME_MAX: usize = 255;
const GNU_PATH_MAX: usize = 4096;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SearchErrorAction {
    Continue,
    ContinueAfterAccessDenied,
    Return,
}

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

pub(crate) struct PreparedPath {
    candidates: Vec<CString>,
    immediate_error: Option<i32>,
}

impl PreparedPath {
    fn prepare(program: &CStr, envp: ChildEnvp) -> Self {
        if program
            .to_bytes()
            .is_empty()
        {
            return Self {
                candidates: Vec::new(),
                immediate_error: Some(rustix::io::Errno::NOENT.raw_os_error()),
            };
        }
        if program
            .to_bytes()
            .contains(&b'/')
        {
            return Self {
                candidates: vec![program.to_owned()],
                immediate_error: None,
            };
        }
        if program
            .to_bytes()
            .len()
            > GNU_NAME_MAX
        {
            return Self {
                candidates: Vec::new(),
                immediate_error: Some(rustix::io::Errno::NAMETOOLONG.raw_os_error()),
            };
        }

        let path = selected_path(envp).unwrap_or(DEFAULT_PATH);
        let path_length = path
            .len()
            .min(GNU_PATH_MAX - 1)
            + 1;
        let candidate_count = path
            .split(|byte| *byte == b':')
            .filter(|directory| directory.len() < path_length)
            .count();
        let mut candidates = Vec::with_capacity(candidate_count);
        for directory in path.split(|byte| *byte == b':') {
            if directory.len() >= path_length {
                continue;
            }
            candidates.push(join_path(directory, program.to_bytes()));
        }
        Self {
            candidates,
            immediate_error: None,
        }
    }
}

struct PreparedCandidate<'a> {
    pathname: &'a CStr,
    shell_argv: Vec<*const c_char>,
}

pub(crate) struct PreparedExec<'a> {
    argv: ChildArgv<'a>,
    envp: ChildEnvp<'a>,
    shell: &'a CStr,
    candidates: Vec<PreparedCandidate<'a>>,
    immediate_error: Option<i32>,
}

impl<'a> PreparedExec<'a> {
    /// Prebuilds every pathname and pointer table used by exec after fork.
    ///
    /// The borrowed preparation owners remain alive through child exec or `_exit`.
    pub(crate) fn prepare(
        argv: ChildArgv<'a>,
        envp: ChildEnvp<'a>,
        prepared_path: &'a PreparedPath,
        shell: &'a CStr,
    ) -> Self {
        let mut candidates = Vec::with_capacity(
            prepared_path
                .candidates
                .len(),
        );
        for pathname in &prepared_path.candidates {
            let pointers = argv.entries();
            let tail = pointers[1..]
                .iter()
                .copied()
                .take_while(|pointer| !pointer.is_null());
            let tail_count = tail
                .clone()
                .count();
            let pointer_count = tail_count + 3;
            let mut shell_argv = Vec::with_capacity(pointer_count);
            shell_argv.push(shell.as_ptr());
            shell_argv.push(pathname.as_ptr());
            shell_argv.extend(tail);
            shell_argv.push(ptr::null());
            candidates.push(PreparedCandidate {
                pathname: pathname.as_c_str(),
                shell_argv,
            });
        }

        Self {
            argv,
            envp,
            shell,
            candidates,
            immediate_error: prepared_path.immediate_error,
        }
    }

    pub(crate) fn prepare_path_for(program: &CStr, envp: ChildEnvp<'_>) -> PreparedPath {
        PreparedPath::prepare(program, envp)
    }

    /// Uses only prebuilt borrowed state. The caller must immediately `_exit`
    /// when this returns so no parent-owned value is dropped in the child.
    pub(crate) fn exec_in_child(&self) -> io::Result<()> {
        if let Some(code) = self.immediate_error {
            return Err(io::Error::from_raw_os_error(code));
        }

        // glibc execvp leaves errno unchanged when every PATH component is
        // skipped as overlong and no execve call is attempted.
        let incoming_error = io::Error::last_os_error();
        let mut saw_eacces = false;
        for candidate in &self.candidates {
            let error = io::Error::from_raw_os_error(execve_prepared(candidate.pathname, self.argv, self.envp));
            if error.raw_os_error() == Some(rustix::io::Errno::NOEXEC.raw_os_error()) {
                let shell_argv = ChildArgv {
                    pointers: &candidate.shell_argv,
                    program: Some(self.shell),
                };
                return Err(io::Error::from_raw_os_error(execve_prepared(self.shell, shell_argv, self.envp)));
            }
            match classify_execvp_search_error(&error) {
                SearchErrorAction::ContinueAfterAccessDenied => saw_eacces = true,
                SearchErrorAction::Continue => {}
                SearchErrorAction::Return => return Err(error),
            }
        }
        if saw_eacces {
            Err(rustix::io::Errno::ACCESS.into())
        } else {
            Err(incoming_error)
        }
    }
}

/// Borrows one fully prepared exec attempt for the post-fork child path.
#[derive(Clone, Copy)]
pub(crate) struct ChildExec<'a> {
    prepared: &'a PreparedExec<'a>,
}

impl<'a> ChildExec<'a> {
    pub(crate) fn borrowed(prepared: &'a PreparedExec<'a>) -> Self {
        Self {
            prepared,
        }
    }

    /// The child immediately `_exit`s on failure without allocation, locks or Drop.
    pub(crate) fn exec_in_child(self) {
        let _ = self
            .prepared
            .exec_in_child();
    }
}

fn selected_path(envp: ChildEnvp<'_>) -> Option<&[u8]> {
    for entry in envp.entries() {
        if let Some(value) = entry[..entry.len() - 1].strip_prefix(b"PATH=") {
            return Some(value);
        }
    }
    None
}

fn join_path(directory: &[u8], program: &[u8]) -> CString {
    let separator = usize::from(!directory.is_empty());
    let length = directory.len() + separator + program.len() + 1;
    let mut bytes = Vec::with_capacity(length);
    bytes.extend_from_slice(directory);
    if !directory.is_empty() {
        bytes.push(b'/');
    }
    bytes.extend_from_slice(program);
    bytes.push(0);
    CString::from_vec_with_nul(bytes).expect("PATH and program contain no interior NUL")
}

/// Calls the one raw OS primitive after argv and envp are fully prepared.
///
/// The borrowed views retain immutable, NUL-terminated pointer tables and their strings.
/// A post-fork caller must not allocate and must immediately `_exit` when
/// this returns; an in-process replacement may report the returned errno.
pub(crate) fn execve_prepared(pathname: &CStr, argv: ChildArgv<'_>, envp: ChildEnvp<'_>) -> i32 {
    // SAFETY: the views borrow frozen, null-terminated tables and their backing strings;
    // pathname is NUL-terminated. execve is async-signal-safe, allocates no Rust storage and only
    // returns on failure; descriptor inheritance remains the caller's contract.
    unsafe {
        nix::libc::execve(
            pathname.as_ptr(),
            argv.pointers
                .as_ptr(),
            envp.pointers
                .as_ptr(),
        )
    };
    io::Error::last_os_error()
        .raw_os_error()
        .unwrap()
}

#[cfg(test)]
mod tests {
    use crate::environment::Environment;
    use crate::process::{PreparedArgv, PreparedEnvironment};
    use std::io::Read;

    use super::{PreparedExec, SearchErrorAction, classify_execvp_search_error, execve_prepared};

    mod given_prepared_tables {
        use super::*;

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

    mod given_path_candidates {
        use super::*;

        /// Given an empty or overlong program, when prepared, then exec fails with the exact OS code.
        #[test]
        fn invalid_program_names_keep_their_os_errors() {
            // Given
            let environment = PreparedEnvironment::prepare(&Environment::default());
            let overlong = std::ffi::CString::new(vec![b'n'; 256]).unwrap();
            for (program, expected) in
                [(c"", rustix::io::Errno::NOENT), (overlong.as_c_str(), rustix::io::Errno::NAMETOOLONG)]
            {
                let argv = PreparedArgv::from_words(&[program]);
                let envp = environment.child_view();
                let path = PreparedExec::prepare_path_for(program, envp);
                let prepared = PreparedExec::prepare(argv.child_view(), envp, &path, c"/bin/sh");

                // When
                let error = prepared
                    .exec_in_child()
                    .unwrap_err();

                // Then
                assert_eq!(error.raw_os_error(), Some(expected.raw_os_error()), "program={program:?}");
                assert!(
                    path.candidates
                        .is_empty(),
                    "invalid program prepared an exec candidate"
                );
            }
        }

        /// Given raw PATH components, when prepared, then empty and relative components keep their order.
        #[test]
        fn raw_empty_and_relative_components_preserve_candidate_order() {
            // Given
            let mut environment = Environment::default();
            environment.set(b"PATH", b":relative-\xff:/absolute:", false);
            let environment = PreparedEnvironment::prepare(&environment);

            // When
            let path = PreparedExec::prepare_path_for(c"probe", environment.child_view());

            // Then
            let candidates: Vec<_> = path
                .candidates
                .iter()
                .map(|candidate| candidate.to_bytes())
                .collect();
            assert_eq!(candidates, [b"probe".as_slice(), b"relative-\xff/probe", b"/absolute/probe", b"probe"]);
            assert_eq!(path.immediate_error, None);
        }
    }

    mod given_search_errors {
        use super::*;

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

    #[test]
    fn all_skipped_path_candidates_preserve_incoming_errno() {
        let argv = PreparedArgv::from_words(&[c"overlong-only-path"]);

        let mut environment = Environment::default();
        environment.set(b"PATH", vec![b'x'; 4096], false);
        let environment = PreparedEnvironment::prepare(&environment);
        let envp = environment.child_view();

        let path = PreparedExec::prepare_path_for(c"overlong-only-path", envp);
        let prepared = PreparedExec::prepare(argv.child_view(), envp, &path, c"/bin/sh");
        assert!(
            prepared
                .candidates
                .is_empty(),
            "overlong PATH unexpectedly prepared an exec candidate"
        );
        let mut memory = std::fs::File::open("/proc/self/mem").unwrap();
        let incoming_error = memory
            .read(&mut [0])
            .unwrap_err();
        assert_eq!(incoming_error.raw_os_error(), Some(rustix::io::Errno::IO.raw_os_error()));

        let error = prepared
            .exec_in_child()
            .unwrap_err();
        assert_eq!(error.raw_os_error(), incoming_error.raw_os_error());
        assert_eq!(std::io::Error::last_os_error().raw_os_error(), incoming_error.raw_os_error());
    }
}
