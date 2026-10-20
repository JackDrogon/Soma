//! Command and configuration text to command lists, as tmux's `cmd-parse.y` read them.
//!
//! The language parser owns tokens, grammar and DFS building. This application driver answers
//! format, alias and diagnostic suspensions synchronously at their original points.

pub(in crate::command) mod command_parse_input;
pub(crate) mod entry;

pub use command_parse_input::CommandParseInput;
pub(crate) use entry::{parse, parse_config, parse_config_file};
pub use entry::{parse_arguments, parse_default};
