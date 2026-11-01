//! Parent-prepared exec attempts and ENOEXEC fallback tables.
//! Child callers must exec or `_exit` without allocating, locking or dropping owners.

use std::{io, ptr};

use rustix::io as rustix_io;
use soma_text::c_string::c_string_bytes;

use super::child_envp::ChildEnvp;
use super::exec::{SearchErrorAction, classify_execvp_search_error, execve_image};
use super::exec_string::ExecString;
use super::prepared_argv::ChildArgv;

const DEFAULT_PATH: &[u8] = b"/bin:/usr/bin";
const GNU_NAME_MAX: usize = 255;
const GNU_PATH_MAX: usize = 4096;

/// One borrowed candidate pathname and its owned, terminal-null ENOEXEC shell argv table.
/// Table pointers borrow the shell, candidate and original argument strings through child exec.
struct PreparedCandidate<'a> {
    pathname: &'a ExecString,
    shell_argv: Vec<*const u8>,
}

/// Complete exec attempt set borrowing frozen argv, envp and candidate path owners.
/// Owns the shell and every fallback pointer table before fork; child execution never builds storage.
pub struct PreparedExec<'a> {
    argv: ChildArgv<'a>,
    envp: ChildEnvp<'a>,
    shell: ExecString,
    candidates: Vec<PreparedCandidate<'a>>,
    immediate_error: Option<i32>,
}

/// Owns immutable candidate pathnames in execvp search order, all prepared before fork.
/// Invalid program names instead retain an immediate errno and produce no candidates.
pub struct PreparedPath {
    candidates: Vec<ExecString>,
    immediate_error: Option<i32>,
}

impl PreparedPath {
    /// Prepares candidate names using PATH from this child's envp, not the caller's environment.
    /// Slash-containing programs bypass search; missing PATH uses the fixed GNU default,
    /// and empty/relative components remain relative to the cwd selected later in the child.
    /// Records empty/overlong program errors and skips overlong PATH components without I/O.
    fn prepare(program: &[u8], envp: ChildEnvp<'_>) -> Self {
        let program = c_string_bytes(program);
        if program.is_empty() {
            return Self {
                candidates: Vec::new(),
                immediate_error: Some(rustix_io::Errno::NOENT.raw_os_error()),
            };
        }
        if program.contains(&b'/') {
            return Self {
                candidates: vec![ExecString::new(program)],
                immediate_error: None,
            };
        }
        if program.len() > GNU_NAME_MAX {
            return Self {
                candidates: Vec::new(),
                immediate_error: Some(rustix_io::Errno::NAMETOOLONG.raw_os_error()),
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
            candidates.push(join_path(directory, program));
        }
        Self {
            candidates,
            immediate_error: None,
        }
    }
}

impl<'a> PreparedExec<'a> {
    /// Borrows prepared pathnames and prebuilds every shell fallback pointer table before fork.
    ///
    /// `argv` must contain a first argument when candidates exist. Fallback argv keeps the
    /// original argument tail after shell and pathname; all owners outlive child exec or `_exit`.
    pub fn prepare(
        argv: ChildArgv<'a>,
        envp: ChildEnvp<'a>,
        prepared_path: &'a PreparedPath,
        shell: &[u8],
    ) -> Self {
        let shell = ExecString::new(shell);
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
                pathname,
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

    /// Builds PATH candidates from the child's environment before fork; relative candidates resolve after chdir.
    pub fn prepare_path_for(program: &[u8], envp: ChildEnvp<'_>) -> PreparedPath {
        PreparedPath::prepare(program, envp)
    }

    /// Attempts candidates in order, replacing the process on success and returning only errors.
    /// ENOEXEC tries the prepared shell once; final EACCES takes precedence over the incoming
    /// errno, which is retained if every candidate was skipped or search only continued.
    /// Uses only prebuilt borrowed state. A post-fork caller must immediately `_exit`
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
            let error = io::Error::from_raw_os_error(execve_image(candidate.pathname, self.argv, self.envp));
            if error.raw_os_error() == Some(rustix_io::Errno::NOEXEC.raw_os_error()) {
                let shell_argv = ChildArgv::new(&candidate.shell_argv);
                return Err(io::Error::from_raw_os_error(execve_image(&self.shell, shell_argv, self.envp)));
            }
            match classify_execvp_search_error(&error) {
                SearchErrorAction::ContinueAfterAccessDenied => saw_eacces = true,
                SearchErrorAction::Continue => {}
                SearchErrorAction::Return => return Err(error),
            }
        }
        if saw_eacces {
            Err(rustix_io::Errno::ACCESS.into())
        } else {
            Err(incoming_error)
        }
    }
}

/// Borrows one fully prepared exec attempt for the post-fork child path.
/// Its preparation owners remain live through exec or `_exit`; copying the view creates no owner.
#[derive(Clone, Copy)]
pub struct ChildExec<'a> {
    prepared: &'a PreparedExec<'a>,
}

impl<'a> ChildExec<'a> {
    /// Borrows the parent-prepared attempt set without allocating or changing its owners.
    pub fn borrowed(prepared: &'a PreparedExec<'a>) -> Self {
        Self {
            prepared,
        }
    }

    /// Attempts exec using the borrowed tables and discards the returned failure.
    /// The caller must immediately `_exit` afterward, without allocation, locks or Drop.
    pub(crate) fn exec_in_child(self) {
        let _ = self
            .prepared
            .exec_in_child();
    }
}

/// Borrows the first exact PATH value, preserving raw bytes and an explicitly empty value.
/// Returns `None` only when PATH is absent; no pointer dereferences or environment reads occur.
fn selected_path(envp: ChildEnvp<'_>) -> Option<&[u8]> {
    for entry in envp.entries() {
        if let Some(value) = entry[..entry.len() - 1].strip_prefix(b"PATH=") {
            return Some(value);
        }
    }
    None
}

/// Allocates one NUL-terminated candidate in the parent from NUL-free directory/program bytes.
/// An empty directory adds no slash, leaving exec to resolve the program against the child's cwd.
fn join_path(directory: &[u8], program: &[u8]) -> ExecString {
    let separator = usize::from(!directory.is_empty());
    let length = directory.len() + separator + program.len();
    let mut bytes = Vec::with_capacity(length);
    bytes.extend_from_slice(directory);
    if !directory.is_empty() {
        bytes.push(b'/');
    }
    bytes.extend_from_slice(program);
    ExecString::new(&bytes)
}

#[cfg(test)]
mod tests {
    mod prepared_path {
        mod given_path_candidates {
            use soma_kernel::environment::environment::Environment;

            use crate::prepared_argv::PreparedArgv;
            use crate::prepared_environment::PreparedEnvironment;
            use crate::prepared_exec::PreparedExec;

            /// Given an empty or overlong program, when prepared, then exec fails with the exact OS code.
            #[test]
            fn invalid_program_names_keep_their_os_errors() {
                use rustix::io;
                // Given
                let environment = PreparedEnvironment::prepare(&Environment::default());
                let overlong = vec![b'n'; 256];
                for (program, expected) in
                    [(b"".as_slice(), io::Errno::NOENT), (overlong.as_slice(), io::Errno::NAMETOOLONG)]
                {
                    let argv = PreparedArgv::from_words(&[program]);
                    let envp = environment.child_view();
                    let path = PreparedExec::prepare_path_for(program, envp);
                    let prepared = PreparedExec::prepare(argv.child_view(), envp, &path, b"/bin/sh");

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
                let path = PreparedExec::prepare_path_for(b"probe", environment.child_view());

                // Then
                let candidates: Vec<_> = path
                    .candidates
                    .iter()
                    .map(|candidate| candidate.as_bytes())
                    .collect();
                assert_eq!(
                    candidates,
                    [b"probe".as_slice(), b"relative-\xff/probe", b"/absolute/probe", b"probe"]
                );
                assert_eq!(path.immediate_error, None);
            }

            #[test]
            fn program_and_owned_shell_stop_at_the_first_nul() {
                use std::ptr;
                let environment = PreparedEnvironment::prepare(&Environment::default());
                let envp = environment.child_view();
                let path = PreparedExec::prepare_path_for(b"/raw/program-\xff\0/ignored", envp);
                let argv = PreparedArgv::from_words(&[b"program", b"raw-\xfe\0ignored"]);
                let mut shell = b"/raw/shell-\xff\0ignored".to_vec();
                let prepared = PreparedExec::prepare(argv.child_view(), envp, &path, &shell);
                shell.fill(b'x');
                let moved = Box::new(prepared);

                assert_eq!(path.candidates[0].as_bytes_with_nul(), b"/raw/program-\xff\0");
                assert_eq!(
                    moved
                        .shell
                        .as_bytes_with_nul(),
                    b"/raw/shell-\xff\0"
                );
                let pointers = &moved.candidates[0].shell_argv;
                assert_eq!(
                    pointers,
                    &[
                        moved
                            .shell
                            .as_ptr(),
                        path.candidates[0].as_ptr(),
                        argv.child_view()
                            .entries()[1],
                        ptr::null(),
                    ]
                );
            }
        }
    }

    use std::io::Read;

    use soma_kernel::environment::environment::Environment;

    use super::PreparedExec;
    use crate::prepared_argv::PreparedArgv;
    use crate::prepared_environment::PreparedEnvironment;

    #[test]
    fn all_skipped_path_candidates_preserve_incoming_errno() {
        use std::{fs, io as std_io};

        use rustix::io;
        let argv = PreparedArgv::from_words(&[b"overlong-only-path"]);

        let mut environment = Environment::default();
        environment.set(b"PATH", vec![b'x'; 4096], false);
        let environment = PreparedEnvironment::prepare(&environment);
        let envp = environment.child_view();

        let path = PreparedExec::prepare_path_for(b"overlong-only-path", envp);
        let prepared = PreparedExec::prepare(argv.child_view(), envp, &path, b"/bin/sh");
        assert!(
            prepared
                .candidates
                .is_empty(),
            "overlong PATH unexpectedly prepared an exec candidate"
        );
        let mut memory = fs::File::open("/proc/self/mem").unwrap();
        let incoming_error = memory
            .read(&mut [0])
            .unwrap_err();
        assert_eq!(incoming_error.raw_os_error(), Some(io::Errno::IO.raw_os_error()));

        let error = prepared
            .exec_in_child()
            .unwrap_err();
        assert_eq!(error.raw_os_error(), incoming_error.raw_os_error());
        assert_eq!(std_io::Error::last_os_error().raw_os_error(), incoming_error.raw_os_error());
    }
}
