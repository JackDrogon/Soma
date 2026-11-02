use soma_command::command_borrow::CommandBorrow;
use soma_command::format_jobs;
use soma_command::pending::job_owner::JobOwner;
use soma_id::identity::JobId;
use soma_job::job::{JobDelivery, JobDrive};
use soma_job::job_io::JobIo;
use soma_job::job_registry::{drive_job, finish_job_complete};
use soma_job::job_transport::JobDriverEvent;

use crate::flow::if_shell::cmd_if_shell_callback;
use crate::flow::run_shell;

/// Appends transport data before synchronously updating its owner, then restores a surviving subscription.
pub fn event(command: CommandBorrow<'_>, io: &mut JobIo<'_>, event: JobDriverEvent) {
    let Some(delivery) = io
        .jobs_mut()
        .prepare_event(event)
    else {
        return;
    };
    update(command, io, &delivery);
    io.jobs_mut()
        .finish_update(delivery);
}

/// Dispatches a ready completion before process quiescence; returns the destroyed job, whose owner the caller
/// releases at the original boundary.
pub fn drive(command: CommandBorrow<'_>, io: &mut JobIo<'_>, id: JobId) -> Option<JobId> {
    let (jobs, resources) = io.jobs_and_resources();
    match drive_job(jobs, resources, id)? {
        JobDrive::Released(released) => Some(released),
        JobDrive::Complete(delivery) => {
            complete(command, io, &delivery);
            let (jobs, resources) = io.jobs_and_resources();
            finish_job_complete(jobs, resources, delivery)
        }
    }
}

/// The owner a job reports to; ownerless jobs have no notifications to route.
fn owner(command: CommandBorrow<'_>, job: JobId) -> Option<JobOwner> {
    command
        .command_state()
        .job_owners()
        .get(job)
}

/// Routes repeatable output to the existing format owner; other production owners only subscribe to completion.
fn update(command: CommandBorrow<'_>, io: &mut JobIo<'_>, delivery: &JobDelivery) {
    let JobDelivery::Update {
        job,
    } = *delivery
    else {
        unreachable!("update requires an update delivery");
    };
    if let Some(JobOwner::FormatJob(key)) = owner(command, job) {
        let lines = io
            .jobs_mut()
            .take_lines(job)
            .unwrap_or_default();
        format_jobs::apply_update(command, key, lines);
    }
}

/// Samples output/status while the process job is still registered, before its transport is quiesced.
fn complete(command: CommandBorrow<'_>, io: &mut JobIo<'_>, delivery: &JobDelivery) {
    let JobDelivery::Complete {
        job,
    } = *delivery
    else {
        unreachable!("completion requires a complete delivery");
    };
    let Some(owner) = owner(command, job) else {
        return;
    };
    match owner {
        JobOwner::RunShell(key) => {
            let output = io
                .jobs_mut()
                .take_output(job)
                .expect("a completing job is still registered");
            let status = io
                .jobs()
                .status(job)
                .expect("a completing job is still registered");
            run_shell::run_shell::complete(command, &output, status, key);
        }
        JobOwner::IfShell(key) => {
            let status = io
                .jobs()
                .status(job)
                .expect("a completing job is still registered");
            cmd_if_shell_callback(status, key, command);
        }
        JobOwner::FormatJob(key) => {
            let output = io
                .jobs_mut()
                .take_output(job)
                .unwrap_or_default();
            format_jobs::apply_complete(command, key, output);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;
    use std::time::Duration;

    use soma_command::pending::jobs::{release, start};
    use soma_command::pending::run_shell_timer::RunShellTimer;
    use soma_command::queue::queues::cmdq_next;
    use soma_job::job::JobNotifications;
    use soma_job::job_registry::job_kill_all;
    use soma_queue::queue_item_batch::cmdq_get_command;
    use soma_server::job_launch::JobSpec;
    use soma_test_harness::local_runtime::run_local as run_role;

    use super::*;
    use crate::table;
    use crate::test_fixtures::{CommandFixture, IoFixture, catalogue_list, initialize_options};

    /// C job.c:234–238 returns launch failure without complete; job.c:276–277 releases owner state explicitly.
    #[test]
    fn failed_launch_preserves_owner_until_release_dispatch_without_continuing_queue() {
        use soma_queue::queue_owner::QueueOwner;
        run_role(|| async {
            let owner = Rc::new(CommandFixture::with_executor(&table::EXECUTOR));
            let core = owner.shared_state();
            let clients = core.client_borrow();
            let command_borrow = core.command_borrow();
            initialize_options(core.mux_borrow());
            let list = catalogue_list(clients, &[b"run-shell", b"-d", b"60", b"-c", b"/", b":"]);
            let item = clients
                .admission()
                .append(None, cmdq_get_command(list, None));
            let mut driver = IoFixture::start(owner).unwrap();
            assert_eq!(cmdq_next(command_borrow, None, &mut driver.io_context()), 0);
            let timers = command_borrow.run_shell_timers();
            let records = timers.records();
            let cutoff = records
                .borrow()
                .revision_cutoff();
            let due = records
                .borrow_mut()
                .pop_due(timers.now() + Duration::from_secs(61), cutoff)
                .expect("expected the delayed run-shell timer");
            let key = due.owner;
            timers.arm(key, due.kind, timers.new_order(), timers.now() + Duration::from_secs(60));
            job_kill_all(
                driver
                    .io_context()
                    .process_io()
                    .jobs_mut(),
            );
            let released = start(
                command_borrow,
                &mut driver.io_context(),
                JobSpec::new(b":"),
                JobOwner::RunShell(key),
                JobNotifications::COMPLETE,
            )
            .expect_err("closing launch must return its original owner");

            assert_eq!(released, JobOwner::RunShell(key));
            assert!(
                command_borrow
                    .run_shells()
                    .with_registry_mut(|shells| {
                        shells
                            .get_mut(key)
                            .is_some()
                    })
            );
            assert!(timers.is_armed(key, RunShellTimer::Start));
            assert_eq!(
                clients
                    .queue()
                    .running(QueueOwner::Global),
                None
            );
            release(command_borrow, released);
            assert!(
                command_borrow
                    .run_shells()
                    .with_registry_mut(|shells| {
                        shells
                            .get_mut(key)
                            .is_none()
                    })
            );
            assert!(!timers.is_armed(key, RunShellTimer::Start));
            assert_eq!(
                clients
                    .queue()
                    .running(QueueOwner::Global),
                None,
                "release is not completion or failure reporting"
            );

            clients
                .queue()
                .continue_item(item);
            cmdq_next(command_borrow, None, &mut driver.io_context());
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }
}
