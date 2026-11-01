use bstr::BString;
use soma_format::format_start_request::FormatStartRequest;
use soma_format::jobs::format_job::format_job_cwd;
use soma_kernel::model_key::{ClientKey, FormatJobKey};
use soma_process::job::{JobFlags, JobNotifications, JobOwner, JobReleased};
use soma_process::job_launch::{JobCommand, JobSpec};
use soma_process::job_registry::JobRequest;
use soma_server::server_io::ServerIo;

use crate::command_borrow::CommandBorrow;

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
pub fn apply_update(command: CommandBorrow<'_>, key: FormatJobKey, lines: Vec<Vec<u8>>) {
    let formats = command.formats();
    let now = jiff::Timestamp::now().as_second();
    let client = formats
        .jobs()
        .with_registry_mut(|jobs| jobs.update_output(key, lines, now));
    mark_status(command, client);
}

/// Applies the sampled tail without closing or releasing the process owner.
pub fn apply_complete(command: CommandBorrow<'_>, key: FormatJobKey, output: Vec<u8>) {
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
    mod client_status {
        use soma_kernel::client_flags::ClientFlags;

        use crate::test_fixtures::root::clients::register_test_client_with_flags;

        /// Given a client with unrelated state flags, when a format job marks its status,
        /// then only status redraw is added and an absent owner is harmless.
        #[test]
        fn status_redraw_preserves_unrelated_client_flags() {
            use crate::{format_jobs, test_fixtures};
            // Given
            let core = test_fixtures::test_core();
            let original = ClientFlags::CONTROL | ClientFlags::READ_ONLY;
            let client = register_test_client_with_flags(&core, b"job-client", original);

            // When
            format_jobs::mark_status(core.command_borrow(), None);
            format_jobs::mark_status(core.command_borrow(), Some(client));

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
        use soma_kernel::model_key::ClientKey;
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
