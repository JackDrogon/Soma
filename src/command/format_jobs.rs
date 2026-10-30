use bstr::BString;

use crate::command::CommandBorrow;
use crate::format::FormatStartRequest;
use crate::format::jobs::format_job_cwd;
use crate::kernel::model_key::{ClientKey, FormatJobKey};
use crate::process::{JobCommand, JobFlags, JobNotifications, JobOwner, JobReleased, JobRequest, JobSpec};
use crate::server::ServerIo;

/// Launches only the ticket still held by its cache owner, at the original FIFO drain point.
/// Failed admission caches the original diagnostic before returning the separate owner release fact.
pub fn start(
    command: CommandBorrow<'_>,
    request: FormatStartRequest,
    io: &mut ServerIo<'_>,
) -> Option<JobReleased> {
    let formats = command.formats();
    let (expanded, client) = formats
        .jobs()
        .with_registry(|jobs| jobs.prepare_start(request.job, request.id))?;
    // Home remains lazy: only missing startup/session/client cwd reaches the role's cached resolver.
    let cwd = match format_job_cwd(formats, client) {
        Some(cwd) => cwd,
        None => {
            let clients = command.clients();
            clients
                .home()
                .get()
                .unwrap_or_else(|| BString::from(b"/"))
        }
    };
    let started = io.run_job(
        command.server(),
        JobSpec {
            owner: JobOwner::FormatJob(request.job),
            cwd: Some(&cwd),
            flags: JobFlags::NOWAIT,
            ..JobSpec::new(JobCommand::Shell(expanded.payload()))
        },
        JobNotifications::OUTPUT,
    );
    let job = started
        .as_ref()
        .ok()
        .copied();
    let accepted = formats
        .jobs()
        .with_registry_mut(|jobs| jobs.accept_start(request.job, request.id, job));
    if !accepted && let Some(job) = job {
        let mux = command.mux();
        mux.process()
            .enqueue_job_request(JobRequest::Close(job), mux.pending_work());
    }
    started.err()
}

/// Applies sampled lines before requesting a client redraw outside the cache borrow.
pub(crate) fn apply_update(command: CommandBorrow<'_>, key: FormatJobKey, lines: Vec<Vec<u8>>) {
    let formats = command.formats();
    let now = jiff::Timestamp::now().as_second();
    let client = formats
        .jobs()
        .with_registry_mut(|jobs| jobs.update_output(key, lines, now));
    mark_status(command, client);
}

/// Applies the sampled tail without closing or releasing the process owner.
pub(crate) fn apply_complete(command: CommandBorrow<'_>, key: FormatJobKey, output: Vec<u8>) {
    let formats = command.formats();
    let client = formats
        .jobs()
        .with_registry_mut(|jobs| jobs.complete_output(key, output));
    mark_status(command, client);
}

/// Missing clients need no redraw; the cache and client stores are never borrowed together here.
pub(crate) fn mark_status(command: CommandBorrow<'_>, client: Option<ClientKey>) {
    if let Some(client) = client {
        command
            .clients()
            .with_clients_mut(|clients| {
                if let Some(client) = clients.client_mut(client) {
                    client.request_status_redraw();
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use crate::command::test_support::CommandFixture;
    use crate::command::test_support::{IoFixture, run_role};
    use crate::format::FormatTag;
    use crate::format::test_support as F;
    use crate::kernel::model_key::FormatJobKey;
    use crate::process::JobOwner;
    use std::time::Duration;
    use tokio::time::timeout;

    fn format_job_update(core: &CommandFixture, lines: Vec<Vec<u8>>, key: FormatJobKey) {
        crate::command::format_jobs::apply_update(core.command_borrow(), key, lines);
    }

    fn format_job_complete(core: &CommandFixture, output: Vec<u8>, key: FormatJobKey) {
        crate::command::format_jobs::apply_complete(core.command_borrow(), key, output);
    }

    fn retire_format_job(core: &CommandFixture, key: FormatJobKey) {
        F::format_job::retire_format_job(core.format_borrow(), key);
    }

    mod client_status {
        use crate::command::test_support::root::clients::register_test_client_with_flags;
        use crate::kernel::client_flags::ClientFlags;

        /// Given a client with unrelated state flags, when a format job marks its status,
        /// then only status redraw is added and an absent owner is harmless.
        #[test]
        fn status_redraw_preserves_unrelated_client_flags() {
            // Given
            let core = crate::command::test_support::test_core();
            let original = ClientFlags::CONTROL | ClientFlags::READ_ONLY;
            let client = register_test_client_with_flags(&core, b"job-client", original);

            // When
            crate::command::format_jobs::mark_status(core.command_borrow(), None);
            crate::command::format_jobs::mark_status(core.command_borrow(), Some(client));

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
        use super::F;
        use crate::command::test_support::root::clients::register_test_client;
        use crate::command::test_support::root::identify_cwd;
        use crate::command::test_support::{IoFixture, run_role};
        use crate::format::FormatBorrow;
        use crate::kernel::model_key::ClientKey;
        use bstr::BString;
        use std::cell::Cell;

        struct HomeRead<'a> {
            input: FormatBorrow<'a>,
            value: Option<&'static [u8]>,
            calls: Cell<usize>,
        }

        impl HomeRead<'_> {
            fn home(&self) -> Option<BString> {
                F::format_borrow::with_clients_mut(self.input, |_| {});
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
            match crate::format::jobs::format_job_cwd(input, client) {
                Some(cwd) => cwd,
                None => home
                    .home()
                    .unwrap_or_else(|| BString::from(b"/")),
            }
        }

        #[test]
        fn startup_cwd_has_priority_only_before_config_finishes() {
            run_role(|| async {
                let owner = crate::command::test_support::test_core();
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
                    assert!(crate::command::configuration::finish_startup(core.command_borrow()));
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

    mod lifecycle_witness {
        use super::*;
        use crate::command::test_support::root::clients::register_test_client;
        use crate::format::{FormatFlags, FormatTree};
        use crate::kernel::client_flags::ClientFlags;
        use crate::process::job_kill_all;

        // Production reads wall seconds internally; discard only samples that straddle a second boundary.
        fn sample_within_one_wall_second<T>(mut sample: impl FnMut(i64) -> T) -> T {
            for _ in 0..16 {
                let now = jiff::Timestamp::now().as_second();
                let observed = sample(now);
                if jiff::Timestamp::now().as_second() == now {
                    return observed;
                }
            }
            panic!("could not sample format behaviour within one wall-clock second");
        }

        /// C format.c:328 replaces the last complete line even when same-second status redraw is throttled.
        #[test]
        fn same_second_update_changes_output_without_redrawing_status() {
            run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = IoFixture::start(owner).unwrap();
                {
                    let client = register_test_client(core, b"throttled-client");
                    let key = F::insert_idle_job(core.format_borrow());
                    let (output, updated, last, flags, sampled) = sample_within_one_wall_second(|now| {
                        core.client_borrow()
                            .with_clients_mut(|clients| {
                                clients
                                    .client_mut(client)
                                    .unwrap()
                                    .apply_flags(ClientFlags::READ_ONLY, ClientFlags::REDRAW_STATUS);
                            });
                        core.format_borrow()
                            .jobs()
                            .with_registry_mut(|jobs| {
                                let job = F::format_job_registry::format_job_mut(jobs, key).unwrap();
                                F::format_job::set_client(job, Some(client));
                                F::format_job::set_status(job, true);
                                F::format_job::set_last(job, now);
                            });
                        format_job_update(core, vec![b"old".to_vec(), b"newest\xff".to_vec()], key);
                        let (output, updated, last) = core
                            .format_borrow()
                            .jobs()
                            .with_registry(|jobs| {
                                let job = F::format_job_registry::format_job(jobs, key).unwrap();
                                (
                                    F::format_job::out(job)
                                        .as_ref()
                                        .unwrap()
                                        .payload()
                                        .to_vec(),
                                    F::format_job::updated(job),
                                    F::format_job::last(job),
                                )
                            });
                        let flags = core
                            .client_borrow()
                            .with_clients(|clients| {
                                clients
                                    .client(client)
                                    .unwrap()
                                    .flags()
                            });
                        (output, updated, last, flags, now)
                    });
                    assert_eq!(output, b"newest\xff");
                    assert!(updated);
                    assert_eq!(last, sampled);
                    assert_eq!(flags, ClientFlags::READ_ONLY);
                    retire_format_job(core, key);
                }
                timeout(Duration::from_secs(3), driver.shutdown())
                    .await
                    .unwrap()
                    .unwrap();
            })
            .unwrap();
        }

        /// C format.c:437 caches a failed start without freeing its format cache owner or pinning its client.
        #[test]
        fn failed_start_release_keeps_one_idle_cache_owner_until_retirement() {
            run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = IoFixture::start(owner).unwrap();
                let formats = core.format_borrow();
                let client = {
                    let mut io = driver.io_context();
                    let client = register_test_client(core, b"failed-start");
                    let mut tree =
                        FormatTree::new(formats, Some(client), None, FormatTag::None, FormatFlags::empty());
                    assert_eq!(tree.expand(b"#(printf failed)"), b"");
                    drop(tree);
                    job_kill_all(
                        io.process_io()
                            .jobs_mut(),
                    );
                    client
                };
                let mut starts = driver.format_start_turn_cutoff();
                let request = driver
                    .pop_format_start(&mut starts)
                    .unwrap();
                assert_eq!(starts, 0);
                let mut io = driver.io_context();
                let released =
                    crate::command::format_jobs::start(core.command_borrow(), request, &mut io).unwrap();
                assert!(matches!(released.owner(), JobOwner::FormatJob(key) if key == request.job));
                assert!(
                    io.process_io()
                        .jobs()
                        .is_empty()
                );
                crate::command::jobs::release(core.command_borrow(), released);
                formats
                    .jobs()
                    .with_registry(|jobs| {
                        assert_eq!(
                            jobs.format_job_keys_all()
                                .count(),
                            1
                        );
                        let job = F::format_job_registry::format_job(jobs, request.job).unwrap();
                        assert!(F::format_job::is_idle(job));
                        assert_eq!(
                            F::format_job::out(job)
                                .as_ref()
                                .unwrap()
                                .payload(),
                            b"<'printf failed' didn't start>"
                        );
                    });
                assert_eq!(
                    core.client_borrow()
                        .with_clients(|clients| clients.client_pins(client)),
                    Some(1)
                );
                retire_format_job(core, request.job);
                assert_eq!(
                    formats
                        .jobs()
                        .with_registry(|jobs| jobs
                            .format_job_keys_all()
                            .count()),
                    0
                );
                timeout(Duration::from_secs(3), driver.shutdown())
                    .await
                    .unwrap()
                    .unwrap();
            })
            .unwrap();
        }
    }

    #[test]
    fn sampled_output_preserves_line_tail_and_redraw_rules() {
        use crate::command::test_support::root::clients::register_test_client_with_flags;
        use crate::kernel::client_flags::ClientFlags;

        let core = crate::command::test_support::test_core();
        let client = register_test_client_with_flags(&core, b"job-client", ClientFlags::CONTROL);
        let key = F::insert_idle_job(core.format_borrow());
        core.format_borrow()
            .jobs()
            .with_registry_mut(|jobs| {
                let job = F::format_job_registry::format_job_mut(jobs, key).unwrap();
                F::format_job::set_client(job, Some(client));
                F::format_job::set_status(job, true);
            });
        run_role(|| async move {
            let root = core.shared_state();
            let mut driver = IoFixture::start(core).expect("failed to start sampled output driver");
            let core = root.as_ref();
            {
                let formats = core.format_borrow();
                let clients = core.client_borrow();
                format_job_update(core, Vec::new(), key);
                formats
                    .jobs()
                    .with_registry(|jobs| {
                        let job = F::format_job_registry::format_job(jobs, key).unwrap();
                        assert!(!F::format_job::updated(job));
                        assert!(F::format_job::out(job).is_none());
                        assert_eq!(F::format_job::last(job), 0);
                    });
                format_job_update(core, vec![b"older".to_vec(), b"newest\xff\0suffix".to_vec()], key);
                formats
                    .jobs()
                    .with_registry(|jobs| {
                        let job = F::format_job_registry::format_job(jobs, key).unwrap();
                        assert!(F::format_job::updated(job));
                        assert_eq!(
                            F::format_job::out(job)
                                .as_ref()
                                .unwrap()
                                .payload(),
                            b"newest\xff\0suffix"
                        );
                        assert_ne!(F::format_job::last(job), 0);
                    });
                clients.with_clients(|clients| {
                    let client = clients
                        .client(client)
                        .unwrap();
                    assert_eq!(client.flags(), ClientFlags::CONTROL | ClientFlags::REDRAW_STATUS);
                });
                for tail in [Vec::new(), b"\0ignored".to_vec()] {
                    clients.with_clients_mut(|clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .apply_flags(ClientFlags::empty(), ClientFlags::REDRAW_STATUS);
                    });
                    formats
                        .jobs()
                        .with_registry_mut(|jobs| {
                            F::format_job::set_status(
                                F::format_job_registry::format_job_mut(jobs, key).unwrap(),
                                true,
                            )
                        });
                    format_job_complete(core, tail, key);
                    formats
                        .jobs()
                        .with_registry(|jobs| {
                            let job = F::format_job_registry::format_job(jobs, key).unwrap();
                            assert_eq!(
                                F::format_job::out(job)
                                    .as_ref()
                                    .unwrap()
                                    .payload(),
                                b"newest\xff\0suffix"
                            );
                            assert!(!F::format_job::status(job));
                        });
                    clients.with_clients(|clients| {
                        let client = clients
                            .client(client)
                            .unwrap();
                        assert_eq!(client.flags(), ClientFlags::CONTROL | ClientFlags::REDRAW_STATUS);
                    });
                }
                format_job_complete(core, b"tail\xff".to_vec(), key);
                formats
                    .jobs()
                    .with_registry(|jobs| {
                        let job = F::format_job_registry::format_job(jobs, key).unwrap();
                        assert_eq!(
                            F::format_job::out(job)
                                .as_ref()
                                .unwrap()
                                .payload(),
                            b"tail\xff"
                        );
                    });
                formats
                    .jobs()
                    .with_registry_mut(|jobs| {
                        F::format_job::set_updated(
                            F::format_job_registry::format_job_mut(jobs, key).unwrap(),
                            false,
                        )
                    });
                format_job_complete(core, Vec::new(), key);
                formats
                    .jobs()
                    .with_registry(|jobs| {
                        let job = F::format_job_registry::format_job(jobs, key).unwrap();
                        assert_eq!(
                            F::format_job::out(job)
                                .as_ref()
                                .unwrap()
                                .payload(),
                            b""
                        );
                    });
                retire_format_job(core, key);
                format_job_update(core, vec![b"late".to_vec()], key);
                format_job_complete(core, b"late".to_vec(), key);
            }
            timeout(Duration::from_secs(3), driver.shutdown())
                .await
                .expect("sampled output shutdown exceeded test deadline")
                .expect("sampled output shutdown failed");
        })
        .expect("failed to create sampled output runtime");
    }
}
