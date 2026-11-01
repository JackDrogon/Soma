//! Command and configuration text to command lists, as tmux's `cmd-parse.y` read them.
//!
//! The language parser owns tokens, grammar and DFS building. This application driver answers
//! format, alias and diagnostic suspensions synchronously at their original points.

/// Caller context for parsing, plus raw AST adapters for parser benchmarks.
pub mod command_parse_input;
pub mod entry;

// Public for the parser bench's `load-real` group, the one entry it measures from outside the crate.
