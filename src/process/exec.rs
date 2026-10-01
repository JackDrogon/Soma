//! Production unsafety is limited to exec with prebuilt argv/envp tables.
//! Child callers must exec or `_exit` without allocating, locking or dropping owners.
#![allow(unsafe_code)]

use core::ffi::c_char;
use std::ffi::{CStr, CString};
use std::ptr;

use nix::errno::Errno;

const ENAMETOOLONG: i32 = Errno::ENAMETOOLONG as i32;
const ENOENT: i32 = Errno::ENOENT as i32;

use super::{ChildArgv, ChildEnvp, PreparationError, try_reserve};

const DEFAULT_PATH: &[u8] = b"/bin:/usr/bin";
const GNU_NAME_MAX: usize = 255;
const GNU_PATH_MAX: usize = 4096;
const EXEC_EACCES: i32 = nix::errno::Errno::EACCES as i32;
const EXEC_ENODEV: i32 = nix::errno::Errno::ENODEV as i32;
const EXEC_ENOEXEC: i32 = nix::errno::Errno::ENOEXEC as i32;
const EXEC_ENOTDIR: i32 = nix::errno::Errno::ENOTDIR as i32;
const EXEC_ESTALE: i32 = nix::errno::Errno::ESTALE as i32;
const EXEC_ETIMEDOUT: i32 = nix::errno::Errno::ETIMEDOUT as i32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SearchErrorAction {
    Continue,
    ContinueAfterAccessDenied,
    Return,
}

pub(crate) const fn classify_execvp_search_error(errno: i32) -> SearchErrorAction {
    match errno {
        EXEC_EACCES => SearchErrorAction::ContinueAfterAccessDenied,
        ENOENT | EXEC_ESTALE | EXEC_ENOTDIR | EXEC_ENODEV | EXEC_ETIMEDOUT => SearchErrorAction::Continue,
        _ => SearchErrorAction::Return,
    }
}

pub(crate) struct PreparedPath {
    candidates: Vec<CString>,
    immediate_error: Option<i32>,
}

impl PreparedPath {
    fn prepare(program: &CStr, envp: ChildEnvp) -> Result<Self, PreparationError> {
        if program
            .to_bytes()
            .is_empty()
        {
            return Ok(Self {
                candidates: Vec::new(),
                immediate_error: Some(ENOENT),
            });
        }
        if program
            .to_bytes()
            .contains(&b'/')
        {
            let mut candidates = Vec::new();
            try_reserve(&mut candidates, 1)?;
            candidates.push(try_copy_cstr(program)?);
            return Ok(Self {
                candidates,
                immediate_error: None,
            });
        }
        if program
            .to_bytes()
            .len()
            > GNU_NAME_MAX
        {
            return Ok(Self {
                candidates: Vec::new(),
                immediate_error: Some(ENAMETOOLONG),
            });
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
        let mut candidates = Vec::new();
        try_reserve(&mut candidates, candidate_count)?;
        for directory in path.split(|byte| *byte == b':') {
            if directory.len() >= path_length {
                continue;
            }
            candidates.push(try_join_path(directory, program.to_bytes())?);
        }
        Ok(Self {
            candidates,
            immediate_error: None,
        })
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
    ) -> Result<Self, PreparationError> {
        if argv.prep_failed() || envp.prep_failed() {
            return Err(PreparationError);
        }

        let mut candidates = Vec::new();
        try_reserve(
            &mut candidates,
            prepared_path
                .candidates
                .len(),
        )?;
        for pathname in &prepared_path.candidates {
            let pointers = argv
                .entries()
                .ok_or(PreparationError)?;
            let tail = pointers[1..]
                .iter()
                .copied()
                .take_while(|pointer| !pointer.is_null());
            let tail_count = tail
                .clone()
                .count();
            let pointer_count = tail_count + 3;
            let mut shell_argv = Vec::new();
            try_reserve(&mut shell_argv, pointer_count)?;
            shell_argv.push(shell.as_ptr());
            shell_argv.push(pathname.as_ptr());
            shell_argv.extend(tail);
            shell_argv.push(ptr::null());
            candidates.push(PreparedCandidate {
                pathname: pathname.as_c_str(),
                shell_argv,
            });
        }

        Ok(Self {
            argv,
            envp,
            shell,
            candidates,
            immediate_error: prepared_path.immediate_error,
        })
    }

    pub(crate) fn prepare_path_for(
        program: &CStr,
        envp: ChildEnvp<'_>,
    ) -> Result<PreparedPath, PreparationError> {
        if envp.prep_failed() {
            return Err(PreparationError);
        }
        PreparedPath::prepare(program, envp)
    }

    /// Uses only prebuilt borrowed state. The caller must immediately `_exit`
    /// when this returns so no parent-owned value is dropped in the child.
    ///
    /// # Safety
    /// The original argv strings must stay immutable and live through exec.
    /// The child must not return to the runtime or run parent-owned destructors.
    pub(crate) unsafe fn exec_in_child(&self) -> i32 {
        if let Some(errno) = self.immediate_error {
            Errno::set_raw(errno);
            return errno;
        }

        // glibc execvp leaves errno unchanged when every PATH component is
        // skipped as overlong and no execve call is attempted.
        let incoming_errno = Errno::last_raw();
        let mut saw_eacces = false;
        for candidate in &self.candidates {
            // SAFETY: preparation froze both null-terminated pointer tables and
            // candidate strings before fork. execve and errno access neither
            // allocate nor lock; the child only reads its inherited COW storage.
            let error = execve_direct(
                candidate.pathname,
                self.argv
                    .pointers()
                    .cast(),
                self.envp
                    .pointers()
                    .cast(),
            );
            if error == EXEC_ENOEXEC {
                // SAFETY: the shell fallback table was also built before fork
                // and borrows the same live argv strings and envp allocation.
                return execve_direct(
                    self.shell,
                    candidate
                        .shell_argv
                        .as_ptr(),
                    self.envp
                        .pointers()
                        .cast(),
                );
            }
            match classify_execvp_search_error(error) {
                SearchErrorAction::ContinueAfterAccessDenied => saw_eacces = true,
                SearchErrorAction::Continue => {}
                SearchErrorAction::Return => return error,
            }
        }
        if saw_eacces {
            Errno::set_raw(EXEC_EACCES);
            EXEC_EACCES
        } else {
            incoming_errno
        }
    }
}

/// Borrows one fully prepared exec attempt for the post-fork child path.
#[derive(Clone, Copy)]
pub(crate) struct ChildExec<'a> {
    prepared: Option<&'a PreparedExec<'a>>,
}

impl<'a> ChildExec<'a> {
    pub(crate) fn borrowed(prepared: &'a PreparedExec<'a>) -> Self {
        Self {
            prepared: Some(prepared),
        }
    }

    pub(crate) fn failed() -> Self {
        Self {
            prepared: None,
        }
    }

    /// # Safety
    /// The preparation owners and original argv strings stay alive; a child
    /// caller immediately `_exit`s on failure without allocation, locks or Drop.
    pub(crate) unsafe fn exec_in_child(self) {
        let Some(prepared) = self.prepared else {
            return;
        };
        // SAFETY: this borrowed view retains the frozen preparation owners;
        // execution performs only async-signal-safe calls and never owns a Drop.
        prepared.exec_in_child();
    }
}

fn selected_path(envp: ChildEnvp<'_>) -> Option<&[u8]> {
    if envp.prep_failed() {
        return None;
    }
    for entry in envp.entries()? {
        if let Some(value) = entry[..entry.len() - 1].strip_prefix(b"PATH=") {
            return Some(value);
        }
    }
    None
}

fn try_copy_cstr(value: &CStr) -> Result<CString, PreparationError> {
    let mut bytes = Vec::new();
    try_reserve(
        &mut bytes,
        value
            .to_bytes_with_nul()
            .len(),
    )?;
    bytes.extend_from_slice(value.to_bytes_with_nul());
    CString::from_vec_with_nul(bytes).map_err(|_| PreparationError)
}

fn try_join_path(directory: &[u8], program: &[u8]) -> Result<CString, PreparationError> {
    let separator = usize::from(!directory.is_empty());
    let length = directory.len() + separator + program.len() + 1;
    let mut bytes = Vec::new();
    try_reserve(&mut bytes, length)?;
    bytes.extend_from_slice(directory);
    if !directory.is_empty() {
        bytes.push(b'/');
    }
    bytes.extend_from_slice(program);
    bytes.push(0);
    CString::from_vec_with_nul(bytes).map_err(|_| PreparationError)
}

/// Calls the one raw OS primitive after argv and envp are fully prepared.
///
/// # Safety
///
/// `pathname` must be NUL-terminated. `argv` and `envp` must point to
/// immutable, NUL-terminated pointer tables whose strings remain alive for the
/// call. A post-fork caller must not allocate and must immediately `_exit` when
/// this returns; an in-process replacement may report the returned errno.
pub(crate) unsafe fn execve_direct(
    pathname: &CStr,
    argv: *const *const c_char,
    envp: *const *const c_char,
) -> i32 {
    // SAFETY: the caller supplies live, immutable, null-terminated tables and
    // pathname. execve is async-signal-safe, allocates no Rust storage and only
    // returns on failure; descriptor inheritance remains the caller's contract.
    nix::libc::execve(pathname.as_ptr(), argv, envp);
    Errno::last_raw()
}

#[cfg(test)]
mod test_support {
    use super::*;

    impl PreparedExec<'_> {
        /// Prepares PATH from a borrowed argv fixture, including failed preparation inputs.
        pub(crate) fn prepare_path(
            argv: ChildArgv<'_>,
            envp: ChildEnvp<'_>,
        ) -> Result<PreparedPath, PreparationError> {
            if argv.prep_failed() {
                return Err(PreparationError);
            }
            let program = argv
                .program
                .ok_or(PreparationError)?;
            PreparedPath::prepare(program, envp)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;
    use std::ptr;

    use crate::process::{ChildEnvp, PreparedArgv};
    use nix::errno::Errno;

    use super::PreparedExec;

    #[test]
    fn all_skipped_path_candidates_preserve_incoming_errno() {
        let argv = PreparedArgv::from_words(&[c"overlong-only-path"]).unwrap();

        let mut path_entry = b"PATH=".to_vec();
        path_entry.extend(std::iter::repeat_n(b'x', 4096));
        let path_entry = CString::new(path_entry).unwrap();
        let raw_envp = [path_entry.as_ptr(), ptr::null()];
        let envp = ChildEnvp::borrowed(path_entry.to_bytes_with_nul(), &raw_envp);

        let path = PreparedExec::prepare_path(argv.child_view(), envp).unwrap();
        let prepared = PreparedExec::prepare(argv.child_view(), envp, &path, c"/bin/sh").unwrap();
        assert!(
            prepared
                .candidates
                .is_empty(),
            "overlong PATH unexpectedly prepared an exec candidate"
        );
        Errno::EIO.set();

        // SAFETY: the production probe has no safe API. The empty candidate list
        // guarantees no execve is attempted; its borrowed tables stay live.
        let error = unsafe { prepared.exec_in_child() };
        assert_eq!(error, Errno::EIO as i32);
        assert_eq!(Errno::last(), Errno::EIO);
    }
}
