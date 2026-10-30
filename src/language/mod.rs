//! Pure command-language values, argument grammar and command-tree operations.

mod arg_string;
mod arg_value;
mod args;
mod args_copy_frame;
mod argument_parse_spec;
pub mod catalogue;
pub(crate) mod cmd_list;
mod cmd_parse_flags;
mod command;
mod command_id;
mod command_printer;
mod command_spec;
mod flag_rules;
mod list_group_issuer;

pub use arg_string::ArgString;
pub use arg_value::ArgValue;
pub use args::Args;
pub use argument_parse_spec::{ArgumentParseKind, ArgumentParseSpec};
pub use cmd_list::{CmdList, CmdListPrint};
pub use cmd_parse_flags::CmdParseFlags;
pub use command::Command;
pub use command_id::CommandId;
pub use command_spec::{CmdEntryFlags, CommandSpec, CommandTargetSpec};
pub(crate) use flag_rules::FlagRules;
pub use list_group_issuer::ListGroupIssuer;

/// Fixtures for this crate's tests and other crates' unit tests through `test-support`; absent from ordinary builds.
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
