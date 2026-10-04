use super::*;
use crate::process::job::{JobCommand, JobFlags, JobSpec};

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

pub(super) enum FormatJobState {
    Idle,
    Queued(StartRequestId),
    Running(JobId),
    ClosingForRestart(JobId),
    Retiring(Option<JobId>),
}

#[derive(Clone)]
pub(super) struct OwnedFormatBytes {
    bytes: std::sync::Arc<[u8]>,
}

impl OwnedFormatBytes {
    pub(super) fn from_payload(payload: &[u8]) -> Self {
        Self {
            bytes: payload.into(),
        }
    }

    pub(super) fn payload(&self) -> &[u8] {
        &self.bytes
    }
}

impl FormatJob {
    fn mark_client_status(core: &CoreState, client: Option<ClientKey>) {
        if let Some(client) = client {
            core.with_registry_mut(|registry| {
                if let Some(client) = registry.client_mut(client) {
                    client.request_status_redraw();
                }
            });
        }
    }

    fn new(client: Option<ClientKey>, command: OwnedFormatBytes, expanded: OwnedFormatBytes) -> Self {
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

fn format_job_update(job: JobId, key: FormatJobKey, io: &mut crate::app::driver::IoContext<'_>) {
    let lines = io
        .jobs_mut()
        .take_lines(job)
        .unwrap_or_default();
    let Some(line) = lines
        .into_iter()
        .last()
    else {
        return;
    };
    let output = OwnedFormatBytes::from_payload(&line);
    let now = jiff::Timestamp::now().as_second();
    let client = io
        .core()
        .with_registry_mut(|registry| {
            let format_job = registry.format_job_mut(key)?;
            crate::log_debug!(
                "format_job_update: {:p} {}: {}",
                format_job,
                LogBytes(c_string_bytes(
                    format_job
                        .command
                        .payload()
                )),
                LogBytes(c_string_bytes(output.payload()))
            );
            format_job.updated = true;
            format_job.out = Some(output);
            if format_job.status && format_job.last != now {
                format_job.last = now;
                format_job.client
            } else {
                None
            }
        });
    FormatJob::mark_client_status(io.core(), client);
}

fn format_job_complete(job: JobId, key: FormatJobKey, io: &mut crate::app::driver::IoContext<'_>) {
    let output = OwnedFormatBytes::from_payload(
        &io.jobs_mut()
            .take_output(job)
            .unwrap_or_default(),
    );
    let client = io
        .core()
        .with_registry_mut(|registry| {
            let format_job = registry.format_job_mut(key)?;
            crate::log_debug!(
                "format_job_complete: {:p} {}: {}",
                format_job,
                LogBytes(c_string_bytes(
                    format_job
                        .command
                        .payload()
                )),
                LogBytes(c_string_bytes(output.payload()))
            );
            if output
                .payload()
                .first()
                .is_some_and(|byte| *byte != 0)
                || !format_job.updated
            {
                format_job.out = Some(output);
            }
            let client = if format_job.status { format_job.client } else { None };
            format_job.status = false;
            client
        });
    FormatJob::mark_client_status(io.core(), client);
}

fn format_job_cwd(core: &CoreState, client: Option<ClientKey>) -> BString {
    if !core.with_config_state(|config| config.is_finished())
        && let Some(client) = core.cfg_client()
    {
        let cwd = core.with_registry(|registry| {
            registry
                .client(client)
                .and_then(|client| {
                    client
                        .cwd()
                        .map(BString::from)
                })
        });
        if let Some(cwd) = cwd {
            return cwd;
        }
    }
    let cwd = core.with_registry(|registry| {
        let client = registry.client(client?)?;
        match client
            .session_key()
            .and_then(|key| registry.session(key))
        {
            Some(session) => session
                .cwd()
                .map(BString::from),
            None => client
                .cwd()
                .map(BString::from),
        }
    });
    match cwd {
        Some(cwd) => cwd,
        None => core
            .home()
            .unwrap_or_else(|| BString::from(b"/")),
    }
}

fn enqueue_format_start(core: &CoreState, key: FormatJobKey) -> StartRequestId {
    let request = core.try_enqueue_format_start(key);
    request.unwrap_or_else(|_| crate::fatalx!("format start queue allocation failed"))
}

pub(crate) fn format_job_dispatch(driver: &mut crate::app::driver::RoleDriver, remaining: &mut usize) {
    while let Some(request) = driver.pop_format_start(remaining) {
        format_job_start(request, &mut driver.io_context());
    }
}

fn format_job_start(request: FormatStartRequest, io: &mut crate::app::driver::IoContext<'_>) {
    let Some((expanded, client)) = io
        .core()
        .with_registry_mut(|registry| {
            let format_job = registry.format_job_mut(request.job)?;
            if !matches!(format_job.state, FormatJobState::Queued(id) if id == request.id) {
                return None;
            }
            Some((
                format_job
                    .expanded
                    .clone(),
                format_job.client,
            ))
        })
    else {
        return;
    };
    let cwd = format_job_cwd(io.core(), client);
    let cleanup = io
        .core()
        .cleanup_token();
    let job = job_run(
        io,
        JobSpec {
            cwd: Some(&cwd),
            flags: JobFlags::NOWAIT,
            ..JobSpec::new(JobCommand::Shell(expanded.payload()))
        },
        JobCallbacks::default()
            .on_update(move |job, io| format_job_update(job, request.job, io))
            .on_complete(move |job, io| format_job_complete(job, request.job, io))
            .on_release(move || {
                if let Some(core) = cleanup.upgrade() {
                    format_job_closed_for_key(&core, request.job);
                }
            }),
    );
    let accepted = io
        .core()
        .with_registry_mut(|registry| {
            let Some(format_job) = registry.format_job_mut(request.job) else {
                return false;
            };
            if !matches!(format_job.state, FormatJobState::Queued(id) if id == request.id) {
                return false;
            }
            if let Some(job) = job {
                format_job.state = FormatJobState::Running(job);
            } else {
                let mut output = Vec::with_capacity(
                    format_job
                        .command
                        .payload()
                        .len()
                        + 22,
                );
                output.extend_from_slice(b"<'");
                output.extend_from_slice(
                    format_job
                        .command
                        .payload(),
                );
                output.extend_from_slice(b"' didn't start>");
                format_job.out = Some(OwnedFormatBytes::from_payload(&output));
                format_job.state = FormatJobState::Idle;
            }
            true
        });
    if !accepted && let Some(job) = job {
        io.core()
            .enqueue_job_request(JobRequest::Close(job));
    }
}

pub(super) fn format_job_closed_for_key(core: &CoreState, key: FormatJobKey) {
    enum ClosedAction {
        None,
        Restart,
        Remove,
    }

    let action = core.with_registry_mut(|registry| {
        let Some(format_job) = registry.format_job_mut(key) else {
            return ClosedAction::None;
        };
        if core.is_shutting_down() {
            format_job.state = FormatJobState::Retiring(None);
            return ClosedAction::Remove;
        }
        match format_job.state {
            FormatJobState::Running(_) => {
                format_job.state = FormatJobState::Idle;
                ClosedAction::None
            }
            FormatJobState::ClosingForRestart(_) => ClosedAction::Restart,
            FormatJobState::Retiring(Some(_)) => {
                format_job.state = FormatJobState::Retiring(None);
                ClosedAction::Remove
            }
            FormatJobState::Idle | FormatJobState::Queued(_) | FormatJobState::Retiring(None) => {
                ClosedAction::None
            }
        }
    });
    match action {
        ClosedAction::None => {}
        ClosedAction::Restart => {
            let request = enqueue_format_start(core, key);
            core.with_registry_mut(|registry| {
                let format_job = registry
                    .format_job_mut(key)
                    .expect("closing format job disappeared before restart");
                assert!(matches!(format_job.state, FormatJobState::ClosingForRestart(_)));
                format_job.last = jiff::Timestamp::now().as_second();
                format_job.updated = false;
                format_job.state = FormatJobState::Queued(request);
            });
        }
        ClosedAction::Remove => {
            let retired = core
                .with_registry_mut(|registry| registry.remove_format_job(key))
                .expect("retiring format job owner disappeared");
            drop(retired);
        }
    }
}

/// Expands job commands before scheduling their existing cache entry.
pub(super) struct JobExpander<'e, 'tree, 'core> {
    expander: &'e mut Expander<'tree, 'core>,
}

impl<'e, 'tree, 'core> JobExpander<'e, 'tree, 'core> {
    /// Borrows the engine so recursive job expansion keeps the parent limits.
    pub(super) fn new(expander: &'e mut Expander<'tree, 'core>) -> Self {
        Self {
            expander,
        }
    }

    /// Expands the command before updating and scheduling its cached job.
    pub(super) fn output(&mut self, command_bytes: &[u8]) -> BString {
        let mut next = self
            .expander
            .state();
        let tree = self
            .expander
            .tree_mut();
        let FormatContext::Jobs = tree.context() else {
            unreachable!("NoJobs format reached format job expansion");
        };
        if tree
            .core()
            .is_shutting_down()
        {
            return BString::default();
        }
        let client = tree.job_client_key();
        let scope = client.map_or(FormatJobScope::Role, FormatJobScope::Client);
        let command = OwnedFormatBytes::from_payload(command_bytes);
        let command_key = command
            .payload()
            .to_vec();
        next.flags |= ExpandFlags::NO_JOBS | ExpandFlags::NO_CYCLE;
        next.flags &= !ExpandFlags::TIME;
        let expanded = Expander::with_state(tree, next).expand_bytes(command_bytes);
        let expanded = OwnedFormatBytes::from_payload(&expanded);
        let mut pending_expanded = Some(expanded);
        let core = tree.core();

        let existing = core.with_registry(|registry| registry.format_job_key(scope, tree.tag(), &command_key));
        let (key, created) = if let Some(key) = existing {
            (key, false)
        } else {
            let inserted = core.with_registry_mut(|registry| {
                registry.try_insert_format_job(
                    scope,
                    tree.tag(),
                    command_key,
                    Box::new(FormatJob::new(
                        client,
                        command,
                        pending_expanded
                            .take()
                            .expect("new format job missing expansion"),
                    )),
                )
            });
            let key = match inserted {
                Ok(key) => key,
                Err(_) => crate::fatalx!("format job registry allocation failed"),
            };
            (key, true)
        };

        enum RequestAction {
            None,
            Enqueue,
            Close(JobId),
        }

        let now = jiff::Timestamp::now().as_second();
        let action = core.with_registry_mut(|registry| {
            let format_job = registry
                .format_job_mut(key)
                .expect("indexed format job disappeared");
            let changed = if created {
                true
            } else if format_job
                .expanded
                .payload()
                != pending_expanded
                    .as_ref()
                    .expect("existing format job missing expansion")
                    .payload()
            {
                format_job.expanded = pending_expanded
                    .take()
                    .expect("existing format job missing changed expansion");
                true
            } else {
                false
            };
            let force = created
                || changed
                || tree
                    .flags()
                    .contains(FormatFlags::FORCE);
            let action = match format_job.state {
                FormatJobState::Idle if force || format_job.last != now => RequestAction::Enqueue,
                FormatJobState::Running(handle) if force => {
                    format_job.state = FormatJobState::ClosingForRestart(handle);
                    RequestAction::Close(handle)
                }
                FormatJobState::Running(_)
                    if now - format_job.last > 1
                        && format_job
                            .out
                            .is_none() =>
                {
                    let mut output = Vec::with_capacity(
                        format_job
                            .command
                            .payload()
                            .len()
                            + 18,
                    );
                    output.extend_from_slice(b"<'");
                    output.extend_from_slice(
                        format_job
                            .command
                            .payload(),
                    );
                    output.extend_from_slice(b"' not ready>");
                    format_job.out = Some(OwnedFormatBytes::from_payload(&output));
                    RequestAction::None
                }
                FormatJobState::Idle
                | FormatJobState::Queued(_)
                | FormatJobState::Running(_)
                | FormatJobState::ClosingForRestart(_)
                | FormatJobState::Retiring(_) => RequestAction::None,
            };
            if !matches!(action, RequestAction::None) {
                format_job.last = now;
                format_job.updated = false;
            }
            if tree
                .flags()
                .contains(FormatFlags::STATUS)
            {
                format_job.status = true;
            }
            action
        });
        match action {
            RequestAction::None => {}
            RequestAction::Enqueue => {
                let request = enqueue_format_start(core, key);
                core.with_registry_mut(|registry| {
                    let format_job = registry
                        .format_job_mut(key)
                        .expect("queued format job disappeared");
                    assert!(matches!(format_job.state, FormatJobState::Idle));
                    format_job.state = FormatJobState::Queued(request);
                });
            }
            RequestAction::Close(job) => core.enqueue_job_request(JobRequest::Close(job)),
        }

        let output = core.with_registry(|registry| {
            registry
                .format_job(key)
                .and_then(|format_job| {
                    format_job
                        .out
                        .as_ref()
                })
                .cloned()
        });
        match output {
            Some(output) => Expander::with_state(tree, next).expand_bytes(output.payload()),
            None => BString::default(),
        }
    }
}

pub(super) fn retire_format_job(core: &CoreState, key: FormatJobKey) {
    enum RetireAction {
        None,
        Remove,
        Close(JobId),
    }

    let action = core.with_registry_mut(|registry| {
        if registry
            .format_job(key)
            .is_none()
        {
            return RetireAction::None;
        }
        registry.detach_format_job_index(key);
        let format_job = registry
            .format_job_mut(key)
            .expect("detached format job owner disappeared");
        format_job.client = None;
        match format_job.state {
            FormatJobState::Running(handle) | FormatJobState::ClosingForRestart(handle) => {
                format_job.state = FormatJobState::Retiring(Some(handle));
                RetireAction::Close(handle)
            }
            FormatJobState::Idle | FormatJobState::Queued(_) => {
                format_job.state = FormatJobState::Retiring(None);
                RetireAction::Remove
            }
            FormatJobState::Retiring(Some(handle)) => RetireAction::Close(handle),
            FormatJobState::Retiring(None) => RetireAction::Remove,
        }
    });
    match action {
        RetireAction::None => {}
        RetireAction::Remove => {
            let retired = core
                .with_registry_mut(|registry| registry.remove_format_job(key))
                .expect("detached format job owner disappeared");
            drop(retired);
        }
        RetireAction::Close(job) => core.enqueue_job_request(JobRequest::Close(job)),
    }
}

pub(crate) fn format_shutdown_jobs(core: &CoreState) {
    let keys = core.with_registry(|registry| {
        registry
            .format_job_keys_all()
            .collect::<Vec<_>>()
    });
    for key in keys {
        retire_format_job(core, key);
    }
}

fn format_job_tidy(core: &CoreState, scope: FormatJobScope, force: bool) {
    let now = jiff::Timestamp::now().as_second();
    let keys = core.with_registry(|registry| {
        registry
            .format_job_keys(scope)
            .collect::<Vec<_>>()
    });
    for key in keys {
        let expired = core.with_registry(|registry| {
            registry
                .format_job(key)
                .is_some_and(|job| force || (job.last <= now && now - job.last >= 3600))
        });
        if expired {
            retire_format_job(core, key);
        }
    }
}
pub fn format_tidy_jobs(core: &CoreState) {
    format_job_tidy(core, FormatJobScope::Role, false);
    let clients = core.with_registry(|registry| registry.client_keys());
    for client in clients {
        format_job_tidy(core, FormatJobScope::Client(client), false);
    }
}
pub fn format_lost_client(core: &CoreState, client: ClientKey) {
    format_job_tidy(core, FormatJobScope::Client(client), true);
}

#[cfg(test)]
pub(crate) mod registry_fixture {
    use super::*;

    /// An idle job built through the same constructor as the expansion cache.
    pub(crate) fn format_job_registry_fixture() -> Box<FormatJob> {
        Box::new(FormatJob::new(
            None,
            OwnedFormatBytes::from_payload(b"printf old"),
            OwnedFormatBytes::from_payload(b"printf old"),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::driver::{RoleDriver, run_role};
    use crate::format::test_support::assert_child_started;
    use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
    use std::io;
    use std::path::Path;
    use std::process::Command;
    use tokio::time::{sleep, timeout};

    mod cache_identity {
        use super::*;
        use crate::mux::{PaneId, WindowId};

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
                let mut tree = FormatTree::new(&core, None, None, tag, FormatFlags::empty());
                let output = tree.expand(b"#(printf shared)");

                // Then
                assert!(output.is_empty(), "new job returned output {output:?}");
                assert_eq!(
                    core.with_registry(|registry| registry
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
                let mut tree = FormatTree::new(&core, None, None, tag, FormatFlags::empty());
                let output = tree.expand(b"#(printf shared)");

                // Then
                assert!(output.is_empty(), "new job returned output {output:?}");
                assert_eq!(
                    core.with_registry(|registry| registry
                        .format_job_keys_all()
                        .count()),
                    expected_jobs,
                    "wrong cache sharing for {tag:?}"
                );
            }
        }
    }

    mod recursive_expansion {
        use super::*;

        /// Given a time-expanded status tree, when a job command expands, then time, nested jobs and cycles are disabled.
        #[test]
        fn commands_suppress_time_nested_jobs_and_cycle_frames() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut tree = FormatTree::new(&core, None, None, FormatTag::None, FormatFlags::STATUS);
            let mut expander = Expander::new(&mut tree, ExpandFlags::TIME);
            let command = b"printf %% #{A:frame} #(printf nested)";
            // When
            let output = JobExpander::new(&mut expander).output(command);
            // Then
            assert!(output.is_empty(), "new job unexpectedly had output {output:?}");
            core.with_registry(|registry| {
                let keys: Vec<_> = registry
                    .format_job_keys_all()
                    .collect();
                assert_eq!(keys.len(), 1, "nested job was scheduled");
                let job = registry
                    .format_job(keys[0])
                    .unwrap();
                assert!(job.status, "status tree did not mark its job");
                assert_eq!(
                    job.expanded
                        .payload(),
                    b"printf %%  ",
                    "command expansion changed"
                );
            });
        }
    }

    mod client_status {
        use super::*;
        use crate::app::server_client::ClientFlags;
        use crate::app::server_client::test_support::register_test_client_with_flags;

        /// Given a client with unrelated state flags, when a format job marks its status,
        /// then only status redraw is added and an absent owner is harmless.
        #[test]
        fn status_redraw_preserves_unrelated_client_flags() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let original = ClientFlags::CONTROL | ClientFlags::READ_ONLY;
            let client = register_test_client_with_flags(&core, b"job-client", original);

            // When
            FormatJob::mark_client_status(&core, None);
            FormatJob::mark_client_status(&core, Some(client));

            // Then
            let flags = core.with_registry(|registry| {
                registry
                    .client(client)
                    .unwrap()
                    .flags()
            });
            assert_eq!(flags, original | ClientFlags::REDRAW_STATUS, "{flags:?}");
        }
    }

    const ACTIVE_SHUTDOWN_CHILD_ENV: &str = "SOMA_WP8_FORMAT_SHUTDOWN_CHILD";
    const ACTIVE_SHUTDOWN_CHILD_TEST: &str =
        "format::jobs::tests::active_format_shutdown_fences_job_and_releases_owner_child";

    fn insert_job(core: &CoreState, state: FormatJobState) -> FormatJobKey {
        let mut job = registry_fixture::format_job_registry_fixture();
        job.state = state;
        match core.with_registry_mut(|registry| {
            registry.try_insert_format_job(FormatJobScope::Role, FormatTag::None, b"printf old".to_vec(), job)
        }) {
            Ok(key) => key,
            Err(_) => panic!("format job fixture insertion failed"),
        }
    }

    fn fake_job_id() -> JobId {
        JobId::new(1).expect("test job id is nonzero")
    }

    fn run_isolated_child(environment: &str, test: &str) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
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
            owner.with_registry_mut(|registry| {
                registry
                    .format_job_mut(key)
                    .expect("format job disappeared before close")
                    .expanded = OwnedFormatBytes::from_payload(b"printf newest")
            });
            assert!(!owner.has_format_start());
            format_job_closed_for_key(&owner, key);
            assert!(owner.has_format_start());
            owner.with_registry(|registry| {
                let job = registry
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
            let request = owner
                .try_enqueue_format_start(key)
                .expect("format start fixture enqueue failed");
            owner.with_registry_mut(|registry| {
                registry
                    .format_job_mut(key)
                    .expect("format job disappeared before queue")
                    .state = FormatJobState::Queued(request)
            });
            retire_format_job(&owner, key);
            owner.with_registry(|registry| {
                assert!(
                    registry
                        .format_job_key(FormatJobScope::Role, FormatTag::None, b"printf old")
                        .is_none()
                );
                assert!(
                    registry
                        .format_job(key)
                        .is_none()
                );
            });
            assert!(owner.has_format_start(), "stale tickets stay queued for cutoff accounting");
            format_job_closed_for_key(&owner, key);
            owner.with_registry(|registry| {
                assert!(
                    registry
                        .format_job(key)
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
            owner.with_registry_mut(|registry| registry.detach_format_job_index(key));
            owner.with_registry(|registry| {
                assert!(
                    registry
                        .format_job_key(FormatJobScope::Role, FormatTag::None, b"printf old")
                        .is_none()
                );
                assert!(
                    registry
                        .format_job(key)
                        .is_some()
                );
            });
            format_job_closed_for_key(&owner, key);
            owner.with_registry(|registry| {
                assert!(
                    registry
                        .format_job(key)
                        .is_none()
                )
            });
            format_job_closed_for_key(&owner, key);
            owner.with_registry(|registry| {
                assert!(
                    registry
                        .format_job(key)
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
            owner.with_registry(|registry| {
                assert!(
                    registry
                        .format_job(key)
                        .is_none()
                );
                assert_eq!(
                    registry
                        .format_job_keys_all()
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
            owner.with_registry_mut(|registry| registry.detach_format_job_index(key));
            format_shutdown_jobs(&owner);
            owner.with_registry(|registry| {
                assert_eq!(
                    registry
                        .format_job_keys_all()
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
        *owner
            .global_environment()
            .borrow_mut() = crate::environment::Environment::default();
        owner.set_socket_path(
            b"/tmp/soma-format-job-test"
                .as_slice()
                .into(),
        );
        assert!(!owner.with_config_state(crate::config::cfg::ConfigState::is_finished));
        run_role(|| async move {
            let mut driver = RoleDriver::start(owner).expect("failed to start format shutdown driver");
            let cleanup = driver
                .io_context()
                .core()
                .cleanup_token();
            let key = insert_job(
                driver
                    .io_context()
                    .core(),
                FormatJobState::Idle,
            );
            let job = job_run(
                &mut driver.io_context(),
                JobSpec {
                    flags: JobFlags::NOWAIT,
                    ..JobSpec::new(JobCommand::Shell(b"sleep 30"))
                },
                JobCallbacks::default()
                    .on_update(move |job, io| format_job_update(job, key, io))
                    .on_complete(move |job, io| format_job_complete(job, key, io))
                    .on_release(move || {
                        if let Some(core) = cleanup.upgrade() {
                            format_job_closed_for_key(&core, key);
                        }
                    }),
            )
            .expect("active format job did not start");
            driver
                .io_context()
                .core()
                .with_registry_mut(|registry| {
                    registry
                        .format_job_mut(key)
                        .expect("format owner disappeared before shutdown")
                        .state = FormatJobState::Running(job)
                });
            timeout(Duration::from_secs(3), driver.close_pending_owners())
                .await
                .expect("format owner shutdown exceeded test deadline")
                .expect("format owner shutdown failed");
            driver
                .io_context()
                .core()
                .with_registry(|registry| {
                    assert_eq!(
                        registry
                            .format_job_keys_all()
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
