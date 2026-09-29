use std::collections::HashMap;
use std::ffi::CStr;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream as StdUnixStream;
use std::ptr;

use bstr::BString;
use nix::unistd::Pid;
use tokio::net::UnixStream;
use tokio::sync::{mpsc, watch};

use crate::app::driver::{
    ContinuationFailure, ContinuationOutcome, ContinuationRegistrationError, IoContext, PendingContinuationId,
};
use crate::app::tmux::{checkshell, find_home, setblocking, shell_argv0};
use crate::environment::{Environment, environ_for_session};
#[cfg(feature = "usdt-probes")]
use crate::platform::libc_bindings::__errno_location;
use crate::platform::libc_bindings::{
    close, fork, free, ioctl, kill, killpg, sigfillset, sigprocmask, socketpair,
};
use crate::process::exec::{ChildExec, PreparedExec};
use crate::process::job_driver::{
    JobControl, JobDriverEvent, JobOutputSender, JobTerminalCause, JobTransport, job_output_channel,
};
use crate::process::{
    ChildArgv, ChildCString, ChildEnvp, ExecSignalState, JobEnvironment, JobEnvironmentCandidates, JobSpawnData,
    PreparedArgv, PreparedEnvironment, PreparedEnvironmentVariant, PwdMode, job_child_exec,
};
use crate::runtime::flow::ResourceFlowProducer;
use crate::runtime::identity::{JobId, ResourceId};
use crate::runtime::io::{
    HandoffEndpoint, IoTaskKind, ModelLink, PollableTaskResource, QuiesceIntent, QuiesceOutcome,
    ResourceOperationError, TaskMetadata, TransportTaskResource, UnregisteredResource,
};

use crate::app::log::LogBytes;
use crate::command::cmd::{argv_words, cmd_log_argv, cmd_stringify_argv};
use crate::command::cmd_queue::QueueItemId;
use crate::config::cfg::ConfigState;
use crate::config::options::{OptionOwner, string as option_string};
use crate::mux::session::Session;
use crate::platform::bytes::{build_c_string_or_fatal, c_string_bytes};
use crate::platform::compat::fdforkpty::{INT_MAX, fdforkpty};

use crate::platform::libc_bindings::{__socket_type, sigset_t, winsize};
pub struct Job {
    id: JobId,
    state: JobState,
    flags: i32,
    command: BString,
    pid: Option<Pid>,
    tty: BString,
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

impl Job {
    /// Returns the child process while it is still tracked by the job.
    pub(crate) fn process_id(&self) -> Option<Pid> {
        self.pid
    }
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
    Handoff(JobHandoffState),
}

enum JobHandoffState {
    Waiting(PendingContinuationId),
    Joined,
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
            // SAFETY: this is the live child PID tracked by the registered job.
            unsafe { kill(pid.as_raw(), SIGTERM) };
        }
        let _ = job
            .control
            .send(JobControl::Close);
    }

    pub(crate) fn resize(&mut self, id: JobId, width: u32, height: u32) {
        let Some(job) = self.get_mut(id) else {
            return;
        };
        if !job.flags & JOB_PTY != 0 {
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

    pub(crate) fn process_id(&self, id: JobId) -> Option<Pid> {
        self.jobs
            .get(&id)
            .and_then(|job| job.process_id())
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
use crate::platform::libc_bindings::{
    AF_UNIX, PF_UNSPEC, SIG_BLOCK, SIG_SETMASK, SIGCONT, SIGTERM, SIGTTIN, SIGTTOU, TIOCSWINSZ,
};
pub const JOB_NOWAIT: i32 = 0x1;
pub const JOB_KEEPWRITE: i32 = 0x2;
pub const JOB_PTY: i32 = 0x4;
pub const JOB_DEFAULTSHELL: i32 = 0x8;
pub const JOB_SHOWSTDERR: i32 = 0x10;

unsafe fn prepare_job_environment_variant<'a>(
    environment: Option<&'a PreparedEnvironment>,
    pwd: PwdMode,
    shell: &[u8],
    use_late_shell: bool,
) -> Option<PreparedEnvironmentVariant<'a>> {
    let base = environment?
        .variant(pwd)
        .ok()?;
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

pub unsafe fn job_run(
    io: &mut IoContext<'_>,
    command: *const ::core::ffi::c_char,
    argc: i32,
    argv: *mut *mut ::core::ffi::c_char,
    environment: Option<&Environment>,
    session: *mut Session,
    cwd: *const ::core::ffi::c_char,
    callbacks: JobCallbacks,
    flags: i32,
    width: i32,
    height: i32,
) -> Option<JobId> {
    if io
        .jobs
        .closing
    {
        return None;
    }
    let mut job_environment = environ_for_session(
        session,
        io.core_handle()
            .state()
            .with_config_state(ConfigState::is_finished),
    );
    let mut pid = 0;
    let mut out: [i32; 2] = [0; 2];
    let mut master: i32 = 0;
    let mut set: sigset_t = sigset_t {
        __val: [0; 16],
    };
    let mut oldset: sigset_t = sigset_t {
        __val: [0; 16],
    };
    let mut ws: winsize = winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let mut tty = [0u8; 32];
    if let Some(environment) = environment {
        job_environment.copy_from(environment);
    }
    let configured_shell = if !flags & JOB_DEFAULTSHELL != 0 {
        None
    } else {
        let owner = if session.is_null() {
            OptionOwner::GlobalSession
        } else {
            (*session).option_owner()
        };
        Some(option_string(io.core(), owner, b"default-shell"))
    };
    let shell: &[u8] = match configured_shell.as_ref() {
        Some(shell) if checkshell(shell) => shell,
        _ => b"/bin/sh",
    };

    let shell_c = build_c_string_or_fatal(|value| value.bytes(shell));
    let argv0_c = build_c_string_or_fatal(|value| value.bytes(&shell_argv0(shell, false)));
    let mut command_argv = [
        argv0_c
            .as_ptr()
            .cast_mut(),
        c"-c"
            .as_ptr()
            .cast_mut(),
        command.cast_mut(),
    ];
    let prepared_argv = if command.is_null() {
        PreparedArgv::prepare(argc, argv).ok()
    } else {
        PreparedArgv::prepare(command_argv.len() as i32, command_argv.as_mut_ptr()).ok()
    };
    let argv_view = prepared_argv
        .as_ref()
        .map(PreparedArgv::child_view)
        .unwrap_or_else(ChildArgv::failed);

    let home = if cwd.is_null() { None } else { find_home() };
    let home_c = match home.as_ref() {
        Some(home) => Some(build_c_string_or_fatal(|value| value.bytes(home))),
        None => None,
    };
    let home_pointer = match home_c.as_ref() {
        Some(home) => home.as_ptr(),
        None => ptr::null(),
    };
    let home_view = ChildCString::borrowed(home_c.as_deref());
    let cwd_view = if cwd.is_null() {
        ChildCString::borrowed(None)
    } else {
        ChildCString::borrowed(Some(CStr::from_ptr(cwd)))
    };

    let prepared_environment = PreparedEnvironment::prepare(&job_environment).ok();
    let use_late_shell = !command.is_null() && flags & JOB_DEFAULTSHELL != 0;
    let preserve_environment =
        prepare_job_environment_variant(prepared_environment.as_ref(), PwdMode::Preserve, shell, use_late_shell);
    let requested_environment = if cwd.is_null() {
        None
    } else {
        prepare_job_environment_variant(prepared_environment.as_ref(), PwdMode::Set(cwd), shell, use_late_shell)
    };
    let home_environment = if cwd.is_null() || home_pointer.is_null() {
        None
    } else {
        prepare_job_environment_variant(
            prepared_environment.as_ref(),
            PwdMode::Set(home_pointer),
            shell,
            use_late_shell,
        )
    };
    let root_environment = if cwd.is_null() {
        None
    } else {
        prepare_job_environment_variant(
            prepared_environment.as_ref(),
            PwdMode::Set(c"/".as_ptr()),
            shell,
            use_late_shell,
        )
    };
    let preserve_view = job_environment_view(preserve_environment.as_ref());
    let requested_view = job_environment_view(requested_environment.as_ref());
    let home_environment_view = job_environment_view(home_environment.as_ref());
    let root_view = job_environment_view(root_environment.as_ref());
    let shell_fallback = c"/bin/sh";
    let exec_program = if command.is_null() {
        argv_view
            .first()
            .map(|program| CStr::from_ptr(program))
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

    sigfillset(&raw mut set);
    sigprocmask(SIG_BLOCK, &raw mut set, &raw mut oldset);
    let signal_state = ExecSignalState::prepare(oldset);
    '_fail: {
        let spawn_data: JobSpawnData;
        #[cfg(feature = "usdt-probes")]
        crate::runtime::trace::probes::spawn__start!(|| crate::runtime::trace::SPAWN_JOB);
        if flags & JOB_PTY != 0 {
            ws.ws_col = width as u16;
            ws.ws_row = height as u16;
            spawn_data = JobSpawnData::prepare(
                signal_state,
                [-1, -1],
                true,
                flags & JOB_SHOWSTDERR != 0,
                cwd_view,
                home_view,
                environment_candidates,
            );
            pid = fdforkpty(
                INT_MAX,
                &raw mut master,
                tty.as_mut_ptr()
                    .cast(),
                ptr::null_mut(),
                &raw mut ws,
            );
        } else if socketpair(AF_UNIX, __socket_type::SOCK_STREAM.0 as i32, PF_UNSPEC, out.as_mut_ptr()) != 0 {
            #[cfg(feature = "usdt-probes")]
            {
                let spawn_error = *__errno_location();
                crate::runtime::trace::probes::spawn__parent!(|| (
                    crate::runtime::trace::SPAWN_JOB,
                    -1,
                    spawn_error,
                ));
            }
            break '_fail;
        } else {
            spawn_data = JobSpawnData::prepare(
                signal_state,
                out,
                false,
                flags & JOB_SHOWSTDERR != 0,
                cwd_view,
                home_view,
                environment_candidates,
            );
            pid = fork();
        }
        #[cfg(feature = "usdt-probes")]
        if pid == -1 {
            let spawn_error = *__errno_location();
            crate::runtime::trace::probes::spawn__parent!(|| (
                crate::runtime::trace::SPAWN_JOB,
                -1,
                spawn_error,
            ));
        }
        if pid != 0 {
            let cwd_log = if cwd.is_null() {
                LogBytes(b"")
            } else {
                LogBytes::c_str(cwd)
            };
            if command.is_null() {
                cmd_log_argv(&argv_words(argc, argv), c"job_run:");
                crate::log_debug!("job_run: cwd={cwd_log}, shell={}", LogBytes(shell));
            } else {
                crate::log_debug!(
                    "job_run: cmd={}, cwd={}, shell={}",
                    LogBytes::c_str(command),
                    cwd_log,
                    LogBytes(shell),
                );
            }
        }
        match pid {
            -1 => {
                if !flags & JOB_PTY != 0 {
                    close(out[0usize]);
                    close(out[1usize]);
                }
            }
            0 => {
                job_child_exec(&spawn_data);
            }
            _ => {
                #[cfg(feature = "usdt-probes")]
                crate::runtime::trace::probes::spawn__parent!(|| (crate::runtime::trace::SPAWN_JOB, pid, 0,));
                sigprocmask(SIG_SETMASK, &raw mut oldset, ptr::null_mut());
                let command_text = if !command.is_null() {
                    BString::from(CStr::from_ptr(command).to_bytes())
                } else {
                    let raw = cmd_stringify_argv(argc, argv);
                    let command_text = BString::from(CStr::from_ptr(raw).to_bytes());
                    free(raw.cast());
                    command_text
                };
                let Some(id) = io
                    .jobs
                    .next_id()
                else {
                    kill(pid, SIGTERM);
                    if flags & JOB_PTY != 0 {
                        close(master);
                    } else {
                        close(out[0]);
                        close(out[1]);
                    }
                    return None;
                };
                let (resource, source, transport, task_kind) = if flags & JOB_PTY != 0 {
                    // Upstream job_run: the PTY master must be nonblocking before
                    // it is polled, same as the socketpair path below.
                    setblocking(master, 0);
                    let descriptor = OwnedFd::from_raw_fd(master);
                    let resource = match io
                        .resources_mut()
                        .try_register(UnregisteredResource::fd(descriptor), ModelLink::Job(id))
                    {
                        Ok(resource) => resource,
                        Err(error) => {
                            drop(error.into_resource());
                            kill(pid, SIGTERM);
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
                    close(out[1]);
                    let stream = StdUnixStream::from_raw_fd(out[0]);
                    if stream
                        .set_nonblocking(true)
                        .is_err()
                    {
                        kill(pid, SIGTERM);
                        return None;
                    }
                    let stream = match UnixStream::from_std(stream) {
                        Ok(stream) => stream,
                        Err(_) => {
                            kill(pid, SIGTERM);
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
                            kill(pid, SIGTERM);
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
                        flags & JOB_KEEPWRITE != 0,
                        producer,
                    ),
                    JobEndpointLease::Pollable(lease) => JobTransport::pollable(
                        source,
                        lease,
                        output_receiver,
                        io.job_events(),
                        control_receiver,
                        flags & JOB_KEEPWRITE != 0,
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
                    kill(pid, SIGTERM);
                    return None;
                }
                let process_id = Pid::from_raw(pid);
                let native_job = Box::new(Job {
                    id,
                    state: JobState::Running,
                    flags,
                    command: command_text,
                    pid: Some(process_id),
                    tty: if flags & JOB_PTY != 0 {
                        BString::from(c_string_bytes(&tty))
                    } else {
                        BString::default()
                    },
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
                crate::log_debug!(
                    "run job {job_pointer:p}: {}, pid {process_id}",
                    LogBytes(&native_job.command)
                );
                io.jobs
                    .insert(native_job);
                return Some(id);
            }
        }
    }
    sigprocmask(SIG_SETMASK, &raw mut oldset, ptr::null_mut());
    None
}
pub struct JobTransfer {
    pub pid: Option<Pid>,
    pub tty: BString,
    pub endpoint: HandoffEndpoint,
    pub output: Vec<u8>,
}

#[derive(Debug)]
pub enum JobTransferError {
    Resource(ResourceOperationError),
    ContinuationRegistration(ContinuationRegistrationError),
    ContinuationFailed(ContinuationFailure),
}

impl From<ResourceOperationError> for JobTransferError {
    fn from(error: ResourceOperationError) -> Self {
        Self::Resource(error)
    }
}

impl From<ContinuationRegistrationError> for JobTransferError {
    fn from(error: ContinuationRegistrationError) -> Self {
        Self::ContinuationRegistration(error)
    }
}

pub fn job_transfer(io: &mut IoContext<'_>, id: JobId) -> Result<Option<JobTransfer>, JobTransferError> {
    let (resource, source, pid, tty, release, terminal, job_pointer) = {
        let Some(job) = io
            .jobs
            .get_mut(id)
        else {
            return Err(ResourceOperationError::MissingResource.into());
        };
        (
            job.resource,
            job.source,
            job.pid,
            job.tty
                .clone(),
            job.release
                .as_ref()
                .map(|release| match release {
                    JobRelease::Close => None,
                    JobRelease::Handoff(JobHandoffState::Waiting(id)) => Some(Ok(*id)),
                    JobRelease::Handoff(JobHandoffState::Joined) => Some(Err(())),
                }),
            job.terminal
                .is_some(),
            job as *const Job,
        )
    };

    let handoff_state = match release {
        None => {
            let continuation_id =
                PendingContinuationId::new(id.get()).expect("job identity produced a zero continuation");
            io.try_register_continuation(continuation_id, source)?;
            if let Err(error) = io
                .resources_mut()
                .begin_quiesce(resource, QuiesceIntent::Handoff)
            {
                io.remove_pending_continuation(continuation_id);
                return Err(error.into());
            }
            let command = io
                .jobs
                .get_mut(id)
                .expect("job disappeared before handoff")
                .command
                .clone();
            crate::log_debug!("transfer job {job_pointer:p}: {}", LogBytes(&command));
            let job = io
                .jobs
                .get_mut(id)
                .expect("job disappeared while starting handoff");
            job.release = Some(JobRelease::Handoff(JobHandoffState::Waiting(continuation_id)));
            let _ = job
                .control
                .send(JobControl::Handoff);
            return Ok(None);
        }
        Some(None) => {
            return Err(ResourceOperationError::InvalidLifecycle(
                io.resources()
                    .lifecycle(resource)?,
            )
            .into());
        }
        Some(Some(Ok(id))) => JobHandoffState::Waiting(id),
        Some(Some(Err(()))) => JobHandoffState::Joined,
    };

    if !terminal {
        return Ok(None);
    }
    if let JobHandoffState::Waiting(continuation_id) = handoff_state {
        match io.take_continuation_outcome(continuation_id) {
            None => return Ok(None),
            Some(ContinuationOutcome::Failed(failure)) => {
                return Err(JobTransferError::ContinuationFailed(failure));
            }
            Some(ContinuationOutcome::Completed) => {
                io.jobs
                    .get_mut(id)
                    .expect("job disappeared after handoff join")
                    .release = Some(JobRelease::Handoff(JobHandoffState::Joined));
            }
        }
    }

    let QuiesceOutcome::HandedOff(endpoint) = io
        .resources_mut()
        .finish_quiesce(resource)?
    else {
        return Err(ResourceOperationError::WrongResourceKind.into());
    };
    let output = io
        .jobs
        .get_mut(id)
        .map(|job| std::mem::take(&mut job.input))
        .unwrap_or_default();
    finalize_job(io, id);
    Ok(Some(JobTransfer {
        pid,
        tty,
        endpoint,
        output,
    }))
}

pub unsafe fn job_check_died(io: &mut IoContext<'_>, pid: i32, status: i32) {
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
        killpg(pid.as_raw(), SIGCONT);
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
            .any(|job| !job.flags & JOB_NOWAIT != 0 && job.state == JobState::Running),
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
                .queue_item(item)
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
            .queue_item(item)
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
        let mut io = driver.io_context();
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
                .as_ref()
                .map(|release| match release {
                    JobRelease::Close => 1,
                    JobRelease::Handoff(_) => 2,
                }),
            job.terminal
                .is_some()
                && job.child_reaped,
        )
    };
    if io
        .resources()
        .has_task(source)
        || release == Some(2)
    {
        return;
    }
    if release == Some(1) {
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
