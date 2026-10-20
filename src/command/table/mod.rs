pub(crate) mod registration;

pub use crate::config::options::command_alias as cmd_get_alias;
pub use crate::language::catalogue::registration::CMD_TABLE;
pub use crate::language::catalogue::registration::cmd_find;
pub use registration::CmdExec;
pub(in crate::command) use registration::CmdResult;
pub(in crate::command) use registration::dispatch;
