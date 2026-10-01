#![allow(unsafe_code)]

use std::collections::HashMap;
use std::ffi::CStr;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream as StdUnixStream;
use std::ptr;

use bitflags::bitflags;
use bstr::BString;
use nix::errno::Errno;
use nix::fcntl::{FcntlArg, OFlag, fcntl};
use nix::sys::signal::{Signal, kill, killpg};
use nix::unistd::{ForkResult, Pid};
use rustix::net::{AddressFamily, SocketFlags, SocketType};
use tokio::net::UnixStream;
use tokio::sync::{mpsc, watch};

use crate::app::driver::IoContext;
use crate::app::tmux::{checkshell, find_home_for_core, shell_argv0};
use crate::environment::Environment;
use crate::platform::libc_bindings::ioctl;
use crate::process::exec::{ChildExec, PreparedExec};
use crate::process::job_driver::{
    JobControl, JobDriverEvent, JobOutputSender, JobTerminalCause, JobTransport, job_output_channel,
};
use crate::process::{
    ChildArgv, ChildCString, ChildEnvp, ExecSignalState, JobEnvironment, JobEnvironmentCandidates, JobSpawnData,
    PreparedArgv, PreparedEnvironment, PreparedEnvironmentVariant, job_child_exec,
};
use crate::runtime::flow::ResourceFlowProducer;
use crate::runtime::identity::{JobId, ResourceId};
use crate::runtime::io::{
    IoTaskKind, ModelLink, PollableTaskResource, QuiesceIntent, TaskMetadata, TransportTaskResource,
    UnregisteredResource,
};

use crate::app::log::LogBytes;
use crate::command::cmd::{cmd_stringify_words, log_argv_bytes};
use crate::command::cmd_queue::QueueItemId;
use crate::config::cfg::ConfigState;
use crate::config::options::{OptionOwner, string as option_string};
use crate::geometry::Size;
use crate::mux::model::SessionKey;
use crate::platform::bytes::{build_c_string_or_fatal, c_string_bytes};
use crate::platform::compat::fdforkpty::{INT_MAX, fdforkpty};

use crate::platform::libc_bindings::winsize;
pub struct Job {
    id: JobId,
    state: JobState,
    flags: JobFlags,
    command: BString,
    pid: Option<Pid>,
    status: i32,
    callbacks: JobCallbacks,
    resource: ResourceId,
    source: crate::runtime::flow::ResourceEpoch,
    output: JobOutputSender,
    control: watch::Sender<JobControl>,
    input: Vec<u8>,
    terminal: Option<JobTerminalCause>,
    child_reaped: bool,
    release: Option<JobRelease>,
    pending_resize: Option<(u32, u32)>,
}

/// Holds the typed job context in callbacks until the job is finalized.
#[derive(Default)]
pub struct JobCallbacks {
    pub update: Option<Box<dyn for<'a> FnMut(JobId, &mut IoContext<'a>)>>,
    pub complete: Option<Box<dyn for<'a> FnOnce(JobId, &mut IoContext<'a>)>>,
    pub on_release: Option<Box<dyn FnOnce()>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        if self
            .release
            .is_none()
        {
            crate::log_debug!("free job {:p}: {}", self as *const Job, LogBytes(&self.command));
        }
        if let Some(on_release) = self
            .callbacks
            .on_release
            .take()
        {
            on_release();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum JobState {
    Running,
    Dead,
    Closed,
}
enum JobRelease {
    Close,
}

#[cfg(test)]
mod test_support {
    use super::{JobId, JobRegistry, Pid};

    impl JobRegistry {
        /// Finds the real child of a job fixture for bounded reaping in tests.
        pub(crate) fn process_id(&self, id: JobId) -> Option<Pid> {
            self.jobs
                .get(&id)
                .and_then(|job| job.pid)
        }
    }
}

enum JobEndpointLease {
    Stream(TransportTaskResource),
    Pollable(PollableTaskResource),
}

pub(crate) enum JobRequest {
    Close(JobId),
    Resize(JobId, u32, u32),
    Write(JobId, Vec<u8>),
}

#[derive(Default)]
pub(crate) struct JobRegistry {
    next_id: u64,
    jobs: HashMap<JobId, Box<Job>>,
    order: Vec<JobId>,
    closing: bool,
}

impl JobRegistry {
    fn next_id(&mut self) -> Option<JobId> {
        self.next_id += 1;
        JobId::new(self.next_id)
    }

    fn insert(&mut self, job: Box<Job>) -> JobId {
        let id = job.id;
        self.order
            .push(id);
        self.jobs
            .insert(id, job);
        id
    }

    fn get_mut(&mut self, id: JobId) -> Option<&mut Job> {
        self.jobs
            .get_mut(&id)
            .map(Box::as_mut)
    }

    fn id_by_source(&self, source: crate::runtime::flow::ResourceEpoch) -> Option<JobId> {
        self.jobs
            .iter()
            .find_map(|(id, job)| (job.source == source).then_some(*id))
    }

    fn id_by_pid(&self, pid: Pid) -> Option<JobId> {
        self.jobs
            .iter()
            .find_map(|(id, job)| (job.pid == Some(pid)).then_some(*id))
    }

    fn iter(&self) -> impl Iterator<Item = &Job> {
        self.order
            .iter()
            .filter_map(|id| {
                self.jobs
                    .get(id)
                    .map(Box::as_ref)
            })
    }

    /// Report the bytes jobs still hold. Descriptors, tasks and leases belong
    /// to the resource table; a job only owns the input it has not handed to
    /// its transport yet.
    #[cfg(soma_internal_resource_probe)]
    pub(crate) fn census(&self, census: &mut crate::runtime::census::ResourceCensus) {
        for job in self.iter() {
            census.add_payload(
                job.input
                    .len(),
                job.input
                    .capacity(),
            );
        }
        census.cover(crate::runtime::census::OwnerFamily::Job);
    }

    fn remove(&mut self, id: JobId) -> Option<Box<Job>> {
        let job = self
            .jobs
            .remove(&id)?;
        self.order
            .retain(|candidate| *candidate != id);
        Some(job)
    }

    fn ids(&self) -> Vec<JobId> {
        self.order
            .clone()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.jobs
            .is_empty()
    }

    /// Requests cancellation; registry removal performs the final `Drop`.
    pub(crate) fn close(&mut self, id: JobId) {
        let Some(job) = self.get_mut(id) else {
            return;
        };
        crate::log_debug!("free job {:p}: {}", job as *const Job, LogBytes(&job.command));
        if job
            .release
            .is_some()
        {
            return;
        }
        job.release = Some(JobRelease::Close);
        if let Some(pid) = job.pid {
            let _ = kill(pid, Signal::SIGTERM);
        }
        let _ = job
            .control
            .send(JobControl::Close);
    }

    pub(crate) fn resize(&mut self, id: JobId, width: u32, height: u32) {
        let Some(job) = self.get_mut(id) else {
            return;
        };
        if !job
            .flags
            .contains(JobFlags::PTY)
        {
            return;
        }
        crate::log_debug!("resize job {:p}: {width}x{height}", job as *const Job);
        job.pending_resize = Some((width, height));
    }

    pub(crate) fn status(&self, id: JobId) -> Option<i32> {
        self.jobs
            .get(&id)
            .map(|job| job.status)
    }

    pub(crate) fn take_output(&mut self, id: JobId) -> Option<Vec<u8>> {
        self.get_mut(id)
            .map(|job| std::mem::take(&mut job.input))
    }

    pub(crate) fn take_lines(&mut self, id: JobId) -> Option<Vec<Vec<u8>>> {
        let input = &mut self
            .get_mut(id)?
            .input;
        let mut lines = Vec::new();
        let mut consumed = 0;
        for (index, byte) in input
            .iter()
            .enumerate()
        {
            if *byte == b'\n' {
                let mut line = input[consumed..index].to_vec();
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                lines.push(line);
                consumed = index + 1;
            }
        }
        input.drain(..consumed);
        Some(lines)
    }

    pub(crate) fn write(&mut self, id: JobId, bytes: &[u8]) -> Result<(), mpsc::error::TrySendError<Vec<u8>>> {
        self.write_owned(id, bytes.to_vec())
    }

    fn write_owned(&mut self, id: JobId, bytes: Vec<u8>) -> Result<(), mpsc::error::TrySendError<Vec<u8>>> {
        let Some(job) = self.get_mut(id) else {
            return Err(mpsc::error::TrySendError::Closed(bytes));
        };
        if job
            .release
            .is_some()
        {
            return Err(mpsc::error::TrySendError::Closed(bytes));
        }
        job.output
            .try_send(bytes)
    }
}
use crate::platform::libc_bindings::{SIGTTIN, SIGTTOU, TIOCSWINSZ};
bitflags! {
    /// Launch and transport options shared by job callers.
    #[derive(Clone, Copy, Default)]
    pub(crate) struct JobFlags: i32 {
        const NOWAIT = 0x1;
        const KEEPWRITE = 0x2;
        const PTY = 0x4;
        const DEFAULTSHELL = 0x8;
        const SHOWSTDERR = 0x10;
    }
}

/// A shell command or literal argv; the two execution modes cannot be mixed.
pub(crate) enum JobCommand<'a> {
    Shell(&'a [u8]),
    Argv(&'a [BString]),
}

fn prepare_job_environment_variant<'a>(
    environment: Option<&'a PreparedEnvironment>,
    pwd: Option<&CStr>,
    shell: &[u8],
    use_late_shell: bool,
) -> Option<PreparedEnvironmentVariant<'a>> {
    let environment = environment?;
    let base = match pwd {
        Some(pwd) => environment
            .with_pwd(pwd)
            .ok()?,
        None => PreparedEnvironmentVariant::Borrowed(environment),
    };
    if !use_late_shell {
        return Some(base);
    }
    base.child_view()
        .with_variable(b"SHELL", shell)
        .ok()
}

fn job_environment_view<'borrow, 'storage>(
    environment: Option<&'borrow PreparedEnvironmentVariant<'storage>>,
) -> ChildEnvp<'borrow> {
    environment
        .map(PreparedEnvironmentVariant::child_view)
        .unwrap_or_else(ChildEnvp::failed)
}

fn job_exec_view<'a>(prepared: Option<&'a PreparedExec<'a>>) -> JobEnvironment<'a> {
    prepared
        .map(|prepared| JobEnvironment::new(ChildExec::borrowed(prepared)))
        .unwrap_or_else(JobEnvironment::failed)
}

/// Prepares a job from borrowed bytes and session defaults before entering the fork/exec boundary.
pub(crate) fn job_run(
    io: &mut IoContext<'_>,
    command: JobCommand<'_>,
    environment: Option<&Environment>,
    session: Option<SessionKey>,
    cwd: Option<&[u8]>,
    callbacks: JobCallbacks,
    flags: JobFlags,
    size: Size,
) -> Option<JobId> {
    if io
        .jobs
        .closing
    {
        return None;
    }
    let mut job_environment = Environment::for_session(
        io.core(),
        session,
        io.core()
            .with_config_state(ConfigState::is_finished),
    );
    if let Some(environment) = environment {
        job_environment.copy_from(environment);
    }
    let configured_shell = if !flags.contains(JobFlags::DEFAULTSHELL) {
        None
    } else {
        let owner = match session {
            Some(session) => OptionOwner::Session(session),
            None => OptionOwner::GlobalSession,
        };
        Some(option_string(io.core(), owner, b"default-shell"))
    };
    let home = if cwd.is_some() {
        find_home_for_core(io.core())
    } else {
        None
    };
    JobLaunch {
        command,
        cwd,
        home,
        environment: job_environment,
        configured_shell,
        flags,
        size,
    }
    .start(io, callbacks)
}

struct JobLaunch<'a> {
    command: JobCommand<'a>,
    cwd: Option<&'a [u8]>,
    home: Option<BString>,
    environment: Environment,
    configured_shell: Option<BString>,
    flags: JobFlags,
    size: Size,
}

impl JobLaunch<'_> {
    fn start(self, io: &mut IoContext<'_>, callbacks: JobCallbacks) -> Option<JobId> {
        let Self {
            command,
            cwd,
            home,
            environment,
            configured_shell,
            flags,
            size,
        } = self;
        let shell: &[u8] = match configured_shell.as_ref() {
            Some(shell) if checkshell(shell) => shell,
            _ => b"/bin/sh",
        };

        let shell_c = build_c_string_or_fatal(|value| value.bytes(shell));
        let argv0_c = build_c_string_or_fatal(|value| value.bytes(&shell_argv0(shell, false)));
        let command_c = match &command {
            JobCommand::Shell(command) => Some(build_c_string_or_fatal(|value| value.bytes(command))),
            JobCommand::Argv(_) => None,
        };
        let words_c: Vec<_> = match &command {
            JobCommand::Argv(words) => words
                .iter()
                .map(|word| build_c_string_or_fatal(|value| value.bytes(word)))
                .collect(),
            JobCommand::Shell(_) => Vec::new(),
        };
        let words: Vec<_> = words_c
            .iter()
            .map(|word| word.as_c_str())
            .collect();
        let cwd_c = cwd.map(|cwd| build_c_string_or_fatal(|value| value.bytes(cwd)));
        let cwd = cwd_c.as_deref();
        let prepared_argv = match command_c.as_deref() {
            None => PreparedArgv::from_words(&words).ok(),
            Some(command) => PreparedArgv::from_words(&[argv0_c.as_c_str(), c"-c", command]).ok(),
        };
        let argv_view = prepared_argv
            .as_ref()
            .map(PreparedArgv::child_view)
            .unwrap_or_else(ChildArgv::failed);

        let home_c = match home.as_ref() {
            Some(home) => Some(build_c_string_or_fatal(|value| value.bytes(home))),
            None => None,
        };
        let home_view = ChildCString::borrowed(home_c.as_deref());
        let cwd_view = ChildCString::borrowed(cwd);

        let prepared_environment = PreparedEnvironment::prepare(&environment).ok();
        let use_late_shell = command_c.is_some() && flags.contains(JobFlags::DEFAULTSHELL);
        let preserve_environment =
            prepare_job_environment_variant(prepared_environment.as_ref(), None, shell, use_late_shell);
        let requested_environment = if cwd.is_none() {
            None
        } else {
            prepare_job_environment_variant(prepared_environment.as_ref(), cwd, shell, use_late_shell)
        };
        let home_environment = if cwd.is_none() || home_c.is_none() {
            None
        } else {
            prepare_job_environment_variant(
                prepared_environment.as_ref(),
                home_c.as_deref(),
                shell,
                use_late_shell,
            )
        };
        let root_environment = if cwd.is_none() {
            None
        } else {
            prepare_job_environment_variant(prepared_environment.as_ref(), Some(c"/"), shell, use_late_shell)
        };
        let preserve_view = job_environment_view(preserve_environment.as_ref());
        let requested_view = job_environment_view(requested_environment.as_ref());
        let home_environment_view = job_environment_view(home_environment.as_ref());
        let root_view = job_environment_view(root_environment.as_ref());
        let shell_fallback = c"/bin/sh";
        let exec_program = if command_c.is_none() {
            argv_view.program
        } else {
            Some(shell_c.as_c_str())
        };
        let preserve_path =
            exec_program.and_then(|program| PreparedExec::prepare_path_for(program, preserve_view).ok());
        let requested_path =
            exec_program.and_then(|program| PreparedExec::prepare_path_for(program, requested_view).ok());
        let home_path =
            exec_program.and_then(|program| PreparedExec::prepare_path_for(program, home_environment_view).ok());
        let root_path = exec_program.and_then(|program| PreparedExec::prepare_path_for(program, root_view).ok());
        let preserve_exec = preserve_path
            .as_ref()
            .and_then(|path| PreparedExec::prepare(argv_view, preserve_view, path, shell_fallback).ok());
        let requested_exec = requested_path
            .as_ref()
            .and_then(|path| PreparedExec::prepare(argv_view, requested_view, path, shell_fallback).ok());
        let home_exec = home_path
            .as_ref()
            .and_then(|path| PreparedExec::prepare(argv_view, home_environment_view, path, shell_fallback).ok());
        let root_exec = root_path
            .as_ref()
            .and_then(|path| PreparedExec::prepare(argv_view, root_view, path, shell_fallback).ok());
        let environment_candidates = JobEnvironmentCandidates {
            preserve: job_exec_view(preserve_exec.as_ref()),
            requested: job_exec_view(requested_exec.as_ref()),
            home: job_exec_view(home_exec.as_ref()),
            root: job_exec_view(root_exec.as_ref()),
        };

        let signal_state = ExecSignalState::block_all();
        let mut tty = [0u8; 32];
        #[cfg(feature = "usdt-probes")]
        crate::runtime::trace::probes::spawn__start!(|| crate::runtime::trace::SPAWN_JOB);
        let sockets = if flags.contains(JobFlags::PTY) {
            None
        } else {
            match rustix::net::socketpair(AddressFamily::UNIX, SocketType::STREAM, SocketFlags::empty(), None) {
                Ok(pair) => Some(pair),
                Err(error) => {
                    #[cfg(feature = "usdt-probes")]
                    crate::runtime::trace::probes::spawn__parent!(|| (
                        crate::runtime::trace::SPAWN_JOB,
                        -1,
                        error.raw_os_error(),
                    ));
                    let _ = error;
                    signal_state.restore_mask();
                    return None;
                }
            }
        };
        // SAFETY: argv, envp, cwd and signal actions are frozen before fork. The
        // child branches immediately enter job_child_exec, which only performs
        // async-signal-safe calls and execs or _exits without allocation, locks or
        // Drop. The parent alone takes ownership of the returned PTY master; the
        // socket owners stay live through fork and each unused end closes once.
        let spawned = unsafe {
            if let Some((parent, child)) = sockets {
                let spawn_data = JobSpawnData::prepare(
                    signal_state,
                    [parent.as_raw_fd(), child.as_raw_fd()],
                    false,
                    flags.contains(JobFlags::SHOWSTDERR),
                    cwd_view,
                    home_view,
                    environment_candidates,
                );
                match nix::unistd::fork() {
                    Err(error) => Err(error),
                    Ok(ForkResult::Child) => job_child_exec(&spawn_data),
                    Ok(ForkResult::Parent {
                        child: pid,
                    }) => {
                        drop(child);
                        Ok((pid, parent))
                    }
                }
            } else {
                let mut ws = winsize {
                    ws_col: size.width as u16,
                    ws_row: size.height as u16,
                    ws_xpixel: 0,
                    ws_ypixel: 0,
                };
                let spawn_data = JobSpawnData::prepare(
                    signal_state,
                    [-1, -1],
                    true,
                    flags.contains(JobFlags::SHOWSTDERR),
                    cwd_view,
                    home_view,
                    environment_candidates,
                );
                let mut master = -1;
                let pid = fdforkpty(
                    INT_MAX,
                    &raw mut master,
                    tty.as_mut_ptr()
                        .cast(),
                    ptr::null_mut(),
                    &raw mut ws,
                );
                match pid {
                    -1 => Err(Errno::last()),
                    0 => job_child_exec(&spawn_data),
                    pid => Ok((Pid::from_raw(pid), OwnedFd::from_raw_fd(master))),
                }
            }
        };
        #[cfg(feature = "usdt-probes")]
        if let Err(error) = &spawned {
            crate::runtime::trace::probes::spawn__parent!(|| (
                crate::runtime::trace::SPAWN_JOB,
                -1,
                *error as i32,
            ));
        }
        let cwd_log = match cwd {
            None => LogBytes(b""),
            Some(cwd) => LogBytes(cwd.to_bytes()),
        };
        match &command {
            JobCommand::Argv(words) => {
                log_argv_bytes(
                    words
                        .iter()
                        .map(|word| c_string_bytes(word)),
                    c"job_run:",
                );
                crate::log_debug!("job_run: cwd={cwd_log}, shell={}", LogBytes(shell));
            }
            JobCommand::Shell(command) => crate::log_debug!(
                "job_run: cmd={}, cwd={}, shell={}",
                LogBytes(c_string_bytes(command)),
                cwd_log,
                LogBytes(shell),
            ),
        }
        let (process_id, descriptor) = match spawned {
            Ok(spawned) => spawned,
            Err(_) => {
                signal_state.restore_mask();
                return None;
            }
        };
        #[cfg(feature = "usdt-probes")]
        crate::runtime::trace::probes::spawn__parent!(|| (
            crate::runtime::trace::SPAWN_JOB,
            process_id.as_raw(),
            0,
        ));
        signal_state.restore_mask();
        let command_text = match command {
            JobCommand::Shell(command) => BString::from(c_string_bytes(command)),
            JobCommand::Argv(words) => cmd_stringify_words(
                words
                    .iter()
                    .map(|word| c_string_bytes(word)),
            ),
        };
        let Some(id) = io
            .jobs
            .next_id()
        else {
            let _ = kill(process_id, Signal::SIGTERM);
            return None;
        };
        let (resource, source, transport, task_kind) = if flags.contains(JobFlags::PTY) {
            // Upstream job_run: the PTY master must be nonblocking before
            // it is polled, same as the socketpair path below.
            if let Ok(mode) = fcntl(&descriptor, FcntlArg::F_GETFL) {
                let mode = OFlag::from_bits_retain(mode) | OFlag::O_NONBLOCK;
                let _ = fcntl(&descriptor, FcntlArg::F_SETFL(mode));
            }
            let resource = match io
                .resources_mut()
                .try_register(UnregisteredResource::fd(descriptor), ModelLink::Job(id))
            {
                Ok(resource) => resource,
                Err(error) => {
                    drop(error.into_resource());
                    let _ = kill(process_id, Signal::SIGTERM);
                    return None;
                }
            };
            let source = io
                .resources()
                .source(resource)
                .expect("new job PTY has no epoch");
            let lease = io
                .resources()
                .try_lease_pollable(resource)
                .expect("new job PTY could not be leased");
            (resource, source, JobEndpointLease::Pollable(lease), IoTaskKind::Pollable)
        } else {
            let stream = StdUnixStream::from(descriptor);
            if stream
                .set_nonblocking(true)
                .is_err()
            {
                let _ = kill(process_id, Signal::SIGTERM);
                return None;
            }
            let stream = match UnixStream::from_std(stream) {
                Ok(stream) => stream,
                Err(_) => {
                    let _ = kill(process_id, Signal::SIGTERM);
                    return None;
                }
            };
            let resource = match io
                .resources_mut()
                .try_register(UnregisteredResource::stream(stream), ModelLink::Job(id))
            {
                Ok(resource) => resource,
                Err(error) => {
                    drop(error.into_resource());
                    let _ = kill(process_id, Signal::SIGTERM);
                    return None;
                }
            };
            let source = io
                .resources()
                .source(resource)
                .expect("new job stream has no epoch");
            let lease = io
                .resources()
                .try_lease_transport(resource)
                .expect("new job stream could not be leased");
            (resource, source, JobEndpointLease::Stream(lease), IoTaskKind::Transport)
        };
        let (output, output_receiver) = job_output_channel();
        let (control, control_receiver) = watch::channel(JobControl::Running);
        let producer = ResourceFlowProducer::new(source, io.data_entry());
        let transport = match transport {
            JobEndpointLease::Stream(lease) => JobTransport::stream(
                source,
                lease,
                output_receiver,
                io.job_events(),
                control_receiver,
                flags.contains(JobFlags::KEEPWRITE),
                producer,
            ),
            JobEndpointLease::Pollable(lease) => JobTransport::pollable(
                source,
                lease,
                output_receiver,
                io.job_events(),
                control_receiver,
                flags.contains(JobFlags::KEEPWRITE),
                producer,
            ),
        };
        if io
            .try_spawn_io_task(TaskMetadata::new(source, task_kind), transport.run())
            .is_err()
        {
            let _ = io
                .resources_mut()
                .begin_quiesce(resource, QuiesceIntent::Close);
            let _ = io
                .resources_mut()
                .finish_quiesce(resource);
            let _ = kill(process_id, Signal::SIGTERM);
            return None;
        }
        let native_job = Box::new(Job {
            id,
            state: JobState::Running,
            flags,
            command: command_text,
            pid: Some(process_id),
            status: 0,
            callbacks,
            resource,
            source,
            output,
            control,
            input: Vec::new(),
            terminal: None,
            child_reaped: false,
            release: None,
            pending_resize: None,
        });
        let job_pointer = &*native_job as *const Job;
        crate::log_debug!("run job {job_pointer:p}: {}, pid {process_id}", LogBytes(&native_job.command));
        io.jobs
            .insert(native_job);
        Some(id)
    }
}
pub fn job_check_died(io: &mut IoContext<'_>, pid: i32, status: i32) {
    let pid = Pid::from_raw(pid);
    let Some(id) = io
        .jobs
        .id_by_pid(pid)
    else {
        return;
    };
    let Some(job) = io
        .jobs
        .get_mut(id)
    else {
        return;
    };
    if status & 0xff == 0x7f {
        if (status & 0xff00) >> 8 == SIGTTIN || (status & 0xff00) >> 8 == SIGTTOU {
            return;
        }
        let _ = killpg(pid, Signal::SIGCONT);
        return;
    }
    crate::log_debug!("job died {:p}: {}, pid {pid}", job, LogBytes(&job.command));
    job.status = status;
    job.child_reaped = true;
    job.pid = None;
    if job
        .terminal
        .is_some()
    {
        job.state = JobState::Closed;
    } else {
        job.state = JobState::Dead;
    }
}

pub fn job_kill_all(io: &mut IoContext<'_>) {
    io.jobs
        .closing = true;
    let ids = io
        .jobs
        .ids();
    for id in ids {
        io.jobs
            .close(id);
    }
}

pub fn job_still_running(io: &IoContext<'_>) -> i32 {
    i32::from(
        io.jobs
            .iter()
            .any(|job| {
                !job.flags
                    .contains(JobFlags::NOWAIT)
                    && job.state == JobState::Running
            }),
    )
}

pub fn job_print_summary(io: &IoContext<'_>, item: QueueItemId, mut blank: i32) {
    for (number, job) in io
        .jobs
        .iter()
        .enumerate()
    {
        if blank != 0 {
            io.core()
                .command_queues()
                .item(item)
                .print_data(b"");
            blank = 0;
        }
        let descriptor = io
            .resources()
            .descriptor(job.resource)
            .map_or(-1, |fd| fd.as_raw_fd());
        let pid = job
            .pid
            .map_or(-1, Pid::as_raw);
        let status = job.status;
        io.core()
            .command_queues()
            .item(item)
            .print_fmt(|message| {
                write!(message, "Job {number}: ");
                message.bytes(
                    job.command
                        .as_slice(),
                );
                write!(message, " [fd={descriptor}, pid={pid}, status={status}]");
            });
    }
}

pub(crate) fn job_dispatch(driver: &mut crate::app::driver::RoleDriver) {
    driver.dispatch_job_turn(dispatch_job_event);
    let ids = driver
        .io_context()
        .jobs
        .ids();
    for id in ids {
        drive_job(&mut driver.io_context(), id);
    }
}

pub(crate) fn job_request_dispatch(driver: &mut crate::app::driver::RoleDriver, remaining: &mut usize) {
    while let Some(request) = driver.pop_job_request(remaining) {
        let io = driver.io_context();
        match request {
            JobRequest::Close(id) => io
                .jobs
                .close(id),
            JobRequest::Resize(id, width, height) => io
                .jobs
                .resize(id, width, height),
            JobRequest::Write(id, bytes) => {
                let _ = io
                    .jobs
                    .write_owned(id, bytes);
            }
        }
    }
}

fn dispatch_job_event(io: &mut IoContext<'_>, event: JobDriverEvent) {
    let source = match &event {
        JobDriverEvent::Output {
            source,
            ..
        }
        | JobDriverEvent::WriteProgress {
            source,
            ..
        }
        | JobDriverEvent::Terminal {
            source,
            ..
        } => *source,
    };
    let Some(id) = io
        .jobs
        .id_by_source(source)
    else {
        return;
    };
    let update = {
        let job = io
            .jobs
            .get_mut(id)
            .expect("indexed job disappeared before event dispatch");
        if matches!(job.release, Some(JobRelease::Close)) {
            if let JobDriverEvent::Terminal {
                cause,
                ..
            } = event
            {
                job.terminal = Some(cause);
            }
            return;
        }
        let update = match event {
            JobDriverEvent::Output {
                bytes,
                ..
            } => {
                job.input
                    .extend_from_slice(&bytes);
                job.callbacks
                    .update
                    .take()
            }
            JobDriverEvent::WriteProgress {
                ..
            } => None,
            JobDriverEvent::Terminal {
                cause,
                ..
            } => {
                job.terminal = Some(cause);
                job.state = JobState::Closed;
                None
            }
        };
        update
    };
    // The callback is taken out while it runs because it borrows `io` and may free the
    // job; it goes back only if the job still exists.
    if let Some(mut update) = update {
        update(id, io);
        if let Some(job) = io
            .jobs
            .get_mut(id)
        {
            job.callbacks
                .update = Some(update);
        }
    }
}

fn drive_job(io: &mut IoContext<'_>, id: JobId) {
    let Some(job) = io
        .jobs
        .get_mut(id)
    else {
        return;
    };
    let pending_resize = job
        .pending_resize
        .take();
    let resize_resource = job.resource;
    if let Some((width, height)) = pending_resize {
        let mut ws = winsize {
            ws_row: height as u16,
            ws_col: width as u16,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        if let Ok(fd) = io
            .resources()
            .descriptor(resize_resource)
            // SAFETY: `fd` remains borrowed from the resource table and `ws`
            // is a live winsize value for this TIOCSWINSZ call.
            && unsafe { ioctl(fd.as_raw_fd(), TIOCSWINSZ as ::core::ffi::c_ulong, &raw mut ws) } == -1
        {
            crate::fatal!(nix::errno::Errno::last(), "ioctl failed");
        }
    }
    let (source, resource, release, ready) = {
        let Some(job) = io
            .jobs
            .get_mut(id)
        else {
            return;
        };
        (
            job.source,
            job.resource,
            job.release
                .is_some(),
            job.terminal
                .is_some()
                && job.child_reaped,
        )
    };
    if io
        .resources()
        .has_task(source)
    {
        return;
    }
    if release {
        if matches!(
            io.resources()
                .lifecycle(resource),
            Ok(crate::runtime::io::ResourceLifecycle::Active)
        ) {
            let _ = io
                .resources_mut()
                .begin_quiesce(resource, QuiesceIntent::Close);
        }
        if io
            .resources_mut()
            .finish_quiesce(resource)
            .is_ok()
        {
            finalize_job(io, id);
        }
        return;
    }
    if !ready {
        return;
    }
    let complete = match io
        .jobs
        .get_mut(id)
    {
        Some(job) => job
            .callbacks
            .complete
            .take(),
        None => None,
    };
    if let Some(complete) = complete {
        complete(id, io);
        if io
            .jobs
            .get_mut(id)
            .is_none()
        {
            return;
        }
    }
    let _ = io
        .resources_mut()
        .begin_quiesce(resource, QuiesceIntent::Close);
    if io
        .resources_mut()
        .finish_quiesce(resource)
        .is_ok()
    {
        finalize_job(io, id);
    }
}

fn finalize_job(io: &mut IoContext<'_>, id: JobId) {
    drop(
        io.jobs
            .remove(id),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::core::test_core;
    use crate::app::driver::{RoleDriver, run_role};
    use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    mod launch {
        use super::*;

        /// Parent-prepared inputs for a socket job, without a legacy pointer boundary.
        #[derive(Default)]
        struct Inputs<'a> {
            command: Option<&'a [u8]>,
            words: &'a [&'a [u8]],
            cwd: Option<&'a [u8]>,
            home: Option<BString>,
            shell: Option<BString>,
            environment: Environment,
            flags: JobFlags,
        }

        /// Runs the real transport and child, recording callbacks after all output is drained.
        fn outputs<'a>(inputs: impl IntoIterator<Item = Inputs<'a>>) -> Vec<(Vec<u8>, i32, Vec<&'static str>)> {
            run_role(|| async move {
                let mut driver = RoleDriver::start(test_core()).expect("job driver startup");
                let mut results = Vec::new();
                for inputs in inputs {
                    let words: Vec<_> = inputs
                        .words
                        .iter()
                        .map(|bytes| BString::from(*bytes))
                        .collect();
                    let command = match inputs.command {
                        Some(command) => JobCommand::Shell(command),
                        None => JobCommand::Argv(&words),
                    };
                    let observed = Rc::new(RefCell::new((Vec::new(), 0, Vec::new())));
                    let updated = Rc::clone(&observed);
                    let completed = Rc::clone(&observed);
                    let released = Rc::clone(&observed);
                    let job = JobLaunch {
                        command,
                        cwd: inputs.cwd,
                        home: inputs.home,
                        environment: inputs.environment,
                        configured_shell: inputs.shell,
                        flags: inputs.flags,
                        size: Size {
                            width: 80,
                            height: 24,
                        },
                    }
                    .start(
                        &mut driver.io_context(),
                        JobCallbacks {
                            update: Some(Box::new(move |job, io| {
                                let bytes = io
                                    .jobs
                                    .take_output(job)
                                    .expect("updating job exists");
                                let mut observed = updated.borrow_mut();
                                observed
                                    .0
                                    .extend_from_slice(&bytes);
                                observed
                                    .2
                                    .push("update");
                            })),
                            complete: Some(Box::new(move |job, io| {
                                let bytes = io
                                    .jobs
                                    .take_output(job)
                                    .expect("completing job exists");
                                let mut observed = completed.borrow_mut();
                                observed
                                    .0
                                    .extend_from_slice(&bytes);
                                observed.1 = io
                                    .jobs
                                    .status(job)
                                    .expect("completion status");
                                observed
                                    .2
                                    .push("complete");
                            })),
                            on_release: Some(Box::new(move || {
                                released
                                    .borrow_mut()
                                    .2
                                    .push("release")
                            })),
                        },
                    )
                    .expect("job startup");
                    let io = driver.io_context();
                    let pid = io
                        .jobs
                        .jobs
                        .get(&job)
                        .and_then(|job| job.pid)
                        .expect("child pid");
                    let mut reaped = false;
                    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
                    loop {
                        driver
                            .dispatch_signal_turn(|_, _| {})
                            .expect("signal dispatch");
                        if !reaped {
                            let status = match waitpid(pid, Some(WaitPidFlag::WNOHANG)).expect("child wait") {
                                WaitStatus::Exited(_, code) => Some(code << 8),
                                WaitStatus::Signaled(_, signal, _) => Some(signal as i32),
                                _ => None,
                            };
                            if let Some(status) = status {
                                job_check_died(&mut driver.io_context(), pid.as_raw(), status);
                                reaped = true;
                            }
                        }
                        driver
                            .dispatch_io_turn()
                            .expect("I/O dispatch");
                        job_dispatch(&mut driver);
                        if observed
                            .borrow()
                            .2
                            .last()
                            == Some(&"release")
                        {
                            break;
                        }
                        tokio::time::timeout_at(deadline, driver.wait_for_progress())
                            .await
                            .expect("job deadline")
                            .expect("job progress");
                    }
                    results.push(
                        Rc::try_unwrap(observed)
                            .expect("callbacks released")
                            .into_inner(),
                    );
                }
                driver
                    .shutdown()
                    .await
                    .expect("job shutdown");
                results
            })
            .expect("job runtime")
        }

        /// Given raw argv bytes, when exec runs, then arguments are literal and preserve non-UTF-8 bytes.
        #[test]
        fn argv_preserves_literal_bytes() {
            // Given
            let inputs = Inputs {
                words: &[b"/bin/sh", b"-c", b"printf '%s' \"$1\"", b"sh", b"literal-'$\xff"],
                ..Inputs::default()
            };
            // When
            let (bytes, status, _) = outputs([inputs]).remove(0);
            // Then
            assert_eq!(bytes, b"literal-'$\xff");
            assert_eq!(status, 0);
        }

        /// Given a shell command and environment, when it exits, then output precedes completion and release.
        #[test]
        fn output_and_exit_precede_release() {
            // Given
            let mut environment = Environment::default();
            environment.set(b"JOB_VALUE", b"value-\xff", false);
            let inputs = Inputs {
                command: Some(b"printf '%s' \"$JOB_VALUE\"; printf stderr >&2; exit 7"),
                environment,
                flags: JobFlags::SHOWSTDERR,
                ..Inputs::default()
            };
            // When
            let (bytes, status, events) = outputs([inputs]).remove(0);
            // Then
            assert_eq!(bytes, b"value-\xffstderr");
            assert_eq!(status, 7 << 8);
            assert_eq!(&events[events.len() - 2..], ["complete", "release"]);
            assert!(
                events[..events.len() - 2]
                    .iter()
                    .all(|event| *event == "update"),
                "{events:?}"
            );
        }

        /// Given requested, missing and absent cwd, when launched, then PWD follows the selected directory only.
        #[test]
        fn cwd_selection_updates_pwd_only_when_requested() {
            // Given
            let cases = [
                (Some(b"/".as_slice()), None, b"/\n".as_slice()),
                (
                    Some(b"/definitely-missing-job-run-cwd".as_slice()),
                    Some(BString::from("/")),
                    b"/\n".as_slice(),
                ),
                (Some(b"/definitely-missing-job-run-cwd".as_slice()), None, b"/\n".as_slice()),
                (None, None, b"inherited\n".as_slice()),
            ];
            let inputs = cases
                .iter()
                .map(|(cwd, home, _)| {
                    let mut environment = Environment::default();
                    environment.set(b"PWD", b"inherited", false);
                    Inputs {
                        // A shell may rewrite PWD on startup; inspect the inherited environment directly.
                        words: &[b"/usr/bin/printenv", b"PWD"],
                        cwd: *cwd,
                        home: home.clone(),
                        environment,
                        ..Inputs::default()
                    }
                });
            // When
            let results = outputs(inputs);
            // Then
            for ((cwd, _, expected), (bytes, status, _)) in cases
                .into_iter()
                .zip(results)
            {
                assert_eq!(bytes, expected, "cwd={cwd:?}");
                assert_eq!(status, 0, "cwd={cwd:?}");
            }
        }

        /// Given a configured shell, when default-shell is used, then invalid shells fall back to /bin/sh.
        #[test]
        fn configured_shell_is_exported_after_validation() {
            // Given
            let shells = [b"/bin/sh".as_slice(), b"/definitely-missing-job-run-shell"];
            let inputs = shells
                .iter()
                .map(|shell| Inputs {
                    command: Some(b"printf '%s' \"$SHELL\""),
                    shell: Some(BString::from(*shell)),
                    flags: JobFlags::DEFAULTSHELL,
                    ..Inputs::default()
                });
            // When
            let results = outputs(inputs);
            // Then
            for (shell, (bytes, status, _)) in shells
                .into_iter()
                .zip(results)
            {
                assert_eq!(bytes, b"/bin/sh", "shell={shell:?}");
                assert_eq!(status, 0, "shell={shell:?}");
            }
        }
    }
}
