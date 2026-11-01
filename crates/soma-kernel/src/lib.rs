//! The shared kernel: domain values and policies every context uses.

pub mod attributes;
/// Defines configured pane, menu and popup border line styles.
pub mod border;
/// Describes unpacked screen cells, storage flags and default drawing values.
pub mod cell;
pub mod client_flags;
pub mod colour;
/// Describes registry owners whose reclamation waits until dispatch returns.
pub mod deferred_free;
/// Stores raw-byte environment variables, including hidden and explicitly cleared entries.
pub mod environment;
pub mod error;
/// Detects `#{` markers without parsing or expanding format expressions.
pub mod format_marker;
pub mod geometry;
/// Provides process-local job identities independent of operating-system process IDs.
pub mod identity;
/// Defines the shared default and minimum pane input-buffer size in bytes.
pub mod input_limit;
/// Records ordered requests to invalidate status, borders and window content.
pub mod invalidation;
pub mod key;
/// Carries decoded client keys and retained terminal bytes across queued dispatch.
pub mod key_event;
/// Gives screen hyperlinks nonzero registry-local identities.
pub mod link;
pub mod log_key;
pub mod model_key;
/// Carries terminal mouse reports, resolved targets and shared button encodings.
pub mod mouse;
/// Distinguishes public session and window IDs from indexes and registry keys.
pub mod mux_id;
/// Validates display names and sanitizes untrusted format-command text.
pub mod name;
/// Parses bounded numbers and percentages using tmux argument rules.
pub mod number;
pub mod option_choices;
pub mod owners;
pub mod packed_char;
pub mod pane_buffer_offset;
/// Represents user-visible pane IDs independently of pane indexes and process IDs.
pub mod pane_id;
pub mod pane_mode_facts;
pub mod queue_item;
/// Identifies process-local role roots without retaining or resolving them.
pub mod root_id;
/// Defines shared sort selectors, comparison ranks and order cycles.
pub mod sort;
/// Parses drawing styles and models alignment, mouse ranges and colour defaults.
pub mod style;
/// Caches rendered status-line bytes with their mouse-sensitive spans.
pub mod style_line;
pub mod target;
/// Describes terminal-reported colour components and light or dark preferences.
pub mod theme;
pub mod utf8;
/// Supplies the fixed upstream version reported by CLI and format output.
pub mod version;

/// Fixtures for this crate's tests and other crates' unit tests through `test-support`; absent from ordinary builds.
#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixture: a failed setup step fails the test that called it")]
mod test_fixtures;
