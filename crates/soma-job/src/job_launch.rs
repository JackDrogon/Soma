use std::io;
use std::os::fd::OwnedFd;

use bstr::BString;
use rustix::termios::Winsize;
use soma_child::child_signal;
use soma_child::child_signal::ChildSignal;
use soma_child::shell_spawn::{ShellCommand, ShellStdio, spawn_shell};
use soma_id::identity::JobId;
use soma_log::log_bytes::LogBytes;
use soma_resource::stream::Stream;
use soma_runtime::stream::fd_stream::FdStream;
use soma_runtime::stream::pty_stream::PtyStream;

use super::job::{Job, JobFlags, JobNotifications};
use super::job_registry::JobRegistry;

/// Single-use admission while the registry is open, holding no job ID or resource.
/// The caller collects launch facts and launches synchronously in the same role turn.
pub struct JobLaunchPermit(());

/// Rejects launches once shutdown sealed the registry, before the caller reads environment or options.
/// Dropping an unused permit has no side effects.
pub fn admit_launch(jobs: &JobRegistry) -> Option<JobLaunchPermit> {
    (!jobs.closing()).then_some(JobLaunchPermit(()))
}

/// tmux `job_run()` inputs other than callbacks: the shell command, the job's policies and a PTY size.
/// Every borrow stays with the caller; the registered job keeps only its command text.
pub struct JobLaunch<'a> {
    /// What the child runs, already resolved by the caller.
    pub shell: ShellCommand<'a>,
    /// Transport, shutdown-wait and stream policies.
    pub flags: JobFlags,
    /// Terminal size for a `PTY` job; ignored for socket-based jobs.
    pub size: Winsize,
}

impl JobLaunch<'_> {
    /// Port of `job_run()`: forks the child, opens the parent's end in the role's resource table, starts its I/O loop
    /// and session, then registers the job. Every startup failure yields `None`, terminating a started child; exec
    /// failure stays asynchronous in the child.
    pub fn run(
        self,
        jobs: &mut JobRegistry,
        _permit: JobLaunchPermit,
        notifications: JobNotifications,
    ) -> Option<JobId> {
        // Step 1: the job flags choose how the child's streams reach the parent.
        let Self {
            shell,
            flags,
            size,
        } = self;
        let stdio = if flags.contains(JobFlags::PTY) {
            ShellStdio::Pty(size)
        } else {
            ShellStdio::Socket {
                show_stderr: flags.contains(JobFlags::SHOWSTDERR),
            }
        };

        // Step 2: start the child; every parent exit restores the original signal mask.
        let Ok(Some((pid, descriptor))) = spawn_shell(&shell, stdio) else {
            return None;
        };

        // Step 3: the parent's end becomes the job's stream, served before the job is published.
        let Some(id) = jobs.next_id() else {
            let _ = child_signal::signal_child(pid, ChildSignal::Terminate);
            return None;
        };
        let Ok(stream) = job_stream(descriptor, flags) else {
            let _ = child_signal::signal_child(pid, ChildSignal::Terminate);
            return None;
        };
        let (handle, tasks) = jobs.open_stream(id, pid, stream, flags.contains(JobFlags::KEEPWRITE));
        let job = Box::new(Job::new(
            id,
            flags,
            BString::from(shell.command_text()),
            pid,
            notifications,
            handle,
            tasks,
        ));
        soma_log::log_debug!("run job {:p}: {}, pid {pid}", &*job, LogBytes::new(job.command()));
        jobs.insert(job);
        Some(id)
    }
}

/// The parent's end as a stream. A PTY master reports EIO once the child side closes, which `PtyStream` reads as
/// EOF; a socket pair end is an ordinary descriptor. The job only reads, writes and half-closes, so both are `Fd`.
fn job_stream(descriptor: OwnedFd, flags: JobFlags) -> io::Result<Box<dyn Stream>> {
    if flags.contains(JobFlags::PTY) {
        return Ok(Box::new(PtyStream::new(descriptor)?));
    }
    Ok(Box::new(FdStream::new(descriptor)?))
}

#[cfg(test)]
mod tests {
    mod job_spawn_data {
        use std::env;

        use rustix::termios::Winsize;
        use soma_child::shell_spawn::ShellCommand;
        use soma_child::wait_status::reap_child;
        use soma_environ::environment::Environment;
        use soma_id::identity::JobId;
        use soma_test_harness::allocator::ForkAllocatorTrapGuard;
        use soma_test_harness::fork::CHILD_DEADLINE;
        use soma_test_harness::local_runtime::run_local;
        use tokio::time;

        use crate::job::{JobDelivery, JobFlags, JobNotifications, JobStep};
        use crate::job_launch::{JobLaunch, admit_launch};
        use crate::job_registry::finish_job_complete;
        use crate::test_fixtures::{JobFixture, private_child};

        const TEST_JOB_SIZE: Winsize = Winsize {
            ws_row: 24,
            ws_col: 80,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };

        #[test]
        fn job_spawn_contracts_run_in_private_processes() {
            for case in ["job-socket-stderr", "job-pty"] {
                let status = private_child(case);
                assert!(status.success(), "private {case} test failed: {status}");
            }
        }

        #[test]
        fn job_spawn_contract_child() {
            let Some(case) = env::var_os("SOMA_JOB_SPAWN_CASE") else {
                return;
            };
            match case
                .to_str()
                .expect("spawn case name is not UTF-8")
            {
                "job-socket-stderr" => job_socket_stderr_contract(),
                "job-pty" => job_pty_contract(),
                unknown => panic!("unknown spawn case: {unknown}"),
            }
        }

        fn launch_command_job(fixture: &mut JobFixture, command: &[u8], flags: JobFlags) -> JobId {
            let permit = admit_launch(fixture.jobs()).expect("command job admission");
            let environment = Environment::default();
            let launch = JobLaunch {
                shell: ShellCommand {
                    command,
                    shell: b"/bin/sh",
                    cwd: None,
                    home: None,
                    environment: &environment,
                    set_shell: false,
                },
                flags,
                size: TEST_JOB_SIZE,
            };
            launch
                .run(fixture.jobs(), permit, JobNotifications::COMPLETE)
                .expect("command job startup failed")
        }

        async fn run_command_job(
            fixture: &mut JobFixture,
            command: &[u8],
            flags: JobFlags,
            input: Option<&[u8]>,
        ) -> (Vec<u8>, i32) {
            let job = launch_command_job(fixture, command, flags);
            if let Some(input) = input {
                fixture
                    .jobs()
                    .write(job, input);
            }
            completed_job_output(fixture, job).await
        }

        async fn completed_job_output(fixture: &mut JobFixture, job: JobId) -> (Vec<u8>, i32) {
            let mut reaped = false;
            time::timeout(CHILD_DEADLINE, async {
                loop {
                    // The private child process runs this one job, so any reaped child is its child.
                    if !reaped && let Some((pid, status)) = reap_child().expect("job child wait") {
                        if status.has_ended() {
                            assert!(
                                fixture
                                    .io()
                                    .complete_wait(pid, status.raw())
                            );
                            reaped = true;
                        } else {
                            fixture
                                .jobs()
                                .child_stopped(pid, status);
                        }
                    }
                    if let Some(delivery) = dispatch_job_test_turn(fixture) {
                        let jobs = fixture.jobs();
                        let status = jobs
                            .status(job)
                            .expect("completed job status");
                        let output = jobs
                            .take_output(job)
                            .expect("completed job output");
                        if let Some(released) = finish_job_complete(jobs, delivery) {
                            assert_eq!(released, job, "completion releases the completed job");
                        }
                        return (output, status);
                    }
                    fixture
                        .wait_for_progress()
                        .await
                        .expect("job completion made no progress");
                }
            })
            .await
            .expect("job completion timed out")
        }

        /// The role's job pass: signals, then the job phase, then every report in order.
        fn dispatch_job_test_turn(fixture: &mut JobFixture) -> Option<JobDelivery> {
            fixture.dispatch_signal_turn();
            fixture.run_job_phase();
            let jobs = fixture.jobs();
            while let Some(report) = jobs.take_report() {
                match jobs.prepare_report(report) {
                    Some(JobStep::Deliver(
                        delivery @ JobDelivery::Update {
                            ..
                        },
                    )) => jobs.finish_update(delivery),
                    Some(JobStep::Deliver(
                        delivery @ JobDelivery::Complete {
                            ..
                        },
                    )) => return Some(delivery),
                    Some(JobStep::Released(_)) => panic!("job released without completion"),
                    None => {}
                }
            }
            None
        }

        fn job_socket_stderr_contract() {
            let _allocator_trap = ForkAllocatorTrapGuard::enable();
            run_local(|| async move {
                let mut fixture = JobFixture::start().expect("failed to start command job driver");
                let (output, status) = run_command_job(
                    &mut fixture,
                    b"printf stdout; printf stderr >&2",
                    JobFlags::SHOWSTDERR,
                    None,
                )
                .await;
                assert_eq!(exit_code(status), Some(0));
                assert_eq!(output, b"stdoutstderr");
                let (output, status) =
                    run_command_job(&mut fixture, b"printf stdout; printf hidden >&2", JobFlags::empty(), None)
                        .await;
                assert_eq!(exit_code(status), Some(0));
                assert_eq!(output, b"stdout");
                let (output, status) = run_command_job(
                    &mut fixture,
                    b"IFS= read -r line; printf 'reply:%s' \"$line\"",
                    JobFlags::empty(),
                    Some(b"queued-input\n"),
                )
                .await;
                assert_eq!(exit_code(status), Some(0));
                assert_eq!(output, b"reply:queued-input");
                // The writer half-closes once the input drains, so a reader of all its input still finishes.
                let (output, status) =
                    run_command_job(&mut fixture, b"cat", JobFlags::empty(), Some(b"all-input\xff")).await;
                assert_eq!(exit_code(status), Some(0));
                assert_eq!(output, b"all-input\xff");
            })
            .expect("failed to create command job runtime");
        }

        fn job_pty_contract() {
            let _allocator_trap = ForkAllocatorTrapGuard::enable();
            run_local(|| async move {
                let mut fixture = JobFixture::start().expect("failed to start PTY job driver");
                let job = launch_command_job(&mut fixture, b"printf pty-output", JobFlags::PTY);
                let (output, status) = completed_job_output(&mut fixture, job).await;
                assert_eq!(exit_code(status), Some(0));
                assert!(
                    output
                        .windows(b"pty-output".len())
                        .any(|w| w == b"pty-output")
                );
            })
            .expect("failed to create PTY job runtime");
        }

        fn exit_code(status: i32) -> Option<i32> {
            ((status & 0x7f) == 0).then_some((status >> 8) & 0xff)
        }
    }

    mod launch {
        use std::cell::RefCell;
        use std::rc::Rc;
        use std::str;
        use std::time::Duration;

        use bstr::BString;
        use rustix::process::{Pid, WaitOptions, waitpid};
        use rustix::termios::Winsize;
        use soma_child::shell_spawn::ShellCommand;
        use soma_child::wait_status::WaitStatus;
        use soma_environ::environment::Environment;
        use soma_id::identity::JobId;
        use soma_test_harness::local_runtime::run_local;
        use tokio::time;

        use crate::job::{JobDelivery, JobFlags, JobNotifications, JobStep};
        use crate::job_launch::{JobLaunch, admit_launch};
        use crate::job_registry::{JobRegistry, finish_job_complete, job_summaries};
        use crate::test_fixtures::JobFixture;

        /// Given a missing executable, when a job completes, then its exec diagnostic and status remain unchanged.
        #[test]
        fn missing_executable_reports_the_shell_diagnostic() {
            // Given / When
            let results = outputs([Inputs {
                command: b"exec /soma-no-such-executable",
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
                command: b"printf '%s' \"$$\"; exit 7",
                ..Inputs::default()
            }]);

            // Then
            let (output, status, callbacks) = &results[0];
            let pid: i32 = str::from_utf8(output)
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
            command: &'a [u8],
            cwd: Option<&'a [u8]>,
            home: Option<BString>,
            shell: Option<&'a [u8]>,
            environment: Environment,
            flags: JobFlags,
            close_on_complete: bool,
        }

        /// Runs the real child and its stream, recording callbacks until the job is released.
        fn outputs<'a>(inputs: impl IntoIterator<Item = Inputs<'a>>) -> Vec<(Vec<u8>, i32, Vec<&'static str>)> {
            run_local(|| async move {
                let mut fixture = JobFixture::start().expect("job driver startup");
                let mut results = Vec::new();
                for inputs in inputs {
                    let observed = Rc::new(RefCell::new((Vec::new(), 0, Vec::new())));
                    let updated = Rc::clone(&observed);
                    let completed = Rc::clone(&observed);
                    let close_on_complete = inputs.close_on_complete;
                    let input = JobLaunch {
                        shell: ShellCommand {
                            command: inputs.command,
                            shell: inputs
                                .shell
                                .unwrap_or(b"/bin/sh"),
                            cwd: inputs.cwd,
                            home: inputs
                                .home
                                .as_ref()
                                .map(|home| home.as_slice()),
                            environment: &inputs.environment,
                            set_shell: inputs
                                .flags
                                .contains(JobFlags::DEFAULTSHELL),
                        },
                        flags: inputs.flags,
                        size: Winsize {
                            ws_row: 24,
                            ws_col: 80,
                            ws_xpixel: 0,
                            ws_ypixel: 0,
                        },
                    };
                    let update = move |job, jobs: &mut JobRegistry| {
                        let bytes = jobs
                            .take_output(job)
                            .expect("updating job exists");
                        let mut observed = updated.borrow_mut();
                        observed
                            .0
                            .extend_from_slice(&bytes);
                        observed
                            .2
                            .push("update");
                    };
                    let complete = move |job, jobs: &mut JobRegistry| {
                        let bytes = jobs
                            .take_output(job)
                            .expect("completing job exists");
                        let mut observed = completed.borrow_mut();
                        observed
                            .0
                            .extend_from_slice(&bytes);
                        observed.1 = jobs
                            .status(job)
                            .expect("completion status");
                        observed
                            .2
                            .push("complete");
                        drop(observed);
                        if close_on_complete {
                            jobs.close(job);
                            // A cancelled job drops later input, as upstream's freed bufferevent does.
                            jobs.write(job, b"late-\xff");
                        }
                    };
                    let permit = admit_launch(fixture.jobs()).expect("job admission");
                    let job = input
                        .run(fixture.jobs(), permit, JobNotifications::OUTPUT)
                        .expect("job startup");
                    let pid = child_pid(fixture.jobs(), job);
                    // Only this job's child: other tests in this process have children of their own.
                    let child = Pid::from_raw(pid.cast_signed());
                    let mut reaped = false;
                    let deadline = time::Instant::now() + Duration::from_secs(5);
                    loop {
                        fixture.dispatch_signal_turn();
                        if !reaped
                            && let Some((_, status)) = waitpid(child, WaitOptions::NOHANG).expect("child wait")
                        {
                            let status = WaitStatus::from_raw(status.as_raw());
                            if status.has_ended() {
                                assert!(
                                    fixture
                                        .io()
                                        .complete_wait(pid, status.raw())
                                );
                                reaped = true;
                            } else {
                                fixture
                                    .jobs()
                                    .child_stopped(pid, status);
                            }
                        }
                        fixture.run_job_phase();
                        let jobs = fixture.jobs();
                        while let Some(report) = jobs.take_report() {
                            let Some(step) = jobs.prepare_report(report) else {
                                continue;
                            };
                            let released = match step {
                                JobStep::Deliver(
                                    delivery @ JobDelivery::Update {
                                        job,
                                    },
                                ) => {
                                    update(job, jobs);
                                    jobs.finish_update(delivery);
                                    None
                                }
                                JobStep::Deliver(
                                    delivery @ JobDelivery::Complete {
                                        job,
                                    },
                                ) => {
                                    complete(job, jobs);
                                    finish_job_complete(jobs, delivery)
                                }
                                JobStep::Released(released) => Some(released),
                            };
                            if let Some(released) = released {
                                assert_eq!(released, job, "report releases the completed job");
                            }
                        }
                        if !jobs
                            .ids()
                            .contains(&job)
                        {
                            observed
                                .borrow_mut()
                                .2
                                .push("release");
                            break;
                        }
                        time::timeout_at(deadline, fixture.wait_for_progress())
                            .await
                            .expect("job deadline")
                            .expect("job progress");
                    }
                    drop(update);
                    drop(complete);
                    results.push(
                        Rc::try_unwrap(observed)
                            .expect("callbacks released")
                            .into_inner(),
                    );
                }
                results
            })
            .expect("job runtime")
        }

        /// The launched child's pid, as the summary reports it.
        fn child_pid(jobs: &JobRegistry, job: JobId) -> u32 {
            let position = jobs
                .ids()
                .iter()
                .position(|id| *id == job)
                .expect("launched job");
            job_summaries(jobs)
                .nth(position)
                .and_then(|summary| summary.pid)
                .expect("launched child pid")
        }

        /// Given socket and PTY jobs, when launched, then all standard descriptors retain their transport policy.
        #[test]
        fn standard_descriptors_follow_the_selected_transport() {
            // Given
            let command = b"if [ -t 0 ] && [ -t 1 ] && [ -t 2 ]; then printf pty; \
                else printf socket; fi; printf stderr >&2";
            let inputs = [JobFlags::empty(), JobFlags::SHOWSTDERR, JobFlags::PTY].map(|flags| Inputs {
                command,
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

        /// Given quoted raw command bytes, when exec runs, then arguments are literal and preserve non-UTF-8 bytes.
        #[test]
        fn argv_preserves_literal_bytes() {
            // Given
            let inputs = Inputs {
                command: b"exec /bin/sh -c 'printf \"%s\" \"$1\"' sh \"literal-'\\$\xff\"",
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
                command: b"printf '%s' \"$JOB_VALUE\"; printf stderr >&2; exit 7",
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
                command: b"printf '\\377tail'; exit 9",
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
                        // Use a shell-command receiver that does not rewrite PWD on startup.
                        command: b"import os; os.write(1, os.environb[b'PWD'] + b'\\n')",
                        shell: Some(b"/usr/bin/python3"),
                        flags: JobFlags::DEFAULTSHELL,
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

        /// Given a default-shell job, when it runs, then the child's SHELL is the shell that runs it.
        #[test]
        fn default_shell_job_exports_its_shell() {
            // Given
            let mut environment = Environment::default();
            environment.set(b"SHELL", b"/inherited", false);
            let flag_cases =
                [(JobFlags::DEFAULTSHELL, b"/bin/sh".as_slice()), (JobFlags::empty(), b"/inherited")];
            let inputs = flag_cases.map(|(flags, _)| Inputs {
                command: b"printf '%s' \"$SHELL\"",
                flags,
                environment: environment.clone(),
                ..Inputs::default()
            });
            // When
            let results = outputs(inputs);
            // Then
            for ((_, expected), (bytes, status, _)) in flag_cases
                .into_iter()
                .zip(results)
            {
                assert_eq!(bytes, expected);
                assert_eq!(status, 0);
            }
        }
    }
}
