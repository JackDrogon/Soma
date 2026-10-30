//! Command and configuration text to command lists, as tmux's `cmd-parse.y` read them.
//!
//! The language parser owns tokens, grammar and DFS building. This application driver answers
//! format, alias and diagnostic suspensions synchronously at their original points.

pub(crate) mod command_parse_input;
pub(crate) mod entry;

pub use command_parse_input::CommandParseInput;
pub(crate) use entry::{parse, parse_config_file};
// Public for the parser bench's `load-real` group, the one entry it measures from outside the crate.
pub use entry::parse_config;
pub use entry::{parse_arguments, parse_default};
