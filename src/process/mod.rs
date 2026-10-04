pub(crate) mod exec;
pub mod job;
pub(crate) mod job_driver;
pub(crate) mod pane;
pub mod proc;
use core::ffi::c_char;
use std::ffi::CStr;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
use std::os::unix::ffi::OsStringExt;
use std::ptr;

use nix::sys::signal::{SaFlags, SigAction, SigHandler, SigSet, SigmaskHow};
use nix::unistd::{Pid, setpgid};
use rustix::fs::{Mode, OFlags, open};
use rustix::process::chdir;
use rustix::stdio::{dup2_stderr, dup2_stdin, dup2_stdout};

use crate::app::tmux::shell_argv0_name;
use crate::environment::{Environment, EnvironmentEntryView};
use crate::process::exec::ChildExec;
use crate::process::proc::{
    PROC_SIGNAL_DEFAULTS_AFTER_BACKEND, PROC_SIGNAL_DEFAULTS_BEFORE_BACKEND, reset_signal_dispositions,
};

/// Ends a forked child at once: no atexit handlers, stdio flush or Rust destructors.
#[allow(unsafe_code)]
pub(crate) fn _exit(status: i32) -> ! {
    // SAFETY: `_exit` has no preconditions and is async-signal-safe, so it is sound
    // in any process state, including a child between fork and exec.
    unsafe { nix::libc::_exit(status) }
}

#[derive(Clone, Copy)]
pub(crate) struct ExecSignalState {
    old_mask: SigSet,
    default_action: SigAction,
}

impl ExecSignalState {
    pub(crate) fn prepare(old_mask: SigSet) -> Self {
        Self {
            old_mask,
            default_action: SigAction::new(SigHandler::SigDfl, SaFlags::SA_RESTART, SigSet::empty()),
        }
    }

    /// Blocks signals in the spawning thread; both fork branches restore the
    /// saved mask explicitly, so the child never runs a restoring destructor.
    pub(crate) fn block_all() -> Self {
        let mut old_mask = SigSet::empty();
        let _ = nix::sys::signal::sigprocmask(SigmaskHow::SIG_BLOCK, Some(&SigSet::all()), Some(&mut old_mask));
        Self::prepare(old_mask)
    }

    pub(crate) fn reset_dispositions(&self) {
        reset_signal_dispositions(PROC_SIGNAL_DEFAULTS_BEFORE_BACKEND, &self.default_action);
        reset_signal_dispositions(PROC_SIGNAL_DEFAULTS_AFTER_BACKEND, &self.default_action);
    }

    pub(crate) fn restore_mask(&self) {
        let _ = nix::sys::signal::sigprocmask(SigmaskHow::SIG_SETMASK, Some(&self.old_mask), None);
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ChildCString<'a> {
    value: Option<&'a CStr>,
}

impl<'a> ChildCString<'a> {
    pub(crate) fn borrowed(value: Option<&'a CStr>) -> Self {
        Self {
            value,
        }
    }
}

pub(crate) struct PreparedShellArgv0 {
    bytes: Vec<u8>,
}

impl PreparedShellArgv0 {
    pub(crate) fn prepare(shell: &CStr, is_login: bool) -> Self {
        let name = shell_argv0_name(shell.to_bytes());
        let length = name.len() + usize::from(is_login) + 1;
        let mut bytes = Vec::with_capacity(length);
        if is_login {
            bytes.push(b'-');
        }
        bytes.extend_from_slice(name);
        bytes.push(0);
        Self {
            bytes,
        }
    }

    pub(crate) fn as_c_str(&self) -> &CStr {
        CStr::from_bytes_with_nul(&self.bytes).expect("prepared shell basename contains NUL")
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ChildArgv<'a> {
    pointers: &'a [*const c_char],
    program: Option<&'a CStr>,
}

impl<'a> ChildArgv<'a> {
    pub(crate) fn entries(self) -> &'a [*const c_char] {
        self.pointers
    }
}

pub(crate) struct PreparedArgv<'a> {
    pointers: Vec<*const c_char>,
    program: Option<&'a CStr>,
}

impl<'a> PreparedArgv<'a> {
    /// Borrows every argument through child exec and prepares the terminal null before fork.
    pub(crate) fn from_words(words: &[&'a CStr]) -> Self {
        let mut pointers = Vec::with_capacity(words.len() + 1);
        pointers.extend(
            words
                .iter()
                .map(|word| word.as_ptr()),
        );
        pointers.push(ptr::null());
        Self {
            pointers,
            program: words
                .first()
                .copied(),
        }
    }

    pub(crate) fn child_view(&self) -> ChildArgv<'_> {
        ChildArgv {
            pointers: &self.pointers,
            program: self.program,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ChildEnvp<'a> {
    pointers: &'a [*const c_char],
    bytes: &'a [u8],
}

/// A stable NUL-terminated envp snapshot prepared before fork.
pub(crate) struct ProcessEnvironment {
    bytes: Vec<u8>,
    pointers: Vec<*const c_char>,
}

impl ProcessEnvironment {
    /// Captures the current process environment and builds its pointer table.
    pub(crate) fn capture() -> Self {
        let mut bytes = Vec::new();
        let mut offsets = Vec::new();
        for (name, value) in std::env::vars_os() {
            offsets.push(bytes.len());
            bytes.extend_from_slice(&name.into_vec());
            bytes.push(b'=');
            bytes.extend_from_slice(&value.into_vec());
            bytes.push(0);
        }
        let mut pointers = offsets
            .into_iter()
            .map(|offset| {
                bytes[offset..]
                    .as_ptr()
                    .cast()
            })
            .collect::<Vec<_>>();
        pointers.push(ptr::null());
        Self {
            bytes,
            pointers,
        }
    }

    /// Borrows the snapshot for an exec attempt.
    pub(crate) fn child_view(&self) -> ChildEnvp<'_> {
        ChildEnvp::borrowed(&self.bytes, &self.pointers)
    }
}

impl<'a> ChildEnvp<'a> {
    fn borrowed(bytes: &'a [u8], pointers: &'a [*const c_char]) -> Self {
        Self {
            pointers,
            bytes,
        }
    }

    fn entries(self) -> impl Iterator<Item = &'a [u8]> + Clone {
        self.bytes
            .split_inclusive(|byte| *byte == 0)
    }

    pub(crate) fn with_variable(self, name: &[u8], value: &[u8]) -> PreparedEnvironmentVariant<'static> {
        prepare_environment_variant(self, name, value, MissingVariablePosition::End)
    }
}

#[derive(Clone, Copy)]
pub(crate) enum PwdMode<'a> {
    Preserve,
    Set(&'a CStr),
}

pub(crate) struct PreparedEnvironment {
    bytes: Vec<u8>,
    pointers: Vec<*const c_char>,
}

/// Keeps one stable envp variant alive until the child calls exec.
pub(crate) enum PreparedEnvironmentVariant<'a> {
    Borrowed(&'a PreparedEnvironment),
    Owned {
        bytes: Vec<u8>,
        pointers: Vec<*const c_char>,
    },
}

// A preserved environment borrows its prepared base. Replaced variables are
// copied into one owned buffer so chained variants never borrow a moved sibling.
// Every owner remains in the parent stack through fork; the child only uses its
// borrowed view and must exec or _exit without running Drop.

impl PreparedEnvironment {
    pub(crate) fn prepare(environment: &Environment) -> Self {
        let mut byte_count = 0usize;
        let mut entry_count = 0usize;
        for entry in environment.entries() {
            if environment_entry_is_exported(entry) {
                let Some(value) = entry.value() else {
                    continue;
                };
                let name = entry.name();
                byte_count += name.len() + 1 + value.len() + 1;
                entry_count += 1;
            }
        }

        let pointer_count = entry_count + 1;
        let mut bytes = Vec::with_capacity(byte_count);
        let mut pointers = Vec::with_capacity(pointer_count);

        for entry in environment.entries() {
            if environment_entry_is_exported(entry) {
                let Some(value) = entry.value() else {
                    continue;
                };
                let offset = bytes.len();
                bytes.extend_from_slice(entry.name());
                bytes.push(b'=');
                bytes.extend_from_slice(&value);
                bytes.push(0);
                pointers.push(
                    bytes[offset..]
                        .as_ptr()
                        .cast(),
                );
            }
        }

        // The complete byte count was reserved before any pointer was taken;
        // later entries cannot relocate this exec table's backing allocation.
        pointers.push(ptr::null());
        Self {
            bytes,
            pointers,
        }
    }

    pub(crate) fn child_view(&self) -> ChildEnvp<'_> {
        ChildEnvp::borrowed(&self.bytes, &self.pointers)
    }

    pub(crate) fn variant(&self, pwd: PwdMode<'_>) -> PreparedEnvironmentVariant<'_> {
        match pwd {
            PwdMode::Preserve => PreparedEnvironmentVariant::Borrowed(self),
            PwdMode::Set(value) => self.with_pwd(value),
        }
    }

    pub(crate) fn with_pwd(&self, value: &CStr) -> PreparedEnvironmentVariant<'_> {
        prepare_environment_variant(self.child_view(), b"PWD", value.to_bytes(), MissingVariablePosition::Sorted)
    }
}

impl PreparedEnvironmentVariant<'_> {
    pub(crate) fn child_view(&self) -> ChildEnvp<'_> {
        let (bytes, pointers) = match self {
            PreparedEnvironmentVariant::Borrowed(environment) => (&environment.bytes, &environment.pointers),
            PreparedEnvironmentVariant::Owned {
                bytes,
                pointers,
            } => (bytes, pointers),
        };
        ChildEnvp::borrowed(bytes, pointers)
    }
}

#[derive(Clone, Copy)]
enum MissingVariablePosition {
    Sorted,
    End,
}

fn environment_entry_is_exported(entry: EnvironmentEntryView) -> bool {
    if entry.is_hidden()
        || entry
            .value()
            .is_none()
    {
        return false;
    }
    let name = entry.name();
    !name.is_empty() && !name.contains(&b'=')
}

fn prepare_environment_variant(
    source: ChildEnvp<'_>,
    name: &[u8],
    value: &[u8],
    missing_position: MissingVariablePosition,
) -> PreparedEnvironmentVariant<'static> {
    let source_entries = source.entries();
    let source_count = source_entries
        .clone()
        .count();
    let existing = source_entries
        .clone()
        .position(|entry| environment_name(entry) == name);
    // Keep the exported C-string prefix, including for raw late SHELL values.
    let value = crate::platform::bytes::c_string_bytes(value);
    let replacement_length = name.len() + 1 + value.len() + 1;
    let source_bytes = source_entries
        .clone()
        .map(<[u8]>::len)
        .sum::<usize>();
    let replaced_length = match existing {
        Some(index) => source_entries
            .clone()
            .nth(index)
            .expect("indexed environment entry disappeared")
            .len(),
        None => 0,
    };
    let byte_count = source_bytes - replaced_length + replacement_length;
    let capacity = source_count + usize::from(existing.is_none()) + 1;
    let mut bytes = Vec::with_capacity(byte_count);
    let mut pointers = Vec::with_capacity(capacity);

    let mut inserted = false;
    for (index, entry) in source_entries.enumerate() {
        let pointer_name = environment_name(entry);
        if existing == Some(index) {
            append_environment_variable(&mut bytes, &mut pointers, name, value);
            inserted = true;
        } else {
            if !inserted && matches!(missing_position, MissingVariablePosition::Sorted) && pointer_name > name {
                append_environment_variable(&mut bytes, &mut pointers, name, value);
                inserted = true;
            }
            append_environment_entry(&mut bytes, &mut pointers, entry);
        }
    }
    if !inserted {
        append_environment_variable(&mut bytes, &mut pointers, name, value);
    }
    pointers.push(ptr::null());
    PreparedEnvironmentVariant::Owned {
        bytes,
        pointers,
    }
}

fn append_environment_entry(bytes: &mut Vec<u8>, pointers: &mut Vec<*const c_char>, entry: &[u8]) {
    let offset = bytes.len();
    bytes.extend_from_slice(entry);
    pointers.push(
        bytes[offset..]
            .as_ptr()
            .cast(),
    );
}

fn append_environment_variable(
    bytes: &mut Vec<u8>,
    pointers: &mut Vec<*const c_char>,
    name: &[u8],
    value: &[u8],
) {
    let offset = bytes.len();
    bytes.extend_from_slice(name);
    bytes.push(b'=');
    bytes.extend_from_slice(value);
    bytes.push(0);
    pointers.push(
        bytes[offset..]
            .as_ptr()
            .cast(),
    );
}

fn environment_name(entry: &[u8]) -> &[u8] {
    let bytes = &entry[..entry.len() - 1];
    let equals = bytes
        .iter()
        .position(|byte| *byte == b'=')
        .unwrap_or(bytes.len());
    &bytes[..equals]
}

#[derive(Clone, Copy)]
pub(crate) struct JobEnvironment<'a> {
    exec: ChildExec<'a>,
}

impl<'a> JobEnvironment<'a> {
    pub(crate) fn new(exec: ChildExec<'a>) -> Self {
        Self {
            exec,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct JobEnvironmentCandidates<'a> {
    pub(crate) preserve: JobEnvironment<'a>,
    pub(crate) requested: JobEnvironment<'a>,
    pub(crate) home: JobEnvironment<'a>,
    pub(crate) root: JobEnvironment<'a>,
}

// Raw views in this data borrow parent-side preparation owners kept alive
// through fork. The child must terminate with exec or _exit, never via Drop.
pub(crate) struct JobSpawnData<'a> {
    signal_state: ExecSignalState,
    sockets: Option<[BorrowedFd<'a>; 2]>,
    show_stderr: bool,
    cwd: ChildCString<'a>,
    home: ChildCString<'a>,
    environments: JobEnvironmentCandidates<'a>,
}

impl<'a> JobSpawnData<'a> {
    pub(crate) fn prepare(
        signal_state: ExecSignalState,
        sockets: Option<[BorrowedFd<'a>; 2]>,
        show_stderr: bool,
        cwd: ChildCString<'a>,
        home: ChildCString<'a>,
        environments: JobEnvironmentCandidates<'a>,
    ) -> Self {
        Self {
            signal_state,
            sockets,
            show_stderr,
            cwd,
            home,
            environments,
        }
    }
}

#[inline(never)]
#[allow(unsafe_code)]
pub(crate) fn job_child_exec(spawn: &JobSpawnData<'_>) -> ! {
    spawn
        .signal_state
        .reset_dispositions();
    spawn
        .signal_state
        .restore_mask();

    let mut environment = spawn
        .environments
        .preserve;
    if let Some(cwd) = spawn
        .cwd
        .value
    {
        if chdir(cwd).is_ok() {
            environment = spawn
                .environments
                .requested;
        } else if let Some(home) = spawn
            .home
            .value
        {
            if chdir(home).is_ok() {
                environment = spawn
                    .environments
                    .home;
            } else if chdir(c"/").is_ok() {
                environment = spawn
                    .environments
                    .root;
            } else {
                _exit(1);
            }
        } else if chdir(c"/").is_ok() {
            environment = spawn
                .environments
                .root;
        } else {
            _exit(1);
        }
    }
    // SAFETY: these inherited descriptors are valid until closed after dup2; their
    // owners never run Drop in the child. close and close_range are async-signal-safe.
    unsafe {
        if let Some([parent, child]) = spawn.sockets {
            let mut close_child = true;
            if dup2_stdin(child).is_err() {
                _exit(1);
            }
            close_child = close_child && child.as_raw_fd() != 0;
            if dup2_stdout(child).is_err() {
                _exit(1);
            }
            close_child = close_child && child.as_raw_fd() != 1;
            if spawn.show_stderr {
                if dup2_stderr(child).is_err() {
                    _exit(1);
                }
                close_child = close_child && child.as_raw_fd() != 2;
            } else {
                let Ok(null_fd) = open(c"/dev/null", OFlags::RDWR, Mode::empty()) else {
                    _exit(1);
                };
                if dup2_stderr(&null_fd).is_err() {
                    _exit(1);
                }
                if null_fd.as_raw_fd() != 2 {
                    drop(null_fd);
                } else {
                    std::mem::forget(null_fd);
                }
            }
            if close_child {
                rustix::io::close(child.as_raw_fd());
            }
            rustix::io::close(parent.as_raw_fd());
        }
        let _ = nix::libc::close_range(3, u32::MAX, 0);
    }
    environment
        .exec
        .exec_in_child();
    _exit(1);
}

pub(crate) struct PipePaneSpawnData<'a> {
    exec: ChildExec<'a>,
    signal_state: ExecSignalState,
    parent_pipe: BorrowedFd<'a>,
    child_pipe: BorrowedFd<'a>,
    pipe_to_stdin: bool,
    pipe_from_stdout: bool,
}

impl<'a> PipePaneSpawnData<'a> {
    /// Borrows parent-owned sockets and exec storage that remain live in both fork branches.
    pub(crate) fn prepare(
        exec: ChildExec<'a>,
        old_mask: SigSet,
        pipes: [BorrowedFd<'a>; 2],
        pipe_to_stdin: bool,
        pipe_from_stdout: bool,
    ) -> Self {
        Self {
            exec,
            signal_state: ExecSignalState::prepare(old_mask),
            parent_pipe: pipes[0],
            child_pipe: pipes[1],
            pipe_to_stdin,
            pipe_from_stdout,
        }
    }
}

/// Runs the pipe-pane child from `fork` to `exec` (or `_exit`).
///
/// # Safety
/// Call only in the child `fork` just created, before anything else runs there.
/// The prepared exec view in `spawn` must borrow parent-owned storage kept alive
/// through the fork (the child reads its copy-on-write image and never drops it),
/// and the child must make only async-signal-safe calls: it does not allocate,
/// lock or unwind.
#[inline(never)]
#[allow(unsafe_code)]
pub(crate) unsafe fn pipe_pane_child_exec(spawn: &PipePaneSpawnData<'_>) -> ! {
    // SAFETY: preparation owners outlive fork in the parent and this child
    // only reads their COW copy. Descriptor setup uses async-signal-safe calls;
    // no allocation, locks or Drop run before exec or the unconditional _exit.
    spawn
        .signal_state
        .reset_dispositions();
    spawn
        .signal_state
        .restore_mask();
    // SAFETY: only the child's inherited descriptor copies are closed; the parent
    // retains ownership. No owners run Drop after close_range, and all setup is async-signal-safe.
    unsafe {
        rustix::io::close(
            spawn
                .parent_pipe
                .as_raw_fd(),
        );

        if setpgid(Pid::from_raw(0), Pid::from_raw(0)).is_err() {
            _exit(1);
        }

        let Ok(null_fd) = open(c"/dev/null", OFlags::WRONLY, Mode::empty()) else {
            _exit(1);
        };
        let child = spawn.child_pipe;
        let stdin = if spawn.pipe_to_stdin { child } else { null_fd.as_fd() };
        if dup2_stdin(stdin).is_err() {
            _exit(1);
        }
        let stdout = if spawn.pipe_from_stdout { child } else { null_fd.as_fd() };
        if dup2_stdout(stdout).is_err() {
            _exit(1);
        }
        if spawn.pipe_from_stdout && child.as_raw_fd() != 1 {
            rustix::io::close(child.as_raw_fd());
        }
        if dup2_stderr(&null_fd).is_err() {
            _exit(1);
        }
        // The inherited descriptor owners never run Drop after close_range.
        std::mem::forget(null_fd);
        let _ = nix::libc::close_range(3, u32::MAX, 0);
    }
    spawn
        .exec
        .exec_in_child();
    _exit(1);
}

#[cfg(test)]
#[allow(unsafe_code)]
pub(crate) mod tests {
    pub(crate) mod allocation_stats {
        use std::sync::atomic::{AtomicU64, Ordering};

        pub(super) static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);

        pub(crate) fn count() -> u64 {
            ALLOCATIONS.load(Ordering::Relaxed)
        }
    }

    use std::alloc::{GlobalAlloc, Layout, System};
    use std::ffi::{CStr, CString};
    use std::fs::Permissions;
    use std::io::{self, Read, Write};
    use std::os::fd::{AsFd, AsRawFd};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixStream;
    use std::process::Command;
    use std::ptr;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Barrier};
    use std::time::{Duration, Instant};

    mod exec_conformance {
        use std::ffi::{CStr, CString, OsString};
        use std::os::unix::ffi::{OsStrExt, OsStringExt};
        use std::path::{Path, PathBuf};

        use crate::app::core::test_support::test_core;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::environment::Environment;
        use crate::process::exec::{SearchErrorAction, classify_execvp_search_error};

        use super::{
            ALLOCATOR_FAILURE, ForkAllocatorTrapGuard, exit_code, initialize_job_globals, make_executable,
            run_raw_job, set_environment_entry,
        };

        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        enum ExecSubjectKind {
            Candidate,
        }

        trait ExecConformanceSubject {
            const KIND: ExecSubjectKind;

            async fn run(
                driver: &mut RoleDriver,
                arguments: &[CString],
                environment: &Environment,
                cwd: &CStr,
            ) -> (Vec<u8>, i32);
        }

        struct CandidateJob;

        struct CurrentJobHarness;

        impl CurrentJobHarness {
            fn new(core: &crate::app::core::CoreState) -> Self {
                initialize_job_globals(core);
                Self
            }
        }

        impl ExecConformanceSubject for CandidateJob {
            const KIND: ExecSubjectKind = ExecSubjectKind::Candidate;

            async fn run(
                driver: &mut RoleDriver,
                arguments: &[CString],
                environment: &Environment,
                cwd: &CStr,
            ) -> (Vec<u8>, i32) {
                run_raw_job(driver, arguments, Some(environment), Some(cwd)).await
            }
        }

        struct ExecFixture {
            root: PathBuf,
            cwd: PathBuf,
            caller_bin: PathBuf,
            selected_bin: PathBuf,
            denied_bin: PathBuf,
        }

        impl ExecFixture {
            fn new() -> Self {
                let root = PathBuf::from(
                    std::env::var_os("SOMA_EXEC_FIXTURE_ROOT").expect("missing private exec fixture root"),
                );
                let cwd = root.join("cwd");
                let caller_bin = root.join("caller-bin");
                let selected_bin = root.join("selected-bin");
                let denied_bin = root.join("denied-bin");
                std::fs::create_dir(&root).expect("failed to create WP2d fixture root");
                for directory in [&cwd, &caller_bin, &selected_bin, &denied_bin] {
                    std::fs::create_dir(directory).expect("failed to create WP2d fixture directory");
                }
                std::fs::create_dir(cwd.join("relative-bin"))
                    .expect("failed to create relative PATH fixture directory");
                Self {
                    root,
                    cwd,
                    caller_bin,
                    selected_bin,
                    denied_bin,
                }
            }

            fn cstring(path: &Path) -> CString {
                CString::new(
                    path.as_os_str()
                        .as_bytes(),
                )
                .expect("fixture path contains NUL")
            }

            fn install(&self, directory: &Path, name: &[u8], body: &[u8], mode: u32) -> PathBuf {
                let path = directory.join(OsString::from_vec(name.to_vec()));
                make_executable(&path, body, mode);
                path
            }

            fn environment(&self, path: Option<&[u8]>, entries: &[(&[u8], &[u8])]) -> Environment {
                let mut environment = Environment::default();
                if let Some(path) = path {
                    set_environment_entry(&mut environment, b"PATH", Some(path), false);
                }
                for (name, value) in entries {
                    set_environment_entry(&mut environment, name, Some(value), false);
                }
                environment
            }
        }

        impl Drop for ExecFixture {
            fn drop(&mut self) {
                std::fs::remove_dir_all(&self.root).expect("failed to remove WP2d fixture root");
            }
        }

        struct ConformanceEvidence {
            subject: ExecSubjectKind,
            scenarios: usize,
        }

        // This adapter calls the actual product job path. Any failed assertion rejects
        // the pinned API/version and its production preparation path.
        pub(super) fn run_candidate_exec_conformance() {
            let core = test_core();
            let _job_harness = CurrentJobHarness::new(&core);
            let evidence = run_role(|| async move {
                let mut driver = RoleDriver::start(core).expect("failed to start candidate job driver");
                let evidence = run_exec_conformance::<CandidateJob>(&mut driver).await;
                driver
                    .shutdown()
                    .await
                    .expect("candidate job driver shutdown failed");
                evidence
            })
            .expect("failed to create candidate job runtime");
            assert_eq!(evidence.subject, ExecSubjectKind::Candidate);
            assert_eq!(evidence.scenarios, 8);
        }

        async fn run_exec_conformance<S: ExecConformanceSubject>(
            driver: &mut RoleDriver,
        ) -> ConformanceEvidence {
            let fixture = ExecFixture::new();
            let cwd = ExecFixture::cstring(&fixture.cwd);
            let selected_path = fixture
                .selected_bin
                .as_os_str()
                .as_bytes();
            let _allocator_trap = ForkAllocatorTrapGuard::enable();
            let mut scenarios = 0;

            fixture.install(&fixture.caller_bin, b"path-choice", b"#!/bin/sh\nprintf caller-path", 0o755);
            fixture.install(&fixture.selected_bin, b"path-choice", b"#!/bin/sh\nprintf selected-path", 0o755);
            assert_exec::<S>(
                driver,
                &fixture,
                Some(selected_path),
                &cwd,
                &[b"path-choice"],
                (b"selected-path", 0),
                "selected PATH must override caller PATH",
            )
            .await;
            scenarios += 1;

            fixture.install(&fixture.cwd, b"empty-path-probe", b"#!/bin/sh\nprintf empty-path", 0o755);
            assert_exec::<S>(
                driver,
                &fixture,
                Some(b""),
                &cwd,
                &[b"empty-path-probe"],
                (b"empty-path", 0),
                "empty PATH must search the selected cwd",
            )
            .await;
            scenarios += 1;

            assert_exec::<S>(
                driver,
                &fixture,
                None,
                &cwd,
                &[b"sh", b"-c", b"printf unset-path"],
                (b"unset-path", 0),
                "unset PATH must use the fixed GNU default, not caller PATH",
            )
            .await;
            scenarios += 1;

            fixture.install(
                &fixture
                    .cwd
                    .join("relative-bin"),
                b"relative-probe",
                b"#!/bin/sh\nprintf relative-path",
                0o755,
            );
            assert_exec::<S>(
                driver,
                &fixture,
                Some(b"relative-bin"),
                &cwd,
                &[b"relative-probe"],
                (b"relative-path", 0),
                "relative PATH entries must be evaluated after chdir",
            )
            .await;
            scenarios += 1;

            fixture.install(&fixture.denied_bin, b"permission-probe", b"#!/bin/sh\nprintf denied-path", 0o644);
            fixture.install(
                &fixture.selected_bin,
                b"permission-probe",
                b"#!/bin/sh\nprintf eacces-continued",
                0o755,
            );
            let search_path = [
                fixture
                    .denied_bin
                    .as_os_str()
                    .as_bytes(),
                b":".as_slice(),
                fixture
                    .selected_bin
                    .as_os_str()
                    .as_bytes(),
            ]
            .concat();
            assert_exec::<S>(
                driver,
                &fixture,
                Some(&search_path),
                &cwd,
                &[b"permission-probe"],
                (b"eacces-continued", 0),
                "EACCES must continue to later PATH entries",
            )
            .await;
            scenarios += 1;

            assert_exec::<S>(
                driver,
                &fixture,
                Some(
                    fixture
                        .denied_bin
                        .as_os_str()
                        .as_bytes(),
                ),
                &cwd,
                &[b"permission-probe"],
                (b"", 1),
                "final EACCES must remain an asynchronous child exit",
            )
            .await;
            scenarios += 1;

            let enoexec_path =
                fixture.install(&fixture.selected_bin, b"enoexec-probe", b"printf 'enoexec:%s' \"$1\"", 0o755);
            assert_exec::<S>(
                driver,
                &fixture,
                Some(selected_path),
                &cwd,
                &[b"enoexec-probe", b"raw-argv-\xff"],
                (b"enoexec:raw-argv-\xff", 0),
                "ENOEXEC must fall back to /bin/sh without changing raw argv",
            )
            .await;
            assert!(enoexec_path.is_file());
            scenarios += 1;

            let raw_name = b"raw-argv0-\xff";
            let raw_executable = fixture
                .selected_bin
                .join(OsString::from_vec(raw_name.to_vec()));
            std::os::unix::fs::symlink("/bin/sh", &raw_executable)
                .expect("failed to create raw argv0 self-exec fixture");
            let report = fixture
                .root
                .join("raw-exec.report");
            let report_bytes = report
                .as_os_str()
                .as_bytes();
            let environment = fixture.environment(
                Some(selected_path),
                &[(b"SOMA_WP2D_EXEC_REPORT", report_bytes), (b"RAW_ENV", b"raw-env-\xfe")],
            );
            let arguments = [
                CString::new(raw_name.as_slice()).unwrap(),
                CString::new("-c").unwrap(),
                CString::new("printf '%s\\000%s\\000' \"$0\" \"$RAW_ENV\" > \"$SOMA_WP2D_EXEC_REPORT\"")
                    .unwrap(),
            ];
            let (_output, status) = S::run(driver, &arguments, &environment, &cwd).await;
            assert_eq!(exit_code(status), Some(0), "raw argv0 self-exec failed");
            assert_ne!(exit_code(status), Some(ALLOCATOR_FAILURE));
            assert_eq!(
                std::fs::read(report).expect("raw argv0 self-exec did not write its report"),
                [raw_name.as_slice(), b"\0", b"raw-env-\xfe", b"\0"].concat()
            );
            scenarios += 1;

            if S::KIND == ExecSubjectKind::Candidate {
                assert_frozen_execvp_edges::<S>(driver, &fixture, &cwd).await;
            }

            ConformanceEvidence {
                subject: S::KIND,
                scenarios,
            }
        }

        async fn assert_frozen_execvp_edges<S: ExecConformanceSubject>(
            driver: &mut RoleDriver,
            fixture: &ExecFixture,
            cwd: &CString,
        ) {
            assert_eq!(
                classify_execvp_search_error(&std::io::Error::from(rustix::io::Errno::ACCESS)),
                SearchErrorAction::ContinueAfterAccessDenied
            );
            for errno in [
                rustix::io::Errno::NOENT,
                rustix::io::Errno::STALE,
                rustix::io::Errno::NOTDIR,
                rustix::io::Errno::NODEV,
                rustix::io::Errno::TIMEDOUT,
            ] {
                assert_eq!(
                    classify_execvp_search_error(&std::io::Error::from(errno)),
                    SearchErrorAction::Continue
                );
            }
            assert_eq!(
                classify_execvp_search_error(&std::io::Error::from(rustix::io::Errno::IO)),
                SearchErrorAction::Return
            );

            let not_directory = fixture
                .root
                .join("not-directory");
            std::fs::write(&not_directory, b"not a directory").unwrap();
            let enotdir_then_selected = [
                not_directory
                    .as_os_str()
                    .as_bytes(),
                b":".as_slice(),
                fixture
                    .selected_bin
                    .as_os_str()
                    .as_bytes(),
            ]
            .concat();
            assert_exec::<S>(
                driver,
                fixture,
                Some(&enotdir_then_selected),
                cwd,
                &[b"path-choice"],
                (b"selected-path", 0),
                "ENOTDIR must continue to a later PATH entry",
            )
            .await;

            let overlong_then_selected = [
                vec![b'x'; 4096],
                b":".to_vec(),
                fixture
                    .selected_bin
                    .as_os_str()
                    .as_bytes()
                    .to_vec(),
            ]
            .concat();
            assert_exec::<S>(
                driver,
                fixture,
                Some(&overlong_then_selected),
                cwd,
                &[b"path-choice"],
                (b"selected-path", 0),
                "an overlong PATH entry must be skipped before a usable entry",
            )
            .await;
            assert_exec::<S>(
                driver,
                fixture,
                Some(b"/bin"),
                cwd,
                &[b""],
                (b"", 1),
                "an empty filename must fail asynchronously",
            )
            .await;
            let long_name = vec![b'n'; 256];
            assert_exec::<S>(
                driver,
                fixture,
                Some(b"/bin"),
                cwd,
                &[&long_name],
                (b"", 1),
                "a filename over NAME_MAX must fail asynchronously",
            )
            .await;
        }

        async fn assert_exec<S: ExecConformanceSubject>(
            driver: &mut RoleDriver,
            fixture: &ExecFixture,
            path: Option<&[u8]>,
            cwd: &CString,
            arguments: &[&[u8]],
            expected: (&[u8], i32),
            contract: &str,
        ) {
            let environment = fixture.environment(path, &[(b"RAW_ENV", b"raw-env-\xfe")]);
            let arguments = arguments
                .iter()
                .map(|argument| CString::new(*argument).expect("fixture argv contains NUL"))
                .collect::<Vec<_>>();
            let (output, status) = S::run(driver, &arguments, &environment, cwd).await;
            let (expected_output, expected_exit) = expected;
            assert_eq!(exit_code(status), Some(expected_exit), "{contract}");
            assert_ne!(
                exit_code(status),
                Some(ALLOCATOR_FAILURE),
                "{contract}: child allocated, deallocated, or ran allocator-backed Drop"
            );
            assert_eq!(output, expected_output, "{contract}");
        }
    }

    use crate::app::core::test_support::test_core;
    use crate::app::driver::{RoleDriver, run_role};
    use crate::environment::Environment;
    use crate::geometry::Size;
    use crate::process::_exit;
    use crate::process::exec::{ChildExec, PreparedExec};
    use crate::process::job::{
        JobCallbacks, JobCommand, JobFlags, JobSpec, job_check_died, job_dispatch, job_run,
    };
    use crate::process::{
        ChildEnvp, ExecSignalState, PipePaneSpawnData, PreparedArgv, PreparedEnvironment, ProcessEnvironment,
        pipe_pane_child_exec,
    };
    use nix::sys::signal::{SaFlags, SigAction, SigHandler, SigSet, SigmaskHow, Signal, kill, sigprocmask};
    use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
    use nix::unistd::{ForkResult, Pid, fork};
    use rustix::io::{FdFlags, dup, fcntl_getfd, fcntl_setfd};
    use std::cell::RefCell;
    use std::rc::Rc;

    const CHILD_TEST: &str = "process::tests::process_spawn_contract_child";
    pub(crate) const CHILD_DEADLINE: Duration = Duration::from_secs(2);
    pub(crate) const ALLOCATOR_FAILURE: i32 = 90;
    const TEST_JOB_SIZE: Size = Size {
        width: 80,
        height: 24,
    };

    mod given_child_descriptors {
        use super::*;
        use crate::process::{Mode, OFlags, open};

        /// Given child-side null descriptors, when opened and duplicated, then access modes and inheritance survive.
        #[test]
        fn null_descriptors_keep_access_modes_and_no_cloexec() {
            // Given
            for flags in [OFlags::RDWR, OFlags::WRONLY] {
                // When
                let descriptor = open(c"/dev/null", flags, Mode::empty()).unwrap();
                let duplicate = dup(&descriptor).unwrap();

                // Then
                assert_eq!(fcntl_getfd(&descriptor).unwrap(), FdFlags::empty());
                assert_eq!(fcntl_getfd(&duplicate).unwrap(), FdFlags::empty());
                let mut file = std::fs::File::from(duplicate);
                file.write_all(b"discarded")
                    .unwrap();
                let read = file.read(&mut [0]);
                if flags == OFlags::RDWR {
                    assert_eq!(read.unwrap(), 0);
                } else {
                    assert_eq!(
                        read.unwrap_err()
                            .raw_os_error(),
                        Some(rustix::io::Errno::BADF.raw_os_error())
                    );
                }
            }
        }
    }

    mod given_prepared_process_inputs {
        use super::*;
        use crate::process::{PreparedShellArgv0, PwdMode};

        /// Given shell paths, when argv0 is prepared, then basename and trailing-slash bytes are preserved.
        #[test]
        fn shell_names_preserve_empty_trailing_slash_and_non_utf8_bytes() {
            // Given
            let cases: [(&[u8], &[u8]); 5] = [
                (b"/bin/sh", b"sh"),
                (b"sh", b"sh"),
                (b"", b""),
                (b"/bin/", b"/bin/"),
                (b"/raw/shell-\xff", b"shell-\xff"),
            ];
            for (shell, expected) in cases {
                let shell = CString::new(shell).unwrap();

                // When
                let prepared = PreparedShellArgv0::prepare(&shell, false);
                let argv0 = prepared.as_c_str();

                // Then
                assert_eq!(argv0.to_bytes(), expected, "shell {shell:?}");
                assert_eq!(
                    argv0
                        .as_ptr()
                        .cast::<u8>(),
                    prepared
                        .bytes
                        .as_ptr()
                );
            }
        }

        /// Given a raw shell basename, when preparing a login shell, then exactly one dash precedes it.
        #[test]
        fn login_argv0_prefixes_the_raw_basename() {
            // Given
            let shell = CString::new(b"/raw/-shell-\xfe".as_slice()).unwrap();

            // When
            let prepared = PreparedShellArgv0::prepare(&shell, true);
            let argv0 = prepared.as_c_str();

            // Then
            assert_eq!(argv0.to_bytes(), b"--shell-\xfe");
            assert_eq!(
                argv0
                    .as_ptr()
                    .cast::<u8>(),
                prepared
                    .bytes
                    .as_ptr()
            );
        }

        /// Given many raw entries, when a larger variant is prepared, then every table keeps its backing stable.
        #[test]
        fn large_environment_variants_keep_all_entries_and_the_base_snapshot() {
            // Given
            let mut environment = Environment::default();
            let value = vec![b'x'; 512];
            for index in 0..64 {
                environment.set(format!("ENTRY_{index:02}").as_bytes(), &value, false);
            }
            environment.set(b"RAW", b"value-\xff", false);
            let prepared = PreparedEnvironment::prepare(&environment);
            let before = environment_entries(prepared.child_view());

            // When
            let pwd = prepared.with_pwd(c"/selected");
            let shell = pwd
                .child_view()
                .with_variable(b"SHELL", b"/raw/\xfe\0ignored");
            let entries = environment_entries(shell.child_view());

            // Then
            assert_eq!(entries.len(), before.len() + 2);
            assert!(
                entries
                    .iter()
                    .any(|entry| entry == b"PWD=/selected")
            );
            assert_eq!(
                entries
                    .last()
                    .unwrap(),
                b"SHELL=/raw/\xfe"
            );
            for entry in &before {
                assert!(entries.contains(entry), "missing original entry {entry:?}");
            }
            assert_eq!(environment_entries(prepared.child_view()), before);
        }

        /// Given no words, when argv is prepared, then only the terminal null is emitted.
        #[test]
        fn empty_arguments_have_no_program_and_one_terminal_null() {
            // When
            let prepared = PreparedArgv::from_words(&[]);
            let view = prepared.child_view();

            // Then
            assert_eq!(view.entries(), &[ptr::null()]);
            assert_eq!(view.program, None);
        }

        /// Given an empty word and raw bytes, when argv is prepared, then neither ends the argument table.
        #[test]
        fn empty_and_non_utf8_words_keep_their_positions() {
            // Given
            let raw = CString::new(b"raw-\xff".as_slice()).unwrap();
            let words = [c"", raw.as_c_str(), c"tail"];

            // When
            let prepared = PreparedArgv::from_words(&words);
            let view = prepared.child_view();

            // Then
            assert_eq!(view.program, Some(c""));
            assert_eq!(view.entries(), &[words[0].as_ptr(), raw.as_ptr(), words[2].as_ptr(), ptr::null()]);
        }

        /// Given a prepared base, when preserved, then the exact backing and pointer table are borrowed.
        #[test]
        fn preserving_environment_reuses_the_base_snapshot() {
            // Given
            let mut environment = Environment::default();
            environment.set(b"PWD", b"raw-\xfe", false);
            let prepared = PreparedEnvironment::prepare(&environment);

            // When
            let preserved = prepared.variant(PwdMode::Preserve);

            // Then
            assert_eq!(
                preserved
                    .child_view()
                    .pointers
                    .as_ptr(),
                prepared
                    .child_view()
                    .pointers
                    .as_ptr()
            );
            assert_eq!(environment_entries(preserved.child_view()), [b"PWD=raw-\xfe".to_vec()]);
        }

        /// Given PWD prefixes but no PWD, when a raw cwd is selected, then PWD is inserted in name order.
        #[test]
        fn missing_pwd_is_inserted_without_replacing_prefix_names() {
            // Given
            let mut environment = Environment::default();
            for (name, value) in
                [(b"PW".as_slice(), b"before".as_slice()), (b"PWD-", b"dash"), (b"PX", b"after")]
            {
                environment.set(name, value, false);
            }
            let prepared = PreparedEnvironment::prepare(&environment);
            let cwd = CString::new(b"/raw/\xff".as_slice()).unwrap();

            // When
            let selected = prepared.variant(PwdMode::Set(&cwd));

            // Then
            assert_eq!(
                environment_entries(selected.child_view()),
                [b"PW=before".to_vec(), b"PWD=/raw/\xff".to_vec(), b"PWD-=dash".to_vec(), b"PX=after".to_vec()]
            );
            assert_eq!(
                environment_entries(prepared.child_view()),
                [b"PW=before".to_vec(), b"PWD-=dash".to_vec(), b"PX=after".to_vec()]
            );
        }

        /// Given an old PWD, when an empty cwd is selected, then only PWD changes and the base stays intact.
        #[test]
        fn empty_pwd_is_exported_without_mutating_the_base() {
            // Given
            let mut environment = Environment::default();
            environment.set(b"PWD", b"old", false);
            environment.set(b"RAW", b"value-\xfe", false);
            let prepared = PreparedEnvironment::prepare(&environment);

            // When
            let selected = prepared.variant(PwdMode::Set(c""));

            // Then
            assert_eq!(
                environment_entries(selected.child_view()),
                [b"PWD=".to_vec(), b"RAW=value-\xfe".to_vec()]
            );
            assert_eq!(
                environment_entries(prepared.child_view()),
                [b"PWD=old".to_vec(), b"RAW=value-\xfe".to_vec()]
            );
        }

        #[test]
        fn raw_arguments_keep_their_borrowed_strings_and_terminal_null() {
            let first = CString::new(b"raw-\xff".as_slice()).unwrap();
            let second = c"second";
            let prepared = PreparedArgv::from_words(&[first.as_c_str(), second]);
            let view = prepared.child_view();

            assert_eq!(view.entries(), &[first.as_ptr(), second.as_ptr(), ptr::null()]);
        }

        #[test]
        fn replacing_pwd_keeps_raw_environment_bytes_and_leaves_the_base_unchanged() {
            let mut environment = Environment::default();
            environment.set(b"PWD", b"old", false);
            environment.set(b"RAW", b"value-\xfe", false);
            let prepared = PreparedEnvironment::prepare(&environment);
            let selected = prepared.variant(PwdMode::Set(c"/selected"));
            let base_view = prepared.child_view();
            let selected_view = selected.child_view();
            let base_pointers = base_view.pointers;
            let selected_pointers = selected_view.pointers;

            assert_eq!(base_view.bytes, b"PWD=old\0RAW=value-\xfe\0");
            assert_eq!(selected_view.bytes, b"PWD=/selected\0RAW=value-\xfe\0");
            assert!(
                base_pointers
                    .last()
                    .unwrap()
                    .is_null()
            );
            assert!(
                selected_pointers
                    .last()
                    .unwrap()
                    .is_null()
            );
        }
    }
    const INHERITED_FD_MINIMUM: i32 = 200;
    const EXPECTED_RESET_SIGNALS: [Signal; 11] = [
        Signal::SIGPIPE,
        Signal::SIGTSTP,
        Signal::SIGINT,
        Signal::SIGQUIT,
        Signal::SIGHUP,
        Signal::SIGCHLD,
        Signal::SIGCONT,
        Signal::SIGTERM,
        Signal::SIGUSR1,
        Signal::SIGUSR2,
        Signal::SIGWINCH,
    ];

    static FORBID_CHILD_ALLOCATIONS: AtomicBool = AtomicBool::new(false);
    static ALLOCATION_ALLOWED_PID: AtomicUsize = AtomicUsize::new(0);

    fn child_allocations_are_forbidden() -> bool {
        FORBID_CHILD_ALLOCATIONS.load(Ordering::Relaxed)
            && ALLOCATION_ALLOWED_PID.load(Ordering::Relaxed) != std::process::id() as usize
    }

    pub(crate) fn fork_allocator_trap_state() -> (bool, usize) {
        (FORBID_CHILD_ALLOCATIONS.load(Ordering::Relaxed), ALLOCATION_ALLOWED_PID.load(Ordering::Relaxed))
    }

    struct ForkAwareTestAllocator;

    #[global_allocator]
    static TEST_ALLOCATOR: ForkAwareTestAllocator = ForkAwareTestAllocator;

    // SAFETY: every operation forwards the caller's allocation contract to System;
    // the child trap uses only atomic loads and the async-signal-safe _exit.
    unsafe impl GlobalAlloc for ForkAwareTestAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            if child_allocations_are_forbidden() {
                _exit(ALLOCATOR_FAILURE);
            }
            allocation_stats::ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
            unsafe { System.alloc(layout) }
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            if child_allocations_are_forbidden() {
                _exit(ALLOCATOR_FAILURE);
            }
            allocation_stats::ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
            unsafe { System.alloc_zeroed(layout) }
        }

        unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            if child_allocations_are_forbidden() {
                _exit(ALLOCATOR_FAILURE);
            }
            allocation_stats::ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
            unsafe { System.realloc(pointer, layout, new_size) }
        }

        unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
            if child_allocations_are_forbidden() {
                _exit(ALLOCATOR_FAILURE);
            }
            unsafe { System.dealloc(pointer, layout) };
        }
    }

    struct SpawnedChild {
        child: OwnedChild,
        pipe: UnixStream,
    }

    pub(crate) struct OwnedChild {
        pid: i32,
        reaped: bool,
    }

    pub(crate) struct ForkAllocatorTrapGuard {
        previous_forbid: bool,
        previous_allowed_pid: usize,
    }

    #[derive(Clone, Copy)]
    enum WaitTarget {
        Exited,
        Stopped,
    }

    impl OwnedChild {
        pub(crate) fn new(pid: i32) -> Self {
            Self {
                pid,
                reaped: false,
            }
        }

        pub(crate) fn pid(&self) -> i32 {
            self.pid
        }

        pub(crate) fn assert_running(&mut self) {
            match waitpid(Pid::from_raw(self.pid), Some(WaitPidFlag::WNOHANG)) {
                Ok(WaitStatus::StillAlive) => {}
                Ok(status) => {
                    self.reaped = true;
                    panic!("child {} exited before parent release: {status:?}", self.pid);
                }
                Err(error) => panic!("waitpid({}, WNOHANG) failed: {error}", self.pid),
            }
        }

        pub(crate) fn wait_exited(&mut self) -> i32 {
            self.wait_for(WaitTarget::Exited)
        }

        fn wait_stopped(&mut self) {
            self.wait_for(WaitTarget::Stopped);
        }

        fn wait_for(&mut self, target: WaitTarget) -> i32 {
            let deadline = Instant::now() + CHILD_DEADLINE;
            let options = WaitPidFlag::WNOHANG
                | match target {
                    WaitTarget::Exited => WaitPidFlag::empty(),
                    WaitTarget::Stopped => WaitPidFlag::WUNTRACED,
                };

            loop {
                let status = waitpid(Pid::from_raw(self.pid), Some(options)).expect("child waitpid failed");
                if status == WaitStatus::StillAlive {
                    assert!(Instant::now() < deadline, "child {} exceeded {CHILD_DEADLINE:?}", self.pid);
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                }
                if let (WaitTarget::Stopped, WaitStatus::Stopped(_, signal)) = (target, status) {
                    return ((signal as i32) << 8) | 0x7f;
                }
                self.reaped = true;
                assert!(
                    matches!(target, WaitTarget::Exited),
                    "child {} exited before stopping: {status:?}",
                    self.pid
                );
                return match status {
                    WaitStatus::Exited(_, code) => code << 8,
                    WaitStatus::Signaled(_, signal, core_dumped) => {
                        (signal as i32) | (i32::from(core_dumped) << 7)
                    }
                    status => panic!("unexpected child status: {status:?}"),
                };
            }
        }
    }

    impl Drop for OwnedChild {
        fn drop(&mut self) {
            if self.reaped {
                return;
            }

            let deadline = Instant::now() + CHILD_DEADLINE;
            let pid = Pid::from_raw(self.pid);
            let mut kill_sent = false;
            loop {
                match waitpid(pid, Some(WaitPidFlag::WNOHANG)).map_err(io::Error::from) {
                    Ok(WaitStatus::Exited(..) | WaitStatus::Signaled(..)) => {
                        self.reaped = true;
                        return;
                    }
                    Err(error) if error.raw_os_error() == Some(rustix::io::Errno::CHILD.raw_os_error()) => {
                        self.reaped = true;
                        return;
                    }
                    Err(error) => {
                        eprintln!("[wp3 pipe] cleanup waitpid({pid}) failed: {error}");
                        return;
                    }
                    Ok(WaitStatus::StillAlive) if Instant::now() < deadline => {
                        if !kill_sent {
                            if let Err(error) = kill(pid, Signal::SIGKILL) {
                                eprintln!("[wp3 pipe] cleanup kill({pid}) failed: {error}");
                            }
                            kill_sent = true;
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Ok(WaitStatus::StillAlive) => {
                        eprintln!("[wp3 pipe] cleanup could not reap child {pid} within {CHILD_DEADLINE:?}");
                        return;
                    }
                    Ok(status) => {
                        eprintln!("[wp3 pipe] cleanup waitpid({pid}) returned {status:?}");
                        return;
                    }
                }
            }
        }
    }

    impl ForkAllocatorTrapGuard {
        pub(crate) fn enable() -> Self {
            let previous_allowed_pid =
                ALLOCATION_ALLOWED_PID.swap(std::process::id() as usize, Ordering::Relaxed);
            let previous_forbid = FORBID_CHILD_ALLOCATIONS.swap(true, Ordering::Relaxed);
            Self {
                previous_forbid,
                previous_allowed_pid,
            }
        }
    }

    impl Drop for ForkAllocatorTrapGuard {
        fn drop(&mut self) {
            FORBID_CHILD_ALLOCATIONS.store(false, Ordering::Relaxed);
            ALLOCATION_ALLOWED_PID.store(self.previous_allowed_pid, Ordering::Relaxed);
            FORBID_CHILD_ALLOCATIONS.store(self.previous_forbid, Ordering::Relaxed);
        }
    }

    pub(crate) struct SignalMaskGuard {
        previous: SigSet,
        active: bool,
    }

    struct CompanionThread {
        running: Arc<AtomicBool>,
        handle: Option<std::thread::JoinHandle<()>>,
    }

    impl CompanionThread {
        fn start() -> Self {
            let running = Arc::new(AtomicBool::new(true));
            let started = Arc::new(Barrier::new(2));
            let thread_running = Arc::clone(&running);
            let thread_started = Arc::clone(&started);
            let handle = std::thread::spawn(move || {
                thread_started.wait();
                while thread_running.load(Ordering::Acquire) {
                    std::thread::yield_now();
                }
            });
            started.wait();
            Self {
                running,
                handle: Some(handle),
            }
        }

        fn finish(mut self) {
            self.running
                .store(false, Ordering::Release);
            self.handle
                .take()
                .expect("companion thread handle missing")
                .join()
                .expect("active companion thread panicked");
        }
    }

    impl Drop for CompanionThread {
        fn drop(&mut self) {
            self.running
                .store(false, Ordering::Release);
            if let Some(handle) = self
                .handle
                .take()
                && handle
                    .join()
                    .is_err()
            {
                eprintln!("[wp3 pipe] companion thread panicked during cleanup");
            }
        }
    }

    impl SignalMaskGuard {
        pub(crate) fn block_all() -> Self {
            let mut previous = SigSet::empty();
            sigprocmask(SigmaskHow::SIG_BLOCK, Some(&SigSet::all()), Some(&mut previous))
                .expect("failed to block signals");
            Self {
                previous,
                active: true,
            }
        }

        pub(crate) fn previous(&self) -> SigSet {
            self.previous
        }

        pub(crate) fn restore(&mut self) {
            if !self.active {
                return;
            }
            sigprocmask(SigmaskHow::SIG_SETMASK, Some(&self.previous), None)
                .expect("failed to restore signal mask");
            self.active = false;
        }
    }

    impl Drop for SignalMaskGuard {
        fn drop(&mut self) {
            if self.active
                && let Err(error) = sigprocmask(SigmaskHow::SIG_SETMASK, Some(&self.previous), None)
            {
                eprintln!("[wp3 pipe] failed to restore signal mask during cleanup: {error}");
            }
        }
    }

    pub(crate) fn last_errno() -> i32 {
        io::Error::last_os_error()
            .raw_os_error()
            .unwrap()
    }

    fn private_child(case: &str) -> std::process::ExitStatus {
        let executable = std::env::current_exe().expect("missing current unit-test executable");
        let working_directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("_ref/tmp");
        assert!(working_directory.is_dir(), "missing private child working directory");

        eprintln!("[wp3 pipe] case={case} phase=launch");
        let mut command = Command::new("/usr/bin/prlimit");
        command
            .args(["--core=0", "--", "/usr/bin/timeout", "--signal=TERM", "--kill-after=1s", "5s"])
            .arg(executable)
            .args(["--exact", CHILD_TEST, "--nocapture", "--test-threads=1"])
            .current_dir(&working_directory)
            .env("SOMA_PROCESS_SPAWN_CASE", case);
        if case == "wp2d-candidate" {
            // Configure the isolated process before it starts any Rust threads.
            let root = working_directory.join(format!("wp2d-exec-conformance-{}", std::process::id()));
            command.env("PATH", root.join("caller-bin"));
            command.env("SOMA_EXEC_FIXTURE_ROOT", root);
        }
        if case.starts_with("job-unselected-env-")
            || case.starts_with("job-selected-base-")
            || case.starts_with("job-selected-cwd-")
        {
            command.env("HOME", "/");
        }
        let status = command
            .status()
            .unwrap_or_else(|error| panic!("failed to launch private {case} test: {error}"));
        eprintln!("[wp3 pipe] case={case} phase=complete status={status}");
        status
    }

    #[test]
    fn pipe_pane_spawn_contracts_run_in_private_processes() {
        for case in [
            "default",
            "input-only",
            "output-only",
            "both",
            "raw-command",
            "fd-closure",
            "setup-failure",
            "async-nonzero",
            "owned-child-unwind",
            "signals",
            "multithreaded-parent",
        ] {
            let status = private_child(case);
            assert!(status.success(), "private {case} test failed: {status}");
        }
    }

    #[test]
    fn fork_allocator_detector_controls_run_in_private_processes() {
        let allowed = private_child("allocator-allowed");
        assert!(allowed.success(), "allowed allocator control failed: {allowed}");

        let alloc_forbidden = private_child("allocator-alloc-forbidden");
        assert_eq!(
            alloc_forbidden.code(),
            Some(ALLOCATOR_FAILURE),
            "alloc detector control was not trapped: {alloc_forbidden}"
        );

        let forbidden = private_child("allocator-dealloc-forbidden");
        assert_eq!(
            forbidden.code(),
            Some(ALLOCATOR_FAILURE),
            "dealloc detector control was not trapped: {forbidden}"
        );
    }

    #[test]
    fn job_spawn_contracts_run_in_private_processes() {
        for case in ["job-preparation", "job-raw-exec", "job-socket-stderr", "job-pty"] {
            let status = private_child(case);
            assert!(status.success(), "private {case} test failed: {status}");
        }
    }

    #[test]
    fn wp2d_exec_conformance_contracts_run_in_private_processes() {
        let status = private_child("wp2d-candidate");
        assert!(status.success(), "private exec conformance test failed: {status}");
    }

    #[test]
    fn process_spawn_contract_child() {
        let Some(case) = std::env::var_os("SOMA_PROCESS_SPAWN_CASE") else {
            return;
        };

        let case = case
            .to_str()
            .expect("spawn case name is not UTF-8");
        eprintln!("[wp3 pipe] case={case} phase=exercise");
        match case {
            "default" => direction_case(
                b"printf hidden-default-output; IFS= read -r line; [ \"$line\" = default-input ]",
                true,
                false,
                b"default-input\n",
                b"",
            ),
            "input-only" => direction_case(
                b"if IFS= read -r line; then exit 4; fi; printf input-only-output; printf hidden-stderr >&2",
                false,
                true,
                b"",
                b"input-only-output",
            ),
            "output-only" => direction_case(
                b"printf hidden-output-only-output; IFS= read -r line; [ \"$line\" = output-only-input ]",
                true,
                false,
                b"output-only-input\n",
                b"",
            ),
            "both" => direction_case(
                b"IFS= read -r line; printf 'reply:%s' \"$line\"; printf hidden-stderr >&2",
                true,
                true,
                b"duplex\n",
                b"reply:duplex",
            ),
            "raw-command" => {
                direction_case(b"printf '%s' 'raw-\xff-argument'", false, true, b"", b"raw-\xff-argument")
            }
            "fd-closure" => descriptor_closure_case(),
            "setup-failure" => setup_failure_exits_one(),
            "async-nonzero" => asynchronous_shell_failure_is_not_a_startup_failure(),
            "owned-child-unwind" => owned_child_kills_and_reaps_on_unwind(),
            "signals" => signal_dispositions_and_mask_are_preserved(),
            "multithreaded-parent" => spawn_with_another_active_thread(),
            "allocator-allowed" => allocator_allowed_control(),
            "allocator-alloc-forbidden" => allocator_alloc_forbidden_control(),
            "allocator-dealloc-forbidden" => allocator_dealloc_forbidden_control(),
            "job-preparation" => job_preparation_contracts(),
            "job-raw-exec" => job_raw_exec_contracts(),
            "wp2d-candidate" => exec_conformance::run_candidate_exec_conformance(),
            "job-socket-stderr" => job_socket_stderr_contract(),
            "job-pty" => job_pty_contract(),
            unknown => panic!("unknown spawn case: {unknown}"),
        }
    }

    fn allocator_allowed_control() {
        let allocation = std::hint::black_box(Box::new(0_u64));
        let pointer = std::hint::black_box(ptr::from_ref(allocation.as_ref()));
        assert!(!pointer.is_null(), "allocator control allocation failed");
        drop(std::hint::black_box(allocation));
    }

    fn allocator_alloc_forbidden_control() {
        FORBID_CHILD_ALLOCATIONS.store(true, Ordering::Relaxed);
        std::hint::black_box(Box::new(0_u64));
        std::process::exit(91);
    }

    fn allocator_dealloc_forbidden_control() {
        let allocation = std::hint::black_box(Box::new(0_u64));
        FORBID_CHILD_ALLOCATIONS.store(true, Ordering::Relaxed);
        drop(std::hint::black_box(allocation));
        std::process::exit(91);
    }

    fn spawn_shell(command: &[u8], pipe_to_stdin: bool, pipe_from_stdout: bool) -> SpawnedChild {
        spawn_shell_with_setup_failure(command, pipe_to_stdin, pipe_from_stdout, false)
    }

    fn spawn_shell_with_setup_failure(
        command: &[u8],
        pipe_to_stdin: bool,
        pipe_from_stdout: bool,
        fail_open: bool,
    ) -> SpawnedChild {
        let command = CString::new(command).expect("test command contains NUL");
        let (parent_pipe, child_pipe) = UnixStream::pair().expect("failed to create test socketpair");
        parent_pipe
            .set_read_timeout(Some(CHILD_DEADLINE))
            .expect("failed to set read deadline");
        parent_pipe
            .set_write_timeout(Some(CHILD_DEADLINE))
            .expect("failed to set write deadline");
        let prepared_argv = PreparedArgv::from_words(&[c"sh", c"-c", command.as_c_str()]);
        let environment = ProcessEnvironment::capture();
        let environment_view = environment.child_view();
        let prepared_path = PreparedExec::prepare_path_for(c"/bin/sh", environment_view);
        let prepared_exec =
            PreparedExec::prepare(prepared_argv.child_view(), environment_view, &prepared_path, c"/bin/sh");

        let mut signal_mask = SignalMaskGuard::block_all();
        let spawn = PipePaneSpawnData::prepare(
            ChildExec::borrowed(&prepared_exec),
            signal_mask.previous(),
            [parent_pipe.as_fd(), child_pipe.as_fd()],
            pipe_to_stdin,
            pipe_from_stdout,
        );

        let child = fork_test_child(ForkChildAction::PipePane {
            spawn: &spawn,
            fail_open,
        });
        drop(child_pipe);
        signal_mask.restore();

        SpawnedChild {
            child,
            pipe: parent_pipe,
        }
    }

    fn direction_case(
        command: &[u8],
        pipe_to_stdin: bool,
        pipe_from_stdout: bool,
        input: &[u8],
        expected_output: &[u8],
    ) {
        let mut child = spawn_shell(command, pipe_to_stdin, pipe_from_stdout);
        if !input.is_empty() {
            child
                .pipe
                .write_all(input)
                .expect("failed to write child input");
            child
                .pipe
                .shutdown(std::net::Shutdown::Write)
                .expect("failed to finish child input");
        }

        let mut output = Vec::new();
        if pipe_from_stdout {
            child
                .pipe
                .read_to_end(&mut output)
                .expect("failed to read child output");
        }
        let status = child
            .child
            .wait_exited();
        assert_eq!(exit_code(status), Some(0), "child status {status:#x}");
        assert_eq!(output, expected_output);
    }

    fn descriptor_closure_case() {
        let source = std::fs::File::open("/dev/null").expect("failed to open inherited test FD source");
        // Keep low duplicates alive until dup supplies a uniquely owned high FD.
        // Unlike F_DUPFD, this safe API returns ownership without from_raw_fd.
        let mut low_descriptors = Vec::with_capacity(INHERITED_FD_MINIMUM as usize);
        let inherited = loop {
            let descriptor = dup(&source).expect("failed to duplicate inherited test FD");
            if descriptor.as_raw_fd() >= INHERITED_FD_MINIMUM {
                break descriptor;
            }
            low_descriptors.push(descriptor);
        };
        drop(low_descriptors);
        let inherited_fd = inherited.as_raw_fd();
        assert!(
            inherited_fd >= INHERITED_FD_MINIMUM,
            "failed to duplicate a unique high FD, result {inherited_fd}, errno {}",
            last_errno()
        );
        let original_flags = fcntl_getfd(&inherited).expect("failed to inspect inherited FD flags");
        fcntl_setfd(&inherited, original_flags & !FdFlags::CLOEXEC)
            .expect("failed to clear inherited FD CLOEXEC");
        let inheritable_flags = fcntl_getfd(&inherited).expect("failed to recheck inherited FD flags");
        assert!(!inheritable_flags.contains(FdFlags::CLOEXEC), "test FD remains CLOEXEC");

        let inherited_fd = inherited.as_raw_fd();
        let command =
            format!("if [ ! -e /proc/self/fd/{inherited_fd} ]; then printf fd-closed; else printf fd-open; fi");
        let plain_exec = Command::new("/bin/sh")
            .args(["-c", &command])
            .output()
            .expect("failed to run inheritable FD negative control");
        assert!(
            plain_exec
                .status
                .success(),
            "plain exec control failed: {plain_exec:?}"
        );
        assert_eq!(plain_exec.stdout, b"fd-open");

        let mut child = spawn_shell(command.as_bytes(), false, true);
        let mut output = Vec::new();
        child
            .pipe
            .read_to_end(&mut output)
            .expect("failed to read closure result");
        let status = child
            .child
            .wait_exited();

        assert_eq!(exit_code(status), Some(0));
        assert_eq!(output, b"fd-closed");
        assert_eq!(
            std::fs::File::from(inherited)
                .metadata()
                .expect("parent lost inherited FD")
                .len(),
            0
        );
    }

    fn setup_failure_exits_one() {
        let mut child = spawn_shell_with_setup_failure(b"exit 77", true, false, true);
        let status = child
            .child
            .wait_exited();
        assert_eq!(exit_code(status), Some(1));
        assert_ne!(exit_code(status), Some(ALLOCATOR_FAILURE));
    }

    fn asynchronous_shell_failure_is_not_a_startup_failure() {
        let mut child = spawn_shell(
            b"printf R; IFS= read -r release || exit 6; [ \"$release\" = release ] || exit 6; exit 7",
            true,
            true,
        );
        let mut ready = [0];
        child
            .pipe
            .read_exact(&mut ready)
            .expect("failed to receive shell-ready handshake");
        assert_eq!(ready, *b"R");
        child
            .child
            .assert_running();
        child
            .pipe
            .write_all(b"release\n")
            .expect("failed to release waiting shell");
        child
            .pipe
            .shutdown(std::net::Shutdown::Write)
            .expect("failed to finish shell release");
        assert_eq!(
            exit_code(
                child
                    .child
                    .wait_exited()
            ),
            Some(7)
        );
    }

    fn owned_child_kills_and_reaps_on_unwind() {
        let mut spawned = spawn_shell(b"printf R; IFS= read -r release; [ \"$release\" = release ]", true, true);
        let mut ready = [0];
        spawned
            .pipe
            .read_exact(&mut ready)
            .expect("failed to receive unwind-control handshake");
        assert_eq!(ready, *b"R");
        spawned
            .child
            .assert_running();
        let pid = spawned
            .child
            .pid();

        eprintln!("[wp3 pipe] case=owned-child-unwind phase=expected-unwind");
        let unwind = std::panic::catch_unwind(move || {
            let _spawned = spawned;
            panic!("expected OwnedChild unwind-control panic");
        });
        eprintln!("[wp3 pipe] case=owned-child-unwind phase=unwind-caught");
        assert!(unwind.is_err(), "unwind control did not panic");

        let _fallback_child = OwnedChild::new(pid);
        let result = waitpid(Pid::from_raw(pid), Some(WaitPidFlag::WNOHANG)).map_err(io::Error::from);
        assert!(result.is_err(), "OwnedChild left child {pid} waitable: {result:?}");
        assert_eq!(
            result
                .unwrap_err()
                .raw_os_error(),
            Some(rustix::io::Errno::CHILD.raw_os_error()),
            "waitpid({pid}) did not report ECHILD"
        );
    }

    fn signal_dispositions_and_mask_are_preserved() {
        let ignore_action = SigAction::new(SigHandler::SigIgn, SaFlags::SA_RESTART, SigSet::empty());
        for signal in EXPECTED_RESET_SIGNALS {
            signal_action(signal, Some(&ignore_action)).expect("failed to install ignored disposition");
        }
        for signal in [Signal::SIGTTIN, Signal::SIGTTOU] {
            signal_action(signal, Some(&ignore_action)).expect("failed to install preserved disposition");
        }

        let mut parent_mask = SignalMaskGuard::block_all();
        let expected_mask = parent_mask.previous;
        let blocked_mask = SigSet::thread_get_mask().expect("failed to inspect blocked signal mask");
        assert_ne!(
            blocked_mask, expected_mask,
            "signal-mask fixture did not distinguish inherited and restored states"
        );

        let signal_state = ExecSignalState::prepare(parent_mask.previous());
        let mut child = fork_test_child(ForkChildAction::SignalState {
            signal_state: &signal_state,
            expected_mask: &expected_mask,
        });

        let default_action = SigAction::new(SigHandler::SigDfl, SaFlags::SA_RESTART, SigSet::empty());
        signal_action(Signal::SIGCHLD, Some(&default_action)).expect("failed to restore SIGCHLD disposition");
        child.wait_stopped();
        kill(Pid::from_raw(child.pid()), Signal::SIGCONT).expect("failed to continue signal-test child");
        let status = child.wait_exited();

        parent_mask.restore();
        assert_eq!(exit_code(status), Some(0), "signal state status {status:#x}");
    }

    // nix cannot query a disposition without replacing it. Keep the libc query
    // together with installation so the fixture never fabricates a handler pointer.
    fn signal_action(signal: Signal, action: Option<&SigAction>) -> io::Result<(nix::libc::sigaction, bool)> {
        let action = action
            .copied()
            .map(nix::libc::sigaction::from);
        let default = SigAction::new(SigHandler::SigDfl, SaFlags::empty(), SigSet::empty());
        let mut previous = nix::libc::sigaction::from(default);
        // SAFETY: initialized action storage stays live; callers only install
        // SigIgn/SigDfl, never a Rust handler. Querying with null changes nothing.
        // The fixed Linux signal range includes real-time signals absent from nix::Signal.
        unsafe {
            let result = nix::libc::sigaction(
                signal as i32,
                action
                    .as_ref()
                    .map_or(ptr::null(), ptr::from_ref),
                &mut previous,
            );
            if result != 0 {
                return Err(io::Error::last_os_error());
            }
            let mask_empty = (1..=64).all(|signum| nix::libc::sigismember(&previous.sa_mask, signum) == 0);
            Ok((previous, mask_empty))
        }
    }

    fn inspect_exec_signal_state(expected_mask: &SigSet) -> i32 {
        for (signal_index, signal) in EXPECTED_RESET_SIGNALS
            .into_iter()
            .enumerate()
        {
            let failure_base = 10 + signal_index as i32 * 5;
            let Ok((action, mask_empty)) = signal_action(signal, None) else {
                return failure_base;
            };
            if action.sa_sigaction != nix::libc::SIG_DFL {
                return failure_base + 1;
            }
            if action.sa_flags & SaFlags::SA_RESTART.bits() == 0 {
                return failure_base + 2;
            }
            if !mask_empty {
                return failure_base + 3;
            }
        }

        for (signal, failure) in [(Signal::SIGTTIN, 70), (Signal::SIGTTOU, 71)] {
            let Ok((action, _)) = signal_action(signal, None) else {
                return failure;
            };
            if action.sa_sigaction != nix::libc::SIG_IGN {
                return failure;
            }
        }

        let Ok(current_mask) = SigSet::thread_get_mask() else {
            return 80;
        };
        if current_mask != *expected_mask {
            return 80;
        }
        0
    }

    enum ForkChildAction<'a> {
        PipePane {
            spawn: &'a PipePaneSpawnData<'a>,
            fail_open: bool,
        },
        SignalState {
            signal_state: &'a ExecSignalState,
            expected_mask: &'a SigSet,
        },
    }

    // Both child paths share the same fork/exec safety and allocator contract.
    fn fork_test_child(action: ForkChildAction<'_>) -> OwnedChild {
        // SAFETY: parent-owned preparations remain live until the child exits.
        // The child only runs allocation-free, async-signal-safe probes/trampolines
        // and always execs or _exits, without returning to Rust or running Drop.
        let pid = unsafe {
            match fork() {
                Ok(ForkResult::Parent {
                    child,
                }) => Ok(child),
                Ok(ForkResult::Child) => {
                    FORBID_CHILD_ALLOCATIONS.store(true, Ordering::Relaxed);
                    match action {
                        ForkChildAction::PipePane {
                            spawn,
                            fail_open,
                        } => {
                            if fail_open {
                                // Force EMFILE at the real /dev/null open boundary, without fabricating an FD.
                                let limit = rustix::process::Rlimit {
                                    current: Some(0),
                                    maximum: Some(0),
                                };
                                if rustix::process::setrlimit(rustix::process::Resource::Nofile, limit).is_err()
                                {
                                    _exit(82);
                                }
                            }
                            pipe_pane_child_exec(spawn)
                        }
                        ForkChildAction::SignalState {
                            signal_state,
                            expected_mask,
                        } => {
                            signal_state.reset_dispositions();
                            signal_state.restore_mask();
                            let result = inspect_exec_signal_state(expected_mask);
                            if kill(Pid::from_raw(std::process::id() as i32), Signal::SIGSTOP).is_err() {
                                _exit(81);
                            }
                            _exit(result);
                        }
                    }
                }
                Err(error) => Err(error),
            }
        }
        .expect("test child fork failed");
        OwnedChild::new(pid.as_raw())
    }

    fn spawn_with_another_active_thread() {
        let worker = CompanionThread::start();

        let mut child = spawn_shell(b"printf threaded-parent-ok", false, true);
        let mut output = Vec::new();
        child
            .pipe
            .read_to_end(&mut output)
            .expect("failed to read threaded result");
        let status = child
            .child
            .wait_exited();
        worker.finish();

        assert_eq!(exit_code(status), Some(0));
        assert_eq!(output, b"threaded-parent-ok");
    }

    fn environment_entries(view: ChildEnvp<'_>) -> Vec<Vec<u8>> {
        // Check the actual OS table against its backing storage without dereferencing it.
        let pointers = view.pointers;
        let bytes = view.bytes;
        let mut entries = Vec::new();
        for (index, bytes) in bytes
            .split_inclusive(|byte| *byte == 0)
            .enumerate()
        {
            let entry = CStr::from_bytes_with_nul(bytes).expect("prepared environment entry contains NUL");
            assert_eq!(pointers[index], entry.as_ptr(), "environment pointer does not match its backing");
            entries.push(
                entry
                    .to_bytes()
                    .to_vec(),
            );
        }
        assert_eq!(pointers.len(), entries.len() + 1);
        assert!(pointers[entries.len()].is_null());
        entries
    }

    pub(crate) fn parent_environment_snapshot() -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
        std::env::vars_os().collect()
    }

    pub(crate) fn assert_parent_environment_unchanged(before: Vec<(std::ffi::OsString, std::ffi::OsString)>) {
        assert_eq!(std::env::vars_os().collect::<Vec<_>>(), before, "parent environment changed");
    }

    pub(crate) fn set_environment_entry(
        environment: &mut Environment,
        name: &[u8],
        value: Option<&[u8]>,
        hidden: bool,
    ) {
        match value {
            Some(value) => environment.set(name, value, hidden),
            None => environment.clear(name),
        }
    }

    fn job_preparation_contracts() {
        let parent_environment = parent_environment_snapshot();
        let mut environment = Environment::default();
        set_environment_entry(&mut environment, b"ZED", Some(b"last"), false);
        set_environment_entry(&mut environment, b"ALPHA", Some(b"raw-\xff"), false);
        set_environment_entry(&mut environment, b"EMPTY", Some(b""), false);
        set_environment_entry(&mut environment, b"PW", Some(b"prefix"), false);
        set_environment_entry(&mut environment, b"PWD", Some(b"old"), false);
        set_environment_entry(&mut environment, b"PWD-", Some(b"dash"), false);
        set_environment_entry(&mut environment, b"PWD0", Some(b"zero"), false);
        set_environment_entry(&mut environment, b"PX", Some(b"after"), false);
        set_environment_entry(&mut environment, b"RAW-\xfe", Some(b"non-utf8-name"), false);
        set_environment_entry(&mut environment, b"SHELL", Some(b"hidden"), true);
        set_environment_entry(&mut environment, b"HIDDEN", Some(b"secret"), true);
        set_environment_entry(&mut environment, b"", Some(b"empty-name"), false);
        set_environment_entry(&mut environment, b"BAD=NAME", Some(b"invalid"), false);
        set_environment_entry(&mut environment, b"NOVALUE", None, false);

        let prepared = PreparedEnvironment::prepare(&environment);
        assert_eq!(
            environment_entries(prepared.child_view()),
            [
                b"ALPHA=raw-\xff".to_vec(),
                b"EMPTY=".to_vec(),
                b"PW=prefix".to_vec(),
                b"PWD=old".to_vec(),
                b"PWD-=dash".to_vec(),
                b"PWD0=zero".to_vec(),
                b"PX=after".to_vec(),
                b"RAW-\xfe=non-utf8-name".to_vec(),
                b"ZED=last".to_vec(),
            ]
        );

        let pwd = CString::new(b"/raw/\xfe".as_slice()).unwrap();
        let pwd_variant = prepared.with_pwd(&pwd);
        assert_eq!(
            environment_entries(pwd_variant.child_view()),
            [
                b"ALPHA=raw-\xff".to_vec(),
                b"EMPTY=".to_vec(),
                b"PW=prefix".to_vec(),
                b"PWD=/raw/\xfe".to_vec(),
                b"PWD-=dash".to_vec(),
                b"PWD0=zero".to_vec(),
                b"PX=after".to_vec(),
                b"RAW-\xfe=non-utf8-name".to_vec(),
                b"ZED=last".to_vec(),
            ]
        );
        let late_shell = pwd_variant
            .child_view()
            .with_variable(b"SHELL", b"/bin/custom-shell");
        assert_eq!(
            environment_entries(late_shell.child_view()),
            [
                b"ALPHA=raw-\xff".to_vec(),
                b"EMPTY=".to_vec(),
                b"PW=prefix".to_vec(),
                b"PWD=/raw/\xfe".to_vec(),
                b"PWD-=dash".to_vec(),
                b"PWD0=zero".to_vec(),
                b"PX=after".to_vec(),
                b"RAW-\xfe=non-utf8-name".to_vec(),
                b"ZED=last".to_vec(),
                b"SHELL=/bin/custom-shell".to_vec(),
            ]
        );

        let mut visible_shell_environment = Environment::default();
        set_environment_entry(&mut visible_shell_environment, b"ALPHA", Some(b"first"), false);
        set_environment_entry(&mut visible_shell_environment, b"SHELL", Some(b"old"), false);
        set_environment_entry(&mut visible_shell_environment, b"ZED", Some(b"last"), false);
        let visible_shell = PreparedEnvironment::prepare(&visible_shell_environment);
        let visible_base = visible_shell.child_view();
        let visible_late = visible_base.with_variable(b"SHELL", b"/bin/new");
        assert_eq!(
            environment_entries(visible_late.child_view()),
            [b"ALPHA=first".to_vec(), b"SHELL=/bin/new".to_vec(), b"ZED=last".to_vec(),]
        );

        let raw0 = CString::new(b"raw-\xff".as_slice()).unwrap();
        let raw1 = CString::new(b"second".as_slice()).unwrap();
        let words = [raw0.as_c_str(), raw1.as_c_str()];
        let prepared_argv = PreparedArgv::from_words(&words);
        let child_argv = prepared_argv.child_view();
        let pointers = child_argv.entries();
        assert_eq!(pointers[0], raw0.as_ptr());
        assert_eq!(raw0.to_bytes(), b"raw-\xff");
        assert_eq!(pointers[1], raw1.as_ptr());
        assert_eq!(raw1.to_bytes(), b"second");
        assert!(pointers[2].is_null());

        let selected = prepared.with_pwd(c"/selected");
        assert!(
            environment_entries(selected.child_view())
                .iter()
                .any(|entry| entry == b"PWD=/selected")
        );
        let unselected = prepared.with_pwd(c"/unused");
        assert!(
            environment_entries(unselected.child_view())
                .iter()
                .any(|entry| entry == b"PWD=/unused")
        );

        assert_parent_environment_unchanged(parent_environment);
    }

    fn initialize_job_globals(core: &crate::app::core::CoreState) {
        *core
            .global_environment()
            .borrow_mut() = Environment::default();
        core.set_socket_path(
            b"/tmp/wp3-job-test"
                .as_slice()
                .into(),
        );
        assert!(!core.with_config_state(crate::config::cfg::ConfigState::is_finished));
    }

    type CapturedJobOutput = Rc<RefCell<Option<(Vec<u8>, i32)>>>;

    /// Observes completion through the callbacks used by real job consumers.
    fn job_output_capture() -> (JobCallbacks, CapturedJobOutput) {
        let captured = Rc::new(RefCell::new(None));
        let completed = Rc::clone(&captured);
        let callbacks = JobCallbacks::default().on_complete(move |job, io| {
            let status = io
                .jobs()
                .status(job)
                .expect("completed job status");
            let output = io
                .jobs_mut()
                .take_output(job)
                .expect("completed job output");
            *completed.borrow_mut() = Some((output, status));
        });
        (callbacks, captured)
    }

    async fn run_raw_job(
        driver: &mut RoleDriver,
        arguments: &[CString],
        environment: Option<&Environment>,
        cwd: Option<&CStr>,
    ) -> (Vec<u8>, i32) {
        let argv: Vec<bstr::BString> = arguments
            .iter()
            .map(|argument| bstr::BString::from(argument.to_bytes()))
            .collect();
        let parent_environment = parent_environment_snapshot();
        let (callbacks, captured) = job_output_capture();
        job_run(
            &mut driver.io_context(),
            JobSpec {
                environment,
                cwd: cwd.map(CStr::to_bytes),
                size: TEST_JOB_SIZE,
                ..JobSpec::new(JobCommand::Argv(&argv))
            },
            callbacks,
        )
        .expect("raw job startup failed");
        let result = completed_job_output(driver, captured).await;
        assert_parent_environment_unchanged(parent_environment);
        result
    }

    async fn run_command_job(
        driver: &mut RoleDriver,
        command: &CStr,
        flags: JobFlags,
        input: Option<&[u8]>,
    ) -> (Vec<u8>, i32) {
        let (callbacks, captured) = job_output_capture();
        let job = job_run(
            &mut driver.io_context(),
            JobSpec {
                flags,
                size: TEST_JOB_SIZE,
                ..JobSpec::new(JobCommand::Shell(command.to_bytes()))
            },
            callbacks,
        )
        .expect("command job startup failed");
        if let Some(input) = input {
            let mut io = driver.io_context();
            io.jobs_mut()
                .write(job, input)
                .expect("command job input was not accepted");
        }
        completed_job_output(driver, captured).await
    }

    async fn completed_job_output(driver: &mut RoleDriver, captured: CapturedJobOutput) -> (Vec<u8>, i32) {
        use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};

        let mut reaped = false;
        tokio::time::timeout(CHILD_DEADLINE, async {
            loop {
                if !reaped {
                    let status = match waitpid(None, Some(WaitPidFlag::WNOHANG)).expect("job child wait") {
                        WaitStatus::Exited(pid, code) => Some((pid, code << 8)),
                        WaitStatus::Signaled(pid, signal, _) => Some((pid, signal as i32)),
                        WaitStatus::StillAlive => None,
                        status => panic!("unexpected job child status: {status:?}"),
                    };
                    if let Some((pid, status)) = status {
                        job_check_died(&mut driver.io_context(), pid.as_raw(), status);
                        reaped = true;
                    }
                }
                dispatch_job_test_turn(driver);
                if let Some(output) = captured
                    .borrow_mut()
                    .take()
                {
                    return output;
                }
                driver
                    .wait_for_progress()
                    .await
                    .expect("job completion made no progress");
            }
        })
        .await
        .expect("job completion timed out")
    }

    fn dispatch_job_test_turn(driver: &mut RoleDriver) {
        driver
            .dispatch_signal_turn(|_, _| {})
            .expect("job test signal dispatch failed");
        driver
            .dispatch_io_turn()
            .expect("job test I/O dispatch failed");
        job_dispatch(driver);
    }

    fn make_executable(path: &std::path::Path, contents: &[u8], mode: u32) {
        std::fs::write(path, contents).unwrap();
        std::fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
    }

    fn job_raw_exec_contracts() {
        let core = test_core();
        initialize_job_globals(&core);
        let _allocator_trap = ForkAllocatorTrapGuard::enable();
        run_role(|| async move {
            let mut driver = RoleDriver::start(core).expect("failed to start job test driver");
            let arguments = [
                CString::new("sh").unwrap(),
                CString::new("-c").unwrap(),
                CString::new("printf '%s' \"$1\"").unwrap(),
                CString::new("sh").unwrap(),
                CString::new(b"raw-\xff".as_slice()).unwrap(),
            ];
            let (output, status) = run_raw_job(&mut driver, &arguments, None, None).await;
            assert_eq!(exit_code(status), Some(0));
            assert_eq!(output, b"raw-\xff");

            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("_ref/tmp")
                .join(format!("wp3-job-path-{}", std::process::id()));
            std::fs::create_dir(&root).unwrap();
            let bin = root.join("relative-bin");
            std::fs::create_dir(&bin).unwrap();
            make_executable(&root.join("empty-path-probe"), b"#!/bin/sh\nprintf empty-path", 0o755);
            make_executable(&bin.join("relative-probe"), b"#!/bin/sh\nprintf relative-path", 0o755);
            make_executable(&bin.join("enoexec-probe"), b"printf enoexec-fallback", 0o755);
            make_executable(&bin.join("denied-probe"), b"#!/bin/sh\nexit 0", 0o644);
            let cwd = CString::new(
                root.as_os_str()
                    .as_encoded_bytes(),
            )
            .unwrap();

            let mut empty_path = Environment::default();
            set_environment_entry(&mut empty_path, b"PATH", Some(b""), false);
            let args = [CString::new("empty-path-probe").unwrap()];
            let (output, status) = run_raw_job(&mut driver, &args, Some(&empty_path), Some(&cwd)).await;
            assert_eq!(exit_code(status), Some(0));
            assert_eq!(output, b"empty-path");

            let mut relative_path = Environment::default();
            set_environment_entry(&mut relative_path, b"PATH", Some(b"relative-bin"), false);
            for (program, expected, expected_status) in [
                ("relative-probe", b"relative-path".as_slice(), 0),
                ("enoexec-probe", b"enoexec-fallback".as_slice(), 0),
                ("denied-probe", b"".as_slice(), 1),
            ] {
                let args = [CString::new(program).unwrap()];
                let (output, status) = run_raw_job(&mut driver, &args, Some(&relative_path), Some(&cwd)).await;
                assert_eq!(exit_code(status), Some(expected_status), "program {program}");
                assert_eq!(output, expected, "program {program}");
            }
            std::fs::remove_dir_all(&root).unwrap();
            driver
                .shutdown()
                .await
                .expect("job test driver shutdown failed");
        })
        .expect("failed to create job test runtime");
    }

    fn job_socket_stderr_contract() {
        {
            let core = test_core();
            initialize_job_globals(&core);
            let _allocator_trap = ForkAllocatorTrapGuard::enable();
            run_role(|| async move {
                let mut driver = RoleDriver::start(core).expect("failed to start command job driver");
                let (output, status) = run_command_job(
                    &mut driver,
                    c"printf stdout; printf stderr >&2",
                    JobFlags::SHOWSTDERR,
                    None,
                )
                .await;
                assert_eq!(exit_code(status), Some(0));
                assert_eq!(output, b"stdoutstderr");
                let (output, status) =
                    run_command_job(&mut driver, c"printf stdout; printf hidden >&2", JobFlags::empty(), None)
                        .await;
                assert_eq!(exit_code(status), Some(0));
                assert_eq!(output, b"stdout");
                let (output, status) = run_command_job(
                    &mut driver,
                    c"IFS= read -r line; printf 'reply:%s' \"$line\"",
                    JobFlags::empty(),
                    Some(b"queued-input\n"),
                )
                .await;
                assert_eq!(exit_code(status), Some(0));
                assert_eq!(output, b"reply:queued-input");
                driver
                    .shutdown()
                    .await
                    .expect("command job driver shutdown failed");
            })
            .expect("failed to create command job runtime");
        }
    }

    fn job_pty_contract() {
        {
            let core = test_core();
            initialize_job_globals(&core);
            let _allocator_trap = ForkAllocatorTrapGuard::enable();
            run_role(|| async move {
                let mut driver = RoleDriver::start(core).expect("failed to start PTY job driver");
                let (callbacks, captured) = job_output_capture();
                job_run(
                    &mut driver.io_context(),
                    JobSpec {
                        flags: JobFlags::PTY,
                        size: TEST_JOB_SIZE,
                        ..JobSpec::new(JobCommand::Shell(b"printf pty-output"))
                    },
                    callbacks,
                )
                .expect("PTY job startup failed");
                let (output, status) = completed_job_output(&mut driver, captured).await;
                assert_eq!(exit_code(status), Some(0));
                assert!(
                    output
                        .windows(b"pty-output".len())
                        .any(|w| w == b"pty-output")
                );
                driver
                    .shutdown()
                    .await
                    .expect("PTY job driver shutdown failed");
            })
            .expect("failed to create PTY job runtime");
        }
    }

    fn exit_code(status: i32) -> Option<i32> {
        ((status & 0x7f) == 0).then_some((status >> 8) & 0xff)
    }

    const _: () = {
        assert!(nix::libc::SIG_DFL == 0);
        assert!(Signal::SIGUSR1 as i32 != Signal::SIGUSR2 as i32);
    };
}
