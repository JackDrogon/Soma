use super::format_job::{FormatJobState, enqueue_format_start};
use super::{FormatJob, FormatJobScope, OwnedFormatBytes};
use crate::format::expander::ExpandFlags;
use crate::format::{Expander, FormatBorrow, FormatContext, FormatFlags, FormatTree};
use crate::kernel::identity::JobId;
use crate::kernel::model_key::{ClientKey, FormatJobKey};
use crate::process::JobRequest;
use bstr::BString;

/// Expands job commands before scheduling their existing cache entry.
pub(in crate::format) struct JobExpander<'e, 'tree, 'core> {
    expander: &'e mut Expander<'tree, 'core>,
}

/// Scheduling effect selected under the cache borrow and applied only after that borrow ends.
enum RequestAction {
    None,
    Enqueue,
    Close(JobId),
}

impl<'e, 'tree, 'core> JobExpander<'e, 'tree, 'core> {
    /// Borrows the engine so recursive job expansion keeps the parent limits.
    pub(in crate::format) fn new(expander: &'e mut Expander<'tree, 'core>) -> Self {
        Self {
            expander,
        }
    }

    /// Expands the command before updating and scheduling its cached job.
    /// Port of `format_job_get()`. Cache identity uses client scope, tree tag and original bytes.
    /// Nested command and output expansion suppresses jobs, time formatting and animation.
    /// Returns empty bytes during shutdown or before output arrives; forced changes close a running
    /// process before requeuing, and slow or failed starts expose cached diagnostic text.
    /// # Panics
    /// Requires a jobs-enabled tree; panics if the synchronous cache admission invariants are broken.
    pub(in crate::format) fn output(&mut self, command_bytes: &[u8]) -> BString {
        // Step 1: expand the command without nested jobs, time formatting or animation effects.
        let mut next = self
            .expander
            .state();
        let tree = self
            .expander
            .tree_mut();
        let FormatContext::Jobs = tree.context() else {
            unreachable!("NoJobs format reached format job expansion");
        };
        let borrow = tree.borrow();
        if borrow
            .pending()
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
        let borrow = tree.borrow();
        // Step 2: refresh the cache under short borrows, then perform scheduling effects outside them.
        let (key, created) = Self::cache_entry(tree, scope, client, command_key, command, &mut pending_expanded);
        let now = jiff::Timestamp::now().as_second();
        let action = borrow.with_format_jobs_mut(|jobs| {
            let format_job = jobs
                .format_job_mut(key)
                .expect("indexed format job disappeared");
            Self::refresh_job(format_job, created, &mut pending_expanded, tree.flags(), now)
        });
        Self::apply_request(borrow, key, action);

        // Step 3: snapshot cached output before expansion can re-enter the same registry.
        let output = borrow.with_format_jobs(|jobs| {
            jobs.format_job(key)
                .and_then(|format_job| {
                    format_job
                        .out()
                        .as_ref()
                })
                .cloned()
        });
        match output {
            Some(output) => Expander::with_state(tree, next).expand_bytes(output.payload()),
            None => BString::default(),
        }
    }

    /// Finds or creates `format_job_get()`'s cache owner after command expansion has finished.
    /// A new owner consumes the pending expansion; existing owners leave it for the change check.
    /// # Panics
    /// Panics if a new entry has no pending expansion; registry allocation failure is fatal.
    fn cache_entry(
        tree: &FormatTree,
        scope: FormatJobScope,
        client: Option<ClientKey>,
        command_key: Vec<u8>,
        command: OwnedFormatBytes,
        pending_expanded: &mut Option<OwnedFormatBytes>,
    ) -> (FormatJobKey, bool) {
        let borrow = tree.borrow();
        let existing = borrow.with_format_jobs(|jobs| jobs.format_job_key(scope, tree.tag(), &command_key));
        if let Some(key) = existing {
            (key, false)
        } else {
            let inserted = borrow.with_format_jobs_mut(|jobs| {
                jobs.try_insert_format_job(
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
        }
    }

    /// Updates `format_job_get()`'s restart/throttle state without calling the scheduling boundary.
    /// # Panics
    /// Panics if an existing owner has lost its pending command expansion.
    fn refresh_job(
        format_job: &mut FormatJob,
        created: bool,
        pending_expanded: &mut Option<OwnedFormatBytes>,
        flags: FormatFlags,
        now: i64,
    ) -> RequestAction {
        let changed = if created {
            true
        } else if format_job
            .expanded()
            .payload()
            != pending_expanded
                .as_ref()
                .expect("existing format job missing expansion")
                .payload()
        {
            format_job.set_expanded(
                pending_expanded
                    .take()
                    .expect("existing format job missing changed expansion"),
            );
            true
        } else {
            false
        };
        let force = created || changed || flags.contains(FormatFlags::FORCE);
        let action = match *format_job.state() {
            FormatJobState::Idle if force || format_job.last() != now => RequestAction::Enqueue,
            FormatJobState::Running(handle) if force => {
                format_job.set_state(FormatJobState::ClosingForRestart(handle));
                RequestAction::Close(handle)
            }
            FormatJobState::Running(_)
                if now - format_job.last() > 1
                    && format_job
                        .out()
                        .is_none() =>
            {
                let mut output = Vec::with_capacity(
                    format_job
                        .command()
                        .payload()
                        .len()
                        + 18,
                );
                output.extend_from_slice(b"<'");
                output.extend_from_slice(
                    format_job
                        .command()
                        .payload(),
                );
                output.extend_from_slice(b"' not ready>");
                format_job.set_out(Some(OwnedFormatBytes::from_payload(&output)));
                RequestAction::None
            }
            FormatJobState::Idle
            | FormatJobState::Queued(_)
            | FormatJobState::Running(_)
            | FormatJobState::ClosingForRestart(_)
            | FormatJobState::Retiring(_) => RequestAction::None,
        };
        if !matches!(action, RequestAction::None) {
            format_job.set_last(now);
            format_job.set_updated(false);
        }
        if flags.contains(FormatFlags::STATUS) {
            format_job.set_status(true);
        }
        action
    }

    /// Applies a selected scheduling effect with the cache unborrowed; queue admission may wake the role.
    /// # Panics
    /// Panics if a queued owner disappears or ceases to be idle during start admission.
    fn apply_request(borrow: FormatBorrow<'_>, key: FormatJobKey, action: RequestAction) {
        match action {
            RequestAction::None => {}
            RequestAction::Enqueue => {
                let request = enqueue_format_start(borrow, key);
                borrow.with_format_jobs_mut(|jobs| {
                    let format_job = jobs
                        .format_job_mut(key)
                        .expect("queued format job disappeared");
                    assert!(matches!(format_job.state(), FormatJobState::Idle));
                    format_job.set_state(FormatJobState::Queued(request));
                });
            }
            RequestAction::Close(job) => borrow
                .process()
                .enqueue_job_request(JobRequest::Close(job), borrow.pending()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ExpandFlags, Expander, FormatFlags, JobExpander};
    use crate::format::{FormatTag, FormatTree};

    /// Given a time-expanded status tree, when a job command expands, then time, nested jobs and cycles are disabled.
    #[test]
    fn commands_suppress_time_nested_jobs_and_cycle_frames() {
        // Given
        let core = crate::app::core::test_support::test_core();
        let mut tree = FormatTree::new(core.format_borrow(), None, None, FormatTag::None, FormatFlags::STATUS);
        let mut expander = Expander::new(&mut tree, ExpandFlags::TIME);
        let command = b"printf %% #{A:frame} #(printf nested)";
        // When
        let output = JobExpander::new(&mut expander).output(command);
        // Then
        assert!(output.is_empty(), "new job unexpectedly had output {output:?}");
        core.format_borrow()
            .jobs()
            .with_registry(|jobs| {
                let keys: Vec<_> = jobs
                    .format_job_keys_all()
                    .collect();
                assert_eq!(keys.len(), 1, "nested job was scheduled");
                let job = jobs
                    .format_job(keys[0])
                    .unwrap();
                assert!(job.status(), "status tree did not mark its job");
                assert_eq!(
                    job.expanded()
                        .payload(),
                    b"printf %%  ",
                    "command expansion changed"
                );
            });
    }
}
