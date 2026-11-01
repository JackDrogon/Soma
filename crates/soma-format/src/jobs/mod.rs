/// Owner scopes and object tags used to distinguish cached format commands.
pub mod cache_identity;
/// Cached command output and lifecycle state retained across format expansions.
pub mod format_job;
pub mod format_job_registry;
/// Role-owned storage for the format-job registry.
pub mod format_job_store;
pub(crate) mod job_expander;
