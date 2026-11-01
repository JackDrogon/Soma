use soma_command::command_borrow::CommandBorrow;
use soma_command::format_jobs;
use soma_kernel::identity::JobId;
use soma_process::job::{JobDelivery, JobDrive, JobOwner, JobReleased};
use soma_process::job_registry::{drive_job, finish_job_complete};
use soma_process::job_transport::JobDriverEvent;
use soma_process::process_io::ProcessIo;

use crate::flow::if_shell::cmd_if_shell_callback;
use crate::flow::run_shell;

/// Appends transport data before synchronously updating its owner, then restores a surviving subscription.
pub fn event(command: CommandBorrow<'_>, io: &mut ProcessIo<'_>, event: JobDriverEvent) {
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

/// Dispatches a ready completion before process quiescence; the caller retains the original release boundary.
pub fn drive(command: CommandBorrow<'_>, io: &mut ProcessIo<'_>, id: JobId) -> Option<JobReleased> {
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

/// Routes repeatable output to the existing format owner; other production owners only subscribe to completion.
fn update(command: CommandBorrow<'_>, io: &mut ProcessIo<'_>, delivery: &JobDelivery) {
    let JobDelivery::Update {
        job,
        owner,
    } = *delivery
    else {
        unreachable!("update requires an update delivery");
    };
    if let JobOwner::FormatJob(key) = owner {
        let lines = io
            .jobs_mut()
            .take_lines(job)
            .unwrap_or_default();
        format_jobs::apply_update(command, key, lines);
    }
}

/// Samples output/status while the process job is still registered, before its transport is quiesced.
fn complete(command: CommandBorrow<'_>, io: &mut ProcessIo<'_>, delivery: &JobDelivery) {
    let JobDelivery::Complete {
        job,
        owner,
    } = *delivery
    else {
        unreachable!("completion requires a complete delivery");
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
        JobOwner::Detached => {}
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;
    use std::time::Duration;

    use soma_command::pending::jobs::release;
    use soma_command::queue::queues::cmdq_next;
    use soma_deadline::deadline_kind::DeadlineKind;
    use soma_deadline::deadline_owner::DeadlineOwner;
    use soma_process::job::JobNotifications;
    use soma_process::job_launch::{JobCommand, JobSpec};
    use soma_process::job_registry::job_kill_all;
    use soma_queue::queue_item_batch::cmdq_get_command;
    use soma_test_harness::local_runtime::run_local as run_role;
    use tokio::time::Instant;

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
            let mux = core.mux_borrow();
            initialize_options(core.mux_borrow());
            let list = catalogue_list(clients, &[b"run-shell", b"-d", b"60", b"-c", b"/", b":"]);
            let item = clients
                .admission()
                .append(None, cmdq_get_command(list, None));
            let mut driver = IoFixture::start(owner).unwrap();
            assert_eq!(cmdq_next(command_borrow, None, &mut driver.io_context()), 0);
            let due = core
                .pop_due(Instant::now() + Duration::from_secs(61), core.deadline_revision_cutoff())
                .unwrap();
            let DeadlineOwner::RunShell(key) = due.owner else {
                panic!("expected delayed run-shell owner: {due:?}");
            };
            mux.deadlines()
                .arm(
                    due.owner,
                    due.kind,
                    mux.deadlines()
                        .new_deadline_order(),
                    Instant::now() + Duration::from_secs(60),
                );
            job_kill_all(
                driver
                    .io_context()
                    .process_io()
                    .jobs_mut(),
            );
            let released = driver
                .io_context()
                .run_job(
                    core.server_borrow(),
                    JobSpec {
                        owner: JobOwner::RunShell(key),
                        ..JobSpec::new(JobCommand::Shell(b":"))
                    },
                    JobNotifications::COMPLETE,
                )
                .expect_err("closing launch must return its original owner");

            assert_eq!(released.owner(), JobOwner::RunShell(key));
            assert!(
                command_borrow
                    .run_shells()
                    .with_registry_mut(|shells| {
                        shells
                            .get_mut(key)
                            .is_some()
                    })
            );
            assert!(
                mux.deadlines()
                    .is_armed(due.owner, DeadlineKind::RunShell)
            );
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
            assert!(
                !mux.deadlines()
                    .is_armed(due.owner, DeadlineKind::RunShell)
            );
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
