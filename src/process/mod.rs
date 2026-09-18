pub mod job;
pub(crate) mod pane;
pub mod proc;
#[cfg(test)]
mod tests;

use core::ffi::{c_char, c_int};
use std::ffi::CStr;

use crate::src::platform::libc_bindings::{
    __pid_t, __sigset_t, _PATH_BSHELL, _PATH_DEVNULL, _exit, chdir, close, closefrom, dup2,
    environ as libc_environ, execl, execvp, open, setpgid, sigaction, sigaction_handler,
    sigprocmask, sigset_t, O_RDWR, O_WRONLY, SA_RESTART, SIG_DFL, SIG_SETMASK, STDERR_FILENO,
    STDIN_FILENO, STDOUT_FILENO,
};
use crate::src::environment::{
    environ, visit_entries, EnvironmentEntryView, EnvironmentValue,
};
use crate::src::process::proc::{
    reset_signal_dispositions, PROC_SIGNAL_DEFAULTS_AFTER_BACKEND,
    PROC_SIGNAL_DEFAULTS_BEFORE_BACKEND,
};
use crate::src::app::tmux::shell_argv0_name;

#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Debug, Clone, Copy)]
pub(crate) struct PreparationError;

#[cfg(test)]
static PREPARATION_ALLOCATION_COUNT: AtomicUsize = AtomicUsize::new(0);
#[cfg(test)]
static PREPARATION_FAILURE_AT: AtomicUsize = AtomicUsize::new(usize::MAX);

#[cfg(test)]
pub(crate) fn fail_preparation_allocation_at(index: usize) {
    PREPARATION_ALLOCATION_COUNT.store(0, Ordering::SeqCst);
    PREPARATION_FAILURE_AT.store(index, Ordering::SeqCst);
}

#[cfg(test)]
pub(crate) fn clear_preparation_allocation_failure() {
    PREPARATION_FAILURE_AT.store(usize::MAX, Ordering::SeqCst);
    PREPARATION_ALLOCATION_COUNT.store(0, Ordering::SeqCst);
}

#[cfg(test)]
pub(crate) fn preparation_allocation_count() -> usize {
    PREPARATION_ALLOCATION_COUNT.load(Ordering::SeqCst)
}

fn try_reserve<T>(items: &mut Vec<T>, additional: usize) -> Result<(), PreparationError> {
    if additional == 0 {
        return Ok(());
    }
    #[cfg(test)]
    {
        let index = PREPARATION_ALLOCATION_COUNT.fetch_add(1, Ordering::SeqCst);
        if PREPARATION_FAILURE_AT.load(Ordering::SeqCst) == index {
            return Err(PreparationError);
        }
    }
    items
        .try_reserve_exact(additional)
        .map_err(|_| PreparationError)
}

#[derive(Clone, Copy)]
pub(crate) struct ExecSignalState {
    old_mask: sigset_t,
    default_action: sigaction,
}

impl ExecSignalState {
    pub(crate) fn prepare(old_mask: sigset_t) -> Self {
        Self {
            old_mask,
            default_action: sigaction {
                __sigaction_handler: sigaction_handler { sa_handler: SIG_DFL },
                sa_mask: __sigset_t { __val: [0; 16] },
                sa_flags: SA_RESTART,
                sa_restorer: None,
            },
        }
    }

    pub(crate) unsafe fn reset_dispositions(&self) {
        reset_signal_dispositions(PROC_SIGNAL_DEFAULTS_BEFORE_BACKEND, &self.default_action);
        reset_signal_dispositions(PROC_SIGNAL_DEFAULTS_AFTER_BACKEND, &self.default_action);
    }

    pub(crate) unsafe fn restore_mask(&self) {
        sigprocmask(
            SIG_SETMASK,
            &self.old_mask,
            ::core::ptr::null_mut::<sigset_t>(),
        );
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ChildCString {
    pointer: *const c_char,
    prep_failed: bool,
}

impl ChildCString {
    pub(crate) fn borrowed(pointer: *const c_char) -> Self {
        Self {
            pointer,
            prep_failed: false,
        }
    }

    pub(crate) fn failed(pointer: *const c_char) -> Self {
        Self {
            pointer,
            prep_failed: true,
        }
    }

    pub(crate) fn pointer(self) -> *const c_char {
        self.pointer
    }

    pub(crate) fn prep_failed(self) -> bool {
        self.prep_failed
    }
}

pub(crate) struct PreparedCString {
    bytes: Vec<u8>,
}

impl PreparedCString {
    pub(crate) unsafe fn copy(pointer: *const c_char) -> Result<Self, PreparationError> {
        let source = CStr::from_ptr(pointer).to_bytes_with_nul();
        let mut bytes = Vec::new();
        try_reserve(&mut bytes, source.len())?;
        bytes.extend_from_slice(source);
        Ok(Self { bytes })
    }

    pub(crate) fn child_view(&self) -> ChildCString {
        ChildCString::borrowed(self.bytes.as_ptr().cast())
    }
}

pub(crate) struct PreparedShellArgv0 {
    bytes: Vec<u8>,
}

impl PreparedShellArgv0 {
    pub(crate) unsafe fn prepare(
        shell: *const c_char,
        is_login: bool,
    ) -> Result<Self, PreparationError> {
        let name = CStr::from_ptr(shell_argv0_name(shell)).to_bytes();
        let length = name
            .len()
            .checked_add(usize::from(is_login))
            .and_then(|length| length.checked_add(1))
            .ok_or(PreparationError)?;
        let mut bytes = Vec::new();
        try_reserve(&mut bytes, length)?;
        if is_login {
            bytes.push(b'-');
        }
        bytes.extend_from_slice(name);
        bytes.push(0);
        Ok(Self { bytes })
    }

    pub(crate) fn child_view(&self) -> ChildCString {
        ChildCString::borrowed(self.bytes.as_ptr().cast())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ChildArgv {
    pointers: *const *mut c_char,
    prep_failed: bool,
}

impl ChildArgv {
    pub(crate) fn failed() -> Self {
        Self {
            pointers: ::core::ptr::null(),
            prep_failed: true,
        }
    }

    pub(crate) fn pointers(self) -> *const *mut c_char {
        self.pointers
    }

    pub(crate) fn prep_failed(self) -> bool {
        self.prep_failed
    }
}

pub(crate) struct PreparedArgv {
    pointers: Vec<*mut c_char>,
}

impl PreparedArgv {
    pub(crate) unsafe fn prepare(
        argc: c_int,
        argv: *mut *mut c_char,
    ) -> Result<Self, PreparationError> {
        let count = usize::try_from(argc).map_err(|_| PreparationError)?;
        let capacity = count.checked_add(1).ok_or(PreparationError)?;
        let mut pointers = Vec::new();
        try_reserve(&mut pointers, capacity)?;
        let mut index = 0;
        while index < count {
            pointers.push(*argv.add(index));
            index += 1;
        }
        pointers.push(::core::ptr::null_mut());
        Ok(Self { pointers })
    }

    pub(crate) fn child_view(&self) -> ChildArgv {
        ChildArgv {
            pointers: self.pointers.as_ptr(),
            prep_failed: false,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ChildEnvp {
    pointers: *mut *mut c_char,
    prep_failed: bool,
}

impl ChildEnvp {
    pub(crate) fn failed() -> Self {
        Self {
            pointers: ::core::ptr::null_mut(),
            prep_failed: true,
        }
    }

    #[cfg(test)]
    pub(crate) fn from_raw_for_test(pointers: *mut *mut c_char) -> Self {
        Self {
            pointers,
            prep_failed: false,
        }
    }

    pub(crate) fn pointers(self) -> *mut *mut c_char {
        self.pointers
    }

    pub(crate) fn prep_failed(self) -> bool {
        self.prep_failed
    }

    pub(crate) unsafe fn install(self) -> bool {
        if self.prep_failed {
            return false;
        }
        libc_environ = self.pointers;
        true
    }
}

#[derive(Clone, Copy)]
pub(crate) enum PwdMode {
    Preserve,
    Set(*const c_char),
}

pub(crate) struct PreparedEnvironment {
    bytes: Vec<u8>,
    pointers: Vec<*mut c_char>,
}

pub(crate) struct PreparedEnvironmentVariant {
    backing: Vec<u8>,
    pointers: Vec<*mut c_char>,
    view: ChildEnvp,
}

// Environment views can borrow PreparedEnvironment storage. PWD variants also
// own replacement backing, and late-SHELL variants borrow both the base storage
// and that earlier PWD backing. Every owner must remain alive through fork; the
// child only uses raw views and must exec or _exit without running Drop.

impl PreparedEnvironment {
    pub(crate) unsafe fn prepare(env: *mut environ) -> Result<Self, PreparationError> {
        let mut byte_count = 0usize;
        let mut entry_count = 0usize;
        let mut count_failed = false;
        visit_entries(env, |entry| {
            if count_failed {
                return;
            }
            if environment_entry_is_exported(entry) {
                let EnvironmentValue::Value(value) = entry.value() else {
                    return;
                };
                let name = CStr::from_ptr(entry.name()).to_bytes();
                let value = CStr::from_ptr(value).to_bytes();
                let Some(next_byte_count) = byte_count
                    .checked_add(name.len())
                    .and_then(|count| count.checked_add(1))
                    .and_then(|count| count.checked_add(value.len()))
                    .and_then(|count| count.checked_add(1))
                else {
                    count_failed = true;
                    return;
                };
                let Some(next_entry_count) = entry_count.checked_add(1) else {
                    count_failed = true;
                    return;
                };
                byte_count = next_byte_count;
                entry_count = next_entry_count;
            }
        });
        if count_failed {
            return Err(PreparationError);
        }

        let pointer_count = entry_count.checked_add(1).ok_or(PreparationError)?;
        let mut bytes = Vec::new();
        let mut pointers = Vec::new();
        try_reserve(&mut bytes, byte_count)?;
        try_reserve(&mut pointers, pointer_count)?;

        visit_entries(env, |entry| {
            if environment_entry_is_exported(entry) {
                let EnvironmentValue::Value(value) = entry.value() else {
                    return;
                };
                let offset = bytes.len();
                bytes.extend_from_slice(CStr::from_ptr(entry.name()).to_bytes());
                bytes.push(b'=');
                bytes.extend_from_slice(CStr::from_ptr(value).to_bytes());
                bytes.push(0);
                pointers.push(offset as *mut c_char);
            }
        });

        let base = bytes.as_mut_ptr();
        for pointer in &mut pointers {
            *pointer = base.add(*pointer as usize).cast();
        }
        pointers.push(::core::ptr::null_mut());
        Ok(Self { bytes, pointers })
    }

    pub(crate) fn child_view(&self) -> ChildEnvp {
        ChildEnvp {
            pointers: self.pointers.as_ptr().cast_mut(),
            prep_failed: false,
        }
    }

    pub(crate) unsafe fn variant(
        &self,
        pwd: PwdMode,
    ) -> Result<PreparedEnvironmentVariant, PreparationError> {
        match pwd {
            PwdMode::Preserve => Ok(PreparedEnvironmentVariant {
                backing: Vec::new(),
                pointers: Vec::new(),
                view: self.child_view(),
            }),
            PwdMode::Set(value) => prepare_environment_variant(
                self.child_view(),
                b"PWD",
                value,
                MissingVariablePosition::Sorted,
            ),
        }
    }
}

impl PreparedEnvironmentVariant {
    pub(crate) fn child_view(&self) -> ChildEnvp {
        self.view
    }

    pub(crate) unsafe fn job_default_shell_variant(
        &self,
        shell: *const c_char,
    ) -> Result<Self, PreparationError> {
        prepare_environment_variant(
            self.view,
            b"SHELL",
            shell,
            MissingVariablePosition::End,
        )
    }
}

#[derive(Clone, Copy)]
enum MissingVariablePosition {
    Sorted,
    End,
}

unsafe fn environment_entry_is_exported(entry: EnvironmentEntryView) -> bool {
    if entry.is_hidden() || matches!(entry.value(), EnvironmentValue::Cleared) {
        return false;
    }
    let name = CStr::from_ptr(entry.name()).to_bytes();
    !name.is_empty() && !name.contains(&b'=')
}

unsafe fn prepare_environment_variant(
    source: ChildEnvp,
    name: &[u8],
    value: *const c_char,
    missing_position: MissingVariablePosition,
) -> Result<PreparedEnvironmentVariant, PreparationError> {
    if source.prep_failed() {
        return Err(PreparationError);
    }
    let value = CStr::from_ptr(value).to_bytes();
    let backing_length = name
        .len()
        .checked_add(1)
        .and_then(|length| length.checked_add(value.len()))
        .and_then(|length| length.checked_add(1))
        .ok_or(PreparationError)?;
    let mut backing = Vec::new();
    try_reserve(&mut backing, backing_length)?;
    backing.extend_from_slice(name);
    backing.push(b'=');
    backing.extend_from_slice(value);
    backing.push(0);
    let replacement = backing.as_mut_ptr().cast::<c_char>();

    let source_count = environment_pointer_count(source.pointers());
    let existing = environment_name_index(source.pointers(), name);
    let result_count = source_count
        .checked_add(usize::from(existing.is_none()))
        .ok_or(PreparationError)?;
    let capacity = result_count.checked_add(1).ok_or(PreparationError)?;
    let mut pointers = Vec::new();
    try_reserve(&mut pointers, capacity)?;

    let mut inserted = false;
    let mut index = 0;
    while index < source_count {
        let pointer = *source.pointers().add(index);
        let pointer_name = environment_name(pointer);
        if existing == Some(index) {
            pointers.push(replacement);
            inserted = true;
        } else {
            if !inserted
                && matches!(missing_position, MissingVariablePosition::Sorted)
                && pointer_name > name
            {
                pointers.push(replacement);
                inserted = true;
            }
            pointers.push(pointer);
        }
        index += 1;
    }
    if !inserted {
        pointers.push(replacement);
    }
    pointers.push(::core::ptr::null_mut());
    let view = ChildEnvp {
        pointers: pointers.as_mut_ptr(),
        prep_failed: false,
    };
    Ok(PreparedEnvironmentVariant {
        backing,
        pointers,
        view,
    })
}

unsafe fn environment_pointer_count(mut pointers: *mut *mut c_char) -> usize {
    let mut count = 0;
    while !(*pointers).is_null() {
        count += 1;
        pointers = pointers.add(1);
    }
    count
}

unsafe fn environment_name_index(
    pointers: *mut *mut c_char,
    wanted: &[u8],
) -> Option<usize> {
    let count = environment_pointer_count(pointers);
    let mut index = 0;
    while index < count {
        if environment_name(*pointers.add(index)) == wanted {
            return Some(index);
        }
        index += 1;
    }
    None
}

unsafe fn environment_name<'a>(pointer: *const c_char) -> &'a [u8] {
    let bytes = CStr::from_ptr(pointer).to_bytes();
    let equals = bytes.iter().position(|byte| *byte == b'=').unwrap_or(bytes.len());
    &bytes[..equals]
}

#[derive(Clone, Copy)]
pub(crate) struct JobEnvironment {
    base: ChildEnvp,
    late_shell: ChildEnvp,
}

impl JobEnvironment {
    pub(crate) fn new(base: ChildEnvp, late_shell: ChildEnvp) -> Self {
        Self { base, late_shell }
    }

    pub(crate) fn failed() -> Self {
        Self {
            base: ChildEnvp::failed(),
            late_shell: ChildEnvp::failed(),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct JobEnvironmentCandidates {
    pub(crate) preserve: JobEnvironment,
    pub(crate) requested: JobEnvironment,
    pub(crate) home: JobEnvironment,
    pub(crate) root: JobEnvironment,
}

// Raw views in this data borrow parent-side preparation owners kept alive
// through fork. The child must terminate with exec or _exit, never via Drop.
pub(crate) struct JobSpawnData {
    command: *const c_char,
    shell: *const c_char,
    argv0: ChildCString,
    argv: ChildArgv,
    signal_state: ExecSignalState,
    parent_fd: c_int,
    child_fd: c_int,
    pty: bool,
    show_stderr: bool,
    cwd: *const c_char,
    home: ChildCString,
    environments: JobEnvironmentCandidates,
    use_late_shell: bool,
}

impl JobSpawnData {
    pub(crate) fn prepare(
        command: *const c_char,
        shell: *const c_char,
        argv0: ChildCString,
        argv: ChildArgv,
        signal_state: ExecSignalState,
        socket_fds: [c_int; 2],
        pty: bool,
        show_stderr: bool,
        cwd: *const c_char,
        home: ChildCString,
        environments: JobEnvironmentCandidates,
        use_late_shell: bool,
    ) -> Self {
        Self {
            command,
            shell,
            argv0,
            argv,
            signal_state,
            parent_fd: socket_fds[0],
            child_fd: socket_fds[1],
            pty,
            show_stderr,
            cwd,
            home,
            environments,
            use_late_shell,
        }
    }
}

#[inline(never)]
pub(crate) unsafe fn job_child_exec(spawn: &JobSpawnData) -> ! {
    spawn.signal_state.reset_dispositions();
    spawn.signal_state.restore_mask();

    let mut environment = spawn.environments.preserve;
    if !spawn.cwd.is_null() {
        if chdir(spawn.cwd) == 0 {
            environment = spawn.environments.requested;
        } else if !spawn.home.pointer().is_null() {
            if spawn.home.prep_failed() {
                _exit(1);
            }
            if chdir(spawn.home.pointer()) == 0 {
                environment = spawn.environments.home;
            } else if chdir(c"/".as_ptr()) == 0 {
                environment = spawn.environments.root;
            } else {
                _exit(1);
            }
        } else if chdir(c"/".as_ptr()) == 0 {
            environment = spawn.environments.root;
        } else {
            _exit(1);
        }
    }
    if !environment.base.install() {
        _exit(1);
    }

    if !spawn.pty {
        let mut do_close = true;
        if dup2(spawn.child_fd, STDIN_FILENO) == -1 {
            _exit(1);
        }
        do_close = do_close && spawn.child_fd != STDIN_FILENO;
        if dup2(spawn.child_fd, STDOUT_FILENO) == -1 {
            _exit(1);
        }
        do_close = do_close && spawn.child_fd != STDOUT_FILENO;
        if spawn.show_stderr {
            if dup2(spawn.child_fd, STDERR_FILENO) == -1 {
                _exit(1);
            }
            do_close = do_close && spawn.child_fd != STDERR_FILENO;
        } else {
            let null_fd = open(_PATH_DEVNULL.as_ptr(), O_RDWR);
            if null_fd == -1 || dup2(null_fd, STDERR_FILENO) == -1 {
                _exit(1);
            }
            if null_fd != STDERR_FILENO {
                close(null_fd);
            }
        }
        if do_close {
            close(spawn.child_fd);
        }
        close(spawn.parent_fd);
    }
    closefrom(STDERR_FILENO + 1);

    if !spawn.command.is_null() {
        if spawn.use_late_shell && !environment.late_shell.install() {
            _exit(1);
        }
        if spawn.argv0.prep_failed() {
            _exit(1);
        }
        execl(
            spawn.shell,
            spawn.argv0.pointer(),
            c"-c".as_ptr(),
            spawn.command,
            ::core::ptr::null_mut::<c_char>(),
        );
    } else {
        if spawn.argv.prep_failed() {
            _exit(1);
        }
        let argv = spawn.argv.pointers();
        execvp(*argv, argv);
    }
    _exit(1);
}

pub(crate) struct PipePaneSpawnData {
    command: *const c_char,
    signal_state: ExecSignalState,
    parent_pipe_fd: c_int,
    child_pipe_fd: c_int,
    pipe_to_stdin: bool,
    pipe_from_stdout: bool,
}

impl PipePaneSpawnData {
    pub(crate) fn prepare(
        command: *const c_char,
        old_mask: sigset_t,
        pipe_fds: [c_int; 2],
        pipe_to_stdin: bool,
        pipe_from_stdout: bool,
    ) -> Self {
        Self {
            command,
            signal_state: ExecSignalState::prepare(old_mask),
            parent_pipe_fd: pipe_fds[0],
            child_pipe_fd: pipe_fds[1],
            pipe_to_stdin,
            pipe_from_stdout,
        }
    }

    pub(crate) fn signal_state(&self) -> ExecSignalState {
        self.signal_state
    }
}

// The command points into the caller-owned C buffer copied by fork. The caller
// keeps that buffer valid through fork and frees only its parent-side copy.
#[inline(never)]
pub(crate) unsafe fn pipe_pane_child_exec(spawn: &PipePaneSpawnData) -> ! {
    spawn.signal_state.reset_dispositions();
    spawn.signal_state.restore_mask();
    close(spawn.parent_pipe_fd);

    if setpgid(0 as __pid_t, 0 as __pid_t) == -1 {
        _exit(1);
    }

    let null_fd = open(_PATH_DEVNULL.as_ptr(), O_WRONLY);
    if spawn.pipe_to_stdin {
        if dup2(spawn.child_pipe_fd, STDIN_FILENO) == -1 {
            _exit(1);
        }
    } else if dup2(null_fd, STDIN_FILENO) == -1 {
        _exit(1);
    }
    if spawn.pipe_from_stdout {
        if dup2(spawn.child_pipe_fd, STDOUT_FILENO) == -1 {
            _exit(1);
        }
        if spawn.child_pipe_fd != STDOUT_FILENO {
            close(spawn.child_pipe_fd);
        }
    } else if dup2(null_fd, STDOUT_FILENO) == -1 {
        _exit(1);
    }
    if dup2(null_fd, STDERR_FILENO) == -1 {
        _exit(1);
    }
    closefrom(STDERR_FILENO + 1);

    execl(
        _PATH_BSHELL.as_ptr(),
        c"sh".as_ptr(),
        c"-c".as_ptr(),
        spawn.command,
        ::core::ptr::null_mut::<c_char>(),
    );
    _exit(1);
}
