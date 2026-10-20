use super::FormatJobScope;
use super::format_job_registry::{ClosedAction, RetireAction};
use crate::client::client_state::ClientState;
use crate::format::{FormatBorrow, StartRequestId};
use crate::kernel::identity::JobId;
use crate::kernel::model_key::{ClientKey, FormatJobKey};
use crate::process::JobRequest;
use bstr::BString;
use std::sync::Arc;

/// Registry-owned cache for one tmux `#(command)` expansion, mirroring `struct format_job`.
/// Outlives individual trees; client scope, tag and original command identify its indexed entry.
/// Retirement detaches the index before a running process releases this owner.
pub struct FormatJob {
    client: Option<ClientKey>,
    command: OwnedFormatBytes,
    expanded: OwnedFormatBytes,
    last: i64,
    out: Option<OwnedFormatBytes>,
    updated: bool,
    status: bool,
    state: FormatJobState,
}

/// Lifecycle of a cached command's queued start or process handle.
/// Restart waits for close completion; a retiring owner remains until its process is released.
pub(super) enum FormatJobState {
    Idle,
    Queued(StartRequestId),
    Running(JobId),
    ClosingForRestart(JobId),
    Retiring(Option<JobId>),
}

/// Shared immutable command or output bytes retained across expansion and process callbacks.
/// Clones share storage; C-string truncation is performed by consumers, not this owner.
#[derive(Clone)]
pub struct OwnedFormatBytes {
    bytes: Arc<[u8]>,
}

impl OwnedFormatBytes {
    /// Copies raw payload bytes into shared immutable storage without C-string truncation.
    pub(in crate::format) fn from_payload(payload: &[u8]) -> Self {
        Self {
            bytes: payload.into(),
        }
    }

    /// Raw bytes borrowed until this shared owner is released, including any embedded NUL.
    pub fn payload(&self) -> &[u8] {
        &self.bytes
    }
}

impl FormatJob {
    /// Returns the client whose status redraws use this cache entry.
    pub(crate) fn client(&self) -> Option<ClientKey> {
        self.client
    }

    /// Replaces the client association without retaining a client pin.
    pub(crate) fn set_client(&mut self, client: Option<ClientKey>) {
        self.client = client;
    }

    /// Borrows the original command bytes identifying this cache entry.
    pub(crate) fn command(&self) -> &OwnedFormatBytes {
        &self.command
    }

    /// Borrows the command bytes prepared for the next process start.
    pub(crate) fn expanded(&self) -> &OwnedFormatBytes {
        &self.expanded
    }

    /// Replaces the command bytes prepared for the next process start.
    pub(crate) fn set_expanded(&mut self, expanded: OwnedFormatBytes) {
        self.expanded = expanded;
    }

    /// Returns the timestamp used for cache expiry and redraw throttling.
    pub(crate) fn last(&self) -> i64 {
        self.last
    }

    /// Records the timestamp used for cache expiry and redraw throttling.
    pub(crate) fn set_last(&mut self, last: i64) {
        self.last = last;
    }

    /// Borrows the most recently cached output, if one has arrived.
    pub(crate) fn out(&self) -> &Option<OwnedFormatBytes> {
        &self.out
    }

    /// Replaces cached output without changing the update or status flags.
    pub(crate) fn set_out(&mut self, out: Option<OwnedFormatBytes>) {
        self.out = out;
    }

    /// Reports whether a complete output line has updated this cache entry.
    pub(crate) fn updated(&self) -> bool {
        self.updated
    }

    /// Records whether a complete output line has updated this cache entry.
    pub(crate) fn set_updated(&mut self, updated: bool) {
        self.updated = updated;
    }

    /// Reports whether output completion should request a status redraw.
    pub(crate) fn status(&self) -> bool {
        self.status
    }

    /// Records whether output completion should request a status redraw.
    pub(crate) fn set_status(&mut self, status: bool) {
        self.status = status;
    }

    /// Borrows the queued-start or process lifecycle state.
    pub(super) fn state(&self) -> &FormatJobState {
        &self.state
    }

    /// Replaces the queued-start or process lifecycle state.
    pub(super) fn set_state(&mut self, state: FormatJobState) {
        self.state = state;
    }

    /// Commits a start result only while this owner still holds the consumed ticket.
    /// Failure caches tmux's original diagnostic; false tells the caller to close a rejected live job.
    pub(crate) fn accept_start(&mut self, request: StartRequestId, job: Option<JobId>) -> bool {
        if !matches!(self.state, FormatJobState::Queued(id) if id == request) {
            return false;
        }
        if let Some(job) = job {
            self.state = FormatJobState::Running(job);
        } else {
            let mut output = Vec::with_capacity(
                self.command
                    .payload()
                    .len()
                    + 22,
            );
            output.extend_from_slice(b"<'");
            output.extend_from_slice(
                self.command
                    .payload(),
            );
            output.extend_from_slice(b"' didn't start>");
            self.out = Some(OwnedFormatBytes::from_payload(&output));
            self.state = FormatJobState::Idle;
        }
        true
    }

    /// Creates an idle cache owner with no output; construction neither pins a client nor starts a job.
    pub(in crate::format) fn new(
        client: Option<ClientKey>,
        command: OwnedFormatBytes,
        expanded: OwnedFormatBytes,
    ) -> Self {
        Self {
            client,
            command,
            expanded,
            last: 0,
            out: None,
            updated: false,
            status: false,
            state: FormatJobState::Idle,
        }
    }
}

/// Selects the job directory: startup config client first, then the owner's session or client cwd.
/// Absence asks the launch caller to resolve home lazily, outside all registry borrows.
pub fn format_job_cwd(input: FormatBorrow<'_>, client: Option<ClientKey>) -> Option<BString> {
    if !input
        .config()
        .is_finished()
        && let Some(client) = input
            .globals()
            .cfg_client()
    {
        let cwd = input.with_clients(|clients| {
            clients
                .client(client)
                .and_then(|client| {
                    client
                        .cwd()
                        .map(BString::from)
                })
        });
        if let Some(cwd) = cwd {
            return Some(cwd);
        }
    }
    input.with_registry_and_clients(|models, clients| {
        let client = clients.client(client?)?;
        match client
            .session_key()
            .and_then(|key| models.session(key))
        {
            Some(session) => session
                .cwd()
                .map(BString::from),
            None => client
                .cwd()
                .map(BString::from),
        }
    })
}

/// Queues a start ticket for a registered cache owner; queue allocation failure is fatal.
pub(super) fn enqueue_format_start(input: FormatBorrow<'_>, key: FormatJobKey) -> StartRequestId {
    let request = input
        .starts()
        .try_enqueue(key, input.pending());
    request.unwrap_or_else(|_| crate::fatalx!("format start queue allocation failed"))
}

/// Handles process release by idling, restarting or removing the cache owner.
/// Shutdown always removes the owner rather than restarting it; stale keys are ignored.
/// New tickets and owner drops occur outside registry borrows.
pub fn format_job_closed_for_key(input: FormatBorrow<'_>, key: FormatJobKey) {
    let action = input.with_format_jobs_mut(|jobs| {
        jobs.closed(
            key,
            input
                .pending()
                .is_shutting_down(),
        )
    });
    match action {
        ClosedAction::None => {}
        ClosedAction::Restart => {
            let request = enqueue_format_start(input, key);
            input.with_format_jobs_mut(|jobs| {
                jobs.queue_restart(key, request, jiff::Timestamp::now().as_second());
            });
        }
        ClosedAction::Remove => {
            let retired = input
                .with_format_jobs_mut(|jobs| jobs.remove_format_job(key))
                .expect("retiring format job owner disappeared");
            drop(retired);
        }
    }
}

/// Detaches the cache index and client before removing an idle owner or requesting process closure.
/// Running owners stay registered until release; missing keys are ignored, including stale tickets.
pub(super) fn retire_format_job(input: FormatBorrow<'_>, key: FormatJobKey) {
    let action = input.with_format_jobs_mut(|jobs| jobs.retire(key));
    match action {
        RetireAction::None => {}
        RetireAction::Remove => {
            let retired = input
                .with_format_jobs_mut(|jobs| jobs.remove_format_job(key))
                .expect("detached format job owner disappeared");
            drop(retired);
        }
        RetireAction::Close(job) => input
            .process()
            .enqueue_job_request(JobRequest::Close(job), input.pending()),
    }
}

/// Retires every owned format job, including owners already detached from the cache index.
/// Snapshots keys before requesting closure so release callbacks may mutate the registry.
pub fn format_shutdown_jobs(input: FormatBorrow<'_>) {
    let keys = input.with_format_jobs(|jobs| {
        jobs.format_job_keys_all()
            .collect::<Vec<_>>()
    });
    for key in keys {
        retire_format_job(input, key);
    }
}

/// Port of `format_job_tidy()`: retires a scope's entries unused for an hour, or all when forced.
/// Future-dated entries are retained unless forced; retirement runs after each registry read ends.
fn format_job_tidy(input: FormatBorrow<'_>, scope: FormatJobScope, force: bool) {
    let now = jiff::Timestamp::now().as_second();
    let keys = input.with_format_jobs(|jobs| {
        jobs.format_job_keys(scope)
            .collect::<Vec<_>>()
    });
    for key in keys {
        let expired = input.with_format_jobs(|jobs| {
            jobs.format_job(key)
                .is_some_and(|job| force || (job.last <= now && now - job.last >= 3600))
        });
        if expired {
            retire_format_job(input, key);
        }
    }
}
/// Port of `format_tidy_jobs()`: expires old role-scoped and registered-client job caches.
/// May queue process closures; does not synchronously wait for running jobs to finish.
pub fn format_tidy_jobs(clients: &ClientState, input: FormatBorrow<'_>) {
    format_job_tidy(input, FormatJobScope::Role, false);
    clients.assert_registry_unborrowed();
    let client_keys = clients
        .registry()
        .borrow()
        .client_keys();
    for client in client_keys {
        format_job_tidy(input, FormatJobScope::Client(client), false);
    }
}
/// Port of `format_lost_client()`: forcibly retires this client's cache before the client disappears.
/// Running jobs lose the client key immediately and keep their cache owner until process release.
pub(crate) fn format_lost_client(input: FormatBorrow<'_>, client: ClientKey) {
    format_job_tidy(input, FormatJobScope::Client(client), true);
}

#[cfg(test)]
mod tests {
    use super::{FormatJob, FormatJobKey, FormatJobScope, FormatJobState, JobId, OwnedFormatBytes};
    use crate::app::core::CoreState;
    use crate::app::driver::{RoleDriver, run_role};
    use crate::format::FormatTag;
    use crate::format::test_support::assert_child_started;
    use crate::kernel::environment::Environment;
    use crate::process::{JobCommand, JobFlags, JobNotifications, JobOwner, JobSpec};
    use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
    use std::io;
    use std::path::Path;
    use std::process::Command;
    use std::time::Duration;
    use tokio::time::{Instant, sleep, timeout};

    fn format_job_update(core: &CoreState, lines: Vec<Vec<u8>>, key: FormatJobKey) {
        crate::command::format_jobs::apply_update(core.command_borrow(), key, lines);
    }

    fn format_job_complete(core: &CoreState, output: Vec<u8>, key: FormatJobKey) {
        crate::command::format_jobs::apply_complete(core.command_borrow(), key, output);
    }

    fn format_job_closed_for_key(core: &CoreState, key: FormatJobKey) {
        super::format_job_closed_for_key(core.format_borrow(), key);
    }

    fn retire_format_job(core: &CoreState, key: FormatJobKey) {
        super::retire_format_job(core.format_borrow(), key);
    }

    fn format_shutdown_jobs(core: &CoreState) {
        super::format_shutdown_jobs(core.format_borrow());
    }

    fn format_tidy_jobs(clients: &crate::client::client_state::ClientState, core: &CoreState) {
        super::format_tidy_jobs(clients, core.format_borrow());
    }

    mod cache_identity {
        use crate::format::{FormatFlags, FormatTag, FormatTree};
        use crate::kernel::mux_id::WindowId;
        use crate::kernel::pane_id::PaneId;

        /// Given identical commands in tagged trees, when expanded, then only the same pane shares its cached job.
        #[test]
        fn pane_tags_share_only_the_same_panes_job() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let tags = [
                FormatTag::Pane(PaneId::new(7)),
                FormatTag::Pane(PaneId::new(7)),
                FormatTag::Pane(PaneId::new(8)),
            ];

            for (tag, expected_jobs) in tags
                .into_iter()
                .zip([1, 1, 2])
            {
                // When
                let mut tree = FormatTree::new(core.format_borrow(), None, None, tag, FormatFlags::empty());
                let output = tree.expand(b"#(printf shared)");

                // Then
                assert!(output.is_empty(), "new job returned output {output:?}");
                assert_eq!(
                    core.format_borrow()
                        .jobs()
                        .with_registry(|jobs| jobs
                            .format_job_keys_all()
                            .count()),
                    expected_jobs,
                    "wrong cache sharing for {tag:?}"
                );
            }
        }

        /// Given a window and pane with the same numeric ID, when commands expand, then their jobs stay separate.
        #[test]
        fn window_and_pane_tags_never_alias() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let tags = [FormatTag::Window(WindowId::new(7)), FormatTag::Pane(PaneId::new(7)), FormatTag::None];

            for (tag, expected_jobs) in tags
                .into_iter()
                .zip([1, 2, 3])
            {
                // When
                let mut tree = FormatTree::new(core.format_borrow(), None, None, tag, FormatFlags::empty());
                let output = tree.expand(b"#(printf shared)");

                // Then
                assert!(output.is_empty(), "new job returned output {output:?}");
                assert_eq!(
                    core.format_borrow()
                        .jobs()
                        .with_registry(|jobs| jobs
                            .format_job_keys_all()
                            .count()),
                    expected_jobs,
                    "wrong cache sharing for {tag:?}"
                );
            }
        }
    }

    mod client_status {
        use crate::client::test_support::register_test_client_with_flags;
        use crate::kernel::client_flags::ClientFlags;

        /// Given a client with unrelated state flags, when a format job marks its status,
        /// then only status redraw is added and an absent owner is harmless.
        #[test]
        fn status_redraw_preserves_unrelated_client_flags() {
            // Given
            let core = crate::app::core::test_support::test_core();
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
        use super::super::FormatBorrow;
        use crate::app::core::CoreState;
        use crate::app::driver::dispatch_server_client_frame as server_client_dispatch;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::client::test_support::{register_test_client, register_test_client_with_session, session};
        use crate::ipc::{PeerMessage, PeerMessageHeader};
        use crate::kernel::model_key::ClientKey;
        use crate::process::MessageType;
        use crate::server::ServerIo;
        use bstr::BString;
        use std::cell::Cell;

        struct HomeRead<'a> {
            input: FormatBorrow<'a>,
            value: Option<&'static [u8]>,
            calls: Cell<usize>,
        }

        impl HomeRead<'_> {
            fn home(&self) -> Option<BString> {
                self.input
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
            match super::super::format_job_cwd(input, client) {
                Some(cwd) => cwd,
                None => home
                    .home()
                    .unwrap_or_else(|| BString::from(b"/")),
            }
        }

        fn identify_cwd(core: &CoreState, io: &mut ServerIo<'_>, client: ClientKey, path: &[u8]) {
            let mut payload = path.to_vec();
            payload.push(0);
            let mut message = PeerMessage::from_parts(
                PeerMessageHeader {
                    message_type: u32::from(MessageType::MSG_IDENTIFY_CWD),
                    encoded_len: (crate::ipc::codec::WIRE_HEADER_LEN + payload.len()) as u32,
                    peer_id: 0,
                    process_id: 0,
                },
                payload,
                None,
            );
            server_client_dispatch(core, client, Some(&mut message), io.process_io());
        }

        #[test]
        fn startup_cwd_has_priority_only_before_config_finishes() {
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = RoleDriver::start(owner).unwrap();
                {
                    let mut io = driver.io_context();
                    let startup = register_test_client(core, b"startup");
                    let owner = register_test_client(core, b"owner");
                    identify_cwd(core, &mut io, startup, b"/");
                    identify_cwd(core, &mut io, owner, b"/bin");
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

        #[test]
        fn session_cwd_wins_and_missing_session_cwd_uses_home_not_client_cwd() {
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = RoleDriver::start(owner).unwrap();
                {
                    let mut io = driver.io_context();
                    let session = session(core, b"cwd-session");
                    let owner = register_test_client_with_session(core, b"owner", session);
                    let startup = register_test_client(core, b"startup-without-cwd");
                    identify_cwd(core, &mut io, owner, b"/bin");
                    core.mux_borrow()
                        .globals()
                        .set_cfg_client(Some(startup));
                    let input = core.format_borrow();
                    let home = HomeRead {
                        input,
                        value: Some(b"/home/\xff"),
                        calls: Cell::new(0),
                    };
                    assert_eq!(format_job_cwd(input, &home, Some(owner)), BString::from(b"/home/\xff"));
                    assert_eq!(
                        home.calls
                            .get(),
                        1
                    );
                    core.mux_borrow()
                        .with_registry_mut(|models| {
                            models
                                .session_mut(session)
                                .unwrap()
                                .set_cwd(BString::from(b"/session/\xfe"));
                        });
                    assert_eq!(format_job_cwd(input, &home, Some(owner)), BString::from(b"/session/\xfe"));
                    assert_eq!(
                        home.calls
                            .get(),
                        1
                    );
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        #[test]
        fn absent_cwd_resolves_home_lazily_and_failed_home_falls_back_to_root() {
            let core = CoreState::new();
            let input = core.format_borrow();
            for (value, expected) in [(Some(b"/home".as_slice()), b"/home".as_slice()), (None, b"/")] {
                let home = HomeRead {
                    input,
                    value,
                    calls: Cell::new(0),
                };
                assert_eq!(
                    home.calls
                        .get(),
                    0
                );
                assert_eq!(format_job_cwd(input, &home, None), BString::from(expected));
                assert_eq!(
                    home.calls
                        .get(),
                    1
                );
            }
        }
    }

    mod lifecycle_witness {
        use super::*;
        use crate::client::test_support::register_test_client;
        use crate::command::jobs::drive as drive_job;
        use crate::format::{FormatFlags, FormatTree};
        use crate::kernel::client_flags::ClientFlags;
        use crate::process::{JobRequest, job_kill_all};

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
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = RoleDriver::start(owner).unwrap();
                {
                    let client = register_test_client(core, b"throttled-client");
                    let key = insert_job(core, FormatJobState::Idle);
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
                                let job = jobs
                                    .format_job_mut(key)
                                    .unwrap();
                                job.client = Some(client);
                                job.status = true;
                                job.last = now;
                            });
                        format_job_update(core, vec![b"old".to_vec(), b"newest\xff".to_vec()], key);
                        let (output, updated, last) = core
                            .format_borrow()
                            .jobs()
                            .with_registry(|jobs| {
                                let job = jobs
                                    .format_job(key)
                                    .unwrap();
                                (
                                    job.out
                                        .as_ref()
                                        .unwrap()
                                        .payload()
                                        .to_vec(),
                                    job.updated,
                                    job.last,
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

        /// C format.c:462 retains age 3599 and future timestamps, but retires an entry at exactly 3600.
        #[test]
        fn tidy_expires_exactly_at_the_hour_boundary() {
            let retained = sample_within_one_wall_second(|now| {
                let core = CoreState::new();
                let client = register_test_client(&core, b"tidy-boundary");
                let scopes = [FormatJobScope::Role, FormatJobScope::Client(client)];
                let mut keys = Vec::new();
                for scope in scopes {
                    for (command, age) in [(b"recent".as_slice(), 3599), (b"expired", 3600), (b"future", -1)] {
                        let bytes = OwnedFormatBytes::from_payload(command);
                        let owner = match scope {
                            FormatJobScope::Role => None,
                            FormatJobScope::Client(client) => Some(client),
                        };
                        let mut job = Box::new(FormatJob::new(owner, bytes.clone(), bytes));
                        job.last = now - age;
                        let key = core
                            .format_borrow()
                            .jobs()
                            .with_registry_mut(|jobs| {
                                jobs.try_insert_format_job(scope, FormatTag::None, command.to_vec(), job)
                                    .unwrap_or_else(|_| panic!("boundary fixture insertion failed"))
                            });
                        keys.push((scope, command, key));
                    }
                }
                format_tidy_jobs(
                    core.client_borrow()
                        .clients(),
                    &core,
                );
                core.format_borrow()
                    .jobs()
                    .with_registry(|jobs| {
                        keys.into_iter()
                            .map(|(scope, command, key)| {
                                (
                                    jobs.format_job(key)
                                        .is_some(),
                                    jobs.format_job_key(scope, FormatTag::None, command) == Some(key),
                                )
                            })
                            .collect::<Vec<_>>()
                    })
            });
            assert_eq!(retained, [(true, true), (false, false), (true, true)].repeat(2));
        }

        /// C format.c:437 caches a failed start without freeing its format cache owner or pinning its client.
        #[test]
        fn failed_start_release_keeps_one_idle_cache_owner_until_retirement() {
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = RoleDriver::start(owner).unwrap();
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
                        let job = jobs
                            .format_job(request.job)
                            .unwrap();
                        assert!(matches!(job.state, FormatJobState::Idle));
                        assert_eq!(
                            job.out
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

        /// C format.c:515 and job.c:269 retire lost-client jobs before client unref (server-client.c:438).
        #[test]
        fn lost_client_close_release_runs_with_real_job_in_a_sandbox() {
            run_isolated_child(
                "SOMA_FORMAT_LOST_CLIENT_CHILD",
                "format::jobs::format_job::tests::lifecycle_witness::lost_client_close_release_child",
            );
        }

        /// C format.c:462,515 detach the client cache before job_free; job.c:269 releases its owner once.
        #[test]
        fn lost_client_close_release_child() {
            if std::env::var_os("SOMA_FORMAT_LOST_CLIENT_CHILD").is_none() {
                return;
            }
            let core = crate::app::core::test_support::test_core();
            let globals = core
                .mux_borrow()
                .globals();
            *globals
                .global_environment()
                .borrow_mut() = Environment::default();
            core.set_socket_path(
                b"/tmp/soma-format-lost-client-test"
                    .as_slice()
                    .into(),
            );
            run_role(|| async move {
                let root = core.shared_state();
                let mut driver = RoleDriver::start(core).unwrap();
                let core = root.as_ref();
                let formats = core.format_borrow();
                let clients = core.client_borrow();
                let (client, key) = {
                    let client = register_test_client(core, b"lost-job-client");
                    let mut tree =
                        FormatTree::new(formats, Some(client), None, FormatTag::None, FormatFlags::STATUS);
                    assert_eq!(tree.expand(b"#(sleep 30)"), b"");
                    let key = formats
                        .jobs()
                        .with_registry(|jobs| {
                            jobs.format_job_key(FormatJobScope::Client(client), FormatTag::None, b"sleep 30")
                                .unwrap()
                        });
                    drop(tree);
                    (client, key)
                };
                let mut starts = driver.format_start_turn_cutoff();
                assert_eq!(starts, 1);
                driver.dispatch_format_starts(&mut starts);
                let job = {
                    let mut io = driver.io_context();
                    let job = formats
                        .jobs()
                        .with_registry(|jobs| {
                            match jobs
                                .format_job(key)
                                .unwrap()
                                .state
                            {
                                FormatJobState::Running(job) => job,
                                _ => panic!("real format job did not start"),
                            }
                        });
                    assert_eq!(
                        io.process_io()
                            .jobs()
                            .ids(),
                        [job]
                    );
                    assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
                    super::super::format_lost_client(formats, client);
                    formats
                        .jobs()
                        .with_registry(|jobs| {
                            assert_eq!(
                                jobs.format_job_keys_all()
                                    .count(),
                                1
                            );
                            assert!(
                                jobs.format_job_key(
                                    FormatJobScope::Client(client),
                                    FormatTag::None,
                                    b"sleep 30"
                                )
                                .is_none()
                            );
                            let owner = jobs
                                .format_job(key)
                                .unwrap();
                            assert_eq!(owner.client, None);
                            assert!(matches!(owner.state, FormatJobState::Retiring(Some(id)) if id == job));
                        });
                    format_job_update(core, vec![b"late line".to_vec()], key);
                    format_job_complete(core, b"late tail".to_vec(), key);
                    let flags = clients.with_clients(|clients| {
                        clients
                            .client(client)
                            .unwrap()
                            .flags()
                    });
                    assert!(!flags.contains(ClientFlags::REDRAW_STATUS));
                    job
                };
                let mut requests = driver.job_request_turn_cutoff();
                assert_eq!(requests, 1);
                assert!(
                    matches!(driver.pop_job_request(&mut requests), Some(JobRequest::Close(id)) if id == job)
                );
                let mut io = driver.io_context();
                io.process_io()
                    .jobs_mut()
                    .close(job);
                assert_eq!(
                    formats
                        .jobs()
                        .with_registry(|jobs| jobs
                            .format_job_keys_all()
                            .count()),
                    1
                );
                let released = timeout(Duration::from_secs(3), async {
                    loop {
                        driver
                            .dispatch_io_turn()
                            .unwrap();
                        driver.dispatch_job_turn(|io, event| {
                            crate::command::jobs::event(core.command_borrow(), io, event)
                        });
                        if let Some(released) = drive_job(
                            core.command_borrow(),
                            driver
                                .io_context()
                                .process_io(),
                            job,
                        ) {
                            break released;
                        }
                        tokio::task::yield_now().await;
                    }
                })
                .await
                .unwrap();
                let mut io = driver.io_context();
                assert!(matches!(released.owner(), JobOwner::FormatJob(owner) if owner == key));
                assert!(
                    io.process_io()
                        .jobs()
                        .is_empty()
                );
                assert_eq!(
                    formats
                        .jobs()
                        .with_registry(|jobs| jobs
                            .format_job_keys_all()
                            .count()),
                    1
                );
                crate::command::jobs::release(core.command_borrow(), released);
                assert_eq!(
                    formats
                        .jobs()
                        .with_registry(|jobs| jobs
                            .format_job_keys_all()
                            .count()),
                    0
                );
                assert!(drive_job(core.command_borrow(), io.process_io(), job).is_none());
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
                timeout(Duration::from_secs(3), driver.shutdown())
                    .await
                    .unwrap()
                    .unwrap();
            })
            .unwrap();
        }
    }

    const ACTIVE_SHUTDOWN_CHILD_ENV: &str = "SOMA_WP8_FORMAT_SHUTDOWN_CHILD";
    const ACTIVE_SHUTDOWN_CHILD_TEST: &str =
        "format::jobs::format_job::tests::active_format_shutdown_fences_job_and_releases_owner_child";

    fn insert_job(core: &CoreState, state: FormatJobState) -> FormatJobKey {
        let mut job = crate::format::test_support::format_job_registry_fixture();
        job.state = state;
        match core
            .format_borrow()
            .jobs()
            .with_registry_mut(|jobs| {
                jobs.try_insert_format_job(FormatJobScope::Role, FormatTag::None, b"printf old".to_vec(), job)
            }) {
            Ok(key) => key,
            Err(_) => panic!("format job fixture insertion failed"),
        }
    }

    fn fake_job_id() -> JobId {
        JobId::new(1).expect("test job id is nonzero")
    }

    #[test]
    fn tidy_expires_role_and_client_caches_but_keeps_recent_and_future_entries() {
        use crate::client::test_support::register_test_client;

        let core = CoreState::new();
        let clients = [
            register_test_client(&core, b"first-job-client"),
            register_test_client(&core, b"second-job-client"),
        ];
        let scopes =
            [FormatJobScope::Role, FormatJobScope::Client(clients[0]), FormatJobScope::Client(clients[1])];
        let now = jiff::Timestamp::now().as_second();
        let entries = [
            (b"printf expired".as_slice(), now - 7200, false),
            (b"printf recent".as_slice(), now, true),
            (b"printf future".as_slice(), now + 7200, true),
        ];
        let mut expected = Vec::new();
        core.format_borrow()
            .jobs()
            .with_registry_mut(|jobs| {
                for scope in scopes {
                    for (command, last, retained) in entries {
                        let client = match scope {
                            FormatJobScope::Role => None,
                            FormatJobScope::Client(client) => Some(client),
                        };
                        let bytes = OwnedFormatBytes::from_payload(command);
                        let mut job = Box::new(FormatJob::new(client, bytes.clone(), bytes));
                        job.last = last;
                        let key = jobs
                            .try_insert_format_job(scope, FormatTag::None, command.to_vec(), job)
                            .unwrap_or_else(|_| panic!("tidy fixture insertion failed"));
                        expected.push((scope, command, key, last, retained));
                    }
                }
            });

        format_tidy_jobs(
            core.client_borrow()
                .clients(),
            &core,
        );

        core.format_borrow()
            .jobs()
            .with_registry(|jobs| {
                for (scope, command, key, last, retained) in expected {
                    assert_eq!(jobs.format_job_key(scope, FormatTag::None, command), retained.then_some(key));
                    assert_eq!(
                        jobs.format_job(key)
                            .is_some(),
                        retained
                    );
                    if retained {
                        let job = jobs
                            .format_job(key)
                            .unwrap();
                        assert_eq!(job.last, last);
                        assert!(matches!(job.state, FormatJobState::Idle));
                    }
                }
                assert_eq!(
                    jobs.format_job_keys_all()
                        .count(),
                    6
                );
            });
        assert!(!core.has_format_start());
    }

    #[test]
    fn sampled_output_preserves_line_tail_and_redraw_rules() {
        use crate::client::test_support::register_test_client_with_flags;
        use crate::kernel::client_flags::ClientFlags;

        let core = crate::app::core::test_support::test_core();
        let client = register_test_client_with_flags(&core, b"job-client", ClientFlags::CONTROL);
        let key = insert_job(&core, FormatJobState::Idle);
        core.format_borrow()
            .jobs()
            .with_registry_mut(|jobs| {
                let job = jobs
                    .format_job_mut(key)
                    .unwrap();
                job.client = Some(client);
                job.status = true;
            });
        run_role(|| async move {
            let root = core.shared_state();
            let mut driver = RoleDriver::start(core).expect("failed to start sampled output driver");
            let core = root.as_ref();
            {
                let formats = core.format_borrow();
                let clients = core.client_borrow();
                format_job_update(core, Vec::new(), key);
                formats
                    .jobs()
                    .with_registry(|jobs| {
                        let job = jobs
                            .format_job(key)
                            .unwrap();
                        assert!(!job.updated);
                        assert!(
                            job.out
                                .is_none()
                        );
                        assert_eq!(job.last, 0);
                    });
                format_job_update(core, vec![b"older".to_vec(), b"newest\xff\0suffix".to_vec()], key);
                formats
                    .jobs()
                    .with_registry(|jobs| {
                        let job = jobs
                            .format_job(key)
                            .unwrap();
                        assert!(job.updated);
                        assert_eq!(
                            job.out
                                .as_ref()
                                .unwrap()
                                .payload(),
                            b"newest\xff\0suffix"
                        );
                        assert_ne!(job.last, 0);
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
                            jobs.format_job_mut(key)
                                .unwrap()
                                .status = true
                        });
                    format_job_complete(core, tail, key);
                    formats
                        .jobs()
                        .with_registry(|jobs| {
                            let job = jobs
                                .format_job(key)
                                .unwrap();
                            assert_eq!(
                                job.out
                                    .as_ref()
                                    .unwrap()
                                    .payload(),
                                b"newest\xff\0suffix"
                            );
                            assert!(!job.status);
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
                        let job = jobs
                            .format_job(key)
                            .unwrap();
                        assert_eq!(
                            job.out
                                .as_ref()
                                .unwrap()
                                .payload(),
                            b"tail\xff"
                        );
                    });
                formats
                    .jobs()
                    .with_registry_mut(|jobs| {
                        jobs.format_job_mut(key)
                            .unwrap()
                            .updated = false
                    });
                format_job_complete(core, Vec::new(), key);
                formats
                    .jobs()
                    .with_registry(|jobs| {
                        let job = jobs
                            .format_job(key)
                            .unwrap();
                        assert_eq!(
                            job.out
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

    fn run_isolated_child(environment: &str, test: &str) {
        let root = Path::new(env!("SOMA_REPO_ROOT"));
        let executable = std::env::current_exe().expect("missing unit-test executable");
        let output = Command::new("/usr/bin/timeout")
            .args([
                "--signal=TERM",
                "--kill-after=2s",
                "10s",
                "/usr/bin/bwrap",
                "--unshare-all",
                "--die-with-parent",
                "--new-session",
                "--ro-bind",
                "/",
                "/",
                "--tmpfs",
                "/tmp",
                "--proc",
                "/proc",
                "--dev",
                "/dev",
                "--clearenv",
                "--setenv",
                "PATH",
                "/bin:/usr/bin",
                "--setenv",
                environment,
                "1",
                "--chdir",
            ])
            .arg(root)
            .arg(executable)
            .args(["--exact", test, "--nocapture", "--test-threads=1"])
            .output()
            .expect("failed to launch isolated format shutdown child");
        assert_child_started(&output);
        assert!(
            output
                .status
                .success(),
            "isolated format shutdown child failed: {}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn forced_restart_waits_for_closed_and_requeues_latest_expansion() {
        let owner = Box::new(CoreState::new());
        let key = insert_job(&owner, FormatJobState::ClosingForRestart(fake_job_id()));
        {
            owner
                .format_borrow()
                .jobs()
                .with_registry_mut(|jobs| {
                    jobs.format_job_mut(key)
                        .expect("format job disappeared before close")
                        .expanded = OwnedFormatBytes::from_payload(b"printf newest")
                });
            assert!(!owner.has_format_start());
            format_job_closed_for_key(&owner, key);
            assert!(owner.has_format_start());
            owner
                .format_borrow()
                .jobs()
                .with_registry(|jobs| {
                    assert_eq!(
                        jobs.format_job_keys_all()
                            .count(),
                        1
                    );
                    let job = jobs
                        .format_job(key)
                        .expect("restart owner disappeared");
                    assert!(matches!(job.state, FormatJobState::Queued(_)));
                    assert_eq!(
                        job.expanded
                            .payload(),
                        b"printf newest"
                    );
                });
        }
    }

    #[test]
    fn retirement_detaches_index_before_stale_ticket_and_releases_owner_once() {
        let owner = Box::new(CoreState::new());
        let key = insert_job(&owner, FormatJobState::Idle);
        {
            let input = owner.format_borrow();
            let request = input
                .starts()
                .try_enqueue(key, input.pending())
                .expect("format start fixture enqueue failed");
            input
                .jobs()
                .with_registry_mut(|jobs| {
                    jobs.format_job_mut(key)
                        .expect("format job disappeared before queue")
                        .state = FormatJobState::Queued(request)
                });
            retire_format_job(&owner, key);
            input
                .jobs()
                .with_registry(|jobs| {
                    assert!(
                        jobs.format_job_key(FormatJobScope::Role, FormatTag::None, b"printf old")
                            .is_none()
                    );
                    assert!(
                        jobs.format_job(key)
                            .is_none()
                    );
                });
            assert!(owner.has_format_start(), "stale tickets stay queued for cutoff accounting");
            format_job_closed_for_key(&owner, key);
            input
                .jobs()
                .with_registry(|jobs| {
                    assert!(
                        jobs.format_job(key)
                            .is_none()
                    )
                });
        }
    }

    #[test]
    fn active_retirement_keeps_owner_until_closed_then_releases_once() {
        let owner = Box::new(CoreState::new());
        let key = insert_job(&owner, FormatJobState::Retiring(Some(fake_job_id())));
        {
            let formats = owner.format_borrow();
            formats
                .jobs()
                .with_registry_mut(|jobs| jobs.detach_format_job_index(key));
            formats
                .jobs()
                .with_registry(|jobs| {
                    assert!(
                        jobs.format_job_key(FormatJobScope::Role, FormatTag::None, b"printf old")
                            .is_none()
                    );
                    assert!(
                        jobs.format_job(key)
                            .is_some()
                    );
                });
            format_job_closed_for_key(&owner, key);
            formats
                .jobs()
                .with_registry(|jobs| {
                    assert!(
                        jobs.format_job(key)
                            .is_none()
                    )
                });
            format_job_closed_for_key(&owner, key);
            formats
                .jobs()
                .with_registry(|jobs| {
                    assert!(
                        jobs.format_job(key)
                            .is_none()
                    )
                });
        }
    }

    #[test]
    fn shutdown_closed_callback_never_restarts_and_releases_owner() {
        let owner = Box::new(CoreState::new());
        let key = insert_job(&owner, FormatJobState::ClosingForRestart(fake_job_id()));
        {
            owner.begin_shutdown();
            format_job_closed_for_key(&owner, key);
            assert!(!owner.has_format_start());
            owner
                .format_borrow()
                .jobs()
                .with_registry(|jobs| {
                    assert!(
                        jobs.format_job(key)
                            .is_none()
                    );
                    assert_eq!(
                        jobs.format_job_keys_all()
                            .count(),
                        0
                    );
                });
        }
    }

    #[test]
    fn shutdown_removes_already_unindexed_retiring_owner() {
        let owner = Box::new(CoreState::new());
        let key = insert_job(&owner, FormatJobState::Retiring(None));
        {
            owner
                .format_borrow()
                .jobs()
                .with_registry_mut(|jobs| jobs.detach_format_job_index(key));
            format_shutdown_jobs(&owner);
            owner
                .format_borrow()
                .jobs()
                .with_registry(|jobs| {
                    assert_eq!(
                        jobs.format_job_keys_all()
                            .count(),
                        0
                    )
                });
        }
    }

    #[test]
    fn active_format_shutdown_fences_job_and_releases_owner() {
        run_isolated_child(ACTIVE_SHUTDOWN_CHILD_ENV, ACTIVE_SHUTDOWN_CHILD_TEST);
    }

    #[test]
    fn active_format_shutdown_fences_job_and_releases_owner_child() {
        if std::env::var_os(ACTIVE_SHUTDOWN_CHILD_ENV).is_none() {
            return;
        }
        let owner = crate::app::core::test_support::test_core();
        let globals = owner
            .mux_borrow()
            .globals();
        *globals
            .global_environment()
            .borrow_mut() = Environment::default();
        owner.set_socket_path(
            b"/tmp/soma-format-job-test"
                .as_slice()
                .into(),
        );
        assert!(
            !owner
                .client_borrow()
                .config()
                .is_finished()
        );
        run_role(|| async move {
            let root = owner.shared_state();
            let core = root.as_ref();
            let mut driver = RoleDriver::start(owner).expect("failed to start format shutdown driver");
            let key = insert_job(core, FormatJobState::Idle);
            let job = driver
                .io_context()
                .run_job(
                    core.server_borrow(),
                    JobSpec {
                        owner: JobOwner::FormatJob(key),
                        flags: JobFlags::NOWAIT,
                        ..JobSpec::new(JobCommand::Shell(b"sleep 30"))
                    },
                    JobNotifications::OUTPUT,
                )
                .expect("active format job did not start");
            core.format_borrow()
                .jobs()
                .with_registry_mut(|jobs| {
                    jobs.format_job_mut(key)
                        .expect("format owner disappeared before shutdown")
                        .state = FormatJobState::Running(job)
                });
            timeout(Duration::from_secs(3), driver.close_pending_owners())
                .await
                .expect("format owner shutdown exceeded test deadline")
                .expect("format owner shutdown failed");
            core.format_borrow()
                .jobs()
                .with_registry(|jobs| {
                    assert_eq!(
                        jobs.format_job_keys_all()
                            .count(),
                        0
                    )
                });
            let reap_deadline = Instant::now() + Duration::from_secs(2);
            loop {
                match waitpid(None, Some(WaitPidFlag::WNOHANG)).map_err(io::Error::from) {
                    Ok(WaitStatus::Exited(..) | WaitStatus::Signaled(..)) => break,
                    Err(error) if error.raw_os_error() == Some(rustix::io::Errno::CHILD.raw_os_error()) => break,
                    Ok(WaitStatus::StillAlive) => {}
                    other => panic!("format child reap failed: {other:?}"),
                }
                assert!(Instant::now() < reap_deadline, "format child did not exit after close");
                sleep(Duration::from_millis(10)).await;
            }
            driver
                .shutdown()
                .await
                .expect("format shutdown driver failed");
        })
        .expect("failed to create format shutdown runtime");
    }
}
