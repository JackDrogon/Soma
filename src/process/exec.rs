use core::ffi::{c_char, c_int};
use std::ffi::{CStr, CString};

use crate::platform::libc_bindings::{__errno_location, ENAMETOOLONG, ENOENT};

use super::{ChildArgv, ChildEnvp, PreparationError, try_reserve};

const DEFAULT_PATH: &[u8] = b"/bin:/usr/bin";
const GNU_NAME_MAX: usize = 255;
const GNU_PATH_MAX: usize = 4096;
const EXEC_EACCES: c_int = nix::errno::Errno::EACCES as c_int;
const EXEC_ENODEV: c_int = nix::errno::Errno::ENODEV as c_int;
const EXEC_ENOEXEC: c_int = nix::errno::Errno::ENOEXEC as c_int;
const EXEC_ENOTDIR: c_int = nix::errno::Errno::ENOTDIR as c_int;
const EXEC_ESTALE: c_int = nix::errno::Errno::ESTALE as c_int;
const EXEC_ETIMEDOUT: c_int = nix::errno::Errno::ETIMEDOUT as c_int;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SearchErrorAction {
    Continue,
    ContinueAfterAccessDenied,
    Return,
}

pub(crate) const fn classify_execvp_search_error(errno: c_int) -> SearchErrorAction {
    match errno {
        EXEC_EACCES => SearchErrorAction::ContinueAfterAccessDenied,
        ENOENT | EXEC_ESTALE | EXEC_ENOTDIR | EXEC_ENODEV | EXEC_ETIMEDOUT => SearchErrorAction::Continue,
        _ => SearchErrorAction::Return,
    }
}

pub(crate) struct PreparedPath {
    candidates: Vec<CString>,
    immediate_error: Option<c_int>,
}

impl PreparedPath {
    unsafe fn prepare(program: &CStr, envp: ChildEnvp) -> Result<Self, PreparationError> {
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

        let path = selected_path(envp)
            .map(CStr::to_bytes)
            .unwrap_or(DEFAULT_PATH);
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
    immediate_error: Option<c_int>,
}

impl<'a> PreparedExec<'a> {
    /// Prebuilds every pathname and pointer table used by exec after fork.
    ///
    /// # Safety
    ///
    /// The raw views and every pointer they contain must remain valid and
    /// immutable until the child calls exec or `_exit`.
    pub(crate) unsafe fn prepare(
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
            let tail_count = raw_pointer_count(argv.pointers(), 1)?;
            let pointer_count = tail_count
                .checked_add(3)
                .ok_or(PreparationError)?;
            let mut shell_argv = Vec::new();
            try_reserve(&mut shell_argv, pointer_count)?;
            shell_argv.push(shell.as_ptr());
            shell_argv.push(pathname.as_ptr());
            let mut index = 1;
            while !(*argv
                .pointers()
                .add(index))
            .is_null()
            {
                shell_argv.push(
                    (*argv
                        .pointers()
                        .add(index))
                    .cast_const(),
                );
                index += 1;
            }
            shell_argv.push(core::ptr::null());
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

    pub(crate) unsafe fn prepare_path(
        argv: ChildArgv<'_>,
        envp: ChildEnvp<'_>,
    ) -> Result<PreparedPath, PreparationError> {
        if argv.prep_failed()
            || argv
                .pointers()
                .is_null()
        {
            return Err(PreparationError);
        }
        let program = *argv.pointers();
        if program.is_null() {
            return Err(PreparationError);
        }
        PreparedPath::prepare(CStr::from_ptr(program), envp)
    }

    pub(crate) unsafe fn prepare_path_for(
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
    pub(crate) unsafe fn exec_in_child(&self) -> c_int {
        if let Some(errno) = self.immediate_error {
            *__errno_location() = errno;
            return errno;
        }

        // glibc execvp leaves errno unchanged when every PATH component is
        // skipped as overlong and no execve call is attempted.
        let incoming_errno = *__errno_location();
        let mut saw_eacces = false;
        for candidate in &self.candidates {
            let error = execve(
                candidate.pathname,
                self.argv
                    .pointers()
                    .cast(),
                self.envp
                    .pointers()
                    .cast(),
            );
            if error == EXEC_ENOEXEC {
                return execve(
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
            *__errno_location() = EXEC_EACCES;
            EXEC_EACCES
        } else {
            incoming_errno
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ChildExec {
    prepared: *const PreparedExec<'static>,
}

impl ChildExec {
    pub(crate) fn borrowed(prepared: &PreparedExec<'_>) -> Self {
        Self {
            prepared: prepared as *const PreparedExec<'_> as *const PreparedExec<'static>,
        }
    }

    pub(crate) fn failed() -> Self {
        Self {
            prepared: core::ptr::null(),
        }
    }

    pub(crate) unsafe fn exec_in_child(self) -> bool {
        let Some(prepared) = self
            .prepared
            .as_ref()
        else {
            return false;
        };
        prepared.exec_in_child();
        false
    }
}

unsafe fn selected_path<'a>(envp: ChildEnvp<'a>) -> Option<&'a CStr> {
    if envp.prep_failed() {
        return None;
    }
    let mut pointer = envp.pointers();
    while !(*pointer).is_null() {
        let entry = CStr::from_ptr(*pointer);
        if let Some(value) = entry
            .to_bytes()
            .strip_prefix(b"PATH=")
        {
            return Some(CStr::from_bytes_with_nul_unchecked(
                &entry.to_bytes_with_nul()[entry
                    .to_bytes()
                    .len()
                    - value.len()..],
            ));
        }
        pointer = pointer.add(1);
    }
    None
}

unsafe fn raw_pointer_count(pointers: *const *mut c_char, skip: usize) -> Result<usize, PreparationError> {
    if pointers.is_null() {
        return Err(PreparationError);
    }
    let mut index = skip;
    while !(*pointers.add(index)).is_null() {
        index += 1;
    }
    Ok(index - skip)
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
    let length = directory
        .len()
        .checked_add(separator)
        .and_then(|length| length.checked_add(program.len()))
        .and_then(|length| length.checked_add(1))
        .ok_or(PreparationError)?;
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

/// Calls the one raw OS primitive needed after fork.
///
/// # Safety
///
/// `pathname` must be NUL-terminated. `argv` and `envp` must point to
/// immutable, NUL-terminated pointer tables whose strings remain alive for the
/// call. The parent establishes those invariants before fork, and the child
/// must call this without allocating and then immediately exec or `_exit`.
unsafe fn execve(pathname: &CStr, argv: *const *const c_char, envp: *const *const c_char) -> c_int {
    if nix::libc::execve(pathname.as_ptr(), argv, envp) == -1 {
        *__errno_location()
    } else {
        core::hint::unreachable_unchecked()
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::{CStr, CString};

    use crate::platform::libc_bindings::{__errno_location, _PATH_BSHELL, EIO};
    use crate::process::{ChildEnvp, PreparedArgv};

    use super::PreparedExec;

    #[test]
    fn all_skipped_path_candidates_preserve_incoming_errno() {
        unsafe {
            let program = CString::new("overlong-only-path").unwrap();
            let mut raw_argv = [program
                .as_ptr()
                .cast_mut()];
            let argv = PreparedArgv::prepare(1, raw_argv.as_mut_ptr()).unwrap();

            let mut path_entry = b"PATH=".to_vec();
            path_entry.extend(std::iter::repeat_n(b'x', 4096));
            let path_entry = CString::new(path_entry).unwrap();
            let mut raw_envp = [
                path_entry
                    .as_ptr()
                    .cast_mut(),
                core::ptr::null_mut(),
            ];
            let envp = ChildEnvp::borrowed(raw_envp.as_mut_ptr());

            let path = PreparedExec::prepare_path(argv.child_view(), envp).unwrap();
            let prepared =
                PreparedExec::prepare(argv.child_view(), envp, &path, CStr::from_ptr(_PATH_BSHELL.as_ptr()))
                    .unwrap();
            *__errno_location() = EIO;

            assert_eq!(prepared.exec_in_child(), EIO);
            assert_eq!(*__errno_location(), EIO);
        }
    }
}
