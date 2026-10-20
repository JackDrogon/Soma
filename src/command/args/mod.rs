//! Command-context argument adapters and prepared commands from tmux `arguments.c`.

mod args;
pub(super) mod prepared_command_state;

pub(crate) use args::{CommandLayoutArguments, number_and_expand, percentage_and_expand};
pub(crate) use prepared_command_state::{
    args_make_commands_now, args_make_commands_prepare, command_name, commands, release_prepared,
};
