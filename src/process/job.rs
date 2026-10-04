#![allow(unsafe_code)]

use std::collections::HashMap;
use std::ffi::CStr;
use std::io;
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::net::UnixStream as StdUnixStream;

use bitflags::bitflags;
use bstr::BString;
use nix::sys::signal::{Signal, kill, killpg};
use nix::unistd::{ForkResult, Pid};
use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
use rustix::net::{AddressFamily, SocketFlags, SocketType};
use rustix::termios::Winsize;
use tokio::net::UnixStream;
use tokio::sync::{mpsc, watch};

use crate::app::driver::IoContext;
use crate::app::tmux::{checkshell, shell_argv0};
use crate::environment::Environment;
use crate::error::ProcessError;
use crate::platform::osdep_linux::set_terminal_size;
use crate::platform::pty::open_pty;
use crate::process::exec::{ChildExec, PreparedExec};
use crate::process::job_driver::{
    JobControl, JobDriverEvent, JobOutputSender, JobTerminalCause, JobTransport, job_output_channel,
};
use crate::process::{
    _exit, ChildCString, ExecSignalState, JobEnvironment, JobEnvironmentCandidates, JobSpawnData, PreparedArgv,
    PreparedEnvironment, PreparedEnvironmentVariant, job_child_exec,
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
use crate::platform::bytes::{build_c_string, c_string_bytes};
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
pub(crate) struct JobCallbacks {
    update: Option<JobUpdate>,
    complete: Option<JobComplete>,
    on_release: Option<Box<dyn FnOnce()>>,
}

type JobUpdate = Box<dyn for<'a> FnMut(JobId, &mut IoContext<'a>)>;
type JobComplete = Box<dyn for<'a> FnOnce(JobId, &mut IoContext<'a>)>;

impl JobCallbacks {
    pub(crate) fn on_update(mut self, update: impl for<'a> FnMut(JobId, &mut IoContext<'a>) + 'static) -> Self {
        self.update = Some(Box::new(update));
        self
    }

    pub(crate) fn on_complete(
        mut self,
        complete: impl for<'a> FnOnce(JobId, &mut IoContext<'a>) + 'static,
    ) -> Self {
        self.complete = Some(Box::new(complete));
        self
    }

    pub(crate) fn on_release(mut self, on_release: impl FnOnce() + 'static) -> Self {
        self.on_release = Some(Box::new(on_release));
        self
    }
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

/// What to run and where (tmux `job_run`'s inputs other than its callbacks); plain data.
pub(crate) struct JobSpec<'a> {
    pub(crate) command: JobCommand<'a>,
    pub(crate) environment: Option<&'a Environment>,
    pub(crate) session: Option<SessionKey>,
    pub(crate) cwd: Option<&'a [u8]>,
    pub(crate) flags: JobFlags,
    pub(crate) size: Size,
}

impl<'a> JobSpec<'a> {
    /// `command` with no extra environment, session or cwd, no flags and no PTY size.
    pub(crate) fn new(command: JobCommand<'a>) -> Self {
        Self {
            command,
            environment: None,
            session: None,
            cwd: None,
            flags: JobFlags::empty(),
            size: Size::default(),
        }
    }
}

fn prepare_job_environment_variant<'a>(
    environment: &'a PreparedEnvironment,
    pwd: Option<&CStr>,
    shell: &[u8],
    use_late_shell: bool,
) -> PreparedEnvironmentVariant<'a> {
    let base = match pwd {
        Some(pwd) => environment.with_pwd(pwd),
        None => PreparedEnvironmentVariant::Borrowed(environment),
    };
    if !use_late_shell {
        return base;
    }
    base.child_view()
        .with_variable(b"SHELL", shell)
}

/// Prepares a job from borrowed bytes and session defaults before entering the fork/exec boundary.
pub(crate) fn job_run(io: &mut IoContext<'_>, spec: JobSpec<'_>, callbacks: JobCallbacks) -> Option<JobId> {
    let JobSpec {
        command,
        environment,
        session,
        cwd,
        flags,
        size,
    } = spec;
    if io
        .jobs()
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
        io.core()
            .home()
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
    // Callers report only JobNotStarted; OS boundary failures have never been printed separately.
    .ok()
    .flatten()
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

enum JobSpawnFailure {
    Fork(io::Error),
    Pty(io::Error),
}

impl JobLaunch<'_> {
    fn start(self, io: &mut IoContext<'_>, callbacks: JobCallbacks) -> crate::error::Result<Option<JobId>> {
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

        let shell_c = build_c_string(|value| value.bytes(shell));
        let argv0_c = build_c_string(|value| value.bytes(&shell_argv0(shell, false)));
        let command_c = match &command {
            JobCommand::Shell(command) => Some(build_c_string(|value| value.bytes(command))),
            JobCommand::Argv(_) => None,
        };
        let words_c: Vec<_> = match &command {
            JobCommand::Argv(words) => words
                .iter()
                .map(|word| build_c_string(|value| value.bytes(word)))
                .collect(),
            JobCommand::Shell(_) => Vec::new(),
        };
        let words: Vec<_> = words_c
            .iter()
            .map(|word| word.as_c_str())
            .collect();
        let cwd_c = cwd.map(|cwd| build_c_string(|value| value.bytes(cwd)));
        let cwd = cwd_c.as_deref();
        let prepared_argv = match command_c.as_deref() {
            None => PreparedArgv::from_words(&words),
            Some(command) => PreparedArgv::from_words(&[argv0_c.as_c_str(), c"-c", command]),
        };
        let argv_view = prepared_argv.child_view();

        let home_c = home
            .as_ref()
            .map(|home| build_c_string(|value| value.bytes(home)));
        let home_view = ChildCString::borrowed(home_c.as_deref());
        let cwd_view = ChildCString::borrowed(cwd);

        let prepared_environment = PreparedEnvironment::prepare(&environment);
        let use_late_shell = command_c.is_some() && flags.contains(JobFlags::DEFAULTSHELL);
        let preserve_environment =
            prepare_job_environment_variant(&prepared_environment, None, shell, use_late_shell);
        let requested_environment = if cwd.is_none() {
            None
        } else {
            Some(prepare_job_environment_variant(&prepared_environment, cwd, shell, use_late_shell))
        };
        let home_environment = if cwd.is_none() || home_c.is_none() {
            None
        } else {
            Some(prepare_job_environment_variant(
                &prepared_environment,
                home_c.as_deref(),
                shell,
                use_late_shell,
            ))
        };
        let root_environment = if cwd.is_none() {
            None
        } else {
            Some(prepare_job_environment_variant(&prepared_environment, Some(c"/"), shell, use_late_shell))
        };
        let preserve_view = preserve_environment.child_view();
        let shell_fallback = c"/bin/sh";
        let exec_program = if command_c.is_none() {
            argv_view
                .program
                .unwrap_or(c"")
        } else {
            shell_c.as_c_str()
        };
        let preserve_path = PreparedExec::prepare_path_for(exec_program, preserve_view);
        let requested_path = requested_environment
            .as_ref()
            .map(|environment| PreparedExec::prepare_path_for(exec_program, environment.child_view()));
        let home_path = home_environment
            .as_ref()
            .map(|environment| PreparedExec::prepare_path_for(exec_program, environment.child_view()));
        let root_path = root_environment
            .as_ref()
            .map(|environment| PreparedExec::prepare_path_for(exec_program, environment.child_view()));
        let preserve_exec = PreparedExec::prepare(argv_view, preserve_view, &preserve_path, shell_fallback);
        let requested_exec = requested_environment
            .as_ref()
            .zip(requested_path.as_ref())
            .map(|(environment, path)| {
                PreparedExec::prepare(argv_view, environment.child_view(), path, shell_fallback)
            });
        let home_exec = home_environment
            .as_ref()
            .zip(home_path.as_ref())
            .map(|(environment, path)| {
                PreparedExec::prepare(argv_view, environment.child_view(), path, shell_fallback)
            });
        let root_exec = root_environment
            .as_ref()
            .zip(root_path.as_ref())
            .map(|(environment, path)| {
                PreparedExec::prepare(argv_view, environment.child_view(), path, shell_fallback)
            });
        // A missing cwd branch cannot be selected; reuse preserve rather than prepare unused tables.
        let environment_candidates = JobEnvironmentCandidates {
            preserve: JobEnvironment::new(ChildExec::borrowed(&preserve_exec)),
            requested: JobEnvironment::new(ChildExec::borrowed(
                requested_exec
                    .as_ref()
                    .unwrap_or(&preserve_exec),
            )),
            home: JobEnvironment::new(ChildExec::borrowed(
                home_exec
                    .as_ref()
                    .unwrap_or(&preserve_exec),
            )),
            root: JobEnvironment::new(ChildExec::borrowed(
                root_exec
                    .as_ref()
                    .unwrap_or(&preserve_exec),
            )),
        };

        let signal_state = ExecSignalState::block_all();
        #[cfg(feature = "usdt-probes")]
        crate::runtime::trace::probes::spawn__start!(|| crate::runtime::trace::SPAWN_JOB);
        let sockets = if flags.contains(JobFlags::PTY) {
            None
        } else {
            match rustix::net::socketpair(AddressFamily::UNIX, SocketType::STREAM, SocketFlags::empty(), None)
                .map_err(io::Error::from)
            {
                Ok(pair) => Some(pair),
                Err(error) => {
                    #[cfg(feature = "usdt-probes")]
                    crate::runtime::trace::probes::spawn__parent!(|| (
                        crate::runtime::trace::SPAWN_JOB,
                        -1,
                        error
                            .raw_os_error()
                            .expect("socketpair OS error"),
                    ));
                    signal_state.restore_mask();
                    return Err(ProcessError::JobSocketPair {
                        source: error,
                    }
                    .into());
                }
            }
        };
        // SAFETY: argv, envp, cwd and signal actions are frozen before fork. The
        // child branches immediately enter job_child_exec, which only performs
        // async-signal-safe calls and execs or _exits without allocation, locks or
        // Drop. The parent alone keeps the PTY master (the child installs the slave
        // as glibc's forkpty does); the socket owners stay live through fork and
        // each unused end closes once.
        let spawned = unsafe {
            if let Some((parent, child)) = sockets {
                let spawn_data = JobSpawnData::prepare(
                    signal_state,
                    Some([parent.as_fd(), child.as_fd()]),
                    flags.contains(JobFlags::SHOWSTDERR),
                    cwd_view,
                    home_view,
                    environment_candidates,
                );
                match nix::unistd::fork() {
                    Err(error) => Err(JobSpawnFailure::Fork(error.into())),
                    Ok(ForkResult::Child) => job_child_exec(&spawn_data),
                    Ok(ForkResult::Parent {
                        child: pid,
                    }) => {
                        drop(child);
                        Ok((pid, parent))
                    }
                }
            } else {
                let ws = Winsize {
                    ws_col: size.width as u16,
                    ws_row: size.height as u16,
                    ws_xpixel: 0,
                    ws_ypixel: 0,
                };
                let spawn_data = JobSpawnData::prepare(
                    signal_state,
                    None,
                    flags.contains(JobFlags::SHOWSTDERR),
                    cwd_view,
                    home_view,
                    environment_candidates,
                );
                match open_pty(None, Some(ws)) {
                    Err(error) => Err(JobSpawnFailure::Pty(error.into())),
                    Ok(pty) => match nix::unistd::fork() {
                        Err(error) => Err(JobSpawnFailure::Fork(error.into())),
                        Ok(ForkResult::Child) => {
                            if pty
                                .login()
                                .is_err()
                            {
                                _exit(1);
                            }
                            job_child_exec(&spawn_data)
                        }
                        // The parent's slave closes here; the child holds its own.
                        Ok(ForkResult::Parent {
                            child,
                        }) => Ok((child, pty.master)),
                    },
                }
            }
        };
        #[cfg(feature = "usdt-probes")]
        if let Err(error) = &spawned {
            let (JobSpawnFailure::Fork(error) | JobSpawnFailure::Pty(error)) = error;
            crate::runtime::trace::probes::spawn__parent!(|| (
                crate::runtime::trace::SPAWN_JOB,
                -1,
                error
                    .raw_os_error()
                    .expect("job fork OS error"),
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
            Err(error) => {
                signal_state.restore_mask();
                return match error {
                    JobSpawnFailure::Fork(source) => Err(ProcessError::JobFork {
                        source,
                    }
                    .into()),
                    // PTY allocation is an unreported OS failure, not a fork failure.
                    JobSpawnFailure::Pty(_source) => Ok(None),
                };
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
                io.core()
                    .utf8(),
                words
                    .iter()
                    .map(|word| c_string_bytes(word)),
            ),
        };
        let Some(id) = io
            .jobs_mut()
            .next_id()
        else {
            let _ = kill(process_id, Signal::SIGTERM);
            return Ok(None);
        };
        let (resource, source, transport, task_kind) = if flags.contains(JobFlags::PTY) {
            // Upstream job_run: the PTY master must be nonblocking before
            // it is polled, same as the socketpair path below.
            if let Ok(mode) = fcntl_getfl(&descriptor) {
                let _ = fcntl_setfl(&descriptor, mode | OFlags::NONBLOCK);
            }
            let resource = match io
                .resources_mut()
                .try_register(UnregisteredResource::fd(descriptor), ModelLink::Job(id))
            {
                Ok(resource) => resource,
                Err(error) => {
                    drop(error.into_resource());
                    let _ = kill(process_id, Signal::SIGTERM);
                    return Ok(None);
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
                return Ok(None);
            }
            let stream = match UnixStream::from_std(stream) {
                Ok(stream) => stream,
                Err(_) => {
                    let _ = kill(process_id, Signal::SIGTERM);
                    return Ok(None);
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
                    return Ok(None);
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
            return Ok(None);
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
        io.jobs_mut()
            .insert(native_job);
        Ok(Some(id))
    }
}
pub fn job_check_died(io: &mut IoContext<'_>, pid: i32, status: i32) {
    let pid = Pid::from_raw(pid);
    let Some(id) = io
        .jobs()
        .id_by_pid(pid)
    else {
        return;
    };
    let Some(job) = io
        .jobs_mut()
        .get_mut(id)
    else {
        return;
    };
    if status & 0xff == 0x7f {
        if matches!(Signal::try_from((status & 0xff00) >> 8), Ok(Signal::SIGTTIN | Signal::SIGTTOU)) {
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
    let jobs = io.jobs_mut();
    jobs.closing = true;
    for id in jobs.ids() {
        jobs.close(id);
    }
}

pub fn job_still_running(io: &IoContext<'_>) -> i32 {
    i32::from(
        io.jobs()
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
        .jobs()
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
        .jobs()
        .ids();
    for id in ids {
        drive_job(&mut driver.io_context(), id);
    }
}

pub(crate) fn job_request_dispatch(driver: &mut crate::app::driver::RoleDriver, remaining: &mut usize) {
    while let Some(request) = driver.pop_job_request(remaining) {
        let mut io = driver.io_context();
        let jobs = io.jobs_mut();
        match request {
            JobRequest::Close(id) => jobs.close(id),
            JobRequest::Resize(id, width, height) => jobs.resize(id, width, height),
            JobRequest::Write(id, bytes) => {
                let _ = jobs.write_owned(id, bytes);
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
        .jobs()
        .id_by_source(source)
    else {
        return;
    };
    let update = {
        let job = io
            .jobs_mut()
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
        match event {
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
        }
    };
    // The callback is taken out while it runs because it borrows `io` and may free the
    // job; it goes back only if the job still exists.
    if let Some(mut update) = update {
        update(id, io);
        if let Some(job) = io
            .jobs_mut()
            .get_mut(id)
        {
            job.callbacks
                .update = Some(update);
        }
    }
}

fn drive_job(io: &mut IoContext<'_>, id: JobId) {
    let Some(job) = io
        .jobs_mut()
        .get_mut(id)
    else {
        return;
    };
    let pending_resize = job
        .pending_resize
        .take();
    let resize_resource = job.resource;
    if let Some((width, height)) = pending_resize
        && let Ok(fd) = io
            .resources()
            .descriptor(resize_resource)
        && let Err(error) = set_terminal_size(
            fd,
            Size {
                width,
                height,
            },
            Size::default(),
        )
    {
        crate::fatal!(error, "ioctl failed");
    }
    let (source, resource, release, ready) = {
        let Some(job) = io
            .jobs_mut()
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
        .jobs_mut()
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
            .jobs_mut()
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
        io.jobs_mut()
            .remove(id),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::core::test_support::test_core;
    use crate::app::driver::{RoleDriver, run_role};
    use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    mod launch {
        use super::*;

        /// Given a missing executable, when a job completes, then its exec diagnostic and status remain unchanged.
        #[test]
        fn missing_executable_reports_the_shell_diagnostic() {
            // Given / When
            let results = outputs([Inputs {
                command: Some(b"exec /soma-no-such-executable"),
                flags: JobFlags::SHOWSTDERR,
                ..Inputs::default()
            }]);
            // Then
            let (output, status, callbacks) = &results[0];
            assert!(output.ends_with(b"exec: /soma-no-such-executable: not found\n"), "diagnostic: {output:?}");
            assert_eq!(*status, 127 << 8);
            assert_eq!(&callbacks[callbacks.len() - 2..], ["complete", "release"]);
        }

        /// Given a real shell child, when it completes, then output exposes its pid and completion keeps its status.
        #[test]
        fn child_identity_is_observable_in_output_with_its_exit_status() {
            // Given / When
            let results = outputs([Inputs {
                command: Some(b"printf '%s' \"$$\"; exit 7"),
                ..Inputs::default()
            }]);

            // Then
            let (output, status, callbacks) = &results[0];
            let pid: i32 = std::str::from_utf8(output)
                .unwrap()
                .parse()
                .unwrap();
            assert!(pid > 0, "child pid must be positive: {pid}");
            assert_eq!(*status, 7 << 8);
            assert_eq!(&callbacks[callbacks.len() - 2..], ["complete", "release"]);
        }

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
            resize: Option<Size>,
            close_on_complete: bool,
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
                    let close_on_complete = inputs.close_on_complete;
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
                                    .jobs_mut()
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
                                    .jobs_mut()
                                    .take_output(job)
                                    .expect("completing job exists");
                                let mut observed = completed.borrow_mut();
                                observed
                                    .0
                                    .extend_from_slice(&bytes);
                                observed.1 = io
                                    .jobs()
                                    .status(job)
                                    .expect("completion status");
                                observed
                                    .2
                                    .push("complete");
                                drop(observed);
                                if close_on_complete {
                                    io.jobs_mut()
                                        .close(job);
                                    let result = io
                                        .jobs_mut()
                                        .write(job, b"late-\xff");
                                    let Err(mpsc::error::TrySendError::Closed(bytes)) = result else {
                                        panic!("closing job did not reject input as closed: {result:?}");
                                    };
                                    assert_eq!(bytes, b"late-\xff");
                                }
                            })),
                            on_release: Some(Box::new(move || {
                                released
                                    .borrow_mut()
                                    .2
                                    .push("release")
                            })),
                        },
                    )
                    .expect("job OS startup")
                    .expect("job startup");
                    if let Some(size) = inputs.resize {
                        driver
                            .io_context()
                            .jobs_mut()
                            .resize(job, size.width, size.height);
                        job_dispatch(&mut driver);
                        let mut io = driver.io_context();
                        io.jobs_mut()
                            .write(job, b"go\n")
                            .expect("release resize query");
                    }
                    let io = driver.io_context();
                    let jobs = io.jobs();
                    let pid = jobs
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

        /// Given socket and PTY jobs, when launched, then all standard descriptors retain their transport policy.
        #[test]
        fn standard_descriptors_follow_the_selected_transport() {
            // Given
            let command = b"if [ -t 0 ] && [ -t 1 ] && [ -t 2 ]; then printf pty; \
                else printf socket; fi; printf stderr >&2";
            let inputs = [JobFlags::empty(), JobFlags::SHOWSTDERR, JobFlags::PTY].map(|flags| Inputs {
                command: Some(command),
                flags,
                ..Inputs::default()
            });
            // When
            let results = outputs(inputs);
            // Then
            for ((bytes, status, _), expected) in results
                .into_iter()
                .zip([b"socket".as_slice(), b"socketstderr", b"ptystderr"])
            {
                assert_eq!(bytes, expected, "standard descriptor routing");
                assert_eq!(status, 0, "transport child status");
            }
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

        /// Given a completed job, when its callback closes it, then output and status precede its single release.
        #[test]
        fn completion_can_close_the_job_before_release() {
            // Given
            let inputs = Inputs {
                command: Some(b"printf '\\377tail'; exit 9"),
                close_on_complete: true,
                ..Inputs::default()
            };

            // When
            let (bytes, status, events) = outputs([inputs]).remove(0);

            // Then
            assert_eq!(bytes, b"\xfftail");
            assert_eq!(status, 9 << 8);
            assert_eq!(&events[events.len() - 2..], ["complete", "release"]);
            assert_eq!(
                events
                    .iter()
                    .filter(|event| **event == "release")
                    .count(),
                1,
                "{events:?}"
            );
        }

        /// Given a PTY job awaiting input, when resized before release, then stty observes truncated cells.
        #[test]
        fn pending_resize_updates_the_live_job_pty() {
            // Given
            let inputs = Inputs {
                command: Some(b"read gate; stty size"),
                flags: JobFlags::PTY,
                resize: Some(Size {
                    width: 65549,
                    height: 65543,
                }),
                ..Inputs::default()
            };
            // When
            let (bytes, status, events) = outputs([inputs]).remove(0);
            // Then
            assert!(bytes.ends_with(b"7 13\r\n"), "{bytes:?}");
            assert_eq!(status, 0);
            assert_eq!(&events[events.len() - 2..], ["complete", "release"]);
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
