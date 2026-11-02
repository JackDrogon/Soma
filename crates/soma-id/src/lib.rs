//! Identities that let contexts name each other's objects without depending on each other: typed generational
//! registry keys and the user-visible IDs tmux prints.

/// Provides process-local job identities independent of operating-system process IDs.
pub mod identity;
pub mod log_key;
/// Names one mode instance on a pane, so writers and timers can target it without owning it.
pub mod mode_instance;
pub mod model_key;
/// Distinguishes public session and window IDs from indexes and registry keys.
pub mod mux_id;
/// Represents user-visible pane IDs independently of pane indexes and process IDs.
pub mod pane_id;
pub mod queue_item;
/// Records the session, window and pane identities a target lookup resolved to.
pub mod resolved_target;
/// Identifies process-local role roots without retaining or resolving them.
pub mod root_id;
