//! Pure command-language values, argument grammar and command-tree operations.

/// Raw argument words with inline short-byte storage and shared long-byte storage.
pub mod arg_string;
/// Argument values representing words, command blocks or empty slots.
pub mod arg_value;
pub mod args;
mod args_copy_frame;
pub mod argument_parse_spec;
pub mod catalogue;
/// Shared command lists with group boundaries, template copying and cached printing.
pub mod cmd_list;
/// Policy flags shared by command and configuration parsing.
pub mod cmd_parse_flags;
/// Parsed commands retaining their specification, arguments and source location.
pub mod command;
/// Catalogue identities independent of command spelling and execution handlers.
pub mod command_id;
mod command_printer;
/// Pure command metadata for argument validation, target lookup and queue policy.
pub mod command_spec;
pub(crate) mod flag_rules;
/// Role-local serial allocation for command-list error-pruning groups.
pub mod list_group_issuer;

/// Fixtures for this crate's tests and other crates' unit tests through `test-support`; absent from ordinary builds.
#[cfg(test)]
mod test_fixtures;
