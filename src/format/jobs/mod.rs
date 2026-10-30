mod cache_identity;
mod format_job;
mod format_job_registry;
pub mod format_job_store;
mod job_expander;

pub use format_job::FormatJob;
pub use format_job::OwnedFormatBytes;
pub(crate) use format_job::format_lost_client;
pub use format_job::{format_job_closed_for_key, format_job_cwd, format_shutdown_jobs, format_tidy_jobs};
pub use format_job_registry::FormatJobRegistry;
pub(super) use job_expander::JobExpander;

pub(crate) use cache_identity::FormatJobScope;
pub use cache_identity::FormatTag;

#[cfg(any(test, feature = "test-support"))]
pub(super) mod test_hooks {
    pub use super::format_job::test_hooks::{
        is_idle, retire_format_job, retiring_job, running_job, set_running,
    };
}
