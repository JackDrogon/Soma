//! Role-owned format-job storage and scoped raw-byte cache indexes.

use std::collections::BTreeMap;

use soma_id::identity::JobId;
use soma_id::model_key::{ClientKey, FormatJobKey};
use soma_log::log_bytes::LogBytes;
use soma_slots::slot_map::SlotMap;
use soma_text::c_string::c_string_bytes;

use super::format_job::{FormatJobState, OwnedFormatBytes};
use crate::format_start_request::StartRequestId;
use crate::jobs::cache_identity::{FormatJobScope, FormatTag};
use crate::jobs::format_job::FormatJob;

/// Owns retained format jobs and their scoped tag/command-byte cache indexes.
#[derive(Default)]
pub struct FormatJobRegistry {
    format_jobs: SlotMap<FormatJobKey, FormatJob>,
    format_job_index: BTreeMap<(FormatJobScope, FormatTag, Vec<u8>), FormatJobKey>,
}

/// Work selected by process release; the caller admits a restart or removes and drops the owner unborrowed.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ClosedAction {
    None,
    Restart,
    Remove,
}

/// Work selected after detaching a cache entry, without closing a process or dropping its owner.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RetireAction {
    None,
    Remove,
    Close(JobId),
}

impl FormatJobRegistry {
    /// Finds a process's retained cache owner, including owners awaiting restart or retirement.
    pub fn key_for_job(&self, job: JobId) -> Option<FormatJobKey> {
        self.format_jobs
            .iter()
            .find_map(|(key, owner)| {
                let process = match *owner.state() {
                    FormatJobState::Running(process)
                    | FormatJobState::ClosingForRestart(process)
                    | FormatJobState::Retiring(Some(process)) => process,
                    FormatJobState::Idle | FormatJobState::Queued(_) | FormatJobState::Retiring(None) => {
                        return None;
                    }
                };
                (process == job).then_some(key)
            })
    }

    /// Copies launch inputs only for the exact queued ticket, before cwd or process preparation.
    pub fn prepare_start(
        &self,
        key: FormatJobKey,
        request: StartRequestId,
    ) -> Option<(OwnedFormatBytes, Option<ClientKey>)> {
        let job = self.format_job(key)?;
        if !matches!(*job.state(), FormatJobState::Queued(id) if id == request) {
            return None;
        }
        Some((
            job.expanded()
                .clone(),
            job.client(),
        ))
    }

    /// Commits the launch result only to the ticket's surviving cache owner.
    pub fn accept_start(&mut self, key: FormatJobKey, request: StartRequestId, job: Option<JobId>) -> bool {
        self.format_job_mut(key)
            .is_some_and(|owner| owner.accept_start(request, job))
    }

    /// Caches the last sampled complete line and returns a client redraw request, throttled by `now`.
    /// Empty samples and stale keys do nothing; the caller applies redraw after releasing this borrow.
    pub fn update_output(&mut self, key: FormatJobKey, lines: Vec<Vec<u8>>, now: i64) -> Option<ClientKey> {
        let line = lines
            .into_iter()
            .last()?;
        let output = OwnedFormatBytes::from_payload(&line);
        let format_job = self.format_job_mut(key)?;
        soma_log::log_debug!(
            "format_job_update: {key:#x} {}: {}",
            LogBytes::new(c_string_bytes(
                format_job
                    .command()
                    .payload()
            )),
            LogBytes::new(c_string_bytes(output.payload()))
        );
        format_job.set_updated(true);
        format_job.set_out(Some(output));
        if format_job.status() && format_job.last() != now {
            format_job.set_last(now);
            format_job.client()
        } else {
            None
        }
    }

    /// Commits residual output without replacing an updated line with an empty C-string tail.
    /// Clears status and returns its redraw request; process release remains a separate transition.
    pub fn complete_output(&mut self, key: FormatJobKey, output: Vec<u8>) -> Option<ClientKey> {
        let output = OwnedFormatBytes::from_payload(&output);
        let format_job = self.format_job_mut(key)?;
        soma_log::log_debug!(
            "format_job_complete: {key:#x} {}: {}",
            LogBytes::new(c_string_bytes(
                format_job
                    .command()
                    .payload()
            )),
            LogBytes::new(c_string_bytes(output.payload()))
        );
        if output
            .payload()
            .first()
            .is_some_and(|byte| *byte != 0)
            || !format_job.updated()
        {
            format_job.set_out(Some(output));
        }
        let client = if format_job.status() { format_job.client() } else { None };
        format_job.set_status(false);
        client
    }

    /// Handles a released process using the shutdown fence read at this synchronous call site.
    /// Missing keys are harmless; shutdown removes rather than restarting any retained owner.
    pub(crate) fn closed(&mut self, key: FormatJobKey, shutting_down: bool) -> ClosedAction {
        let Some(format_job) = self.format_job_mut(key) else {
            return ClosedAction::None;
        };
        if shutting_down {
            format_job.set_state(FormatJobState::Retiring(None));
            return ClosedAction::Remove;
        }
        match *format_job.state() {
            FormatJobState::Running(_) => {
                format_job.set_state(FormatJobState::Idle);
                ClosedAction::None
            }
            FormatJobState::ClosingForRestart(_) => ClosedAction::Restart,
            FormatJobState::Retiring(Some(_)) => {
                format_job.set_state(FormatJobState::Retiring(None));
                ClosedAction::Remove
            }
            FormatJobState::Idle | FormatJobState::Queued(_) | FormatJobState::Retiring(None) => {
                ClosedAction::None
            }
        }
    }

    /// Records an admitted restart only after the old process has released its owner.
    /// # Panics
    /// Requires the retained owner still to be waiting for this synchronous restart admission.
    pub(crate) fn queue_restart(&mut self, key: FormatJobKey, request: StartRequestId, now: i64) {
        let format_job = self
            .format_job_mut(key)
            .expect("closing format job disappeared before restart");
        assert!(matches!(format_job.state(), FormatJobState::ClosingForRestart(_)));
        format_job.set_last(now);
        format_job.set_updated(false);
        format_job.set_state(FormatJobState::Queued(request));
    }

    /// Detaches lookup and client identity before selecting owner removal or an asynchronous close.
    /// Active owners remain retained until `closed`; stale keys require no work.
    pub(crate) fn retire(&mut self, key: FormatJobKey) -> RetireAction {
        if self
            .format_job(key)
            .is_none()
        {
            return RetireAction::None;
        }
        self.detach_format_job_index(key);
        let format_job = self
            .format_job_mut(key)
            .expect("detached format job owner disappeared");
        format_job.set_client(None);
        match *format_job.state() {
            FormatJobState::Running(handle) | FormatJobState::ClosingForRestart(handle) => {
                format_job.set_state(FormatJobState::Retiring(Some(handle)));
                RetireAction::Close(handle)
            }
            FormatJobState::Idle | FormatJobState::Queued(_) => {
                format_job.set_state(FormatJobState::Retiring(None));
                RetireAction::Remove
            }
            FormatJobState::Retiring(Some(handle)) => RetireAction::Close(handle),
            FormatJobState::Retiring(None) => RetireAction::Remove,
        }
    }

    /// Owns a format job and publishes its scoped tag/command-byte cache key atomically.
    /// Duplicate cache identities return the untouched value in `Err` without
    /// mutation. Ownership transfer alone does not start a job or invoke its callbacks.
    pub(crate) fn try_insert_format_job(
        &mut self,
        scope: FormatJobScope,
        tag: FormatTag,
        command: Vec<u8>,
        value: FormatJob,
    ) -> Result<FormatJobKey, FormatJob> {
        if self
            .format_job_index
            .keys()
            .any(|(entry_scope, entry_tag, entry_command)| {
                *entry_scope == scope && *entry_tag == tag && entry_command == &command
            })
        {
            return Err(value);
        }
        let key = self
            .format_jobs
            .insert(value);
        self.format_job_index
            .insert((scope, tag, command), key);
        Ok(key)
    }

    /// Borrows retained job storage even after cache retirement; stale/removed keys yield `None`.
    pub(crate) fn format_job(&self, key: FormatJobKey) -> Option<&FormatJob> {
        self.format_jobs
            .get(key)
    }

    /// Exclusively borrows retained format-job storage; stale or removed keys yield `None`.
    pub(crate) fn format_job_mut(&mut self, key: FormatJobKey) -> Option<&mut FormatJob> {
        self.format_jobs
            .get_mut(key)
    }

    /// Resolves an exact scope/tag/raw-command cache identity without allocating a command copy.
    /// Unindexed or retired jobs yield `None` even while their storage remains retained.
    pub(crate) fn format_job_key(
        &self,
        scope: FormatJobScope,
        tag: FormatTag,
        command: &[u8],
    ) -> Option<FormatJobKey> {
        self.format_job_index
            .iter()
            .find(|((entry_scope, entry_tag, entry_command), _)| {
                *entry_scope == scope && *entry_tag == tag && entry_command.as_slice() == command
            })
            .map(|(_, key)| *key)
    }

    /// Iterates indexed jobs for a scope in tag/command-byte order, excluding retired cache entries.
    pub(crate) fn format_job_keys(&self, scope: FormatJobScope) -> impl Iterator<Item = FormatJobKey> + '_ {
        self.format_job_index
            .iter()
            .filter(move |((entry_scope, _, _), _)| *entry_scope == scope)
            .map(|(_, key)| *key)
    }

    /// Iterates retained job keys in slot-storage order, including jobs awaiting close callbacks.
    pub fn format_job_keys_all(&self) -> impl Iterator<Item = FormatJobKey> + '_ {
        self.format_jobs
            .keys()
    }

    /// Retires cache lookup while keeping the owner alive for its job close callback.
    /// Missing or already retired keys are a no-op; replacement jobs can reuse the cache identity.
    pub(crate) fn detach_format_job_index(&mut self, key: FormatJobKey) {
        self.format_job_index
            .retain(|_, indexed_key| *indexed_key != key);
    }

    /// Detaches the owner and its byte-keyed index before returning the value.
    /// Callbacks and `Drop` must run only after this method returns.
    /// Returns `None` for stale/removed keys and preserves any replacement job's index.
    pub(crate) fn remove_format_job(&mut self, key: FormatJobKey) -> Option<FormatJob> {
        let value = self
            .format_jobs
            .remove(key)?;
        self.detach_format_job_index(key);
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use soma_id::identity::JobId;
    use soma_id::model_key::ClientKey;
    use soma_slots::key::Key;
    use soma_slots::slot_map::SlotMap;

    use super::{ClosedAction, FormatJobRegistry, FormatJobScope, FormatJobState, RetireAction};
    use crate::format_start_request::StartRequestId;
    use crate::jobs::cache_identity::FormatTag;
    use crate::jobs::format_job::FormatJob;
    use crate::test_fixtures::format_job_registry_fixture as format_job_fixture;

    fn client(slot: u32) -> ClientKey {
        let mut clients = SlotMap::<ClientKey, ()>::new();
        (0..slot)
            .map(|_| clients.insert(()))
            .last()
            .unwrap()
    }

    fn insert_job(registry: &mut FormatJobRegistry, state: FormatJobState) -> super::FormatJobKey {
        let mut job = format_job_fixture();
        job.set_state(state);
        job.set_client(Some(client(1)));
        job.set_status(true);
        registry
            .try_insert_format_job(
                FormatJobScope::Client(client(1)),
                FormatTag::None,
                b"printf old".to_vec(),
                job,
            )
            .unwrap_or_else(|_| panic!("format job fixture insertion failed"))
    }

    #[test]
    fn process_lookup_includes_closing_and_retiring_owners_but_not_inactive_entries() {
        let process = JobId::new(1).unwrap();
        let unknown = JobId::new(2).unwrap();
        let request = StartRequestId::new(7).unwrap();
        for state in [
            FormatJobState::Running(process),
            FormatJobState::ClosingForRestart(process),
            FormatJobState::Retiring(Some(process)),
        ] {
            let mut registry = FormatJobRegistry::default();
            let key = insert_job(&mut registry, state);
            registry.detach_format_job_index(key);
            assert_eq!(registry.key_for_job(process), Some(key));
            assert_eq!(registry.key_for_job(unknown), None);
            drop(registry.remove_format_job(key));
            assert_eq!(registry.key_for_job(process), None);
        }
        for state in [FormatJobState::Idle, FormatJobState::Queued(request), FormatJobState::Retiring(None)] {
            let mut registry = FormatJobRegistry::default();
            insert_job(&mut registry, state);
            assert_eq!(registry.key_for_job(process), None);
        }
    }

    /// C format.c:328,358 returns redraw work independently of output replacement and same-second throttling.
    #[test]
    fn output_steps_return_redraw_without_client_access() {
        let mut registry = FormatJobRegistry::default();
        let key = insert_job(&mut registry, FormatJobState::Idle);
        assert_eq!(registry.update_output(key, Vec::new(), 100), None);
        let job = registry
            .format_job(key)
            .unwrap();
        assert!(!job.updated());
        assert!(
            job.out()
                .is_none()
        );
        assert_eq!(job.last(), 0);

        assert_eq!(
            registry.update_output(key, vec![b"older".to_vec(), b"newest\xff\0suffix".to_vec()], 100),
            Some(client(1))
        );
        assert_eq!(registry.update_output(key, vec![b"same second\xfe".to_vec()], 100), None);
        let job = registry
            .format_job(key)
            .unwrap();
        assert_eq!(
            job.out()
                .as_ref()
                .unwrap()
                .payload(),
            b"same second\xfe"
        );
        assert!(job.updated());
        assert_eq!(job.last(), 100);
        assert!(job.status());

        assert_eq!(registry.complete_output(key, b"\0ignored".to_vec()), Some(client(1)));
        let job = registry
            .format_job(key)
            .unwrap();
        assert_eq!(
            job.out()
                .as_ref()
                .unwrap()
                .payload(),
            b"same second\xfe"
        );
        assert!(!job.status());
        assert!(matches!(job.state(), FormatJobState::Idle));
        assert_eq!(registry.complete_output(key, b"tail\xff".to_vec()), None);
        let job = registry
            .format_job_mut(key)
            .unwrap();
        assert_eq!(
            job.out()
                .as_ref()
                .unwrap()
                .payload(),
            b"tail\xff"
        );
        job.set_updated(false);
        assert_eq!(registry.complete_output(key, Vec::new()), None);
        let job = registry
            .format_job(key)
            .unwrap();
        assert_eq!(
            job.out()
                .as_ref()
                .unwrap()
                .payload(),
            b""
        );

        drop(registry.remove_format_job(key));
        assert_eq!(registry.update_output(key, vec![b"late".to_vec()], 101), None);
        assert_eq!(registry.complete_output(key, b"late".to_vec()), None);
    }

    /// C format.c:437 restarts only after release; ticket admission remains outside the state step.
    #[test]
    fn closed_restart_waits_for_an_admitted_ticket() {
        let mut registry = FormatJobRegistry::default();
        let process = JobId::new(1).unwrap();
        let request = StartRequestId::new(7).unwrap();
        let key = insert_job(&mut registry, FormatJobState::ClosingForRestart(process));
        registry
            .format_job_mut(key)
            .unwrap()
            .set_updated(true);

        assert_eq!(registry.closed(key, false), ClosedAction::Restart);
        let job = registry
            .format_job(key)
            .unwrap();
        assert!(matches!(*job.state(), FormatJobState::ClosingForRestart(id) if id == process));
        assert_eq!(job.last(), 0);
        assert!(job.updated());

        registry.queue_restart(key, request, 200);
        let job = registry
            .format_job(key)
            .unwrap();
        assert!(matches!(*job.state(), FormatJobState::Queued(id) if id == request));
        assert_eq!(job.last(), 200);
        assert!(!job.updated());
        assert_eq!(
            registry
                .format_job_keys_all()
                .count(),
            1
        );
    }

    /// Process release idles running jobs, ignores inactive owners and lets shutdown override every state.
    #[test]
    fn closed_step_preserves_inactive_owners_and_shutdown_prevents_restart() {
        let process = JobId::new(1).unwrap();
        let request = StartRequestId::new(7).unwrap();
        for shutting_down in [false, true] {
            for (state, expected) in [
                (FormatJobState::Idle, ClosedAction::None),
                (FormatJobState::Queued(request), ClosedAction::None),
                (FormatJobState::Running(process), ClosedAction::None),
                (FormatJobState::ClosingForRestart(process), ClosedAction::Restart),
                (FormatJobState::Retiring(Some(process)), ClosedAction::Remove),
                (FormatJobState::Retiring(None), ClosedAction::None),
            ] {
                let mut registry = FormatJobRegistry::default();
                let was_running = matches!(state, FormatJobState::Running(_));
                let key = insert_job(&mut registry, state);
                let expected = if shutting_down { ClosedAction::Remove } else { expected };
                assert_eq!(registry.closed(key, shutting_down), expected);
                assert_eq!(
                    registry
                        .format_job_keys_all()
                        .count(),
                    1
                );
                if shutting_down || expected == ClosedAction::Remove {
                    assert!(matches!(
                        registry
                            .format_job(key)
                            .unwrap()
                            .state(),
                        FormatJobState::Retiring(None)
                    ));
                } else if was_running {
                    assert!(matches!(
                        registry
                            .format_job(key)
                            .unwrap()
                            .state(),
                        FormatJobState::Idle
                    ));
                }
                drop(registry.remove_format_job(key));
                assert_eq!(registry.closed(key, shutting_down), ClosedAction::None);
            }
        }
    }

    /// C format.c:462,515 detaches lookup and client before close; Rust retains the owner until release.
    #[test]
    fn retirement_returns_close_before_owner_removal_and_suppresses_late_redraw() {
        let process = JobId::new(1).unwrap();
        for state in [
            FormatJobState::Running(process),
            FormatJobState::ClosingForRestart(process),
            FormatJobState::Retiring(Some(process)),
        ] {
            let mut registry = FormatJobRegistry::default();
            let key = insert_job(&mut registry, state);
            assert_eq!(registry.retire(key), RetireAction::Close(process));
            assert_eq!(
                registry.format_job_key(FormatJobScope::Client(client(1)), FormatTag::None, b"printf old"),
                None
            );
            let job = registry
                .format_job(key)
                .unwrap();
            assert_eq!(job.client(), None);
            assert!(matches!(*job.state(), FormatJobState::Retiring(Some(id)) if id == process));
            assert_eq!(
                registry
                    .format_job_keys_all()
                    .count(),
                1
            );
            assert_eq!(registry.update_output(key, vec![b"late line".to_vec()], 100), None);
            assert_eq!(
                registry
                    .format_job(key)
                    .unwrap()
                    .last(),
                100
            );
            assert_eq!(registry.complete_output(key, b"late tail".to_vec()), None);
            assert_eq!(registry.closed(key, false), ClosedAction::Remove);
            assert_eq!(
                registry
                    .format_job_keys_all()
                    .count(),
                1
            );
            drop(registry.remove_format_job(key));
            assert_eq!(
                registry
                    .format_job_keys_all()
                    .count(),
                0
            );
            assert_eq!(registry.retire(key), RetireAction::None);
            assert_eq!(registry.closed(key, false), ClosedAction::None);
        }
    }

    #[test]
    fn format_jobs_use_owned_byte_indexes_and_reject_stale_keys() {
        let mut registry = FormatJobRegistry::default();
        let role_command = vec![b'p', 0xff, b'q'];
        let client_command = vec![0xfe, b'x'];
        let role = registry
            .try_insert_format_job(
                FormatJobScope::Role,
                FormatTag::None,
                role_command.clone(),
                format_job_fixture(),
            )
            .unwrap_or_else(|_| panic!("role format job insertion failed"));
        let client_scope = FormatJobScope::Client(client(1));
        let client_job = registry
            .try_insert_format_job(client_scope, FormatTag::None, client_command.clone(), format_job_fixture())
            .unwrap_or_else(|_| panic!("client format job insertion failed"));

        assert_eq!(registry.format_job_key(FormatJobScope::Role, FormatTag::None, &role_command), Some(role));
        assert_eq!(registry.format_job_key(client_scope, FormatTag::None, &client_command), Some(client_job));
        assert_eq!(
            registry
                .format_job_keys(FormatJobScope::Role)
                .collect::<Vec<_>>(),
            vec![role]
        );
        assert!(
            registry
                .try_insert_format_job(
                    FormatJobScope::Role,
                    FormatTag::None,
                    role_command.clone(),
                    format_job_fixture()
                )
                .is_err(),
            "duplicate byte index was accepted"
        );

        drop(
            registry
                .remove_format_job(role)
                .expect("format job removal failed"),
        );
        let replacement = registry
            .try_insert_format_job(
                FormatJobScope::Role,
                FormatTag::None,
                role_command.clone(),
                format_job_fixture(),
            )
            .unwrap_or_else(|_| panic!("replacement format job insertion failed"));
        assert_eq!(
            replacement
                .data()
                .slot(),
            role.data()
                .slot()
        );
        assert_eq!(
            replacement
                .data()
                .generation(),
            role.data()
                .generation()
                + 1
        );
        assert!(
            registry
                .format_job(role)
                .is_none()
        );
        assert!(
            registry
                .format_job_mut(role)
                .is_none()
        );
        assert_eq!(
            registry.format_job_key(FormatJobScope::Role, FormatTag::None, &role_command),
            Some(replacement)
        );
    }

    #[test]
    fn retiring_format_owner_survives_cache_replacement() {
        let mut registry = FormatJobRegistry::default();
        let command = vec![b'x', 0xff];
        let old = registry
            .try_insert_format_job(FormatJobScope::Role, FormatTag::None, command.clone(), format_job_fixture())
            .unwrap_or_else(|_| panic!("format job insertion failed"));
        let address = registry
            .format_job(old)
            .unwrap() as *const FormatJob;

        registry.detach_format_job_index(old);
        assert!(
            registry
                .format_job_key(FormatJobScope::Role, FormatTag::None, &command)
                .is_none()
        );
        assert_eq!(
            registry
                .format_job_keys(FormatJobScope::Role)
                .count(),
            0
        );
        assert_eq!(
            registry
                .format_job(old)
                .unwrap() as *const FormatJob,
            address
        );

        let replacement = registry
            .try_insert_format_job(FormatJobScope::Role, FormatTag::None, command.clone(), format_job_fixture())
            .unwrap_or_else(|_| panic!("replacement insertion failed"));
        assert_ne!(old, replacement);
        drop(
            registry
                .remove_format_job(old)
                .expect("retiring owner disappeared"),
        );
        assert_eq!(registry.format_job_key(FormatJobScope::Role, FormatTag::None, &command), Some(replacement));
        assert!(
            registry
                .format_job(replacement)
                .is_some()
        );
    }
}
