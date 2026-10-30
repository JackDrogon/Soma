mod child_envp;
pub mod exec;
mod exec_signal_state;
mod exec_string;
pub mod job;
pub mod job_launch;
mod job_registry;
mod job_transport;
pub(crate) mod pane;
mod pipe_pane_spawn_data;
mod prepared_argv;
mod prepared_environment;
mod prepared_exec;
mod prepared_shell_argv0;
mod process;
mod process_environment;
mod process_io;
pub mod process_state;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use child_envp::ChildEnvp;
pub(crate) use exec::_exit;
pub use exec_signal_state::ExecSignalState;
pub use job::{JobDelivery, JobDrive, JobFlags, JobNotifications, JobOwner, JobReleased};
pub use job_launch::JobLaunchFailure;
pub use job_launch::{JobCommand, JobLaunchFacts, JobSpec};
pub use job_registry::{JobRegistry, JobRequest, apply_job_request, drive_job, finish_job_complete};
pub use job_registry::{job_check_died, job_kill_all, job_print_summary, job_still_running};
pub use job_transport::{JobDriverEvent, JobEventReceiver, JobEventSender, job_event_channel};
pub use pane::{
    EditorFile, PaneIo, PaneProcess, PaneProcessRecord, PaneProcessRegistry, PaneResize, PaneSpawnData,
    fork_pane_pty,
};
pub use pipe_pane_spawn_data::{PipePaneSpawnData, pipe_pane_child_exec};
pub use prepared_argv::ChildArgv;
pub use prepared_argv::PreparedArgv;
pub use prepared_environment::PreparedEnvironmentVariant;
pub use prepared_environment::{PreparedEnvironment, PwdMode};
pub use prepared_exec::{ChildExec, PreparedExec};
pub use prepared_shell_argv0::PreparedShellArgv0;
pub use process::{
    DaemonFork, Process, ROLE_SIGNALS, proc_clear_signals, proc_fork_and_daemon, reset_signal_dispositions,
};
pub(crate) use process::{PROC_SIGNAL_DEFAULTS_AFTER_BACKEND, PROC_SIGNAL_DEFAULTS_BEFORE_BACKEND};
pub use process_environment::ProcessEnvironment;
pub use process_io::ProcessIo;

/// USDT spawn kind for a pane process.
#[cfg(feature = "usdt-probes")]
pub(crate) const SPAWN_PANE: u8 = 1;
/// USDT spawn kind for a background job.
#[cfg(feature = "usdt-probes")]
pub(crate) const SPAWN_JOB: u8 = 2;
/// USDT spawn kind for a pipe-pane process.
#[cfg(feature = "usdt-probes")]
pub const SPAWN_PIPE_PANE: u8 = 3;
