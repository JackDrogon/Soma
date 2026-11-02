//! Options, key bindings and the configuration-loading state.

/// Role-global option trees, environment and configuration client identity.
pub mod config_globals;
/// Startup loading progress, deferred diagnostics and the waiting queue item.
pub mod config_state;
/// Interpretation of pane and prompt cursor colour settings.
pub mod cursor_colour;
/// Client-to-session environment updates selected by option patterns.
pub mod environment;
/// Detects `#{` markers without parsing or expanding format expressions.
pub mod format_marker;
/// Defines the shared default and minimum pane input-buffer size in bytes.
pub mod input_limit;
/// Named key tables, bindings and saved default commands.
pub mod key_bindings;
pub mod option_choices;
/// Hook-monitor leases returned to callers for explicit release.
pub mod option_monitor;
pub mod options;
pub mod palette;
/// Extraction of pane scrollbar style text and its schema default.
pub mod scrollbar_style;
pub mod widths;

#[cfg(test)]
mod test_fixtures;
