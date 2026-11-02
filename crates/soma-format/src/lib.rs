//! `#{...}` format expansion and width trimming. Drawing `#[...]` styles onto a screen is in `soma-ui`.
//!
//! This crate's own `time` module shares its name with `soma_time`, which is therefore named by its crate name.

#![feature(gethostname)]

/// Byte-oriented fuzzy query scoring and styled-text highlight placement.
pub mod fuzzy;
/// POSIX-compatible regular-expression matching and format substitutions.
pub mod regsub;

/// Builtin format-variable producers for clients, models, screens and server state.
pub mod callbacks;
/// Recursive format evaluation, modifiers and object loops.
pub mod expander;
/// Borrowed stores and presentation access required by format evaluation.
pub mod format_borrow;
/// Caller-supplied format values and lazily evaluated entries.
pub mod format_entry;
/// Word lookup in pane grids using session separator rules.
pub mod format_lookup;
/// Identified requests to start a cached format job on a later driver turn.
pub mod format_start_request;
/// Role-local FIFO and serial allocation for pending format-job starts.
pub mod format_start_state;
/// Expansion contexts, default variables and caller-entry caches.
pub mod format_tree;
/// Command-output caches shared across format expansions.
pub mod jobs;
mod joined_value;
pub mod pane_presentation_access;
/// Pane default colours and active or inactive window-style composition.
pub mod pane_styles;
/// Age-sensitive timestamp rendering for human-readable format values.
pub mod pretty_time;
mod quoting;
/// Expansion and parsing of inherited pane scrollbar styles.
pub mod scrollbar_style;
/// Style-option evaluation without retaining option borrows across format callbacks.
pub mod style_options;
/// Format delimiters, marker scanning and truth-value interpretation.
pub mod syntax;
mod time;
mod value;
/// Display widths of styled format text and trimming that keeps `#[...]` markers intact.
pub mod width;

/// Shared format fixtures and named access to private steps for dependent-crate tests.
#[cfg(test)]
mod test_fixtures;

/// Maximum magnitude of a format padding or trimming width, in terminal cells.
pub const FORMAT_MAX_WIDTH: u32 = 10000;
/// Maximum repetition count accepted by the format repeat modifier.
pub const FORMAT_MAX_REPEAT: u32 = 10000;
/// Maximum repeat result size in bytes, independent of the repeat count.
pub const FORMAT_MAX_REPEAT_SIZE: usize = 65536;
/// Maximum magnitude of the precision accepted by arithmetic format expressions.
pub const FORMAT_MAX_PRECISION: u32 = 100;
/// Maximum nesting depth allowed before recursive format expansion stops.
pub const FORMAT_LOOP_LIMIT: u32 = 100;
/// Expansion time budget in milliseconds.
pub const FORMAT_TIME_LIMIT: u64 = 100;
/// Number of scan iterations between elapsed-time checks.
pub const FORMAT_TIME_LOOP_CHECK: u32 = 10000;
/// Status animation tick duration in milliseconds.
pub const FORMAT_CYCLE_PERIOD: u32 = 100;
