use std::cell::{Cell, RefCell};

use rustix::termios::Winsize;
use soma_child::shell_spawn::ShellCommand;
use soma_id::identity::JobId;
use soma_job::job::{JobFlags, JobNotifications};
use soma_job::job_launch::{JobLaunch, admit_launch};
use soma_job::job_registry::JobRegistry;

use super::server_borrow::ServerBorrow;
use crate::job_launch;
use crate::job_launch::JobSpec;

/// What server orchestration borrows from the role root for one synchronous operation: the role's jobs and its
/// request for another turn.
pub struct ServerIo<'a> {
    jobs: &'a RefCell<JobRegistry>,
    turn_requested: &'a Cell<bool>,
}

impl<'a> ServerIo<'a> {
    /// Borrows the role's jobs and turn request without retaining a root or borrowing its cells.
    pub fn new(jobs: &'a RefCell<JobRegistry>, turn_requested: &'a Cell<bool>) -> Self {
        Self {
            jobs,
            turn_requested,
        }
    }

    /// Borrows the role's jobs for one synchronous operation; the borrow ends before returning.
    /// Never call back into a path that needs the jobs again from inside `f`.
    pub fn with_jobs<R>(&self, f: impl FnOnce(&mut JobRegistry) -> R) -> R {
        f(&mut self
            .jobs
            .borrow_mut())
    }

    /// Asks the driver for another turn even when no I/O, timer or task wakes it: work deferred to the next
    /// `server_loop()` would otherwise wait for an unrelated wakeup.
    pub fn request_core_turn(&self) {
        self.turn_requested
            .set(true);
    }

    /// Starts a shell job; `None` covers shutdown and every startup failure, which callers report as not started.
    /// Shutdown is rejected before server preparation reads environment, shell or home.
    pub fn run_job(
        &mut self,
        server: ServerBorrow<'_>,
        spec: JobSpec<'_>,
        notifications: JobNotifications,
    ) -> Option<JobId> {
        // Step 1: shutdown admission precedes all server fact sampling.
        let permit = self.with_jobs(|jobs| admit_launch(jobs))?;
        // Step 2: resolve what the child runs; the facts stay borrowed until fork has copied them.
        let facts = job_launch::snapshot(server, &spec);
        let input = JobLaunch {
            shell: ShellCommand {
                command: spec.command,
                shell: &facts.shell,
                cwd: spec.cwd,
                home: facts
                    .home
                    .as_ref()
                    .map(|home| home.as_slice()),
                environment: &facts.environment,
                set_shell: spec
                    .flags
                    .contains(JobFlags::DEFAULTSHELL),
            },
            flags: spec.flags,
            size: Winsize {
                ws_row: spec
                    .size
                    .height as u16,
                ws_col: spec
                    .size
                    .width as u16,
                ws_xpixel: 0,
                ws_ypixel: 0,
            },
        };
        self.with_jobs(|jobs| input.run(jobs, permit, notifications))
    }
}

#[cfg(test)]
mod tests {
    use soma_test_harness::local_runtime::run_local;

    use super::*;
    use crate::test_fixtures as S;

    /// Given a closing registry, launch admission rejects the request before borrowing snapshot state.
    #[test]
    fn closing_guard_precedes_snapshot_reads() {
        use soma_job::job_registry;
        run_local(|| async {
            let fixture = S::ServerFixture::new();
            let mut io = S::ServerIoFixture::new();
            {
                let mut io = io.io_context();
                io.with_jobs(job_registry::job_kill_all);
                let globals = fixture
                    .borrow()
                    .mux()
                    .globals();
                let _environment = globals
                    .global_environment()
                    .borrow_mut();
                let _options = globals
                    .global_session_options()
                    .borrow_mut();
                let spec = JobSpec {
                    flags: JobFlags::DEFAULTSHELL,
                    cwd: Some(b"/"),
                    ..JobSpec::new(b"exit 0")
                };
                assert!(
                    io.run_job(fixture.borrow(), spec, JobNotifications::default())
                        .is_none()
                );
            }
        })
        .expect("job runtime");
    }
}
