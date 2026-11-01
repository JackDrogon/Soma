use std::sync::Arc;

use bstr::BString;
use soma_client::client_state::ClientState;
use soma_kernel::identity::JobId;
use soma_kernel::model_key::{ClientKey, FormatJobKey};
use soma_process::job_registry::JobRequest;

use super::cache_identity::FormatJobScope;
use super::format_job_registry::{ClosedAction, RetireAction};
use crate::format_borrow::FormatBorrow;
use crate::format_start_request::StartRequestId;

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
    pub(crate) fn from_payload(payload: &[u8]) -> Self {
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
    pub(crate) fn out(&self) -> Option<&OwnedFormatBytes> {
        self.out
            .as_ref()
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
    pub(crate) fn new(client: Option<ClientKey>, command: OwnedFormatBytes, expanded: OwnedFormatBytes) -> Self {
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
    request.unwrap_or_else(|_| soma_platform::fatalx!("format start queue allocation failed"))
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

/// Test hooks other contexts' tests use; the lifecycle state stays module-private, so each hook answers or sets one
/// state the tests name, and `retire_format_job` is forwarded without widening it.
#[cfg(test)]
pub mod test_hooks {
    use soma_kernel::identity::JobId;
    use soma_kernel::model_key::FormatJobKey;

    use super::{FormatJob, FormatJobState};
    use crate::format_borrow::FormatBorrow;

    /// Whether the owner has neither a queued start nor a process.
    pub fn is_idle(job: &FormatJob) -> bool {
        matches!(job.state(), FormatJobState::Idle)
    }

    /// The owner's process while it runs; `None` in every other state.
    pub fn running_job(job: &FormatJob) -> Option<JobId> {
        match job.state() {
            FormatJobState::Running(id) => Some(*id),
            _ => None,
        }
    }

    /// The process a retiring owner still waits for (`Some(None)` when it has none); `None` unless retiring.
    pub fn retiring_job(job: &FormatJob) -> Option<Option<JobId>> {
        match job.state() {
            FormatJobState::Retiring(id) => Some(*id),
            _ => None,
        }
    }

    /// `FormatJob::set_state` to a running process.
    pub fn set_running(job: &mut FormatJob, id: JobId) {
        job.set_state(FormatJobState::Running(id));
    }

    /// `retire_format_job`.
    pub fn retire_format_job(input: FormatBorrow<'_>, key: FormatJobKey) {
        super::retire_format_job(input, key);
    }
}

#[cfg(test)]
mod tests {
    use soma_client::client_state;

    use super::{FormatJob, FormatJobKey, FormatJobScope, FormatJobState, JobId, OwnedFormatBytes};
    use crate::format_borrow::FormatBorrow;
    use crate::jobs::cache_identity::FormatTag;
    use crate::test_fixtures;
    use crate::test_fixtures::FormatFixture;

    fn format_job_closed_for_key(formats: FormatBorrow<'_>, key: FormatJobKey) {
        super::format_job_closed_for_key(formats, key);
    }

    fn retire_format_job(formats: FormatBorrow<'_>, key: FormatJobKey) {
        super::retire_format_job(formats, key);
    }

    fn format_shutdown_jobs(formats: FormatBorrow<'_>) {
        super::format_shutdown_jobs(formats);
    }

    fn format_tidy_jobs(clients: &client_state::ClientState, formats: FormatBorrow<'_>) {
        super::format_tidy_jobs(clients, formats);
    }

    mod cache_identity {
        use soma_kernel::mux_id::WindowId;
        use soma_kernel::pane_id::PaneId;

        use crate::format_tree::{FormatFlags, FormatTree};
        use crate::jobs::cache_identity::FormatTag;
        use crate::test_fixtures::FormatFixture;

        /// Given identical commands in tagged trees, when expanded, then only the same pane shares its cached job.
        #[test]
        fn pane_tags_share_only_the_same_panes_job() {
            // Given
            let fixture = FormatFixture::new();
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
                let mut tree = FormatTree::new(fixture.borrow(), None, None, tag, FormatFlags::empty());
                let output = tree.expand(b"#(printf shared)");

                // Then
                assert!(output.is_empty(), "new job returned output {output:?}");
                assert_eq!(
                    fixture
                        .borrow()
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
            let fixture = FormatFixture::new();
            let tags = [FormatTag::Window(WindowId::new(7)), FormatTag::Pane(PaneId::new(7)), FormatTag::None];

            for (tag, expected_jobs) in tags
                .into_iter()
                .zip([1, 2, 3])
            {
                // When
                let mut tree = FormatTree::new(fixture.borrow(), None, None, tag, FormatFlags::empty());
                let output = tree.expand(b"#(printf shared)");

                // Then
                assert!(output.is_empty(), "new job returned output {output:?}");
                assert_eq!(
                    fixture
                        .borrow()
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

    mod cwd_selection {
        use std::cell::Cell;

        use bstr::BString;
        use soma_kernel::client_flags::ClientFlags;
        use soma_kernel::model_key::ClientKey;

        use super::super::FormatBorrow;
        use crate::test_fixtures::FormatFixture;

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

        #[test]
        fn session_cwd_wins_and_missing_session_cwd_uses_home_not_client_cwd() {
            let fixture = FormatFixture::new();
            let session = fixture.session(b"cwd-session");
            let owner = fixture.client_with(b"owner", ClientFlags::empty(), Some(session));
            let startup = fixture.client(b"startup-without-cwd");
            soma_client::client_messages::ClientIdentify::new(
                fixture
                    .borrow()
                    .clients(),
                owner,
            )
            .cwd(b"/bin");
            fixture
                .mux()
                .globals()
                .set_cfg_client(Some(startup));
            let input = fixture.borrow();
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
            fixture
                .mux()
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

        #[test]
        fn absent_cwd_resolves_home_lazily_and_failed_home_falls_back_to_root() {
            let fixture = FormatFixture::new();
            let input = fixture.borrow();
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

        /// C format.c:462 retains age 3599 and future timestamps, but retires an entry at exactly 3600.
        #[test]
        fn tidy_expires_exactly_at_the_hour_boundary() {
            let retained = sample_within_one_wall_second(|now| {
                let fixture = FormatFixture::new();
                let client = fixture.client(b"tidy-boundary");
                let scopes = [FormatJobScope::Role, FormatJobScope::Client(client)];
                let mut keys = Vec::new();
                for scope in scopes {
                    for (command, age) in [(b"recent".as_slice(), 3599), (b"expired", 3600), (b"future", -1)] {
                        let bytes = OwnedFormatBytes::from_payload(command);
                        let owner = match scope {
                            FormatJobScope::Role => None,
                            FormatJobScope::Client(client) => Some(client),
                        };
                        let mut job = FormatJob::new(owner, bytes.clone(), bytes);
                        job.last = now - age;
                        let key = fixture
                            .borrow()
                            .jobs()
                            .with_registry_mut(|jobs| {
                                jobs.try_insert_format_job(scope, FormatTag::None, command.to_vec(), job)
                                    .unwrap_or_else(|_| panic!("boundary fixture insertion failed"))
                            });
                        keys.push((scope, command, key));
                    }
                }
                format_tidy_jobs(
                    fixture
                        .borrow()
                        .clients()
                        .clients(),
                    fixture.borrow(),
                );
                fixture
                    .borrow()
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
    }

    fn insert_job(formats: FormatBorrow<'_>, state: FormatJobState) -> FormatJobKey {
        let mut job = test_fixtures::format_job_registry_fixture();
        job.state = state;
        match formats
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

    /// Applies the redraw work returned across the format-to-client boundary.
    fn apply_redraw(formats: FormatBorrow<'_>, client: Option<super::ClientKey>) {
        if let Some(client) = client {
            formats.with_clients_mut(|clients| {
                clients
                    .client_mut(client)
                    .unwrap()
                    .request_status_redraw()
            });
        }
    }

    /// Output changes within the throttle interval, but does not request another status redraw.
    #[test]
    fn same_second_update_changes_output_without_redrawing_status() {
        use soma_kernel::client_flags::ClientFlags;

        let fixture = FormatFixture::new();
        let client = fixture.client_with(b"throttled-client", ClientFlags::READ_ONLY, None);
        let key = insert_job(fixture.borrow(), FormatJobState::Idle);
        fixture
            .borrow()
            .jobs()
            .with_registry_mut(|jobs| {
                let job = jobs
                    .format_job_mut(key)
                    .unwrap();
                job.client = Some(client);
                job.status = true;
                job.last = 100;
                let redraw = jobs.update_output(key, vec![b"old".to_vec(), b"newest\xff".to_vec()], 100);
                assert_eq!(redraw, None);
                apply_redraw(fixture.borrow(), redraw);
                let job = jobs
                    .format_job(key)
                    .unwrap();
                assert_eq!(
                    job.out
                        .as_ref()
                        .unwrap()
                        .payload(),
                    b"newest\xff"
                );
                assert!(job.updated);
                assert_eq!(job.last, 100);
            });
        assert_eq!(
            fixture
                .borrow()
                .with_clients(|clients| clients
                    .client(client)
                    .unwrap()
                    .flags()),
            ClientFlags::READ_ONLY
        );
        retire_format_job(fixture.borrow(), key);
    }

    /// A rejected launch leaves an unpinned idle cache until its explicit retirement.
    #[test]
    fn failed_start_release_keeps_one_idle_cache_owner_until_retirement() {
        use crate::format_tree::{FormatFlags, FormatTree};

        let fixture = FormatFixture::new();
        let client = fixture.client(b"failed-start");
        let formats = fixture.borrow();
        let mut tree = FormatTree::new(formats, Some(client), None, FormatTag::None, FormatFlags::empty());
        assert_eq!(tree.expand(b"#(printf failed)"), b"");
        drop(tree);
        let mut starts = formats
            .starts()
            .turn_cutoff(64);
        let request = formats
            .starts()
            .pop_before_cutoff(&mut starts)
            .unwrap();
        assert_eq!(starts, 0);
        assert!(
            formats
                .jobs()
                .with_registry_mut(|jobs| jobs.accept_start(request.job, request.id, None))
        );
        format_job_closed_for_key(formats, request.job);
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
        assert_eq!(formats.with_clients(|clients| clients.client_pins(client)), Some(1));
        retire_format_job(formats, request.job);
        assert_eq!(
            formats
                .jobs()
                .with_registry(|jobs| jobs
                    .format_job_keys_all()
                    .count()),
            0
        );
    }

    /// Sampled complete lines, C-string tails and redraw requests remain independent of process release.
    #[test]
    fn sampled_output_preserves_line_tail_and_redraw_rules() {
        use soma_kernel::client_flags::ClientFlags;

        let fixture = FormatFixture::new();
        let client = fixture.client_with(b"job-client", ClientFlags::CONTROL, None);
        let formats = fixture.borrow();
        let key = insert_job(formats, FormatJobState::Idle);
        formats
            .jobs()
            .with_registry_mut(|jobs| {
                let job = jobs
                    .format_job_mut(key)
                    .unwrap();
                job.client = Some(client);
                job.status = true;
                assert_eq!(jobs.update_output(key, Vec::new(), 100), None);
                let job = jobs
                    .format_job(key)
                    .unwrap();
                assert!(!job.updated);
                assert!(
                    job.out
                        .is_none()
                );
                assert_eq!(job.last, 0);

                let redraw =
                    jobs.update_output(key, vec![b"older".to_vec(), b"newest\xff\0suffix".to_vec()], 100);
                assert_eq!(redraw, Some(client));
                apply_redraw(formats, redraw);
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
                assert_eq!(
                    formats.with_clients(|clients| clients
                        .client(client)
                        .unwrap()
                        .flags()),
                    ClientFlags::CONTROL | ClientFlags::REDRAW_STATUS
                );
                for tail in [Vec::new(), b"\0ignored".to_vec()] {
                    formats.with_clients_mut(|clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .apply_flags(ClientFlags::empty(), ClientFlags::REDRAW_STATUS)
                    });
                    jobs.format_job_mut(key)
                        .unwrap()
                        .status = true;
                    let redraw = jobs.complete_output(key, tail);
                    assert_eq!(redraw, Some(client));
                    apply_redraw(formats, redraw);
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
                    assert_eq!(
                        formats.with_clients(|clients| clients
                            .client(client)
                            .unwrap()
                            .flags()),
                        ClientFlags::CONTROL | ClientFlags::REDRAW_STATUS
                    );
                }
                assert_eq!(jobs.complete_output(key, b"tail\xff".to_vec()), None);
                assert_eq!(
                    jobs.format_job(key)
                        .unwrap()
                        .out
                        .as_ref()
                        .unwrap()
                        .payload(),
                    b"tail\xff"
                );
                jobs.format_job_mut(key)
                    .unwrap()
                    .updated = false;
                jobs.complete_output(key, Vec::new());
                assert_eq!(
                    jobs.format_job(key)
                        .unwrap()
                        .out
                        .as_ref()
                        .unwrap()
                        .payload(),
                    b""
                );
            });
        retire_format_job(formats, key);
        formats
            .jobs()
            .with_registry_mut(|jobs| {
                assert_eq!(jobs.update_output(key, vec![b"late".to_vec()], 101), None);
                assert_eq!(jobs.complete_output(key, b"late".to_vec()), None);
            });
    }

    #[test]
    fn tidy_expires_role_and_client_caches_but_keeps_recent_and_future_entries() {
        let fixture = FormatFixture::new();
        let clients = [fixture.client(b"first-job-client"), fixture.client(b"second-job-client")];
        let scopes =
            [FormatJobScope::Role, FormatJobScope::Client(clients[0]), FormatJobScope::Client(clients[1])];
        let now = jiff::Timestamp::now().as_second();
        let entries = [
            (b"printf expired".as_slice(), now - 7200, false),
            (b"printf recent".as_slice(), now, true),
            (b"printf future".as_slice(), now + 7200, true),
        ];
        let mut expected = Vec::new();
        fixture
            .borrow()
            .jobs()
            .with_registry_mut(|jobs| {
                for scope in scopes {
                    for (command, last, retained) in entries {
                        let client = match scope {
                            FormatJobScope::Role => None,
                            FormatJobScope::Client(client) => Some(client),
                        };
                        let bytes = OwnedFormatBytes::from_payload(command);
                        let mut job = FormatJob::new(client, bytes.clone(), bytes);
                        job.last = last;
                        let key = jobs
                            .try_insert_format_job(scope, FormatTag::None, command.to_vec(), job)
                            .unwrap_or_else(|_| panic!("tidy fixture insertion failed"));
                        expected.push((scope, command, key, last, retained));
                    }
                }
            });

        format_tidy_jobs(
            fixture
                .borrow()
                .clients()
                .clients(),
            fixture.borrow(),
        );

        fixture
            .borrow()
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
        assert!(
            !fixture
                .borrow()
                .starts()
                .has_pending()
        );
    }

    #[test]
    fn forced_restart_waits_for_closed_and_requeues_latest_expansion() {
        let fixture = FormatFixture::new();
        let key = insert_job(fixture.borrow(), FormatJobState::ClosingForRestart(fake_job_id()));
        {
            fixture
                .borrow()
                .jobs()
                .with_registry_mut(|jobs| {
                    jobs.format_job_mut(key)
                        .expect("format job disappeared before close")
                        .expanded = OwnedFormatBytes::from_payload(b"printf newest")
                });
            assert!(
                !fixture
                    .borrow()
                    .starts()
                    .has_pending()
            );
            format_job_closed_for_key(fixture.borrow(), key);
            assert!(
                fixture
                    .borrow()
                    .starts()
                    .has_pending()
            );
            fixture
                .borrow()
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
        let fixture = FormatFixture::new();
        let key = insert_job(fixture.borrow(), FormatJobState::Idle);
        {
            let input = fixture.borrow();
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
            retire_format_job(fixture.borrow(), key);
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
            assert!(
                fixture
                    .borrow()
                    .starts()
                    .has_pending(),
                "stale tickets stay queued for cutoff accounting"
            );
            format_job_closed_for_key(fixture.borrow(), key);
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
        let fixture = FormatFixture::new();
        let key = insert_job(fixture.borrow(), FormatJobState::Retiring(Some(fake_job_id())));
        {
            let formats = fixture.borrow();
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
            format_job_closed_for_key(fixture.borrow(), key);
            formats
                .jobs()
                .with_registry(|jobs| {
                    assert!(
                        jobs.format_job(key)
                            .is_none()
                    )
                });
            format_job_closed_for_key(fixture.borrow(), key);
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
        let fixture = FormatFixture::new();
        let key = insert_job(fixture.borrow(), FormatJobState::ClosingForRestart(fake_job_id()));
        {
            fixture
                .mux()
                .pending_work()
                .begin_shutdown();
            format_job_closed_for_key(fixture.borrow(), key);
            assert!(
                !fixture
                    .borrow()
                    .starts()
                    .has_pending()
            );
            fixture
                .borrow()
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
        let fixture = FormatFixture::new();
        let key = insert_job(fixture.borrow(), FormatJobState::Retiring(None));
        {
            fixture
                .borrow()
                .jobs()
                .with_registry_mut(|jobs| jobs.detach_format_job_index(key));
            format_shutdown_jobs(fixture.borrow());
            fixture
                .borrow()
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
}
