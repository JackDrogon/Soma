use bstr::BString;
use soma_format::format_start_request::FormatStartRequest;
use soma_format::jobs::format_job::{format_job_closed_for_key, format_job_cwd};
use soma_id::identity::JobId;
use soma_id::model_key::ClientKey;
use soma_job::job::{JobDelivery, JobFlags, JobNotifications, JobStep};
use soma_job::job_registry;
use soma_job::job_registry::JobRequest;
use soma_job::job_session::JobReport;
use soma_server::job_launch::JobSpec;
use soma_server::server_io::ServerIo;

use crate::command_borrow::CommandBorrow;

/// Starts format-job processes and routes their reports using the cache's own process identities.
pub struct FormatJobs<'command> {
    command: CommandBorrow<'command>,
}

impl<'command> FormatJobs<'command> {
    /// Borrows the command services for one synchronous format-job pass.
    pub fn new(command: CommandBorrow<'command>) -> Self {
        Self {
            command,
        }
    }

    /// Launches only the ticket still held by its cache owner, at the original FIFO drain point.
    /// Failed admission caches the original diagnostic before closing the cache owner.
    pub fn start(&self, request: FormatStartRequest, io: &mut ServerIo<'_>) {
        let formats = self
            .command
            .formats();
        let Some((expanded, client)) = formats
            .jobs()
            .with_registry(|jobs| jobs.prepare_start(request.job, request.id))
        else {
            return;
        };
        // Home remains lazy: only missing startup/session/client cwd reaches the role's cached resolver.
        let cwd = match format_job_cwd(formats, client) {
            Some(cwd) => cwd,
            None => {
                let clients = self
                    .command
                    .clients();
                clients
                    .home()
                    .get()
                    .unwrap_or_else(|| BString::from(b"/"))
            }
        };
        let job = io.run_job(
            self.command
                .server(),
            JobSpec {
                cwd: Some(&cwd),
                flags: JobFlags::NOWAIT,
                ..JobSpec::new(expanded.payload())
            },
            JobNotifications::OUTPUT,
        );
        let is_accepted = formats
            .jobs()
            .with_registry_mut(|jobs| jobs.accept_start(request.job, request.id, job));
        match job {
            Some(job) if !is_accepted => formats
                .job_requests()
                .enqueue(JobRequest::Close(job), formats.pending()),
            None => format_job_closed_for_key(formats, request.job),
            Some(_) => {}
        }
    }

    /// Applies a job-pass report, delivering buffered output before process and cache-owner release.
    /// Awaited and unsubscribed jobs still finish here, but have no format cache to notify.
    pub fn report(&self, io: &ServerIo<'_>, report: JobReport) {
        let Some(step) = io.with_jobs(|jobs| jobs.prepare_report(report)) else {
            return;
        };
        let formats = self
            .command
            .formats();
        // Callbacks may re-enter jobs; preparation, sampling and finalization borrow separately.
        match step {
            JobStep::Deliver(
                delivery @ JobDelivery::Update {
                    job,
                },
            ) => {
                if let Some(key) = formats
                    .jobs()
                    .with_registry(|jobs| jobs.key_for_job(job))
                {
                    let lines = io.with_jobs(|jobs| {
                        jobs.take_lines(job)
                            .unwrap_or_default()
                    });
                    let now = jiff::Timestamp::now().as_second();
                    let client = formats
                        .jobs()
                        .with_registry_mut(|jobs| jobs.update_output(key, lines, now));
                    self.mark_status(client);
                }
                io.with_jobs(|jobs| jobs.finish_update(delivery));
            }
            JobStep::Deliver(
                delivery @ JobDelivery::Complete {
                    job,
                },
            ) => {
                if let Some(key) = formats
                    .jobs()
                    .with_registry(|jobs| jobs.key_for_job(job))
                {
                    let output = io.with_jobs(|jobs| {
                        jobs.take_output(job)
                            .unwrap_or_default()
                    });
                    let client = formats
                        .jobs()
                        .with_registry_mut(|jobs| jobs.complete_output(key, output));
                    self.mark_status(client);
                }
                if let Some(released) = io.with_jobs(|jobs| job_registry::finish_job_complete(jobs, delivery)) {
                    self.close(released);
                }
            }
            JobStep::Released(job) => self.close(job),
        }
    }

    /// Re-resolves release ownership after callbacks, including caches already detached for retirement.
    fn close(&self, job: JobId) {
        let formats = self
            .command
            .formats();
        if let Some(key) = formats
            .jobs()
            .with_registry(|jobs| jobs.key_for_job(job))
        {
            format_job_closed_for_key(formats, key);
        }
    }

    /// Missing clients need no redraw; the cache and client stores are never borrowed together here.
    fn mark_status(&self, client: Option<ClientKey>) {
        if let Some(client) = client {
            self.command
                .clients()
                .with_clients_mut(|clients| {
                    if let Some(client) = clients.client_mut(client) {
                        client.request_status_redraw();
                    }
                });
        }
    }
}

#[cfg(test)]
mod tests {
    mod report_dispatch {
        use std::cell::{Cell, RefCell};
        use std::env;
        use std::rc::Rc;
        use std::time::Duration;

        use bstr::BString;
        use rustix::process::{self, Pid, WaitOptions};
        use soma_client::client_flags::ClientFlags;
        use soma_format::format_start_request::FormatStartRequest;
        use soma_format::format_tree::{FormatFlags, FormatTree};
        use soma_format::jobs::cache_identity::FormatTag;
        use soma_id::identity::JobId;
        use soma_id::model_key::{ClientKey, FormatJobKey};
        use soma_job::job::JobNotifications;
        use soma_job::job_registry;
        use soma_job::job_registry::{JobRegistry, JobRequest};
        use soma_job::job_session::JobReport;
        use soma_resource::io::Io;
        use soma_runtime::fd::ReactorOpener;
        use soma_server::job_launch::JobSpec;
        use soma_server::server_io::ServerIo;
        use soma_test_harness::child_test::run_isolated_child;
        use soma_test_harness::local_runtime as time;
        use soma_test_harness::local_runtime::run_local;
        use soma_turn::scheduler::{Phase, Scheduler};

        use crate::format_jobs::FormatJobs;
        use crate::test_fixtures;
        use crate::test_fixtures::CommandOwner;
        use crate::test_fixtures::root::clients::register_test_client_with_flags;

        /// Exercises the public cache and job APIs without exposing either registry's private state.
        struct ReportFixture {
            core: CommandOwner,
            client: ClientKey,
            // Jobs and the test reaper share this resource table; no signal receiver is needed.
            resources: Rc<Io>,
            jobs: RefCell<JobRegistry>,
            scheduler: Scheduler,
            turn_requested: Cell<bool>,
        }

        impl ReportFixture {
            /// Keeps process work local to the test's cache and resource table.
            fn new() -> Self {
                let core = test_fixtures::test_core();
                let client = register_test_client_with_flags(
                    &core,
                    b"format-reports",
                    ClientFlags::CONTROL | ClientFlags::READ_ONLY,
                );
                let resources = Rc::new(Io::new(&ReactorOpener));
                let scheduler = Scheduler::new(1);
                let jobs = JobRegistry::new(Rc::clone(&resources), scheduler.spawner(), Phase::new(0));
                Self {
                    core,
                    client,
                    resources,
                    jobs: RefCell::new(jobs),
                    scheduler,
                    turn_requested: Cell::new(false),
                }
            }

            fn io(&self) -> ServerIo<'_> {
                ServerIo::new(&self.jobs, &self.turn_requested)
            }

            /// Observes cached output through the same expansion path that schedules jobs.
            fn expand(&self, expression: &[u8], flags: FormatFlags) -> BString {
                let formats = self
                    .core
                    .format_borrow();
                let mut tree = FormatTree::new(formats, Some(self.client), None, FormatTag::None, flags);
                tree.expand(expression)
            }

            /// Takes the sole start ticket without launching its process yet.
            fn queue(&self, expression: &[u8]) -> FormatStartRequest {
                assert_eq!(self.expand(expression, FormatFlags::STATUS), b"");
                let formats = self
                    .core
                    .format_borrow();
                let starts = formats.starts();
                let mut remaining = starts.turn_cutoff(64);
                assert_eq!(remaining, 1);
                starts
                    .pop_before_cutoff(&mut remaining)
                    .unwrap()
            }

            /// Starts one cache-owned process and checks that its identity is already routable.
            fn start(&self, expression: &[u8]) -> (FormatJobKey, JobId) {
                let request = self.queue(expression);
                FormatJobs::new(
                    self.core
                        .command_borrow(),
                )
                .start(request, &mut self.io());
                let ids = self
                    .io()
                    .with_jobs(|jobs| jobs.ids());
                let [job] = ids[..] else {
                    panic!("expected one format process, got {ids:?}");
                };
                let formats = self
                    .core
                    .format_borrow();
                assert_eq!(
                    formats
                        .jobs()
                        .with_registry(|jobs| jobs.key_for_job(job)),
                    Some(request.job)
                );
                (request.job, job)
            }

            /// Reaps only this fixture's short-lived child, before its completion can be dispatched.
            async fn reap(&self, job: JobId) {
                let pid = self
                    .io()
                    .with_jobs(|jobs| job_registry::job_summaries(jobs).find_map(|summary| summary.pid))
                    .unwrap();
                time::timeout(Duration::from_secs(2), async {
                    loop {
                        if let Some((_, status)) =
                            process::waitpid(Pid::from_raw(pid as i32), WaitOptions::NOHANG).unwrap()
                        {
                            assert!(
                                self.resources
                                    .complete_wait(pid, status.as_raw())
                            );
                            return;
                        }
                        time::sleep(Duration::from_millis(1)).await;
                    }
                })
                .await
                .expect("format child exits within the test deadline");
                assert!(
                    self.io()
                        .with_jobs(|jobs| jobs
                            .ids()
                            .contains(&job))
                );
            }

            /// Leaves each report undispatched so tests can observe the boundary before and after it.
            async fn next_report(&mut self) -> JobReport {
                time::timeout(Duration::from_secs(2), async {
                    loop {
                        self.scheduler
                            .begin_turn();
                        self.scheduler
                            .drain(Phase::new(0), 64);
                        if let Some(report) = self
                            .io()
                            .with_jobs(|jobs| jobs.take_report())
                        {
                            return report;
                        }
                        time::sleep(Duration::from_millis(1)).await;
                    }
                })
                .await
                .expect("format job reports within the test deadline")
            }
        }

        #[test]
        fn output_reports_deliver_lines_then_tail_and_release_the_process() {
            if env::var_os("SOMA_FORMAT_REPORT_CHILD").is_none() {
                run_isolated_child(
                    "SOMA_FORMAT_REPORT_CHILD",
                    "format_jobs::tests::report_dispatch::output_reports_deliver_lines_then_tail_and_release_the_process",
                );
                return;
            }
            run_local(|| async {
                let mut fixture = ReportFixture::new();
                let expression = b"#(printf 'first\\nsecond\\ntail')";
                let (key, job) = fixture.start(expression);
                fixture
                    .reap(job)
                    .await;
                let mut was_updated = false;
                loop {
                    let report = fixture
                        .next_report()
                        .await;
                    FormatJobs::new(
                        fixture
                            .core
                            .command_borrow(),
                    )
                    .report(&fixture.io(), report);
                    match report {
                        JobReport::Output(id) => {
                            assert_eq!(id, job);
                            assert_eq!(fixture.expand(expression, FormatFlags::empty()), b"second");
                            let formats = fixture
                                .core
                                .format_borrow();
                            assert_eq!(
                                formats
                                    .jobs()
                                    .with_registry(|jobs| jobs.key_for_job(job)),
                                Some(key)
                            );
                            was_updated = true;
                        }
                        JobReport::Finished(id) => {
                            assert_eq!(id, job);
                            break;
                        }
                        JobReport::Ended(_) | JobReport::Reaped(_, _) => {}
                        JobReport::Cancelled(_) => panic!("format process should complete, not cancel"),
                    }
                }
                assert!(was_updated, "output must be delivered before completion");
                assert_eq!(fixture.expand(expression, FormatFlags::empty()), b"tail");
                assert!(
                    fixture
                        .io()
                        .with_jobs(|jobs| jobs.is_empty())
                );
                let formats = fixture
                    .core
                    .format_borrow();
                assert_eq!(
                    formats
                        .jobs()
                        .with_registry(|jobs| jobs.key_for_job(job)),
                    None
                );
                let flags = fixture
                    .core
                    .client_borrow()
                    .with_clients(|clients| {
                        clients
                            .client(fixture.client)
                            .unwrap()
                            .flags()
                    });
                assert_eq!(flags, ClientFlags::CONTROL | ClientFlags::READ_ONLY | ClientFlags::REDRAW_STATUS);
            })
            .unwrap();
        }

        #[test]
        fn released_process_queues_its_restart_only_once() {
            if env::var_os("SOMA_FORMAT_REPORT_CHILD").is_none() {
                run_isolated_child(
                    "SOMA_FORMAT_REPORT_CHILD",
                    "format_jobs::tests::report_dispatch::released_process_queues_its_restart_only_once",
                );
                return;
            }
            run_local(|| async {
                let fixture = ReportFixture::new();
                let expression = b"#(exit 0)";
                let (key, job) = fixture.start(expression);
                fixture
                    .reap(job)
                    .await;
                assert_eq!(fixture.expand(expression, FormatFlags::FORCE), b"");
                fixture
                    .io()
                    .with_jobs(|jobs| job_registry::apply_job_request(jobs, JobRequest::Close(job)));
                let report = fixture
                    .io()
                    .with_jobs(|jobs| jobs.take_report())
                    .unwrap();
                assert_eq!(report, JobReport::Cancelled(job));
                let formats = fixture
                    .core
                    .format_borrow();
                assert!(
                    !formats
                        .starts()
                        .has_pending()
                );
                let format_jobs = FormatJobs::new(
                    fixture
                        .core
                        .command_borrow(),
                );
                format_jobs.report(&fixture.io(), report);
                assert!(
                    fixture
                        .io()
                        .with_jobs(|jobs| jobs.is_empty())
                );
                assert_eq!(
                    formats
                        .jobs()
                        .with_registry(|jobs| jobs.key_for_job(job)),
                    None
                );
                format_jobs.report(&fixture.io(), report);
                let mut remaining = formats
                    .starts()
                    .turn_cutoff(64);
                assert_eq!(remaining, 1, "stale release must not queue a second restart");
                let restart = formats
                    .starts()
                    .pop_before_cutoff(&mut remaining)
                    .unwrap();
                assert_eq!(restart.job, key);
                assert!(
                    formats
                        .jobs()
                        .with_registry(|jobs| {
                            jobs.prepare_start(restart.job, restart.id)
                                .is_some()
                        })
                );
            })
            .unwrap();
        }

        #[test]
        fn ownerless_reports_leave_format_cache_and_output_untouched() {
            if env::var_os("SOMA_FORMAT_REPORT_CHILD").is_none() {
                run_isolated_child(
                    "SOMA_FORMAT_REPORT_CHILD",
                    "format_jobs::tests::report_dispatch::ownerless_reports_leave_format_cache_and_output_untouched",
                );
                return;
            }
            run_local(|| async {
                let mut fixture = ReportFixture::new();
                let request = fixture.queue(b"#(printf cache)");
                let job = fixture
                    .io()
                    .run_job(
                        fixture
                            .core
                            .server_borrow(),
                        JobSpec::new(b"printf 'unowned\\n'"),
                        JobNotifications::OUTPUT,
                    )
                    .unwrap();
                fixture
                    .reap(job)
                    .await;
                let mut was_updated = false;
                loop {
                    let report = fixture
                        .next_report()
                        .await;
                    FormatJobs::new(
                        fixture
                            .core
                            .command_borrow(),
                    )
                    .report(&fixture.io(), report);
                    match report {
                        JobReport::Output(id) => {
                            assert_eq!(id, job);
                            assert_eq!(
                                fixture
                                    .io()
                                    .with_jobs(|jobs| jobs.take_lines(job)),
                                Some(vec![b"unowned".to_vec()])
                            );
                            was_updated = true;
                        }
                        JobReport::Finished(_) => break,
                        JobReport::Ended(_) | JobReport::Reaped(_, _) => {}
                        JobReport::Cancelled(_) => panic!("ownerless process should complete, not cancel"),
                    }
                }
                assert!(was_updated);
                assert!(
                    fixture
                        .io()
                        .with_jobs(|jobs| jobs.is_empty())
                );
                assert_eq!(fixture.expand(b"#(printf cache)", FormatFlags::empty()), b"");
                let formats = fixture
                    .core
                    .format_borrow();
                assert!(
                    formats
                        .jobs()
                        .with_registry(|jobs| {
                            jobs.prepare_start(request.job, request.id)
                                .is_some()
                        })
                );
                assert_eq!(
                    formats
                        .jobs()
                        .with_registry(|jobs| jobs
                            .format_job_keys_all()
                            .count()),
                    1
                );
            })
            .unwrap();
        }

        #[test]
        fn failed_start_caches_diagnostic_and_leaves_an_idle_owner() {
            run_local(|| async {
                let fixture = ReportFixture::new();
                let expression = b"#(printf failed)";
                let request = fixture.queue(expression);
                fixture
                    .io()
                    .with_jobs(job_registry::job_kill_all);
                FormatJobs::new(
                    fixture
                        .core
                        .command_borrow(),
                )
                .start(request, &mut fixture.io());
                assert!(
                    fixture
                        .io()
                        .with_jobs(|jobs| jobs.is_empty())
                );
                assert_eq!(fixture.expand(expression, FormatFlags::FORCE), b"<'printf failed' didn't start>");
                let formats = fixture
                    .core
                    .format_borrow();
                let mut remaining = formats
                    .starts()
                    .turn_cutoff(64);
                assert_eq!(remaining, 1, "an idle owner accepts a new start ticket");
                let retry = formats
                    .starts()
                    .pop_before_cutoff(&mut remaining)
                    .unwrap();
                assert_eq!(retry.job, request.job);
                assert_ne!(retry.id, request.id);
                assert!(
                    formats
                        .jobs()
                        .with_registry(|jobs| {
                            jobs.prepare_start(retry.job, retry.id)
                                .is_some()
                        })
                );
                FormatTree::forget_client(formats, fixture.client);
                assert_eq!(
                    formats
                        .jobs()
                        .with_registry(|jobs| jobs
                            .format_job_keys_all()
                            .count()),
                    0
                );
            })
            .unwrap();
        }

        #[test]
        fn failed_start_during_shutdown_releases_the_cache_owner() {
            run_local(|| async {
                let fixture = ReportFixture::new();
                let request = fixture.queue(b"#(printf failed)");
                fixture
                    .core
                    .begin_shutdown();
                fixture
                    .io()
                    .with_jobs(job_registry::job_kill_all);
                FormatJobs::new(
                    fixture
                        .core
                        .command_borrow(),
                )
                .start(request, &mut fixture.io());
                assert!(
                    fixture
                        .io()
                        .with_jobs(|jobs| jobs.is_empty())
                );
                let formats = fixture
                    .core
                    .format_borrow();
                assert_eq!(
                    formats
                        .jobs()
                        .with_registry(|jobs| jobs
                            .format_job_keys_all()
                            .count()),
                    0
                );
            })
            .unwrap();
        }
    }

    mod client_status {
        use soma_client::client_flags::ClientFlags;

        use crate::test_fixtures::root::clients::register_test_client_with_flags;

        /// Given a client with unrelated state flags, when a format job marks its status,
        /// then only status redraw is added and an absent owner is harmless.
        #[test]
        fn status_redraw_preserves_unrelated_client_flags() {
            use crate::format_jobs::FormatJobs;
            use crate::test_fixtures;
            // Given
            let core = test_fixtures::test_core();
            let original = ClientFlags::CONTROL | ClientFlags::READ_ONLY;
            let client = register_test_client_with_flags(&core, b"job-client", original);

            // When
            let jobs = FormatJobs::new(core.command_borrow());
            jobs.mark_status(None);
            jobs.mark_status(Some(client));

            // Then
            let flags = core
                .client_borrow()
                .with_clients(|clients| {
                    clients
                        .client(client)
                        .unwrap()
                        .flags()
                });
            assert_eq!(flags, original | ClientFlags::REDRAW_STATUS, "{flags:?}");
        }
    }

    mod cwd_selection {
        use std::cell::Cell;

        use bstr::BString;
        use soma_format::format_borrow::FormatBorrow;
        use soma_format::jobs;
        use soma_id::model_key::ClientKey;
        use soma_test_harness::local_runtime::run_local as run_role;

        use crate::test_fixtures::IoFixture;
        use crate::test_fixtures::root::clients::register_test_client;
        use crate::test_fixtures::root::identify_cwd;

        struct HomeRead<'a> {
            input: FormatBorrow<'a>,
            value: Option<&'static [u8]>,
            calls: Cell<usize>,
        }

        impl HomeRead<'_> {
            fn home(&self) -> Option<BString> {
                self.input
                    .clients()
                    .with_clients_mut(|_| {});
                let mux = self
                    .input
                    .mux()
                    .mux();
                let models = mux
                    .registry()
                    .borrow_mut();
                drop(models);
                self.calls
                    .set(
                        self.calls
                            .get()
                            + 1,
                    );
                self.value
                    .map(BString::from)
            }
        }

        fn format_job_cwd(input: FormatBorrow<'_>, home: &HomeRead<'_>, client: Option<ClientKey>) -> BString {
            match jobs::format_job::format_job_cwd(input, client) {
                Some(cwd) => cwd,
                None => home
                    .home()
                    .unwrap_or_else(|| BString::from(b"/")),
            }
        }

        #[test]
        fn startup_cwd_has_priority_only_before_config_finishes() {
            use crate::{configuration, test_fixtures};
            run_role(|| async {
                let owner = test_fixtures::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = IoFixture::start(owner).unwrap();
                {
                    let startup = register_test_client(core, b"startup");
                    let owner = register_test_client(core, b"owner");
                    identify_cwd(core, &mut driver, startup, b"/");
                    identify_cwd(core, &mut driver, owner, b"/bin");
                    core.mux_borrow()
                        .globals()
                        .set_cfg_client(Some(startup));
                    let input = core.format_borrow();
                    let home = HomeRead {
                        input,
                        value: Some(b"/home"),
                        calls: Cell::new(0),
                    };
                    assert_eq!(format_job_cwd(input, &home, Some(owner)), BString::from(b"/"));
                    assert!(configuration::startup::finish_startup(core.command_borrow()));
                    assert_eq!(format_job_cwd(input, &home, Some(owner)), BString::from(b"/bin"));
                    assert_eq!(
                        home.calls
                            .get(),
                        0
                    );
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }
}
